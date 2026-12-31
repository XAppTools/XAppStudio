//! Local builds shared by the console and GUI. No signing or device operations.
use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};
use serde_json::json;
use std::fs;
use std::{
    path::{self, Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Debug, Copy, Clone, PartialEq, Eq, ValueEnum)]
pub enum Component {
    Managed,
    Ios,
    Rust,
    Swift,
}

#[derive(
    Debug, Copy, Clone, Default, PartialEq, Eq, ValueEnum, serde::Deserialize, serde::Serialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum MacSigningMode {
    #[default]
    Unsigned,
    AdHoc,
    Identity,
}

impl std::fmt::Display for MacSigningMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unsigned => crate::tr!("Senza firma macOS"),
            Self::AdHoc => crate::tr!("Firma ad hoc macOS"),
            Self::Identity => crate::tr!("Firma macOS con identità"),
        })
    }
}

impl std::fmt::Display for Component {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Managed => crate::tr!("C# e XAML • .NET iOS"),
            Self::Ios => crate::tr!("App .NET iOS • IPA ARM64"),
            Self::Rust => crate::tr!("Rust • libreria statica ARM64"),
            Self::Swift => crate::tr!("Swift • libreria ARM64"),
        })
    }
}

#[derive(Debug, Args, Default, Clone)]
pub struct BuildArgs {
    #[arg(help = crate::tr!("Trusted Package.swift, xtool.yml, .xcodeproj, .xcworkspace, xapp.json, .csproj, .sln, .slnx, Cargo.toml or .swift source"))]
    pub project: PathBuf,
    #[arg(help = crate::tr!("Xcode target or xtool library product"))]
    #[arg(long)]
    pub target: Option<String>,
    /// Select an Xcode scheme by name.
    #[arg(long)]
    pub scheme: Option<String>,
    /// Darwin target triple.
    #[arg(long)]
    pub triple: Option<String>,
    #[arg(help = crate::tr!("iOS configuration (Xcode project default, otherwise Release)"))]
    #[arg(long)]
    pub configuration: Option<String>,
    #[arg(help = crate::tr!("Read iOS targets, files and capabilities without compiling"))]
    #[arg(long,conflicts_with_all=["component","output"])]
    pub plan: bool,
    #[arg(help = crate::tr!("Override the default build type for the selected source"))]
    #[arg(long, value_enum)]
    pub component: Option<Component>,
    #[arg(help = crate::tr!("Path to iPhoneOS.sdk for native builds and local .NET IPAs"))]
    #[arg(long)]
    pub sdk: Option<PathBuf>,
    /// Embedded clients can have a host SDKROOT unrelated to the device.
    #[arg(skip)]
    pub explicit_sdk_only: bool,
    #[arg(help = crate::tr!("Minimum iOS version for native compilation (defaults to IPHONEOS_DEPLOYMENT_TARGET)"))]
    #[arg(long)]
    pub ios_version: Option<String>,
    /// Minimum macOS version (defaults to MACOSX_DEPLOYMENT_TARGET).
    #[arg(long)]
    pub macos_version: Option<String>,
    /// macOS bundle signing mode.
    #[arg(long, value_enum, default_value = "unsigned")]
    pub mac_signing: MacSigningMode,
    /// Local PKCS#12 identity. Set XAPP_MAC_P12_PASSWORD if encrypted.
    #[arg(long)]
    pub mac_identity: Option<PathBuf>,
    /// Entitlements plist for the main macOS application.
    #[arg(long)]
    pub mac_entitlements: Option<PathBuf>,
    /// Local macOS provisioning profile.
    #[arg(long)]
    pub mac_provision: Option<PathBuf>,
    /// Enable hardened runtime for macOS signing.
    #[arg(long)]
    pub mac_hardened_runtime: bool,
    /// Request a secure timestamp for macOS certificate signing.
    #[arg(long)]
    pub mac_timestamp: bool,
    #[arg(help = "New .ipa, .app, or macOS .zip, .a, .dylib, .framework or .bundle output")]
    #[arg(short, long)]
    pub output: Option<PathBuf>,
    #[arg(help = crate::tr!("Emit one JSON document on stdout, compiler diagnostics on stderr"))]
    #[arg(long)]
    pub json: bool,
}

mod destination;
use destination::Destination;
impl BuildArgs {
    fn validate_mac_signing(&self) -> Result<()> {
        ensure!(
            self.macos_version.is_none() || self.is_macos(),
            "--macos-version requires a macOS target triple"
        );
        ensure!(
            self.mac_signing != MacSigningMode::Identity || self.mac_identity.is_some(),
            "Specify --mac-identity with --mac-signing identity"
        );
        ensure!(
            self.mac_identity.is_none() || self.mac_signing == MacSigningMode::Identity,
            "A macOS identity requires --mac-signing identity"
        );
        ensure!(
            !self.mac_timestamp || self.mac_signing == MacSigningMode::Identity,
            "Timestamping requires --mac-signing identity"
        );
        ensure!(
            self.mac_provision.is_none() || self.mac_signing == MacSigningMode::Identity,
            "Provisioning requires --mac-signing identity"
        );
        ensure!(
            self.mac_signing != MacSigningMode::Unsigned
                || (!self.mac_hardened_runtime
                    && self.mac_entitlements.is_none()
                    && self.mac_provision.is_none()),
            "macOS signing options require --mac-signing ad-hoc or identity"
        );
        ensure!(
            self.is_macos() || self.mac_signing == MacSigningMode::Unsigned,
            "macOS signing requires a macOS target triple"
        );
        for path in [
            &self.mac_identity,
            &self.mac_entitlements,
            &self.mac_provision,
        ]
        .into_iter()
        .flatten()
        {
            ensure!(
                path.is_file(),
                "macOS signing input is missing: {}",
                path.display()
            );
        }
        Ok(())
    }

    fn resolve_mac_sdk(&self) -> Result<Self> {
        let mut args = self.clone();
        if self.is_macos() {
            let destination = self.destination()?.0;
            let source = if let Some(path) = &self.sdk {
                Some(path.clone())
            } else if self.explicit_sdk_only {
                None
            } else if let Some(saved) = sdk::configured_for(destination)? {
                Some(saved.root)
            } else {
                std::env::var_os("SDKROOT").map(PathBuf::from)
            };
            if let Some(path) = source {
                let destinations = self
                    .architecture_requests()
                    .iter()
                    .map(|request| request.destination().map(|(destination, _)| destination))
                    .collect::<Result<Vec<_>>>()?;
                args.sdk = Some(sdk::locate_for_architectures(&path, &destinations)?.root);
            }
        }
        Ok(args)
    }
    fn device_sdk_path(&self) -> Option<PathBuf> {
        match &self.sdk {
            Some(path) => Some(path.clone()),
            None if self.explicit_sdk_only => None,
            None => std::env::var_os("SDKROOT").map(PathBuf::from),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Product {
    pub kind: &'static str,
    pub path: PathBuf,
}

pub fn infer(p: &Path) -> Option<Component> {
    if xcode::is_project(p) {
        return None;
    }
    if p.file_name()
        .is_some_and(|s| s.eq_ignore_ascii_case("Cargo.toml"))
    {
        Some(Component::Rust)
    } else if p
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("swift"))
    {
        Some(Component::Swift)
    } else {
        None
    }
}

pub fn is_manifest(p: &Path) -> bool {
    p.file_name()
        .is_some_and(|s| s.eq_ignore_ascii_case("xapp.json"))
}

/// Locate tools relative to the application, never by scanning the input project.
fn portable(relative: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors()
        .skip(1)
        .take(3)
        .map(|p| {
            // Cargo binaries live in dist/target/<profile>, beside the platform directory.
            let root = if p.ends_with("dist/target") {
                p.with_file_name(std::env::consts::OS)
            } else {
                p.to_owned()
            };
            root.join("toolchain").join(relative)
        })
        .find(|p| p.is_file())
}

fn portable_tool(name: &str) -> Option<PathBuf> {
    portable(&format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

#[cfg(target_os = "linux")]
const SWIFT_BIN: &str = "swift/usr/bin";
#[cfg(windows)]
const SWIFT_BIN: &str = "swift/LocalApp/Programs/Swift/Toolchains/6.4.4+NoAsserts/usr/bin";

/// Keep Windows host SDK settings private to SwiftPM's manifest interpreter.
fn swift_command(pm: bool) -> Result<Command> {
    use std::env;
    let (key, exe) = if pm {
        ("XAPP_SWIFT", "swift")
    } else {
        ("XAPP_SWIFTC", "swiftc")
    };
    let mut cmd = if let Some(path) = env::var_os(key) {
        Command::new(path)
    } else if let Some(path) = tools::swift_path(exe)? {
        let bin = path
            .parent()
            .context(crate::tr!("Cartella Swift mancante"))?;
        let mut cmd = Command::new(&path);
        let mut paths = vec![bin.to_owned()];
        if cfg!(windows) {
            let root = tools::runtime(&path).context(crate::tr!("Runtime Swift mancante"))?;
            let runtime = root
                .parent()
                .context(crate::tr!("Cartella runtime Swift mancante"))?;
            if pm {
                cmd.env("SDKROOT", runtime.join("LocalApp/Programs/Swift/Platforms/6.4.4/Windows.platform/Developer/SDKs/Windows.sdk"));
            }
            paths.push(runtime.to_owned());
        }
        tools::prepend(&mut cmd, paths)?;
        cmd
    } else {
        Command::new(format!("{exe}{}", env::consts::EXE_SUFFIX))
    };
    if !pm || env::var_os(key).is_some() {
        cmd.env_remove("SDKROOT");
    }
    Ok(cmd)
}

/// Use the Darwin driver shipped with Rust. Windows Swift's bundled LLD rejects iOS.
fn darwin_ld() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("XAPP_LD") {
        return Ok(path.into());
    }
    let out = run(
        Command::new(tools::host("rust", "rust/bin", "rustc")?).args(["--print", "target-libdir"]),
        crate::tr!("Configura XAPP_LD o installa Rust"),
    )?;
    let path = Path::new(out.trim())
        .parent()
        .context(crate::tr!("Cartella rustc non valida"))?
        .join(format!(
            "bin/gcc-ld/ld64.lld{}",
            std::env::consts::EXE_SUFFIX
        ));
    ensure!(
        path.is_file(),
        crate::tr!("Specifica il linker Mach-O ld64.lld con XAPP_LD")
    );
    Ok(path)
}

fn run(command: &mut Command, stage: &str) -> Result<String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let output = command.stdin(Stdio::null()).output().with_context(|| {
        crate::tr!(
            "{stage}. Verifica {} e il PATH",
            command.get_program().to_string_lossy()
        )
    })?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        anyhow::bail!("{stage} ({})\n{stdout}\n{stderr}", output.status);
    }
    eprint!("{stdout}{stderr}");
    Ok(stdout.into_owned())
}

pub fn compile(args: &BuildArgs) -> Result<Product> {
    compile_with_report(args, &mut serde_json::Value::Null)
}

pub(crate) fn compile_report(args: &BuildArgs) -> Result<(Product, serde_json::Value)> {
    let mut report = json!({});
    let product = compile_with_report(args, &mut report)?;
    Ok((product, report))
}

fn compile_with_report(args: &BuildArgs, report: &mut serde_json::Value) -> Result<Product> {
    args.validate_mac_signing()?;
    ensure!(
        !args.project.as_os_str().is_empty(),
        crate::tr!("Seleziona un progetto")
    );
    let mut source = path::absolute(&args.project)?;
    if xcode::is_project(&source) {
        ensure!(
            args.component.is_none() && !args.plan,
            crate::tr!("Seleziona un target app o un prodotto SwiftPM")
        );
        return xcode::compile(args, report);
    }
    ensure!(
        !args.plan
            && args.scheme.is_none()
            && args.triple.is_none()
            && args.target.is_none()
            && args.configuration.is_none(),
        crate::tr!("Seleziona un progetto Xcode oppure xtool.yml")
    );
    if source.is_dir() {
        source.push("xapp.json");
    }
    ensure!(
        source.is_file(),
        crate::tr!(
            "File mancante {}. Per una cartella fornisci xapp.json.",
            source.display()
        )
    );
    let root = source
        .parent()
        .context(crate::tr!("Cartella progetto mancante"))?;
    let inferred = infer(&source);
    if let Some(component) = inferred {
        ensure!(
            args.component.is_none_or(|c| c == component) && args.output.is_none(),
            crate::tr!("Componente o destinazione incompatibile con il sorgente")
        );
        return native(root, &source, component, args);
    }
    ensure!(
        args.ios_version.is_none(),
        crate::tr!(
            "--ios-version richiede un progetto Xcode, SwiftPM, xtool, Cargo.toml o un sorgente Swift"
        )
    );
    if is_manifest(&source) {
        ensure!(
            args.component.is_none(),
            crate::tr!("Il manifesto definisce già la build")
        );
        return manifest::build(root, &source, args.output.as_deref(), args.sdk.as_deref());
    }
    let ext = source.extension().unwrap_or_default().to_ascii_lowercase();
    if ext == "csproj"
        && (args.component == Some(Component::Ios)
            || (args.component.is_none() && args.output.is_some()))
    {
        return ipa::publish(
            root,
            args.output.as_deref(),
            true,
            Destination::Device,
            |app| {
                dotnet::compile(
                    root,
                    app,
                    args.sdk.as_deref(),
                    &[
                        "-Project".into(),
                        source.to_string_lossy().into_owned(),
                        "-App".into(),
                        "{app}".into(),
                    ],
                )
            },
        );
    }
    ensure!(
        args.sdk.is_none(),
        crate::tr!(
            "Per usare --sdk con .NET seleziona un file .csproj con --component ios o --output senza --component"
        )
    );
    ensure!(
        args.output.is_none(),
        crate::tr!("--output richiede un progetto IPA o xapp.json")
    );
    ensure!(
        matches!(ext.to_str(), Some("csproj" | "sln" | "slnx")),
        crate::tr!(
            "Per questo tipo di progetto usa un manifesto xapp.json con il compilatore locale."
        )
    );
    ensure!(
        args.component.is_none_or(|c| c == Component::Managed),
        crate::tr!("Il progetto .NET richiede il componente managed")
    );
    let artifacts = root.join("artifacts");
    let mut cmd = Command::new(tools::dotnet(args.component == Some(Component::Managed))?);
    // FAT32 can assign the same write time to a changed source and its old DLL.
    cmd.current_dir(root)
        .args(["build", "--no-incremental"])
        .arg(&source)
        .args(["-c", "Debug", "--artifacts-path"])
        .arg(&artifacts);
    if args.component.is_some() {
        if cfg!(target_os = "linux") {
            cmd.arg("-p:IsMacEnabled=false");
        }
        cmd.args(["-r", "ios-arm64"]);
    }
    run(&mut cmd, crate::tr!("Compilazione .NET"))?;
    let bin = artifacts.join("bin");
    ensure!(
        bin.is_dir(),
        crate::tr!("Nessun output in {}", bin.display())
    );
    Ok(Product {
        kind: "dotnet",
        path: bin,
    })
}

pub mod developer;
mod dotnet;
mod ipa;
mod macos;
mod manifest;
pub mod sdk;
mod tools;
pub mod xcode;

/// Run explicitly from the installer or CLI. Never start downloads during planning.
pub fn setup_ios(tools_only: bool) -> Result<()> {
    if tools::MANAGED {
        tools::prepare_release()?;
    } else {
        ensure!(
            !tools_only,
            crate::tr!("Usa la release per scaricare gli strumenti precompilati")
        );
    }
    if !tools_only {
        eprintln!("{}", crate::tr!("Preparazione SDK…"));
        let sdk = match sdk::current()? {
            Some(existing) => existing,
            None => sdk::install(
                None,
                &std::sync::atomic::AtomicBool::new(false),
                &|message| eprintln!("{message}"),
            )?,
        };
        sdk.probe()?;
        sdk::remember(&sdk)?;
        eprintln!("iPhoneOS {} · {}", sdk.version, sdk.root.display());
    }
    Ok(())
}

/// Identify ARM64 Mach-O objects without relying on application-specific symbols.
fn verify_archive(path: &Path, destination: Destination) -> Result<()> {
    let bytes = fs::read(path).context(crate::tr!("Libreria statica assente"))?;
    verify_archive_bytes(&bytes, destination)
}

fn verify_archive_bytes(bytes: &[u8], destination: Destination) -> Result<()> {
    let bytes = destination.select_slice(bytes)?;
    let archive = goblin::archive::Archive::parse(bytes)
        .context(crate::tr!("Archivio statico non valido"))?;
    let mut objects = 0;
    for name in archive.members().into_iter().filter(|n| n.ends_with(".o")) {
        let binary = goblin::mach::MachO::parse(archive.extract(name, bytes)?, 0)?;
        let header = binary.header;
        ensure!(
            header.cputype == destination.cpu()
                && header.filetype == goblin::mach::header::MH_OBJECT,
            crate::tr!("Modulo non ARM64 per {name}",)
        );
        if destination.mac() {
            use goblin::mach::load_command::CommandVariant;
            ensure!(
                binary.load_commands.iter().any(|cmd| match &cmd.command {
                    CommandVariant::BuildVersion(v) => v.platform == destination.platform(),
                    CommandVariant::VersionMinMacosx(_) => true,
                    _ => false,
                }),
                "Static archive object {name} has no compatible macOS platform metadata"
            );
        }
        objects += 1;
    }
    ensure!(objects > 0, crate::tr!("Archivio senza oggetti ARM64"));
    Ok(())
}

fn native(root: &Path, source: &Path, component: Component, args: &BuildArgs) -> Result<Product> {
    let sdk = args.device_sdk_path().map(path::absolute).transpose()?;
    if let Some(sdk) = &sdk {
        ensure!(
            sdk.join("usr/include").is_dir()
                && sdk
                    .join("System/Library/Frameworks/UIKit.framework")
                    .is_dir(),
            crate::tr!("SDK non valido. Seleziona iPhoneOS.sdk per dispositivo fisico.")
        );
    }
    let version = args
        .ios_version
        .clone()
        .or_else(|| std::env::var("IPHONEOS_DEPLOYMENT_TARGET").ok());
    if let Some(version) = &version {
        ensure!(
            (1..=3).contains(&version.split('.').count())
                && version
                    .split('.')
                    .all(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit())),
            crate::tr!("Versione minima iOS non valida")
        );
    }
    if component == Component::Rust {
        let mut cargo = Command::new(tools::host("rust", "rust/bin", "cargo")?);
        if tools::MANAGED {
            tools::rust_env(&mut cargo)?;
        }
        if let Some(sdk) = sdk {
            cargo.env("SDKROOT", sdk);
        }
        if let Some(version) = version {
            cargo.env("IPHONEOS_DEPLOYMENT_TARGET", version);
        }
        cargo
            .current_dir(root)
            .args(["rustc", "--manifest-path"])
            .arg(source)
            .args([
                "--lib",
                "--target",
                "aarch64-apple-ios",
                "--crate-type",
                "staticlib",
                "--message-format",
                "json-render-diagnostics",
            ]);
        let stdout = run(&mut cargo, crate::tr!("Compilazione Rust per iOS"))?;
        let mut archives = Vec::new();
        for line in stdout.lines() {
            let event: serde_json::Value = serde_json::from_str(line)?;
            if event["reason"] == "compiler-artifact"
                && event["manifest_path"]
                    .as_str()
                    .is_some_and(|p| Path::new(p) == source)
            {
                for file in event["filenames"]
                    .as_array()
                    .context(crate::tr!("Output Cargo non valido"))?
                {
                    if let Some(path) = file.as_str().filter(|p| p.ends_with(".a")) {
                        archives.push(PathBuf::from(path));
                    }
                }
            }
        }
        ensure!(
            archives.len() == 1,
            crate::tr!("Cargo non ha restituito una sola libreria statica per questo manifesto")
        );
        verify_archive(&archives[0], Destination::Device)?;
        return Ok(Product {
            kind: "rust",
            path: archives.remove(0),
        });
    }
    let sdk = sdk.context(crate::tr!(
        "Manca iPhoneOS.sdk. Seleziona l’SDK o imposta SDKROOT."
    ))?;
    let version = version.context(crate::tr!(
        "Indica la versione minima di iOS con --ios-version o IPHONEOS_DEPLOYMENT_TARGET"
    ))?;
    let dir = root.join("artifacts");
    fs::create_dir_all(&dir)?;
    let stage = tempfile::Builder::new().prefix("swift-").tempdir_in(dir)?;
    let output = stage.path().join("libApp.dylib");
    let mut swift = swift_command(false)?;
    sdk::configure(&mut swift, &sdk, false);
    xcode::swift_plugins(&mut swift, false)?;
    run(
        swift
            .arg(format!("-use-ld={}", darwin_ld()?.display()))
            .current_dir(root)
            .arg("-sdk")
            .arg(&sdk)
            .arg("-target")
            .arg(format!("arm64-apple-ios{version}"))
            .args(["-O", "-parse-as-library", "-emit-library"])
            .arg(source)
            .arg("-o")
            .arg(&output),
        crate::tr!("Compilazione Swift per iOS"),
    )?;
    let bytes = fs::read(&output)?;
    let macho = goblin::mach::MachO::parse(&bytes, 0)?;
    ensure!(
        macho.header.cputype == goblin::mach::cputype::CPU_TYPE_ARM64
            && macho.header.filetype == goblin::mach::header::MH_DYLIB,
        crate::tr!("Libreria Swift non ARM64")
    );
    Ok(Product {
        kind: "swift",
        path: stage.keep().join("libApp.dylib"),
    })
}

pub fn execute(args: BuildArgs) -> Result<()> {
    if args.plan {
        match xcode::describe(&args) {
            Ok(value) => println!(
                "{}",
                if args.json {
                    value.to_string()
                } else {
                    serde_json::to_string_pretty(&value)?
                }
            ),
            Err(e) if args.json => {
                println!("{}", json!({"ok":false,"error":format!("{e:#}")}));
                std::process::exit(1)
            }
            Err(e) => return Err(e),
        }
        return Ok(());
    }
    let result = if args.json {
        compile_report(&args)
    } else {
        compile(&args).map(|p| (p, serde_json::Value::Null))
    };
    match result {
        Ok((p, mut report)) if args.json => {
            report["ok"] = true.into();
            report["kind"] = p.kind.into();
            report["output"] = serde_json::to_value(&p.path)?;
            report["ipa"] = (p.kind == "ipa").into();
            println!("{report}");
        }
        Ok((p, _)) => println!("{}  {}", p.kind, p.path.display()),
        Err(err) if args.json => {
            println!("{}", json!({"ok":false,"error":format!("{err:#}")}));
            std::process::exit(1)
        }
        Err(err) => return Err(err),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{Cli, Commands};
    use super::*;
    use clap::Parser;

    #[test]
    fn cli_selects_source_component_and_json() {
        let cli = Cli::try_parse_from([
            "xapp-signer",
            "build",
            "my project",
            "--component",
            "swift",
            "--sdk",
            "iPhoneOS.sdk",
            "--json",
        ])
        .unwrap();
        let Commands::Build(args) = cli.command else {
            panic!("expected build")
        };
        assert_eq!(args.component, Some(Component::Swift));
        assert!(args.json);
        assert_eq!(args.sdk.as_deref(), Some(Path::new("iPhoneOS.sdk")));
        assert!(
            Cli::try_parse_from(["xapp-signer", "build", ".", "--component", "invalid"]).is_err()
        );
    }

    #[test]
    fn detect_source_and_check_device_sdk() {
        let temp = tempfile::tempdir().unwrap();
        for (name, c) in [
            ("Cargo.toml", Component::Rust),
            ("Example.swift", Component::Swift),
        ] {
            let project = temp.path().join(name);
            fs::write(&project, b"").unwrap();
            assert_eq!(infer(&project), Some(c));
            let args = BuildArgs {
                project,
                sdk: Some(temp.path().into()),
                ..Default::default()
            };
            assert!(
                compile(&args)
                    .unwrap_err()
                    .to_string()
                    .contains("SDK non valido")
            );
        }
    }

    #[test]
    fn static_library_needs_arm64_objects() {
        let temp = tempfile::tempdir().unwrap();
        let lib = temp.path().join("libExample.a");
        fs::write(&lib, b"!<arch>\n").unwrap();
        assert!(verify_archive(&lib, Destination::Device).is_err());
    }
}
