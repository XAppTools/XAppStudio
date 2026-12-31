//! Local CoreCLR device builds with the iOS workload and Darwin LLD.
use super::{run, tools, xcode};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(serde::Deserialize)]
struct Plan {
    arguments: Vec<String>,
    references: Vec<Reference>,
    executable: String,
    minimum: String,
    interfaces: Vec<Interface>,
}

#[derive(serde::Deserialize)]
struct Interface {
    source: PathBuf,
    name: PathBuf,
}

#[derive(serde::Deserialize)]
struct Reference {
    path: PathBuf,
    force: bool,
}

fn link(app: &Path, plan: Plan, linker: &Path) -> Result<()> {
    use std::io::Read;
    let mut cmd = Command::new(linker);
    if linker
        .file_stem()
        .is_some_and(|s| s == "rust-lld" || s == "lld")
    {
        cmd.args(["-flavor", "darwin"]);
    }
    cmd.args(plan.arguments);
    let mut seen = std::collections::BTreeSet::new();
    for reference in plan.references {
        let (library, _) = xcode::platform_library(&reference.path, super::Destination::Device)?;
        if !seen.insert(library.clone()) {
            continue;
        }
        let binary = match library.extension().and_then(|s| s.to_str()) {
            Some("framework") => library.join(
                library
                    .file_stem()
                    .context(crate::tr!("Nome del framework mancante"))?,
            ),
            Some("dylib" | "a") => library.clone(),
            _ => bail!(crate::tr!(
                "Riferimento nativo non supportato: {}",
                library.display()
            )),
        };
        let mut magic = [0; 8];
        fs::File::open(&binary)
            .with_context(|| binary.display().to_string())?
            .read_exact(&mut magic)?;
        if &magic == b"!<arch>\n" {
            if reference.force {
                cmd.arg("-force_load");
            }
        } else {
            xcode::embed(&library, app, super::Destination::Device, None)
                .with_context(|| binary.display().to_string())?;
        }
        cmd.arg(binary);
    }
    ensure!(
        Path::new(&plan.executable).file_name() == Some(plan.executable.as_ref()),
        crate::tr!("Eseguibile non valido")
    );
    run(
        cmd.arg("-o").arg(app.join(plan.executable)),
        crate::tr!("Collegamento ARM64 iOS"),
    )?;
    Ok(())
}
pub(super) fn compile(root: &Path, app: &Path, sdk: Option<&Path>, args: &[String]) -> Result<()> {
    use super::{darwin_ld, sdk, swift_command};
    let device = match sdk {
        Some(path) => sdk::locate(path)?,
        None => sdk::current()?.context(crate::tr!("Configura l’SDK iPhoneOS in XAppStudio"))?,
    };
    let swift = swift_command(false)?;
    let temp = tempfile::tempdir()?;
    let script = temp.path().join("build.ps1");
    fs::write(&script, include_str!("dotnet/build.ps1"))?;
    fs::write(
        temp.path().join("paths.ps1"),
        include_str!("dotnet/paths.ps1"),
    )?;
    fs::write(
        temp.path().join("native-assets.ps1"),
        include_str!("dotnet/native-assets.ps1"),
    )?;
    fs::write(
        temp.path().join("runtime-image.ps1"),
        include_str!("dotnet/runtime-image.ps1"),
    )?;
    fs::write(
        temp.path().join("darwin-link.rs"),
        include_str!("dotnet/darwin-link.rs"),
    )?;
    fs::write(
        temp.path().join("rust-ios.ps1"),
        include_str!("dotnet/rust-ios.ps1"),
    )?;
    let mut cmd = Command::new(tools::host("dotnet", "pwsh", "pwsh")?);
    cmd.env("XAPP_ACTOOL", tools::assets()?);
    for (key, value) in swift.get_envs() {
        if let Some(value) = value {
            cmd.env(key, value);
        }
    }
    if tools::MANAGED {
        let dotnet = tools::dotnet(true)?;
        cmd.env("XAPP_DOTNET_RESTORE", "1");
        tools::prepend(&mut cmd, [dotnet.parent().context("dotnet")?.to_owned()])?;
        tools::rust_env(&mut cmd)?;
    }
    cmd.env("XAPP_CC", tools::llvm("XAPP_CC", "clang")?);
    let linker = darwin_ld()?;
    cmd.current_dir(root)
        .env("XAPP_SWIFTC", swift.get_program())
        .env("XAPP_LD", &linker)
        .env("XAPP_SDK_VERSION", device.version)
        .env(
            "XAPP_SWIFT_RESOURCES",
            sdk::resources(&device.root)
                .context(crate::tr!("Importa la toolchain Swift da Xcode"))?,
        )
        .env("SDKROOT", &device.root)
        .args(["-NoProfile", "-NonInteractive", "-File"])
        .arg(script)
        .args(
            args.iter()
                .map(|arg| arg.replace("{app}", &app.to_string_lossy())),
        );
    run(&mut cmd, crate::tr!("Compilazione .NET iOS locale"))?;
    let plan: Plan = serde_json::from_slice(&fs::read(temp.path().join("work/link.json"))?)?;
    for item in &plan.interfaces {
        xcode::compile_interface(
            &item.source,
            &item.name,
            app,
            Some(&device.root),
            &plan.minimum,
            &plan.executable,
        )?;
    }
    link(app, plan, &linker)?;
    sign_bundle(app)?;
    let plugins = app.join("PlugIns");
    if plugins.try_exists()? {
        for item in fs::read_dir(plugins)? {
            let path = item?.path();
            if path.extension().is_some_and(|ext| ext == "appex") {
                sign_bundle(&path)?;
            }
        }
    }
    Ok(())
}

fn verify_launch_controller(storyboard: &Path) -> Result<()> {
    let metadata: plist::Dictionary = plist::from_file(storyboard.join("Info.plist")).context(
        crate::tr!("Info.plist dello storyboard mancante o non valido"),
    )?;
    let id = metadata
        .get("UIStoryboardDesignatedEntryPointIdentifier")
        .and_then(plist::Value::as_string)
        .context(crate::tr!(
            "Seleziona il controller iniziale nello storyboard di avvio"
        ))?;
    let nib = metadata
        .get("UIViewControllerIdentifiersToNibNames")
        .and_then(plist::Value::as_dictionary)
        .and_then(|names| names.get(id))
        .and_then(plist::Value::as_string)
        .with_context(|| crate::tr!("Manca il nome del NIB per il controller {id}",))?;
    xcode::file_name(nib)?;
    xcode::verify_resource(&storyboard.join(format!("{nib}.nib")))
}

fn verify_launch_storyboard(app: &Path, info: &plist::Dictionary) -> Result<()> {
    let Some(value) = info.get("UILaunchStoryboardName") else {
        return Ok(());
    };
    let name = value
        .as_string()
        .context(crate::tr!("UILaunchStoryboardName deve essere una stringa"))?;
    xcode::file_name(name).context(crate::tr!("Nome UILaunchStoryboardName non valido"))?;
    let folder = format!("{name}.storyboardc");
    let mut found = false;
    for entry in fs::read_dir(app)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let path = entry.path();
        let storyboard = if entry.file_name() == folder.as_str() {
            path
        } else if path.extension().is_some_and(|ext| ext == "lproj") {
            let localized = path.join(&folder);
            if !localized.try_exists()? {
                continue;
            }
            localized
        } else {
            continue;
        };
        verify_launch_controller(&storyboard).with_context(|| {
            crate::tr!("Storyboard di avvio non valido: {}", storyboard.display())
        })?;
        found = true;
    }
    ensure!(
        found,
        crate::tr!(
            "Manca {folder}. Aggiungi {name}.storyboard come InterfaceDefinition o correggi UILaunchStoryboardName in Info.plist.",
        )
    );
    Ok(())
}

fn sign_bundle(dir: &Path) -> Result<()> {
    let info: plist::Dictionary = plist::from_file(dir.join("Info.plist"))?;
    verify_launch_storyboard(dir, &info)?;
    let string = |key| {
        info.get(key)
            .and_then(plist::Value::as_string)
            .context(crate::tr!("Info.plist incompleto"))
    };
    let name = string("CFBundleExecutable")?;
    ensure!(
        Path::new(name).file_name() == Some(name.as_ref()),
        crate::tr!("Eseguibile non valido")
    );
    let rights = dir.join("XApp.entitlements");
    let entitlements = if rights.try_exists()? {
        let value = plist::from_file(&rights)?;
        fs::remove_file(rights)?;
        value
    } else {
        plist::Dictionary::new()
    };
    xcode::sign_binary(
        &dir.join(name),
        string("CFBundleIdentifier")?,
        &entitlements,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_storyboard_requires_the_declared_controller_in_each_localization() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path();
        let mut info = plist::Dictionary::new();
        verify_launch_storyboard(app, &info).unwrap();
        info.insert("UILaunchStoryboardName".into(), "Start".into());
        let error = verify_launch_storyboard(app, &info).unwrap_err();
        assert!(error.to_string().contains("Start.storyboardc"));

        for folder in ["Base.lproj", "it.lproj", ""] {
            let storyboard = app.join(folder).join("Start.storyboardc");
            fs::create_dir_all(&storyboard).unwrap();
            plist::to_file_binary(
                storyboard.join("Info.plist"),
                &serde_json::json!({
                    "UIStoryboardDesignatedEntryPointIdentifier": "initial",
                    "UIViewControllerIdentifiersToNibNames": {"initial": "Controller"}
                }),
            )
            .unwrap();
            let error = verify_launch_storyboard(app, &info).unwrap_err();
            assert!(format!("{error:#}").contains("Controller.nib"));
            let nib = storyboard.join("Controller.nib");
            fs::write(&nib, []).unwrap();
            assert!(verify_launch_storyboard(app, &info).is_err());
            fs::write(nib, b"NIBArchive").unwrap();
            verify_launch_storyboard(app, &info).unwrap();
        }
    }

    #[test]
    fn launch_storyboard_names_cannot_escape_the_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let mut info = plist::Dictionary::new();
        info.insert("UILaunchStoryboardName".into(), "../Outside".into());
        let error = verify_launch_storyboard(dir.path(), &info).unwrap_err();
        assert!(error.to_string().contains("UILaunchStoryboardName"));
    }

    #[test]
    fn linked_interfaces_preserve_localization_and_refuse_existing_outputs() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path();
        fs::create_dir(app.join("Base.lproj")).unwrap();
        for (src, output) in [
            ("Source.storyboard", "Launch.storyboardc"),
            ("View.xib", "Launch.nib"),
        ] {
            let dest = app.join("Base.lproj").join(output);
            fs::write(&dest, b"existing").unwrap();
            let error = xcode::compile_interface(
                Path::new(src),
                &Path::new("Resources/Base.lproj/Launch")
                    .with_extension(Path::new(src).extension().unwrap()),
                app,
                None,
                "15.0",
                "App",
            )
            .unwrap_err();
            assert!(error.to_string().contains("Risorsa duplicata"), "{error:#}");
            assert_eq!(fs::read(dest).unwrap(), b"existing");
        }
    }
}
