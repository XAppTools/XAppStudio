//! Compile device resources in the target staging area.
use super::{
    super::{run, tools},
    project::suffix,
    *,
};
use std::{env, process::Command};
mod metal;

pub(super) fn tool(key: &str, destination: Destination) -> Result<Command> {
    if key == "XAPP_IBTOOL"
        && tools::MANAGED
        && env::var_os(key).is_none()
        && super::super::portable_tool("xibtool/xibtool").is_none()
    {
        return Ok(Command::new(tools::managed("xibtool", "xibtool/xibtool")?));
    }
    let exe = env::var_os(key).map(PathBuf::from).or_else(|| match key {
        "XAPP_IBTOOL" => super::super::portable_tool("xibtool/xibtool"),
        "XAPP_METAL" | "XAPP_METALLIB" if cfg!(windows) => {
            let base = PathBuf::from(env::var_os("ProgramFiles")?).join("Metal Developer Tools");
            let name = if key == "XAPP_METAL" {
                "metal.exe"
            } else {
                "metallib.exe"
            };
            [
                "bin",
                if destination.mac() {
                    "macos/bin"
                } else {
                    "ios/bin"
                },
            ]
            .into_iter()
            .map(|dir| base.join(dir).join(name))
            .find(|path| path.is_file())
        }
        _ => None,
    });
    let Some(exe) = exe.filter(|path| path.is_absolute() && path.is_file()) else {
        let hint = match key {
            "XAPP_IBTOOL" => {
                crate::tr!(
                    "Esegui setup-xibtool.ps1 per XIB e storyboard compatibili o fornisci .nib e .storyboardc."
                )
            }
            "XAPP_METAL" | "XAPP_METALLIB" if cfg!(target_os = "linux") => {
                if destination == Destination::Device {
                    crate::tr!("Fornisci una libreria .metallib compilata per iOS.")
                } else {
                    crate::tr!(
                        "Fornisci una libreria .metallib compilata per la destinazione selezionata."
                    )
                }
            }
            "XAPP_METAL" | "XAPP_METALLIB" => {
                crate::tr!("Installa Metal Developer Tools per Windows o fornisci .metallib.")
            }
            "XAPP_COREMLC" => {
                if destination == Destination::Device {
                    crate::tr!(
                        "Rimuovi XAPP_COREMLC per usare il compilatore Rust o fornisci il modello .mlmodelc compilato per iOS."
                    )
                } else {
                    crate::tr!(
                        "Rimuovi XAPP_COREMLC per usare il compilatore Rust o fornisci il modello .mlmodelc per la destinazione selezionata."
                    )
                }
            }
            "XAPP_MOMC" => {
                if destination == Destination::Device {
                    crate::tr!("Fornisci il modello .mom o .momd compilato per iOS.")
                } else {
                    crate::tr!("Fornisci il modello .mom o .momd per la destinazione selezionata.")
                }
            }
            _ => crate::tr!("Abilita la shell solo per progetti attendibili."),
        };
        anyhow::bail!(crate::tr!(
            "Configura {key} con il percorso assoluto di un eseguibile per il sistema host. {hint}",
        ));
    };
    Ok(Command::new(exe))
}

fn format(path: &Path) -> Option<(&'static str, &'static str)> {
    Some(match suffix(path) {
        "storyboard" => ("XAPP_IBTOOL", "storyboardc"),
        "xib" => ("XAPP_IBTOOL", "nib"),
        "xcdatamodel" => ("XAPP_MOMC", "mom"),
        "xcdatamodeld" => ("XAPP_MOMC", "momd"),
        "mlmodel" | "mlpackage" => ("XAPP_COREMLC", "mlmodelc"),
        "metal" => ("XAPP_METAL", "air"),
        _ => return None,
    })
}

fn builtin_model(key: &str) -> bool {
    matches!(key, "XAPP_COREMLC" | "XAPP_MOMC") && env::var_os(key).is_none()
}

pub(super) fn plan(target: &mut Target, blockers: &mut Vec<String>) {
    let generated = target
        .sources
        .extract_if(.., |p| format(p).is_some())
        .collect::<Vec<_>>();
    target.resources.extend(generated);
    let mut metal_checked = false;
    for path in &target.resources {
        if suffix(path) == "metallib"
            && let Err(error) = metal::verify_metallib(path, target.destination, &target.minimum)
        {
            blockers.push(format!("{}: {error:#}", path.display()));
        }
        if suffix(path) == "xcstrings"
            && let Err(error) = super::strings::tables(path)
        {
            blockers.push(format!("{}: {error:#}", path.display()));
        }
        if let Some((key, _)) = format(path) {
            if key == "XAPP_METAL" {
                if !metal_checked {
                    metal_checked = true;
                    let mut tools_available = true;
                    for metal_tool in ["XAPP_METAL", "XAPP_METALLIB"] {
                        if let Err(error) = tool(metal_tool, target.destination) {
                            tools_available = false;
                            blockers.push(format!("{}: {error:#}", path.display()));
                        }
                    }
                    if tools_available && let Err(error) = probe_metal(target) {
                        blockers.push(format!(
                            "{} / {}: {error:#}",
                            target.name,
                            target.destination.sdk()
                        ));
                    }
                }
                continue;
            }
            if builtin_model(key)
                || (tools::MANAGED && key == "XAPP_IBTOOL" && env::var_os(key).is_none())
            {
                continue;
            }
            if let Err(e) = tool(key, target.destination) {
                blockers.push(format!("{}: {e}", path.display()));
            }
        }
        if matches!(
            suffix(path),
            "framework" | "xcframework" | "xcodeproj" | "xcworkspace"
        ) {
            blockers.push(crate::tr!(
                "Risorsa non supportata nella fase Resources: {}",
                path.display()
            ));
        }
    }
}

fn metal_options(target: &Target) -> Result<Vec<std::ffi::OsString>> {
    use project::{expand, resolve, words};
    let settings = &target.settings;
    let mut options = Vec::new();
    let root = Path::new(&settings["SRCROOT"]);
    if let Some(paths) = settings.get("MTL_HEADER_SEARCH_PATHS") {
        for path in words(paths)? {
            let path = local(root, Path::new(&expand(&path, settings)?))?;
            ensure!(
                path.is_dir(),
                "Metal header search path is not a directory: {}",
                path.display()
            );
            options.push("-I".into());
            options.push(path.into_os_string());
        }
    }
    for define in words(&resolve(settings, "MTL_PREPROCESSOR_DEFINITIONS", "")?)? {
        let name = define.split('=').next().unwrap_or_default();
        ensure!(
            !name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'),
            "Invalid Metal preprocessor macro: {name}"
        );
        options.push(format!("-D{define}").into());
    }
    let revision = resolve(settings, "MTL_LANGUAGE_REVISION", "")?;
    if !revision.is_empty() && revision != "UseDefault" {
        let digits = revision
            .strip_prefix("Metal")
            .context("Use an Xcode Metal language revision such as Metal30")?;
        ensure!(
            digits.len() == 2 && digits.bytes().all(|c| c.is_ascii_digit()),
            "Unsupported Metal language revision: {revision}"
        );
        let (major, minor) = digits.split_at(1);
        let platform = if major == "1" || major == "2" {
            if target.destination.mac() {
                "macos-"
            } else {
                "ios-"
            }
        } else {
            ""
        };
        options.push(format!("-std={platform}metal{major}.{minor}").into());
    }
    for (key, yes, no) in [
        ("MTL_FAST_MATH", "-ffast-math", "-fno-fast-math"),
        ("MTL_ENABLE_DEBUG_INFO", "-gline-tables-only", ""),
    ] {
        let value = resolve(settings, key, "")?;
        if key == "MTL_ENABLE_DEBUG_INFO" && value == "INCLUDE_SOURCE" {
            options.extend(["-gline-tables-only".into(), "-frecord-sources".into()]);
            continue;
        }
        let flag = match value.as_str() {
            "YES" => yes,
            "NO" => no,
            "" => "",
            _ => bail!("Unsupported {key}: {value}"),
        };
        if !flag.is_empty() {
            options.push(flag.into());
        }
    }
    let optimization = resolve(settings, "MTL_OPTIMIZATION_LEVEL", "")?;
    match optimization.as_str() {
        "" | "Default" | "-O2" => (),
        "s" | "Size" | "-Os" => options.push("-Os".into()),
        _ => bail!("Unsupported MTL_OPTIMIZATION_LEVEL: {optimization}"),
    }
    for flag in words(&resolve(settings, "MTL_COMPILER_FLAGS", "")?)? {
        ensure!(
            matches!(
                flag.as_str(),
                "-O0"
                    | "-O1"
                    | "-O2"
                    | "-O3"
                    | "-Os"
                    | "-g"
                    | "-gline-tables-only"
                    | "-fno-fast-math"
                    | "-ffast-math"
                    | "-Werror"
            ),
            "Unsupported Metal compiler flag: {flag}"
        );
        options.push(flag.into());
    }
    Ok(options)
}

fn metal_dependency_flags(help: &str) -> bool {
    ["-MD", "-MF"].into_iter().all(|flag| {
        help.lines()
            .any(|line| line.split_whitespace().next() == Some(flag))
    })
}

fn metal_dependencies(target: &Target, sdk: Option<&Path>) -> Result<bool> {
    let mut command = destination_tool("XAPP_METAL", &target.minimum, sdk, target.destination)?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let output = command
        .arg("--help")
        .stdin(std::process::Stdio::null())
        .output()?;
    let supported = output.status.success()
        && (metal_dependency_flags(&String::from_utf8_lossy(&output.stdout))
            || metal_dependency_flags(&String::from_utf8_lossy(&output.stderr)));
    if !supported {
        log::debug!("Metal compiler does not advertise -MD and -MF dependency flags");
    }
    Ok(supported)
}

fn trace_metal_dependencies(path: &Path) -> Result<()> {
    verify(path)?;
    let dependencies = fs::read_to_string(path)?;
    ensure!(
        dependencies.contains(':'),
        "Invalid Metal compiler dependency file"
    );
    log::debug!("Metal compiler dependencies:\n{dependencies}");
    Ok(())
}

fn probe_metal(target: &Target) -> Result<()> {
    let sdk = target
        .settings
        .get("SDKROOT")
        .map(Path::new)
        .filter(|path| path.is_absolute() && path.is_dir());
    let mut compiler = destination_tool("XAPP_METAL", &target.minimum, sdk, target.destination)?;
    let mut linker = destination_tool("XAPP_METALLIB", &target.minimum, sdk, target.destination)?;
    let work = tempfile::tempdir()?;
    let source = work.path().join("probe.metal");
    let air = work.path().join("probe.air");
    let library = work.path().join("probe.metallib");
    let dependencies = work.path().join("probe.d");
    fs::write(
        &source,
        "#include <metal_stdlib>\nkernel void xappProbe() {}\n",
    )?;
    let triple = target.destination.metal_triple(&target.minimum);
    let track_dependencies = metal_dependencies(target, sdk)?;
    if track_dependencies {
        compiler.args(["-MD", "-MF"]).arg(&dependencies);
    }
    run(
        compiler
            .args(["-target", &triple])
            .args(metal_options(target)?)
            .arg("-c")
            .arg(&source)
            .arg("-o")
            .arg(&air),
        &format!("Metal compiler capability for {triple}"),
    )?;
    if track_dependencies {
        trace_metal_dependencies(&dependencies)?;
    }
    metal::verify_air(&air, target.destination, &target.minimum)?;
    run(
        linker.arg(&air).arg("-o").arg(&library),
        &format!("Metal linker capability for {triple}"),
    )?;
    metal::verify_metallib(&library, target.destination, &target.minimum)
}

fn destination(dir: &Path, name: &Path, ext: &str) -> Result<PathBuf> {
    let mut dest = dir.to_owned();
    if let Some(parent) = name.parent().filter(|p| suffix(p) == "lproj") {
        dest.push(
            parent
                .file_name()
                .context(crate::tr!("Lingua non valida"))?,
        );
        fs::create_dir_all(&dest)?;
        ensure!(
            fs::symlink_metadata(&dest)?.is_dir(),
            crate::tr!("Cartella lingua non valida: {}", dest.display())
        );
    }
    dest.push(
        name.file_name()
            .context(crate::tr!("Nome risorsa assente"))?,
    );
    dest.set_extension(ext);
    Ok(dest)
}

fn destination_tool(
    key: &str,
    minimum: &str,
    sdk: Option<&Path>,
    platform: Destination,
) -> Result<Command> {
    let mut cmd = tool(key, platform)?;
    cmd.env_remove("IPHONEOS_DEPLOYMENT_TARGET")
        .env_remove("MACOSX_DEPLOYMENT_TARGET");
    cmd.env(platform.deployment(), minimum);
    if let Some(sdk) = sdk {
        cmd.env("SDKROOT", sdk);
    } else {
        cmd.env_remove("SDKROOT");
    }
    Ok(cmd)
}

/// MSBuild can give a linked file a different name or localization in the bundle.
pub(in crate::commands::build) fn compile_interface(
    src: &Path,
    name: &Path,
    dir: &Path,
    sdk: Option<&Path>,
    minimum: &str,
    module: &str,
) -> Result<()> {
    compile_interface_for(src, name, dir, sdk, minimum, module, Destination::Device)
}

fn compile_interface_for(
    src: &Path,
    name: &Path,
    dir: &Path,
    sdk: Option<&Path>,
    minimum: &str,
    module: &str,
    platform: Destination,
) -> Result<()> {
    let Some(("XAPP_IBTOOL", ext)) = format(src) else {
        bail!(crate::tr!(
            "Usa uno storyboard o un file XIB per InterfaceDefinition: {}",
            src.display()
        ));
    };
    let dest = destination(dir, name, ext)?;
    ensure!(
        !dest.try_exists()?,
        crate::tr!("Risorsa duplicata: {}", dest.display())
    );
    let mut cmd = destination_tool("XAPP_IBTOOL", minimum, sdk, platform)
        .with_context(|| crate::tr!("Compilazione di {}", src.display()))?;
    if platform.mac() {
        cmd.args(["--target-device", "mac"]);
    }
    cmd.arg("--compile").arg(&dest).arg(src).args([
        "--minimum-deployment-target",
        minimum,
        "--module",
        module,
    ]);
    run(&mut cmd, &format!("XAPP_IBTOOL / {}", src.display()))?;
    verify(&dest)
}

pub(super) fn compile(target: &Target, dir: &Path, sdk: Option<&Path>) -> Result<()> {
    for src in &target.resources {
        if suffix(src) == "metallib" {
            metal::verify_metallib(src, target.destination, &target.minimum)?;
        }
    }
    if !target.resources.iter().any(|src| generated(src)) {
        return Ok(());
    }
    let mut air = Vec::new();
    let work = tempfile::tempdir()?;
    let track_metal_dependencies = target.resources.iter().any(|src| suffix(src) == "metal")
        && metal_dependencies(target, sdk)?;
    for src in &target.resources {
        let Some((key, ext)) = format(src) else {
            continue;
        };
        if key == "XAPP_IBTOOL" {
            compile_interface_for(
                src,
                src,
                dir,
                sdk,
                &target.minimum,
                &target.settings["PRODUCT_MODULE_NAME"],
                target.destination,
            )?;
            continue;
        }
        let mut dest = destination(dir, src, ext)?;
        if builtin_model(key) {
            if key == "XAPP_MOMC" {
                core_data::compile(src, &dest, &target.settings["PRODUCT_MODULE_NAME"])
                    .with_context(|| format!("Core Data / {}", src.display()))?;
            } else {
                xcoreml::compile(src, &dest)
                    .with_context(|| format!("Core ML / {}", src.display()))?;
            }
            continue;
        }
        let mut cmd = destination_tool(key, &target.minimum, sdk, target.destination)?;
        match key {
            "XAPP_MOMC" => {
                cmd.arg(src).arg(&dest);
            }
            "XAPP_COREMLC" => {
                cmd.arg("compile").arg(src).arg(
                    dest.parent()
                        .context(crate::tr!("Cartella risorsa assente"))?,
                );
            }
            "XAPP_METAL" => {
                dest = work.path().join(format!("{}.air", air.len()));
                if track_metal_dependencies {
                    cmd.args(["-MD", "-MF"]).arg(dest.with_extension("d"));
                }
                cmd.arg("-target")
                    .arg(target.destination.metal_triple(&target.minimum))
                    .args(metal_options(target)?)
                    .arg("-c")
                    .arg(src)
                    .arg("-o")
                    .arg(&dest);
                air.push(dest.clone());
            }
            _ => unreachable!(),
        }
        ensure!(
            !dest.try_exists()?,
            crate::tr!("Risorsa duplicata: {}", dest.display())
        );
        run(&mut cmd, &format!("{} / {}", key, src.display()))?;
        verify(&dest)?;
        if key == "XAPP_METAL" {
            metal::verify_air(&dest, target.destination, &target.minimum)?;
            if track_metal_dependencies {
                trace_metal_dependencies(&dest.with_extension("d"))?;
            }
        }
        if key == "XAPP_COREMLC" {
            verify(&dest.join("coremldata.bin"))?;
        }
    }
    if !air.is_empty() {
        let dest = dir.join("default.metallib");
        ensure!(
            !dest.try_exists()?,
            crate::tr!("default.metallib duplicata")
        );
        run(
            destination_tool("XAPP_METALLIB", &target.minimum, sdk, target.destination)?
                .args(air)
                .arg("-o")
                .arg(&dest),
            crate::tr!("Collegamento Metal"),
        )?;
        metal::verify_metallib(&dest, target.destination, &target.minimum)?;
    }
    Ok(())
}

#[test]
fn desktop_metal_options() {
    let work = tempfile::tempdir().unwrap();
    let headers = work.path().join("Headers");
    fs::create_dir(&headers).unwrap();
    let args = BuildArgs {
        triple: Some("arm64-apple-macosx13.0".into()),
        ..Default::default()
    };
    let settings = BTreeMap::from([
        (
            "PRODUCT_BUNDLE_IDENTIFIER".into(),
            "org.example.metal".into(),
        ),
        ("GENERATE_INFOPLIST_FILE".into(), "YES".into()),
        ("MTL_HEADER_SEARCH_PATHS".into(), "Headers".into()),
        ("MTL_PREPROCESSOR_DEFINITIONS".into(), "DESKTOP=1".into()),
        ("MTL_LANGUAGE_REVISION".into(), "Metal23".into()),
        ("MTL_OPTIMIZATION_LEVEL".into(), "s".into()),
        ("MTL_ENABLE_DEBUG_INFO".into(), "YES".into()),
    ]);
    let mut blockers = vec![];
    let target = project::make_target(
        work.path(),
        "en",
        "MetalApp".into(),
        APP,
        project::TargetConfig {
            config: "Release",
            args: &args,
        },
        settings,
        &mut blockers,
    )
    .unwrap();
    let options = metal_options(&target).unwrap();
    assert_eq!(
        fs::canonicalize(Path::new(&options[1])).unwrap(),
        fs::canonicalize(&headers).unwrap()
    );
    assert_eq!(
        options
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != 1)
            .map(|(_, option)| option.clone())
            .collect::<Vec<_>>(),
        [
            std::ffi::OsString::from("-I"),
            "-DDESKTOP=1".into(),
            "-std=macos-metal2.3".into(),
            "-gline-tables-only".into(),
            "-Os".into()
        ]
    );
}

#[test]
fn metal_dependency_capability() {
    assert!(metal_dependency_flags(
        "OPTIONS:\n  -MD  Write dependencies\n  -MF <file>  Dependency output"
    ));
    assert!(!metal_dependency_flags(
        "  -MMD  Write dependencies\n  -MF <file>"
    ));
    assert!(!metal_dependency_flags(
        "  -MD  Write dependencies\n  -MQ <target>"
    ));
}

pub(in crate::commands::build) fn verify(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)
        .with_context(|| crate::tr!("Output mancante: {}", path.display()))?;
    ensure!(
        (meta.is_file() && meta.len() > 0)
            || (meta.is_dir() && fs::read_dir(path)?.next().transpose()?.is_some()),
        crate::tr!("Output vuoto o non valido: {}", path.display())
    );
    Ok(())
}

pub(super) fn generated(path: &Path) -> bool {
    format(path).is_some()
}
