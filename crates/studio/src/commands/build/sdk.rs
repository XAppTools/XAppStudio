//! Device SDK discovery, persistence and Swift compiler configuration.
#[cfg(test)]
mod tests;
mod xip;
use super::swift_command;
use anyhow::{Context, Result, bail, ensure};
use std::{
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const SDKS: &str = "Platforms/iPhoneOS.platform/Developer/SDKs";
const SWIFT: &str = "Toolchains/XcodeDefault.xctoolchain/usr/lib/swift";
// Source: https://xcodereleases.com/data.json. Preserve release order and archive variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Xcode {
    pub version: &'static str,
    pub build: &'static str,
    size: u64,
    sha1: &'static str,
    path: &'static str,
}
impl std::fmt::Display for Xcode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = self.filename();
        write!(
            f,
            "{} ({})",
            name.trim_end_matches(".xip").replace('_', " "),
            self.build
        )
    }
}
static ARCHIVES: std::sync::LazyLock<Vec<Xcode>> = std::sync::LazyLock::new(|| {
    include_str!("sdk/xcode.txt")
        .lines()
        .map(|line| {
            let mut fields = line.split_ascii_whitespace();
            Xcode {
                version: fields.next().unwrap(),
                build: fields.next().unwrap(),
                size: fields.next().unwrap().parse().unwrap(),
                sha1: fields.next().unwrap(),
                path: fields.next().unwrap(),
            }
        })
        .collect()
});
/// Only final releases are offered to the GUI and to automatic downloads.
/// Keep the full archive index private for manual checksum verification.
pub static XCODE: std::sync::LazyLock<Vec<Xcode>> =
    std::sync::LazyLock::new(|| ARCHIVES.iter().copied().filter(Xcode::stable).collect());

impl Xcode {
    fn filename(self) -> &'static str {
        self.path.split_once('/').unwrap().1
    }
    fn series(self) -> &'static str {
        self.version.split_once('.').unwrap().0
    }
    fn stable(&self) -> bool {
        // Apple omits the .0 from major releases. A candidate may have
        // exactly the same build and checksum as the final release.
        let version = self.version.strip_suffix(".0").unwrap_or(self.version);
        let name = format!("Xcode_{version}");
        let Some((folder, file)) = self.path.split_once('/') else {
            return false;
        };
        folder == name
            && matches!(
                file.strip_prefix(&name),
                Some(".xip" | "_Universal.xip" | "_Apple_silicon.xip")
            )
    }
}
// SHA-256 of the archive matching the release SHA-1 fcff971a9c3737d807eca5d1ee96dca1606b2544.
const CHECKSUM: &str = "7307a3ab8971f034b243b66acec488dfa7d783c64338aed7f85bbd4236ee93b0";

#[derive(Clone, Debug)]
pub struct DeviceSdk {
    pub root: PathBuf,
    pub version: String,
}

/// Mach-O LC_BUILD_VERSION stores a 16-bit major and two 8-bit components.
pub(super) fn version(value: &str) -> Result<u32> {
    let mut parts = value.split('.');
    let major = parts.next().unwrap_or("").parse::<u16>()?;
    let minor = parts.next().unwrap_or("0").parse::<u8>()?;
    let patch = parts.next().unwrap_or("0").parse::<u8>()?;
    ensure!(
        major > 0
            && parts.next().is_none()
            && value.bytes().all(|b| b.is_ascii_digit() || b == b'.'),
        crate::tr!("Versione iOS non valida: {value}",)
    );
    Ok((u32::from(major) << 16) | (u32::from(minor) << 8) | u32::from(patch))
}

impl DeviceSdk {
    pub(super) fn read(root: &Path) -> Result<Self> {
        let root = std::path::absolute(root)?;
        ensure!(
            root.join("usr/lib/libSystem.tbd").is_file()
                && root
                    .join("System/Library/Frameworks/UIKit.framework")
                    .is_dir(),
            crate::tr!("Indica un SDK iPhoneOS per dispositivo fisico")
        );
        let meta: serde_json::Value = serde_json::from_slice(
            &fs::read(root.join("SDKSettings.json"))
                .context(crate::tr!("SDKSettings.json mancante nell’SDK"))?,
        )?;
        let version = meta["Version"]
            .as_str()
            .context(crate::tr!("Versione mancante in SDKSettings.json"))?;
        ensure!(
            meta["CanonicalName"]
                .as_str()
                .is_some_and(|s| s.starts_with("iphoneos")),
            crate::tr!("Seleziona un SDK iPhoneOS per dispositivo, non per simulatore")
        );
        self::version(version)?;
        Ok(Self {
            root,
            version: version.into(),
        })
    }

    /// Windows Clang can inherit the host sysroot from the manifest interpreter.
    /// Pass the Darwin deployment contract directly to the linker.
    pub(super) fn swift_link(&self, cmd: &mut Command, minimum: &str, pm: bool) -> Result<()> {
        if pm {
            cmd.arg("-Xswiftc");
        }
        cmd.arg(format!("-use-ld={}", super::darwin_ld()?.display()));
        if cfg!(windows) {
            for arg in [
                "-platform_version",
                "ios",
                minimum,
                &self.version,
                "-syslibroot",
            ] {
                cmd.arg("-Xlinker").arg(arg);
            }
            cmd.arg("-Xlinker").arg(&self.root);
            if let Some(dir) = resources(&self.root) {
                let runtime = dir.join("clang/lib/darwin/libclang_rt.ios.a");
                if runtime.try_exists()? {
                    cmd.arg("-Xlinker").arg(runtime);
                }
            }
        }
        Ok(())
    }

    fn check_swift(&self) -> Result<()> {
        let resources = resources(&self.root);
        let mut bases = vec![self.root.join("usr/lib/swift")];
        if let Some(dir) = resources {
            bases.push(dir.join("iphoneos"));
        }
        ensure!(
            bases
                .iter()
                .any(|d| d.join("libswiftCore.tbd").is_file()
                    || d.join("libswiftCore.dylib").is_file()),
            crate::tr!(
                "libswiftCore per iPhone assente. Importa Xcode.xip con la toolchain Swift."
            )
        );
        ensure!(
            bases.iter().any(|d| [
                "arm64-apple-ios.swiftinterface",
                "arm64e-apple-ios.swiftinterface",
                "arm64-apple-ios.swiftmodule",
                "arm64.swiftmodule"
            ]
            .iter()
            .any(|file| d.join("Swift.swiftmodule").join(file).is_file())),
            crate::tr!(
                "Manca il modulo Swift ARM64 per iOS. Importa Xcode.xip o seleziona la cartella Developer completa."
            )
        );
        Ok(())
    }

    /// Check real module imports without signing, linking or running project code.
    pub fn probe(&self) -> Result<()> {
        self.check_swift()?;
        let folder = tempfile::tempdir()?;
        let source = folder.path().join("Check.swift");
        fs::write(
            &source,
            "import Swift\nimport UIKit\nimport SwiftUI\nimport WidgetKit\nimport HealthKit\n",
        )?;
        let mut cmd = swift_command(false)?;
        configure(&mut cmd, &self.root, false);
        cmd.arg("-target")
            .arg(format!("arm64-apple-ios{}", self.version))
            .arg("-sdk")
            .arg(&self.root)
            .arg("-typecheck")
            .arg("-module-cache-path")
            .arg(folder.path().join("cache"))
            .arg(source);
        super::run(&mut cmd, crate::tr!("Verifica dei moduli Swift per iOS"))?;
        Ok(())
    }
}

/// A full Xcode tree keeps Swift resources outside the SDK.
pub(super) fn resources(sdk: &Path) -> Option<PathBuf> {
    let developer = sdk.ancestors().nth(5)?;
    if !sdk.parent()?.ends_with(SDKS) {
        return None;
    }
    let path = developer.join(SWIFT);
    (path.join("iphoneos").is_dir() || path.join("shims").is_dir()).then_some(path)
}

pub(super) fn configure(cmd: &mut Command, sdk: &Path, pm: bool) {
    if let Some(dir) = resources(sdk) {
        if pm {
            cmd.arg("-Xswiftc");
        }
        cmd.arg("-resource-dir");
        if pm {
            cmd.arg("-Xswiftc");
        }
        cmd.arg(dir);
    }
}

fn base() -> Result<PathBuf> {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let home =
        PathBuf::from(env::var_os(variable).context(crate::tr!("Cartella utente mancante"))?);
    ensure!(home.is_absolute(), crate::tr!("Cartella utente non valida"));
    Ok(home.join(".xcode"))
}
fn save(base: &Path, sdk: &DeviceSdk) -> Result<()> {
    fs::create_dir_all(base)?;
    let mut tmp = tempfile::NamedTempFile::new_in(base)?;
    serde_json::to_writer(&mut tmp, &sdk.root)?;
    tmp.flush()?;
    tmp.persist(base.join("xapp-sdk.json"))?;
    Ok(())
}

fn saved(base: &Path) -> Result<Option<DeviceSdk>> {
    let config = base.join("xapp-sdk.json");
    if !config.try_exists()? {
        return Ok(None);
    }
    let path: PathBuf = serde_json::from_slice(&fs::read(config)?)?;
    ensure!(
        path.is_absolute(),
        crate::tr!("Percorso SDK salvato non valido")
    );
    DeviceSdk::read(&path)
        .with_context(|| crate::tr!("SDK non più disponibile in {}", path.display()))
        .map(Some)
}

pub fn current() -> Result<Option<DeviceSdk>> {
    let dir = base()?;
    if let Some(sdk) = saved(&dir)? {
        return Ok(Some(sdk));
    }
    if let Some(path) = env::var_os("SDKROOT") {
        return DeviceSdk::read(Path::new(&path)).map(Some);
    }
    Ok(None)
}

/// Locate an SDK selected directly or through an extracted Xcode distribution.
pub fn locate(path: &Path) -> Result<DeviceSdk> {
    if path.join("SDKSettings.json").is_file() {
        return DeviceSdk::read(path);
    }
    for dev in [
        "",
        "Contents/Developer",
        "Developer",
        "Xcode.app/Contents/Developer",
    ] {
        let sdks = path.join(dev).join(SDKS);
        if !sdks.is_dir() {
            continue;
        }
        let mut choices = vec![];
        for item in fs::read_dir(sdks)? {
            let entry = item?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("iPhoneOS")
                && name.ends_with(".sdk")
                && entry.path().join("SDKSettings.json").is_file()
            {
                let sdk = DeviceSdk::read(&entry.path())?;
                choices.push((version(&sdk.version)?, sdk));
            }
        }
        if let Some((_, sdk)) = choices.into_iter().max_by_key(|p| p.0) {
            return Ok(sdk);
        }
    }
    bail!(crate::tr!(
        "Seleziona iPhoneOS.sdk, Developer o Xcode.app per dispositivo fisico."
    ))
}
pub fn remember(sdk: &DeviceSdk) -> Result<()> {
    save(&base()?, &DeviceSdk::read(&sdk.root)?)
}

fn check(cancel: &AtomicBool) -> Result<()> {
    ensure!(
        !cancel.load(Ordering::Relaxed),
        crate::tr!("Operazione annullata")
    );
    Ok(())
}

fn verify(
    release: Xcode,
    mut cache: Option<&mut fs::File>,
    file: &mut fs::File,
    cancel: &AtomicBool,
    status: &dyn Fn(String),
) -> Result<()> {
    use sha2::{Digest, Sha256};
    use std::io::Seek;
    check(cancel)?;
    ensure!(
        file.metadata()?.len() == release.size,
        crate::tr!("Dimensione non valida per {release}",)
    );
    let mut hash = sha1::Sha1::new();
    let mut pinned = (release.build == "27C47").then(Sha256::new);
    let mut buf = vec![0; 1024 * 1024];
    let mut total = 0u64;
    loop {
        check(cancel)?;
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if let Some(out) = &mut cache {
            out.write_all(&buf[..n])?;
        }
        hash.update(&buf[..n]);
        if let Some(h) = &mut pinned {
            h.update(&buf[..n]);
        }
        total += n as u64;
        if total.is_multiple_of(32 * 1024 * 1024) {
            status(crate::tr!(
                "Controllo archivio · {}%",
                total * 100 / release.size
            ));
        }
    }
    ensure!(
        total == release.size
            && hex::encode(hash.finalize()) == release.sha1
            && pinned.is_none_or(|h| hex::encode(h.finalize()) == CHECKSUM),
        crate::tr!("Archivio diverso da {release}. Scaricalo di nuovo da Apple.",)
    );
    file.rewind()?;
    Ok(())
}

fn open_archive(path: &Path) -> Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1); // FILE_SHARE_READ only, including during extraction.
    }
    Ok(options.read(true).open(path)?)
}

/// Candidates are ordered newest first. Prefer the shared cache for equal releases.
fn find_archive(folders: &[PathBuf], releases: &[Xcode]) -> Result<Option<(PathBuf, Xcode)>> {
    let mut best = None;
    let mut rank = releases.len();
    for folder in folders {
        if !folder.is_dir() {
            continue;
        }
        for item in fs::read_dir(folder)? {
            let item = item?;
            let path = item.path();
            if !path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("xip"))
                || !item.file_type()?.is_file()
            {
                continue;
            }
            let size = item.metadata()?.len();
            if let Some(index) = releases[..rank].iter().position(|x| x.size == size) {
                best = Some((path, releases[index]));
                if index == 0 {
                    return Ok(best);
                }
                rank = index;
            }
        }
    }
    Ok(best)
}

/// Verify the opened file and copy downloads into the cache in the same pass.
fn verified_archive(
    dir: &Path,
    path: &Path,
    release: Xcode,
    cancel: &AtomicBool,
    status: &dyn Fn(String),
) -> Result<fs::File> {
    let mut file = open_archive(path)?;
    if release.stable() {
        status(crate::tr!("Verifica di {release}…",));
    } else {
        status(crate::tr!("Verifica archivio XIP…").into());
    }
    let dest = dir.join(release.filename());
    let mut copy = if path.parent() != Some(dir) && !dest.try_exists()? {
        Some(tempfile::NamedTempFile::new_in(dir)?)
    } else {
        None
    };
    verify(
        release,
        copy.as_mut().map(|t| t.as_file_mut()),
        &mut file,
        cancel,
        status,
    )?;
    if let Some(copy) = copy {
        check(cancel)?;
        copy.persist_noclobber(&dest).with_context(|| {
            crate::tr!(
                "Impossibile salvare {}. Verifica spazio e file esistenti.",
                dest.display()
            )
        })?;
    }
    Ok(file)
}

/// Use the user's browser session. No Apple cookies, passwords or tokens enter XAppStudio.
fn download(
    dir: &Path,
    series: Option<&str>,
    cancel: &AtomicBool,
    status: &dyn Fn(String),
) -> Result<(fs::File, Xcode)> {
    let releases = XCODE
        .iter()
        .copied()
        .filter(|x| series.is_none_or(|major| x.series() == major))
        .collect::<Vec<_>>();
    let release = *releases
        .first()
        .context(crate::tr!("Nessuna versione stabile di Xcode compatibile."))?;
    let filename = release.filename();
    let mut folders = vec![dir.to_owned()];
    if let Some(downloads) = dirs::download_dir() {
        folders.push(downloads);
    }
    let start = Instant::now();
    let mut launched = false;
    loop {
        check(cancel)?;
        if let Some((path, found)) = find_archive(&folders, &releases)? {
            return Ok((verified_archive(dir, &path, found, cancel, status)?, found));
        }
        if !launched {
            open::that(format!(
                "https://developer.apple.com/services-account/download?path=/Developer_Tools/{}",
                release.path
            ))
            .context(crate::tr!(
                "Impossibile aprire il browser. Salva il file XIP di Apple in Download e riprova."
            ))?;
            status(crate::tr!(
                "Completa l’accesso ad Apple nel browser. Salva {filename} in Download o in {}. L’importazione partirà da sola.",
                dir.display()
            ));
            launched = true;
        }
        ensure!(
            start.elapsed() < Duration::from_secs(3600),
            crate::tr!("Download non rilevato. Salva il file XIP in Download e riprova.")
        );
        std::thread::sleep(Duration::from_millis(850));
    }
}

pub fn ddi_path() -> Result<PathBuf> {
    Ok(base()?.join("iOS_DDI-27C47.dmg"))
}

#[derive(Clone, Debug)]
pub struct DdiImage {
    pub release: Xcode,
    pub path: PathBuf,
    pub digest: String,
}

/// Keep DDI selection independent of the build SDK.
pub fn extract_ddi(
    selected: Xcode,
    path: Option<&Path>,
    cancel: &AtomicBool,
    status: &dyn Fn(String),
) -> Result<DdiImage> {
    use sha2::{Digest, Sha256};
    let dir = base()?;
    fs::create_dir_all(&dir)?;
    let (file, release) = if let Some(path) = path {
        let size = fs::metadata(path)?.len();
        let release = *XCODE
            .iter()
            .find(|r| r.size == size && r.series() == selected.series())
            .context(crate::tr!(
                "Archivio Xcode sconosciuto o incompatibile con la versione iOS."
            ))?;
        (
            verified_archive(&dir, path, release, cancel, status)?,
            release,
        )
    } else {
        download(&dir, Some(selected.series()), cancel, status)?
    };
    let mut image = tempfile::NamedTempFile::new_in(&dir)?;
    xip::ddi(file, image.as_file_mut(), cancel, status)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 1024 * 1024];
    loop {
        check(cancel)?;
        let n = image.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    let digest = hex::encode(hash.finalize());
    let path = dir.join(format!("iOS_DDI-{}.dmg", release.build));
    image.persist(&path)?;
    Ok(DdiImage {
        release,
        path,
        digest,
    })
}

pub fn install(
    path: Option<&Path>,
    cancel: &AtomicBool,
    status: &dyn Fn(String),
) -> Result<DeviceSdk> {
    let dir = base()?;
    fs::create_dir_all(&dir)?;
    let file = if let Some(path) = path {
        let size = fs::metadata(path)?.len();
        let known = ARCHIVES
            .iter()
            .find(|x| {
                path.file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case(x.filename()))
            })
            .or_else(|| ARCHIVES.iter().find(|x| x.size == size));
        if let Some(release) = known {
            verified_archive(&dir, path, *release, cancel, status)?
        } else {
            open_archive(path)?
        }
    } else {
        download(&dir, None, cancel, status)?.0
    };
    unpack(&dir, file, cancel, status)
}

fn unpack(
    dir: &Path,
    file: fs::File,
    cancel: &AtomicBool,
    status: &dyn Fn(String),
) -> Result<DeviceSdk> {
    let stage = tempfile::Builder::new()
        .prefix("staging-")
        .tempdir_in(dir)?;
    let developer = stage.path().join("Developer");
    xip::extract(file, &developer, cancel, status)?;
    let sdk = locate(&developer)?;
    ensure!(
        matches!(sdk.version.split('.').next(), Some("26" | "27")),
        crate::tr!("Usa Xcode 26 o 27 con il relativo SDK iPhoneOS.")
    );
    // A valid device SDK remains usable for Clang even if Swift imports fail.
    // The setup dialog probes the installed toolchain and shows the diagnostic.
    check(cancel)?;
    let name = format!("iPhoneOS-{}", sdk.version);
    let mut dest = dir.join(&name);
    // Keep an older installation intact even if it is incomplete or in use.
    if dest.try_exists()? {
        let unique = stage
            .path()
            .file_name()
            .context(crate::tr!("Cartella di installazione mancante"))?;
        dest = dir.join(format!("{name}-{}", unique.to_string_lossy()));
    }
    let relative = sdk.root.strip_prefix(stage.path())?;
    fs::rename(stage.path(), &dest).context(crate::tr!(
        "Impossibile installare l’SDK nella cartella .xcode"
    ))?;
    Ok(DeviceSdk {
        root: dest.join(relative),
        version: sdk.version,
    })
}
