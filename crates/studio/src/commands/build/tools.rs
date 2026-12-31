//! Release archives are tied to the exact binaries produced by the same CI job.
use super::{SWIFT_BIN, portable_tool, run};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
};

pub(super) const MANAGED: bool = option_env!("XAPP_PACKS").is_some();

#[derive(serde::Deserialize)]
struct Pack {
    name: String,
    sha256: String,
    size: u64,
}

fn download(pack: &Pack, file: &mut fs::File) -> Result<()> {
    // CI artifacts can be used before a release is public, with the same digest check.
    let local = crate::get_data_path()?.join("downloads").join(&pack.name);
    if local.is_file() {
        std::io::copy(&mut fs::File::open(local)?.take(pack.size + 1), file)?;
        return Ok(());
    }
    let url = format!(
        "https://github.com/{}/releases/download/v{}/{}",
        crate::REPOSITORY,
        crate::VERSION,
        pack.name
    );
    // CLI callers may already be inside Tokio.
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(async {
                        let mut response = reqwest::Client::builder()
                            .https_only(true)
                            .timeout(std::time::Duration::from_secs(3600))
                            .build()?
                            .get(url)
                            .send()
                            .await?
                            .error_for_status()?;
                        let mut remaining = pack.size;
                        while let Some(chunk) = response.chunk().await? {
                            remaining = remaining
                                .checked_sub(chunk.len() as u64)
                                .context("Content-Length")?;
                            file.write_all(&chunk)?;
                        }
                        ensure!(remaining == 0, "Content-Length");
                        Ok(())
                    })
            })
            .join()
            .map_err(|_| anyhow::anyhow!("HTTPS"))?
    })
}

fn install(
    base: &Path,
    pack: &Pack,
    required: &Path,
    fetch: impl FnOnce(&Pack, &mut fs::File) -> Result<()>,
) -> Result<PathBuf> {
    ensure!(
        pack.sha256.len() == 64 && pack.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
        "SHA-256"
    );
    let dest = base.join(&pack.sha256);
    let exe = dest.join(required);
    if exe.is_file() {
        return Ok(exe);
    }
    fs::create_dir_all(base)?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(base.join(format!("{}.lock", pack.sha256)))?;
    lock.lock()?;
    if exe.is_file() {
        return Ok(exe);
    }
    let stage = tempfile::tempdir_in(base)?;
    let archive = stage.path().join("pack.tar.gz");
    let mut file = fs::File::create(&archive)?;
    fetch(pack, &mut file)?;
    drop(file);
    let mut file = fs::File::open(&archive)?;
    ensure!(file.metadata()?.len() == pack.size, "Content-Length");
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        digest.update(&buffer[..n]);
    }
    ensure!(
        hex::encode(digest.finalize()) == pack.sha256,
        "SHA-256: {}",
        pack.name
    );
    let root = stage.path().join("root");
    fs::create_dir(&root)?;
    #[cfg(windows)]
    let tar =
        PathBuf::from(env::var_os("SystemRoot").context("SystemRoot")?).join("System32/tar.exe");
    #[cfg(not(windows))]
    let tar = Path::new("/usr/bin/tar");
    run(
        Command::new(tar)
            .env_remove("TAR_OPTIONS")
            .arg("-xzf")
            .arg(&archive)
            .arg("-C")
            .arg(&root),
        &pack.name,
    )?;
    ensure!(root.join(required).is_file(), "{}", required.display());
    if dest.exists() {
        // Preserve the damaged installation until the replacement has been verified.
        fs::rename(&dest, stage.path().join("previous"))?;
    }
    fs::rename(root, dest)?;
    Ok(exe)
}

pub(super) fn managed(group: &str, relative: &str) -> Result<PathBuf> {
    let packs: std::collections::HashMap<String, Pack> =
        serde_json::from_str(option_env!("XAPP_PACKS").context("XAPP_PACKS")?)?;
    let pack = packs.get(group).context("XAPP_PACKS")?;
    let exe = format!("{relative}{}", env::consts::EXE_SUFFIX);
    install(
        &crate::get_data_path()?.join("tools"),
        pack,
        Path::new(&exe),
        download,
    )
    .with_context(|| {
        crate::tr!(
            "Verifica la connessione e riprova a installare {}",
            pack.name
        )
    })
}

pub(super) fn prepare_release() -> Result<()> {
    for (group, files) in [
        ("swift", &["swift", "swiftc", "clang", "llvm-ar"][..]),
        ("rust", &["rust/bin/rustc", "rust/bin/cargo"]),
        ("dotnet", &["dotnet/dotnet", "pwsh/pwsh"]),
    ] {
        eprintln!("XAppStudio · {group}");
        for file in files {
            if group == "swift" {
                managed(group, &format!("{SWIFT_BIN}/{file}"))?;
            } else {
                managed(group, file)?;
            }
        }
    }
    // Standalone release binaries can run without the installer toolchain.
    if portable_tool("xibtool/xibtool").is_none() {
        managed("xibtool", "xibtool/xibtool")?;
    }
    let compiler = match portable_tool("assetkit/xactool") {
        Some(path) => path,
        None => managed("swift", "assetkit/xactool")?,
    };
    run(
        Command::new(compiler).args(["--version", "--output-format", "human-readable-text"]),
        "xactool",
    )?;
    Ok(())
}

pub(super) fn system(name: &str) -> Option<PathBuf> {
    let exe = format!("{name}{}", env::consts::EXE_SUFFIX);
    env::split_paths(&env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&exe))
        .find(|path| path.is_file())
}

pub(super) fn llvm(key: &str, name: &str) -> Result<PathBuf> {
    let relative = format!("{SWIFT_BIN}/{name}");
    if env::var_os(key).is_none()
        && let Some(path) = super::developer::selected(name)?
    {
        return Ok(path);
    }
    if let Some(path) = env::var_os(key)
        .map(PathBuf::from)
        .or_else(|| portable_tool(&relative))
        .or_else(|| system(name))
    {
        return Ok(path);
    }
    if MANAGED {
        return managed("swift", &relative);
    }
    Ok(format!("{name}{}", env::consts::EXE_SUFFIX).into())
}

pub(super) fn prepend(cmd: &mut Command, paths: impl IntoIterator<Item = PathBuf>) -> Result<()> {
    let old = cmd
        .get_envs()
        .find(|(k, _)| *k == "PATH")
        .and_then(|(_, v)| v.map(|s| s.to_owned()))
        .or_else(|| env::var_os("PATH"))
        .unwrap_or_default();
    cmd.env(
        "PATH",
        env::join_paths(paths.into_iter().chain(env::split_paths(&old)))?,
    );
    Ok(())
}

pub(super) fn host(group: &str, dir: &str, exe: &str) -> Result<PathBuf> {
    if let Some(path) = system(exe) {
        return Ok(path);
    }
    if MANAGED {
        return managed(group, &format!("{dir}/{exe}"));
    }
    Ok(exe.into())
}

pub(super) fn dotnet(ios: bool) -> Result<PathBuf> {
    if !MANAGED {
        return Ok("dotnet".into());
    }
    if let Some(exe) = system("dotnet") {
        if !ios {
            return Ok(exe);
        }
        let workloads = run(
            Command::new(&exe).args(["workload", "list"]),
            "dotnet workload list",
        )?;
        if workloads
            .split_whitespace()
            .any(|id| matches!(id, "ios" | "maui" | "maui-ios"))
        {
            return Ok(exe);
        }
    }
    let exe = managed("dotnet", "dotnet/dotnet")?;
    if ios {
        let dir = exe.parent().context("dotnet")?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("workload.lock"))?;
        lock.lock()?;
        let marker = dir.join("ios.ready");
        if !marker.is_file() {
            run(
                Command::new(&exe)
                    .current_dir(dir)
                    .env("DOTNET_ROOT", dir)
                    .args([
                        "workload",
                        "install",
                        "ios",
                        "--skip-manifest-update",
                        "--source",
                        "https://api.nuget.org/v3/index.json",
                    ]),
                "dotnet workload install ios",
            )?;
            fs::write(marker, b"ios")?;
        }
    }
    Ok(exe)
}

pub(super) fn rust_env(cmd: &mut Command) -> Result<()> {
    let rustc = host("rust", "rust/bin", "rustc")?;
    let clang = llvm("XAPP_CC", "clang")?;
    let ar = llvm("XAPP_AR", "llvm-ar")?;
    prepend(
        cmd,
        [
            rustc.parent().context("rustc")?.to_owned(),
            clang.parent().context("clang")?.to_owned(),
        ],
    )?;
    cmd.env("CC_aarch64_apple_ios", clang)
        .env("AR_aarch64_apple_ios", ar);
    Ok(())
}

pub(super) fn swift_path(exe: &str) -> Result<Option<PathBuf>> {
    if let Some(path) = super::developer::selected(exe)? {
        return Ok(Some(path));
    }
    let name = format!("{SWIFT_BIN}/{exe}");
    let path = portable_tool(&name);
    if path.is_none() && MANAGED && system(exe).is_none() {
        return managed("swift", &name).map(Some);
    }
    Ok(path)
}

pub(super) fn runtime(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .nth(SWIFT_BIN.split('/').count())
        .map(|p| p.join("swiftCore.dll"))
        .filter(|p| p.is_file())
}

pub(super) fn assets() -> Result<PathBuf> {
    if let Some(path) = env::var_os("XAPP_ACTOOL")
        .map(PathBuf::from)
        .or_else(|| portable_tool("assetkit/xactool"))
        .or_else(|| system("xactool"))
    {
        return Ok(path);
    }
    if MANAGED {
        return managed("swift", "assetkit/xactool");
    }
    Ok(format!("xactool{}", env::consts::EXE_SUFFIX).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verified_install_is_atomic_and_reusable() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        fs::write(dir.join("clang"), b"fixture")?;
        run(
            Command::new("tar")
                .current_dir(dir)
                .args(["-czf", "test.tar.gz", "clang"]),
            "tar",
        )?;
        let bytes = fs::read(dir.join("test.tar.gz"))?;
        let pack = Pack {
            name: "test.tar.gz".into(),
            size: bytes.len() as u64,
            sha256: hex::encode(Sha256::digest(&bytes)),
        };
        let required = Path::new("clang");
        let bad = install(dir, &pack, required, |_, out| {
            Ok(out.write_all(&vec![0; bytes.len()])?)
        });
        assert!(bad.unwrap_err().to_string().contains("SHA-256"));
        assert!(!dir.join(&pack.sha256).exists());
        let fetch = |_: &Pack, out: &mut fs::File| Ok(out.write_all(&bytes)?);
        assert!(install(dir, &pack, Path::new("missing"), fetch).is_err());
        let path = install(dir, &pack, required, fetch)?;
        assert_eq!(fs::read(&path)?, b"fixture");
        assert_eq!(install(dir, &pack, required, |_, _| panic!())?, path);
        Ok(())
    }
}
