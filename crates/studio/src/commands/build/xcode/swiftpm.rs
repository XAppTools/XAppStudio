//! xtool v1 manifests. Only a build may evaluate the Swift package.
use super::{
    super::{run, swift_command},
    *,
};
use serde::Deserialize;
use std::env;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Schema {
    version: u32,
    scheme: Option<String>,
    project: Option<PathBuf>,
    #[serde(rename = "orgID")]
    org: Option<String>,
    #[serde(rename = "bundleID")]
    id: Option<String>,
    product: Option<String>,
    info_path: Option<String>,
    entitlements_path: Option<String>,
    icon_path: Option<String>,
    #[serde(default)]
    resources: Vec<PathBuf>,
    #[serde(default)]
    extensions: Vec<Extension>,
    #[serde(rename = "skipLSP")]
    _skip_lsp: Option<bool>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Extension {
    product: String,
    #[serde(rename = "bundleID")]
    id: Option<String>,
    info_path: String,
    entitlements_path: Option<String>,
    #[serde(default)]
    resources: Vec<PathBuf>,
}

pub(super) fn matches(path: &Path) -> bool {
    path.file_name().is_some_and(|n| {
        n.eq_ignore_ascii_case("Package.swift") || n.eq_ignore_ascii_case("xtool.yml")
    })
}
fn products(root: &Path, destination: Destination) -> Result<(Vec<String>, Option<String>)> {
    let out = run(
        swift_command(true)?
            .current_dir(root)
            .args(["package", "dump-package"]),
        crate::tr!("Lettura del pacchetto con SwiftPM. Configura XAPP_SWIFT"),
    )?;
    let dump: serde_json::Value = serde_json::from_str(&out)?;
    let names = dump["products"]
        .as_array()
        .context(crate::tr!("Prodotti SwiftPM assenti"))?
        .iter()
        .filter(|p| {
            matches!(
                p["type"]["library"][0].as_str(),
                Some("automatic" | "static")
            )
        })
        .filter_map(|p| p["name"].as_str().map(str::to_owned))
        .collect();
    let version = dump["platforms"]
        .as_array()
        .and_then(|list| {
            list.iter()
                .find(|p| p["platformName"] == destination.family())
        })
        .and_then(|p| p["version"].as_str())
        .map(str::to_owned);
    Ok((names, version))
}

pub(super) fn plan(args: &BuildArgs, evaluate: bool) -> Result<Plan> {
    let source = std::path::absolute(&args.project)?;
    let root = source
        .parent()
        .context(crate::tr!("Cartella progetto assente"))?
        .to_owned();
    let file = local(&root, Path::new("xtool.yml"))
        .context(crate::tr!("Seleziona un pacchetto con xtool.yml"))?;
    let spec: Schema = serde_yaml_ng::from_slice(&fs::read(file)?)
        .context(crate::tr!("Formato xtool.yml non valido"))?;
    ensure!(
        spec.version == 1,
        crate::tr!("Versione xtool.yml non supportata")
    );
    let mut container = spec.project;
    if container.is_none() && !root.join("Package.swift").try_exists()? {
        for suffix in ["xcworkspace", "xcodeproj"] {
            let mut candidates = vec![];
            for entry in fs::read_dir(&root)? {
                let p = entry?.path();
                if project::suffix(&p) == suffix && p.is_dir() {
                    candidates.push(p)
                }
            }
            ensure!(
                candidates.len() <= 1,
                "Multiple Xcode containers. Set project in xtool.yml"
            );
            if let Some(p) = candidates.pop() {
                container = Some(p);
                break;
            }
        }
    }
    if let Some(path) = container {
        let project = local(&root, &path)?;
        ensure!(
            matches!(project::suffix(&project), "xcodeproj" | "xcworkspace") && project.is_dir(),
            "Select an Xcode project or workspace in xtool.yml"
        );
        return open(&BuildArgs {
            project,
            scheme: args.scheme.clone().or(spec.scheme),
            ..args.clone()
        });
    }
    ensure!(
        spec.scheme.is_none() && args.scheme.is_none(),
        "Scheme selection requires an Xcode project or workspace"
    );
    local(&root, Path::new("Package.swift"))
        .context(crate::tr!("Serve Package.swift accanto a xtool.yml"))?;
    let config = args
        .configuration
        .clone()
        .unwrap_or_else(|| "Release".into());
    ensure!(
        matches!(config.as_str(), "Debug" | "Release"),
        crate::tr!("Per SwiftPM usa Debug o Release")
    );
    let destination = args.destination()?.0;
    let (names, minimum) = if evaluate {
        products(&root, destination)?
    } else {
        (vec![], None)
    };
    let name=args.target.clone().or(spec.product).or_else(||(names.len()==1).then(||names[0].clone()))
        .context(crate::tr!("Indica il prodotto libreria con --target o product in xtool.yml. La build può rilevare una sola libreria automaticamente."))?;
    let id = spec
        .id
        .or_else(|| spec.org.map(|org| format!("{org}.{name}")))
        .context(crate::tr!("Specifica bundleID oppure orgID in xtool.yml"))?;
    let mut blockers = Vec::new();
    let mut make = |product: String,
                    bundle: String,
                    extension: bool,
                    info: Option<String>,
                    rights: Option<String>,
                    resources: Vec<PathBuf>|
     -> Result<Target> {
        file_name(&product)?;
        ensure!(
            product
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b' ')),
            crate::tr!("Nome prodotto SwiftPM non supportato")
        );
        if evaluate {
            ensure!(
                names.contains(&product),
                crate::tr!(
                    "Prodotto libreria automatico o statico assente: {product}. Disponibili: {}",
                    names.join(", ")
                )
            );
        }
        let mut settings = BTreeMap::from([
            ("PRODUCT_BUNDLE_IDENTIFIER".into(), bundle),
            ("GENERATE_INFOPLIST_FILE".into(), "YES".into()),
            ("TARGETED_DEVICE_FAMILY".into(), "1,2".into()),
            (
                destination.deployment().into(),
                minimum.clone().unwrap_or_else(|| "13.0".into()),
            ),
        ]);
        if !extension && !destination.mac() {
            settings.insert(
                "INFOPLIST_KEY_UILaunchScreen_Generation".into(),
                "YES".into(),
            );
        }
        if let Some(path) = info {
            settings.insert("INFOPLIST_FILE".into(), path);
        }
        if let Some(path) = rights {
            settings.insert("CODE_SIGN_ENTITLEMENTS".into(), path);
        }
        let mut target = project::make_target(
            &root,
            "en",
            product,
            if extension { EXT } else { APP },
            project::TargetConfig {
                config: &config,
                args,
            },
            settings,
            &mut blockers,
        )?;
        for item in resources {
            let path = local(&root, &item)?;
            ensure!(
                path.file_name().is_some() && fs::canonicalize(&path)? != fs::canonicalize(&root)?,
                crate::tr!("Risorsa non valida: {}", item.display())
            );
            target.resources.insert(path);
        }
        resources::plan(&mut target, &mut blockers);
        Ok(target)
    };
    let mut app = make(
        name,
        id,
        false,
        spec.info_path,
        spec.entitlements_path,
        spec.resources,
    )?;
    let mut extensions = vec![];
    for ext in spec.extensions {
        ensure!(
            ext.product != app.product,
            crate::tr!("Prodotto condiviso tra app ed estensione")
        );
        let bundle = ext
            .id
            .unwrap_or_else(|| format!("{}.{}", app.bundle_id, ext.product));
        extensions.push(make(
            ext.product,
            bundle,
            true,
            Some(ext.info_path),
            ext.entitlements_path,
            ext.resources,
        )?);
    }
    if let Some(icon) = spec.icon_path {
        let path = local(&root, Path::new(&icon))?;
        ensure!(
            path.is_file()
                && project::suffix(&path).eq_ignore_ascii_case("png")
                && image::image_dimensions(&path)? == (1024, 1024),
            crate::tr!("iconPath richiede un PNG 1024 × 1024")
        );
        app.icon = Some(path);
        app.settings.insert(
            "ASSETCATALOG_COMPILER_APPICON_NAME".into(),
            "AppIcon".into(),
        );
    }
    project::validate_extensions(&app, &extensions)?;
    Ok(Plan {
        swift_package: true,
        root,
        configuration: config,
        package_lock: None,
        static_libraries: vec![],
        app,
        extensions,
        xpc_services: vec![],
        helper_apps: vec![],
        blockers,
    })
}

/// Use an isolated executable target so SwiftPM links the selected library's entry point.
fn manifest(root: &Path, target: &Target) -> Result<String> {
    let path = root
        .to_str()
        .context(crate::tr!("Percorso non Unicode"))?
        .replace('\\', "/");
    ensure!(
        !path.contains(['"', '\r', '\n']),
        crate::tr!("Percorso SwiftPM non valido")
    );
    let ext = if target.extension {
        r#".linkedFramework("Foundation"), .unsafeFlags(["-Xlinker", "-e", "-Xlinker", "_NSExtensionMain"]),"#
    } else {
        ""
    };
    let runpaths = target
        .framework_runpaths()
        .into_iter()
        .map(|path| format!(r#".unsafeFlags(["-Xlinker", "-rpath", "-Xlinker", "{path}"])"#))
        .collect::<Vec<_>>()
        .join(",\n      ");
    Ok(format!(
        r#"// swift-tools-version: 6.0
import PackageDescription
let package = Package(
  name: "XAppBuild",
  platforms: [.{}("{}")],
  dependencies: [.package(name: "LocalSource", path: "{path}")],
  targets: [.executableTarget(
    name: "XAppEntry",
    dependencies: [.product(name: "{}", package: "LocalSource")],
    linkerSettings: [
      {ext}
      {runpaths}
    ]
  )]
)
"#,
        if target.destination.mac() {
            "macOS"
        } else {
            "iOS"
        },
        target.minimum,
        target.product
    ))
}

pub(super) fn build(plan: &Plan, app: &Path, args: &BuildArgs) -> Result<()> {
    let sdk = compiler::device_sdk(plan, args)?;
    let installed = env::var_os("XAPP_SWIFT_SDK");
    if plan.app.destination.mac() {
        ensure!(
            sdk.is_some(),
            "Select an authorized MacOSX.sdk with --sdk or SDKROOT."
        );
    }
    ensure!(
        sdk.is_some() || installed.is_some(),
        crate::tr!(
            "Specifica --sdk iPhoneOS.sdk o XAPP_SWIFT_SDK con l’identificativo Swift SDK per iOS"
        )
    );
    for target in plan.targets() {
        let work = tempfile::tempdir()?;
        let source = work.path().join("Sources/XAppEntry");
        fs::create_dir_all(&source)?;
        fs::write(
            source.join("link.c"),
            "/* Entry point supplied by the library. */\n",
        )?;
        fs::write(
            work.path().join("Package.swift"),
            manifest(&plan.root, target)?,
        )?;
        let mut cmd = swift_command(true)?;
        cmd.current_dir(work.path())
            .env("LIBTOOL", compiler::archiver()?)
            .args([
                "build",
                "--build-system",
                "native",
                "--disable-index-store",
                "--configuration",
                &plan.configuration.to_lowercase(),
                "--product",
                "XAppEntry",
            ]);
        if let Some(path) = &sdk {
            super::super::sdk::configure(&mut cmd, &path.root, true);
            path.swift_link(&mut cmd, &target.minimum, true, target.destination)?;
            cmd.arg("--triple")
                .arg(target.destination.triple(&target.minimum))
                .arg("--sdk")
                .arg(&path.root);
        } else if let Some(id) = &installed {
            cmd.arg("--swift-sdk").arg(id);
            if args.triple.is_some() {
                cmd.arg("--triple")
                    .arg(target.destination.triple(&target.minimum));
            }
        }
        if target.destination.mac() {
            cmd.args(["-Xlinker", "-no_adhoc_codesign"]);
        }
        swift_plugins(&mut cmd, true)?;
        if target.extension {
            cmd.args([
                "-Xswiftc",
                "-application-extension",
                "-Xcc",
                "-fapplication-extension",
            ]);
        }
        run(&mut cmd, &format!("SwiftPM / {}", target.name))?;
        let output = run(
            cmd.arg("--show-bin-path"),
            crate::tr!("Ricerca dei prodotti SwiftPM"),
        )?;
        let bin = local(work.path(), Path::new(output.trim()))?;
        let dir = if target.extension {
            app.join("PlugIns")
                .join(format!("{}.appex", target.product))
        } else {
            app.to_owned()
        };
        fs::create_dir_all(&dir)?;
        let executable = local(&bin, Path::new("XAppEntry"))?;
        fs::copy(executable, dir.join(&target.product))?;
        for entry in fs::read_dir(&bin)? {
            let item = entry?;
            let path = item.path();
            match project::suffix(&path) {
                "bundle" => compiler::copy_bundle(
                    &bin,
                    &local(&bin, &path)?,
                    &dir.join(item.file_name()),
                    false,
                )?,
                "framework" | "dylib" => {
                    let path = local(&bin, &path)?;
                    if packages::library(&path, target.destination)?.1 {
                        compiler::embed(&path, &dir, target.destination, Some(&target.minimum))?;
                    }
                }
                "resources" => bail!(crate::tr!(
                    "Dipendenza SwiftPM da incorporare non supportata: {}",
                    path.display()
                )),
                _ => {}
            }
        }
        let assets = assets::compile(target, work.path())?;
        resources::compile(target, &dir, sdk.as_ref().map(|d| d.root.as_path()))?;
        compiler::finish(
            target,
            &dir,
            assets.as_ref(),
            sdk.as_ref().map(|d| d.root.as_path()),
        )?;
    }
    Ok(())
}
