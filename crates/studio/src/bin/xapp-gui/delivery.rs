use super::*;

impl App {
    pub(super) fn valid_login(&self) -> bool {
        !self.email.trim().is_empty() && !self.password.is_empty()
    }
    pub(super) fn ready(&self) -> bool {
        self.file.is_some()
            && self.signing.complete()
            && (self.signing.method != Method::Apple
                || (self.account.is_some() && !self.loading_account))
    }
    pub(super) fn can_install(&self) -> bool {
        self.ready()
            && !self.scanning
            && self.selected.is_some()
            && self.renewal.as_ref().is_none_or(|target| {
                let Some(file) = &self.file else { return false };
                let id = &file.id;
                self.selected.as_ref() == Some(&target.phone)
                    && self.signing.method.provisioned()
                    && (id == &target.app
                        || (self.signing.method == Method::Apple
                            && format!("{id}.{}", target.team) == target.app))
            })
    }

    pub(super) fn can_renew(&self) -> bool {
        matches!(&self.page, Page::Personal(Some(data), paths)
            if paths == &self.signing.profiles && self.file.as_ref().is_some_and(|file|
                data.usable_for_install(&file.bundle_ids, std::time::SystemTime::now())))
            && self.signing.method.local()
            && self.can_install()
    }

    pub(super) fn can_export(&self) -> bool {
        self.renewal.is_none() && self.ready()
    }

    pub(super) fn can_confirm(&self, output: Option<&Path>) -> bool {
        if output.is_some() {
            self.can_export()
        } else {
            self.can_install()
        }
    }

    /// Never allow a GUI operation to fall through to a console device prompt.
    pub(super) fn request(&self, output: Option<PathBuf>) -> Option<SignArgs> {
        if !self.can_confirm(output.as_deref()) {
            return None;
        }
        let file = self.file.as_ref()?;
        let install = output.is_none();
        let method = self.signing.method;
        let mut args = SignArgs {
            renewal_team: self.renewal.as_ref().map(|r| r.team.clone()),
            bundle_identifier: self
                .renewal
                .as_ref()
                .filter(|_| method == Method::Apple)
                .map(|r| r.app.clone()),
            apple_id: method == Method::Apple,
            confirmed_email: self.account.clone().filter(|_| method == Method::Apple),
            no_modify: method == Method::Original,
            preserve_capabilities: method.provisioned() && file.rights.enabled(),
            allow_missing_multicast: method.provisioned() && self.allow && file.rights.multicast,
            package: file.path.clone(),
            reviewed_digest: Some(file.digest),
            register_and_install: install,
            wifi: self.wifi,
            udid: if install {
                Some(self.selected.as_ref()?.0.clone())
            } else {
                None
            },
            output,
            ..Default::default()
        };
        if args.no_modify {
            return Some(args);
        }
        if method.local() {
            args.provisioning_files = self.signing.profiles.clone();
            if method == Method::Pem {
                args.pem_files = Some(vec![self.signing.cert.clone()?, self.signing.key.clone()?]);
            } else {
                args.p12 = Some(xapp_signer::commands::sign::P12 {
                    path: self.signing.cert.clone()?,
                    password: String::new(),
                });
            }
        }
        Some(SignArgs {
            name: (!self.advanced.name.is_empty()).then(|| self.advanced.name.clone()),
            version: (!self.advanced.version.is_empty()).then(|| self.advanced.version.clone()),
            icon: self.advanced.icon.clone(),
            file_sharing: self.advanced.sharing,
            tweaks: (!self.advanced.tweaks.is_empty()).then(|| self.advanced.tweaks.clone()),
            ..args
        })
    }
}
