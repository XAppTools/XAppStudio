//! Resolve build phases, file membership and embedded products for a target.
use super::*;

use super::flags::{add_flags, flags};

impl Project {
    pub(super) fn target(
        &self,
        id: &str,
        build: TargetConfig<'_>,
        blockers: &mut Vec<String>,
    ) -> Result<(Target, BTreeMap<String, EmbeddedLocation>)> {
        let TargetConfig { config, args } = build;
        let target = self.obj(id)?;
        let name = scalar(target, "name")?;
        let product_type = scalar(target, "productType")?;
        let (destination, _) = args.destination()?;
        let belongs = |item: &Dictionary| platform_member(item, destination.family());
        let mut settings = BTreeMap::from([
            ("CONFIGURATION".into(), config.to_owned()),
            ("TARGET_NAME".into(), name.clone()),
            ("PROJECT_NAME".into(), self.name.clone()),
            ("CURRENT_ARCH".into(), destination.arch().into()),
            ("PLATFORM_NAME".into(), destination.sdk().into()),
            (
                "EFFECTIVE_PLATFORM_NAME".into(),
                if destination.mac() {
                    String::new()
                } else {
                    format!("-{}", destination.sdk())
                },
            ),
            ("SDK_NAME".into(), config::sdk_name(args)?),
        ]);
        if destination.mac() {
            settings.insert("ARCHS_STANDARD".into(), "arm64 x86_64".into());
            settings.insert("ARCHS_STANDARD_64_BIT".into(), "arm64 x86_64".into());
            settings.insert("ARCHS".into(), "$(ARCHS_STANDARD)".into());
        }
        for key in ["SRCROOT", "PROJECT_DIR", "SOURCE_ROOT"] {
            settings.insert(key.into(), self.root.to_string_lossy().replace('\\', "/"));
        }

        self.settings(self.obj(&self.main)?, config, &mut settings)?;
        self.settings(target, config, &mut settings)?;
        let region = self
            .obj(&self.main)?
            .get("developmentRegion")
            .and_then(Value::as_string)
            .unwrap_or("en");
        if !array(target, "buildRules")?.is_empty() {
            blockers.push(crate::tr!("{name}: regole di build personalizzate",));
        }
        let mut out = make_target(
            &self.root,
            region,
            name,
            &product_type,
            build,
            settings,
            blockers,
        )?;
        out.settings.insert(
            "PROJECT_FILE_PATH".into(),
            self.bundle.to_string_lossy().into_owned(),
        );
        if out.dynamic() && resolve(&out.settings, "MACH_O_TYPE", "mh_dylib")? != "mh_dylib" {
            blockers.push(crate::tr!("{}: framework non dinamico", out.name));
        }
        flags(&self.root, &mut out, blockers)?;
        let mut embedded = BTreeMap::new();
        // An explicitly filtered link must take precedence over the target's unfiltered list.
        let mut declared: BTreeSet<_> = array(target, "packageProductDependencies")?
            .into_iter()
            .collect();
        let mut linked = BTreeSet::new();
        let phases = array(target, "buildPhases")?;
        let mut started = false;
        for phase in &phases {
            let phase = self.obj(phase)?;
            let kind = scalar(phase, "isa")?;
            if kind == "PBXShellScriptBuildPhase" {
                let body = phase
                    .get("shellScript")
                    .and_then(Value::as_string)
                    .unwrap_or_default();
                let shell = phase
                    .get("shellPath")
                    .and_then(Value::as_string)
                    .unwrap_or("/bin/sh");
                if !matches!(shell, "/bin/sh" | "sh")
                    || body.trim().is_empty()
                    || out.static_library
                    || out.dynamic_library
                    || phase
                        .get("dependencyFile")
                        .and_then(Value::as_string)
                        .is_some_and(|s| !s.is_empty())
                    || phase
                        .get("runOnlyForDeploymentPostprocessing")
                        .and_then(Value::as_string)
                        == Some("1")
                {
                    blockers.push(crate::tr!("{}: PBXShellScriptBuildPhase non compatibile. Usa sh senza file di dipendenze e con ambito always, solo per app, estensioni e framework",out.name));
                } else {
                    if let Err(e) = resources::tool("XAPP_BUILD_SHELL", destination) {
                        blockers.push(crate::tr!(
                            "{}: PBXShellScriptBuildPhase disabilitata. {e}",
                            out.name
                        ));
                    }
                    let paths = |key| -> Result<Vec<String>> {
                        Ok(array(phase, key)?.into_iter().map(str::to_owned).collect())
                    };
                    out.scripts.push(Script {
                        inputs: paths("inputPaths")?,
                        outputs: paths("outputPaths")?,
                        input_lists: paths("inputFileListPaths")?,
                        output_lists: paths("outputFileListPaths")?,
                        name: phase
                            .get("name")
                            .and_then(Value::as_string)
                            .unwrap_or("Run Script")
                            .into(),
                        body: body.into(),
                        after: started,
                    });
                }
                continue;
            }
            if out.scripts.last().is_some_and(|s| s.after) {
                blockers.push(crate::tr!(
                    "{}: sposta lo script prima o dopo tutte le altre fasi",
                    out.name
                ));
            }
            started = true;
            if !matches!(
                kind.as_str(),
                "PBXSourcesBuildPhase"
                    | "PBXResourcesBuildPhase"
                    | "PBXFrameworksBuildPhase"
                    | "PBXCopyFilesBuildPhase"
                    | "PBXHeadersBuildPhase"
            ) {
                blockers.push(crate::tr!("{}: fase {kind} non eseguita", out.name));
                continue;
            }
            if kind == "PBXHeadersBuildPhase" {
                if out.destination.mac() && out.dynamic_framework {
                    for file in array(phase, "files")? {
                        let buildfile = self.obj(file)?;
                        if !belongs(buildfile)? {
                            continue;
                        }
                        let attributes = buildfile
                            .get("settings")
                            .and_then(Value::as_dictionary)
                            .map(|d| array(d, "ATTRIBUTES"))
                            .transpose()?
                            .unwrap_or_default();
                        let folder = if attributes.contains(&"Public") {
                            "Headers"
                        } else if attributes.contains(&"Private") {
                            "PrivateHeaders"
                        } else {
                            continue;
                        };
                        let source = self.path(&scalar(buildfile, "fileRef")?)?;
                        ensure!(
                            source.is_file(),
                            "Framework header must be a file: {}",
                            source.display()
                        );
                        let name = source
                            .file_name()
                            .and_then(|name| name.to_str())
                            .context("Invalid framework header name")?;
                        file_name(name)?;
                        ensure!(
                            out.framework_files
                                .insert(Path::new(folder).join(name), source.clone())
                                .is_none(),
                            "Duplicate framework header {}",
                            source.display()
                        );
                    }
                }
                continue;
            }
            for f in array(phase, "files")? {
                let buildfile = self.obj(f)?;
                if let Some(product) = buildfile.get("productRef").and_then(Value::as_string) {
                    declared.remove(product);
                    if belongs(buildfile)? {
                        if kind == "PBXFrameworksBuildPhase" {
                            linked.insert(product);
                        } else {
                            blockers.push(crate::tr!(
                                "{}: prodotto SwiftPM nella fase {kind}",
                                out.name
                            ));
                        }
                    }
                    continue;
                }
                if !belongs(buildfile)? {
                    continue;
                }
                let Some(reference) = buildfile.get("fileRef").and_then(Value::as_string) else {
                    blockers.push(crate::tr!("{}: dipendenza esterna {f}", out.name));
                    continue;
                };
                let obj = self.obj(reference)?;
                match kind.as_str() {
                    "PBXSourcesBuildPhase" => {
                        let source = self.path(reference)?;
                        if let Some(args) = buildfile
                            .get("settings")
                            .and_then(Value::as_dictionary)
                            .and_then(|d| d.get("COMPILER_FLAGS"))
                            .and_then(Value::as_string)
                        {
                            add_flags(&mut out, &source, args, blockers)?;
                        }
                        out.sources.insert(source);
                    }
                    "PBXResourcesBuildPhase" => {
                        if destination.mac()
                            && obj.get("sourceTree").and_then(Value::as_string)
                                == Some("BUILT_PRODUCTS_DIR")
                        {
                            let mut resource = None;
                            for id in self.targets()? {
                                let child = self.obj(id)?;
                                if child.get("productReference").and_then(Value::as_string)
                                    == Some(reference)
                                    && child.get("productType").and_then(Value::as_string)
                                        == Some(BUNDLE)
                                {
                                    resource = Some(scalar(child, "name")?);
                                }
                            }
                            if let Some(name) = resource {
                                ensure!(
                                    !out.static_library && !out.dynamic() && !out.resource_bundle,
                                    "Embed resource bundles in the main app target"
                                );
                                out.dependencies.insert(name.clone());
                                out.embedded_targets.insert(name);
                                continue;
                            }
                        }
                        if obj.get("isa").and_then(Value::as_string) == Some("PBXVariantGroup") {
                            for child in array(obj, "children")? {
                                out.resources.insert(self.path(child)?);
                            }
                        } else {
                            out.resources.insert(self.path(reference)?);
                        }
                    }
                    "PBXFrameworksBuildPhase" => {
                        let weak = buildfile
                            .get("settings")
                            .and_then(Value::as_dictionary)
                            .map(|d| array(d, "ATTRIBUTES"))
                            .transpose()?
                            .is_some_and(|attributes| attributes.contains(&"Weak"));
                        if let Some(proxy) = obj.get("remoteRef").and_then(Value::as_string) {
                            let name = self.proxy(proxy, true, &mut out)?;
                            out.linked_targets.insert(name);
                            continue;
                        }
                        let mut local_lib = None;
                        for other in self.targets()? {
                            let child = self.obj(other)?;
                            if child.get("productReference").and_then(Value::as_string)
                                == Some(reference)
                                && matches!(
                                    child.get("productType").and_then(Value::as_string),
                                    Some(STATIC | FRAMEWORK | DYNAMIC)
                                )
                            {
                                local_lib = Some(scalar(child, "name")?);
                                break;
                            }
                        }
                        if let Some(name) = local_lib {
                            out.dependencies.insert(name.clone());
                            out.linked_targets.insert(name);
                            continue;
                        }
                        let path = scalar(obj, "path")?;
                        if obj.get("sourceTree").and_then(Value::as_string) == Some("SDKROOT")
                            && path.ends_with(".framework")
                        {
                            let framework = Path::new(&path)
                                .file_stem()
                                .and_then(|p| p.to_str())
                                .context(crate::tr!("Nome framework non valido"))?;
                            file_name(framework)?;
                            if weak {
                                out.flags
                                    .entry("OTHER_LDFLAGS".into())
                                    .or_default()
                                    .extend(["-weak_framework".into(), framework.into()]);
                            } else {
                                out.frameworks.insert(framework.into());
                            }
                        } else if path.ends_with(".xcframework")
                            || path.ends_with(".framework")
                            || path.ends_with(".dylib")
                        {
                            framework::select(&self.path(reference)?, &mut out, false)?;
                        } else if path.ends_with(".a") || path.ends_with(".tbd") {
                            if obj.get("sourceTree").and_then(Value::as_string) == Some("SDKROOT") {
                                out.libraries.insert(PathBuf::from(&path));
                            } else {
                                let library = self.path(reference)?;
                                if destination.mac() && path.ends_with(".a") {
                                    crate::commands::build::verify_archive(&library, destination)?;
                                }
                                out.libraries.insert(library);
                            }
                        } else {
                            blockers
                                .push(crate::tr!("{}: framework non supportato {path}", out.name));
                        }
                    }
                    "PBXCopyFilesBuildPhase" => {
                        let destination = phase
                            .get("dstSubfolderSpec")
                            .and_then(Value::as_string)
                            .unwrap_or("");
                        let destination_path = phase
                            .get("dstPath")
                            .and_then(Value::as_string)
                            .unwrap_or_default();
                        let custom_path = !destination_path.is_empty();
                        if out.destination.mac() {
                            let location = match (destination, destination_path) {
                                ("16", "$(CONTENTS_FOLDER_PATH)/XPCServices")
                                | ("1", "Contents/XPCServices") => Some(EmbeddedLocation::Xpc),
                                ("1", "Contents/Library/LoginItems") => {
                                    Some(EmbeddedLocation::LoginItem)
                                }
                                ("1", "Contents/Helpers") => Some(EmbeddedLocation::HelperApp),
                                _ => None,
                            };
                            if let Some(location) = location {
                                ensure!(
                                    !out.extension
                                        && !out.xpc_service
                                        && !out.dynamic()
                                        && !out.static_library
                                        && !out.resource_bundle,
                                    "Embed XPC services and helper apps in the main application target"
                                );
                                let product = if location == EmbeddedLocation::Xpc {
                                    XPC
                                } else {
                                    APP
                                };
                                let mut found = false;
                                for other in self.targets()? {
                                    let child = self.obj(other)?;
                                    if child.get("productReference").and_then(Value::as_string)
                                        == Some(reference)
                                        && child.get("productType").and_then(Value::as_string)
                                            == Some(product)
                                    {
                                        ensure!(
                                            embedded
                                                .insert(other.to_owned(), location)
                                                .is_none_or(|previous| previous == location),
                                            "Embedded target has conflicting destinations"
                                        );
                                        found = true;
                                    }
                                }
                                if !found {
                                    blockers.push(format!("{}: unsupported embedded product {reference} at {destination_path}", out.name));
                                }
                                continue;
                            }
                        }
                        if destination == "10" && !custom_path {
                            let mut built = None;
                            if let Some(proxy) = obj.get("remoteRef").and_then(Value::as_string) {
                                built = Some(self.proxy(proxy, true, &mut out)?);
                            } else {
                                for id in self.targets()? {
                                    let child = self.obj(id)?;
                                    if child.get("productReference").and_then(Value::as_string)
                                        == Some(reference)
                                        && child
                                            .get("productType")
                                            .and_then(Value::as_string)
                                            .is_some_and(|ty| matches!(ty, FRAMEWORK | DYNAMIC))
                                    {
                                        built = Some(scalar(child, "name")?);
                                    }
                                }
                            }
                            if let Some(name) = built {
                                ensure!(
                                    (out.destination.mac() || !out.extension)
                                        && !out.static_library
                                        && !out.dynamic()
                                        && !out.resource_bundle,
                                    crate::tr!("Incorpora i framework nel target app")
                                );
                                out.dependencies.insert(name.clone());
                                out.embedded_targets.insert(name);
                                continue;
                            }
                        }
                        if destination == "10"
                            && !custom_path
                            && obj.get("path").and_then(Value::as_string).is_some_and(|p| {
                                p.ends_with(".xcframework")
                                    || p.ends_with(".framework")
                                    || p.ends_with(".dylib")
                            })
                        {
                            framework::select(&self.path(reference)?, &mut out, true)?;
                            continue;
                        }
                        if !matches!(destination, "" | "13") || custom_path {
                            blockers.push(crate::tr!(
                                "{}: destinazione di copia non supportata {destination}",
                                out.name
                            ));
                            continue;
                        }
                        let mut found = false;
                        for other in self.targets()? {
                            let child = self.obj(other)?;
                            if child.get("productReference").and_then(Value::as_string)
                                == Some(reference)
                                && child.get("productType").and_then(Value::as_string) == Some(EXT)
                            {
                                ensure!(
                                    embedded
                                        .insert(other.to_owned(), EmbeddedLocation::Extension)
                                        .is_none_or(
                                            |previous| previous == EmbeddedLocation::Extension
                                        ),
                                    "Embedded target has conflicting destinations"
                                );
                                found = true;
                            }
                        }
                        if !found {
                            blockers.push(crate::tr!(
                                "{}: fase di copia non supportata {reference}",
                                out.name
                            ));
                        }
                    }
                    _ => unreachable!(),
                }
            }
        }
        for dep in array(target, "dependencies")? {
            let edge = self.obj(dep)?;
            if let Some(product) = edge.get("productRef").and_then(Value::as_string) {
                declared.remove(product);
                if belongs(edge)? {
                    linked.insert(product);
                }
                continue;
            }
            if !belongs(edge)? {
                continue;
            }
            let other = self.obj(dep)?.get("target").and_then(Value::as_string);
            if other.is_none()
                && let Some(proxy) = edge.get("targetProxy").and_then(Value::as_string)
            {
                self.proxy(proxy, false, &mut out)?;
                continue;
            }
            if let Some(id) = other {
                let child = self.obj(id)?;
                if matches!(
                    child.get("productType").and_then(Value::as_string),
                    Some(STATIC | FRAMEWORK | DYNAMIC | BUNDLE)
                ) {
                    out.dependencies.insert(scalar(child, "name")?);
                    continue;
                }
            }
            if !other.is_some_and(|d| embedded.contains_key(d)) {
                blockers.push(crate::tr!(
                    "{}: dipendenza target non supportata {dep}",
                    out.name
                ));
            }
        }
        for id in linked.into_iter().chain(declared) {
            let product = self.obj(id)?;
            if !belongs(product)? {
                continue;
            }
            let mut product_name = scalar(product, "productName")?;
            let plugin = match product.get("productType").and_then(Value::as_string) {
                Some("build-tool-plugin") => true,
                None | Some("other") => product_name.starts_with("plugin:"),
                Some(other) => bail!(crate::tr!(
                    "Tipo di prodotto SwiftPM non supportato: {other}",
                )),
            };
            if let Some(name) = product_name.strip_prefix("plugin:") {
                product_name = name.to_owned();
            }
            let reference = if let Some(key) = product.get("package").and_then(Value::as_string) {
                self.obj(key)?
            } else {
                let mut candidates = Vec::new();
                for key in array(self.obj(&self.main)?, "packageReferences")? {
                    let package = self.obj(key)?;
                    if let Some(name) = product.get("packageName").and_then(Value::as_string)
                        && !packages::identity(&self.root, package)?.eq_ignore_ascii_case(name)
                    {
                        continue;
                    }
                    candidates.push(package);
                }
                ensure!(
                    candidates.len() == 1,
                    crate::tr!(
                        "{}: pacchetto assente o ambiguo per {product_name}",
                        out.name
                    )
                );
                candidates[0]
            };
            out.packages.insert(packages::Dependency::read(
                &self.root,
                reference,
                product_name,
                plugin,
            )?);
        }
        let groups = array(target, "fileSystemSynchronizedGroups")?;
        let phases = array(target, "buildPhases")?;
        for (group, entry) in &self.objects {
            let Some(obj) = entry.as_dictionary() else {
                continue;
            };
            if obj.get("isa").and_then(Value::as_string)
                != Some("PBXFileSystemSynchronizedRootGroup")
            {
                continue;
            }
            let whole = groups.contains(&group.as_str());
            let mut excluded = BTreeSet::new();
            let mut included = BTreeSet::new();
            let mut options = BTreeMap::new();
            for exception in array(obj, "exceptions")? {
                let rule = self.obj(exception)?;
                if rule.get("target").and_then(Value::as_string) != Some(id)
                    && !rule
                        .get("buildPhase")
                        .and_then(Value::as_string)
                        .is_some_and(|n| phases.contains(&n))
                {
                    continue;
                }
                let exceptions = array(rule, "membershipExceptions")?
                    .into_iter()
                    .map(PathBuf::from);
                if whole {
                    excluded.extend(exceptions);
                } else {
                    included.extend(exceptions);
                }
                included.extend(array(rule, "inclusions")?.into_iter().map(PathBuf::from));
                if let Some(filters) = rule
                    .get("platformFiltersByRelativePath")
                    .and_then(Value::as_dictionary)
                {
                    for (path, _) in filters {
                        let platforms = array(filters, path)?;
                        if !platforms.is_empty() && !platforms.contains(&destination.family()) {
                            excluded.insert(PathBuf::from(path));
                        }
                    }
                }
                if let Some(flags) = rule
                    .get("additionalCompilerFlagsByRelativePath")
                    .and_then(Value::as_dictionary)
                {
                    for (path, _) in flags {
                        options.insert(PathBuf::from(path), scalar(flags, path)?);
                    }
                }
            }
            if !whole && included.is_empty() {
                continue;
            }
            let folder = self.path(group)?;
            let opaque = array(obj, "explicitFolders")?
                .into_iter()
                .map(PathBuf::from)
                .collect();
            let rules = Membership {
                whole,
                excluded,
                included,
                opaque,
            };
            scan_group(&folder, &folder, &rules, &mut out)?;
            for (path, flags) in options {
                let source = folder.join(path);
                if out.sources.contains(&source) {
                    add_flags(&mut out, &source, &flags, blockers)?;
                }
            }
        }
        let patterns = |k| -> Result<Vec<glob::Pattern>> {
            words(&resolve(&out.settings, k, "")?)?
                .into_iter()
                .map(|p| Ok(glob::Pattern::new(&p)?))
                .collect()
        };
        let excluded = patterns("EXCLUDED_SOURCE_FILE_NAMES")?;
        let included = patterns("INCLUDED_SOURCE_FILE_NAMES")?;
        let keep = |path: &PathBuf| {
            let relative = path
                .strip_prefix(&self.root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let matches = |p: &glob::Pattern| p.matches(&relative) || p.matches(&name);
            !excluded.iter().any(matches) || included.iter().any(matches)
        };
        out.sources.retain(keep);
        out.resources.retain(keep);
        out.file_flags.retain(|p, _| out.sources.contains(p));
        resources::plan(&mut out, blockers);
        if out.has_plugins()
            && (!out.swift()
                || out
                    .sources
                    .iter()
                    .any(|file| file.file_name().is_some_and(|s| s == "main.swift")))
        {
            blockers.push(format!("{}: SwiftPM build plugins require Swift library sources or an @main entry point. Rename main.swift and use @main for apps.",out.name));
        }
        if out.resource_bundle {
            ensure!(
                out.sources.is_empty()
                    && out.packages.is_empty()
                    && out.linked_targets.is_empty()
                    && out.frameworks.is_empty()
                    && out.libraries.is_empty(),
                "{}: resource bundle must contain resources only",
                out.name
            );
        } else if out.sources.is_empty() && !out.package_entry() {
            blockers.push(crate::tr!("{}: nessun sorgente", out.name));
        }
        for path in &out.sources {
            if !matches!(
                suffix(path),
                "m" | "mm" | "swift" | "c" | "cc" | "cpp" | "cxx" | "s" | "S"
            ) {
                blockers.push(crate::tr!("Sorgente non supportato: {}", path.display()));
            }
        }
        if out.resources.iter().all(|p| !assets::is_catalog(p))
            && !resolve(&out.settings, "ASSETCATALOG_COMPILER_APPICON_NAME", "")?.is_empty()
        {
            blockers.push(crate::tr!("{}: catalogo icone assente", out.name));
        }
        Ok((out, embedded))
    }
}

struct Membership {
    whole: bool,
    included: BTreeSet<PathBuf>,
    excluded: BTreeSet<PathBuf>,
    opaque: BTreeSet<PathBuf>,
}

fn scan_group(base: &Path, folder: &Path, rules: &Membership, out: &mut Target) -> Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        let relative = path.strip_prefix(base)?;
        if rules.excluded.contains(relative)
            || (!rules.whole
                && !rules
                    .included
                    .iter()
                    .any(|p| p.starts_with(relative) || relative.starts_with(p)))
            || entry.file_name().to_string_lossy().starts_with('.')
        {
            continue;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                entry.metadata()?.file_attributes() & 0x400 == 0,
                crate::tr!("Punto di analisi non supportato: {}", path.display())
            );
        }
        ensure!(
            !entry.file_type()?.is_symlink(),
            crate::tr!("Link non supportato nel gruppo sincronizzato")
        );
        if path.is_dir()
            && !rules.opaque.contains(relative)
            && !matches!(
                suffix(&path),
                "xcassets"
                    | "xcstickers"
                    | "mlpackage"
                    | "mlmodelc"
                    | "momd"
                    | "nib"
                    | "storyboardc"
                    | "icon"
                    | "iconset"
                    | "xcdatamodeld"
                    | "bundle"
                    | "framework"
                    | "xcframework"
                    | "xcodeproj"
                    | "xcworkspace"
                    | "xcdatamodel"
            )
        {
            scan_group(base, &path, rules, out)?;
        } else if matches!(
            suffix(&path),
            "m" | "mm" | "swift" | "c" | "cc" | "cpp" | "cxx" | "s" | "S"
        ) {
            out.sources.insert(path);
        } else if !matches!(suffix(&path), "h" | "hpp" | "entitlements" | "xcconfig")
            && path.file_name().is_none_or(|s| s != "Info.plist")
        {
            out.resources.insert(path);
        }
    }
    Ok(())
}

fn platform_member(item: &Dictionary, platform: &str) -> Result<bool> {
    let filters = array(item, "platformFilters")?;
    Ok(item
        .get("platformFilter")
        .and_then(Value::as_string)
        .is_none_or(|v| v == platform)
        && (filters.is_empty() || filters.contains(&platform)))
}
