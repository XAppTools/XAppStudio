//! The SDK prompt belongs to the build flow. Only an explicit action opens Apple.
use super::{App, Msg, Task, build};
use build::sdk::{self, DeviceSdk};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Choose,
    Change,
    Compile,
}
#[derive(Clone)]
pub enum Event {
    Folder,
    Archive,
    Start,
    Use,
    Skip,
    Picked(Option<PathBuf>),
    Progress(String),
    Finished(Result<Option<(DeviceSdk, Option<String>)>, String>),
}
pub struct Dialog {
    pub next: Next,
    pub status: Option<String>,
    pub issue: Option<String>,
    pub selected: Option<DeviceSdk>,
    cancel: Arc<AtomicBool>,
    pub checking: bool,
    saving: bool,
    automatic: bool,
}
impl Dialog {
    fn new(next: Next) -> Self {
        Self {
            next,
            status: None,
            issue: None,
            selected: None,
            cancel: Arc::default(),
            checking: false,
            saving: false,
            automatic: false,
        }
    }
    fn start(&mut self, job: Job) -> Task<Msg> {
        self.checking = matches!(job, Job::Check);
        self.saving = matches!(job, Job::Save(_));
        self.automatic = matches!(job, Job::Install(None));
        self.selected = None;
        self.issue = None;
        self.status = Some(
            if self.checking {
                xapp_signer::tr!("Ricerca dell’SDK…")
            } else {
                xapp_signer::tr!("Preparazione SDK…")
            }
            .into(),
        );
        self.cancel = Arc::default();
        let token = self.cancel.clone();
        let (tx, rx) = futures::channel::mpsc::unbounded();
        std::thread::spawn(move || {
            let report = |s| {
                let _ = tx.unbounded_send(Event::Progress(s));
            };
            let result = job.run(&token, &report).map_err(|e| format!("{e:#}"));
            let _ = tx.unbounded_send(Event::Finished(result));
        });
        Task::run(rx, Event::into_msg)
    }
}
enum Job {
    Check,
    Save(DeviceSdk),
    Select(PathBuf),
    Install(Option<PathBuf>),
}
impl Job {
    fn run(
        self,
        stop: &AtomicBool,
        report: &dyn Fn(String),
    ) -> anyhow::Result<Option<(DeviceSdk, Option<String>)>> {
        let selected = match self {
            Self::Check => return Ok(sdk::current()?.map(|s| (s, None))),
            Self::Save(sdk) => {
                sdk::remember(&sdk)?;
                return Ok(Some((sdk, None)));
            }
            Self::Select(path) => sdk::locate(&path)?,
            Self::Install(path) => sdk::install(path.as_deref(), stop, report)?,
        };
        report(
            xapp_signer::tr!("Verifica di Swift, UIKit, SwiftUI, WidgetKit e HealthKit…").into(),
        );
        let issue = selected.probe().err().map(|e| {
            xapp_signer::tr!("Verifica Swift non riuscita. {e:#}",)
                .lines()
                .take(10)
                .collect::<Vec<_>>()
                .join("\n")
        });
        Ok(Some((selected, issue)))
    }
}
impl Event {
    pub fn into_msg(self) -> Msg {
        Msg::Setup(self)
    }
}

impl App {
    pub fn request_sdk(&mut self, next: Next) -> Task<Msg> {
        let dialog = self.sdk_dialog.insert(Dialog::new(next));
        if next == Next::Change {
            Task::none()
        } else {
            dialog.start(Job::Check)
        }
    }
    pub fn cancel_sdk(&mut self) {
        if let Some(dialog) = self.sdk_dialog.as_mut() {
            if dialog.status.is_some() {
                dialog.cancel.store(true, Ordering::Relaxed);
                dialog.status = Some(xapp_signer::tr!("Annullamento in corso…").into());
            } else {
                self.sdk_dialog = None;
            }
        }
    }
    pub fn setup(&mut self, event: Event) -> Task<Msg> {
        if matches!(event, Event::Skip) && self.requires_sdk_selection() {
            return Task::none();
        }
        let Some(dialog) = self.sdk_dialog.as_mut() else {
            return Task::none();
        };
        let next = dialog.next;
        let selection = match event {
            Event::Progress(text) => {
                if !dialog.cancel.load(Ordering::Relaxed) {
                    dialog.status = Some(text);
                }
                return Task::none();
            }
            Event::Finished(result) => {
                dialog.status = None;
                let resume = dialog.checking || dialog.saving;
                let automatic = std::mem::take(&mut dialog.automatic);
                dialog.checking = false;
                dialog.saving = false;
                if dialog.cancel.load(Ordering::Relaxed) {
                    self.sdk_dialog = None;
                    return Task::none();
                }
                match result {
                    Ok(None) => return Task::none(),
                    Err(error) => {
                        dialog.issue = Some(error);
                        return Task::none();
                    }
                    Ok(Some((sdk, None))) if automatic => return dialog.start(Job::Save(sdk)),
                    Ok(Some((sdk, issue))) if !resume => {
                        dialog.selected = Some(sdk);
                        dialog.issue = issue;
                        return Task::none();
                    }
                    Ok(Some((sdk, _))) => Some(sdk),
                }
            }
            _ if dialog.status.is_some() => return Task::none(),
            Event::Folder | Event::Archive => {
                let archive = matches!(event, Event::Archive);
                return Task::perform(
                    async move {
                        let picker = rfd::AsyncFileDialog::new();
                        let f = if archive {
                            picker
                                .set_title(xapp_signer::tr!("Importa Xcode 26 o 27 di Apple"))
                                .add_filter("Xcode XIP", &["xip"])
                                .pick_file()
                                .await
                        } else {
                            picker
                                .set_title(xapp_signer::tr!(
                                    "Scegli iPhoneOS.sdk, Developer o Xcode.app"
                                ))
                                .pick_folder()
                                .await
                        };
                        f.map(|f| f.path().to_owned())
                    },
                    |path| Event::Picked(path).into_msg(),
                );
            }
            Event::Picked(None) => return Task::none(),
            Event::Picked(Some(path)) => {
                let job = if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("xip"))
                {
                    Job::Install(Some(path))
                } else {
                    Job::Select(path)
                };
                return dialog.start(job);
            }
            Event::Start => return dialog.start(Job::Install(None)),
            Event::Use => {
                let Some(sdk) = dialog.selected.take() else {
                    return Task::none();
                };
                return dialog.start(Job::Save(sdk));
            }
            Event::Skip => None,
        };
        self.sdk_dialog = None;
        self.sdk_skipped = selection.is_none();
        self.sdk_choice = selection.map(|s| s.root);
        self.analysis = None;
        self.error = None;
        if next == Next::Choose {
            return self.update(Msg::BrowseProject);
        }
        self.project.sdk = self.sdk_choice.clone();
        if next == Next::Compile {
            return self.update(Msg::RunBuild);
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Page;
    #[test]
    fn sdk_automatic_setup_pauses_on_swift_error_and_respects_cancellation() {
        let mut app = App::default();
        for cancelled in [false, true] {
            let mut dialog = Dialog::new(Next::Change);
            dialog.automatic = true;
            dialog.cancel.store(cancelled, Ordering::Relaxed);
            app.sdk_dialog = Some(dialog);
            let sdk = DeviceSdk {
                root: "iPhoneOS26.6.sdk".into(),
                version: "26.6".into(),
            };
            let issue = (!cancelled).then(|| "Swift".to_owned());
            let _ = app.setup(Event::Finished(Ok(Some((sdk, issue)))));
            if cancelled {
                assert!(app.sdk_dialog.is_none());
            } else {
                let d = app.sdk_dialog.as_ref().unwrap();
                assert_eq!(d.issue.as_deref(), Some("Swift"));
                assert_eq!(d.selected.as_ref().unwrap().version, "26.6");
            }
            assert!(app.sdk_choice.is_none());
        }
    }

    #[test]
    fn dotnet_ipa_requires_an_sdk_even_after_skipping_project_setup() {
        let mut app = App {
            sdk_skipped: true,
            ..App::default()
        };
        let _ = app.update(Msg::Project("App.csproj".into()));
        assert!(!app.needs_sdk_lookup());
        let _ = app.update(Msg::IosPackage(true));
        assert!(app.needs_sdk_lookup());
        app.sdk_dialog = Some(Dialog::new(Next::Compile));
        let _ = app.update(Event::Finished(Ok(None)).into_msg());
        let _ = app.update(Event::Skip.into_msg());
        assert!(app.sdk_dialog.is_some() && matches!(app.page, Page::Project));
        let _ = app.update(Msg::Cancel);
        assert!(app.sdk_dialog.is_none() && app.needs_sdk_lookup());

        let _ = app.update(Msg::PickSdk);
        let sdk = DeviceSdk {
            root: "iPhoneOS27.3.sdk".into(),
            version: "27.3".into(),
        };
        app.sdk_dialog.as_mut().unwrap().saving = true;
        let _ = app.update(Event::Finished(Ok(Some((sdk.clone(), None)))).into_msg());
        assert_eq!(app.project.sdk.as_ref(), Some(&sdk.root));
        assert!(!app.needs_sdk_lookup() && !app.sdk_skipped);
        let _ = app.update(Msg::IosPackage(false));
        let _ = app.update(Msg::Managed(true));
        assert!(app.project.sdk.is_none() && !app.needs_sdk_lookup());
        let _ = app.update(Msg::IosPackage(true));
        assert_eq!(app.project.sdk, Some(sdk.root));
        assert!(app.project.ios_version.is_none());
    }

    #[test]
    fn sdk_prompt_preserves_the_project_and_skips_non_native_targets() {
        let mut app = App {
            sdk_dialog: Some(Dialog::new(Next::Choose)),
            ..App::default()
        };
        assert!(app.sdk_dialog.is_some());
        let _ = app.update(Event::Finished(Ok(None)).into_msg());
        let _ = app.update(Event::Skip.into_msg());
        let _ = app.update(Msg::Project("Demo.xcodeproj".into()));
        assert!(app.project.sdk.is_none() && app.sdk_skipped);
        let _ = app.update(Msg::PickSdk);
        let _ = app.update(Msg::Cancel);
        assert!(app.sdk_dialog.is_none() && matches!(app.page, Page::Project));
        let _ = app.update(Msg::PickSdk);
        let path = PathBuf::from("iPhoneOS27.3.sdk");
        let sdk = DeviceSdk {
            root: path.clone(),
            version: "27.3".into(),
        };
        let _ = app.update(Event::Finished(Ok(Some((sdk, None)))).into_msg());
        assert!(app.sdk_dialog.as_ref().unwrap().selected.is_some());
        // Simulate the asynchronous completion without writing a real user preference.
        app.sdk_dialog.as_mut().unwrap().saving = true;
        let saved = app.sdk_dialog.as_mut().unwrap().selected.take().unwrap();
        let _ = app.update(Event::Finished(Ok(Some((saved.clone(), None)))).into_msg());
        assert_eq!(app.project.sdk, Some(path.clone()));
        let _ = app.update(Msg::Project("App.csproj".into()));
        assert!(app.project.sdk.is_none());
        let _ = app.update(Msg::Project("Demo.xcworkspace".into()));
        assert_eq!(app.project.sdk, Some(path.clone()));
        let mut next = App::default();
        let mut dialog = Dialog::new(Next::Choose);
        dialog.checking = true;
        next.sdk_dialog = Some(dialog);
        let _ = next.update(Event::Finished(Ok(Some((saved, None)))).into_msg());
        assert!(next.sdk_dialog.is_none());
        assert_eq!(next.sdk_choice, Some(path));
    }
}
