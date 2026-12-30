use super::{Msg, PathBuf, Task};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    #[default]
    Apple,
    Pem,
    P12,
    Adhoc,
    Original,
}

impl Method {
    pub fn label(self) -> &'static str {
        match self {
            Self::Apple => "Apple ID",
            Self::Pem => "PEM",
            Self::P12 => "P12",
            Self::Adhoc => "Adhoc",
            Self::Original => xapp_signer::tr!("No Modify"),
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Apple => {
                xapp_signer::tr!(
                    "La firma può creare un certificato e registrare app e gruppi sul team Apple."
                )
            }
            Self::Pem => {
                xapp_signer::tr!(
                    "Seleziona il certificato e la chiave privata in formato PEM. Puoi usare lo stesso file se contiene entrambi."
                )
            }
            Self::P12 => {
                xapp_signer::tr!(
                    "Seleziona un archivio PKCS#12 con certificato e chiave privata. Inserisci la password alla conferma."
                )
            }
            Self::Adhoc => {
                xapp_signer::tr!(
                    "Firma senza certificato Apple. I permessi originali non sono garantiti. Un iPhone standard non accetta questa firma."
                )
            }
            Self::Original => {
                xapp_signer::tr!(
                    "Copia o installa l’IPA senza rifirmarla. Le opzioni avanzate non si applicano. Per installarla serve una firma già valida per il dispositivo."
                )
            }
        }
    }
    pub fn local(self) -> bool {
        matches!(self, Self::Pem | Self::P12)
    }
    pub fn provisioned(self) -> bool {
        self.local() || self == Self::Apple
    }
}

#[derive(Default, Clone, PartialEq, Eq)]
pub struct Signing {
    pub method: Method,
    pub cert: Option<PathBuf>,
    pub key: Option<PathBuf>,
    pub profiles: Vec<PathBuf>,
}

impl Signing {
    pub fn complete(&self) -> bool {
        !self.method.local()
            || (self.cert.is_some()
                && (self.method != Method::Pem || self.key.is_some())
                && !self.profiles.is_empty())
    }
    pub fn set(&mut self, input: Input, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        match (self.method, input) {
            (Method::Pem, Input::Cert) | (Method::P12, Input::Archive) => {
                self.cert = paths.into_iter().next()
            }
            (Method::Pem, Input::Key) => self.key = paths.into_iter().next(),
            (Method::Pem | Method::P12, Input::Profiles) => self.profiles = paths,
            _ => {}
        }
    }
}

#[derive(Clone, Copy)]
pub enum Input {
    Cert,
    Key,
    Archive,
    Profiles,
}
impl Input {
    pub fn pick(self) -> Task<Msg> {
        Task::perform(
            async move {
                let dialog = rfd::AsyncFileDialog::new();
                let dialog = match self {
                    Self::Profiles => dialog.add_filter(
                        xapp_signer::tr!("Profili"),
                        &["mobileprovision", "provisionprofile"],
                    ),
                    Self::Cert => dialog
                        .add_filter(xapp_signer::tr!("Certificato PEM"), &["pem", "crt", "cer"]),
                    Self::Key => dialog.add_filter(xapp_signer::tr!("Chiave PEM"), &["pem", "key"]),
                    Self::Archive => dialog.add_filter("PKCS#12", &["p12", "pfx"]),
                };
                let files = if matches!(self, Self::Profiles) {
                    dialog.pick_files().await.unwrap_or_default()
                } else {
                    dialog.pick_file().await.into_iter().collect()
                };
                files.into_iter().map(|f| f.path().to_owned()).collect()
            },
            move |paths| Msg::Files(self, paths),
        )
    }
}
