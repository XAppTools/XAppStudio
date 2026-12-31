#![windows_subsystem = "windows"]
mod advanced;
mod console;
mod input;
mod installation;
mod monitor;
mod schedules;
mod screen;
mod updates;
use monitor::{Event as DebugEvent, Monitor, Tool};
mod sdk_dialog;
mod signing;
use signing::{Input, Method, Signing};
mod delivery;
mod explorer;
mod project;
mod update;
mod view;
mod worker;
use advanced::{Advanced, Edit};

use iced::{
    Event, Subscription, Task, keyboard,
    widget::{image, operation},
    window,
};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::Sender,
};
use worker::Job;
use xapp_signer::auth::{TwoFactorAction, TwoFactorRequest};
use xapp_signer::commands::device::debug::personal::Inventory;
use xapp_signer::commands::device::debug::preparation::Profile;
use xapp_signer::commands::{
    account,
    build::{self, BuildArgs, Component, MacSigningMode},
    entitlements::Rights,
    sign::{Phase, SignArgs},
};

const MARK: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/mark.png"));

fn main() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    #[cfg(windows)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--renew-usb")) {
        let result = (|| -> anyhow::Result<()> {
            xapp_signer::i18n::init()?;
            let data = std::env::args()
                .nth(2)
                .ok_or_else(|| anyhow::anyhow!("Missing renewal data"))?;
            tokio::runtime::Runtime::new()?.block_on(xapp_signer::commands::renewal::run(&data))
        })();
        std::process::exit(i32::from(result.is_err()));
    }
    if let Err(e) = xapp_signer::i18n::init() {
        show_error(&format!(
            "{} {e}",
            xapp_signer::tr!("Controlla la lingua nelle impostazioni.")
        ));
    }
    let result = single_instance::SingleInstance::new("xapp-signer-windows");
    if !matches!(&result,Ok(instance) if instance.is_single()) {
        show_error(if result.is_ok() {
            xapp_signer::tr!("XAppStudio è già aperto.")
        } else {
            xapp_signer::tr!("Impossibile inizializzare la finestra.")
        });
        return;
    }
    if let Err(e) = iced::daemon(App::new, App::update, App::view)
        .title(|app: &App, id| {
            if app.consoles.contains_key(&id) {
                xapp_signer::tr!("Diagnostica iOS · XAppStudio").to_string()
            } else {
                "XAppStudio".to_string()
            }
        })
        .theme(|_: &App, _| App::theme())
        .default_font(view::UI_FONT)
        .subscription(App::events)
        .run()
    {
        show_error(&e.to_string());
    }
}
fn open_window(size: iced::Size, minimum: iced::Size) -> (window::Id, Task<window::Id>) {
    let icon = ::image::load_from_memory(MARK)
        .ok()
        .and_then(|i| window::icon::from_rgba(i.to_rgba8().into_raw(), i.width(), i.height()).ok());
    window::open(window::Settings {
        icon,
        size,
        min_size: Some(minimum),
        position: window::Position::Centered,
        exit_on_close_request: false,
        ..Default::default()
    })
}

fn show_error(message: &str) {
    rfd::MessageDialog::new()
        .set_title("XAppStudio")
        .set_description(message)
        .set_level(rfd::MessageLevel::Warning)
        .show();
}

#[derive(Clone, PartialEq, Eq)]
struct Phone(String);
impl std::fmt::Display for Phone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let suffix = self
            .0
            .get(self.0.len().saturating_sub(6)..)
            .unwrap_or_default();
        write!(f, "iOS  ·  …{suffix}")
    }
}

#[derive(Clone)]
struct Preview {
    bundle_ids: std::collections::BTreeSet<String>,
    path: PathBuf,
    title: String,
    id: String,
    icon: Option<image::Handle>,
    digest: [u8; 32],
    rights: Rights,
}

#[derive(Clone)]
enum Msg {
    Developer(view::developer::Event),
    Update(updates::Event),
    Settings,
    Language(xapp_signer::i18n::Language),
    Certificates,
    CertificatesLoaded(account::certificates::Inventory),
    Revoke(account::certificates::Active),
    ConfirmRevocation,
    Schedule(schedules::Event),
    Personal,
    ReadPhone,
    RemoveProfile(Profile),
    ConfirmRemoval,
    Renew(String, String),
    Inventory(Result<Inventory, String>, Vec<PathBuf>),
    UseProfiles(Method),
    Diagnostics,
    Console(window::Id, console::Event),
    Ignore,
    Pairing,
    Mirror,
    Explore,
    FileEvent(explorer::Event),
    Debug(DebugEvent),
    Fullscreen,
    Signing,
    Method(Method),
    Pick(Input),
    Files(Input, Vec<PathBuf>),
    Advanced,
    Edit(Edit),
    Apply,
    ChooseProject,
    TargetName(String),
    Scheme(String),
    Triple(String),
    MacSigning(MacSigningMode),
    MacIdentity(String),
    MacEntitlements(String),
    MacProvision(String),
    MacHardenedRuntime(bool),
    MacTimestamp(bool),
    AppSdk(String),
    AppOutput(String),
    Configuration(String),
    Analyze,
    Analysis(Result<String, String>),
    Project(PathBuf),
    Managed(bool),
    IosPackage(bool),
    IosVersion(String),
    MacosVersion(String),
    PickSdk,
    Setup(sdk_dialog::Event),
    BrowseProject,
    RunBuild,
    Compile,
    Built(Result<String, String>),
    Browse,
    Open(PathBuf),
    Loaded(Preview),
    Hover(bool),
    Clear,
    Refresh,
    Wifi(bool),
    Usb(Result<Vec<Phone>, String>),
    Select(Phone),
    Login,
    RemoteMac(bool),
    Email(String),
    Password(String),
    Submit,
    Logout,
    Account(Result<Option<String>, String>),
    Challenge(TwoFactorRequest, Sender<TwoFactorAction>),
    Code(String),
    Verify,
    Sms(u32),
    Teams(Vec<String>, Sender<usize>),
    Choose(usize),
    Cancel,
    Tab(bool),
    Allow(bool),
    Export,
    Install,
    Confirm(Option<PathBuf>),
    Start,
    Progress(Phase),
    InstallFrame(std::time::Instant),
    Failure(String),
    Done(Option<PathBuf>, Option<Rights>),
    Close(window::Id),
    Dismiss,
}
// Never include the contents of credential fields in UI diagnostics.
impl std::fmt::Debug for Msg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::mem::discriminant(self).fmt(f)
    }
}

#[derive(Default)]
enum Page {
    #[default]
    Home,
    Settings,
    Certificates(
        account::certificates::Inventory,
        Option<account::certificates::Active>,
    ),
    Personal(Option<Inventory>, Vec<PathBuf>),
    RemoveProfile(Inventory, Phone, Profile),
    Monitor(Box<Monitor>),
    Explorer(Box<explorer::Browser>),
    Signing(Signing),
    Advanced(Advanced),
    Project,
    Building,
    Login {
        remote_mac: bool,
    },
    Challenge(TwoFactorRequest, Sender<TwoFactorAction>),
    Team(Vec<String>, Sender<usize>),
    Confirm(Option<PathBuf>),
    Busy(String),
    Cancelling,
    Complete(String),
}

struct Renewal {
    phone: Phone,
    team: String,
    app: String,
}

#[derive(Default)]
struct App {
    developer: view::developer::Panel,
    updates: updates::State,
    update_notice: bool,
    schedules: schedules::Panel,
    renewal: Option<Renewal>,
    primary: Option<window::Id>,
    consoles: std::collections::HashMap<window::Id, console::Console>,
    signing: Signing,
    advanced: Advanced,
    project: BuildArgs,
    sdk_dialog: Option<sdk_dialog::Dialog>,
    sdk_choice: Option<PathBuf>,
    sdk_skipped: bool,
    analysis: Option<String>,
    page: Page,
    email: String,
    password: String,
    code: String,
    account: Option<String>,
    loading_account: bool,
    file: Option<Preview>,
    hover: bool,
    phones: Vec<Phone>,
    wifi: bool,
    selected: Option<Phone>,
    scanning: bool,
    usb_error: Option<String>,
    error: Option<String>,
    allow: bool,
    phase: Option<Phase>,
    installation: Option<installation::Progress>,
}

fn shortcut(
    key: keyboard::Key<&str>,
    modifiers: keyboard::Modifiers,
    repeat: bool,
    status: iced::event::Status,
) -> Option<Msg> {
    use keyboard::{Key, Modifiers, key::Named};
    match key {
        Key::Named(Named::Escape) => Some(Msg::Cancel),
        Key::Named(Named::ArrowLeft) if modifiers == Modifiers::ALT => {
            Some(Msg::FileEvent(explorer::Event::Back))
        }
        Key::Named(Named::ArrowRight) if modifiers == Modifiers::ALT => {
            Some(Msg::FileEvent(explorer::Event::Forward))
        }
        Key::Named(Named::Tab) => Some(Msg::Tab(modifiers.shift())),
        _ if repeat || status == iced::event::Status::Captured => None,
        Key::Character("o" | "O") if modifiers == Modifiers::CTRL => Some(Msg::Browse),
        Key::Named(Named::F5) if modifiers == Modifiers::NONE => Some(Msg::Refresh),
        _ => None,
    }
}

impl App {
    fn new() -> (Self, Task<Msg>) {
        let (id, open) = open_window(iced::Size::new(768., 558.), iced::Size::new(530., 430.));
        let app = Self {
            primary: Some(id),
            loading_account: true,
            scanning: true,
            ..Self::default()
        };
        let mut tasks = vec![
            open.discard(),
            updates::after(30),
            Task::perform(account::selected_email(), |r| {
                Msg::Account(r.map_err(|e| e.to_string()))
            }),
            Task::perform(worker::usb(false), Msg::Usb),
        ];
        if let Some(path) = std::env::args_os().nth(1) {
            tasks.push(Task::done(Msg::Open(path.into())));
        }
        (app, Task::batch(tasks))
    }
    fn events(&self) -> Subscription<Msg> {
        let normal = iced::event::listen_with(|event, status, id| {
            let msg = match event {
                Event::Window(window::Event::FileDropped(path)) => Some(Msg::Open(path)),
                Event::Window(window::Event::FileHovered(_)) => Some(Msg::Hover(true)),
                Event::Window(window::Event::FilesHoveredLeft) => Some(Msg::Hover(false)),
                Event::Window(window::Event::CloseRequested) => Some(Msg::Close(id)),
                Event::Keyboard(keyboard::Event::KeyPressed {
                    key,
                    modifiers,
                    repeat,
                    ..
                }) => shortcut(key.as_ref(), modifiers, repeat, status),
                _ => None,
            }?;
            Some((id, msg))
        })
        .with((self.primary, matches!(self.page, Page::Home)))
        .map(|((primary, home), (id, msg))| {
            if Some(id) == primary {
                match msg {
                    Msg::Browse | Msg::Refresh if !home => Msg::Ignore,
                    _ => msg,
                }
            } else {
                match msg {
                    Msg::Cancel | Msg::Close(_) => Msg::Close(id),
                    _ => Msg::Ignore,
                }
            }
        });
        if self.installation.is_some() {
            return Subscription::batch([
                normal,
                iced::time::every(std::time::Duration::from_millis(16)).map(Msg::InstallFrame),
            ]);
        }
        if self.sdk_dialog.is_none()
            && matches!(&self.page, Page::Monitor(p) if p.tool == Tool::Mirror && p.modern() && p.screen.active())
        {
            let typing = iced::event::listen_with(|event, status, id| {
                if status != iced::event::Status::Ignored {
                    return None;
                }
                let Event::Keyboard(keyboard::Event::KeyPressed {
                    key,
                    text,
                    modifiers,
                    repeat,
                    ..
                }) = event
                else {
                    return None;
                };
                if modifiers.logo()
                    || (modifiers.control() || modifiers.alt())
                        && !(modifiers.control() && modifiers.alt())
                {
                    return None;
                }
                let value = match key.as_ref() {
                    keyboard::Key::Named(keyboard::key::Named::Backspace) => "delete".to_owned(),
                    keyboard::Key::Named(keyboard::key::Named::Enter) if !repeat => {
                        "Return".to_owned()
                    }
                    keyboard::Key::Named(keyboard::key::Named::Space) => " ".to_owned(),
                    keyboard::Key::Named(keyboard::key::Named::ArrowLeft) => "Left".to_owned(),
                    keyboard::Key::Named(keyboard::key::Named::ArrowRight) => "Right".to_owned(),
                    keyboard::Key::Named(keyboard::key::Named::ArrowUp) => "Up".to_owned(),
                    keyboard::Key::Named(keyboard::key::Named::ArrowDown) => "Down".to_owned(),
                    keyboard::Key::Character(_) => {
                        let value = text?;
                        if value.chars().count() != 1 || value.chars().any(char::is_control) {
                            return None;
                        }
                        value.to_string()
                    }
                    _ => return None,
                };
                Some((id, value))
            })
            .with(self.primary)
            .map(|(primary, (id, key))| {
                if Some(id) == primary {
                    screen::message(screen::Event::Key(key))
                } else {
                    Msg::Ignore
                }
            });
            let mut subscriptions = vec![normal, typing];
            if matches!(&self.page, Page::Monitor(p) if p.screen.recording().is_some()) {
                subscriptions.push(
                    iced::time::every(std::time::Duration::from_secs(1)).map(|_| Msg::Ignore),
                );
            }
            Subscription::batch(subscriptions)
        } else {
            normal
        }
    }
    fn busy(&mut self, label: &str) {
        self.error = None;
        self.page = Page::Busy(label.to_owned());
    }
}

#[cfg(test)]
mod tests;
