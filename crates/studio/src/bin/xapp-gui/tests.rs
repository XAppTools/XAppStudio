use super::*;
use std::sync::mpsc;

#[test]
fn install_animation_requires_success_and_stops_on_failure() {
    use std::time::{Duration, Instant};
    let mut app = App::default();
    app.busy("USB");
    let _ = app.update(Msg::Progress(Phase::Installing(100)));
    let _ = app.update(Msg::InstallFrame(Instant::now() + Duration::from_secs(1)));
    assert_eq!(app.installation.as_ref().unwrap().value, 99.);
    let _ = app.update(Msg::Failure("USB".into()));
    assert!(app.installation.is_none() && app.phase.is_none());
    assert!(matches!(app.page, Page::Home));

    app.busy("USB");
    let _ = app.update(Msg::Progress(Phase::Installing(25)));
    let _ = app.update(Msg::Done(None, None));
    assert!(matches!(app.page, Page::Busy(_)));
    let _ = app.update(Msg::InstallFrame(Instant::now() + Duration::from_secs(1)));
    assert!(matches!(app.page, Page::Complete(_)));
    assert!(app.installation.is_none() && app.phase.is_none());
}

#[test]
fn certificates_require_selection_confirmation_and_same_account() {
    use account::certificates::{Active, Inventory};
    let email = "test@example.invalid".to_owned();
    let entry = Active {
        id: "A".into(),
        serial: "01".into(),
        name: "Test".into(),
        machine: None,
        expires: std::time::UNIX_EPOCH.into(),
    };
    let mut app = App {
        account: Some(email.clone()),
        page: Page::Busy(String::new()),
        ..App::default()
    };
    let _ = app.update(Msg::CertificatesLoaded(Inventory {
        email,
        team: "TEST".into(),
        entries: vec![entry.clone()],
        revoked: None,
    }));
    let _ = app.update(Msg::ConfirmRevocation);
    assert!(matches!(app.page, Page::Certificates(_, None)));
    let _ = app.update(Msg::Revoke(entry.clone()));
    assert!(matches!(app.page, Page::Certificates(_, Some(_))));
    let _ = app.update(Msg::Cancel);
    assert!(matches!(app.page, Page::Certificates(_, None)));
    let _ = app.update(Msg::Revoke(entry));
    app.account = Some("other@example.invalid".into());
    let _ = app.update(Msg::ConfirmRevocation);
    assert!(matches!(app.page, Page::Certificates(_, Some(_))));
    let _ = app.update(Msg::Cancel);
    let _ = app.update(Msg::Cancel);
    assert!(matches!(app.page, Page::Home));
}

fn personal_inventory() -> Inventory {
    let mut inventory = Inventory::default();
    let team = inventory.teams.entry("TEST".into()).or_default();
    team.active_ids.insert("com.example.app".into());
    team.profiles
        .push(xapp_signer::commands::device::debug::personal::Entry {
            profile: None,
            app: "com.example.app".into(),
            certificates: vec!["A".repeat(64)],
            expires: std::time::SystemTime::now() + std::time::Duration::from_secs(86400),
            covers_device: Some(true),
        });
    inventory
}

#[test]
fn settings_schedule_requires_apple_and_explicit_logon_consent() {
    use schedules::{Change, Event};
    let mut app = App {
        primary: Some(window::Id::unique()),
        ..App::default()
    };
    for msg in [
        Msg::Loaded(package()),
        Msg::Usb(Ok(vec![Phone("1234".into())])),
        Msg::Settings,
        Msg::Schedule(Event::Add),
    ] {
        let _ = app.update(msg);
    }
    assert!(app.schedules.pending.is_none());
    app.account = Some("test@example.invalid".into());
    let size = iced::Size::new(768., 720.);
    let actions = click_view(&app, size, |labels| [labels["Attiva…"]]);
    assert!(matches!(actions.as_slice(), [Msg::Schedule(Event::Add)]));
    for action in actions {
        let _ = app.update(action);
    }
    assert!(matches!(
        app.schedules.pending,
        Some(Change::Add { logon: false, .. })
    ));
    let _ = app.update(Msg::Schedule(Event::Logon(true)));
    assert!(
        matches!(&app.schedules.pending, Some(Change::Add { ipa, phone, logon: true, .. })
        if ipa == &package().path && phone.0 == "1234")
    );
    let _ = app.update(Msg::Schedule(Event::Cancel));
    assert!(app.schedules.pending.is_none() && !app.schedules.busy);
    app.signing.method = Method::Original;
    assert!(!app.can_schedule());
    let list = serde_json::from_str(r#"[{"name":"XApp Signer - 123456789ABC","device":"1234","ipa":"example.ipa","enabled":true,"next":"01/01/2030","logon":true,"result":0}]"#).unwrap();
    let _ = app.update(Msg::Schedule(Event::Loaded(Ok(list))));
    let _ = app.update(Msg::Schedule(Event::Remove("unknown".into())));
    assert!(app.schedules.pending.is_none());
    let _ = app.update(Msg::Schedule(Event::Remove(
        "XApp Signer - 123456789ABC".into(),
    )));
    assert!(matches!(app.schedules.pending, Some(Change::Remove(_))));
    assert!(!app.schedules.busy);
    let _ = app.update(Msg::Cancel);
    let _ = app.update(Msg::Settings);
    assert!(app.schedules.pending.is_none());
    let actions = click_view(&app, size, |labels| [labels["Elimina…"]]);
    assert!(
        matches!(actions.as_slice(), [Msg::Schedule(Event::Remove(name))] if name == "XApp Signer - 123456789ABC")
    );
}

#[test]
fn personal_removal_confirms_the_selected_usb_profile_and_preserves_list_on_cancel() {
    let mut app = App::default();
    let _ = app.update(Msg::Usb(Ok(vec![Phone("device".into())])));
    let mut data = personal_inventory();
    let entries = &mut data.teams.get_mut("TEST").unwrap().profiles;
    let target = Profile {
        app: "PREFIX.com.example.app".into(),
        uuid: "00000000-0000-4000-8000-000000000001".into(),
        expiry: "2030-01-02T00:00:00Z".into(),
    };
    entries[0].profile = Some(Profile {
        uuid: "00000000-0000-4000-8000-000000000002".into(),
        ..target.clone()
    });
    entries.push(entries[0].clone());
    entries[1].profile = Some(target.clone());
    for (usb, unreadable) in [(false, 0), (true, 1), (true, 0)] {
        data.usb = usb;
        data.unreadable = unreadable;
        let _ = app.update(Msg::Inventory(Ok(data.clone()), vec![]));
        let _ = app.update(Msg::RemoveProfile(target.clone()));
        if !usb || unreadable != 0 {
            assert!(matches!(app.page, Page::Personal(..)));
        }
    }
    assert!(matches!(&app.page, Page::RemoveProfile(_, _, p) if p == &target));
    let _ = app.update(Msg::Cancel);
    assert!(matches!(&app.page, Page::Personal(Some(d), _) if d.teams["TEST"].profiles.len() == 2));
}

#[test]
fn personal_usb_renewal_binds_team_device_and_reviewed_package() {
    let mut app = App::default();
    app.account = Some("test@example.invalid".into());
    let mut data = personal_inventory();
    data.usb = true;
    let installed = "com.example.app.TEST";
    data.teams
        .get_mut("TEST")
        .unwrap()
        .installed
        .insert(installed.into());
    for msg in [
        Msg::Usb(Ok(vec![Phone("device".into())])),
        Msg::Inventory(Ok(data), vec![]),
        Msg::Renew("TEST".into(), installed.into()),
    ] {
        let _ = app.update(msg);
    }
    assert!(app.renewal.is_some() && !app.can_install());
    let mut other = package();
    other.id = "unrelated".into();
    let _ = app.update(Msg::Loaded(other));
    assert!(!app.can_install());
    for id in ["com.example.app", installed] {
        let mut ipa = package();
        ipa.id = id.into();
        let _ = app.update(Msg::Loaded(ipa));
        let _ = app.update(Msg::Install);
        assert!(matches!(app.page, Page::Confirm(None)));
        let args = app.request(None).unwrap();
        assert_eq!(args.bundle_identifier.as_deref(), Some(installed));
        assert_eq!(args.renewal_team.as_deref(), Some("TEST"));
        assert_eq!(args.udid.as_deref(), Some("device"));
        let _ = app.update(Msg::Cancel);
    }
    let _ = app.update(Msg::Select(Phone("other".into())));
    assert!(!app.can_install());
    let _ = app.update(Msg::Cancel);
    assert!(app.renewal.is_none());
}

#[test]
fn personal_renewal_requires_local_credentials_and_confirmation() {
    let mut app = App::default();
    for msg in [
        Msg::Loaded(package()),
        Msg::Usb(Ok(vec![Phone("device".into())])),
        Msg::Personal,
        Msg::Signing,
        Msg::Install,
    ] {
        let _ = app.update(msg);
    }
    assert!(matches!(app.page, Page::Personal(..)));
    let inventory = personal_inventory();
    let paths = vec![PathBuf::from("app.mobileprovision")];
    for msg in [
        Msg::Inventory(Ok(inventory.clone()), paths.clone()),
        Msg::UseProfiles(Method::P12),
        Msg::Files(Input::Archive, vec!["test.p12".into()]),
        Msg::Apply,
        Msg::Personal,
        Msg::Inventory(Ok(inventory), paths),
        Msg::Install,
    ] {
        let _ = app.update(msg);
    }
    assert!(matches!(app.page, Page::Confirm(None)));
    let args = app.request(None).unwrap();
    assert!(!args.apple_id && args.register_and_install && args.p12.is_some());
    let mut usb = personal_inventory();
    usb.usb = true;
    usb.teams
        .get_mut("TEST")
        .unwrap()
        .installed
        .insert(package().id);
    let mut wrong = personal_inventory();
    let team = wrong.teams.remove("TEST").unwrap();
    wrong.teams.insert("OTHER".into(), team);
    let _ = app.update(Msg::Cancel);
    let _ = app.update(Msg::Inventory(Ok(usb), vec![]));
    let _ = app.update(Msg::Renew("TEST".into(), package().id));
    let paths = app.signing.profiles.clone();
    let _ = app.update(Msg::Inventory(Ok(wrong), paths.clone()));
    assert!(matches!(app.page, Page::Home) && app.error.is_some());
    let _ = app.update(Msg::Inventory(Ok(personal_inventory()), paths));
    assert!(matches!(app.page, Page::Confirm(None)));
    assert_eq!(args.udid.as_deref(), Some("device"));
    assert!(app.phase.is_none());
}

pub(super) fn click_view<const N: usize>(
    app: &App,
    size: iced::Size,
    targets: impl FnOnce(&std::collections::HashMap<String, iced::Point>) -> [iced::Point; N],
) -> Vec<Msg> {
    use iced::{
        Point, Rectangle, Size,
        advanced::{
            Layout, Shell, clipboard,
            layout::Limits,
            widget::{Id, Operation, Tree},
        },
        mouse::{Button, Cursor, Event as Mouse},
    };
    #[derive(Default)]
    struct Labels(std::collections::HashMap<String, Point>);
    impl Operation for Labels {
        fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
            visit(self);
        }
        fn text(&mut self, _: Option<&Id>, bounds: Rectangle, text: &str) {
            self.0.insert(text.to_owned(), bounds.center());
        }
    }

    let renderer = iced::Renderer::new(view::UI_FONT, iced::Pixels(16.));
    let mut view = app.view(app.primary.unwrap());
    let mut tree = Tree::new(view.as_widget());
    let layout = view
        .as_widget_mut()
        .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
    let mut labels = Labels::default();
    view.as_widget_mut()
        .operate(&mut tree, Layout::new(&layout), &renderer, &mut labels);
    let viewport = Rectangle::with_size(size);
    let mut messages = Vec::new();
    for point in targets(&labels.0) {
        assert!(viewport.contains(point), "{point:?} outside {size:?}");
        for event in [
            Mouse::ButtonPressed(Button::Left),
            Mouse::ButtonReleased(Button::Left),
        ] {
            view.as_widget_mut().update(
                &mut tree,
                &Event::Mouse(event),
                Layout::new(&layout),
                Cursor::Available(point),
                &renderer,
                &mut clipboard::Null,
                &mut Shell::new(&mut messages),
                &viewport,
            );
        }
    }
    messages
}

#[test]
fn home_language_settings() {
    use xapp_signer::i18n::{self, Language};
    // Isolate both the process-wide language and the user data directory.
    if std::env::var_os("XAPP_LANGUAGE_TEST_ROOT").is_none() {
        let temp = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::home_language_settings"])
            .env("XAPP_LANGUAGE_TEST_ROOT", temp.path())
            .env("LOCALAPPDATA", temp.path())
            .env("XDG_CONFIG_HOME", temp.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(temp.path().join("XAppSigner/language.txt").is_file());
        return;
    }
    let root = PathBuf::from(std::env::var_os("XAPP_LANGUAGE_TEST_ROOT").unwrap());
    assert_eq!(
        xapp_signer::get_data_path().unwrap(),
        root.join("XAppSigner")
    );
    let mut app = App {
        primary: Some(window::Id::unique()),
        ..App::default()
    };
    for (lang, login) in Language::ALL.into_iter().zip([
        "Accedi",
        "Sign in",
        "Iniciar sesión",
        "Se connecter",
        "登录",
        "サインイン",
    ]) {
        for size in [iced::Size::new(530., 430.), iced::Size::new(768., 558.)] {
            let messages = click_view(&app, size, |labels| {
                [labels[if cfg!(windows) { "\u{e713}" } else { "⚙" }]]
            });
            assert!(
                matches!(messages.as_slice(), [Msg::Settings]),
                "{lang} {size:?}"
            );
            let _ = app.update(Msg::Settings);
            assert!(matches!(app.page, Page::Settings));
            let _ = app.update(Msg::Language(lang));
            assert_eq!(i18n::current(), lang);
            assert!(app.error.is_none());
            let back = click_view(&app, size, |labels| {
                assert!(labels.contains_key(xapp_signer::tr!("Lingua")));
                [labels["←"]]
            });
            assert!(matches!(back.as_slice(), [Msg::Cancel]));
            let _ = app.update(Msg::Cancel);
            let messages = click_view(&app, size, |labels| [labels[login]]);
            assert!(
                matches!(messages.as_slice(), [Msg::Login]),
                "{lang} {size:?}"
            );
        }
    }
}

#[test]
fn home_setup_actions_are_visible_without_scrolling() {
    let app = App {
        primary: Some(window::Id::unique()),
        ..App::default()
    };
    for (size, method) in [
        (iced::Size::new(530., 430.), "Metodo…"),
        (iced::Size::new(768., 558.), "Metodo di firma…"),
    ] {
        let messages = click_view(&app, size, |labels| {
            [
                labels["Sfoglia IPA…"],
                labels["Compila progetto"],
                labels[method],
                labels["Personal Team"],
                labels["Accedi"],
                labels["Aggiorna"],
            ]
        });
        assert!(
            matches!(
                messages.as_slice(),
                [
                    Msg::Browse,
                    Msg::ChooseProject,
                    Msg::Signing,
                    Msg::Personal,
                    Msg::Login,
                    Msg::Refresh
                ]
            ),
            "{size:?}"
        );
    }
}

#[test]
fn home_usb_tools_require_a_selected_device() {
    let mut app = App {
        primary: Some(window::Id::unique()),
        ..App::default()
    };
    let toolbar = |app: &App| {
        click_view(app, iced::Size::new(768., 558.), |labels| {
            [
                labels["Diagnostica"],
                labels["Pairing"],
                labels["Schermo"],
                labels["File"],
            ]
        })
    };
    assert!(toolbar(&app).is_empty());
    let _ = app.update(Msg::Usb(Ok(vec![Phone("device".into())])));
    assert!(matches!(
        toolbar(&app).as_slice(),
        [Msg::Diagnostics, Msg::Pairing, Msg::Mirror, Msg::Explore]
    ));
}

#[test]
fn home_loaded_package_keeps_file_account_and_permission_controls_together() {
    let app = App {
        primary: Some(window::Id::unique()),
        account: Some("user@example.org".into()),
        file: Some(package()),
        ..App::default()
    };
    let messages = click_view(&app, iced::Size::new(768., 558.), |labels| {
        [
            labels["Cambia"],
            labels["Rimuovi"],
            labels["Compila progetto"],
            labels["Certificati"],
            labels["Disconnetti"],
            labels["Opzioni avanzate"],
            labels["Esporta IPA firmata"],
            labels["Firma e installa"],
        ]
    });
    assert!(matches!(
        messages.as_slice(),
        [
            Msg::Browse,
            Msg::Clear,
            Msg::ChooseProject,
            Msg::Certificates,
            Msg::Logout,
            Msg::Advanced,
            Msg::Export
        ]
    ));
}

#[test]
fn home_signing_dialog_keeps_choices_and_actions_visible_with_many_profiles() {
    let app = App {
        primary: Some(window::Id::unique()),
        page: Page::Signing(Signing {
            method: Method::P12,
            cert: Some("example.p12".into()),
            profiles: (0..20)
                .map(|i| format!("profile-{i}.mobileprovision").into())
                .collect(),
            ..Signing::default()
        }),
        ..App::default()
    };
    let messages = click_view(&app, iced::Size::new(530., 430.), |labels| {
        [
            labels["Apple ID"],
            labels["PEM"],
            labels["P12"],
            labels["Adhoc"],
            labels["No Modify"],
            labels["Annulla"],
            labels["Applica"],
        ]
    });
    assert!(matches!(
        messages.as_slice(),
        [
            Msg::Method(Method::Apple),
            Msg::Method(Method::Pem),
            Msg::Method(Method::P12),
            Msg::Method(Method::Adhoc),
            Msg::Method(Method::Original),
            Msg::Cancel,
            Msg::Apply
        ]
    ));
}

#[test]
fn home_delivery_buttons_stay_clickable_at_small_and_default_sizes() {
    use iced::{Point, Size};
    let app = App {
        primary: Some(window::Id::unique()),
        account: Some("user@example.org".into()),
        selected: Some(Phone("device".into())),
        phones: vec![Phone("device".into())],
        file: Some(package()),
        error: Some("Long message\n".repeat(20)),
        ..App::default()
    };
    for size in [Size::new(530., 430.), Size::new(768., 558.)] {
        let messages = click_view(&app, size, |_| {
            [0.25, 0.75].map(|fraction| Point::new(size.width * fraction, size.height - 34.))
        });
        assert!(matches!(messages.as_slice(), [Msg::Export, Msg::Install]));
    }
}

#[test]
fn home_shortcuts_ignore_repeats_and_captured_keys() {
    use iced::event::Status;
    use keyboard::{Key, Modifiers, key::Named};
    for (key, modifiers, expected) in [
        (Key::Character("o"), Modifiers::CTRL, Msg::Browse),
        (Key::Named(Named::F5), Modifiers::NONE, Msg::Refresh),
    ] {
        let msg = shortcut(key.clone(), modifiers, false, Status::Ignored).unwrap();
        assert_eq!(
            std::mem::discriminant(&msg),
            std::mem::discriminant(&expected)
        );
        assert!(shortcut(key.clone(), modifiers, true, Status::Ignored).is_none());
        assert!(shortcut(key.clone(), modifiers, false, Status::Captured).is_none());
        assert!(shortcut(key, modifiers | Modifiers::ALT, false, Status::Ignored).is_none());
    }
    assert!(shortcut(Key::Character("o"), Modifiers::NONE, false, Status::Ignored).is_none());
}

#[test]
fn dropped_projects_use_the_picker_rules_and_keep_the_reviewed_package() {
    let mut app = App::default();
    let _ = app.update(Msg::Loaded(package()));
    for (source, component) in [
        ("App.CSPROJ", None),
        ("App.sln", None),
        ("App.slnx", None),
        ("Cargo.toml", Some(Component::Rust)),
        ("Main.SWIFT", Some(Component::Swift)),
        ("Package.swift", None),
        ("xtool.yml", None),
        ("xapp.json", None),
    ] {
        app.sdk_skipped = true;
        app.sdk_choice = Some("old.sdk".into());
        assert_eq!(app.update(Msg::Open(source.into())).units(), 0);
        assert!(matches!(app.page, Page::Project));
        assert_eq!(app.project.project, Path::new(source));
        assert_eq!(app.project.component, component);
        assert!(app.project.sdk.is_none() && !app.sdk_skipped && app.sdk_choice.is_none());
        assert_eq!(app.file.as_ref().unwrap().path, Path::new("example.ipa"));
        let _ = app.update(Msg::Cancel);
    }
}

#[test]
fn unsupported_inputs_keep_the_current_ipa_options_and_project() {
    let mut app = App::default();
    let _ = app.update(Msg::Loaded(package()));
    let _ = app.update(Msg::Allow(true));
    app.advanced.name = "Demo".into();
    for file in ["settings.json", "config.toml", "test.yml", "photo.png"] {
        let _ = app.update(Msg::Hover(true));
        assert_eq!(app.update(Msg::Open(file.into())).units(), 0);
        assert!(matches!(app.page, Page::Home) && app.error.is_some() && !app.hover);
        assert_eq!(app.file.as_ref().unwrap().digest, [42; 32]);
        assert_eq!(app.advanced.name, "Demo");
        assert!(app.allow);
    }
    let _ = app.update(Msg::Project("Demo.xcodeproj".into()));
    let _ = app.update(Msg::TargetName("Target".into()));
    let _ = app.update(Msg::Project("config.json".into()));
    assert!(app.error.is_some() && matches!(app.page, Page::Project));
    assert_eq!(app.project.project, Path::new("Demo.xcodeproj"));
    assert_eq!(app.project.target.as_deref(), Some("Target"));
    let _ = app.update(Msg::Cancel);
    let _ = app.update(Msg::Loaded(package()));
    assert!(!app.allow && app.advanced.name.is_empty());
}

#[test]
fn dropping_a_workspace_only_prepares_the_build() {
    let mut app = App::default();
    let _ = app.update(Msg::Open("App.xcworkspace".into()));
    assert!(matches!(app.page, Page::Project));
    let _ = app.update(Msg::TargetName("WidgetHost".into()));
    let _ = app.update(Msg::Analysis(Ok("App".into())));
    assert!(app.analysis.is_some());
    let _ = app.update(Msg::Configuration("Debug".into()));
    assert!(app.analysis.is_none());
    assert_eq!(app.project.target.as_deref(), Some("WidgetHost"));
    let _ = app.update(Msg::Project("Other.xcodeproj".into()));
    assert!(app.project.target.is_none() && app.project.configuration.is_none());
}

#[test]
fn project_triple_switches_sdk_and_output_without_changing_device_preferences() {
    let mut app = App {
        sdk_choice: Some("iPhoneOS.sdk".into()),
        ..App::default()
    };
    let _ = app.update(Msg::Project("Daily.xcodeproj".into()));
    let _ = app.update(Msg::Scheme("Daily".into()));
    let _ = app.update(Msg::Triple("arm64-apple-macosx13.0".into()));
    assert!(app.project.sdk.is_none() && !app.needs_sdk_lookup());
    let _ = app.update(Msg::AppSdk("MacOSX.sdk".into()));
    let _ = app.update(Msg::AppOutput("Daily.app".into()));
    assert_eq!(app.project.output.as_deref(), Some(Path::new("Daily.app")));
    let _ = app.update(Msg::MacSigning(MacSigningMode::AdHoc));
    let _ = app.update(Msg::MacHardenedRuntime(true));
    let _ = app.update(Msg::MacosVersion("13.0".into()));
    assert_eq!(app.project.macos_version.as_deref(), Some("13.0"));
    assert_eq!(app.project.mac_signing, MacSigningMode::AdHoc);
    let _ = app.update(Msg::Triple(String::new()));
    assert_eq!(app.project.sdk, app.sdk_choice);
    assert!(app.project.output.is_none());
    assert!(app.project.macos_version.is_none() && !app.project.mac_hardened_runtime);
    assert_eq!(app.project.mac_signing, MacSigningMode::Unsigned);
    assert_eq!(app.project.scheme.as_deref(), Some("Daily"));
}

#[test]
fn project_selection_does_not_build_or_select_a_package() {
    let mut app = App {
        sdk_choice: Some("iPhoneOS.sdk".into()),
        ..App::default()
    };
    let _ = app.update(Msg::Project("test.csproj".into()));
    assert!(matches!(app.page, Page::Project));
    assert!(app.project.component.is_none() && app.project.sdk.is_none());
    let _ = app.update(Msg::IosPackage(true));
    assert_eq!(app.project.component, Some(Component::Ios));
    assert_eq!(app.project.sdk, app.sdk_choice);
    let _ = app.update(Msg::IosPackage(false));
    assert!(app.project.component.is_none() && app.project.sdk.is_none());
    assert!(app.sdk_choice.is_some());
    app.page = Page::Building;
    let _ = app.update(Msg::Cancel);
    assert!(matches!(app.page, Page::Building));
    let _ = app.update(Msg::Built(Err("SDK".into())));
    assert!(matches!(app.page, Page::Project));
    assert_eq!(app.error.as_deref(), Some("SDK"));
    app.page = Page::Building;
    let _ = app.update(Msg::Built(Ok("test.dll".into())));
    assert!(matches!(app.page, Page::Complete(_)));
    assert!(app.file.is_none() && !app.ready());
}

fn package() -> Preview {
    Preview {
        bundle_ids: ["com.example.app".to_owned()].into(),
        path: "example.ipa".into(),
        title: "Example".into(),
        id: "com.example.app".into(),
        icon: None,
        digest: [42; 32],
        rights: Rights {
            multicast: true,
            ..Default::default()
        },
    }
}

#[test]
fn advanced_options_are_reviewed_per_package_and_used_for_both_actions() {
    let mut app = App::default();
    let mut preview = package();
    preview.rights = Rights::default();
    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("Sample.dylib");
    let framework = dir.path().join("Example.framework");
    std::fs::write(&library, []).unwrap();
    std::fs::create_dir(&framework).unwrap();
    let paths = vec![library, framework];
    for msg in [
        Msg::Loaded(preview),
        Msg::Account(Ok(Some("user@example.org".into()))),
        Msg::Usb(Ok(vec![Phone("device".into())])),
        Msg::Advanced,
        Msg::Edit(Edit::Name("  Demo  ".into())),
        Msg::Edit(Edit::Version("1..2".into())),
        Msg::Apply,
    ] {
        let _ = app.update(msg);
    }
    assert!(app.error.is_some() && matches!(app.page, Page::Advanced(_)));
    assert!(app.advanced.changes().is_empty());
    for msg in [
        Msg::Edit(Edit::Version("1.2.3".into())),
        Msg::Edit(Edit::Icon(Some("icon.png".into()))),
        Msg::Edit(Edit::Sharing(true)),
        Msg::Edit(Edit::Add(paths.clone())),
        Msg::Edit(Edit::Add(paths.clone())),
        Msg::Apply,
        Msg::Advanced,
        Msg::Edit(Edit::Reset),
        Msg::Cancel,
    ] {
        let _ = app.update(msg);
    }
    assert_eq!(app.advanced.change_count(), 6);
    assert_eq!(app.advanced.change_count(), app.advanced.changes().len());
    for output in [None, Some("result.ipa".into())] {
        let args = app.request(output).unwrap();
        assert_eq!(args.name.as_deref(), Some("Demo"));
        assert_eq!(args.version.as_deref(), Some("1.2.3"));
        assert_eq!(args.icon, Some("icon.png".into()));
        assert!(args.file_sharing);
        assert_eq!(args.tweaks.as_ref(), Some(&paths));
    }
    let _ = app.update(Msg::Advanced);
    let _ = app.update(Msg::Edit(Edit::Remove(0)));
    let _ = app.update(Msg::Edit(Edit::Icon(None)));
    let _ = app.update(Msg::Apply);
    let args = app.request(None).unwrap();
    assert!(args.icon.is_none());
    assert_eq!(args.tweaks.as_deref(), Some(&paths[1..]));
    let _ = app.update(Msg::Signing);
    let _ = app.update(Msg::Method(Method::Original));
    let _ = app.update(Msg::Apply);
    let original = app.request(None).unwrap();
    assert!(original.no_modify && original.tweaks.is_none() && !original.file_sharing);
    assert!(original.name.is_none() && original.version.is_none());
    let _ = app.update(Msg::Signing);
    let _ = app.update(Msg::Method(Method::Apple));
    let _ = app.update(Msg::Apply);
    let _ = app.update(Msg::Loaded(package()));
    assert!(app.advanced.changes().is_empty());
    let _ = app.update(Msg::Advanced);
    let _ = app.update(Msg::Edit(Edit::Add(paths)));
    let _ = app.update(Msg::Apply);
    assert!(app.error.is_some() && app.advanced.tweaks.is_empty());
}

#[test]
fn signing_dialog_commits_complete_inputs_and_isolates_each_method() {
    let mut app = App::default();
    let _ = app.update(Msg::Loaded(package()));
    let _ = app.update(Msg::Usb(Ok(vec![Phone("device".into())])));
    let _ = app.update(Msg::Signing);
    let _ = app.update(Msg::Method(Method::Pem));
    let _ = app.update(Msg::Files(Input::Cert, vec!["cert.pem".into()]));
    let _ = app.update(Msg::Files(Input::Key, vec!["key.pem".into()]));
    let _ = app.update(Msg::Apply);
    assert!(matches!(app.page, Page::Signing(_)));
    let profiles: Vec<PathBuf> = vec![
        "app.mobileprovision".into(),
        "widget.mobileprovision".into(),
    ];
    let _ = app.update(Msg::Files(Input::Profiles, profiles.clone()));
    let _ = app.update(Msg::Apply);
    let args = app.request(None).unwrap();
    assert_eq!(
        args.pem_files.unwrap(),
        vec![PathBuf::from("cert.pem"), PathBuf::from("key.pem")]
    );
    assert_eq!(args.provisioning_files, profiles);
    assert!(args.preserve_capabilities && !args.apple_id && args.register_and_install);
    let _ = app.update(Msg::Signing);
    let _ = app.update(Msg::Method(Method::P12));
    let _ = app.update(Msg::Cancel);
    assert!(app.signing.method == Method::Pem);
    for msg in [
        Msg::Signing,
        Msg::Method(Method::P12),
        Msg::Files(Input::Archive, vec!["cert.pfx".into()]),
        Msg::Files(Input::Profiles, profiles),
        Msg::Apply,
    ] {
        let _ = app.update(msg);
    }
    let args = app.request(Some("out.ipa".into())).unwrap();
    assert_eq!(args.p12.unwrap().path, PathBuf::from("cert.pfx"));
    assert!(args.pem_files.is_none() && !args.apple_id);
    let _ = app.update(Msg::Confirm(None));
    let _ = app.update(Msg::Password("secret".into()));
    assert!(!app.password.is_empty());
    let _ = app.update(Msg::Cancel);
    assert!(app.password.is_empty());
    app.advanced.name = "Other".into();
    for method in [Method::Adhoc, Method::Original] {
        for msg in [Msg::Signing, Msg::Method(method), Msg::Apply] {
            let _ = app.update(msg);
        }
        let args = app.request(Some("out.ipa".into())).unwrap();
        assert!(
            args.p12.is_none() && args.pem_files.is_none() && args.provisioning_files.is_empty()
        );
        assert!(!args.apple_id && !args.preserve_capabilities);
        assert_eq!(args.no_modify, method == Method::Original);
        assert_eq!(args.name.is_some(), method == Method::Adhoc);
    }
}

#[test]
fn diagnostic_windows_stay_bound_to_their_phones_and_close_independently() {
    let mut app = App {
        primary: Some(window::Id::unique()),
        ..Default::default()
    };
    let _ = app.update(Msg::Diagnostics);
    assert!(app.consoles.is_empty());
    let a = Phone("phone-a".into());
    let b = Phone("phone-b".into());
    let _ = app.update(Msg::Usb(Ok(vec![a.clone(), b.clone()])));
    let _ = app.update(Msg::Select(a.clone()));
    let _ = app.update(Msg::Diagnostics);
    let id = *app.consoles.keys().next().unwrap();
    let _ = app.update(Msg::Diagnostics);
    assert_eq!(app.consoles.len(), 1);
    let _ = app.update(Msg::Select(b.clone()));
    let _ = app.update(Msg::Diagnostics);
    assert_eq!(app.consoles.len(), 2);
    assert!(app.consoles[&id].debug.phone == a);
    app.page = Page::Building;
    let _ = app.update(Msg::Close(id));
    let _ = app.update(Msg::Console(id, console::Event::Toggle));
    assert_eq!(app.consoles.len(), 1);
    assert!(
        app.consoles
            .values()
            .all(|c| c.debug.phone == b && !c.streaming())
    );
    assert!(matches!(app.page, Page::Building) && app.error.is_none());
}

#[test]
fn usb_tools_route_debug_results_to_the_original_window_only() {
    use console::{Event, Tab};
    use monitor::Action;
    use xapp_signer::commands::device::debug::Report;

    let mut app = App::default();
    let a = Phone("phone-a".into());
    let b = Phone("phone-b".into());
    app.selected = Some(a.clone());
    let _ = app.update(Msg::Diagnostics);
    let id = *app.consoles.keys().next().unwrap();
    app.selected = Some(b.clone());
    let mut pairing = Monitor::new(Tool::Pairing, b.clone(), None);
    pairing.pending = Some(Action::CheckConnection);
    app.page = Page::Monitor(Box::new(pairing));
    app.consoles.get_mut(&id).unwrap().debug.pending = Some(Action::Inspect);
    let _ = app.update(Msg::Console(id, Event::Tab(Tab::Debug)));
    let result = Msg::Console(
        id,
        Event::Debug(DebugEvent::Result(Ok(Report::Connected {
            version: "27.1".into(),
            apps: vec![],
        }))),
    );
    let _ = app.update(result.clone());
    let c = &app.consoles[&id];
    assert!(c.tab == Tab::Debug && c.debug.phone == a);
    assert_eq!(c.debug.version.as_deref(), Some("27.1"));
    let _ = app.update(Msg::Console(id, Event::Tab(Tab::Syslog)));
    let _ = app.update(Msg::Console(id, Event::Tab(Tab::Debug)));
    assert!(app.consoles[&id].debug.idle());
    let _ = app.update(Msg::Close(id));
    let _ = app.update(result);
    assert!(
        matches!(&app.page, Page::Monitor(p) if p.phone == b && p.pending == Some(Action::CheckConnection) && p.tool == Tool::Pairing)
    );
    let _ = app.update(Msg::Debug(DebugEvent::Result(Ok(Report::Connected {
        version: "27".into(),
        apps: vec![],
    }))));
    assert!(
        matches!(&app.page, Page::Monitor(p) if p.pending == Some(Action::Prepare) && !p.screen.active())
    );
    let _ = app.update(Msg::Debug(DebugEvent::Result(Err("timeout".into()))));
    assert!(matches!(&app.page, Page::Monitor(p) if p.idle() && !p.screen.active()));
    let _ = app.update(Msg::Cancel);
    assert!(matches!(app.page, Page::Home));
}

#[test]
fn usb_refresh_keeps_the_selected_device_across_list_changes() {
    let mut app = App::default();
    let a = Phone("device-1".into());
    let b = Phone("device-2".into());
    let _ = app.update(Msg::Usb(Ok(vec![a.clone()])));
    assert!(app.selected.as_ref() == Some(&a));
    let _ = app.update(Msg::Usb(Ok(vec![b.clone(), a.clone()])));
    assert!(app.selected.as_ref() == Some(&a));
    let _ = app.update(Msg::Select(b.clone()));
    let _ = app.update(Msg::Usb(Ok(vec![a, b.clone()])));
    assert!(app.selected.as_ref() == Some(&b));
}

#[test]
fn install_binds_device_file_and_account_while_export_is_independent() {
    let mut app = App::default();
    let _ = app.update(Msg::Loaded(package()));
    assert!(app.request(Some("out.ipa".into())).is_none());
    let _ = app.update(Msg::Account(Ok(Some("user@example.org".into()))));
    let export = app.request(Some("out.ipa".into())).unwrap();
    assert!(!export.register_and_install && export.udid.is_none());
    assert!(app.request(None).is_none());
    let _ = app.update(Msg::Confirm(None));
    assert!(matches!(app.page, Page::Home));
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("export.ipa");
    let _ = app.update(Msg::Confirm(Some(output.clone())));
    assert!(matches!(&app.page, Page::Confirm(Some(path)) if *path == output));
    let _ = app.update(Msg::Cancel);
    std::fs::write(&output, "existing").unwrap();
    let _ = app.update(Msg::Confirm(Some(output.clone())));
    assert!(matches!(app.page, Page::Home) && app.error.is_some());
    assert_eq!(std::fs::read_to_string(output).unwrap(), "existing");
    let _ = app.update(Msg::Usb(Ok(vec![
        Phone("device-1".into()),
        Phone("device-2".into()),
    ])));
    assert!(app.request(None).is_none());
    let _ = app.update(Msg::Select(Phone("device-2".into())));
    let install = app.request(None).unwrap();
    assert!(install.preserve_capabilities && install.register_and_install && install.apple_id);
    assert_eq!(install.reviewed_digest, Some([42; 32]));
    assert_eq!(install.confirmed_email.as_deref(), Some("user@example.org"));
    assert_eq!(install.udid.as_deref(), Some("device-2"));
    assert!(!install.allow_missing_multicast);
    let _ = app.update(Msg::Allow(true));
    assert!(app.request(None).unwrap().allow_missing_multicast);
    let _ = app.update(Msg::Confirm(None));
    assert!(matches!(app.page, Page::Confirm(None)));
    let _ = app.update(Msg::Cancel);
    assert!(matches!(app.page, Page::Home));
    let _ = app.update(Msg::Usb(Ok(vec![])));
    assert!(app.request(None).is_none());
    let _ = app.update(Msg::Clear);
    assert!(!app.allow && !app.ready());
}

#[test]
fn sms_challenge_clears_previous_input_and_only_uses_trusted_numbers() {
    let mut app = App::default();
    let req = TwoFactorRequest {
        method: xapp_signer::auth::TwoFactorMethod::Sms,
        trusted_phone_numbers: vec![xapp_signer::auth::TrustedPhoneNumber {
            id: 7,
            last_two_digits: "23".into(),
            number_with_dial_code: String::new(),
            push_mode: String::new(),
        }],
        retry: true,
    };
    let (tx, rx) = mpsc::channel();
    app.code = "123456".into();
    let _ = app.update(Msg::Challenge(req, tx));
    assert!(app.code.is_empty() && app.error.is_some());
    let _ = app.update(Msg::Sms(8));
    assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
    let _ = app.update(Msg::Sms(7));
    assert!(matches!(rx.try_recv(), Ok(TwoFactorAction::SendSms(7))));
}

#[test]
fn challenge_submits_only_complete_codes_and_releases_cancelled_prompt() {
    let mut app = App::default();
    let req = TwoFactorRequest {
        method: xapp_signer::auth::TwoFactorMethod::Device,
        trusted_phone_numbers: vec![],
        retry: false,
    };
    let (tx, rx) = mpsc::channel();
    let _ = app.update(Msg::Challenge(req.clone(), tx));
    let _ = app.update(Msg::Code("123".into()));
    let _ = app.update(Msg::Verify);
    assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
    let _ = app.update(Msg::Code("123 456".into()));
    let _ = app.update(Msg::Verify);
    assert!(matches!(rx.try_recv(),Ok(TwoFactorAction::SubmitCode(code)) if code=="123456"));
    assert!(app.code.is_empty());
    let (tx, rx) = mpsc::channel();
    let _ = app.update(Msg::Challenge(req, tx));
    let _ = app.update(Msg::Cancel);
    assert!(matches!(
        rx.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
    let _ = app.update(Msg::Failure("cancelled".into()));
    assert!(matches!(app.page, Page::Home) && app.error.is_none());
}

#[test]
fn remote_mac_requires_opt_in_each_time_login_opens() {
    let mut app = App::default();
    let _ = app.update(Msg::Login);
    assert!(matches!(app.page, Page::Login { remote_mac: false }));
    for enabled in [true, false, true] {
        let _ = app.update(Msg::RemoteMac(enabled));
        assert!(matches!(app.page, Page::Login { remote_mac } if remote_mac == enabled));
    }
    let _ = app.update(Msg::Cancel);
    let _ = app.update(Msg::RemoteMac(true));
    assert!(matches!(app.page, Page::Home));
    let _ = app.update(Msg::Login);
    assert!(matches!(app.page, Page::Login { remote_mac: false }));
}

#[test]
fn team_selection_and_login_cancellation_do_not_retain_secrets() {
    let mut app = App::default();
    let _ = app.update(Msg::Login);
    let _ = app.update(Msg::Password("example".into()));
    assert!(!app.valid_login());
    let _ = app.update(Msg::Cancel);
    assert!(app.password.is_empty());
    let (tx, rx) = mpsc::channel();
    let _ = app.update(Msg::Teams(vec!["A".into(), "B".into()], tx));
    let _ = app.update(Msg::Choose(1));
    assert_eq!(rx.try_recv().unwrap(), 1);
}
