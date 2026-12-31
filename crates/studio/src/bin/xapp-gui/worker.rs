//! The synchronous Apple prompts run on a worker thread. Iced keeps handling window events.
use super::{Msg, Phone, Preview};
use anyhow::{Context, Result, ensure};
use futures::channel::mpsc::{UnboundedSender, unbounded};
use iced::Task;
use std::{path::PathBuf, sync::mpsc, time::Duration};
use xapp_signer::auth::TwoFactorAction;
use xapp_signer::commands::{
    account, build, device, entitlements,
    sign::{self, SignArgs},
};
use xapp_signer::{Package, PlistInfoTrait};

/// Release the busy state even when a third-party library panics.
struct WorkerGuard(UnboundedSender<Msg>);
impl Drop for WorkerGuard {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let _ = self.0.unbounded_send(Msg::Failure(
                xapp_signer::tr!("Operazione interrotta da un errore interno.").into(),
            ));
        }
    }
}

pub enum Job {
    Certificates(
        String,
        Option<String>,
        Option<account::certificates::Active>,
    ),
    Schedules(Option<super::schedules::Change>),
    PhoneProfiles(Phone, Option<super::Profile>),
    LocalProfiles(Vec<PathBuf>, Option<Phone>),
    Device(
        String,
        device::debug::Action,
        Option<device::debug::Application>,
    ),
    Build(build::BuildArgs),
    Analyze(build::BuildArgs),
    Login {
        email: String,
        password: String,
        remote_mac: bool,
    },
    Sign(Box<SignArgs>),
    Read(PathBuf),
}

pub fn start(job: Job) -> Task<Msg> {
    let (tx, rx) = unbounded();
    std::thread::spawn(move || {
        let guard = WorkerGuard(tx);
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(anyhow::Error::from)
            .and_then(|rt| rt.block_on(run(job, &guard.0)));
        let _ = guard
            .0
            .unbounded_send(result.unwrap_or_else(|err| Msg::Failure(format!("{err:#}"))));
    });
    Task::run(rx, |msg| msg)
}

/// Each question owns a single reply channel. Dropping it cancels that prompt.
fn ask<T>(tx: &UnboundedSender<Msg>, message: impl FnOnce(mpsc::Sender<T>) -> Msg) -> Result<T> {
    let (answer, rx) = mpsc::channel();
    tx.unbounded_send(message(answer))
        .map_err(|_| anyhow::anyhow!(xapp_signer::tr!("Finestra chiusa")))?;
    rx.recv_timeout(Duration::from_secs(300))
        .context(xapp_signer::tr!("Richiesta annullata o scaduta"))
}

async fn run(job: Job, tx: &UnboundedSender<Msg>) -> Result<Msg> {
    match job {
        Job::Certificates(email, team, revoke) => {
            let data = account::certificates::manage(email, team, revoke, |names| {
                ask(tx, |reply| Msg::Teams(names, reply))
            })
            .await?;
            Ok(Msg::CertificatesLoaded(data))
        }
        Job::Schedules(change) => Ok(Msg::Schedule(super::schedules::Event::Loaded(
            super::schedules::run(change).map_err(|e| format!("{e:#}")),
        ))),
        Job::PhoneProfiles(phone, remove) => {
            let result = tokio::time::timeout(Duration::from_secs(30), async {
                if let Some(target) = remove {
                    super::Inventory::remove_profile(phone.0.clone(), &target).await?;
                    super::Inventory::phone(phone.0)
                        .await
                        .context(xapp_signer::tr!(
                            "Profilo eliminato. Ripeti la lettura dell’iPhone."
                        ))
                } else {
                    super::Inventory::phone(phone.0).await
                }
            })
            .await
            .context(xapp_signer::tr!(
                "Tempo USB scaduto. Rileggi l’iPhone per verificare i profili."
            ))
            .and_then(|r| r);
            Ok(Msg::Inventory(
                result.map_err(|e| format!("{e:#}")),
                Vec::new(),
            ))
        }
        Job::LocalProfiles(paths, phone) => {
            let result = super::Inventory::files(&paths, phone.as_ref().map(|p| p.0.as_str()));
            Ok(Msg::Inventory(result.map_err(|e| format!("{e:#}")), paths))
        }
        Job::Device(udid, action, app) => {
            use device::debug::Action;
            let seconds = match &action {
                Action::Pair => 90,
                Action::Mount(_) => 300,
                Action::Prepare | Action::Reveal => 40,
                _ => 20,
            };
            let result = tokio::time::timeout(
                Duration::from_secs(seconds),
                device::debug::run(udid, action, app),
            )
            .await
            .context(xapp_signer::tr!(
                "Nessuna risposta. Controlla il cavo, sblocca il dispositivo e aggiorna lo stato."
            ))
            .and_then(|r| r)
            .map_err(|e| format!("{e:#}"));
            Ok(Msg::Debug(super::DebugEvent::Result(result)))
        }
        Job::Analyze(args) => Ok(Msg::Analysis(
            build::xcode::summary(&args).map_err(|e| format!("{e:#}")),
        )),
        Job::Build(args) => match build::compile(&args) {
            Ok(p) if p.kind == "ipa" => Ok(Msg::Loaded(preview(p.path)?)),
            Ok(p) => Ok(Msg::Built(Ok(format!(
                "{}  /  {}",
                p.kind,
                p.path.display()
            )))),
            Err(e) => Ok(Msg::Built(Err(format!("{e:#}")))),
        },
        Job::Read(path) => Ok(Msg::Loaded(preview(path)?)),
        Job::Login {
            email,
            password,
            remote_mac,
        } => {
            account::authenticate_with_provider(email.clone(), password, remote_mac, |req| {
                ask::<TwoFactorAction>(tx, |reply| Msg::Challenge(req, reply))
                    .map_err(|e| e.to_string())
            })
            .await
            .context(xapp_signer::tr!("Accesso Apple non riuscito"))?;
            Ok(Msg::Account(Ok(Some(email))))
        }
        Job::Sign(args) => {
            let output = args.output.clone();
            let progress = tx.clone();
            let verified = sign::run(
                *args,
                |names| ask(tx, |reply| Msg::Teams(names, reply)),
                move |stage| {
                    let _ = progress.unbounded_send(Msg::Progress(stage));
                },
            )
            .await?;
            Ok(Msg::Done(output, verified))
        }
    }
}

fn preview(path: PathBuf) -> Result<Preview> {
    ensure!(
        path.is_file()
            && path
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("ipa")),
        xapp_signer::tr!("Scegli un file con estensione .ipa")
    );
    let package =
        Package::new(path.clone()).context(xapp_signer::tr!("Impossibile leggere l’IPA"))?;
    let _stage = entitlements::Stage(&package);
    let id = package
        .get_bundle_identifier()
        .context(xapp_signer::tr!("Identificativo dell’app mancante"))?;
    let bundle = package.get_package_bundle()?;
    let requirements = entitlements::read(&bundle, false, false)?;
    let name = package.get_name().unwrap_or_else(|| id.clone());
    let version = package.get_version().unwrap_or_default();
    let build = package.get_build_version().unwrap_or_default();
    Ok(Preview {
        path,
        title: format!("{name}  {version}  ·  build {build}"),
        id,
        rights: requirements.summary(),
        bundle_ids: requirements.into_bundle_ids(),
        icon: package
            .app_icon_data
            .clone()
            .map(iced::widget::image::Handle::from_bytes),
        digest: sign::archive_digest(&package)?,
    })
}

pub async fn usb(wifi: bool) -> Result<Vec<Phone>, String> {
    let devices = tokio::time::timeout(Duration::from_secs(8), device::devices(wifi))
        .await
        .map_err(|_| {
            if wifi {
                "Wi-Fi discovery timed out.".to_string()
            } else {
                xapp_signer::tr!("Il servizio USB non risponde.").to_string()
            }
        })?
        .map_err(|error| error.to_string())?;
    Ok(devices.into_iter().map(|d| Phone(d.udid)).collect())
}
