//! Compile device resources in the target staging area.
use super::{
    super::{run, tools},
    project::suffix,
    *,
};
use std::{env, process::Command};

pub(super) fn tool(key: &str) -> Result<Command> {
    if key == "XAPP_IBTOOL"
        && tools::MANAGED
        && env::var_os(key).is_none()
        && super::super::portable_tool("ibtool/xapp-ibtool").is_none()
    {
        return Ok(Command::new(tools::managed(
            "ibtool",
            "ibtool/xapp-ibtool",
        )?));
    }
    let exe = env::var_os(key).map(PathBuf::from).or_else(|| match key {
        "XAPP_IBTOOL" => super::super::portable_tool("ibtool/xapp-ibtool"),
        "XAPP_METAL" | "XAPP_METALLIB" if cfg!(windows) => {
            let base = PathBuf::from(env::var_os("ProgramFiles")?).join("Metal Developer Tools");
            let name = if key == "XAPP_METAL" {
                "metal.exe"
            } else {
                "metallib.exe"
            };
            ["bin", "ios/bin"]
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
                    "Esegui setup-ibtool.ps1 per XIB e storyboard compatibili o fornisci .nib e .storyboardc."
                )
            }
            "XAPP_METAL" | "XAPP_METALLIB" if cfg!(target_os = "linux") => {
                crate::tr!("Fornisci una libreria .metallib compilata per iOS.")
            }
            "XAPP_METAL" | "XAPP_METALLIB" => {
                crate::tr!("Installa Metal Developer Tools per Windows o fornisci .metallib.")
            }
            "XAPP_COREMLC" => {
                crate::tr!(
                    "Rimuovi XAPP_COREMLC per usare il compilatore Rust o fornisci il modello .mlmodelc compilato per iOS."
                )
            }
            "XAPP_MOMC" => crate::tr!("Fornisci il modello .mom o .momd compilato per iOS."),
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

fn builtin_coreml(key: &str) -> bool {
    key == "XAPP_COREMLC" && env::var_os(key).is_none()
}

pub(super) fn plan(target: &mut Target, blockers: &mut Vec<String>) {
    let generated = target
        .sources
        .extract_if(.., |p| format(p).is_some())
        .collect::<Vec<_>>();
    target.resources.extend(generated);
    for path in &target.resources {
        if let Some((key, _)) = format(path) {
            if builtin_coreml(key)
                || (tools::MANAGED && key == "XAPP_IBTOOL" && env::var_os(key).is_none())
            {
                continue;
            }
            for tool_key in [Some(key), (key == "XAPP_METAL").then_some("XAPP_METALLIB")]
                .into_iter()
                .flatten()
            {
                if let Err(e) = tool(tool_key) {
                    blockers.push(format!("{}: {e}", path.display()));
                }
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

fn device_tool(key: &str, minimum: &str, sdk: Option<&Path>) -> Result<Command> {
    let mut cmd = tool(key)?;
    cmd.env("IPHONEOS_DEPLOYMENT_TARGET", minimum);
    if let Some(sdk) = sdk {
        cmd.env("SDKROOT", sdk);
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
    let mut cmd = device_tool("XAPP_IBTOOL", minimum, sdk)
        .with_context(|| crate::tr!("Compilazione di {}", src.display()))?;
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
    if !target.resources.iter().any(|src| generated(src)) {
        return Ok(());
    }
    let mut air = Vec::new();
    let work = tempfile::tempdir()?;
    for src in &target.resources {
        let Some((key, ext)) = format(src) else {
            continue;
        };
        if key == "XAPP_IBTOOL" {
            compile_interface(
                src,
                src,
                dir,
                sdk,
                &target.minimum,
                &target.settings["PRODUCT_MODULE_NAME"],
            )?;
            continue;
        }
        let mut dest = destination(dir, src, ext)?;
        if builtin_coreml(key) {
            xcoreml::compile(src, &dest).with_context(|| format!("Core ML / {}", src.display()))?;
            continue;
        }
        let mut cmd = device_tool(key, &target.minimum, sdk)?;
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
                cmd.arg("-target")
                    .arg(format!("air64-apple-ios{}", target.minimum))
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
            tool("XAPP_METALLIB")?.args(air).arg("-o").arg(&dest),
            crate::tr!("Collegamento Metal"),
        )?;
        verify(&dest)?;
        use std::io::Read;
        let mut magic = [0; 4];
        fs::File::open(&dest)?.read_exact(&mut magic)?;
        ensure!(&magic == b"MTLB", crate::tr!("Libreria Metal non valida"));
    }
    Ok(())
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
