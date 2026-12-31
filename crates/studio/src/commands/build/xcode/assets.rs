//! Compile all catalogs for one target together. Only staged results enter the bundle.
use super::{
    super::{run, tools},
    project::{resolve, suffix},
    *,
};
use std::process::Command;

pub(super) fn is_catalog(path: &Path) -> bool {
    matches!(suffix(path), "xcassets" | "icon" | "xcstickers" | "iconset")
}

pub(super) struct Compiled {
    directory: PathBuf,
    additions: Dictionary,
    pub swift: Option<PathBuf>,
}

impl Compiled {
    pub fn install(&self, dir: &Path, info: &mut Dictionary) -> Result<()> {
        for (key, value) in &self.additions {
            if key == "CFBundleLocalizations" {
                let mut languages = Vec::new();
                for list in info.get(key).into_iter().chain([value]) {
                    for language in list.as_array().with_context(|| {
                        crate::tr!("Chiave inattesa nel plist delle risorse: {key}",)
                    })? {
                        ensure!(
                            language.as_string().is_some(),
                            crate::tr!("Chiave inattesa nel plist delle risorse: {key}",)
                        );
                        if !languages.contains(language) {
                            languages.push(language.clone());
                        }
                    }
                }
                info.insert(key.clone(), Value::Array(languages));
                continue;
            }
            ensure!(
                matches!(
                    key.as_str(),
                    "CFBundleIcons"
                        | "CFBundleIcons~ipad"
                        | "CFBundleIconName"
                        | "CFBundleIconFiles"
                        | "CFBundleIconFile"
                        | "IMStickerPackPath"
                        | "LSApplicationIsStickerProvider"
                        | "MSMessagesExtensionStoreIconName"
                        | "UILaunchImages"
                        | "UILaunchImages~ipad"
                        | "NSAccentColorName"
                        | "NSWidgetBackgroundColorName"
                ),
                crate::tr!("Chiave inattesa nel plist delle risorse: {key}",)
            );
            info.insert(key.clone(), value.clone());
        }
        for entry in fs::read_dir(&self.directory)? {
            let file = entry?;
            let to = dir.join(file.file_name());
            if file.file_type()?.is_dir() {
                let source = local(&self.directory, &file.path())?;
                ensure!(
                    source.symlink_metadata()?.is_dir() && !to.exists(),
                    crate::tr!("Output xactool non valido o duplicato: {}", to.display())
                );
                for entry in fs::read_dir(&source)? {
                    let child = entry?;
                    let path = child.path();
                    let valid = if file.file_name() == "OnDemandResources" {
                        if !child.file_type()?.is_dir() || suffix(&path) != "assetpack" {
                            false
                        } else {
                            let pack = local(&source, &path)?;
                            let mut count = 0;
                            for member in fs::read_dir(pack)? {
                                let member = member?;
                                ensure!(
                                    member.file_type()?.is_file()
                                        && (member.file_name() == "Info.plist"
                                            || member.file_name() == "Assets.car"),
                                    crate::tr!(
                                        "Output xactool non valido o duplicato: {}",
                                        member.path().display()
                                    )
                                );
                                count += 1;
                            }
                            count == 2
                        }
                    } else if suffix(&to) == "stickerpack"
                        && child.file_type()?.is_dir()
                        && suffix(&path) == "lproj"
                    {
                        let directory = local(&source, &path)?;
                        let expected = source.with_extension("strings");
                        let mut files = fs::read_dir(directory)?;
                        if let Some(item) = files.next().transpose()? {
                            item.file_type()?.is_file()
                                && Some(item.file_name().as_os_str()) == expected.file_name()
                                && files.next().transpose()?.is_none()
                        } else {
                            false
                        }
                    } else {
                        child.file_type()?.is_file()
                            && match suffix(&to) {
                                "atlasc" => matches!(suffix(&path), "png" | "plist"),
                                "stickerpack" => {
                                    child.file_name() == "Info.plist"
                                        || matches!(
                                            suffix(&path).to_ascii_lowercase().as_str(),
                                            "png" | "apng" | "jpg" | "jpeg" | "gif"
                                        )
                                }
                                _ => false,
                            }
                    };
                    ensure!(
                        valid,
                        crate::tr!("Output xactool non valido o duplicato: {}", path.display())
                    );
                }
                ensure!(
                    file.file_name() == "OnDemandResources"
                        || matches!(suffix(&to), "atlasc" | "stickerpack"),
                    crate::tr!("Output xactool non valido o duplicato: {}", to.display())
                );
                compiler::copy_bundle(&self.directory, &source, &to, false)?;
                continue;
            }
            ensure!(
                file.file_type()?.is_file()
                    && !to.exists()
                    && (matches!(
                        file.file_name().to_str(),
                        Some("Assets.car" | "OnDemandResources.plist" | "AssetPackManifest.plist")
                    ) || matches!(suffix(&to), "png" | "icns")),
                crate::tr!("Output xactool non valido o duplicato: {}", to.display())
            );
            fs::copy(file.path(), to)?;
        }
        Ok(())
    }
}

fn command(target: &Target) -> Result<Command> {
    let mut cmd = Command::new(tools::assets()?);
    cmd.args([
        "--platform",
        target.destination.sdk(),
        "--minimum-deployment-target",
        &target.minimum,
        "--output-format",
        "human-readable-text",
    ]);
    if target.destination.mac() {
        cmd.args(["--target-device", "mac"]);
    } else if let Some(families) = target.info.get("UIDeviceFamily").and_then(Value::as_array) {
        for family in families {
            cmd.args([
                "--target-device",
                if family.as_unsigned_integer() == Some(2) {
                    "ipad"
                } else {
                    "iphone"
                },
            ]);
        }
    }
    if resolve(&target.settings, "ENABLE_ONLY_ACTIVE_RESOURCES", "NO")? == "YES"
        && resolve(&target.settings, "BUILD_ACTIVE_RESOURCES_ONLY", "NO")? == "YES"
    {
        let selection = |key: &str, fallback: &str| {
            resolve(
                &target.settings,
                key,
                target
                    .settings
                    .get(fallback)
                    .map(String::as_str)
                    .unwrap_or_default(),
            )
        };
        let configuration = selection(
            "ASSETCATALOG_FILTER_FOR_THINNING_DEVICE_CONFIGURATION",
            "TARGET_THINNING_DEVICE_CONFIGURATION",
        )?;
        if !configuration.is_empty() {
            cmd.arg("--filter-for-thinning-device-configuration")
                .arg(configuration);
        } else {
            let model = selection(
                "ASSETCATALOG_FILTER_FOR_DEVICE_MODEL",
                "TARGET_DEVICE_MODEL",
            )?;
            if !model.is_empty() {
                cmd.arg("--filter-for-device-model").arg(model);
            }
        }
        let version = selection(
            "ASSETCATALOG_FILTER_FOR_DEVICE_OS_VERSION",
            "TARGET_DEVICE_OS_VERSION",
        )?;
        if !version.is_empty() {
            cmd.arg("--filter-for-device-os-version").arg(version);
        }
    }
    for language in project::words(&resolve(
        &target.settings,
        "ASSETCATALOG_COMPILER_INCLUDED_LANGUAGES",
        "",
    )?)? {
        cmd.args(["--include-language", &language]);
    }
    Ok(cmd)
}

pub(super) fn icon_catalog(icon: &Path, generated: &Path, destination: Destination) -> Result<()> {
    let set = generated.join("AppIcon.appiconset");
    fs::create_dir_all(&set)?;
    fs::copy(icon, set.join("icon.png"))?;
    fs::write(
        generated.join("Contents.json"),
        r#"{"info":{"version":1,"author":"xcode"}}"#,
    )?;
    fs::write(
        set.join("Contents.json"),
        serde_json::to_vec(
            &serde_json::json!({"images":[{"filename":"icon.png","idiom":"universal","platform":destination.family(),"size":"1024x1024"}],"info":{"version":1,"author":"xcode"}}),
        )?,
    )?;
    Ok(())
}
pub(super) fn compile(target: &Target, work: &Path) -> Result<Option<Compiled>> {
    let mut catalogs: Vec<_> = target.resources.iter().filter(|p| is_catalog(p)).collect();
    let generated = work.join("Icons.xcassets");
    if let Some(icon) = &target.icon {
        icon_catalog(icon, &generated, target.destination)?;
        catalogs.push(&generated);
    }
    if catalogs.is_empty() {
        return Ok(None);
    }
    let directory = work.join("catalogs");
    fs::create_dir(&directory)?;
    let plist = work.join("Assets.plist");
    let mut cmd = command(target)?;
    cmd.arg("--compile")
        .arg(&directory)
        .arg("--output-partial-info-plist")
        .arg(&plist);
    if resolve(&target.settings, "ENABLE_INCREMENTAL_DISTILL", "NO")? == "YES" {
        cmd.args([
            "--enable-incremental-distill",
            "YES",
            "--target-name",
            &target.name,
        ]);
    }
    let optimization = resolve(&target.settings, "ASSETCATALOG_COMPILER_OPTIMIZATION", "")?;
    if !optimization.is_empty() {
        cmd.arg("--optimization").arg(optimization);
    }
    if resolve(&target.settings, "ENABLE_ON_DEMAND_RESOURCES", "NO")? == "YES" {
        cmd.args([
            "--enable-on-demand-resources",
            "YES",
            "--bundle-identifier",
            &target.bundle_id,
        ]);
        for key in [
            "ON_DEMAND_RESOURCES_INITIAL_INSTALL_TAGS",
            "ON_DEMAND_RESOURCES_PREFETCH_ORDER",
            "ASSET_PACK_MANIFEST_URL_PREFIX",
        ] {
            cmd.env(key, resolve(&target.settings, key, "")?);
        }
    }
    if resolve(
        &target.settings,
        "ASSETCATALOG_COMPILER_INCLUDE_INFOPLIST_LOCALIZATIONS",
        "YES",
    )? == "NO"
    {
        cmd.args(["--include-partial-info-plist-localizations", "NO"]);
    }
    if catalogs.iter().any(|p| suffix(p) == "xcstickers") {
        if let Some(raw) = target
            .settings
            .get("ASSETCATALOG_COMPILER_STICKER_PACK_STRINGS")
        {
            for entry in project::words(raw)? {
                let expanded = project::expand(&entry, &target.settings)?;
                let mut fields = expanded.splitn(3, ':');
                let (Some(pack), Some(language), Some(source)) =
                    (fields.next(), fields.next(), fields.next())
                else {
                    bail!("ASSETCATALOG_COMPILER_STICKER_PACK_STRINGS: PACK:LANGUAGE:PATH");
                };
                let root = Path::new(
                    target
                        .settings
                        .get("SRCROOT")
                        .context("ASSETCATALOG_COMPILER_STICKER_PACK_STRINGS: SRCROOT")?,
                );
                let source = local(root, Path::new(source))?;
                cmd.arg("--sticker-pack-strings-file")
                    .arg(format!("{pack}:{language}:{}", source.display()));
            }
        }
        let role = resolve(
            &target.settings,
            "ASSETCATALOG_COMPILER_TARGET_STICKERS_ICON_ROLE",
            if target.extension {
                "extension"
            } else {
                "host-app"
            },
        )?;
        let prefix = resolve(
            &target.settings,
            "ASSETCATALOG_COMPILER_STICKER_PACK_IDENTIFIER_PREFIX",
            &target.bundle_id,
        )?;
        cmd.args([
            "--stickers-icon-role",
            &role,
            "--sticker-pack-identifier-prefix",
            &prefix,
        ]);
        if resolve(
            &target.settings,
            "ASSETCATALOG_COMPILER_INCLUDE_STICKER_CONTENT",
            if target.extension { "YES" } else { "NO" },
        )? == "YES"
        {
            cmd.arg("--include-sticker-content");
        }
    }
    if resolve(
        &target.settings,
        "ASSETCATALOG_COMPILER_INCLUDE_ALL_APPICON_ASSETS",
        "NO",
    )? == "YES"
    {
        cmd.arg("--include-all-app-icons");
    }
    for icon in project::words(&resolve(
        &target.settings,
        "ASSETCATALOG_COMPILER_ALTERNATE_APPICON_NAMES",
        "",
    )?)? {
        file_name(&icon)?;
        cmd.arg("--alternate-app-icon").arg(icon);
    }
    for (setting, option) in [
        ("ASSETCATALOG_COMPILER_APPICON_NAME", "--app-icon"),
        ("ASSETCATALOG_COMPILER_LAUNCHIMAGE_NAME", "--launch-image"),
        (
            "ASSETCATALOG_COMPILER_GLOBAL_ACCENT_COLOR_NAME",
            "--accent-color",
        ),
        (
            "ASSETCATALOG_COMPILER_WIDGET_BACKGROUND_COLOR_NAME",
            "--widget-background-color",
        ),
    ] {
        let name = resolve(&target.settings, setting, "")?;
        if !name.is_empty() {
            file_name(&name)?;
            cmd.arg(option).arg(name);
        }
    }
    run(
        cmd.args(&catalogs),
        crate::tr!("Compilazione .xcassets. Installa xactool o imposta XAPP_ACTOOL"),
    )?;
    match fs::read(directory.join("Assets.car")) {
        Ok(file) => ensure!(
            file.starts_with(b"BOMStore"),
            crate::tr!("Assets.car non valido")
        ),
        // Apple actool succeeds without a CAR for an empty desktop catalog
        // or a catalog containing only an unparented mipmap set.
        Err(error) if target.destination.mac() && error.kind() == std::io::ErrorKind::NotFound => {
            ()
        }
        Err(error) => return Err(error.into()),
    }
    let additions = Value::from_file(plist)?
        .into_dictionary()
        .context(crate::tr!("Info.plist delle risorse non valido"))?;
    let mut swift = None;
    if resolve(
        &target.settings,
        "ASSETCATALOG_COMPILER_GENERATE_ASSET_SYMBOLS",
        "YES",
    )? != "NO"
    {
        let mut cmd = command(target)?;
        cmd.args([
            "--bundle-identifier",
            &target.bundle_id,
            "--generate-objc-asset-symbols",
        ])
        .arg(work.join("GeneratedAssetSymbols.h"));
        if target.swift() {
            if resolve(
                &target.settings,
                "ASSETCATALOG_COMPILER_GENERATE_SWIFT_ASSET_SYMBOL_EXTENSIONS",
                "YES",
            )? == "NO"
            {
                cmd.args(["--generate-swift-asset-symbol-extensions", "NO"]);
            }
            let source = work.join("GeneratedAssetSymbols.swift");
            cmd.arg("--generate-swift-asset-symbols").arg(&source);
            swift = Some(source);
        }
        run(
            cmd.args(catalogs),
            crate::tr!("Generazione dei simboli delle risorse"),
        )?;
    }
    Ok(Some(Compiled {
        directory,
        additions,
        swift,
    }))
}
