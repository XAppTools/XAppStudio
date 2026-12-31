//! Apple SDK discovery, persistence and Swift compiler configuration.
#[cfg(test)]
mod tests;
mod xip;
use super::{Destination, swift_command};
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
const MACOS_SDKS: &str = "Platforms/MacOSX.platform/Developer/SDKs";
const SIMULATOR_SDKS: &str = "Platforms/iPhoneSimulator.platform/Developer/SDKs";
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
        Self::read_for(root, Destination::Device)
    }
    pub(super) fn for_target(root: &Path, destination: Destination) -> Result<Self> {
        locate_for(root, destination)
    }
    fn read_for(root: &Path, destination: Destination) -> Result<Self> {
        Self::read_for_architectures(root, &[destination])
    }
    fn read_for_architectures(root: &Path, destinations: &[Destination]) -> Result<Self> {
        let destination = destinations[0];
        let root = std::path::absolute(root)?;
        ensure!(
            root.join("usr/lib/libSystem.tbd").is_file()
                && (destination.mac()
                    || root
                        .join("System/Library/Frameworks/UIKit.framework")
                        .is_dir()),
            if destination.mac() {
                format!(
                    "Missing system library stubs for {} in {}",
                    destination.sdk(),
                    root.display()
                )
            } else if destination.simulator() {
                "Select an iPhoneSimulator SDK".to_owned()
            } else {
                crate::tr!("Indica un SDK iPhoneOS per dispositivo fisico").to_string()
            }
        );
        let meta = metadata(&root)?;
        let version = meta["Version"]
            .as_str()
            .context(crate::tr!("Versione mancante in SDKSettings.json"))?;
        ensure!(
            meta["CanonicalName"]
                .as_str()
                .is_some_and(|s| s.starts_with(destination.sdk())),
            if destination.mac() {
                "Select a MacOSX SDK"
            } else if destination.simulator() {
                "Select an iPhoneSimulator SDK"
            } else {
                crate::tr!("Seleziona un SDK iPhoneOS per dispositivo, non per simulatore")
            }
        );
        self::version(version)?;
        if let Some(archs) = meta["SupportedTargets"][destination.sdk()]["Archs"].as_array() {
            for destination in destinations {
                ensure!(
                    archs
                        .iter()
                        .any(|arch| arch.as_str() == Some(destination.arch())),
                    "SDK {} does not support architecture {}",
                    root.display(),
                    destination.arch()
                );
            }
        }
        Ok(Self {
            root,
            version: version.into(),
        })
    }

    /// Validate the requested deployment version against the desktop SDK metadata.
    pub(super) fn validate_minimum(&self, destination: Destination, minimum: &str) -> Result<()> {
        let minimum_version = version(minimum)?;
        ensure!(
            minimum_version <= version(&self.version)?,
            "Minimum deployment target {minimum} exceeds SDK version {}",
            self.version
        );
        if destination.mac() {
            let meta = metadata(&self.root)?;
            if let Some(limit) =
                meta["SupportedTargets"][destination.sdk()]["MinimumDeploymentTarget"].as_str()
            {
                ensure!(
                    minimum_version >= version(limit)?,
                    "macOS SDK {} requires deployment target {limit} or newer",
                    self.version
                );
            }
            if destination == Destination::ArmMac {
                ensure!(
                    minimum_version >= version("11.0")?,
                    "ARM64 macOS requires deployment target 11.0 or newer"
                );
            }
        }
        Ok(())
    }

    /// Windows Clang can inherit the host sysroot from the manifest interpreter.
    /// Pass the Darwin deployment contract directly to the linker.
    pub(super) fn swift_link(
        &self,
        cmd: &mut Command,
        minimum: &str,
        pm: bool,
        destination: super::Destination,
    ) -> Result<()> {
        if pm {
            cmd.arg("-Xswiftc");
        }
        cmd.arg(format!("-use-ld={}", super::darwin_ld()?.display()));
        if cfg!(windows) {
            if destination.mac() {
                // The Windows Swift driver joins the standard library runtime path
                // with backslashes. Darwin requires a literal forward-slash rpath.
                if pm {
                    cmd.arg("-Xswiftc");
                }
                cmd.arg("-no-stdlib-rpath").args([
                    "-Xlinker",
                    "-rpath",
                    "-Xlinker",
                    "/usr/lib/swift",
                ]);
            }
            for arg in [
                "-platform_version",
                destination.linker(),
                minimum,
                &self.version,
                "-syslibroot",
            ] {
                cmd.arg("-Xlinker").arg(arg);
            }
            cmd.arg("-Xlinker").arg(&self.root);
            if let Some(dir) = resources(&self.root) {
                let suffix = if destination.mac() {
                    "osx"
                } else if destination.simulator() {
                    "iossim"
                } else {
                    "ios"
                };
                let runtime = dir.join(format!("clang/lib/darwin/libclang_rt.{suffix}.a"));
                if runtime.try_exists()? {
                    cmd.arg("-Xlinker").arg(runtime);
                }
            }
        }
        Ok(())
    }

    fn check_swift(&self, destination: Destination) -> Result<()> {
        let resources = resources(&self.root);
        let mut bases = vec![self.root.join("usr/lib/swift")];
        if let Some(dir) = resources {
            bases.push(dir.join(destination.sdk()));
        }
        ensure!(
            bases
                .iter()
                .any(|d| d.join("libswiftCore.tbd").is_file()
                    || d.join("libswiftCore.dylib").is_file()),
            if destination == Destination::Device {
                crate::tr!(
                    "libswiftCore per iPhone assente. Importa Xcode.xip con la toolchain Swift."
                )
                .to_string()
            } else {
                format!(
                    "Missing libswiftCore for {}. Select a complete SDK and compatible Swift toolchain.",
                    destination.sdk()
                )
            }
        );
        let mut modules = vec![format!(
            "{}-apple-{}",
            destination.arch(),
            if destination.mac() {
                "macos"
            } else if destination.simulator() {
                "ios-simulator"
            } else {
                "ios"
            }
        )];
        if destination.arch() == "arm64" && !destination.simulator() {
            modules.push(format!("arm64e-apple-{}", destination.family()));
        }
        modules.push(destination.arch().to_string());
        ensure!(
            bases.iter().any(|d| modules
                .iter()
                .any(
                    |module| ["swiftinterface", "swiftmodule"].iter().any(|ext| d
                        .join("Swift.swiftmodule")
                        .join(format!("{module}.{ext}"))
                        .is_file())
                )),
            if destination == Destination::Device {
                crate::tr!("Manca il modulo Swift ARM64 per iOS. Importa Xcode.xip o seleziona la cartella Developer completa.").to_string()
            } else {
                format!(
                    "Missing Swift module for {} {}. Select a complete SDK and compatible Swift toolchain.",
                    destination.sdk(),
                    destination.arch()
                )
            }
        );
        Ok(())
    }

    /// Check real module imports without signing, linking or running project code.
    pub fn probe(&self) -> Result<()> {
        self.probe_for(Destination::Device)
    }

    pub(super) fn probe_for(&self, destination: Destination) -> Result<()> {
        self.check_swift(destination)?;
        if destination.mac() {
            ensure!(
                self.root.join("usr/include").is_dir(),
                "Missing macOS SDK system headers"
            );
            for framework in ["AppKit", "SwiftUI", "Foundation"] {
                ensure!(
                    self.root
                        .join("System/Library/Frameworks")
                        .join(format!("{framework}.framework"))
                        .is_dir(),
                    "Missing macOS SDK framework {framework}"
                );
            }
        }
        let folder = tempfile::tempdir()?;
        let source = folder.path().join("Check.swift");
        fs::write(
            &source,
            if destination.mac() {
                "import Swift\nimport AppKit\nimport SwiftUI\nimport Foundation\n"
            } else {
                "import Swift\nimport UIKit\nimport SwiftUI\nimport WidgetKit\nimport HealthKit\n"
            },
        )?;
        let mut cmd = swift_command(false)?;
        configure(&mut cmd, &self.root, false);
        cmd.arg("-target")
            .arg(destination.triple(&self.version))
            .arg("-sdk")
            .arg(&self.root)
            .arg("-typecheck")
            .arg("-module-cache-path")
            .arg(folder.path().join("cache"))
            .arg(source);
        let stage = if destination == Destination::Device {
            crate::tr!("Verifica dei moduli Swift per iOS").to_string()
        } else {
            format!(
                "Verify Swift imports for {} {}",
                destination.sdk(),
                destination.arch()
            )
        };
        super::run(&mut cmd, &stage)?;
        Ok(())
    }
}

pub(super) fn metadata(root: &Path) -> Result<serde_json::Value> {
    let json = root.join("SDKSettings.json");
    if json.try_exists()? {
        Ok(serde_json::from_slice(&fs::read(json)?)?)
    } else {
        Ok(plist::from_file(root.join("SDKSettings.plist"))
            .context(crate::tr!("SDKSettings.json mancante nell’SDK"))?)
    }
}

/// A full Xcode tree keeps Swift resources outside the SDK.
pub(super) fn resources(sdk: &Path) -> Option<PathBuf> {
    let developer = sdk.ancestors().nth(5)?;
    if !sdk.parent()?.ends_with(SDKS)
        && !sdk
            .parent()?
            .ends_with("Platforms/iPhoneSimulator.platform/Developer/SDKs")
        && !sdk
            .parent()?
            .ends_with("Platforms/MacOSX.platform/Developer/SDKs")
    {
        return None;
    }
    let path = developer.join(SWIFT);
    (["iphoneos", "iphonesimulator", "macosx", "shims"]
        .iter()
        .any(|name| path.join(name).is_dir()))
    .then_some(path)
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

pub(super) fn base() -> Result<PathBuf> {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let home =
        PathBuf::from(env::var_os(variable).context(crate::tr!("Cartella utente mancante"))?);
    ensure!(home.is_absolute(), crate::tr!("Cartella utente non valida"));
    Ok(home.join(".xcode"))
}
fn selection_file(destination: Destination) -> &'static str {
    if destination.mac() {
        "xapp-macos-sdk.json"
    } else if destination.simulator() {
        "xapp-simulator-sdk.json"
    } else {
        "xapp-sdk.json"
    }
}
fn save_for(base: &Path, sdk: &DeviceSdk, destination: Destination) -> Result<()> {
    fs::create_dir_all(base)?;
    let mut tmp = tempfile::NamedTempFile::new_in(base)?;
    serde_json::to_writer(&mut tmp, &sdk.root)?;
    tmp.flush()?;
    tmp.persist(base.join(selection_file(destination)))?;
    Ok(())
}

fn saved_for(base: &Path, destination: Destination) -> Result<Option<DeviceSdk>> {
    let config = base.join(selection_file(destination));
    if !config.try_exists()? {
        return Ok(None);
    }
    let path: PathBuf = serde_json::from_slice(&fs::read(config)?)?;
    ensure!(
        path.is_absolute(),
        crate::tr!("Percorso SDK salvato non valido")
    );
    DeviceSdk::read_for(&path, destination)
        .with_context(|| crate::tr!("SDK non più disponibile in {}", path.display()))
        .map(Some)
}

pub(super) fn reset_for(destination: Destination) -> Result<()> {
    let config = base()?.join(selection_file(destination));
    if config.try_exists()? {
        fs::remove_file(config)?;
    }
    Ok(())
}

pub fn current() -> Result<Option<DeviceSdk>> {
    current_for(Destination::Device)
}

pub(super) fn current_for(destination: Destination) -> Result<Option<DeviceSdk>> {
    if let Some(sdk) = configured_for(destination)? {
        return Ok(Some(sdk));
    }
    if let Some(path) = env::var_os("SDKROOT") {
        return locate_for(Path::new(&path), destination).map(Some);
    }
    Ok(None)
}

pub(super) fn configured_for(destination: Destination) -> Result<Option<DeviceSdk>> {
    saved_for(&base()?, destination)
}

/// Locate an SDK selected directly or through an extracted Xcode distribution.
pub fn locate(path: &Path) -> Result<DeviceSdk> {
    locate_for(path, Destination::Device)
}

pub(super) fn locate_for(path: &Path, destination: Destination) -> Result<DeviceSdk> {
    locate_for_architectures(path, &[destination])
}

pub(super) fn locate_for_architectures(
    path: &Path,
    destinations: &[Destination],
) -> Result<DeviceSdk> {
    let destination = *destinations
        .first()
        .context("Select at least one SDK architecture")?;
    ensure!(
        destinations
            .iter()
            .all(|other| other.sdk() == destination.sdk()),
        "SDK architectures must share one platform"
    );
    let (sdks, prefix) = if destination.mac() {
        (MACOS_SDKS, "MacOSX")
    } else if destination.simulator() {
        (SIMULATOR_SDKS, "iPhoneSimulator")
    } else {
        (SDKS, "iPhoneOS")
    };
    let has_metadata = |root: &Path| {
        root.join("SDKSettings.json").is_file() || root.join("SDKSettings.plist").is_file()
    };
    if has_metadata(path) {
        return DeviceSdk::read_for_architectures(path, destinations);
    }
    let mut choices = Vec::new();
    let mut invalid = Vec::new();
    for dev in [
        "",
        "Contents/Developer",
        "Developer",
        "Xcode.app/Contents/Developer",
    ] {
        let sdks = path.join(dev).join(sdks);
        if !sdks.is_dir() {
            continue;
        }
        for item in fs::read_dir(sdks)? {
            let entry = item?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(prefix) && name.ends_with(".sdk") && has_metadata(&entry.path()) {
                match DeviceSdk::read_for_architectures(&entry.path(), destinations) {
                    Ok(sdk) => choices.push((version(&sdk.version)?, sdk)),
                    Err(error) => invalid.push(format!("{}: {error:#}", entry.path().display())),
                }
            }
        }
    }
    if let Some((_, sdk)) = choices
        .into_iter()
        .max_by(|a, b| (&a.0, &a.1.root).cmp(&(&b.0, &b.1.root)))
    {
        return Ok(sdk);
    }
    ensure!(
        invalid.is_empty(),
        "No compatible SDK: {}",
        invalid.join("; ")
    );
    if destination.mac() || destination.simulator() {
        bail!("Select {prefix}.sdk, Developer or Xcode.app")
    }
    bail!(crate::tr!(
        "Seleziona iPhoneOS.sdk, Developer o Xcode.app per dispositivo fisico."
    ))
}
pub fn remember(sdk: &DeviceSdk) -> Result<()> {
    save_for(&base()?, &DeviceSdk::read(&sdk.root)?, Destination::Device)
}

pub(super) fn remember_for(sdk: &DeviceSdk, destination: Destination) -> Result<()> {
    save_for(
        &base()?,
        &DeviceSdk::read_for(&sdk.root, destination)?,
        destination,
    )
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
    import_sdk(path, cancel, status, false)
}

pub(super) fn import_sdk(
    path: Option<&Path>,
    cancel: &AtomicBool,
    status: &dyn Fn(String),
    desktop: bool,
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
    unpack(&dir, desktop, file, cancel, status)
}

fn unpack(
    dir: &Path,
    desktop: bool,
    file: fs::File,
    cancel: &AtomicBool,
    status: &dyn Fn(String),
) -> Result<DeviceSdk> {
    let stage = tempfile::Builder::new()
        .prefix("staging-")
        .tempdir_in(dir)?;
    let developer = stage.path().join("Developer");
    xip::extract(file, &developer, cancel, status, desktop)?;
    if desktop {
        locate_for(&developer, Destination::ArmMac)?;
    }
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
    fs::write(
        stage.path().join(".xapp-install"),
        dest.file_name()
            .and_then(|n| n.to_str())
            .context("Invalid SDK name")?,
    )?;
    fs::rename(stage.path(), &dest).context(crate::tr!(
        "Impossibile installare l’SDK nella cartella .xcode"
    ))?;
    Ok(DeviceSdk {
        root: dest.join(relative),
        version: sdk.version,
    })
}
