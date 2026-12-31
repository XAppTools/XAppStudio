pub mod debug;

use std::path::PathBuf;

use crate::{Device, Package};
use anyhow::{Context, Error, Ok, Result};
use clap::Args;
use dialoguer::Select;
use idevice::{
    IdeviceService,
    installation_proxy::InstallationProxyClient,
    usbmuxd::{UsbmuxdAddr, UsbmuxdConnection},
};

#[derive(Debug, Args)]
#[command(arg_required_else_help = true)]
pub struct DeviceArgs {
    #[arg(help = crate::tr!("Device UDID to target (optional, will prompt if not provided)"))]
    #[arg(short = 'u', long = "udid", value_name = "UDID")]
    pub udid: Option<String>,
    /// Use a paired network device advertised by usbmuxd.
    #[arg(long)]
    pub wifi: bool,
    #[arg(help = crate::tr!("Install app at specified path to device (.ipa, .app)"))]
    #[arg(short = 'i', long = "install", value_name = "PATH")]
    pub install: Option<PathBuf>,
    #[arg(help = crate::tr!("Install pairing record from specified path to device"))]
    #[arg(short = 'p', long = "pairing", requires = "pairing_path")]
    pub pairing: bool,
    #[arg(help = crate::tr!("Path to pairing record to install (i.e. /Documents/pairingFile.plist)"))]
    #[arg(long = "pairing-path", value_name = "PATH", requires = "pairing")]
    pub pairing_path: Option<PathBuf>,
    #[arg(help = crate::tr!("App identifier for the app to use for pairing record installation (optional, will prompt if not provided)"))]
    #[arg(long = "pairing-app-identifier", value_name = "IDENTIFIER")]
    pub pairing_app_identifier: Option<String>,
}

#[derive(Debug, Args)]
pub struct AppArgs {
    #[arg(help = crate::tr!("Installed app bundle ID"), value_parser = clap::builder::NonEmptyStringValueParser::new())]
    pub bundle_id: String,
    #[arg(short = 'u', long, help = crate::tr!("Device UDID to target (optional, will prompt if not provided)"))]
    pub udid: Option<String>,
    /// Use a paired network device advertised by usbmuxd.
    #[arg(long)]
    pub wifi: bool,
}

pub async fn launch(args: AppArgs) -> Result<()> {
    let device = select_transport(args.udid, args.wifi).await?;
    let pid = debug::launch(device, &args.bundle_id).await?;
    println!("{}  PID {pid}", args.bundle_id);
    Ok(())
}

pub async fn uninstall(args: AppArgs) -> Result<()> {
    let device = select_transport(args.udid, args.wifi).await?;
    uninstall_from(device, &args.bundle_id).await?;
    println!("{}", args.bundle_id);
    Ok(())
}

pub(crate) async fn uninstall_from(device: Device, id: &str) -> Result<()> {
    let provider = device
        .usbmuxd_device
        .context(crate::tr!("Dispositivo USB assente."))?
        .to_provider(UsbmuxdAddr::default(), "XApp Signer");
    let mut proxy = InstallationProxyClient::connect(&provider).await?;
    remove_app(&mut proxy, id).await
}

async fn remove_app(proxy: &mut InstallationProxyClient, id: &str) -> Result<()> {
    anyhow::ensure!(
        proxy
            .get_apps(Some("User"), Some(vec![id.to_owned()]))
            .await?
            .contains_key(id),
        crate::tr!("User app not found: {}", id)
    );
    proxy.uninstall(id, None).await?;
    anyhow::ensure!(
        !proxy
            .get_apps(Some("User"), Some(vec![id.to_owned()]))
            .await?
            .contains_key(id),
        crate::tr!("Uninstall not confirmed: {}", id)
    );
    Ok(())
}

#[tokio::test]
async fn uninstall_requires_exact_user_app_and_verified_removal() {
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    for (installed, remains) in [(false, false), (true, true), (true, false)] {
        let (client, mut server) = tokio::io::duplex(8192);
        let mut proxy =
            InstallationProxyClient::new(idevice::Idevice::new(Box::new(client), "test"));
        let fake = tokio::spawn(async move {
            for step in 0..if installed { 3 } else { 1 } {
                let mut bytes = vec![0; server.read_u32().await.unwrap() as usize];
                server.read_exact(&mut bytes).await.unwrap();
                let req: serde_json::Value = plist::from_bytes(&bytes).unwrap();
                let response = if step == 1 {
                    assert_eq!(req["Command"], "Uninstall");
                    assert_eq!(req["ApplicationIdentifier"], "org.example.app");
                    json!({"Status": "Complete"})
                } else {
                    assert_eq!(req["Command"], "Lookup");
                    assert_eq!(req["ClientOptions"]["ApplicationType"], "User");
                    let mut apps = json!({"org.example.app.widget": {}});
                    if (step == 0 && installed) || remains {
                        apps["org.example.app"] = json!({});
                    }
                    json!({"LookupResult": apps})
                };
                bytes.clear();
                plist::to_writer_xml(&mut bytes, &response).unwrap();
                server.write_u32(bytes.len() as u32).await.unwrap();
                server.write_all(&bytes).await.unwrap();
            }
        });
        let result = remove_app(&mut proxy, "org.example.app").await;
        fake.await.unwrap();
        if installed && !remains {
            result.unwrap();
        } else {
            assert!(result.unwrap_err().to_string().contains("org.example.app"));
        }
    }
}

pub(super) fn install_error(error: crate::Error) -> anyhow::Error {
    use idevice::{IdeviceError, installation_proxy::InstallationProxyError};
    let crate::Error::Idevice(IdeviceError::InstallationProxy(reason)) = &error else {
        return error.into();
    };
    let detail = match reason {
        InstallationProxyError::OperationFailed(message) => message.to_ascii_lowercase(),
        InstallationProxyError::MalformedPackageArchive(_) => "invalid package".into(),
        _ => return error.into(),
    };
    let hint = if detail.contains("entitlement") {
        crate::tr!("Verifica le capacità autorizzate dai profili dell’app e delle estensioni.")
    } else if detail.contains("provision") {
        crate::tr!("Verifica App ID, scadenza e UDID nei profili. Controlla anche Profili USB.")
    } else if detail.contains("signature") || detail.contains("verification failed") {
        crate::tr!("Verifica il certificato e la firma dell’app e dei componenti incorporati.")
    } else if detail.contains("minimumosversion") || detail.contains("requires a newer version") {
        crate::tr!("Confronta la versione minima dell’app con la versione iOS del dispositivo.")
    } else if detail.contains("not enough space") || detail.contains("no space left") {
        crate::tr!("Controlla lo spazio disponibile sull’iPhone nei dettagli avanzati.")
    } else if detail.contains("invalid package") {
        crate::tr!("Verifica la struttura del pacchetto e il contenuto di Payload.")
    } else {
        crate::tr!("Installazione rifiutata. Consulta il messaggio di iOS e il syslog USB.")
    };
    anyhow::Error::new(error).context(hint)
}

#[test]
fn installation_preserves_device_error_and_adds_relevant_hint() {
    use idevice::{IdeviceError, installation_proxy::InstallationProxyError};
    let reason = InstallationProxyError::OperationFailed("Invalid provisioning profile".into());
    let error = install_error(IdeviceError::InstallationProxy(reason).into());
    let message = format!("{error:#}");
    assert!(message.contains("UDID") && message.contains("Invalid provisioning profile"));
}

pub async fn execute(args: DeviceArgs) -> Result<()> {
    let device = select_transport(args.udid, args.wifi).await?;

    if let Some(app_path) = args.install {
        let package = (!app_path.is_dir())
            .then(|| Package::new(app_path.clone()))
            .transpose()?;
        let _stage = package.as_ref().map(super::entitlements::Stage);
        let app_path = match &package {
            Some(pkg) => pkg.get_package_bundle()?.bundle_dir().clone(),
            None => app_path,
        };

        log::info!(
            "{}",
            crate::tr!("Installing app at {:?} to device {}", app_path, device.name)
        );
        device
            .install_app(&app_path, |progress| async move {
                log::info!("{}", progress);
            })
            .await
            .map_err(install_error)?;
    }

    if args.pairing
        && let Some(pairing_path) = args.pairing_path
    {
        log::info!(
            "{}",
            crate::tr!(
                "Installing pairing record from {:?} to device {}",
                pairing_path,
                device.name
            )
        );
        let app_identifier = if let Some(identifier) = args.pairing_app_identifier {
            identifier
        } else {
            apps(&device).await?
        };
        device
            .install_pairing_record(&app_identifier, pairing_path.to_str().unwrap())
            .await?;
    }

    Ok(())
}

pub async fn usb_devices() -> Result<Vec<idevice::usbmuxd::UsbmuxdDevice>> {
    devices(false).await
}
pub async fn devices(wifi: bool) -> Result<Vec<idevice::usbmuxd::UsbmuxdDevice>> {
    let service = if cfg!(windows) {
        crate::tr!("Verifica che Apple Devices sia installato e attivo.")
    } else {
        crate::tr!("Verifica che usbmuxd sia installato, attivo e accessibile al tuo utente.")
    };
    let mut muxer = UsbmuxdConnection::default().await.context(service)?;
    let mut devices = muxer.get_devices().await.context(service)?;
    devices.retain(|d| matches_transport(&d.connection_type, wifi));
    Ok(devices)
}

pub async fn select_device(device_udid: Option<String>) -> Result<Device> {
    select_transport(device_udid, false).await
}

fn matches_transport(c: &idevice::usbmuxd::Connection, wifi: bool) -> bool {
    use idevice::usbmuxd::Connection::*;
    matches!((c, wifi), (Usb, false) | (Network(_), true))
}

#[test]
fn transport_is_explicit() {
    use idevice::usbmuxd::Connection::*;
    let network = Network(std::net::Ipv4Addr::LOCALHOST.into());
    assert!(matches_transport(&network, true) && !matches_transport(&network, false));
    assert!(matches_transport(&Usb, false) && !matches_transport(&Usb, true));
    assert!(!matches_transport(&Unknown("other".into()), true));
}
pub async fn select_transport(device_udid: Option<String>, wifi: bool) -> Result<Device> {
    let mut devices = devices(wifi).await?;
    anyhow::ensure!(
        !wifi || !devices.is_empty(),
        "No network devices. Pair over USB and enable Wi-Fi sync first."
    );
    if let Some(id) = device_udid {
        devices.retain(|d| id.eq_ignore_ascii_case(&d.udid));
        if wifi {
            anyhow::ensure!(
                devices.len() == 1,
                "Expected one paired Wi-Fi device matching --udid"
            );
        }
        anyhow::ensure!(devices.len() <= 1, crate::tr!("Ambiguous USB identifier"));
    }
    if devices.len() == 1 {
        return Ok(Device::new(devices.remove(0)).await);
    }
    if devices.is_empty() {
        return Err(anyhow::anyhow!(crate::tr!(
            "No matching USB device. Unlock the iPhone, trust the PC and check --udid."
        )));
    }

    let mut devices = futures::future::join_all(devices.into_iter().map(Device::new)).await;

    let selection = Select::new()
        .with_prompt(crate::tr!("Select a device to register and install to"))
        .items(&devices)
        .default(0)
        .interact()?;

    Ok(devices.swap_remove(selection))
}

async fn apps(device: &Device) -> Result<String, Error> {
    const INSTALLATION_LABEL: &str = "App Installation";
    let p = device.usbmuxd_device.clone().unwrap().to_provider(
        UsbmuxdAddr::from_env_var().unwrap_or_default(),
        INSTALLATION_LABEL,
    );

    let mut lpc = InstallationProxyClient::connect(&p).await.map_err(|e| {
        anyhow::anyhow!(crate::tr!(
            "Failed to create installation proxy client: {}",
            e
        ))
    })?;

    let ia = lpc
        .get_apps(Some("User"), None)
        .await
        .map_err(|e| anyhow::anyhow!(crate::tr!("Failed to get installed apps: {}", e)))?;

    let app_names: Vec<_> = ia.keys().collect();

    let selection = Select::new()
        .items(&app_names)
        .default(0)
        .with_prompt(crate::tr!("Select an installed app"))
        .interact()?;

    Ok(app_names[selection].clone())
}
