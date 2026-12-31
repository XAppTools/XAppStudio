use super::*;

impl App {
    pub(super) fn pick_project() -> Task<Msg> {
        Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title(xapp_signer::tr!("Scegli un progetto o un sorgente"))
                    .add_filter(
                        xapp_signer::tr!("Progetto iOS o sorgente"),
                        &[
                            "pbxproj",
                            "xcproj",
                            "xcworkspacedata",
                            "json",
                            "csproj",
                            "sln",
                            "slnx",
                            "toml",
                            "swift",
                            "yml",
                        ],
                    )
                    .pick_file()
                    .await
            },
            |f| f.map_or(Msg::Hover(false), |f| Msg::Project(f.path().to_owned())),
        )
    }

    pub(super) fn select_project(&mut self, project: PathBuf, from_picker: bool) {
        let component = build::infer(&project);
        let native = component.is_some() || build::xcode::is_project(&project);
        if !native
            && !build::is_manifest(&project)
            && !project.extension().is_some_and(|ext| {
                ["csproj", "sln", "slnx"]
                    .iter()
                    .any(|e| ext.eq_ignore_ascii_case(e))
            })
        {
            self.error = Some(xapp_signer::tr!("Formato non supportato. Scegli un’IPA o un progetto Xcode, xtool, .NET, Rust, Swift o xapp.json.").into());
            return;
        }
        if !from_picker {
            self.sdk_skipped = false;
            self.sdk_choice = None;
        }
        self.analysis = None;
        self.project = BuildArgs {
            sdk: if native {
                self.sdk_choice.clone()
            } else {
                None
            },
            project,
            component,
            ..Default::default()
        };
        self.page = Page::Project;
        self.error = None;
    }

    pub(super) fn requires_sdk_selection(&self) -> bool {
        matches!(self.page, Page::Project) && self.project.component == Some(Component::Ios)
    }

    pub(super) fn needs_sdk_lookup(&self) -> bool {
        if self.project.requires_app_output() {
            return false;
        }
        if self.requires_sdk_selection() {
            return self.project.sdk.is_none();
        }
        !self.sdk_skipped
            && (build::xcode::is_project(&self.project.project)
                || matches!(
                    self.project.component,
                    Some(Component::Swift | Component::Rust)
                ))
    }
}
