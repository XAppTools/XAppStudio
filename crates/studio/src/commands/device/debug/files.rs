use anyhow::{Context, Result, bail, ensure};
use idevice::{
    IdeviceError, IdeviceService,
    afc::{AfcClient, FileInfo, errors::AfcError, opcode::AfcFopenMode},
};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    fs,
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    time::timeout,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Access {
    System,
    Media,
}

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub info: Result<FileInfo, String>,
}
impl Entry {
    pub fn folder(&self) -> bool {
        self.info.as_ref().is_ok_and(|i| i.st_ifmt == "S_IFDIR")
    }
    pub fn transferable(&self) -> bool {
        self.info
            .as_ref()
            .is_ok_and(|i| matches!(i.st_ifmt.as_str(), "S_IFDIR" | "S_IFREG"))
    }
}

fn valid_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\0', '\u{fffd}'])
}
fn local_name(name: &str) -> Result<&str> {
    ensure!(
        valid_name(name) && !name.contains('\\'),
        crate::tr!("Nome non valido: {name}",)
    );
    #[cfg(windows)]
    {
        let stem = name
            .split('.')
            .next()
            .unwrap()
            .trim_end()
            .to_ascii_uppercase();
        let reserved = stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|s| s.chars().count() == 1 && "0123456789¹²³".contains(s));
        ensure!(
            !reserved
                && !matches!(
                    stem.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                )
                && !name.ends_with(['.', ' '])
                && !name.contains([':', '*', '?', '"', '<', '>', '|'])
                && !name.chars().any(char::is_control),
            crate::tr!("Nome incompatibile con Windows: {name}",)
        );
    }
    Ok(name)
}
pub fn child(dir: &str, name: &str) -> String {
    format!("{}/{name}", dir.trim_end_matches('/'))
}

async fn usb<T>(future: impl Future<Output = Result<T, IdeviceError>>) -> Result<T> {
    Ok(timeout(Duration::from_secs(25), future)
        .await
        .context(crate::tr!("Tempo scaduto. Verifica il cavo USB."))??)
}
async fn connect(udid: String, access: Option<Access>) -> Result<(Access, AfcClient)> {
    let provider = timeout(Duration::from_secs(25), super::usb_provider(udid)).await??;
    if access != Some(Access::Media) {
        match usb(AfcClient::new_afc2(&provider)).await {
            Ok(client) => return Ok((Access::System, client)),
            Err(e) if access.is_some() => {
                return Err(e.context(crate::tr!("AFC2 non disponibile. Riapri Esplora file.")));
            }
            Err(e) => return Ok((
                Access::Media,
                usb(AfcClient::connect(&provider)).await.with_context(|| {
                    crate::tr!(
                        "AFC2: {e:#}. AFC non disponibile. Sblocca l’iPhone e verifica il pairing.",
                    )
                })?,
            )),
        }
    }
    Ok((Access::Media, usb(AfcClient::connect(&provider)).await?))
}
async fn check_dir(client: &mut AfcClient, path: &str) -> Result<()> {
    if path == "/" {
        return Ok(());
    }
    let mut at = String::new();
    for name in path
        .strip_prefix('/')
        .context(crate::tr!("Percorso non assoluto"))?
        .split('/')
    {
        ensure!(valid_name(name), crate::tr!("Percorso iPhone non valido"));
        at = child(&at, name);
        ensure!(
            usb(client.get_file_info(&at[..])).await?.st_ifmt == "S_IFDIR",
            crate::tr!("Cartella non valida o collegamento: {at}",)
        );
    }
    Ok(())
}
async fn names(client: &mut AfcClient, path: &str) -> Result<Vec<String>> {
    let mut names = usb(client.list_dir(path)).await?;
    names.retain(|n| !matches!(n.as_str(), "." | ".."));
    ensure!(
        names.iter().all(|n| valid_name(n)),
        crate::tr!("La cartella contiene nomi non validi o non decodificabili.")
    );
    Ok(names)
}
pub async fn list(
    udid: String,
    access: Option<Access>,
    path: &str,
) -> Result<(Access, Vec<Entry>)> {
    let (access, mut client) = connect(udid, access).await?;
    check_dir(&mut client, path).await?;
    let mut entries = Vec::new();
    for name in names(&mut client, path).await? {
        let info = match usb(client.get_file_info(child(path, &name))).await {
            Ok(i) => Ok(i),
            Err(e) if matches!(e.downcast_ref::<IdeviceError>(), Some(IdeviceError::Afc(_))) => {
                Err(e.to_string())
            }
            Err(e) => return Err(e),
        };
        entries.push(Entry { name, info });
    }
    entries.sort_by_cached_key(|e| (!e.folder(), e.name.to_lowercase()));
    Ok((access, entries))
}

const MAX_PREVIEW_BYTES: usize = 16 * 1024 * 1024;
fn image_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| {
        ["jpg", "jpeg", "png", "heic", "heif"]
            .iter()
            .any(|e| ext.eq_ignore_ascii_case(e))
    })
}
impl Entry {
    pub fn previewable(&self) -> bool {
        self.transferable()
            && image_name(&self.name)
            && (self.folder()
                || self
                    .info
                    .as_ref()
                    .is_ok_and(|i| i.size <= MAX_PREVIEW_BYTES))
    }
}

pub struct PreviewReader {
    client: AfcClient,
    dir: String,
}
impl PreviewReader {
    pub async fn open(udid: String, access: Access, dir: String) -> Result<Self> {
        let (_, mut client) = connect(udid, Some(access)).await?;
        check_dir(&mut client, &dir).await?;
        Ok(Self { client, dir })
    }
    pub async fn read(&mut self, name: &str) -> Result<Vec<u8>> {
        ensure!(
            valid_name(name) && image_name(name),
            crate::tr!("Nome immagine non valido")
        );
        let mut path = child(&self.dir, name);
        let mut info = usb(self.client.get_file_info(path.as_str())).await?;
        if info.st_ifmt == "S_IFDIR" {
            let mut candidates = names(&mut self.client, &path).await?;
            candidates.sort_unstable_by_key(|s| !image_name(s));
            for candidate in candidates {
                let nested = child(&path, &candidate);
                let item = usb(self.client.get_file_info(nested.as_str())).await?;
                if item.st_ifmt == "S_IFREG" && (1..=MAX_PREVIEW_BYTES).contains(&item.size) {
                    path = nested;
                    info = item;
                    break;
                }
            }
        }
        ensure!(
            info.st_ifmt == "S_IFREG" && (1..=MAX_PREVIEW_BYTES).contains(&info.size),
            crate::tr!("Anteprima non disponibile")
        );
        let mut input = usb(self.client.open(path, AfcFopenMode::RdOnly)).await?;
        let mut bytes = Vec::with_capacity(info.size);
        let copied = copy_bytes(&mut input, &mut bytes, info.size as u64).await;
        let closed = usb(input.close()).await;
        copied?;
        closed?;
        Ok(bytes)
    }
}

pub enum Transfer {
    Import(Vec<PathBuf>),
    Export(String, PathBuf),
}

async fn copy_bytes(
    mut source: impl AsyncRead + Unpin,
    mut dest: impl AsyncWrite + Unpin,
    mut remaining: u64,
) -> Result<()> {
    let mut buffer = vec![0; 256 * 1024];
    while remaining > 0 {
        let n = remaining.min(buffer.len() as u64) as usize;
        timeout(Duration::from_secs(60), source.read_exact(&mut buffer[..n])).await??;
        timeout(Duration::from_secs(60), dest.write_all(&buffer[..n])).await??;
        remaining -= n as u64;
    }
    dest.flush().await?;
    Ok(())
}

async fn export(client: &mut AfcClient, path: &str, name: &str, folder: &Path) -> Result<()> {
    let mut todo = vec![(child(path, local_name(name)?), folder.join(name))];
    while let Some((remote, local)) = todo.pop() {
        let info = usb(client.get_file_info(remote.as_str()))
            .await
            .with_context(|| remote.clone())?;
        match info.st_ifmt.as_str() {
            "S_IFDIR" => {
                fs::create_dir(&local).await.with_context(|| {
                    crate::tr!(
                        "Impossibile creare {}. Scegli una destinazione libera.",
                        local.display()
                    )
                })?;
                for name in names(client, &remote).await? {
                    todo.push((child(&remote, &name), local.join(local_name(&name)?)));
                }
            }
            "S_IFREG" => {
                let tmp = tempfile::NamedTempFile::new_in(local.parent().unwrap())?;
                let mut out = fs::File::from_std(tmp.reopen()?);
                let mut input = usb(client.open(remote.as_str(), AfcFopenMode::RdOnly)).await?;
                let copied = copy_bytes(&mut input, &mut out, info.size as u64).await;
                let closed = usb(input.close()).await;
                copied.with_context(|| remote.clone())?;
                closed?;
                drop(out);
                tmp.persist_noclobber(&local).with_context(|| {
                    crate::tr!(
                        "Impossibile salvare {}. Scegli una destinazione libera.",
                        local.display()
                    )
                })?;
            }
            _ => bail!(crate::tr!(
                "Collegamento o file speciale non copiabile: {remote}",
            )),
        }
    }
    Ok(())
}

async fn vacant(client: &mut AfcClient, path: &str) -> Result<()> {
    match timeout(Duration::from_secs(25), client.get_file_info(path)).await? {
        Err(IdeviceError::Afc(AfcError::ObjectNotFound)) => Ok(()),
        Ok(_) => bail!(crate::tr!(
            "Esiste già {path}. Scegli un altro nome o cartella.",
        )),
        Err(e) => Err(e.into()),
    }
}

async fn import(client: &mut AfcClient, path: &str, paths: Vec<PathBuf>) -> Result<()> {
    let mut todo: Vec<_> = paths.into_iter().map(|p| (path.to_owned(), p)).collect();
    while let Some((parent, local)) = todo.pop() {
        let name = local
            .file_name()
            .and_then(|n| n.to_str())
            .context(crate::tr!("Nome locale non valido"))?;
        ensure!(valid_name(name), crate::tr!("Nome non valido: {name}",));
        let remote = child(&parent, name);
        let meta = fs::symlink_metadata(&local).await?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                meta.file_attributes() & 0x400 == 0,
                crate::tr!("Punto di analisi non copiabile: {name}",)
            );
        }
        ensure!(
            meta.is_dir() || meta.is_file(),
            crate::tr!("Collegamento o file speciale non copiabile: {name}",)
        );
        vacant(client, &remote).await?;
        if meta.is_dir() {
            usb(client.mk_dir(remote.as_str()))
                .await
                .with_context(|| remote.clone())?;
            let mut entries = fs::read_dir(local).await?;
            while let Some(entry) = entries.next_entry().await? {
                todo.push((remote.clone(), entry.path()));
            }
        } else {
            let input = fs::File::open(&local).await?;
            let tmp = child(&parent, &format!(".xapp-{}.part", uuid::Uuid::new_v4()));
            let mut out = usb(client.open(tmp.as_str(), AfcFopenMode::WrOnly))
                .await
                .with_context(|| remote.clone())?;
            let copied = copy_bytes(input, &mut out, meta.len()).await;
            let closed = usb(out.close()).await;
            let result: Result<()> = async {
                copied?;
                closed?;
                ensure!(
                    usb(client.get_file_info(tmp.as_str())).await?.size as u64 == meta.len(),
                    crate::tr!("Dimensione errata")
                );
                vacant(client, &remote).await?;
                usb(client.rename(tmp.as_str(), remote.as_str())).await
            }
            .await;
            if let Err(e) = result {
                if let Err(cleanup) = usb(client.remove(tmp.as_str())).await {
                    bail!(crate::tr!(
                        "{remote}: {e:#}. Verifica il file temporaneo {tmp}: {cleanup:#}",
                    ));
                }
                return Err(e.context(remote));
            }
        }
    }
    Ok(())
}

pub async fn transfer(udid: String, access: Access, path: &str, op: Transfer) -> Result<()> {
    let (_, mut client) = connect(udid, Some(access)).await?;
    check_dir(&mut client, path).await?;
    match op {
        Transfer::Import(paths) => import(&mut client, path, paths).await,
        Transfer::Export(name, folder) => export(&mut client, path, &name, &folder).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use idevice::{
        Idevice,
        afc::{
            opcode::AfcOpcode::*,
            packet::{AfcPacket, AfcPacketHeader},
        },
    };

    #[tokio::test]
    async fn nested_folder_roundtrip_and_existing_targets() {
        let (client, server) = tokio::io::duplex(8192);
        let mut client = AfcClient::new(Idevice::new(Box::new(client), "test"));
        let fake = tokio::spawn(async move {
            let mut device = Idevice::new(Box::new(server), "test");
            let mut stored = Vec::new();
            let mut published = false;
            while let Ok(request) = AfcPacket::read(&mut device).await {
                let mut header = request.header;
                let mut data = vec![];
                let mut extra = 0u64.to_le_bytes().to_vec();
                let path = String::from_utf8_lossy(&request.header_payload);
                header.operation = match header.operation {
                    GetFileInfo if !published && !path.ends_with(".part") => {
                        extra = 8u64.to_le_bytes().to_vec();
                        Status
                    }
                    GetFileInfo => {
                        let kind = if path == "/docs" || path == "/IMG_01.JPG" {
                            "S_IFDIR"
                        } else {
                            "S_IFREG"
                        };
                        data=format!("st_ifmt\0{kind}\0st_size\0{}\0st_blocks\01\0st_birthtime\01\0st_mtime\01\0st_nlink\01\0",stored.len()).into_bytes();
                        extra.clear();
                        Data
                    }
                    MakeDir => {
                        assert_eq!(path, "/docs");
                        Status
                    }
                    ReadDir => {
                        extra.clear();
                        data = b".\0..\0note\0".to_vec();
                        Data
                    }
                    FileOpen => {
                        extra = 1u64.to_le_bytes().to_vec();
                        FileOpenRes
                    }
                    Write => {
                        stored.extend(request.payload);
                        Status
                    }
                    FileClose => Status,
                    RenamePath => {
                        assert!(path.ends_with("\0/docs/note\0"));
                        published = true;
                        Status
                    }
                    Read => {
                        extra.clear();
                        data = stored.clone();
                        Data
                    }
                    other => panic!("Unexpected {other:?}"),
                };
                header.header_payload_len = AfcPacketHeader::LEN + extra.len() as u64;
                header.entire_len = header.header_payload_len + data.len() as u64;
                device
                    .send_raw(
                        &AfcPacket {
                            header,
                            header_payload: extra,
                            payload: data,
                        }
                        .serialize(),
                    )
                    .await
                    .unwrap();
            }
        });
        let root = tempfile::tempdir().unwrap();
        let docs = root.path().join("docs");
        fs::create_dir(&docs).await.unwrap();
        fs::write(docs.join("note"), b"ciao").await.unwrap();
        import(&mut client, "/", vec![docs.clone()]).await.unwrap();
        assert!(import(&mut client, "/", vec![docs]).await.is_err());
        let dest = tempfile::tempdir().unwrap();
        export(&mut client, "/", "docs", dest.path()).await.unwrap();
        assert!(export(&mut client, "/", "docs", dest.path()).await.is_err());
        assert_eq!(
            fs::read(dest.path().join("docs/note")).await.unwrap(),
            b"ciao"
        );
        let mut reader = PreviewReader {
            client,
            dir: "/".into(),
        };
        assert_eq!(reader.read("IMG_01.JPG").await.unwrap(), b"ciao");
        assert!(reader.read("../image.jpg").await.is_err());
        drop(reader);
        fake.await.unwrap();
    }
    #[test]
    fn preview_names_include_camera_photos_but_exclude_sidecars_and_video() {
        for name in [
            "IMG_1001.HEIC",
            "photo.HeIf",
            "photo.jpg",
            "photo.JPEG",
            "photo.png",
        ] {
            assert!(image_name(name));
        }
        for name in ["IMG_1001.AAE", "IMG_1001.MOV", "photo.heic.txt"] {
            assert!(!image_name(name));
        }
    }
    #[test]
    fn afc_names_are_single_ios_components() {
        for name in ["", ".", "..", "../etc", "/var", "a\0b", "a\u{fffd}"] {
            assert!(!valid_name(name));
        }
        assert!(valid_name(".foto città"));
        assert!(local_name("..\\a").is_err());
        #[cfg(windows)]
        for name in ["NUL.txt", "a:b", "COM1", "a."] {
            assert!(local_name(name).is_err());
        }
    }
    #[tokio::test]
    async fn chunks_preserve_content_and_detect_short_reads() {
        let bytes = vec![42; 530000];
        let mut dest = Vec::new();
        copy_bytes(&bytes[..], &mut dest, bytes.len() as u64)
            .await
            .unwrap();
        assert_eq!(bytes, dest);
        assert!(
            copy_bytes(&bytes[..], tokio::io::sink(), bytes.len() as u64 + 1)
                .await
                .is_err()
        );
    }
}
