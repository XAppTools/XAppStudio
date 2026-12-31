use super::*;

impl App {
    pub(super) fn update(&mut self, msg: Msg) -> Task<Msg> {
        if let Msg::Developer(event) = msg {
            return self.developer.update(event);
        }
        if self.wifi
            && matches!(
                msg,
                Msg::Diagnostics | Msg::Pairing | Msg::Mirror | Msg::Explore | Msg::Personal
            )
        {
            self.error =
                Some("Select USB for pairing, diagnostics, files and screen controls.".into());
            return Task::none();
        }
        if let Msg::Update(event) = msg {
            return self.update_release(event);
        }
        if matches!(self.updates, updates::State::Installing)
            && matches!(msg, Msg::Cancel | Msg::Schedule(_) | Msg::Close(_))
        {
            return Task::none();
        }
        let home = matches!(self.page, Page::Home);
        if self.sdk_dialog.is_some() {
            match msg {
                Msg::Cancel => {
                    self.cancel_sdk();
                    return Task::none();
                }
                Msg::Close(id) if Some(id) == self.primary => {
                    self.cancel_sdk();
                    if self.sdk_dialog.is_some() {
                        return Task::none();
                    }
                }
                Msg::Setup(event) => return self.setup(event),
                Msg::Tab(_) | Msg::Close(_) | Msg::Console(..) | Msg::Usb(_) | Msg::Account(_) => {}
                _ => return Task::none(),
            }
        }
        if let Page::Monitor(p) = &mut self.page
            && p.screen.pending_video()
        {
            let leave = match &msg {
                Msg::Close(id) if Some(*id) == self.primary => Some(screen::Leave::Close(*id)),
                Msg::Cancel if !p.fullscreen => Some(screen::Leave::Home),
                _ => None,
            };
            if let Some(leave) = leave {
                p.screen.leave_after_save(leave);
                return Task::none();
            }
        }
        match msg {
            Msg::Settings if home => {
                self.update_notice = false;
                self.schedules.pending = None;
                self.page = Page::Settings;
            }
            Msg::Language(lang) if matches!(self.page, Page::Settings) => {
                self.error = xapp_signer::i18n::select(lang)
                    .err()
                    .map(|e| format!("{} {e}", xapp_signer::tr!("Impossibile salvare la lingua.")));
            }
            Msg::Tab(back) => {
                return if back {
                    operation::focus_previous()
                } else {
                    operation::focus_next()
                };
            }
            Msg::Diagnostics
                if !self.scanning && (home || matches!(self.page, Page::Monitor(_))) =>
            {
                let Some(phone) = self.selected.clone() else {
                    return Task::none();
                };
                if let Some((&id, _)) = self.consoles.iter().find(|(_, c)| c.debug.phone == phone) {
                    return window::minimize(id, false).chain(window::gain_focus(id));
                }
                let (id, open) =
                    open_window(iced::Size::new(940., 650.), iced::Size::new(650., 460.));
                self.consoles.insert(
                    id,
                    console::Console::new(phone, self.file.as_ref().map(|p| p.id.clone())),
                );
                return open.map(|id| Msg::Console(id, console::Event::Refresh));
            }
            Msg::Console(id, event) => {
                if let Some(console) = self.consoles.get_mut(&id) {
                    return console
                        .update(event)
                        .map(move |event| Msg::Console(id, event));
                }
            }
            Msg::Close(id) if Some(id) != self.primary => {
                if self.consoles.remove(&id).is_some() {
                    return window::close(id);
                }
            }
            Msg::Close(_) | Msg::Cancel if matches!(&self.page,Page::Explorer(b) if b.copying) => {
                self.error = Some(xapp_signer::tr!("Attendi la fine della copia USB.").into());
            }
            Msg::Close(_) => {
                if matches!(self.page, Page::Building) {
                    self.error =
                        Some(xapp_signer::tr!("Attendi la fine della compilazione.").into());
                } else if matches!(self.page, Page::Busy(_)) && self.phase.is_some() {
                    self.error = Some(
                        xapp_signer::tr!(
                            "Attendi il completamento della firma o dell’installazione."
                        )
                        .into(),
                    );
                } else {
                    return iced::exit();
                }
            }
            Msg::Dismiss => self.error = None,
            Msg::Explore if home && !self.scanning => {
                if let Some(phone) = self.selected.clone() {
                    self.error = None;
                    let mut browser = explorer::Browser::new(phone);
                    let task = browser.load("/".into());
                    self.page = Page::Explorer(Box::new(browser));
                    return task;
                }
            }
            Msg::FileEvent(event) => {
                if let Page::Explorer(browser) = &mut self.page {
                    if matches!(event, explorer::Event::Copied(..)) {
                        self.error = None;
                    }
                    return browser.update(event);
                }
            }
            Msg::Pairing | Msg::Mirror if home && !self.scanning => {
                if let Some(phone) = self.selected.clone() {
                    self.error = None;
                    let tool = if matches!(msg, Msg::Mirror) {
                        Tool::Mirror
                    } else {
                        Tool::Pairing
                    };
                    let panel = Monitor::new(tool, phone, None);
                    self.page = Page::Monitor(Box::new(panel));
                    return self.update(Msg::Debug(DebugEvent::Command(
                        monitor::Action::CheckConnection,
                    )));
                }
            }
            Msg::Fullscreen if matches!(&self.page,Page::Monitor(p) if p.tool == Tool::Mirror && p.modern()) => {
                if let Some(id) = self.primary
                    && let Page::Monitor(p) = &mut self.page
                {
                    p.fullscreen = !p.fullscreen;
                    return window::set_mode(
                        id,
                        if p.fullscreen {
                            window::Mode::Fullscreen
                        } else {
                            window::Mode::Windowed
                        },
                    );
                }
            }
            Msg::Cancel if matches!(&self.page,Page::Monitor(p) if p.fullscreen) => {
                return self.update(Msg::Fullscreen);
            }
            Msg::Debug(event) => {
                if let Page::Monitor(panel) = &mut self.page {
                    return panel.update(event, &mut self.error);
                }
            }
            Msg::Schedule(event) => return self.schedule(event),
            Msg::Personal if home && !self.scanning && self.renewal.is_none() => {
                self.error = None;
                self.page = Page::Personal(None, Vec::new());
            }
            Msg::ReadPhone if matches!(self.page, Page::Personal(..)) => {
                if let Some(phone) = self.selected.clone() {
                    self.busy(xapp_signer::tr!("Lettura dei profili e delle app via USB"));
                    return worker::start(Job::PhoneProfiles(phone, None));
                }
            }
            Msg::RemoveProfile(target) => {
                if let Page::Personal(Some(data), _) = &mut self.page
                    && data.usb
                    && data.unreadable == 0
                    && let Some(phone) = self.selected.clone()
                    && data
                        .teams
                        .values()
                        .flat_map(|t| &t.profiles)
                        .any(|e| e.profile.as_ref() == Some(&target))
                {
                    self.page = Page::RemoveProfile(std::mem::take(data), phone, target);
                }
            }
            Msg::ConfirmRemoval => {
                if let Page::RemoveProfile(_, phone, target) = &self.page
                    && self.selected.as_ref() == Some(phone)
                {
                    let job = Job::PhoneProfiles(phone.clone(), Some(target.clone()));
                    self.busy(xapp_signer::tr!(
                        "Eliminazione del profilo e verifica sull’iPhone"
                    ));
                    return worker::start(job);
                }
            }
            Msg::Renew(team, app) => {
                if let Page::Personal(Some(data), _) = &self.page
                    && data.usb
                    && data
                        .teams
                        .get(&team)
                        .is_some_and(|t| t.installed.contains(&app))
                    && let Some(phone) = self.selected.clone()
                {
                    if !self.signing.method.provisioned() || !self.signing.complete() {
                        self.error = Some(
                            xapp_signer::tr!(
                                "Configura Apple ID, PEM o P12 nella Home per rinnovare."
                            )
                            .into(),
                        );
                    } else {
                        self.renewal = Some(Renewal { phone, team, app });
                        self.error = None;
                        self.page = Page::Home;
                    }
                }
            }
            Msg::Inventory(result, paths) if let Some(target) = &self.renewal => {
                self.page = Page::Home;
                match result {
                    Ok(data) if paths == self.signing.profiles
                        && data.teams.contains_key(&target.team)
                        && self.file.as_ref().is_some_and(|file| data.usable_for_install(
                            &file.bundle_ids, std::time::SystemTime::now())) => {
                        return self.update(Msg::Confirm(None));
                    }
                    Ok(_) => self.error = Some(xapp_signer::tr!("Verifica il team, gli ID e l’iPhone nei profili aggiornati dell’app e delle estensioni.").into()),
                    Err(error) => self.error = Some(error),
                }
            }
            Msg::Inventory(result, paths) => {
                self.error = result.as_ref().err().cloned();
                self.page = Page::Personal(result.ok(), paths);
            }
            Msg::UseProfiles(method) if method.local() => {
                if let Page::Personal(Some(data), paths) = &self.page
                    && !paths.is_empty()
                    && data.usable_for_signing(std::time::SystemTime::now())
                {
                    let mut draft = if self.signing.method == method {
                        self.signing.clone()
                    } else {
                        Signing {
                            method,
                            ..Default::default()
                        }
                    };
                    draft.profiles = paths.clone();
                    self.page = Page::Signing(draft);
                }
            }
            Msg::Browse | Msg::ChooseProject | Msg::Refresh
                if matches!(self.page, Page::Personal(..)) =>
            {
                self.page = Page::Home;
                return self.update(msg);
            }
            Msg::Install if self.can_renew() => {
                self.page = Page::Home;
                return self.update(Msg::Confirm(None));
            }
            Msg::Signing if home && self.renewal.is_none() => {
                self.error = None;
                self.page = Page::Signing(self.signing.clone());
            }
            Msg::Method(method) => {
                if let Page::Signing(draft) = &mut self.page
                    && draft.method != method
                {
                    *draft = Signing {
                        method,
                        ..Default::default()
                    };
                }
            }
            Msg::Pick(Input::Profiles) if matches!(self.page, Page::Personal(..)) => {
                return Input::Profiles.pick();
            }
            Msg::Files(Input::Profiles, paths)
                if matches!(self.page, Page::Personal(..)) && !paths.is_empty() =>
            {
                self.busy(xapp_signer::tr!("Lettura dei profili locali"));
                return worker::start(Job::LocalProfiles(paths, self.selected.clone()));
            }
            Msg::Pick(input) if matches!(self.page, Page::Signing(_)) => return input.pick(),
            Msg::Files(input, paths) => {
                if let Page::Signing(draft) = &mut self.page {
                    draft.set(input, paths);
                }
            }
            Msg::Apply if matches!(self.page, Page::Signing(_)) => {
                if let Page::Signing(draft) = &mut self.page
                    && draft.complete()
                {
                    if *draft != self.signing {
                        self.allow = false;
                    }
                    self.signing = std::mem::take(draft);
                    self.page = Page::Home;
                }
            }
            Msg::Advanced
                if home && self.signing.method != Method::Original && self.file.is_some() =>
            {
                self.error = None;
                self.page = Page::Advanced(self.advanced.clone());
            }
            Msg::Edit(edit) => {
                if let Page::Advanced(draft) = &mut self.page {
                    self.error = None;
                    return draft.edit(edit, &mut self.error);
                }
            }
            Msg::Apply => {
                if let Page::Advanced(draft) = &mut self.page
                    && let Some(file) = &self.file
                {
                    if let Err(message) = draft.validate(file.rights.enabled()) {
                        self.error = Some(message.into());
                    } else {
                        self.advanced = std::mem::take(draft);
                        self.page = Page::Home;
                        self.error = None;
                    }
                }
            }
            Msg::ChooseProject if home => return self.request_sdk(sdk_dialog::Next::Choose),
            Msg::BrowseProject if home => return Self::pick_project(),
            Msg::ChooseProject if matches!(self.page, Page::Project) => {
                return Self::pick_project();
            }
            Msg::Project(project) if home || matches!(self.page, Page::Project) => {
                self.select_project(project, true);
            }
            Msg::TargetName(value) if matches!(self.page, Page::Project) => {
                self.project.target = (!value.is_empty()).then_some(value);
                self.analysis = None;
                self.error = None;
            }
            Msg::Scheme(value) if matches!(self.page, Page::Project) => {
                self.project.scheme = (!value.is_empty()).then_some(value);
                self.analysis = None;
                self.error = None;
            }
            Msg::Triple(value) if matches!(self.page, Page::Project) => {
                let was_app = self.project.requires_app_output();
                let was_mac = self.project.is_macos();
                self.project.triple = (!value.is_empty()).then_some(value);
                if self.project.is_macos() {
                    self.project.ios_version = None;
                } else if was_mac {
                    self.project.macos_version = None;
                    self.project.mac_signing = MacSigningMode::Unsigned;
                    self.project.mac_identity = None;
                    self.project.mac_entitlements = None;
                    self.project.mac_provision = None;
                    self.project.mac_hardened_runtime = false;
                    self.project.mac_timestamp = false;
                }
                if self.project.requires_app_output() != was_app
                    || self.project.is_macos() != was_mac
                {
                    self.project.output = None;
                    self.project.sdk = if !self.project.requires_app_output() {
                        self.sdk_choice.clone()
                    } else {
                        None
                    };
                }
                self.analysis = None;
                self.error = None;
            }
            Msg::MacSigning(mode)
                if matches!(self.page, Page::Project) && self.project.is_macos() =>
            {
                self.project.mac_signing = mode;
                if mode != MacSigningMode::Identity {
                    self.project.mac_identity = None;
                    self.project.mac_provision = None;
                    self.project.mac_timestamp = false;
                }
                if mode == MacSigningMode::Unsigned {
                    self.project.mac_entitlements = None;
                    self.project.mac_hardened_runtime = false;
                }
                self.analysis = None;
                self.error = None;
            }
            Msg::MacIdentity(value)
                if matches!(self.page, Page::Project) && self.project.is_macos() =>
            {
                self.project.mac_identity = (!value.is_empty()).then(|| value.into());
                self.error = None;
            }
            Msg::MacEntitlements(value)
                if matches!(self.page, Page::Project) && self.project.is_macos() =>
            {
                self.project.mac_entitlements = (!value.is_empty()).then(|| value.into());
                self.error = None;
            }
            Msg::MacProvision(value)
                if matches!(self.page, Page::Project) && self.project.is_macos() =>
            {
                self.project.mac_provision = (!value.is_empty()).then(|| value.into());
                self.error = None;
            }
            Msg::MacHardenedRuntime(enabled)
                if matches!(self.page, Page::Project) && self.project.is_macos() =>
            {
                self.project.mac_hardened_runtime = enabled;
                self.error = None;
            }
            Msg::MacTimestamp(enabled)
                if matches!(self.page, Page::Project) && self.project.is_macos() =>
            {
                self.project.mac_timestamp = enabled;
                self.error = None;
            }
            Msg::AppSdk(value)
                if matches!(self.page, Page::Project) && self.project.requires_app_output() =>
            {
                self.project.sdk = (!value.is_empty()).then(|| value.into());
                self.analysis = None;
                self.error = None;
            }
            Msg::AppOutput(value)
                if matches!(self.page, Page::Project) && self.project.requires_app_output() =>
            {
                self.project.output = (!value.is_empty()).then(|| value.into());
                self.analysis = None;
                self.error = None;
            }
            Msg::Configuration(value) if matches!(self.page, Page::Project) => {
                self.project.configuration = (!value.is_empty()).then_some(value);
                self.analysis = None;
                self.error = None;
            }
            Msg::Analyze if matches!(self.page, Page::Project) => {
                self.analysis = None;
                self.busy(if self.project.is_macos() {
                    xapp_signer::tr!("Analisi dei target macOS")
                } else {
                    xapp_signer::tr!("Analisi dei target iOS")
                });
                return worker::start(Job::Analyze(self.project.clone()));
            }
            Msg::Analysis(result) => {
                self.page = Page::Project;
                match result {
                    Ok(report) => self.analysis = Some(report),
                    Err(error) => self.error = Some(error),
                }
            }
            Msg::Managed(enabled) if matches!(self.page, Page::Project) => {
                self.project.component = enabled.then_some(Component::Managed);
                self.error = None;
            }
            Msg::IosPackage(enabled) if matches!(self.page, Page::Project) => {
                self.project.component = enabled.then_some(Component::Ios);
                self.project.sdk = if enabled {
                    self.sdk_choice.clone()
                } else {
                    None
                };
                self.error = None;
            }
            Msg::IosVersion(value) if matches!(self.page, Page::Project) => {
                self.analysis = None;
                self.project.ios_version = (!value.is_empty()).then_some(value);
                self.error = None;
            }
            Msg::MacosVersion(value)
                if matches!(self.page, Page::Project) && self.project.is_macos() =>
            {
                self.project.macos_version = (!value.is_empty()).then_some(value);
                self.analysis = None;
                self.error = None;
            }
            Msg::PickSdk if matches!(self.page, Page::Project) => {
                return self.request_sdk(sdk_dialog::Next::Change);
            }
            Msg::Compile if matches!(self.page, Page::Project) => {
                if self.needs_sdk_lookup() {
                    return self.request_sdk(sdk_dialog::Next::Compile);
                }
                return self.update(Msg::RunBuild);
            }
            Msg::RunBuild if matches!(self.page, Page::Project) => {
                self.error = None;
                if build::is_manifest(&self.project.project)
                    || self.project.component == Some(Component::Ios)
                    || build::xcode::is_project(&self.project.project)
                {
                    self.file = None;
                    self.allow = false;
                }
                self.page = Page::Building;
                return worker::start(Job::Build(self.project.clone()));
            }
            Msg::Built(result) if matches!(self.page, Page::Building) => {
                self.error = None;
                match result {
                    Ok(path) => {
                        self.page = Page::Complete(if self.project.is_macos() {
                            xapp_signer::tr!("Compilazione macOS completata.\n\n{path}",)
                        } else {
                            xapp_signer::tr!(
                                "Compilazione locale completata.\n\n{path}\n\nNessuna IPA generata. Firma e installazione non eseguite.",
                            )
                        })
                    }
                    Err(error) => {
                        self.error = Some(error);
                        self.page = Page::Project;
                    }
                }
            }
            Msg::Browse if home => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .add_filter(xapp_signer::tr!("Pacchetto iOS"), &["ipa"])
                            .set_title(xapp_signer::tr!("Seleziona IPA"))
                            .pick_file()
                            .await
                    },
                    |f| f.map_or(Msg::Hover(false), |f| Msg::Open(f.path().to_owned())),
                );
            }
            Msg::Hover(h) => self.hover = home && h,
            Msg::Open(path) if home => {
                self.hover = false;
                if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("ipa"))
                {
                    self.busy(xapp_signer::tr!(
                        "Lettura IPA e verifica degli entitlements"
                    ));
                    return worker::start(Job::Read(path));
                }
                self.select_project(path, false);
            }
            Msg::Loaded(p) => {
                self.allow = false;
                self.advanced = Advanced::default();
                self.file = Some(p);
                self.page = Page::Home;
            }
            Msg::Clear if home => {
                self.advanced = Advanced::default();
                self.file = None;
                self.error = None;
                self.allow = false;
            }
            Msg::Refresh if home && !self.scanning => {
                self.scanning = true;
                return Task::perform(worker::usb(self.wifi), Msg::Usb);
            }
            Msg::Wifi(on) if home && !self.scanning && self.renewal.is_none() => {
                self.wifi = on;
                self.selected = None;
                self.phones.clear();
                self.scanning = true;
                return Task::perform(worker::usb(on), Msg::Usb);
            }
            Msg::Usb(result) => {
                self.scanning = false;
                self.usb_error = result.as_ref().err().cloned();
                self.phones = result.unwrap_or_default();
                self.selected = self
                    .selected
                    .take()
                    .filter(|p| self.phones.contains(p))
                    .or_else(|| {
                        if self.phones.len() == 1 {
                            self.phones.first().cloned()
                        } else {
                            None
                        }
                    });
            }
            Msg::Select(phone) if home => self.selected = Some(phone),
            Msg::Allow(on) if home => self.allow = on,
            Msg::Login if home && !self.loading_account => {
                self.error = None;
                self.page = Page::Login { remote_mac: false };
                return operation::focus_next();
            }
            Msg::RemoteMac(enabled) => {
                if let Page::Login { remote_mac } = &mut self.page {
                    *remote_mac = enabled;
                }
            }
            Msg::Email(t) => self.email = t,
            Msg::Password(t)
                if matches!(self.page, Page::Login { .. })
                    || (matches!(self.page, Page::Confirm(_))
                        && self.signing.method == Method::P12) =>
            {
                self.password = t
            }
            Msg::Submit if self.valid_login() => {
                let Page::Login { remote_mac } = self.page else {
                    return Task::none();
                };
                self.busy(xapp_signer::tr!("Accesso ai servizi Apple"));
                return worker::start(Job::Login {
                    email: self.email.trim().to_owned(),
                    password: std::mem::take(&mut self.password),
                    remote_mac,
                });
            }
            Msg::Challenge(req, tx) => {
                self.code.clear();
                self.error = req.retry.then(|| {
                    xapp_signer::tr!(
                        "Codice non valido o scaduto. Inserisci un codice a sei cifre."
                    )
                    .into()
                });
                self.page = Page::Challenge(req, tx);
                return operation::focus_next();
            }
            Msg::Code(t) => {
                let digits: String = t.chars().filter(|c| !matches!(c, ' ' | '-')).collect();
                if digits.len() <= 6 && digits.bytes().all(|c| c.is_ascii_digit()) {
                    self.code = digits;
                }
            }
            Msg::Verify | Msg::Sms(_) if matches!(self.page, Page::Challenge(..)) => {
                let Page::Challenge(request, tx) = &self.page else {
                    return Task::none();
                };
                let reply = match msg {
                    Msg::Sms(id)
                        if request
                            .trusted_phone_numbers
                            .iter()
                            .any(|phone| phone.id == id) =>
                    {
                        TwoFactorAction::SendSms(id)
                    }
                    Msg::Sms(_) => return Task::none(),
                    _ if request.method != xapp_signer::auth::TwoFactorMethod::ChoosePhone
                        && self.code.len() == 6 =>
                    {
                        TwoFactorAction::SubmitCode(std::mem::take(&mut self.code))
                    }
                    _ => return Task::none(),
                };
                let _ = tx.send(reply);
                self.code.clear();
                self.busy(xapp_signer::tr!("Verifica dell’account"));
            }
            Msg::Account(result) => {
                if !self.loading_account {
                    self.page = Page::Home;
                }
                self.loading_account = false;
                match result {
                    Ok(email) => {
                        self.account = email;
                        self.email.clear();
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            Msg::Certificates if !self.loading_account => {
                let Some(email) = self.account.clone() else {
                    return Task::none();
                };
                let team = match &self.page {
                    Page::Home => None,
                    Page::Certificates(data, None) if data.email == email => {
                        Some(data.team.clone())
                    }
                    _ => return Task::none(),
                };
                self.busy(xapp_signer::tr!("Lettura dei certificati Apple"));
                return worker::start(Job::Certificates(email, team, None));
            }
            Msg::CertificatesLoaded(data)
                if matches!(self.page, Page::Busy(_))
                    && self.account.as_ref() == Some(&data.email) =>
            {
                self.page = Page::Certificates(data, None);
            }
            Msg::Revoke(target) => {
                if let Page::Certificates(data, pending @ None) = &mut self.page
                    && self.account.as_ref() == Some(&data.email)
                    && data.entries.contains(&target)
                {
                    *pending = Some(target);
                }
            }
            Msg::ConfirmRevocation => {
                if let Page::Certificates(data, Some(target)) = &self.page
                    && self.account.as_ref() == Some(&data.email)
                {
                    let job = Job::Certificates(
                        data.email.clone(),
                        Some(data.team.clone()),
                        Some(target.clone()),
                    );
                    self.busy(xapp_signer::tr!("Revoca del certificato Apple"));
                    return worker::start(job);
                }
            }
            Msg::Logout if home && self.account.is_some() => {
                self.busy(xapp_signer::tr!("Disconnessione"));
                return Task::perform(account::logout(), |r| {
                    Msg::Account(r.map(|_| None).map_err(|e| e.to_string()))
                });
            }
            Msg::Export if home && self.can_export() => {
                let original = self.signing.method == Method::Original;
                return Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_title(if original {
                                xapp_signer::tr!("Copia IPA")
                            } else {
                                xapp_signer::tr!("Esporta IPA firmata")
                            })
                            .add_filter("IPA", &["ipa"])
                            .set_file_name(if original {
                                "app-copia.ipa"
                            } else {
                                "app-firmata.ipa"
                            })
                            .save_file()
                            .await
                    },
                    |f| {
                        f.map_or(Msg::Hover(false), |f| {
                            Msg::Confirm(Some(f.path().to_owned()))
                        })
                    },
                );
            }
            Msg::Install if home && self.can_install() => {
                if self.renewal.is_some() && self.signing.method.local() {
                    self.busy(xapp_signer::tr!("Verifica dei profili per il rinnovo"));
                    return worker::start(Job::LocalProfiles(
                        self.signing.profiles.clone(),
                        self.selected.clone(),
                    ));
                }
                return self.update(Msg::Confirm(None));
            }
            Msg::Confirm(output) if home && self.can_confirm(output.as_deref()) => {
                self.error = None;
                if output.as_ref().is_some_and(|p| p.exists()) {
                    self.error = Some(
                        xapp_signer::tr!(
                            "Scegli un nome nuovo per l’IPA. Il file esistente è stato conservato."
                        )
                        .into(),
                    );
                } else {
                    self.page = Page::Confirm(output);
                }
            }
            Msg::Start => {
                if let Page::Confirm(output) = &self.page
                    && let Some(mut args) = self.request(output.clone())
                {
                    if let Some(p12) = &mut args.p12 {
                        p12.password = std::mem::take(&mut self.password);
                    }
                    self.phase = Some(Phase::Reading);
                    self.busy(xapp_signer::tr!("Preparazione della firma"));
                    return worker::start(Job::Sign(Box::new(args)));
                }
            }
            Msg::Progress(phase) => {
                if let Phase::Installing(percent) = phase {
                    let now = std::time::Instant::now();
                    self.installation
                        .get_or_insert_with(|| installation::Progress::new(now))
                        .report(percent, now);
                } else {
                    self.installation = None;
                }
                self.phase = Some(phase);
            }
            Msg::InstallFrame(now) => {
                if let Some(progress) = &mut self.installation
                    && let Some(summary) = progress.frame(now)
                {
                    self.installation = None;
                    self.phase = None;
                    self.page = Page::Complete(summary);
                }
            }
            Msg::Teams(names, reply) => self.page = Page::Team(names, reply),
            Msg::Choose(n) => {
                if let Page::Team(names, tx) = &self.page
                    && n < names.len()
                {
                    let _ = tx.send(n);
                    self.busy(xapp_signer::tr!("Verifica del team Apple"));
                }
            }
            Msg::Cancel if matches!(&self.page,Page::Monitor(panel) if !panel.idle()) => {}
            Msg::Cancel => match self.page {
                Page::Certificates(_, ref mut pending) if pending.is_some() => *pending = None,
                Page::RemoveProfile(ref mut data, ..) => {
                    self.page = Page::Personal(Some(std::mem::take(data)), Vec::new());
                }
                Page::Challenge(..) | Page::Team(..) => {
                    self.code.clear();
                    self.phase = None;
                    self.page = Page::Cancelling;
                }
                Page::Busy(_) | Page::Cancelling | Page::Building => {}
                _ => {
                    if home {
                        self.renewal = None;
                    }
                    self.password.clear();
                    self.code.clear();
                    self.page = Page::Home;
                    self.error = None;
                }
            },
            Msg::Failure(reason) if matches!(self.page, Page::Building) => {
                self.error = Some(reason);
                self.page = Page::Project;
            }
            Msg::Failure(reason) => {
                self.installation = None;
                self.error = (!matches!(self.page, Page::Cancelling)).then_some(reason);
                self.page = Page::Home;
                self.phase = None;
                self.code.clear();
            }
            Msg::Done(out, verified) => {
                self.renewal = None;
                self.error = None;
                let mut summary = out.map_or_else(
                    || {
                        xapp_signer::tr!("Installazione USB completata. Apri l’app sull’iPhone.")
                            .replace("USB", if self.wifi { "Wi-Fi" } else { "USB" })
                    },
                    |p| {
                        if self.signing.method == Method::Original {
                            xapp_signer::tr!("IPA copiata in {}", p.display())
                        } else {
                            xapp_signer::tr!("IPA firmata salvata in {}", p.display())
                        }
                    },
                );
                if let Some(rights) = verified {
                    summary.push_str(xapp_signer::tr!(
                        "\n\nVerifica completata per l’app e le sue estensioni."
                    ));
                    if self.file.as_ref().is_some_and(|p| p.rights.multicast) && !rights.multicast {
                        summary.push_str(xapp_signer::tr!(
                            " Multicast assente. Rilevamento LAN limitato."
                        ));
                    }
                }
                if let Some(progress) = &mut self.installation {
                    progress.finish(summary, std::time::Instant::now());
                } else {
                    self.phase = None;
                    self.page = Page::Complete(summary);
                }
            }
            _ => {}
        }
        Task::none()
    }
}
