//! PC extraction and explicit, device-bound Cryptex operations.
use super::{Action, Monitor, Msg, Task};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use xapp_signer::commands::build::sdk;
pub use xdevice::ddi::Device;
use xdevice::ddi::{self, Action as Operation, Image};

#[derive(Clone)]
pub enum Event {
    Refresh,
    Checked(Result<Option<String>, String>, Result<Device, String>),
    Start,
    Progress(String),
    Cancel,
    Extracted(Result<(String, sdk::DdiImage, Option<Arc<tempfile::TempDir>>), String>),
    Ask(Option<String>),
    Confirm(String),
    Changed(Result<Device, String>),
}

fn message(event: Event) -> Msg {
    Msg::Debug(super::Event::Ddi(event))
}

fn device_error(error: anyhow::Error) -> String {
    if error.is::<tokio::time::error::Elapsed>() {
        xapp_signer::tr!("Tempo DDI scaduto. Scollega e ricollega l’iPhone via USB.").into()
    } else {
        format!("{error:#}")
    }
}

#[derive(Default)]
pub struct State {
    personalized: Option<Arc<tempfile::TempDir>>,
    pub local: Option<String>,
    pub device: Option<Device>,
    pub issue: Option<String>,
    pub busy: Option<String>,
    pub confirm: Option<String>,
    pub cancel: Option<Arc<AtomicBool>>,
    checking: bool,
    changing: bool,
}

fn source(image: &sdk::DdiImage) -> Image {
    Image {
        path: image.path.clone(),
        digest: (image.release.build != "27C47").then(|| image.digest.clone()),
    }
}
fn cached() -> anyhow::Result<Image> {
    Ok(Image {
        path: sdk::ddi_path()?,
        digest: None,
    })
}
async fn local() -> anyhow::Result<Option<String>> {
    let image = cached()?;
    if !image.path.try_exists()? {
        return Ok(None);
    }
    Ok(Some(image.inspect(None).await?))
}

impl Monitor {
    pub fn can_start_ddi(&self) -> bool {
        self.preparation
            .as_ref()
            .is_some_and(|p| p.image == Ok(false) && p.developer == Some(Ok(true)))
            && (self.ios26()
                || (self.modern()
                    && self
                        .ddi
                        .device
                        .as_ref()
                        .is_some_and(|d| !d.mounted && d.version.is_none())))
    }

    pub(super) fn update_ddi(&mut self, event: Event, error: &mut Option<String>) -> Task<Msg> {
        let idle = self.idle();
        let ready = self.can_start_ddi();
        let modern = self.modern();
        let state = &mut self.ddi;
        let installed = state.device.as_ref().and_then(|d| d.version.as_ref());
        match event {
            Event::Refresh if idle && modern => {
                *state = State {
                    busy: Some(xapp_signer::tr!("Verifica DDI sul PC e sull’iPhone…").into()),
                    checking: true,
                    ..Default::default()
                };
                let serial = self.phone.0.clone();
                return Task::perform(
                    async move {
                        let (pc, device) =
                            futures::join!(local(), ddi::device(&serial, Operation::Status));
                        Event::Checked(
                            pc.map_err(|e| format!("{e:#}")),
                            device.map_err(device_error),
                        )
                    },
                    message,
                );
            }
            Event::Checked(pc, device) if state.checking => {
                state.checking = false;
                state.busy = None;
                match pc {
                    Ok(version) => state.local = version,
                    Err(e) => state.issue = Some(e),
                }
                if let Some(data) = &mut self.preparation {
                    data.image = device.as_ref().map(|d| d.mounted).map_err(Clone::clone);
                }
                match device {
                    Ok(data) => state.device = Some(data),
                    Err(e) => {
                        *error = Some(xapp_signer::tr!(
                            "Stato DDI non verificato. {e} Premi «Aggiorna stato».",
                        ))
                    }
                }
            }
            Event::Start if idle && ready => {
                *error = None;
                state.issue = None;
                state.confirm = None;
                if modern && let Some(version) = state.local.clone() {
                    return state.change(
                        self.phone.0.clone(),
                        cached().map(|img| Operation::Install(version, img)),
                    );
                }
                let prefix = if modern { "27." } else { "26." };
                let selected = *sdk::XCODE
                    .iter()
                    .find(|r| r.version.starts_with(prefix))
                    .unwrap();
                return state.extract(selected);
            }
            Event::Progress(s) if state.cancel.is_some() => state.busy = Some(s),
            Event::Cancel => {
                if let Some(stop) = &state.cancel {
                    stop.store(true, Ordering::Relaxed);
                }
            }
            Event::Extracted(result) if state.cancel.is_some() => {
                state.busy = None;
                let cancelled = state.cancel.take().unwrap().load(Ordering::Relaxed);
                if cancelled {
                    return Task::none();
                }
                if !ready {
                    state.issue = Some(
                        xapp_signer::tr!(
                            "Stato dell’iPhone cambiato. Aggiorna lo stato del dispositivo."
                        )
                        .into(),
                    );
                    return Task::none();
                }
                match result {
                    Ok((version, image, personalized)) => {
                        if let Some(dir) = personalized {
                            let path = dir.path().join("iOS.dmg");
                            state.personalized = Some(dir);
                            return self.update(super::Event::Command(Action::Mount(path)), error);
                        }
                        return state.change(
                            self.phone.0.clone(),
                            Ok(Operation::Install(version, source(&image))),
                        );
                    }
                    Err(e) => state.issue = Some(e),
                }
            }
            Event::Ask(next) if idle && (next.is_none() || next.as_ref() == installed) => {
                state.confirm = next
            }
            Event::Confirm(version)
                if idle
                    && modern
                    && installed == Some(&version)
                    && state.confirm.as_ref() == Some(&version) =>
            {
                state.confirm = None;
                *error = None;
                return state.change(self.phone.0.clone(), Ok(Operation::Remove(version)));
            }
            Event::Changed(result) if state.changing => {
                state.changing = false;
                state.busy = None;
                match result {
                    Ok(_) => return self.update(super::Event::Command(Action::Prepare), error),
                    Err(e) => {
                        self.read_only = true;
                        if let Some(data) = &mut self.preparation {
                            data.image =
                                Err(xapp_signer::tr!("Aggiorna lo stato del dispositivo").into());
                        }
                        *error = Some(xapp_signer::tr!("{e} Premi «Aggiorna stato».",));
                    }
                }
            }
            _ => {}
        }
        Task::none()
    }
}

impl State {
    fn change(&mut self, serial: String, operation: anyhow::Result<Operation>) -> Task<Msg> {
        self.changing = true;
        self.device = None;
        self.busy =
            Some(xapp_signer::tr!("Operazione DDI in corso. Mantieni il collegamento USB…").into());
        Task::perform(
            async move {
                let operation = operation.map_err(|e| format!("{e:#}"))?;
                ddi::device(&serial, operation).await.map_err(device_error)
            },
            |result| message(Event::Changed(result)),
        )
    }

    fn extract(&mut self, selected: sdk::Xcode) -> Task<Msg> {
        self.local = None;
        self.personalized = None;
        self.confirm = None;
        self.issue = None;
        self.busy = Some(xapp_signer::tr!("Ricerca di {selected}…",));
        let stop = Arc::new(AtomicBool::new(false));
        self.cancel = Some(stop.clone());
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let work = Task::perform(
            async move {
                let result = tokio::task::spawn_blocking(move || {
                    sdk::extract_ddi(selected, None, &stop, &|s| {
                        let _ = tx.unbounded_send(Event::Progress(s));
                    })
                })
                .await;
                match result {
                    Ok(Ok(image)) => {
                        let dir = if image.release.version.starts_with("26.") {
                            Some(Arc::new(tempfile::tempdir().map_err(|e| e.to_string())?))
                        } else {
                            None
                        };
                        let version = source(&image)
                            .inspect(dir.as_ref().map(|d| d.path().to_owned()))
                            .await
                            .map_err(|e| format!("{e:#}"))?;
                        Ok((version, image, dir))
                    }
                    Ok(Err(e)) => Err(format!("{e:#}")),
                    Err(e) => Err(e.to_string()),
                }
            },
            |r| message(Event::Extracted(r)),
        );
        Task::batch([Task::run(rx, message), work])
    }
}

#[tokio::test]
async fn ddi_usb_timeout_suggests_reconnecting_only_on_expiry() {
    use anyhow::Context;
    let error = tokio::time::timeout(std::time::Duration::ZERO, std::future::pending::<()>())
        .await
        .context("Tempo DDI scaduto")
        .unwrap_err();
    let warning = device_error(error);
    assert!(warning.contains("Scollega e ricollega l’iPhone via USB"));
    assert_eq!(
        device_error(anyhow::anyhow!("Stato ambiguo")),
        "Stato ambiguo"
    );
}
