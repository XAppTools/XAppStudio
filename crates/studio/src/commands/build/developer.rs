//! Host tools shared by CLI, Swift clients and the desktop settings page.
use super::{sdk::DeviceSdk, *};
use serde::Deserialize;
use serde_json::Value;
use std::sync::atomic::AtomicBool;

#[derive(Debug, Clone, clap::Subcommand, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Developer {
    /// Write a SourceKit-LSP build server configuration for this project.
    Editor {
        project: PathBuf,
        sdk: PathBuf,
        cli: PathBuf,
        #[arg(long)]
        target: Option<String>,
        #[arg(long)]
        scheme: Option<String>,
        #[arg(long)]
        triple: Option<String>,
    },
    /// Generate a sibling .xcodeproj from a trusted xtool Swift package.
    Xcode {
        project: PathBuf,
        output: PathBuf,
    },
    /// Cross-compile an unsigned macOS application.
    Macos {
        source: PathBuf,
        sdk: PathBuf,
        output: PathBuf,
        bundle: String,
        #[arg(long, default_value = "arm64")]
        arch: String,
        #[arg(long, default_value = "13.0")]
        minimum: String,
    },
    /// Verify local signature integrity of a macOS application and its nested code.
    VerifyMacos {
        app: PathBuf,
    },
    /// Publish an iOS application directory.
    App {
        project: PathBuf,
        output: PathBuf,
        #[arg(long)]
        sdk: Option<PathBuf>,
        #[arg(long)]
        target: Option<String>,
        #[arg(long)]
        scheme: Option<String>,
        #[arg(long)]
        triple: Option<String>,
    },
    /// Inspect installed SDKs and toolchain selections.
    Status,
    /// Select a local iPhoneOS SDK or extracted Developer directory.
    Select {
        path: PathBuf,
    },
    /// Select and verify a local macOS SDK or Developer directory.
    SelectMacos {
        path: PathBuf,
        #[arg(long, default_value = "arm64", value_parser = ["arm64", "x86_64", "universal"])]
        #[serde(default = "default_mac_arch")]
        arch: String,
    },
    /// Extract and select a device SDK from Xcode.xip.
    Install {
        path: PathBuf,
    },
    /// Fetch and select the current stable device SDK.
    Update,
    /// Extract both device and desktop SDKs from a local Xcode.xip.
    Prepare {
        path: PathBuf,
    },
    /// Stop using the saved SDK without deleting its files.
    Reset,
    /// Stop using the saved macOS SDK without deleting its files.
    ResetMacos,
    /// Delete an inactive SDK installation created by this manager.
    Remove {
        name: String,
        #[arg(long)]
        confirm: String,
    },
    /// Prepare all release tool archives.
    Tools,
    /// Select a local Swift toolchain root.
    Toolchain {
        path: PathBuf,
    },
    /// Restore automatic compiler discovery.
    DefaultToolchain,
    SwiftList,
    SwiftInstall {
        path: PathBuf,
    },
    SwiftRemove {
        name: String,
        #[arg(long)]
        confirm: String,
    },
}
fn default_mac_arch() -> String {
    "arm64".into()
}
fn config() -> Result<PathBuf> {
    Ok(sdk::base()?.join("xapp-host.json"))
}
fn tool(root: &Path, exe: &str) -> Result<PathBuf> {
    let bin = Path::new(SWIFT_BIN).strip_prefix("swift")?;
    let path = root
        .join(bin)
        .join(format!("{exe}{}", std::env::consts::EXE_SUFFIX));
    ensure!(
        root.is_absolute() && path.is_file(),
        "Missing tool: {}",
        path.display()
    );
    Ok(path)
}
pub(super) fn selected(exe: &str) -> Result<Option<PathBuf>> {
    let path = config()?;
    if !path.try_exists()? {
        return Ok(None);
    }
    let root: PathBuf = serde_json::from_slice(&fs::read(path)?)?;
    Ok(Some(tool(&root, exe)?))
}
fn forget(path: PathBuf) -> Result<()> {
    if path.try_exists()? {
        fs::remove_file(path)?;
    }
    Ok(())
}
fn installation(base: &Path, name: &str) -> Result<PathBuf> {
    ensure!(
        name.starts_with("iPhoneOS-")
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
            && !name.ends_with('.'),
        "Invalid installation name"
    );
    let dir = base.join(name);
    ensure!(
        dir.symlink_metadata()?.file_type().is_dir()
            && dir.canonicalize()?.parent() == Some(base.canonicalize()?.as_path()),
        "Expected a local SDK installation"
    );
    ensure!(
        fs::read_to_string(dir.join(".xapp-install"))? == name,
        "Refusing to delete an unmanaged SDK"
    );
    Ok(dir)
}
impl Developer {
    pub fn run(self) -> Result<Value> {
        use Developer::*;
        let cancel = AtomicBool::new(false);
        match self {
            Editor {
                project,
                sdk,
                cli,
                target,
                scheme,
                triple,
            } => xcode::editor::configure(project, sdk, cli, target, scheme, triple),
            Xcode { project, output } => xcode::generate::write(project, output),
            Macos {
                source,
                sdk,
                output,
                bundle,
                arch,
                minimum,
            } => macos::build(&source, &sdk, &output, &bundle, &arch, &minimum),
            VerifyMacos { app } => {
                let app = std::path::absolute(app)?;
                crate::verify_macos_app(&app)?;
                Ok(
                    json!({"app":app,"platform":"macosx","verified":true,"verification":"local-signature-integrity"}),
                )
            }
            App {
                project,
                output,
                sdk,
                target,
                scheme,
                triple,
            } => {
                ensure!(
                    xcode::is_project(&project) && output.extension().is_some_and(|e| e == "app"),
                    "Select an Xcode or xtool project and a new .app"
                );
                let mut args = BuildArgs {
                    project,
                    output: Some(output),
                    sdk,
                    target,
                    scheme,
                    triple,
                    explicit_sdk_only: true,
                    ..Default::default()
                };
                if args.sdk.is_none() {
                    args.sdk = sdk::current_for(args.destination()?.0)?.map(|s| s.root);
                }
                let p = compile(&args)?;
                Ok(json!({"output":p.path}))
            }
            Status => {
                let dir = sdk::base()?;
                let mut installed = Vec::new();
                if dir.is_dir() {
                    for item in fs::read_dir(&dir)? {
                        let path = item?.path();
                        if path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .starts_with("iPhoneOS-")
                            && path.join("Developer").is_dir()
                        {
                            let macos =
                                sdk::locate_for(&path.join("Developer"), Destination::ArmMac)
                                    .or_else(|_| {
                                        sdk::locate_for(
                                            &path.join("Developer"),
                                            Destination::IntelMac,
                                        )
                                    })
                                    .ok()
                                    .map(|sdk| sdk.root);
                            installed.push(json!({"path":path,"managed":path.join(".xapp-install").is_file(),"macos":macos}));
                        }
                    }
                }
                let swift = selected("swiftc").map_err(|e| e.to_string());
                let current = sdk::current()
                    .map(|sdk| sdk.map(|s| s.root))
                    .map_err(|e| e.to_string());
                let desktop = sdk::configured_for(Destination::ArmMac)
                    .or_else(|_| sdk::configured_for(Destination::IntelMac))
                    .map(|sdk| sdk.map(|s| s.root))
                    .map_err(|e| e.to_string());
                Ok(
                    json!({"installed":installed,"sdk":current,"macosSdk":desktop,"selectedCompiler":swift,"releaseTools":tools::MANAGED}),
                )
            }
            Select { path } => activate(sdk::locate(&path)?),
            SelectMacos { path, arch } => {
                let destinations = match arch.as_str() {
                    "arm64" => &[Destination::ArmMac][..],
                    "x86_64" => &[Destination::IntelMac][..],
                    "universal" => &[Destination::ArmMac, Destination::IntelMac][..],
                    _ => anyhow::bail!("Select arm64, x86_64 or universal"),
                };
                let desktop = sdk::locate_for_architectures(&path, destinations)?;
                for destination in destinations {
                    desktop.probe_for(*destination)?;
                }
                sdk::remember_for(&desktop, destinations[0])?;
                Ok(
                    json!({"output":desktop.root,"platform":"macosx","version":desktop.version,"architectures":destinations.iter().map(|dest| dest.arch()).collect::<Vec<_>>()}),
                )
            }
            Update => activate(sdk::install(None, &cancel, &|_| {})?),
            Install { path } => activate(sdk::install(Some(&path), &cancel, &|_| {})?),
            Prepare { path } => {
                let s = sdk::import_sdk(Some(&path), &cancel, &|_| {}, true)?;
                let developer = s
                    .root
                    .ancestors()
                    .nth(5)
                    .context("No Developer directory")?;
                let desktop = sdk::locate_for(developer, Destination::ArmMac)?;
                Ok(
                    json!({"output":developer,"ios":s.root,"macos":desktop.root,"macosVersion":desktop.version}),
                )
            }
            Reset => {
                sdk::reset_for(Destination::Device)?;
                Ok(json!({"reset":true}))
            }
            ResetMacos => {
                sdk::reset_for(Destination::ArmMac)?;
                Ok(json!({"reset":true}))
            }
            Remove { name, confirm } => {
                ensure!(name == confirm, "Confirm the SDK installation name");
                let base = sdk::base()?;
                let dir = installation(&base, &name)?;
                if let Some(active) = sdk::current()? {
                    ensure!(
                        !active.root.canonicalize()?.starts_with(dir.canonicalize()?),
                        "Select a different SDK or reset first"
                    );
                }
                for (first, second) in [
                    (Destination::ArmMac, Destination::IntelMac),
                    (Destination::ArmSimulator, Destination::IntelSimulator),
                ] {
                    if let Some(active) =
                        sdk::configured_for(first).or_else(|_| sdk::configured_for(second))?
                    {
                        ensure!(
                            !active.root.canonicalize()?.starts_with(dir.canonicalize()?),
                            "Select a different SDK or reset first"
                        );
                    }
                }
                fs::remove_dir_all(dir)?;
                Ok(json!({"removed":name}))
            }
            Tools => {
                setup_ios(true)?;
                Ok(json!({"prepared":true}))
            }
            Toolchain { path } => {
                let root = std::path::absolute(path)?;
                for name in ["swift", "swiftc", "clang", "llvm-ar"] {
                    tool(&root, name)?;
                }
                #[cfg(windows)]
                ensure!(
                    root.join("swiftCore.dll").is_file(),
                    "Missing Swift runtime"
                );
                let base = sdk::base()?;
                fs::create_dir_all(&base)?;
                let mut tmp = tempfile::NamedTempFile::new_in(&base)?;
                serde_json::to_writer(&mut tmp, &root)?;
                tmp.persist(config()?)?;
                Ok(json!({"output":root}))
            }
            DefaultToolchain => {
                forget(config()?)?;
                Ok(json!({"reset":true}))
            }
            SwiftList => swift_sdk("list", None),
            SwiftInstall { path } => {
                swift_sdk("install", Some(std::path::absolute(path)?.into_os_string()))
            }
            SwiftRemove { name, confirm } => {
                ensure!(
                    name == confirm
                        && !name.is_empty()
                        && !name.starts_with('-')
                        && !name.contains(['/', '\\']),
                    "Confirm a Swift SDK identifier"
                );
                swift_sdk("remove", Some(name.into()))
            }
        }
    }
}
fn activate(s: DeviceSdk) -> Result<Value> {
    s.probe()?;
    sdk::remember(&s)?;
    Ok(json!({"output":s.root,"version":s.version}))
}
fn swift_sdk(action: &str, arg: Option<std::ffi::OsString>) -> Result<Value> {
    let mut cmd = swift_command(true)?;
    cmd.args(["sdk", action]).args(arg);
    Ok(json!({"message":run(&mut cmd,"Swift SDK")?}))
}
#[cfg(test)]
mod tests {
    #[test]
    fn deletion_requires_managed_direct_child() {
        let base = tempfile::tempdir().unwrap();
        let name = "iPhoneOS-27.0";
        let dir = base.path().join(name);
        std::fs::create_dir(&dir).unwrap();
        assert!(super::installation(base.path(), name).is_err());
        std::fs::write(dir.join(".xapp-install"), name).unwrap();
        assert_eq!(super::installation(base.path(), name).unwrap(), dir);
        assert!(super::installation(base.path(), "iPhoneOS-27.0/..").is_err());
    }

    #[test]
    fn verify_macos_request_checks_signature_without_mutation() -> anyhow::Result<()> {
        use super::{Developer, fs, json};
        use apple_codesign::{MachoTarget, Platform, macho_builder::MachOBuilder};
        let dir = tempfile::tempdir()?;
        let app = dir.path().join("Verify.app");
        fs::create_dir_all(app.join("Contents/MacOS"))?;
        fs::create_dir_all(app.join("Contents/Resources"))?;
        plist::to_file_xml(
            app.join("Contents/Info.plist"),
            &json!({"CFBundleExecutable":"Verify","CFBundleIdentifier":"example.verify","CFBundlePackageType":"APPL"}),
        )?;
        let binary = app.join("Contents/MacOS/Verify");
        fs::write(
            &binary,
            MachOBuilder::new_x86_64(goblin::mach::header::MH_EXECUTE)
                .macho_target(MachoTarget {
                    platform: Platform::MacOs,
                    minimum_os_version: "13.0.0".parse()?,
                    sdk_version: "14.0.0".parse()?,
                })
                .write_macho()?,
        )?;
        let resource = app.join("Contents/Resources/example.txt");
        fs::write(&resource, b"sample")?;
        crate::sign_macos_app(&app, &crate::MacSigningOptions::default())?;
        let before = fs::read(&binary)?;
        let request = json!({"kind":"verify-macos","app":app});
        let result = serde_json::from_value::<Developer>(request.clone())?.run()?;
        assert_eq!(result["verified"], true);
        assert_eq!(result["verification"], "local-signature-integrity");
        assert_eq!(fs::read(&binary)?, before);
        fs::write(&resource, b"modified")?;
        assert!(serde_json::from_value::<Developer>(request)?.run().is_err());
        Ok(())
    }
}
