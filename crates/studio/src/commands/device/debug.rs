//! USB-only pairing, process control, device diagnostics and syslog.
pub mod details;
pub mod files;
pub mod personal;
pub mod preparation;
use preparation::{Preparation, Profile, Profiles};

use super::select_device;
use anyhow::{Context, Result, ensure};
use idevice::{
    IdeviceService, ReadWrite, RsdService,
    core_device::AppServiceClient,
    core_device_proxy::CoreDeviceProxy,
    dvt::{
        device_info::DeviceInfoClient, process_control::ProcessControlClient,
        remote_server::RemoteServerClient,
    },
    installation_proxy::InstallationProxyClient,
    lockdown::LockdownClient,
    provider::{IdeviceProvider, UsbmuxdProvider},
    rsd::RsdHandshake,
    syslog_relay::SyslogRelayClient,
    usbmuxd::UsbmuxdAddr,
};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Application {
    pub id: String,
    pub executable: String,
    path: String,
}

impl std::fmt::Display for Application {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.id)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Action {
    Prepare,
    Reveal,
    Mount(std::path::PathBuf),
    Profiles,
    Remove(Profile),
    LaunchWith(String, String),
    CheckConnection,
    Inspect,
    Pair,
    Status,
    Launch,
    Stop(u32),
}

#[derive(Clone)]
pub enum Report {
    Prepared(Preparation),
    Profiles(Profiles),
    Status {
        pid: Option<u32>,
        read_only: bool,
        icon: Result<Vec<u8>, String>,
    },
    Connected {
        version: String,
        apps: Vec<Application>,
    },
    Process(Option<u32>),
}

async fn session(provider: &UsbmuxdProvider) -> Result<Option<LockdownClient>> {
    use idevice::IdeviceError;
    let record = match provider.get_pairing_file().await {
        Ok(record) => record,
        Err(IdeviceError::UnexpectedResponse(message))
            if message == "missing PairRecordData in pair record response" =>
        {
            return Ok(None);
        }
        Err(e) => {
            return Err(e).context(crate::tr!(
                "Impossibile leggere l’associazione dal servizio USB."
            ));
        }
    };
    let mut client = LockdownClient::connect(provider).await?;
    match client.start_session(&record).await {
        Ok(_legacy) => Ok(Some(client)),
        Err(IdeviceError::InvalidHostID) => Ok(None),
        Err(e) => Err(e).context(crate::tr!(
            "Sessione USB rifiutata. Sblocca l’iPhone e verifica l’associazione."
        )),
    }
}

async fn applications(provider: &UsbmuxdProvider) -> Result<Vec<Application>> {
    let mut proxy = InstallationProxyClient::connect(provider).await?;
    let mut apps = Vec::new();
    for (id, info) in proxy.get_apps(Some("User"), None).await? {
        let Some(dict) = info.as_dictionary() else {
            continue;
        };
        let Some(exe) = dict
            .get("CFBundleExecutable")
            .and_then(plist::Value::as_string)
        else {
            continue;
        };
        let Some(path) = dict.get("Path").and_then(plist::Value::as_string) else {
            continue;
        };
        if !id.is_empty()
            && !exe.is_empty()
            && !exe.contains('/')
            && path.starts_with('/')
            && path.ends_with(".app")
        {
            apps.push(Application {
                id,
                executable: exe.into(),
                path: format!("{path}/{exe}"),
            });
        }
    }
    apps.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(apps)
}

pub async fn run(udid: String, action: Action, app: Option<Application>) -> Result<Report> {
    if matches!(
        action,
        Action::Prepare | Action::Reveal | Action::Mount(_) | Action::Profiles | Action::Remove(_)
    ) {
        let (provider, mut client, major) = paired_device(udid).await?;
        match &action {
            Action::Profiles => {
                return Ok(Report::Profiles(
                    preparation::profiles(&provider, None).await?,
                ));
            }
            Action::Remove(profile) => {
                return Ok(Report::Profiles(
                    preparation::profiles(&provider, Some(profile)).await?,
                ));
            }
            Action::Reveal => {
                ensure!(
                    major >= 16,
                    crate::tr!("Modalità sviluppatore non richiesta.")
                );
                idevice::amfi::AmfiClient::connect(&provider)
                    .await?
                    .reveal_developer_mode_option_in_ui()
                    .await
                    .context(crate::tr!(
                        "Apri Impostazioni → Privacy e sicurezza → Modalità sviluppatore."
                    ))?;
            }
            Action::Mount(path) => preparation::mount(&provider, &mut client, major, path).await?,
            _ => {}
        }
        return Ok(Report::Prepared(
            preparation::inspect(&provider, major).await,
        ));
    }
    let device = select_device(Some(udid)).await?;
    let provider = device
        .usbmuxd_device
        .as_ref()
        .context(crate::tr!("Ricollega il dispositivo via USB."))?
        .to_provider(UsbmuxdAddr::default(), "XApp Signer");
    let mut client = match session(&provider).await? {
        Some(client) => client,
        None if action == Action::Pair => {
            device.pair().await.context(crate::tr!(
                "Associazione non riuscita. Sblocca l’iPhone e autorizza il PC."
            ))?;
            session(&provider).await?.context(crate::tr!(
                "Impossibile verificare il nuovo abbinamento. Ricollega il dispositivo."
            ))?
        }
        None => {
            anyhow::bail!(crate::tr!(
                "Dispositivo non associato. Sbloccalo, apri Pairing USB e premi Associa."
            ))
        }
    };
    let version = client
        .get_value(Some("ProductVersion"), None)
        .await?
        .as_string()
        .context(crate::tr!("Versione iOS non disponibile."))?
        .to_owned();
    if matches!(action, Action::CheckConnection | Action::Pair) {
        return Ok(Report::Connected {
            version,
            apps: vec![],
        });
    }
    let apps = applications(&provider)
        .await
        .context(crate::tr!("Impossibile leggere le app installate."))?;
    if action == Action::Inspect {
        return Ok(Report::Connected { version, apps });
    }
    let app = app.context(crate::tr!("Seleziona un’app."))?;
    ensure!(
        apps.contains(&app),
        crate::tr!("L’app è cambiata. Aggiorna l’elenco.")
    );
    let major = version
        .split('.')
        .next()
        .context(crate::tr!("Versione iOS assente"))?
        .parse::<u32>()?;
    let status = action == Action::Status;
    let process = process_action(&provider, &apps, &app, major, action);
    if status {
        let (result, icon) = futures::join!(process, preparation::icon(&provider, app.id.clone()));
        let (pid, read_only) = result?;
        return Ok(Report::Status {
            pid,
            read_only,
            icon,
        });
    }
    Ok(Report::Process(process.await?.0))
}

async fn development_services(
    provider: &UsbmuxdProvider,
) -> Result<(impl idevice::provider::RsdProvider, RsdHandshake)> {
    let proxy = CoreDeviceProxy::connect(provider).await?;
    let port = proxy.tunnel_info().server_rsd_port;
    let mut tunnel = proxy.create_software_tunnel()?.to_async_handle();
    let rsd = RsdHandshake::new(tunnel.connect(port).await?).await?;
    Ok((tunnel, rsd))
}

pub(crate) async fn launch(device: crate::Device, id: &str) -> Result<u32> {
    let provider = device
        .usbmuxd_device
        .context(crate::tr!("Dispositivo USB assente."))?
        .to_provider(UsbmuxdAddr::default(), "XApp Signer");
    let (_session, major) = paired_session(&provider).await?;
    let apps = applications(&provider).await?;
    let app = apps
        .iter()
        .find(|app| app.id == id)
        .with_context(|| crate::tr!("User app not found: {}", id))?;
    let (pid, _) = process_action(&provider, &apps, app, major, Action::Launch).await?;
    pid.filter(|p| *p > 1)
        .context(crate::tr!("Avvio non confermato. Aggiorna lo stato."))
}

async fn process_action(
    provider: &UsbmuxdProvider,
    apps: &[Application],
    app: &Application,
    major: u32,
    action: Action,
) -> Result<(Option<u32>, bool)> {
    let mut control = if major >= 17 {
        let (mut tunnel,mut rsd)=development_services(provider).await.context(crate::tr!("CoreDevice non disponibile. Controlla la modalità sviluppatore e l’immagine di sviluppo."))?;
        if rsd
            .services
            .contains_key(AppServiceClient::rsd_service_name().as_ref())
        {
            Control::Core(Box::new(
                AppServiceClient::connect_rsd(&mut tunnel, &mut rsd).await?,
            ))
        } else if rsd
            .services
            .contains_key(RemoteServerClient::rsd_service_name().as_ref())
        {
            let mut server = RemoteServerClient::connect_rsd(&mut tunnel, &mut rsd).await?;
            server.read_message(0).await?;
            Control::Instruments(server)
        } else {
            ensure!(
                action == Action::Status,
                crate::tr!(
                    "Avvio e arresto richiedono i servizi di sviluppo. Verifica la modalità sviluppatore e l’immagine di sviluppo."
                )
            );
            unique_executable(apps, app)?;
            return Ok((trace_pid(provider, &app.executable).await?, true));
        }
    } else {
        Control::Instruments(
            RemoteServerClient::connect(provider)
                .await
                .context(crate::tr!(
                    "Instruments non disponibile. Verifica l’immagine di sviluppo iOS."
                ))?,
        )
    };
    if matches!(control, Control::Instruments(_)) {
        unique_executable(apps, app)?;
    }
    let current = control.pid(app).await?;
    match action {
        Action::Launch | Action::LaunchWith(..) if current.is_none() => {
            let (args, env) = match action {
                Action::LaunchWith(args, env) => preparation::launch_options(&args, &env)?,
                _ => Default::default(),
            };
            let env = (!env.is_empty()).then_some(env);
            let pid = match &mut control {
                Control::Core(c) => {
                    let refs = args.iter().map(String::as_str).collect::<Vec<_>>();
                    c.launch_application(&app.id, &refs, false, false, env, None, None)
                        .await?
                        .pid
                }
                Control::Instruments(c) => ProcessControlClient::new(c)
                    .await?
                    .launch_app(
                        &app.id,
                        env,
                        (!args.is_empty()).then(|| {
                            args.into_iter()
                                .enumerate()
                                .map(|(i, arg)| (i.to_string(), plist::Value::String(arg)))
                                .collect()
                        }),
                        false,
                        false,
                    )
                    .await?
                    .try_into()?,
            };
            ensure!(
                pid > 1,
                crate::tr!("Avvio non confermato. Aggiorna lo stato.")
            );
            Ok((Some(pid), false))
        }
        Action::Stop(pid) => {
            verify_stop(pid, current)?;
            match &mut control {
                Control::Core(c) => {
                    c.send_signal(pid, 15).await?;
                }
                Control::Instruments(c) => {
                    ProcessControlClient::new(c)
                        .await?
                        .kill_app(pid.into())
                        .await?
                }
            }
            for _ in 0..10 {
                tokio::time::sleep(Duration::from_millis(200)).await;
                let now = control.pid(app).await?;
                if now != current {
                    return Ok((now, false));
                }
            }
            anyhow::bail!(crate::tr!("Arresto non confermato. Aggiorna lo stato."))
        }
        _ => Ok((current, false)),
    }
}

fn unique_executable(apps: &[Application], app: &Application) -> Result<()> {
    ensure!(
        apps.iter()
            .filter(|a| a.executable == app.executable)
            .count()
            == 1,
        crate::tr!("Nome eseguibile ambiguo. Impossibile identificare l’app in modo univoco.")
    );
    Ok(())
}

// The library's get_pid_list discards ProcessName. Keep it to identify an app
// when iOS advertises only diagnostic services. Never use these PIDs to signal a process.
async fn trace_pid(provider: &UsbmuxdProvider, exe: &str) -> Result<Option<u32>> {
    named_pid(&process_table(provider).await?, exe)
}

async fn process_table(provider: &UsbmuxdProvider) -> Result<plist::Dictionary> {
    let mut relay = idevice::os_trace_relay::OsTraceRelayClient::connect(provider)
        .await?
        .idevice;
    let mut request = plist::Dictionary::new();
    request.insert("Request".into(), "PidList".into());
    let mut data = Vec::new();
    plist::Value::Dictionary(request).to_writer_binary(&mut data)?;
    let mut frame = (data.len() as u32).to_be_bytes().to_vec();
    frame.extend(data);
    relay.send_raw(&frame).await?;
    let header = relay.read_raw(5).await?;
    let len = u32::from_be_bytes(header[1..].try_into()?) as usize;
    ensure!(
        (1..=16 * 1024 * 1024).contains(&len),
        crate::tr!("Risposta diagnostica non valida.")
    );
    let mut reply: plist::Dictionary = plist::from_bytes(&relay.read_raw(len).await?)?;
    reply
        .remove("Payload")
        .and_then(plist::Value::into_dictionary)
        .context(crate::tr!("Elenco processi non disponibile."))
}

fn processes(table: &plist::Dictionary) -> impl Iterator<Item = (&str, &str)> {
    table.iter().filter_map(|(id, value)| {
        let name = value.as_dictionary()?.get("ProcessName")?.as_string()?;
        Some((id.as_str(), name))
    })
}

fn named_pid(processes_by_id: &plist::Dictionary, exe: &str) -> Result<Option<u32>> {
    let mut pid = None;
    let mut names = false;
    for (id, name) in processes(processes_by_id) {
        names |= !name.is_empty();
        if name == exe {
            let number = id.parse::<u32>()?;
            ensure!(
                number > 1 && pid.is_none(),
                crate::tr!("Nome processo ambiguo.")
            );
            pid = Some(number);
        }
    }
    ensure!(
        names,
        crate::tr!("Il dispositivo non espone i nomi dei processi.")
    );
    Ok(pid)
}

fn verify_stop(pid: u32, current: Option<u32>) -> Result<()> {
    ensure!(
        pid > 1 && current == Some(pid),
        crate::tr!("Il processo è cambiato. Aggiorna lo stato prima di arrestarlo.")
    );
    Ok(())
}

enum Control {
    Core(Box<AppServiceClient<Box<dyn ReadWrite>>>),
    Instruments(RemoteServerClient<Box<dyn ReadWrite>>),
}

fn same_path(url: &str, path: &str) -> bool {
    let url = url.strip_prefix("file://").unwrap_or(url);
    let Ok(decoded) = percent_encoding::percent_decode_str(url).decode_utf8() else {
        return false;
    };
    decoded
        .strip_prefix("/private/")
        .unwrap_or(decoded.trim_start_matches('/'))
        == path
            .strip_prefix("/private/")
            .unwrap_or(path.trim_start_matches('/'))
}

impl Control {
    async fn pid(&mut self, app: &Application) -> Result<Option<u32>> {
        let mut matches = Vec::new();
        match self {
            Self::Core(c) => {
                for p in c.list_processes().await? {
                    if p.executable_url
                        .is_some_and(|url| same_path(&url.relative, &app.path))
                    {
                        matches.push(p.pid);
                    }
                }
            }
            Self::Instruments(c) => {
                let mut info = DeviceInfoClient::new(c).await?;
                for p in info.running_processes().await? {
                    if p.is_application
                        && (p.real_app_name == app.executable || p.name == app.executable)
                    {
                        let exe = info.execname_for_pid(p.pid).await?;
                        if exe == app.executable || same_path(&exe, &app.path) {
                            matches.push(p.pid);
                        }
                    }
                }
            }
        }
        ensure!(
            matches.len() <= 1 && matches.iter().all(|pid| *pid > 1),
            crate::tr!("Processo non identificato in modo univoco.")
        );
        Ok(matches.pop())
    }
}

#[derive(Clone)]
pub struct Diagnostics {
    pub model: String,
    pub version: String,
    pub developer: Result<bool, String>,
    pub processes: Result<Vec<(u32, String)>, String>,
}

async fn paired_device(udid: String) -> Result<(UsbmuxdProvider, LockdownClient, u32)> {
    let provider = usb_provider(udid).await?;
    let (client, major) = paired_session(&provider).await?;
    Ok((provider, client, major))
}

async fn paired_session(provider: &UsbmuxdProvider) -> Result<(LockdownClient, u32)> {
    let mut client = session(provider)
        .await?
        .context(crate::tr!("Associa prima l’iPhone."))?;
    let version = client.get_value(Some("ProductVersion"), None).await?;
    let major = version
        .as_string()
        .and_then(|v| v.split('.').next()?.parse().ok())
        .context(crate::tr!("Versione iOS assente"))?;
    Ok((client, major))
}

async fn usb_provider(udid: String) -> Result<UsbmuxdProvider> {
    let device = select_device(Some(udid)).await?;
    Ok(device
        .usbmuxd_device
        .context(crate::tr!("Dispositivo USB assente."))?
        .to_provider(UsbmuxdAddr::default(), "XApp Signer"))
}

pub async fn diagnostics(udid: String) -> Result<Diagnostics> {
    let provider = usb_provider(udid).await?;
    let mut lockdown = session(&provider).await?.context(crate::tr!(
        "Associa l’iPhone al PC dal pannello Pairing USB e immagine di sviluppo."
    ))?;
    let model = lockdown
        .get_value(Some("ProductType"), None)
        .await?
        .as_string()
        .context(crate::tr!("Modello non disponibile."))?
        .to_owned();
    let version = lockdown
        .get_value(Some("ProductVersion"), None)
        .await?
        .as_string()
        .context(crate::tr!("Versione iOS non disponibile."))?
        .to_owned();
    let developer = async {
        let mut mounter = idevice::mobile_image_mounter::ImageMounter::connect(&provider).await?;
        lockdown.get_value(Some("ProductVersion"), None).await?;
        mounter.query_developer_mode_status().await
    };
    let list = async {
        let table = process_table(&provider).await?;
        let mut list = processes(&table)
            .map(|(pid, name)| Ok((pid.parse::<u32>()?, name.to_owned())))
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            !list.is_empty(),
            crate::tr!("Il dispositivo non espone i nomi dei processi.")
        );
        list.sort_by_key(|(pid, _)| *pid);
        Ok::<_, anyhow::Error>(list)
    };
    let (developer, processes) = futures::join!(
        tokio::time::timeout(Duration::from_secs(5), developer),
        tokio::time::timeout(Duration::from_secs(6), list)
    );
    Ok(Diagnostics {
        model,
        version,
        developer: developer
            .map_err(|_| crate::tr!("Timeout modalità sviluppatore").to_string())
            .and_then(|r| r.map_err(|e| e.to_string())),
        processes: processes
            .map_err(|_| crate::tr!("Timeout elenco processi").to_string())
            .and_then(|r| r.map_err(|e| e.to_string())),
    })
}

pub struct Logs {
    relay: BufReader<Box<dyn ReadWrite>>,
    filter: Option<(String, Option<u32>)>,
}

impl Logs {
    pub async fn connect(udid: String, app: Application, pid: Option<u32>) -> Result<Self> {
        let provider = usb_provider(udid).await?;
        let apps = applications(&provider).await?;
        ensure!(
            apps.contains(&app),
            crate::tr!("Aggiorna l’elenco delle app.")
        );
        if pid.is_none() {
            unique_executable(&apps, &app)?;
        }
        Self::open(provider, Some((app.executable, pid))).await
    }

    pub async fn system(udid: String) -> Result<Self> {
        let provider = usb_provider(udid).await?;
        Self::open(provider, None).await
    }

    async fn open(
        provider: UsbmuxdProvider,
        filter: Option<(String, Option<u32>)>,
    ) -> Result<Self> {
        let relay = SyslogRelayClient::connect(&provider)
            .await?
            .idevice
            .get_socket()
            .context(crate::tr!("Connessione syslog non disponibile."))?;
        Ok(Self {
            relay: BufReader::new(relay),
            filter,
        })
    }

    pub async fn next(&mut self) -> Result<String> {
        // Preserve subsequent records when a USB read returns multiple NUL-delimited messages.
        let mut bytes = Vec::new();
        loop {
            bytes.clear();
            let n = (&mut self.relay)
                .take(1024 * 1024)
                .read_until(0, &mut bytes)
                .await?;
            ensure!(n != 0, crate::tr!("Connessione syslog chiusa."));
            ensure!(
                bytes.last() == Some(&0),
                crate::tr!("Messaggio syslog incompleto o troppo grande.")
            );
            let line = String::from_utf8_lossy(&bytes);
            if self
                .filter
                .as_ref()
                .is_none_or(|(exe, pid)| app_line(&line, exe, *pid))
            {
                return Ok(line
                    .trim_end_matches(['\0', '\r', '\n'])
                    .chars()
                    .take(2048)
                    .collect());
            }
        }
    }
}

fn app_line(line: &str, exe: &str, pid: Option<u32>) -> bool {
    let Some((header, rest)) = line.split_once('[') else {
        return false;
    };
    let process = if header.ends_with(')') {
        header.rsplit_once('(').map_or(header, |(prefix, _)| prefix)
    } else {
        header
    };
    let Some((number, _)) = rest.split_once("] ") else {
        return false;
    };
    number
        .parse::<u32>()
        .is_ok_and(|n| n > 1 && pid.is_none_or(|expected| n == expected))
        && process
            .strip_suffix(exe)
            .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with(' '))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn process_matches_full_bundle_and_pid_before_stop() {
        let path = "/private/var/containers/ABC/Demo.app/My Demo";
        assert!(same_path(
            "file:///var/containers/ABC/Demo.app/My%20Demo",
            path
        ));
        assert!(!same_path(
            "file:///var/containers/DEF/Demo.app/My%20Demo",
            path
        ));
        assert!(verify_stop(71, Some(71)).is_ok());
        assert!(verify_stop(71, Some(72)).is_err());
        assert!(verify_stop(71, None).is_err());
        assert!(verify_stop(1, Some(1)).is_err());
    }

    #[test]
    fn diagnostic_pid_needs_an_unambiguous_name() {
        let mut list = plist::Dictionary::new();
        assert!(named_pid(&list, "Demo").is_err());
        let mut process = plist::Dictionary::new();
        process.insert("ProcessName".into(), "Demo".into());
        list.insert("42".into(), process.clone().into());
        assert_eq!(named_pid(&list, "Demo").unwrap(), Some(42));
        assert_eq!(named_pid(&list, "Other").unwrap(), None);
        list.insert("51".into(), process.into());
        assert!(named_pid(&list, "Demo").is_err());
        assert!(app_line("Demo[42] message", "Demo", None));
        assert!(!app_line("Other[42] Demo[42] message", "Demo", None));
    }

    #[test]
    fn system_log_includes_other_processes_and_caps_messages() {
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let input = format!("First[12] ok\n\0Second[24] {}\n\0", "x".repeat(3000));
            let mut logs = Logs {
                relay: BufReader::new(Box::new(std::io::Cursor::new(input.into_bytes()))),
                filter: None,
            };
            assert_eq!(logs.next().await.unwrap(), "First[12] ok");
            let second = logs.next().await.unwrap();
            assert!(second.starts_with("Second[24]"));
            assert_eq!(second.len(), 2048);
            assert!(logs.next().await.is_err());
        });
    }

    #[test]
    fn relay_preserves_adjacent_records_and_filters_sender_and_pid() {
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let data=b"Other[55] Demo[42] no\n\0Demo[420] no\n\0OtherDemo[42] no\n\0Dec 25 12:00:00 phone Demo(UIKitCore)[42] first\n\0Demo[42] second\n\0";
            let mut logs=Logs {relay:BufReader::new(Box::new(std::io::Cursor::new(data.to_vec()))),filter:Some(("Demo".into(),Some(42)))};
            assert!(logs.next().await.unwrap().ends_with("first"));
            assert_eq!(logs.next().await.unwrap(),"Demo[42] second");
            assert!(logs.next().await.is_err());
        });
    }
}
