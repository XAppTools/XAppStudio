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
    let static_library = product_type == STATIC;
    settings.insert("TARGET_NAME".into(), name.clone());
    settings.insert("CONFIGURATION".into(), config.to_owned());
    for k in ["SRCROOT", "PROJECT_DIR", "SOURCE_ROOT"] {
        settings.insert(k.into(), root.to_string_lossy().replace('\\', "/"));
    }
    let product = resolve(&settings, "PRODUCT_NAME", &name)?;
    file_name(&product)?;
    settings.insert("PRODUCT_NAME".into(), product.clone());
    settings.insert("EXECUTABLE_NAME".into(), product.clone());
    settings.insert(
        "PRODUCT_MODULE_NAME".into(),
        product.replace([' ', '-'], "_"),
    );
    settings.insert("DEVELOPMENT_LANGUAGE".into(), region.into());
    let minimum = match &args.ios_version {
        Some(v) => v.clone(),
        None => resolve(&settings, "IPHONEOS_DEPLOYMENT_TARGET", "")?,
    };
    crate::commands::build::sdk::version(&minimum).with_context(|| {
        crate::tr!("Specifica IPHONEOS_DEPLOYMENT_TARGET o --ios-version per {name}",)
    })?;
    settings.insert("IPHONEOS_DEPLOYMENT_TARGET".into(), minimum.clone());
    ensure!(
        settings
            .get("SDKROOT")
            .is_none_or(|v| v.starts_with("iphoneos")),
        crate::tr!("{name} non è un target iPhoneOS",)
    );
    let (bundle_id, info, entitlements) = if static_library {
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
        let rights = crate::commands::entitlements::Rights::read(&entitlements)?;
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
                if extension {
                    "XPC!"
                } else if product_type == FRAMEWORK {
                    "FMWK"
                } else {
                    "APPL"
                },
            ),
            ("MinimumOSVersion", minimum.as_str()),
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
            Value::Array(vec!["iPhoneOS".into()]),
        );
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
        (bundle_id, info, entitlements)
    };
    Ok(Target {
        static_library,
        dynamic_framework: product_type == FRAMEWORK,
        embedded_targets: BTreeSet::new(),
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
        settings,
        info,
        entitlements,
        sources: BTreeSet::new(),
        resources: BTreeSet::new(),
        icon: None,
        file_flags: BTreeMap::new(),
        flags: BTreeMap::new(),
        headers: BTreeMap::new(),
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
