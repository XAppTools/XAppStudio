//! Build the shared product description and validate app extensions.
use super::*;

#[derive(Clone, Copy)]
pub(in crate::commands::build::xcode) struct TargetConfig<'a> {
    pub config: &'a str,
    pub args: &'a BuildArgs,
}

/// Normalize identifiers, privacy strings and entitlements for both project formats.
pub(in crate::commands::build::xcode) fn make_target(
    root: &Path,
    region: &str,
    name: String,
    product_type: &str,
    TargetConfig { config, args }: TargetConfig<'_>,
    mut settings: BTreeMap<String, String>,
    blockers: &mut Vec<String>,
) -> Result<Target> {
    let extension = product_type == EXT;
    let xpc_service = product_type == XPC;
    let static_library = product_type == STATIC;
    let dynamic_library = product_type == DYNAMIC;
    let resource_bundle = product_type == BUNDLE;
    let (destination, version) = args.destination()?;
    ensure!(
        !(dynamic_library || resource_bundle || xpc_service) || destination.mac(),
        "{name}: product type {product_type} requires macOS"
    );
    settings.insert("CURRENT_ARCH".into(), destination.arch().into());
    settings.insert("PLATFORM_NAME".into(), destination.sdk().into());
    if destination.mac() {
        settings
            .entry("ARCHS_STANDARD".into())
            .or_insert_with(|| "arm64 x86_64".into());
        settings
            .entry("ARCHS_STANDARD_64_BIT".into())
            .or_insert_with(|| "arm64 x86_64".into());
        let platform = resolve(&settings, "SUPPORTED_PLATFORMS", "macosx")?;
        ensure!(
            words(&platform)?.iter().any(|p| p == "macosx"),
            "{name}: SUPPORTED_PLATFORMS excludes macosx"
        );
        for key in ["ARCHS", "VALID_ARCHS"] {
            let architectures = resolve(&settings, key, "$(ARCHS_STANDARD)")?;
            ensure!(
                words(&architectures)?
                    .iter()
                    .any(|a| a == destination.arch()),
                "{name}: {key} excludes {}",
                destination.arch()
            );
        }
        let excluded = resolve(&settings, "EXCLUDED_ARCHS", "")?;
        ensure!(
            !words(&excluded)?.iter().any(|a| a == destination.arch()),
            "{name}: EXCLUDED_ARCHS excludes {}",
            destination.arch()
        );
    }
    settings.insert("ARCHS".into(), destination.arch().into());
    settings.insert("TARGET_NAME".into(), name.clone());
    settings.insert("CONFIGURATION".into(), config.to_owned());
    for k in ["SRCROOT", "PROJECT_DIR", "SOURCE_ROOT"] {
        settings.insert(k.into(), root.to_string_lossy().replace('\\', "/"));
    }
    let product = resolve(&settings, "PRODUCT_NAME", &name)?;
    file_name(&product)?;
    settings.insert("PRODUCT_NAME".into(), product.clone());
    settings.insert(
        "EXECUTABLE_NAME".into(),
        if dynamic_library {
            format!("lib{product}.dylib")
        } else {
            product.clone()
        },
    );
    let module = resolve(
        &settings,
        "PRODUCT_MODULE_NAME",
        &product.replace([' ', '-'], "_"),
    )?;
    file_name(&module)?;
    settings.insert("PRODUCT_MODULE_NAME".into(), module);
    settings.insert("DEVELOPMENT_LANGUAGE".into(), region.into());
    let minimum = match version {
        Some(v) => v.to_owned(),
        None => resolve(&settings, destination.deployment(), "")?,
    };
    crate::commands::build::sdk::version(&minimum).with_context(|| {
        crate::tr!("Specifica IPHONEOS_DEPLOYMENT_TARGET o --ios-version per {name}",)
    })?;
    if destination == Destination::ArmMac {
        ensure!(
            crate::commands::build::sdk::version(&minimum)?
                >= crate::commands::build::sdk::version("11.0")?,
            "{name}: ARM64 macOS requires deployment target 11.0 or later"
        );
    }
    settings.insert(destination.deployment().into(), minimum.clone());
    if destination.mac() {
        let selected = args.device_sdk_path();
        ensure!(
            settings.get("SDKROOT").is_none_or(|value| value.is_empty()
                || value.starts_with("macosx")
                || selected.as_ref().is_some_and(|sdk| Path::new(value) == sdk)),
            "{name}: SDKROOT does not select macOS"
        );
        let root = selected
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| destination.sdk().into());
        settings.insert("SDKROOT".into(), root);
    } else {
        ensure!(
            settings
                .get("SDKROOT")
                .is_none_or(|v| v.starts_with("iphoneos") || v.starts_with(destination.sdk())),
            crate::tr!("{name} non è un target iPhoneOS",)
        );
    }
    let (bundle_id, info, entitlements) = if static_library || dynamic_library {
        (String::new(), Dictionary::new(), Dictionary::new())
    } else {
        let bundle_id = resolve(&settings, "PRODUCT_BUNDLE_IDENTIFIER", "")?;
        ensure!(
            !bundle_id.is_empty()
                && bundle_id
                    .split('.')
                    .all(|c| !c.is_empty()
                        && c.bytes().all(|x| x.is_ascii_alphanumeric() || x == b'-')),
            crate::tr!("PRODUCT_BUNDLE_IDENTIFIER non valido per {name}",)
        );
        let load = |key: &str| -> Result<Dictionary> {
            let path = resolve(&settings, key, "")?;
            if path.is_empty() {
                return Ok(Dictionary::new());
            }
            let input = local(root, Path::new(&path))?;
            let mut value =
                Value::from_file(input).with_context(|| crate::tr!("Errore in {path}",))?;
            expand_values(&mut value, &settings)?;
            value
                .into_dictionary()
                .context(crate::tr!("Dizionario plist atteso"))
        };
        let mut info = load("INFOPLIST_FILE")?;
        ensure!(
            !info.is_empty()
                || settings
                    .get("GENERATE_INFOPLIST_FILE")
                    .is_some_and(|s| s == "YES"),
            crate::tr!("Specifica INFOPLIST_FILE o GENERATE_INFOPLIST_FILE per {name}",)
        );
        let entitlements = load("CODE_SIGN_ENTITLEMENTS")?;
        let rights = crate::commands::entitlements::Rights::read_for_platform(
            &entitlements,
            destination.mac(),
        )?;
        if !rights.health
            && (rights
                .additional
                .contains_key("com.apple.developer.healthkit.background-delivery")
                || rights
                    .additional
                    .contains_key("com.apple.developer.healthkit.access"))
        {
            blockers.push(crate::tr!(
                "{name}: abilita HealthKit per le opzioni di accesso richieste",
            ));
        }
        for (key, value) in &settings {
            if let Some(key) = key.strip_prefix("INFOPLIST_KEY_") {
                if key.contains('[') {
                    blockers.push(crate::tr!("{name}: impostazione condizionale {key}",));
                    continue;
                }
                let value = expand(value, &settings)?;
                if matches!(
                    key,
                    "UILaunchScreen_Generation" | "UIApplicationSceneManifest_Generation"
                ) {
                    if destination.mac() {
                        continue;
                    }
                    if key == "UILaunchScreen_Generation"
                        && (info.contains_key("UILaunchStoryboardName")
                            || settings.contains_key("INFOPLIST_KEY_UILaunchStoryboardName"))
                    {
                        continue;
                    }
                    if value == "YES" {
                        let mut generated = Dictionary::new();
                        if key == "UIApplicationSceneManifest_Generation" {
                            generated
                                .insert("UIApplicationSupportsMultipleScenes".into(), false.into());
                        }
                        let base = key.trim_end_matches("_Generation");
                        if !info.contains_key(base) {
                            info.insert(base.into(), generated.into());
                        }
                    }
                    continue;
                }
                let typed = match value.as_str() {
                    "YES" => true.into(),
                    "NO" => false.into(),
                    _ if key.starts_with("UISupportedInterfaceOrientations") => {
                        Value::Array(value.split_whitespace().map(Value::from).collect())
                    }
                    _ => value.into(),
                };
                info.insert(key.into(), typed);
            }
        }
        for (k, v) in [
            ("CFBundleIdentifier", bundle_id.as_str()),
            ("CFBundleExecutable", product.as_str()),
            (
                "CFBundlePackageType",
                if extension || xpc_service {
                    "XPC!"
                } else if product_type == FRAMEWORK {
                    "FMWK"
                } else if resource_bundle {
                    "BNDL"
                } else {
                    "APPL"
                },
            ),
            (
                if destination.mac() {
                    "LSMinimumSystemVersion"
                } else {
                    "MinimumOSVersion"
                },
                minimum.as_str(),
            ),
            ("CFBundleInfoDictionaryVersion", "6.0"),
        ] {
            info.insert(k.into(), v.into());
        }
        if !info.contains_key("CFBundleName") {
            info.insert("CFBundleName".into(), product.clone().into());
        }
        for (k, setting, default) in [
            ("CFBundleVersion", "CURRENT_PROJECT_VERSION", "1"),
            ("CFBundleShortVersionString", "MARKETING_VERSION", "1.0"),
        ] {
            if !info.contains_key(k) {
                info.insert(k.into(), resolve(&settings, setting, default)?.into());
            }
        }
        info.insert(
            "CFBundleSupportedPlatforms".into(),
            Value::Array(vec![Value::from(if destination.mac() {
                "MacOSX"
            } else if destination.simulator() {
                "iPhoneSimulator"
            } else {
                "iPhoneOS"
            })]),
        );
        if !destination.mac() {
            let mut families = Vec::new();
            for v in resolve(&settings, "TARGETED_DEVICE_FAMILY", "1")?.split(',') {
                let n = v.trim().parse::<u64>()?;
                ensure!(
                    matches!(n, 1 | 2),
                    crate::tr!("Famiglia di dispositivi non supportata")
                );
                families.push(Value::Integer(n.into()));
            }
            info.insert("UIDeviceFamily".into(), Value::Array(families));
        }
        if extension {
            ensure!(
                info.get("NSExtension")
                    .and_then(Value::as_dictionary)
                    .and_then(|d| d.get("NSExtensionPointIdentifier"))
                    .and_then(Value::as_string)
                    .is_some_and(|s| !s.is_empty()),
                crate::tr!("NSExtensionPointIdentifier mancante in {name}",)
            );
        }
        if entitlements
            .get("com.apple.developer.healthkit")
            .and_then(Value::as_boolean)
            == Some(true)
            && ![
                "NSHealthShareUsageDescription",
                "NSHealthUpdateUsageDescription",
            ]
            .iter()
            .any(|k| {
                info.get(k)
                    .and_then(Value::as_string)
                    .is_some_and(|v| !v.trim().is_empty())
            })
        {
            blockers.push(crate::tr!(
                "{name}: HealthKit senza descrizione di lettura o scrittura in Info.plist",
            ));
        }
        if destination.mac() {
            info.remove("UIDeviceFamily");
            info.remove("MinimumOSVersion");
        }
        if resource_bundle {
            ensure!(
                entitlements.is_empty(),
                "{name}: resource-only bundles cannot request executable entitlements"
            );
            info.remove("CFBundleExecutable");
        }
        (bundle_id, info, entitlements)
    };
    Ok(Target {
        static_library,
        dynamic_framework: product_type == FRAMEWORK,
        dynamic_library,
        resource_bundle,
        embedded_targets: BTreeSet::new(),
        destination,
        scripts: vec![],
        external: BTreeMap::new(),
        linked_targets: BTreeSet::new(),
        packages: BTreeSet::new(),
        dependencies: BTreeSet::new(),
        name,
        product,
        bundle_id,
        minimum,
        extension,
        xpc_service,
        embedded_location: extension.then_some(EmbeddedLocation::Extension),
        embedded_parent: None,
        settings,
        info,
        entitlements,
        sources: BTreeSet::new(),
        resources: BTreeSet::new(),
        icon: None,
        file_flags: BTreeMap::new(),
        flags: BTreeMap::new(),
        headers: BTreeMap::new(),
        framework_files: BTreeMap::new(),
        libraries: BTreeSet::new(),
        frameworks: BTreeSet::new(),
        include_dirs: Vec::new(),
        framework_dirs: Vec::new(),
        library_dirs: Vec::new(),
        embedded_frameworks: BTreeSet::new(),
    })
}
pub(in crate::commands::build::xcode) fn validate_extensions(
    app: &Target,
    extensions: &[Target],
) -> Result<()> {
    let mut identifiers = BTreeSet::new();
    let mut products = BTreeSet::new();
    for ext in extensions {
        ensure!(
            ext.bundle_id.starts_with(&format!("{}.", app.bundle_id))
                && identifiers.insert(ext.bundle_id.clone())
                && products.insert(ext.product.to_lowercase()),
            crate::tr!(
                "Identificatore o prodotto dell’estensione non valido: {}",
                ext.bundle_id
            )
        );
        for k in ["CFBundleShortVersionString", "CFBundleVersion"] {
            ensure!(
                app.info.get(k) == ext.info.get(k),
                crate::tr!("Versioni diverse tra app ed estensione per {k}",)
            );
        }
    }
    Ok(())
}
