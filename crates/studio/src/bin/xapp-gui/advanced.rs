use super::Msg;
use iced::Task;
use rfd::AsyncFileDialog;
use std::path::PathBuf;

#[derive(Clone, Default)]
pub(super) struct Advanced {
    pub name: String,
    pub version: String,
    pub sharing: bool,
    pub icon: Option<PathBuf>,
    pub tweaks: Vec<PathBuf>,
}

#[derive(Clone)]
pub(super) enum Edit {
    Name(String),
    Version(String),
    Sharing(bool),
    PickIcon,
    Icon(Option<PathBuf>),
    PickDylibs,
    PickFrameworks,
    Add(Vec<PathBuf>),
    Remove(usize),
    Reset,
}

impl Advanced {
    pub fn edit(&mut self, edit: Edit, error: &mut Option<String>) -> Task<Msg> {
        match edit {
            Edit::Name(value) => self.name = value,
            Edit::Version(value) => self.version = value,
            Edit::Sharing(enabled) => self.sharing = enabled,
            Edit::Icon(path) => self.icon = path,
            Edit::PickIcon => {
                return Task::perform(
                    AsyncFileDialog::new()
                        .set_title(xapp_signer::tr!("Scegli icona"))
                        .add_filter(xapp_signer::tr!("Immagine"), &["png", "jpg", "jpeg"])
                        .pick_file(),
                    |file| {
                        file.map_or(Msg::Hover(false), |f| {
                            Msg::Edit(Edit::Icon(Some(f.path().to_owned())))
                        })
                    },
                );
            }
            Edit::PickDylibs | Edit::PickFrameworks => {
                return Task::perform(
                    async move {
                        let dialog = AsyncFileDialog::new();
                        let files = if matches!(edit, Edit::PickDylibs) {
                            dialog
                                .set_title(xapp_signer::tr!("Scegli librerie"))
                                .add_filter(xapp_signer::tr!("Librerie"), &["dylib"])
                                .pick_files()
                                .await
                        } else {
                            dialog
                                .set_title(xapp_signer::tr!("Scegli cartelle .framework"))
                                .pick_folders()
                                .await
                        };
                        files
                            .unwrap_or_default()
                            .into_iter()
                            .map(|f| f.path().to_owned())
                            .collect()
                    },
                    |paths| Msg::Edit(Edit::Add(paths)),
                );
            }
            Edit::Add(paths) => {
                for path in paths {
                    if self.tweaks.contains(&path) {
                        continue;
                    }
                    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                        *error = Some(xapp_signer::tr!("Nome della libreria non valido.").into());
                        break;
                    };
                    if !(name.ends_with(".dylib") && path.is_file()
                        || name.ends_with(".framework") && path.is_dir())
                    {
                        *error = Some(xapp_signer::tr!(
                            "Scegli un file .dylib o una cartella .framework. Selezione non valida: {name}",
                        ));
                        break;
                    }
                    if self
                        .tweaks
                        .iter()
                        .any(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name)))
                    {
                        *error = Some(xapp_signer::tr!(
                            "Rimuovi prima la libreria con lo stesso nome: {name}",
                        ));
                        break;
                    }
                    self.tweaks.push(path);
                }
            }
            Edit::Remove(index) if index < self.tweaks.len() => {
                self.tweaks.remove(index);
            }
            Edit::Remove(_) => {}
            Edit::Reset => *self = Self::default(),
        }
        Task::none()
    }

    pub fn validate(&mut self, preserve: bool) -> Result<(), &'static str> {
        self.name = self.name.trim().to_owned();
        self.version = self.version.trim().to_owned();
        if self.name.chars().any(char::is_control) {
            return Err(xapp_signer::tr!(
                "Rimuovi i caratteri di controllo dal nome."
            ));
        }
        if !self.version.is_empty()
            && (self.version.split('.').count() > 3
                || self
                    .version
                    .split('.')
                    .any(|n| n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit())))
        {
            return Err(xapp_signer::tr!(
                "Usa da uno a tre numeri separati da punti, per esempio 1.2.3."
            ));
        }
        if preserve && !self.tweaks.is_empty() {
            return Err(xapp_signer::tr!(
                "I tweak non sono compatibili con la conservazione dei permessi."
            ));
        }
        Ok(())
    }

    pub fn change_count(&self) -> usize {
        self.tweaks.len()
            + usize::from(!self.name.is_empty())
            + usize::from(!self.version.is_empty())
            + usize::from(self.sharing)
            + usize::from(self.icon.is_some())
    }

    pub fn changes(&self) -> Vec<String> {
        let mut lines = Vec::with_capacity(self.change_count());
        if !self.name.is_empty() {
            lines.push(xapp_signer::tr!("Nome   {}", self.name));
        }
        if !self.version.is_empty() {
            lines.push(xapp_signer::tr!("Versione e build   {}", self.version));
        }
        if self.sharing {
            lines.push(xapp_signer::tr!("Condivisione file attiva").into());
        }
        if let Some(icon) = &self.icon {
            lines.push(xapp_signer::tr!("Icona   {}", icon.display()));
        }
        for path in &self.tweaks {
            lines.push(xapp_signer::tr!("Tweak   {}", path.display()));
        }
        lines
    }
}
