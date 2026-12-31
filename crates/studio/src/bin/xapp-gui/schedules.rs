use super::{App, Job, Method, Msg, Page, Phone, Task, worker};
use anyhow::{Context, Result};
use std::path::PathBuf;
use xapp_signer::commands::renewal::{self, Schedule};

#[derive(Clone)]
pub enum Event {
    Refresh,
    Add,
    Logon(bool),
    Remove(String),
    Cancel,
    Confirm,
    Loaded(Result<Vec<Schedule>, String>),
}

#[derive(Default)]
pub struct Panel {
    pub items: Option<Vec<Schedule>>,
    pub pending: Option<Change>,
    pub busy: bool,
    pub error: Option<String>,
}

pub enum Change {
    Add {
        ipa: PathBuf,
        phone: Phone,
        multicast: bool,
        logon: bool,
    },
    Remove(String),
}

impl App {
    pub fn can_schedule(&self) -> bool {
        !self.wifi
            && self.signing.method == Method::Apple
            && self.can_install()
            && self.renewal.is_none()
    }

    pub fn schedule(&mut self, event: Event) -> Task<Msg> {
        let panel = &mut self.schedules;
        let change = match event {
            Event::Loaded(result) => {
                panel.busy = false;
                panel.error = result.as_ref().err().cloned();
                panel.items = result.ok();
                return Task::none();
            }
            _ if !matches!(self.page, Page::Settings) || panel.busy => return Task::none(),
            Event::Refresh => None,
            Event::Confirm => {
                let Some(change) = panel.pending.take() else {
                    return Task::none();
                };
                Some(change)
            }
            Event::Add => {
                if self.can_schedule()
                    && let (Some(file), Some(phone)) = (&self.file, &self.selected)
                {
                    self.schedules.pending = Some(Change::Add {
                        ipa: file.path.clone(),
                        phone: phone.clone(),
                        multicast: self.allow && file.rights.multicast,
                        logon: false,
                    });
                }
                return Task::none();
            }
            Event::Logon(value) => {
                if let Some(Change::Add { logon, .. }) = &mut panel.pending {
                    *logon = value;
                }
                return Task::none();
            }
            Event::Remove(name) => {
                if panel.items.iter().flatten().any(|item| item.name == name) {
                    panel.pending = Some(Change::Remove(name));
                }
                return Task::none();
            }
            Event::Cancel => {
                panel.pending = None;
                return Task::none();
            }
        };
        panel.busy = true;
        panel.pending = None;
        panel.error = None;
        worker::start(Job::Schedules(change))
    }
}

pub fn run(change: Option<Change>) -> Result<Vec<Schedule>> {
    match change {
        Some(Change::Add {
            ipa,
            phone,
            multicast,
            logon,
        }) => {
            renewal::add(ipa, phone.0, multicast, logon, false)?;
        }
        Some(Change::Remove(name)) => renewal::remove(&name)?,
        None => (),
    }
    renewal::list().context(xapp_signer::tr!(
        "Lettura dei rinnovi non riuscita. Aggiorna l’elenco."
    ))
}
