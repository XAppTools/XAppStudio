use super::*;
use idevice::{
    IdeviceError,
    misagent::MisagentClient,
    mobile_image_mounter::ImageMounter,
    springboardservices::{InterfaceOrientation, SpringBoardServicesClient},
};
use std::path::Path;

pub type Check = Result<bool, String>;

#[derive(Clone)]
pub struct Preparation {
    pub developer: Option<Check>,
    pub image: Check,
    pub core: Option<Check>,
    pub instruments: Check,
    pub orientation: Result<&'static str, String>,
}

fn image_type(major: u32) -> &'static str {
    if major >= 17 {
        "Personalized"
    } else {
        "Developer"
    }
}

async fn mounted(provider: &UsbmuxdProvider, major: u32) -> Result<bool> {
    let mut mounter = ImageMounter::connect(provider).await?;
    match mounter.lookup_image(image_type(major)).await {
        Ok(signature) => {
            ensure!(!signature.is_empty(), crate::tr!("Firma immagine vuota."));
            Ok(true)
        }
        Err(IdeviceError::NotFound) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

async fn probe<T>(request: impl Future<Output = Result<T>>) -> Result<T, String> {
    tokio::time::timeout(Duration::from_secs(8), request)
        .await
        .map_err(|_| crate::tr!("Tempo scaduto").to_string())?
        .map_err(|e| format!("{e:#}"))
}

async fn services(provider: &UsbmuxdProvider, major: u32) -> (Option<Check>, Check) {
    if major < 17 {
        return (
            None,
            probe(async {
                RemoteServerClient::connect(provider).await?;
                Ok(true)
            })
            .await,
        );
    }
    let handshake = probe(development_services(provider)).await;
    let (mut tunnel, mut rsd) = match handshake {
        Ok(pair) => pair,
        Err(e) => return (Some(Err(e.clone())), Err(e)),
    };
    let core = probe(async {
        if !rsd
            .services
            .contains_key(AppServiceClient::rsd_service_name().as_ref())
        {
            return Ok(false);
        }
        AppServiceClient::connect_rsd(&mut tunnel, &mut rsd).await?;
        Ok(true)
    })
    .await;
    let instruments = probe(async {
        if !rsd
            .services
            .contains_key(RemoteServerClient::rsd_service_name().as_ref())
        {
            return Ok(false);
        }
        let mut client = RemoteServerClient::connect_rsd(&mut tunnel, &mut rsd).await?;
        client.read_message(0).await?;
        Ok(true)
    })
    .await;
    (Some(core), instruments)
}

pub(super) async fn inspect(provider: &UsbmuxdProvider, major: u32) -> Preparation {
    let developer = async {
        if major < 16 {
            return None;
        }
        Some(
            probe(async {
                Ok(ImageMounter::connect(provider)
                    .await?
                    .query_developer_mode_status()
                    .await?)
            })
            .await,
        )
    };
    let orientation = probe(async {
        let mut client = SpringBoardServicesClient::connect(provider).await?;
        Ok(match client.get_interface_orientation().await? {
            InterfaceOrientation::Portrait => crate::tr!("Verticale"),
            InterfaceOrientation::PortraitUpsideDown => crate::tr!("Verticale capovolto"),
            InterfaceOrientation::LandscapeLeft => crate::tr!("Orizzontale sinistra"),
            InterfaceOrientation::LandscapeRight => crate::tr!("Orizzontale destra"),
            InterfaceOrientation::Unknown => crate::tr!("Sconosciuto"),
        })
    });
    let (developer, image, (core, instruments), orientation) = futures::join!(
        developer,
        async {
            if major >= 27 {
                // Pairing reads the Cryptex version and status together after this report.
                Err(crate::tr!("Verifica Cryptex in attesa").into())
            } else {
                probe(mounted(provider, major)).await
            }
        },
        services(provider, major),
        orientation
    );
    Preparation {
        developer,
        image,
        core,
        instruments,
        orientation,
    }
}

pub(super) async fn icon(provider: &UsbmuxdProvider, id: String) -> Result<Vec<u8>, String> {
    probe(async {
        let mut client = SpringBoardServicesClient::connect(provider).await?;
        let bytes = client.get_icon_pngdata(id).await?;
        let mut reader =
            image::ImageReader::with_format(std::io::Cursor::new(&bytes), image::ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(1024);
        limits.max_image_height = Some(1024);
        reader.limits(limits);
        reader.decode()?;
        Ok(bytes)
    })
    .await
}

async fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let file = tokio::fs::File::open(path)
        .await
        .with_context(|| crate::tr!("Verifica il file {}", path.display()))?;
    let meta = file.metadata().await?;
    ensure!(
        meta.is_file() && (1..=limit).contains(&meta.len()),
        crate::tr!("Dimensione non valida per {}", path.display())
    );
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(limit + 1).read_to_end(&mut bytes).await?;
    ensure!(
        bytes.len() as u64 == meta.len(),
        crate::tr!("File modificato durante la lettura.")
    );
    Ok(bytes)
}

pub(super) async fn mount(
    provider: &UsbmuxdProvider,
    client: &mut LockdownClient,
    major: u32,
    path: &Path,
) -> Result<()> {
    ensure!(
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("dmg")),
        crate::tr!("Scegli un file .dmg.")
    );
    if mounted(provider, major).await? {
        return Ok(());
    }
    let mut mounter = ImageMounter::connect(provider).await?;
    if major >= 16 {
        ensure!(
            mounter.query_developer_mode_status().await?,
            crate::tr!("Attiva la modalità sviluppatore sull’iPhone.")
        );
    }
    let image = read_file(path, 1024 * 1024 * 1024).await?;
    let mut sidecar = path.as_os_str().to_owned();
    if major < 17 {
        sidecar.push(".signature");
        let signature = read_file(Path::new(&sidecar), 1024 * 1024).await?;
        mounter.mount_developer(&image, signature).await?;
    } else {
        sidecar.push(".trustcache");
        let cache = read_file(Path::new(&sidecar), 32 * 1024 * 1024).await?;
        let manifest = read_file(
            &path.with_file_name("BuildManifest.plist"),
            32 * 1024 * 1024,
        )
        .await?;
        let _: plist::Dictionary =
            plist::from_bytes(&manifest).context(crate::tr!("BuildManifest.plist non valido."))?;
        let chip = client
            .get_value(Some("UniqueChipID"), None)
            .await?
            .as_unsigned_integer()
            .context(crate::tr!("UniqueChipID assente."))?;
        mounter
            .mount_personalized(provider, image, cache, &manifest, None, chip)
            .await
            .context(crate::tr!(
                "Verifica immagine, trust cache, manifesto e accesso ad Apple."
            ))?;
    }
    ensure!(
        mounted(provider, major).await?,
        crate::tr!("Montaggio non confermato. Ripeti il controllo.")
    );
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub uuid: String,
    pub app: String,
    pub expiry: String,
}

impl std::fmt::Display for Profile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} · {}", self.app, self.expiry)
    }
}

fn profile(data: Vec<u8>) -> Result<Profile> {
    let p = crate::MobileProvision::load_with_bytes(data)?;
    let id = p.uuid().context(crate::tr!("UUID profilo assente."))?;
    Ok(Profile {
        uuid: id.to_owned(),
        app: p
            .entitlements()
            .get("application-identifier")
            .and_then(plist::Value::as_string)
            .unwrap_or(crate::tr!("Profilo senza App ID"))
            .to_owned(),
        expiry: p.expiration_date().to_xml_format(),
    })
}

#[derive(Clone)]
pub struct Profiles {
    pub items: Vec<Profile>,
    pub unreadable: usize,
}

async fn list(client: &mut MisagentClient) -> Result<Profiles> {
    let mut items = Vec::new();
    let mut unreadable = 0;
    for data in client.copy_all().await? {
        match profile(data) {
            Ok(p) => items.push(p),
            Err(_) => unreadable += 1,
        }
    }
    items.sort_by(|a, b| a.expiry.cmp(&b.expiry));
    Ok(Profiles { items, unreadable })
}

pub(super) async fn profiles(
    provider: &UsbmuxdProvider,
    remove: Option<&Profile>,
) -> Result<Profiles> {
    let mut client = MisagentClient::connect(provider).await?;
    let current = list(&mut client).await?;
    let Some(target) = remove else {
        return Ok(current);
    };
    ensure!(
        current.can_remove(target),
        crate::tr!("Profilo cambiato, non leggibile o ambiguo. Aggiorna l’elenco.")
    );
    client.remove(&target.uuid).await?;
    let updated = list(&mut client).await.context(crate::tr!(
        "Rimozione inviata. Ricarica i profili per verificarla."
    ))?;
    ensure!(
        updated.unreadable == 0
            && !updated
                .items
                .iter()
                .any(|p| p.uuid.eq_ignore_ascii_case(&target.uuid)),
        crate::tr!("Rimozione non verificabile. Ricarica i profili.")
    );
    Ok(updated)
}

pub(super) fn launch_options(args: &str, env: &str) -> Result<(Vec<String>, plist::Dictionary)> {
    ensure!(
        !args.contains('\0') && !env.contains('\0'),
        crate::tr!("Carattere nullo non valido.")
    );
    let args =
        shlex::split(args).context(crate::tr!("Controlla le virgolette degli argomenti."))?;
    let mut vars = plist::Dictionary::new();
    for pair in shlex::split(env).context(crate::tr!("Controlla le virgolette delle variabili."))? {
        let (key, value) = pair
            .split_once('=')
            .context(crate::tr!("Usa NOME=valore."))?;
        ensure!(
            !key.is_empty()
                && key.bytes().enumerate().all(|(i, c)| c == b'_'
                    || c.is_ascii_alphabetic()
                    || i > 0 && c.is_ascii_digit()),
            crate::tr!("Nome variabile non valido.")
        );
        ensure!(
            vars.insert(key.to_owned(), value.into()).is_none(),
            crate::tr!("Variabile duplicata.")
        );
    }
    Ok((args, vars))
}

impl Profiles {
    pub fn can_remove(&self, target: &Profile) -> bool {
        let mut matches = self
            .items
            .iter()
            .filter(|p| p.uuid.eq_ignore_ascii_case(&target.uuid));
        self.unreadable == 0 && matches.next() == Some(target) && matches.next().is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_keeps_argument_order_and_checks_environment() {
        let (args, env) = launch_options(
            r#"--title "due parole" --title """#,
            r#"A="due parole" B=x=y"#,
        )
        .unwrap();
        assert_eq!(args, ["--title", "due parole", "--title", ""]);
        assert_eq!(env["A"].as_string(), Some("due parole"));
        assert_eq!(env["B"].as_string(), Some("x=y"));
        for invalid in ["A=1 A=2", "1A=value", "A", "A='", "A=\0"] {
            assert!(launch_options("", invalid).is_err());
        }
        assert!(launch_options("'", "").is_err());
    }

    #[test]
    fn removal_needs_one_matching_current_profile() {
        let xml=br#"prefix<plist version="1.0"><dict>
        <key>UUID</key><string>00000000-1111-2222-3333-444444444444</string>
        <key>ExpirationDate</key><date>2030-01-02T03:04:05Z</date>
        <key>Entitlements</key><dict><key>application-identifier</key><string>TEAM.example.app</string></dict>
        </dict></plist>suffix"#;
        let p = profile(xml.to_vec()).unwrap();
        assert_eq!(p.expiry, "2030-01-02T03:04:05Z");
        assert_eq!(p.app, "TEAM.example.app");
        let mut list = Profiles {
            items: vec![p.clone()],
            unreadable: 0,
        };
        assert!(list.can_remove(&p));
        list.items[0].expiry = "2031-01-01".into();
        assert!(!list.can_remove(&p));
        list.items.push(p.clone());
        assert!(!list.can_remove(&p));
        list.items.remove(0);
        list.unreadable = 1;
        assert!(!list.can_remove(&p));
        assert!(profile(vec![]).is_err());
    }

    #[tokio::test]
    async fn image_inputs_require_regular_nonempty_bounded_files() {
        assert_eq!(image_type(16), "Developer");
        assert_eq!(image_type(17), "Personalized");
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("image.dmg");
        assert!(read_file(&file, 4).await.is_err());
        tokio::fs::write(&file, b"").await.unwrap();
        assert!(read_file(&file, 4).await.is_err());
        tokio::fs::write(&file, b"data").await.unwrap();
        assert!(read_file(&file, 3).await.is_err());
        assert_eq!(read_file(&file, 4).await.unwrap(), b"data");
    }
}
