pub mod ddi;
use super::{Msg, Phone, Task, worker};
use futures::SinkExt;
use iced::task::Handle;
use std::{collections::VecDeque, sync::Arc, time::Duration};
pub use xapp_signer::commands::device::debug::Action;
use xapp_signer::commands::device::debug::preparation::{Preparation, Profile, Profiles};
use xapp_signer::commands::device::debug::{Application, Logs, Report};

#[derive(Clone)]
pub enum Event {
    Ddi(ddi::Event),
    PickImage,
    ImagePicked(Option<std::path::PathBuf>),
    SelectProfile(Profile),
    ConfirmRemoval(bool),
    CloseTools,
    Options,
    Args(String),
    Env(String),
    Screen(super::screen::Event),
    Command(Action),
    Result(Result<Report, String>),
    Select(Application),
    Toggle,
    Clear,
    Line(Arc<()>, Result<String, String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Pairing,
    Mirror,
    Debug,
}

pub struct Monitor {
    pub ddi: ddi::State,
    pub preparation: Option<Preparation>,
    pub profiles: Option<Profiles>,
    pub profile: Option<Profile>,
    pub confirming: bool,
    pub picking: bool,
    pub options: bool,
    pub args: String,
    pub env: String,
    pub icon: Option<Result<iced::widget::image::Handle, String>>,
    pub tool: Tool,
    pub fullscreen: bool,
    pub screen: super::screen::Screen,
    pub phone: Phone,
    pub version: Option<String>,
    pub apps: Vec<Application>,
    pub selected: Option<Application>,
    preferred: Option<String>,
    pub pending: Option<Action>,
    pub read_only: bool,
    pub process: Option<Option<u32>>,
    pub lines: VecDeque<String>,
    stream: Option<(Arc<()>, Handle)>,
}

impl Monitor {
    pub const LOG_LIMIT: usize = 200;

    pub fn new(tool: Tool, phone: Phone, preferred: Option<String>) -> Self {
        Self {
            ddi: Default::default(),
            preparation: None,
            profiles: None,
            profile: None,
            confirming: false,
            picking: false,
            options: false,
            args: String::new(),
            env: String::new(),
            icon: None,
            tool,
            fullscreen: false,
            screen: Default::default(),
            phone,
            preferred,
            version: None,
            apps: vec![],
            selected: None,
            pending: None,
            read_only: false,
            process: None,
            lines: VecDeque::new(),
            stream: None,
        }
    }

    pub fn ios26(&self) -> bool {
        self.version.as_deref().and_then(|v| v.split('.').next()) == Some("26")
    }
    pub fn modern(&self) -> bool {
        self.version
            .as_deref()
            .and_then(|v| v.split('.').next()?.parse::<u32>().ok())
            .is_some_and(|v| v >= 27)
    }

    pub fn idle(&self) -> bool {
        self.pending.is_none() && !self.picking && self.ddi.busy.is_none()
    }

    pub fn streaming(&self) -> bool {
        self.stream.is_some()
    }

    fn set_process(&mut self, process: Option<Option<u32>>) {
        if self.process != process && self.process.flatten().is_some() {
            self.stream = None;
        }
        self.process = process;
    }

    pub fn update(&mut self, event: Event, error: &mut Option<String>) -> Task<Msg> {
        let idle = self.idle();
        match event {
            Event::Ddi(e)
                if (self.modern() || self.ios26())
                    && self.preparation.is_some()
                    && self.pending.is_none()
                    && self.tool == Tool::Pairing =>
            {
                return self.update_ddi(e, error);
            }
            Event::PickImage
                if self.tool == Tool::Pairing
                    && idle
                    && self.preparation.is_some()
                    && !self.modern()
                    && !self.ios26() =>
            {
                self.picking = true;
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title(xapp_signer::tr!("Seleziona l’immagine di sviluppo Apple"))
                            .add_filter(xapp_signer::tr!("Immagine di sviluppo"), &["dmg"])
                            .pick_file()
                            .await
                            .map(|file| file.path().to_owned())
                    },
                    |path| Msg::Debug(Event::ImagePicked(path)),
                );
            }
            Event::ImagePicked(path) if self.picking => {
                self.picking = false;
                if let Some(path) = path {
                    return self.update(Event::Command(Action::Mount(path)), error);
                }
            }
            Event::CloseTools if idle => {
                self.ddi = Default::default();
                self.preparation = None;
                self.profiles = None;
                self.profile = None;
                self.confirming = false;
            }
            Event::SelectProfile(p)
                if idle && self.profiles.as_ref().is_some_and(|s| s.items.contains(&p)) =>
            {
                self.profile = Some(p);
                self.confirming = false;
            }
            Event::ConfirmRemoval(value)
                if idle
                    && self
                        .profile
                        .as_ref()
                        .zip(self.profiles.as_ref())
                        .is_some_and(|(p, list)| list.can_remove(p)) =>
            {
                self.confirming = value
            }
            Event::Options if idle => {
                self.options = !self.options;
                self.args.clear();
                self.env.clear();
            }
            Event::Args(s) if idle && self.options => self.args = s,
            Event::Env(s) if idle && self.options => self.env = s,
            Event::Screen(event) if self.tool == Tool::Mirror && self.modern() => {
                return self.screen.update(event, &self.phone.0, error);
            }
            Event::Command(action) if idle => {
                self.ddi.confirm = None;
                match &action {
                    Action::Mount(_) if self.modern() => return Task::none(),
                    Action::CheckConnection | Action::Inspect | Action::Pair => {
                        self.ddi = Default::default();
                        self.preparation = None;
                        self.profiles = None;
                        self.profile = None;
                        self.confirming = false;
                        self.icon = None;
                        self.options = false;
                        self.args.clear();
                        self.env.clear();
                        self.screen = Default::default();
                        self.version = None;
                        self.read_only = false;
                        self.apps.clear();
                        self.stream = None;
                        self.selected = None;
                        self.set_process(None);
                        self.lines.clear();
                    }
                    Action::Remove(p) if !self.confirming || self.profile.as_ref() != Some(p) => {
                        return Task::none();
                    }
                    Action::Prepare
                    | Action::Reveal
                    | Action::Mount(_)
                    | Action::Profiles
                    | Action::Remove(_) => {
                        if self.version.is_none() {
                            return Task::none();
                        }
                        self.confirming = false;
                        self.profile = None;
                        self.profiles = None;
                        self.preparation = None;
                    }
                    Action::Stop(_) | Action::Launch | Action::LaunchWith(..) if self.read_only => {
                        return Task::none();
                    }
                    _ if self.selected.is_none() => return Task::none(),
                    Action::Stop(pid) if self.process != Some(Some(*pid)) => return Task::none(),
                    _ => {}
                }
                *error = None;
                let action = if action == Action::Launch && self.options {
                    Action::LaunchWith(self.args.clone(), self.env.clone())
                } else {
                    action
                };
                self.pending = Some(action.clone());
                return worker::start(worker::Job::Device(
                    self.phone.0.clone(),
                    action,
                    self.selected.clone(),
                ));
            }
            Event::Result(result) if self.pending.is_some() => {
                let completed = self.pending.take();
                match result {
                    Ok(Report::Prepared(data)) => {
                        self.read_only =
                            !matches!(data.core, Some(Ok(true))) && data.instruments != Ok(true);
                        self.preparation = Some(data);
                        if self.tool == Tool::Pairing && self.modern() {
                            return self.update_ddi(ddi::Event::Refresh, error);
                        }
                    }
                    Ok(Report::Profiles(list)) => self.profiles = Some(list),
                    Ok(Report::Status {
                        pid,
                        read_only,
                        icon,
                    }) => {
                        self.icon = Some(icon.map(iced::widget::image::Handle::from_bytes));
                        self.read_only = read_only;
                        self.set_process(Some(pid));
                    }
                    Ok(Report::Connected { version, apps }) => {
                        self.version = Some(version);
                        if self.tool == Tool::Pairing
                            && matches!(completed, Some(Action::CheckConnection | Action::Pair))
                        {
                            return self.update(Event::Command(Action::Prepare), error);
                        }
                        if self.tool == Tool::Mirror {
                            if !self.modern() {
                                *error = Some(
                                    xapp_signer::tr!("Il mirroring richiede iOS 27 o successivo.")
                                        .into(),
                                );
                                return Task::none();
                            }
                            return self.update(Event::Screen(super::screen::Event::Start), error);
                        }
                        self.selected = apps
                            .iter()
                            .find(|a| Some(&a.id) == self.preferred.as_ref())
                            .cloned();
                        self.apps = apps;
                    }
                    Ok(Report::Process(pid)) => {
                        self.read_only = false;
                        self.set_process(Some(pid));
                    }
                    Err(reason) => {
                        self.set_process(None);
                        *error = Some(reason);
                    }
                }
            }
            Event::Select(app) if idle && self.apps.contains(&app) => {
                self.icon = None;
                self.options = false;
                self.args.clear();
                self.env.clear();
                self.preferred = Some(app.id.clone());
                self.stream = None;
                self.selected = Some(app);
                self.set_process(None);
                self.lines.clear();
                return self.update(Event::Command(Action::Status), error);
            }
            Event::Clear => self.lines.clear(),
            Event::Toggle if self.streaming() => self.stream = None,
            Event::Toggle if idle => {
                let pid = self.process.flatten();
                let Some(app) = self.selected.clone() else {
                    return Task::none();
                };
                *error = None;
                let id = Arc::new(());
                let udid = self.phone.0.clone();
                let stream = log_stream(Logs::connect(udid, app, pid));
                let key = id.clone();
                let (task, handle) = Task::run(stream, move |line| {
                    Msg::Debug(Event::Line(key.clone(), line))
                })
                .abortable();
                self.stream = Some((id, handle.abort_on_drop()));
                return task;
            }
            Event::Line(id, result)
                if self
                    .stream
                    .as_ref()
                    .is_some_and(|(key, _)| Arc::ptr_eq(key, &id)) =>
            {
                match result {
                    Ok(line) => {
                        if self.lines.len() == Self::LOG_LIMIT {
                            self.lines.pop_front();
                        }
                        self.lines.push_back(line);
                    }
                    Err(reason) => {
                        self.stream = None;
                        *error = Some(reason);
                    }
                }
            }
            _ => {}
        }
        Task::none()
    }
}

pub fn log_stream(
    connect: impl Future<Output = anyhow::Result<Logs>> + Send + 'static,
) -> impl futures::Stream<Item = Result<String, String>> + Send {
    iced::stream::channel(32, async move |mut tx| {
        use anyhow::Context;
        let result: anyhow::Result<()> = async {
            let mut logs = tokio::time::timeout(Duration::from_secs(12), connect)
                .await
                .context(xapp_signer::tr!("Timeout di connessione ai log USB"))??;
            loop {
                let line = logs.next().await?;
                if tx.send(Ok(line)).await.is_err() {
                    return Ok(());
                }
            }
        }
        .await;
        if let Err(e) = result {
            let _ = tx
                .send(Err(xapp_signer::tr!(
                    "Log interrotti. Verifica la connessione USB. {e:#}",
                )))
                .await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_requires_ios_27() {
        for version in ["26.5", ""] {
            let mut panel = Monitor::new(Tool::Mirror, Phone("usb".into()), None);
            panel.pending = Some(Action::CheckConnection);
            let mut error = None;
            let _ = panel.update(
                Event::Result(Ok(Report::Connected {
                    version: version.into(),
                    apps: vec![],
                })),
                &mut error,
            );
            assert!(error.is_some() && !panel.screen.active());
        }
    }

    #[test]
    fn opening_screen_starts_preview_and_stopping_ends_it() {
        let mut panel = Monitor::new(Tool::Mirror, Phone("usb".into()), None);
        panel.pending = Some(Action::CheckConnection);
        let mut error = None;
        let _ = panel.update(
            Event::Result(Ok(Report::Connected {
                version: "27".into(),
                apps: vec![],
            })),
            &mut error,
        );
        assert!(panel.screen.active() && error.is_none());
        let _ = panel.update(Event::Screen(super::super::screen::Event::Stop), &mut error);
        assert!(!panel.screen.active());
    }

    #[test]
    fn logs_are_bounded_and_late_messages_cannot_cross_sessions() {
        let mut panel = Monitor::new(Tool::Debug, Phone("usb".into()), None);
        panel.set_process(Some(Some(11)));
        let id = Arc::new(());
        let (_, handle) = Task::done(()).abortable();
        panel.stream = Some((id.clone(), handle.clone().abort_on_drop()));
        let mut error = None;
        for n in 0..203 {
            let _ = panel.update(Event::Line(id.clone(), Ok(n.to_string())), &mut error);
        }
        assert_eq!(panel.lines.len(), 200);
        assert_eq!(panel.lines.front().unwrap(), "3");
        panel.pending = Some(Action::Status);
        let _ = panel.update(Event::Result(Ok(Report::Process(Some(12)))), &mut error);
        assert!(handle.is_aborted() && !panel.streaming());
        let _ = panel.update(Event::Clear, &mut error);
        let _ = panel.update(Event::Line(id, Ok("stale".into())), &mut error);
        assert!(panel.lines.is_empty() && error.is_none());
    }

    #[test]
    fn profile_confirmation_is_bound_to_the_selection() {
        let mut panel = Monitor::new(Tool::Debug, Phone("usb".into()), None);
        panel.version = Some("17.0".into());
        let mut error = None;
        let a = Profile {
            uuid: "a".into(),
            app: "app".into(),
            expiry: "2030".into(),
        };
        let b = Profile {
            uuid: "b".into(),
            ..a.clone()
        };
        panel.profiles = Some(Profiles {
            items: vec![a.clone(), b.clone()],
            unreadable: 0,
        });
        let _ = panel.update(Event::SelectProfile(a.clone()), &mut error);
        let _ = panel.update(Event::ConfirmRemoval(true), &mut error);
        assert!(panel.confirming);
        let _ = panel.update(Event::SelectProfile(b), &mut error);
        assert!(!panel.confirming);
        let _ = panel.update(Event::Command(Action::Remove(a)), &mut error);
        assert!(panel.pending.is_none());
    }

    #[test]
    fn ddi_ios26_start_is_single_and_cancellation_blocks_mount() {
        use ddi::Event as Ddi;
        use xapp_signer::commands::build::sdk;
        let mut panel = Monitor::new(Tool::Pairing, Phone("usb".into()), None);
        panel.version = Some("26.0.1".into());
        panel.preparation = Some(Preparation {
            developer: Some(Ok(true)),
            image: Ok(false),
            core: None,
            instruments: Ok(false),
            orientation: Err("timeout".into()),
        });
        let release = *sdk::XCODE
            .iter()
            .find(|r| r.version.starts_with("26."))
            .unwrap();
        let mut error = None;
        let _ = panel.update(Event::Ddi(Ddi::Start), &mut error);
        let token = panel.ddi.cancel.clone().unwrap();
        let _ = panel.update(Event::Ddi(Ddi::Start), &mut error);
        assert!(Arc::ptr_eq(&token, panel.ddi.cancel.as_ref().unwrap()));
        let _ = panel.update(Event::Ddi(Ddi::Cancel), &mut error);
        let dir = Arc::new(tempfile::tempdir().unwrap());
        let image = sdk::DdiImage {
            release,
            path: dir.path().join("outer.dmg"),
            digest: String::new(),
        };
        let _ = panel.update(
            Event::Ddi(Ddi::Extracted(Ok(("17F113".into(), image, Some(dir))))),
            &mut error,
        );
        assert!(panel.idle() && panel.pending.is_none());
    }
    #[test]
    fn ddi_refresh_updates_usb_status_even_when_local_verification_fails() {
        use ddi::{Device, Event as Ddi};
        let mut panel = Monitor::new(Tool::Pairing, Phone("usb".into()), None);
        panel.version = Some("27.3.1".into());
        let mut error = None;
        panel.preparation = Some(Preparation {
            developer: Some(Ok(true)),
            image: Ok(false),
            core: None,
            instruments: Ok(false),
            orientation: Err("timeout".into()),
        });
        for result in [
            Ok(Device {
                version: Some("27.3.47.0".into()),
                mounted: true,
            }),
            Err("timeout".to_string()),
            Ok(Device {
                version: None,
                mounted: false,
            }),
        ] {
            let _ = panel.update(Event::Ddi(Ddi::Refresh), &mut error);
            let expected = result.as_ref().map(|d| d.mounted).map_err(Clone::clone);
            let _ = panel.update(
                Event::Ddi(Ddi::Checked(Err("PC".into()), result)),
                &mut error,
            );
            assert_eq!(panel.preparation.as_ref().unwrap().image, expected);
            assert_eq!(panel.can_start_ddi(), expected == Ok(false));
        }
    }

    #[test]
    fn ddi_start_requires_known_state_and_removal_requires_confirmation() {
        use ddi::{Device, Event as Ddi};
        let mut panel = Monitor::new(Tool::Pairing, Phone("usb".into()), None);
        panel.version = Some("27.3".into());
        panel.preparation = Some(Preparation {
            developer: Some(Ok(true)),
            image: Ok(false),
            core: None,
            instruments: Ok(false),
            orientation: Err("timeout".into()),
        });
        panel.ddi.local = Some("1".into());
        let mut error = None;
        let _ = panel.update(Event::PickImage, &mut error);
        let _ = panel.update(Event::Command(Action::Mount("file.dmg".into())), &mut error);
        assert!(panel.idle() && !panel.can_start_ddi());
        panel.ddi.device = Some(Device {
            version: None,
            mounted: true,
        });
        let _ = panel.update(Event::Ddi(Ddi::Start), &mut error);
        assert!(panel.idle());
        panel.ddi.device.as_mut().unwrap().mounted = false;
        let _ = panel.update(Event::Ddi(Ddi::Start), &mut error);
        assert!(!panel.idle() && panel.ddi.cancel.is_none() && panel.ddi.device.is_none());
        panel.ddi = Default::default();
        panel.ddi.device = Some(Device {
            version: Some("2".into()),
            mounted: true,
        });
        let _ = panel.update(Event::Ddi(Ddi::Confirm("2".into())), &mut error);
        assert!(panel.idle());
        let _ = panel.update(Event::Ddi(Ddi::Ask(Some("2".into()))), &mut error);
        assert!(panel.ddi.confirm.is_some());
        panel.ddi.device.as_mut().unwrap().version = Some("3".into());
        let _ = panel.update(Event::Ddi(Ddi::Confirm("2".into())), &mut error);
        assert!(panel.idle());
        let _ = panel.update(Event::Ddi(Ddi::Ask(None)), &mut error);
        assert!(panel.ddi.confirm.is_none());
    }

    #[test]
    fn icon_error_preserves_process_and_preparation_keeps_partial_results() {
        let mut panel = Monitor::new(Tool::Pairing, Phone("usb".into()), None);
        let mut error = None;
        panel.pending = Some(Action::Status);
        let _ = panel.update(
            Event::Result(Ok(Report::Status {
                pid: Some(42),
                read_only: true,
                icon: Err("SpringBoard".into()),
            })),
            &mut error,
        );
        assert_eq!(panel.process, Some(Some(42)));
        assert!(panel.read_only && error.is_none());
        panel.pending = Some(Action::Prepare);
        let data = Preparation {
            developer: Some(Ok(true)),
            image: Ok(false),
            core: Some(Ok(true)),
            instruments: Err("timeout".into()),
            orientation: Err("timeout".into()),
        };
        let _ = panel.update(Event::Result(Ok(Report::Prepared(data))), &mut error);
        assert!(!panel.read_only && panel.preparation.is_some());
        let _ = panel.update(Event::PickImage, &mut error);
        let _ = panel.update(Event::ImagePicked(None), &mut error);
        assert!(!panel.picking && panel.pending.is_none() && panel.preparation.is_some());
    }

    #[test]
    fn debug_services_keep_partial_results_without_starting_image_management() {
        let mut panel = Monitor::new(Tool::Debug, Phone("usb".into()), None);
        panel.version = Some("27.1".into());
        panel.pending = Some(Action::Prepare);
        let mut error = None;
        let _ = panel.update(
            Event::Result(Ok(Report::Prepared(Preparation {
                developer: Some(Ok(true)),
                image: Ok(true),
                core: Some(Err("timeout".into())),
                instruments: Ok(true),
                orientation: Ok("Portrait"),
            }))),
            &mut error,
        );
        assert!(panel.idle() && !panel.read_only && error.is_none());
        assert_eq!(
            panel.preparation.as_ref().unwrap().orientation,
            Ok("Portrait")
        );
        let _ = panel.update(Event::CloseTools, &mut error);
        assert!(panel.preparation.is_none() && panel.modern());
    }

    #[test]
    fn pairing_and_process_errors_do_not_report_success() {
        let mut panel = Monitor::new(Tool::Pairing, Phone("usb".into()), None);
        let mut error = None;
        panel.pending = Some(Action::Pair);
        let _ = panel.update(Event::Result(Err("denied".into())), &mut error);
        assert!(panel.version.is_none() && panel.pending.is_none());
        assert_eq!(error.as_deref(), Some("denied"));
        panel.pending = Some(Action::Inspect);
        let _ = panel.update(
            Event::Result(Ok(Report::Connected {
                version: "17.0".into(),
                apps: vec![],
            })),
            &mut error,
        );
        assert_eq!(panel.version.as_deref(), Some("17.0"));
        let _ = panel.update(Event::Command(Action::Launch), &mut error);
        assert!(panel.pending.is_none());
        panel.pending = Some(Action::Stop(22));
        panel.set_process(Some(Some(22)));
        let _ = panel.update(Event::Result(Err("disconnected".into())), &mut error);
        assert!(panel.process.is_none());
        assert_eq!(error.as_deref(), Some("disconnected"));
    }
}
