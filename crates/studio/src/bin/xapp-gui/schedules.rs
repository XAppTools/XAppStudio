use super::{App, Job, Method, Msg, Page, Phone, Task, worker};
use anyhow::{Context, Result, ensure};
use std::{path::PathBuf, process::Command};

#[derive(Clone, serde::Deserialize)]
pub struct Schedule {
    pub name: String,
    pub ipa: PathBuf,
    pub device: String,
    pub next: String,
    pub enabled: bool,
    pub logon: bool,
    pub result: i64,
}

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
        self.signing.method == Method::Apple && self.can_install() && self.renewal.is_none()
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
    let exe = std::env::current_exe()?;
    let root = exe
        .parent()
        .and_then(|p| p.parent())
        .context(xapp_signer::tr!("Percorso di installazione mancante"))?;
    let script = if cfg!(target_os = "linux") && exe.parent().is_some_and(|p| p.ends_with("bin")) {
        root.join("share/xapp-signer/install.ps1")
    } else {
        root.join("install.ps1")
    };
    ensure!(
        script.is_file(),
        xapp_signer::tr!(
            "Usa la versione installata o avvia la GUI da dist con install.ps1 nella cartella superiore."
        )
    );
    let invoke = |change: Option<Change>| -> Result<Vec<u8>> {
        let mut cmd = Command::new("pwsh");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        cmd.args(["-NoProfile", "-NonInteractive", "-File"])
            .arg(&script);
        match change {
            Some(Change::Add {
                ipa,
                phone,
                multicast,
                logon,
            }) => {
                cmd.arg("-Schedule")
                    .arg("-Ipa")
                    .arg(ipa)
                    .arg("-Udid")
                    .arg(phone.0);
                if multicast {
                    cmd.arg("-AllowMissingMulticast");
                }
                if logon {
                    cmd.arg("-AtLogon");
                }
            }
            Some(Change::Remove(name)) => {
                cmd.arg("-RemoveSchedule").arg(name);
            }
            None => {
                cmd.arg("-ListSchedules");
            }
        }
        let output = cmd.output().context(xapp_signer::tr!(
            "Installa PowerShell 7.2 o successivo e verifica il PATH."
        ))?;
        ensure!(
            output.status.success(),
            "PowerShell: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        Ok(output.stdout)
    };
    if change.is_some() {
        invoke(change)?;
    }
    let json = invoke(None).context(xapp_signer::tr!(
        "Lettura dei rinnovi non riuscita. Aggiorna l’elenco."
    ))?;
    Ok(serde_json::from_slice(&json)?)
}
