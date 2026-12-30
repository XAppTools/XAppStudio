use super::{App, Msg, Page};
use anyhow::{Context, Result, ensure};
use futures::SinkExt;
use iced::Task;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use xapp_signer::{REPOSITORY, VERSION, get_data_path, tr};

const DAY: u64 = 86400;

fn asset_name(os: &str, arch: &str) -> Result<&'static str> {
    Ok(match (os, arch) {
        ("windows", "x86_64") => "XApp-Signer-windows-x64-setup.exe",
        ("windows", "aarch64") => "XApp-Signer-windows-arm64-setup.exe",
        ("linux", "x86_64") => "XApp-Signer-linux-x86_64.AppImage",
        ("linux", "aarch64") => "XApp-Signer-linux-aarch64.AppImage",
        _ => anyhow::bail!("{os}/{arch}"),
    })
}

fn version(number: &str) -> Option<[u16; 3]> {
    let mut parts = number.split('.');
    let mut values = [0; 3];
    for part in &mut values {
        let s = parts.next()?;
        if !s.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        *part = s.parse().ok()?;
    }
    parts.next().is_none().then_some(values)
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Package {
    pub tag: String,
    name: &'static str,
    size: u64,
    digest: [u8; 32],
}

fn select(release: Release, current: &str, name: &'static str) -> Result<Option<Package>> {
    let invalid = tr!("Release GitHub non valida.");
    ensure!(!release.draft && !release.prerelease, invalid);
    let tag = release.tag_name;
    let number = tag.strip_prefix('v').context(invalid)?;
    let [year, month, day] = version(number).context(invalid)?;
    let days = match month {
        2 if year % 4 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    ensure!(
        number.len() == 8 && number.split('.').all(|s| s.len() == 2) && (1..=days).contains(&day),
        invalid
    );
    if [year, month, day] <= version(current).context(invalid)? {
        return Ok(None);
    }
    let mut assets = release.assets.into_iter().filter(|a| a.name == name);
    let asset = assets.next().context(invalid)?;
    ensure!(
        assets.next().is_none() && (1..=2_147_483_648).contains(&asset.size),
        invalid
    );
    let hash = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .context(invalid)?;
    let mut digest = [0; 32];
    hex::decode_to_slice(hash, &mut digest).context(invalid)?;
    Ok(Some(Package {
        tag,
        name,
        size: asset.size,
        digest,
    }))
}

fn client(seconds: u64) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(seconds))
        .connect_timeout(Duration::from_secs(10))
        .user_agent(format!("XApp-Signer/{VERSION}"))
        .build()?)
}

async fn latest() -> Result<Option<Package>> {
    let mut response = client(20)?
        .get(format!(
            "https://api.github.com/repos/{REPOSITORY}/releases/latest"
        ))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?
        .error_for_status()?;
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            data.len() + chunk.len() <= 2 * 1024 * 1024,
            tr!("Release GitHub non valida.")
        );
        data.extend_from_slice(&chunk);
    }
    select(
        serde_json::from_slice(&data)?,
        VERSION,
        asset_name(std::env::consts::OS, std::env::consts::ARCH)?,
    )
}

// Record the attempt before contacting GitHub, even if the request later fails.
fn claim(dir: &Path, now: u64) -> Result<u64> {
    let path = dir.join("last-update-check");
    match fs::read_to_string(&path) {
        Ok(value) => {
            if let Ok(last) = value.trim().parse::<u64>()
                && let Some(age) = now.checked_sub(last)
                && age < DAY
            {
                return Ok(DAY - age);
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    write!(tmp, "{now}")?;
    tmp.persist(path)?;
    Ok(0)
}

async fn download(
    package: &Package,
    tx: &mut futures::channel::mpsc::Sender<Event>,
) -> Result<PathBuf> {
    use tokio::io::AsyncWriteExt;
    let dir = get_data_path()?.join("updates").join(&package.tag);
    fs::create_dir_all(&dir)?;
    let mut response = client(900)?
        .get(format!(
            "https://github.com/{REPOSITORY}/releases/download/{}/{}",
            package.tag, package.name
        ))
        .send()
        .await?
        .error_for_status()?;
    let (file, tmp) = tempfile::NamedTempFile::new_in(&dir)?.into_parts();
    let mut file = tokio::fs::File::from_std(file);
    let mut hash = Sha256::new();
    let mut written = 0u64;
    let mut percent = 0;
    while let Some(chunk) = response.chunk().await? {
        written += chunk.len() as u64;
        ensure!(
            written <= package.size,
            tr!("Verifica del pacchetto non riuscita.")
        );
        hash.update(&chunk);
        file.write_all(&chunk).await?;
        let next = (written * 100 / package.size).min(99) as u8;
        if next > percent {
            percent = next;
            tx.send(Event::Progress(next)).await?;
        }
    }
    file.flush().await?;
    drop(file);
    verify(package, written, hash)?;
    let path = dir.join(package.name);
    tmp.persist(&path)?;
    Ok(path)
}

fn verify(package: &Package, size: u64, hash: Sha256) -> Result<()> {
    ensure!(
        size == package.size && hash.finalize()[..] == package.digest,
        tr!("Verifica del pacchetto non riuscita.")
    );
    Ok(())
}

#[cfg(windows)]
fn install(package: &Package, path: &Path) -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    // Keep write and delete sharing disabled through process creation.
    let mut file = fs::OpenOptions::new().read(true).share_mode(1).open(path)?;
    verify_file(package, &mut file, std::io::sink())?;
    std::process::Command::new(path)
        .arg("/XAPPUPDATE=1")
        .spawn()?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn install(package: &Package, path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut file = fs::File::open(path)?;
    if let Some(target) = std::env::var_os("APPIMAGE").map(PathBuf::from) {
        ensure!(
            target.is_absolute() && target.symlink_metadata()?.is_file(),
            tr!("Percorso non valido")
        );
        let mut header = [0; 11];
        fs::File::open(&target)?.read_exact(&mut header)?;
        ensure!(&header[8..] == b"AI\x02", tr!("Percorso non valido"));
        let mut tmp =
            tempfile::NamedTempFile::new_in(target.parent().context(tr!("Percorso non valido"))?)?;
        verify_file(package, &mut file, &mut tmp)?;
        tmp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o755))?;
        tmp.as_file().sync_all()?;
        tmp.persist(target)?;
    } else {
        verify_file(package, &mut file, std::io::sink())?;
        file.set_permissions(fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

fn verify_file(package: &Package, file: &mut fs::File, mut output: impl Write) -> Result<()> {
    let mut hash = Sha256::new();
    let mut buf = [0; 65536];
    let mut size = 0;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        ensure!(
            size <= package.size,
            tr!("Verifica del pacchetto non riuscita.")
        );
        hash.update(&buf[..n]);
        output.write_all(&buf[..n])?;
    }
    verify(package, size, hash)
}

#[derive(Default)]
pub enum State {
    #[default]
    Idle,
    Checking,
    Current,
    Available(Package),
    Downloading(u8),
    Ready(Package, PathBuf),
    Installing,
    Installed(PathBuf),
    Failed(String),
}

#[derive(Clone)]
pub enum Event {
    Automatic,
    Check,
    Due,
    Checked(bool, Result<Option<Package>, String>),
    Dismiss,
    Download,
    Progress(u8),
    Downloaded(Package, Result<PathBuf, String>),
    Install,
    Installed(Result<PathBuf, String>),
}

pub fn after(seconds: u64) -> Task<Msg> {
    Task::perform(
        async move { tokio::time::sleep(Duration::from_secs(seconds)).await },
        |_| Msg::Update(Event::Automatic),
    )
}

async fn due() -> Event {
    loop {
        let delay = tokio::task::spawn_blocking(|| -> Result<u64> {
            claim(
                &get_data_path()?,
                SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
            )
        })
        .await;
        match delay {
            Ok(Ok(0)) => return Event::Due,
            Ok(Ok(wait)) => tokio::time::sleep(Duration::from_secs(wait)).await,
            Ok(Err(e)) => return Event::Checked(true, Err(e.to_string())),
            Err(e) => return Event::Checked(true, Err(e.to_string())),
        }
    }
}

impl App {
    pub fn update_release(&mut self, event: Event) -> Task<Msg> {
        let settings = matches!(self.page, Page::Settings);
        match event {
            Event::Automatic => return Task::perform(due(), Msg::Update),
            Event::Due | Event::Check => {
                let auto = matches!(event, Event::Due);
                if matches!(
                    self.updates,
                    State::Checking
                        | State::Downloading(_)
                        | State::Installing
                        | State::Installed(_)
                ) {
                    return if auto { after(DAY) } else { Task::none() };
                }
                if auto && matches!(self.updates, State::Ready(..)) {
                    return after(DAY);
                }
                if !auto && !settings {
                    return Task::none();
                }
                self.updates = State::Checking;
                return Task::perform(latest(), move |r| {
                    Msg::Update(Event::Checked(auto, r.map_err(|e| e.to_string())))
                });
            }
            Event::Checked(auto, result) => {
                self.updates = match result {
                    Ok(Some(pkg)) => State::Available(pkg),
                    Ok(None) => State::Current,
                    Err(error) => State::Failed(error),
                };
                self.update_notice = matches!(self.updates, State::Available(_));
                if auto {
                    return after(DAY);
                }
            }
            Event::Dismiss => self.update_notice = false,
            Event::Download if settings => {
                let State::Available(package) = &self.updates else {
                    return Task::none();
                };
                let package = package.clone();
                self.update_notice = false;
                self.updates = State::Downloading(0);
                return Task::run(
                    iced::stream::channel(4, async move |mut tx| {
                        let result = download(&package, &mut tx).await.map_err(|e| e.to_string());
                        let _ = tx.send(Event::Downloaded(package, result)).await;
                    }),
                    Msg::Update,
                );
            }
            Event::Progress(n) => self.updates = State::Downloading(n),
            Event::Downloaded(package, result) => {
                self.updates = match result {
                    Ok(path) => State::Ready(package, path),
                    Err(error) => State::Failed(error),
                };
                self.update_notice = true;
            }
            Event::Install if settings && !self.schedules.busy => {
                let State::Ready(package, path) = &self.updates else {
                    return Task::none();
                };
                let (package, path) = (package.clone(), path.clone());
                self.updates = State::Installing;
                self.update_notice = false;
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || install(&package, &path).map(|_| path))
                            .await
                            .map_err(|e| e.to_string())?
                            .map_err(|e| e.to_string())
                    },
                    |result| Msg::Update(Event::Installed(result)),
                );
            }
            Event::Installed(Ok(path)) => {
                if cfg!(windows) {
                    return iced::exit();
                }
                self.updates = State::Installed(path);
            }
            Event::Installed(Err(error)) => self.updates = State::Failed(error),
            _ => {}
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NAME: &str = "XApp-Signer-windows-x64-setup.exe";

    fn release(tag: &str) -> Release {
        serde_json::from_value(serde_json::json!({
            "tag_name": tag, "prerelease": false, "draft": false,
            "assets":[{"name":NAME,"size":3,"digest":format!("sha256:{}",hex::encode(Sha256::digest(b"abc")))}]
        })).unwrap()
    }

    #[test]
    fn stable_calendar_versions_and_platforms() {
        for (os, arch, name) in [
            ("windows", "x86_64", NAME),
            ("windows", "aarch64", "XApp-Signer-windows-arm64-setup.exe"),
            ("linux", "x86_64", "XApp-Signer-linux-x86_64.AppImage"),
            ("linux", "aarch64", "XApp-Signer-linux-aarch64.AppImage"),
        ] {
            assert_eq!(asset_name(os, arch).unwrap(), name);
        }
        assert!(asset_name("linux", "x86").is_err());
        assert!(
            select(release("v28.02.29"), "1.0.0", NAME)
                .unwrap()
                .is_some()
        );
        assert!(
            select(release("v27.01.01"), "26.12.31", NAME)
                .unwrap()
                .is_some()
        );
        for v in ["27.01.01", "27.12.31"] {
            assert!(select(release("v27.01.01"), v, NAME).unwrap().is_none());
        }
        for tag in [
            "v27.02.29",
            "v27.00.01",
            "v27.04.31",
            "27.01.01",
            "v27.1.01",
            "v27.01.01-rc1",
            "v27.01.01/path",
        ] {
            assert!(select(release(tag), "1.0.0", NAME).is_err());
        }
        for mutate in [
            (|r: &mut Release| r.draft = true) as fn(&mut Release),
            |r| r.prerelease = true,
            |r| r.assets.clear(),
            |r| r.assets[0].digest = None,
            |r| r.assets[0].size = 0,
            |r| r.assets[0].name.push_str(".bad"),
        ] {
            let mut r = release("v27.01.01");
            mutate(&mut r);
            assert!(select(r, "1.0.0", NAME).is_err());
        }
    }

    #[test]
    fn automatic_attempt_survives_restart_and_clock_changes() {
        let dir = tempfile::tempdir().unwrap();
        for (now, wait) in [(100, 0), (101, DAY - 1), (DAY + 100, 0), (10, 0), (10, DAY)] {
            assert_eq!(claim(dir.path(), now).unwrap(), wait);
        }
    }

    #[test]
    fn recheck_local_bytes_before_installation() {
        let pkg = select(release("v27.01.01"), "1.0.0", NAME)
            .unwrap()
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(NAME);
        for bytes in ["abc", "xbc", "ab", "abcd"] {
            fs::write(&path, bytes).unwrap();
            let mut output = Vec::new();
            let verified = verify_file(&pkg, &mut fs::File::open(&path).unwrap(), &mut output);
            assert_eq!(verified.is_ok(), bytes == "abc");
            if bytes == "abc" {
                assert_eq!(output, b"abc");
            }
        }
    }

    #[test]
    fn notice_and_manual_check_in_settings() {
        let mut app = App {
            primary: Some(iced::window::Id::unique()),
            ..App::default()
        };
        let size = iced::Size::new(530., 430.);
        let _ = app.update(Msg::Update(Event::Checked(
            true,
            Ok(select(release("v27.01.01"), "1.0.0", NAME).unwrap()),
        )));
        assert!(app.update_notice);
        let _ = app.update(Msg::Update(Event::Dismiss));
        assert!(!app.update_notice);
        assert!(matches!(app.updates, State::Available(_)));
        let _ = app.update(Msg::Settings);
        let buttons = crate::tests::click_view(&app, size, |labels| {
            [
                labels[tr!("Scarica aggiornamento")],
                labels[tr!("Verifica ora")],
            ]
        });
        assert!(matches!(
            buttons.as_slice(),
            [Msg::Update(Event::Download), Msg::Update(Event::Check)]
        ));
        let _ = app.update(Msg::Update(Event::Check));
        assert!(matches!(app.updates, State::Checking));
        let _ = app.update(Msg::Update(Event::Checked(false, Ok(None))));
        assert!(matches!(app.updates, State::Current));
    }
}
