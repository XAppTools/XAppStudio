//! Compile and link each target independently. Embed its own ad hoc entitlement request.
use super::super::sdk::{self, DeviceSdk, version};
use super::super::{darwin_ld, run, swift_command, tools};
use super::{
    project::{resolve, suffix, words},
    *,
};
use crate::MachO;
use apple_codesign::{SettingsScope, SigningSettings, UnifiedSigner};
use std::process::Command;

pub(in super::super) fn linker() -> Result<Command> {
    let ld = darwin_ld()?;
    let mut cmd = Command::new(&ld);
    if ld
        .file_stem()
        .is_some_and(|s| s.eq_ignore_ascii_case("rust-lld") || s.eq_ignore_ascii_case("lld"))
    {
        cmd.args(["-flavor", "darwin"]);
    }
    Ok(cmd)
}

pub(super) fn device_sdk(plan: &Plan, args: &BuildArgs) -> Result<Option<DeviceSdk>> {
    let sdk = args
        .device_sdk_path()
        .map(std::path::absolute)
        .transpose()?;
    if let Some(path) = &sdk {
        let sdk = DeviceSdk::for_target(path, plan.app.destination)?;
        let release = &sdk.version;
        let supported = version(release)?;
        for target in plan.targets() {
            if target.destination.mac() {
                sdk.validate_minimum(target.destination, &target.minimum)
                    .with_context(|| format!("{} / {}", target.name, target.destination.arch()))?;
                continue;
            }
            ensure!(
                version(&target.minimum)? <= supported,
                crate::tr!(
                    "{} richiede iOS {}. L’SDK selezionato è {}.",
                    target.name,
                    target.minimum,
                    release
                )
            );
        }
        return Ok(Some(sdk));
    }
    Ok(None)
}
pub(super) fn build(plan: &Plan, app: &Path, args: &BuildArgs) -> Result<()> {
    let sdk = device_sdk(plan, args)?;
    for target in plan.targets() {
        if sdk.is_none() && target.needs_sdk() {
            if target.destination.mac() {
                bail!(
                    "{} requires MacOSX.sdk. Select an authorized macOS SDK with --sdk or SDKROOT.",
                    target.name
                );
            }
            bail!(crate::tr!(
                "{} richiede iPhoneOS.sdk. Specifica --sdk o SDKROOT. Swift richiede anche swiftc con supporto iOS.",
                target.name
            ))
        }
    }
    let output = tempfile::tempdir()?;
    let products = output.path();
    let mut packages = packages::Cache::new(plan, sdk.as_ref());
    for lib in &plan.static_libraries {
        let dir = if lib.dynamic_framework {
            products.join(format!("{}.framework", lib.product))
        } else if lib.resource_bundle {
            products.join(format!("{}.bundle", lib.product))
        } else {
            products.to_owned()
        };
        compile_target(plan, lib, &dir, sdk.as_ref(), products, &mut packages)
            .with_context(|| crate::tr!("Libreria {}", lib.name))?;
        if lib.destination.mac() && lib.dynamic_framework {
            desktop_framework(lib, &dir, products)?;
        }
        if lib.resource_bundle {
            desktop_layout(&dir, lib, &[])?;
        }
        for consumer in std::iter::once(&plan.app)
            .chain(plan.embedded())
            .filter(|target| target.embedded_targets.contains(&lib.name))
        {
            let consumer_bundle = consumer
                .bundle_subpath()
                .map(|path| app.join(path))
                .unwrap_or_else(|| app.to_owned());
            fs::create_dir_all(&consumer_bundle)?;
            if lib.resource_bundle {
                copy_bundle(
                    &dir,
                    &dir,
                    &consumer_bundle.join(format!("{}.bundle", lib.product)),
                    false,
                )?;
            } else if lib.dynamic_library {
                embed(
                    &dir.join(lib.executable_name()),
                    &consumer_bundle,
                    lib.destination,
                    Some(&consumer.minimum),
                )?;
            } else {
                ensure!(
                    lib.dynamic_framework,
                    crate::tr!("Solo i framework dinamici possono essere incorporati")
                );
                if lib.destination.mac() {
                    embed(
                        &dir,
                        &consumer_bundle,
                        lib.destination,
                        Some(&consumer.minimum),
                    )?;
                } else {
                    let folder = consumer_bundle.join("Frameworks");
                    fs::create_dir_all(&folder)?;
                    copy_bundle(
                        &dir,
                        &dir,
                        &folder.join(format!("{}.framework", lib.product)),
                        false,
                    )?;
                }
            }
        }
    }
    let mut embedded = plan.embedded().collect::<Vec<_>>();
    if plan.app.destination.mac() {
        embedded.sort_by_key(|target| {
            std::cmp::Reverse(
                target
                    .bundle_subpath()
                    .map(|path| path.components().count())
                    .unwrap_or_default(),
            )
        });
    }
    for ext in embedded {
        let dir = app.join(
            ext.bundle_subpath()
                .context("Embedded target location missing")?,
        );
        compile_target(plan, ext, &dir, sdk.as_ref(), products, &mut packages)
            .with_context(|| crate::tr!("Estensione {}", ext.name))?;
    }
    compile_target(plan, &plan.app, app, sdk.as_ref(), products, &mut packages)
        .with_context(|| crate::tr!("App {}", plan.app.name))?;
    if plan.app.destination.mac() {
        if plan.app.static_library {
            let name = format!("lib{}.a", plan.app.product);
            let source = products.join(&name);
            crate::commands::build::verify_archive(&source, plan.app.destination)?;
            fs::copy(source, app.join(name))?;
            desktop_swift_modules(&plan.app, app, products)?;
        } else if plan.app.dynamic_framework {
            desktop_framework(&plan.app, app, products)?;
        } else if plan.app.dynamic_library {
            desktop_swift_modules(&plan.app, app, products)?;
        } else if plan.app.resource_bundle {
            desktop_layout(app, &plan.app, &[])?;
        }
    }
    Ok(())
}

fn scripts(target: &Target, dir: &Path, sdk: Option<&Path>, after: bool) -> Result<()> {
    for script in target.scripts.iter().filter(|s| s.after == after) {
        let mut cmd = resources::tool("XAPP_BUILD_SHELL", target.destination)?;
        let root = Path::new(&target.settings["SRCROOT"]);
        let build = dir
            .parent()
            .context(crate::tr!("Cartella di build assente"))?;
        let wrapper = dir
            .file_name()
            .context(crate::tr!("Nome bundle assente"))?
            .to_string_lossy();
        let mut settings = target.settings.clone();
        settings.insert(
            "TARGET_BUILD_DIR".into(),
            build.to_string_lossy().replace('\\', "/"),
        );
        settings.insert("WRAPPER_NAME".into(), wrapper.to_string());
        settings.insert(
            "UNLOCALIZED_RESOURCES_FOLDER_PATH".into(),
            wrapper.to_string(),
        );
        if let Some(path) = sdk {
            settings.insert("SDKROOT".into(), path.to_string_lossy().replace('\\', "/"));
        }
        let mut outputs = Vec::new();
        for (prefix, entries) in [
            ("INPUT_FILE", &script.inputs),
            ("OUTPUT_FILE", &script.outputs),
            ("INPUT_FILE_LIST", &script.input_lists),
            ("OUTPUT_FILE_LIST", &script.output_lists),
        ] {
            cmd.env(format!("SCRIPT_{prefix}_COUNT"), entries.len().to_string());
            for (index, value) in entries.iter().enumerate() {
                let expanded = project::expand(value, &settings)?;
                ensure!(
                    !expanded.is_empty(),
                    crate::tr!("{}: percorso script vuoto", script.name)
                );
                let path = root.join(expanded);
                if prefix == "OUTPUT_FILE" {
                    outputs.push(path.clone());
                } else if !path.starts_with(build) {
                    local(root, &path)?;
                } else {
                    ensure!(
                        path.try_exists()?,
                        crate::tr!("Input script assente: {}", path.display())
                    );
                }
                cmd.env(
                    format!("SCRIPT_{prefix}_{index}"),
                    path.to_string_lossy().replace('\\', "/"),
                );
            }
        }
        for key in [
            "SRCROOT",
            "PROJECT_DIR",
            "TARGET_NAME",
            "PRODUCT_NAME",
            "PRODUCT_BUNDLE_IDENTIFIER",
            "CONFIGURATION",
            target.destination.deployment(),
            "PLATFORM_NAME",
            "EFFECTIVE_PLATFORM_NAME",
            "ARCHS",
            "CURRENT_ARCH",
            "TARGET_BUILD_DIR",
            "WRAPPER_NAME",
            "UNLOCALIZED_RESOURCES_FOLDER_PATH",
        ] {
            if let Some(value) = settings.get(key) {
                cmd.env(key, value);
            }
        }
        if let Some(path) = sdk {
            cmd.env("SDKROOT", path);
        }
        cmd.current_dir(&target.settings["SRCROOT"])
            .args(["-c", &script.body]);
        run(&mut cmd, &format!("{} / {}", target.name, script.name))?;
        for path in outputs {
            ensure!(
                path.try_exists()?,
                crate::tr!(
                    "{}: output dichiarato assente: {}",
                    script.name,
                    path.display()
                )
            );
        }
    }
    Ok(())
}

fn compile_target(
    plan: &Plan,
    target: &Target,
    dir: &Path,
    device: Option<&DeviceSdk>,
    products: &Path,
    cache: &mut packages::Cache<'_>,
) -> Result<()> {
    let root = Path::new(&target.settings["SRCROOT"]);
    let sdk = device.map(|d| d.root.as_path());
    fs::create_dir_all(dir)?;
    let work = tempfile::tempdir()?;
    let output = dir.join(target.executable_name());
    let mut objects = Vec::new();
    scripts(target, dir, sdk, false)?;
    let assets = assets::compile(target, work.path())?;
    if target.resource_bundle {
        resources::compile(target, dir, sdk)?;
        return finish(target, dir, assets.as_ref(), sdk);
    }
    let mut swift: Vec<&Path> = Vec::new();
    if let Some(files) = &assets
        && let Some(source) = &files.swift
    {
        swift.push(source);
    }
    let mut cpp = false;
    let mut objc = false;
    let mut required = target.linked_targets.clone();
    let mut deps = vec![];
    for lib in plan.static_libraries.iter().rev() {
        if required.contains(&lib.name) {
            if lib.static_library {
                required.extend(lib.linked_targets.iter().cloned());
            }
            cpp |= lib
                .sources
                .iter()
                .any(|p| matches!(suffix(p), "cpp" | "cc" | "cxx" | "mm"));
            objc |= lib.sources.iter().any(|p| matches!(suffix(p), "mm" | "m"));
            deps.push(lib);
        }
    }
    let packages = cache.prepare(
        target,
        &deps,
        products,
        dir,
        assets.as_ref().and_then(|a| a.swift.as_deref()),
    )?;
    let mut cc = None;
    for (i, source) in target.sources.iter().enumerate() {
        let ext = suffix(source);
        if ext == "swift" {
            swift.push(source);
            continue;
        }
        let object = work.path().join(format!("unit-{i}.o"));
        let clang = match &cc {
            Some(path) => path,
            None => cc.insert(tools::llvm("XAPP_CC", "clang")?),
        };
        let mut cmd = Command::new(clang);
        // Only the resolved device SDK may supply Clang's sysroot.
        cmd.current_dir(root).env_remove("SDKROOT");
        cmd.arg("-target")
            .arg(target.destination.triple(&target.minimum));
        if let Some(sdk) = sdk {
            cmd.arg("-isysroot")
                .arg(sdk)
                .arg("-F")
                .arg(sdk.join("System/Library/Frameworks"));
        }
        if target.destination.mac() && deps.iter().any(|lib| lib.dynamic_framework) {
            cmd.arg("-F").arg(products);
        }
        let is_cpp = matches!(ext, "cpp" | "cc" | "cxx" | "mm");
        let is_objc = matches!(ext, "m" | "mm");
        cpp |= is_cpp;
        objc |= is_objc;
        if is_objc && assets.is_some() {
            cmd.arg("-I").arg(work.path());
        }
        if is_objc {
            cmd.arg("-fblocks");
            if target
                .settings
                .get("CLANG_ENABLE_OBJC_ARC")
                .is_some_and(|v| v == "YES")
            {
                cmd.arg("-fobjc-arc");
            }
            if target
                .settings
                .get("CLANG_ENABLE_MODULES")
                .is_some_and(|v| v == "YES")
            {
                cmd.arg("-fmodules");
            }
        }
        if target.extension {
            cmd.arg("-fapplication-extension");
        }
        let standard = resolve(
            &target.settings,
            if is_cpp {
                "CLANG_CXX_LANGUAGE_STANDARD"
            } else {
                "GCC_C_LANGUAGE_STANDARD"
            },
            "",
        )?;
        if !standard.is_empty() && !matches!(ext, "s" | "S") {
            cmd.arg(format!("-std={standard}"));
        }
        for dir in &target.framework_dirs {
            cmd.arg("-F").arg(dir);
        }
        for dir in &target.include_dirs {
            cmd.arg("-I").arg(dir);
        }
        if let Some(pm) = packages {
            pm.imports(&mut cmd, false);
        }
        for def in words(&resolve(
            &target.settings,
            "GCC_PREPROCESSOR_DEFINITIONS",
            "",
        )?)? {
            cmd.arg(format!("-D{def}"));
        }
        cmd.arg(if plan.configuration == "Debug" {
            "-O0"
        } else {
            "-O2"
        });
        if let Some(header) = target.headers.get("GCC_PREFIX_HEADER") {
            cmd.arg("-include").arg(header);
        }
        let key = if is_cpp && target.settings.contains_key("OTHER_CPLUSPLUSFLAGS") {
            "OTHER_CPLUSPLUSFLAGS"
        } else {
            "OTHER_CFLAGS"
        };
        if let Some(opts) = target.flags.get(key) {
            cmd.args(opts);
        }
        if let Some(opts) = target.file_flags.get(source) {
            cmd.args(opts);
        }
        cmd.arg("-c").arg(source).arg("-o").arg(&object);
        run(&mut cmd, &crate::tr!("Compilazione {}", source.display()))?;
        objects.push(object);
    }
    if target.static_library && target.has_plugins() {
        let archive_path = products.join(format!("lib{}.a", target.product));
        ensure!(
            !archive_path.try_exists()?,
            "Duplicate library {}",
            target.product
        );
        fs::copy(
            &packages.context("Missing SwiftPM plugin archive")?.archive,
            archive_path,
        )?;
        if objects.is_empty() {
            return Ok(());
        }
        return archive(target, products, &objects);
    }
    let mut link = if swift.is_empty() && !target.package_entry() {
        if target.static_library {
            return archive(target, products, &objects);
        }

        let mut cmd = linker()?;
        let sdk_version = device
            .map(|s| s.version.as_str())
            .unwrap_or(&target.minimum);
        cmd.args([
            "-arch",
            target.destination.arch(),
            "-platform_version",
            target.destination.linker(),
            &target.minimum,
            sdk_version,
        ]);
        if target.dynamic() {
            cmd.arg("-dylib");
        }
        if target.extension {
            cmd.arg("-application_extension");
        }
        if let Some(path) = sdk {
            cmd.arg("-syslibroot").arg(path).arg("-lSystem");
            if objc {
                cmd.arg("-lobjc");
            }
            if cpp {
                cmd.arg("-lc++");
            }
        }
        cmd
    } else {
        let device = device.context(crate::tr!("SDK iPhoneOS mancante"))?;
        let path = &device.root;
        let mut cmd = swift_command(false)?;
        sdk::configure(&mut cmd, path, false);
        swift_plugins(&mut cmd, false)?;
        if !target.static_library {
            device.swift_link(&mut cmd, &target.minimum, false, target.destination)?;
        }
        if target.dynamic() && target.has_plugins() {
            cmd.arg("-emit-library");
        } else if target.dynamic() {
            let module = products.join(format!(
                "{}.swiftmodule",
                target.settings["PRODUCT_MODULE_NAME"]
            ));
            ensure!(!module.exists(), crate::tr!("Modulo Swift duplicato"));
            cmd.args(["-emit-library", "-emit-module", "-emit-module-path"])
                .arg(module);
        }
        cmd.arg("-I").arg(products);
        if target.destination.mac() && deps.iter().any(|lib| lib.dynamic_framework) {
            cmd.arg("-F").arg(products);
        }
        if let Some(pm) = packages {
            pm.imports(&mut cmd, true);
        }
        for dir in &target.framework_dirs {
            cmd.arg("-F").arg(dir);
        }
        for dir in &target.include_dirs {
            cmd.arg("-I").arg(dir);
        }
        cmd.arg("-sdk")
            .arg(path)
            .arg("-target")
            .arg(target.destination.triple(&target.minimum))
            .arg("-module-name")
            .arg(&target.settings["PRODUCT_MODULE_NAME"]);
        if !swift
            .iter()
            .any(|s| s.file_name().is_some_and(|n| n == "main.swift"))
        {
            cmd.arg("-parse-as-library");
        }
        if target.extension {
            cmd.args([
                "-application-extension",
                "-framework",
                "Foundation",
                "-Xlinker",
                "-e",
                "-Xlinker",
                "_NSExtensionMain",
            ]);
        }
        if let Some(header) = target.headers.get("SWIFT_OBJC_BRIDGING_HEADER") {
            cmd.arg("-import-objc-header").arg(header);
        }
        if let Some(flags) = target.flags.get("OTHER_SWIFT_FLAGS") {
            cmd.args(flags);
        }
        if target.destination.mac()
            && (target.static_library || target.dynamic())
            && resolve(&target.settings, "BUILD_LIBRARY_FOR_DISTRIBUTION", "NO")? == "YES"
        {
            ensure!(
                !target.has_plugins(),
                "BUILD_LIBRARY_FOR_DISTRIBUTION requires a directly compiled Swift module"
            );
            let module = &target.settings["PRODUCT_MODULE_NAME"];
            file_name(module)?;
            cmd.arg("-enable-library-evolution")
                .arg("-emit-module-interface-path")
                .arg(products.join(format!("{module}.swiftinterface")));
        }
        if let Some(v) = target.settings.get("SWIFT_VERSION") {
            cmd.arg("-swift-version").arg(v.trim_end_matches(".0"));
        }
        for def in
            resolve(&target.settings, "SWIFT_ACTIVE_COMPILATION_CONDITIONS", "")?.split_whitespace()
        {
            cmd.arg("-D").arg(def);
        }
        if cpp {
            cmd.arg("-lc++");
        }
        cmd.arg(if plan.configuration == "Debug" {
            "-Onone"
        } else {
            "-O"
        });
        if target.has_plugins() || target.package_entry() {
            // SwiftPM already compiled this module with its generated sources.
            if !target.dynamic() {
                cmd.arg("-emit-executable");
            }
        } else {
            cmd.args(swift);
        }
        if target.static_library {
            let obj = work.path().join("module.o");
            let module = &target.settings["PRODUCT_MODULE_NAME"];
            file_name(module)?;
            let module_path = products.join(format!("{module}.swiftmodule"));
            ensure!(
                !module_path.exists(),
                crate::tr!("Modulo Swift duplicato: {module}",)
            );
            cmd.current_dir(root)
                .args([
                    "-whole-module-optimization",
                    "-emit-object",
                    "-emit-module",
                    "-emit-module-path",
                ])
                .arg(module_path)
                .arg("-o")
                .arg(&obj);
            run(&mut cmd, crate::tr!("Compilazione modulo Swift"))?;
            objects.push(obj);
            return archive(target, products, &objects);
        }
        cmd
    };
    link.current_dir(root).args(objects);
    if target.dynamic() {
        let id = if target.dynamic_library {
            format!("@rpath/{}", target.executable_name())
        } else if target.destination.mac() {
            format!(
                "@rpath/{0}.framework/Versions/{1}/{0}",
                target.product,
                framework_version(target)?
            )
        } else {
            format!("@rpath/{0}.framework/{0}", target.product)
        };
        if target.swift() {
            link.args(["-Xlinker", "-install_name", "-Xlinker", &id]);
        } else {
            link.args(["-install_name", &id]);
        }
    }
    let linked_dynamic = deps.iter().any(|lib| lib.dynamic());
    for lib in &deps {
        if lib.dynamic_framework {
            link.arg(
                products
                    .join(format!("{}.framework", lib.product))
                    .join(&lib.product),
            );
        } else if lib.dynamic_library {
            link.arg(products.join(lib.executable_name()));
        } else {
            link.arg(products.join(format!("lib{}.a", lib.product)));
        }
    }
    if let Some(pm) = packages {
        if target.has_plugins() && target.dynamic() {
            // Keep the archive as a Swift driver input and export unreferenced public symbols.
            link.args(["-Xlinker", "-all_load"]);
        }
        link.arg(&pm.archive).args(&pm.libraries);
    }
    for item in std::iter::once(target).chain(deps.into_iter().filter(|lib| lib.static_library)) {
        if !target.swift() || item.static_library {
            for dir in &item.framework_dirs {
                link.arg("-F").arg(dir);
            }
        }
        for dir in &item.library_dirs {
            link.arg("-L").arg(dir);
        }
        if let Some(flags) = item.flags.get("OTHER_LDFLAGS") {
            for arg in flags {
                if target.swift() && !arg.starts_with("-l") {
                    link.arg("-Xlinker");
                }
                link.arg(arg);
            }
        }
        for fw in &item.frameworks {
            link.arg("-framework").arg(fw);
        }
        for lib in &item.libraries {
            if lib.is_absolute() {
                link.arg(lib);
            } else {
                link.arg(local(sdk.context(crate::tr!("SDK mancante"))?, lib)?);
            }
        }
    }
    let mut runpaths: Vec<String> = Vec::new();
    if target.embedded_location.is_some()
        || packages.is_some_and(|pm| !pm.dynamic.is_empty())
        || linked_dynamic
        || !target.framework_dirs.is_empty()
        || !target.embedded_frameworks.is_empty()
    {
        runpaths.extend(target.framework_runpaths());
    }
    if target.destination.mac() {
        if target.dynamic_framework {
            runpaths.push("@loader_path/Frameworks".into());
        }
        if target.swift() {
            link.arg("-Xlinker");
        }
        link.arg("-no_adhoc_codesign");
    }
    if let Some(paths) = target.flags.get("LD_RUNPATH_SEARCH_PATHS") {
        for path in paths {
            if !runpaths.contains(path) {
                runpaths.push(path.clone());
            }
        }
    }
    for path in &runpaths {
        if target.swift() {
            link.args(["-Xlinker", "-rpath", "-Xlinker", path]);
        } else {
            link.args(["-rpath", path]);
        }
    }
    link.arg("-o").arg(&output);
    run(
        &mut link,
        &crate::tr!("Collegamento ARM64 di {}", target.name),
    )?;
    resources::compile(target, dir, sdk)?;
    finish(target, dir, assets.as_ref(), sdk)
}

/// Package resources and attach each target's own capability request.
pub(super) fn finish(
    target: &Target,
    dir: &Path,
    assets: Option<&assets::Compiled>,
    sdk: Option<&Path>,
) -> Result<()> {
    let output = dir.join(target.executable_name());
    if !target.resource_bundle {
        verify_linked_product(target, &output, sdk)?;
        if target.dynamic_library {
            return Ok(());
        }
    }
    let plist = dir.join("Info.plist");
    ensure!(!plist.exists(), crate::tr!("Nome di eseguibile riservato"));
    let mut info = target.info.clone();
    if let Some(artifacts) = assets {
        artifacts.install(dir, &mut info)?;
    }
    plist::to_file_binary(&plist, &info)?;
    for framework in &target.embedded_frameworks {
        embed(framework, dir, target.destination, Some(&target.minimum))?;
    }
    for src in &target.resources {
        if resources::generated(src) {
            continue;
        }
        if suffix(src) == "xcstrings" {
            strings::compile(src, dir)?;
            continue;
        }
        if assets.is_some() && assets::is_catalog(src) {
            continue;
        }
        let name = src.file_name().context(crate::tr!("Risorsa senza nome"))?;
        let mut dest = dir.to_owned();
        if let Some(parent) = src.parent().filter(|p| suffix(p) == "lproj") {
            dest.push(
                parent
                    .file_name()
                    .context(crate::tr!("Lingua non valida"))?,
            );
            fs::create_dir_all(&dest)?;
        }
        dest.push(name);
        ensure!(
            !dest.exists(),
            crate::tr!("Risorsa duplicata {}", dest.display())
        );
        if src.is_dir() {
            ensure!(
                !fs::canonicalize(dir)?.starts_with(fs::canonicalize(src)?),
                crate::tr!("La risorsa contiene la destinazione della build")
            );
            copy_bundle(src, src, &dest, false)?;
        } else {
            fs::copy(src, dest)?;
        }
    }
    scripts(target, dir, sdk, true)?;
    if target.destination.mac() {
        if !target.resource_bundle && target.scripts.iter().any(|script| script.after) {
            verify_linked_product(target, &output, sdk)?;
        }
        return Ok(());
    }
    sign_binary(&output, &target.bundle_id, &target.entitlements)
}

fn verify_linked_product(target: &Target, output: &Path, sdk: Option<&Path>) -> Result<()> {
    // Reject a compiler or Swift SDK that silently changed the deployment target.
    use goblin::mach::load_command::CommandVariant;
    let data = fs::read(output)?;
    let macho = goblin::mach::MachO::parse(&data, 0)?;
    let expected = version(&target.minimum)?;
    ensure!(
        macho.header.cputype == target.destination.cpu()
            && macho.header.filetype
                == if target.dynamic() {
                    goblin::mach::header::MH_DYLIB
                } else {
                    goblin::mach::header::MH_EXECUTE
                },
        crate::tr!("{}: eseguibile ARM64 atteso", target.name)
    );
    ensure!(
        macho.load_commands.iter().any(|cmd| match &cmd.command {
            CommandVariant::BuildVersion(v) =>
                v.platform == target.destination.platform() && v.minos == expected,
            CommandVariant::VersionMinIphoneos(v) =>
                target.destination == Destination::Device && v.version == expected,
            CommandVariant::VersionMinMacosx(v) =>
                target.destination.mac() && v.version == expected,
            _ => false,
        }),
        crate::tr!(
            "{}: il Mach-O non corrisponde al target iOS {}",
            target.name,
            target.minimum
        )
    );
    if target.destination.mac() {
        if let Some(path) = sdk {
            let sdk = DeviceSdk::for_target(path, target.destination)?;
            let expected_sdk = version(&sdk.version)?;
            ensure!(
                macho
                    .load_commands
                    .iter()
                    .any(|command| match &command.command {
                        CommandVariant::BuildVersion(v) =>
                            v.platform == target.destination.platform() && v.sdk == expected_sdk,
                        CommandVariant::VersionMinMacosx(v) => v.sdk == expected_sdk,
                        _ => false,
                    }),
                "{}: Mach-O SDK version does not match {}",
                target.name,
                sdk.version
            );
        }
    }
    if target.destination.mac() {
        super::super::macos::validate_load_paths(&data, Some(&target.minimum))?;
    }
    Ok(())
}

pub(in crate::commands::build) fn sign_binary(
    output: &Path,
    identifier: &str,
    entitlements: &Dictionary,
) -> Result<()> {
    // Ad hoc metadata makes capability requests available to later provisioning.
    let mut settings = SigningSettings::default();
    settings.set_binary_identifier(SettingsScope::Main, identifier);
    let mut xml = Vec::new();
    plist::to_writer_xml(&mut xml, entitlements)?;
    settings.set_entitlements_xml(SettingsScope::Main, String::from_utf8(xml)?)?;
    UnifiedSigner::new(settings).sign_path_in_place(output)?;
    let binary = MachO::new(output)?;
    ensure!(
        binary.entitlements().as_ref() == Some(entitlements),
        crate::tr!("Entitlement diversi dopo la firma ad hoc")
    );
    Ok(())
}

pub(in crate::commands::build) fn embed(
    framework: &Path,
    dir: &Path,
    destination: Destination,
    minimum: Option<&str>,
) -> Result<()> {
    let folder = dir.join("Frameworks");
    fs::create_dir_all(&folder)?;
    let dest = folder.join(
        framework
            .file_name()
            .context(crate::tr!("Framework senza nome"))?,
    );
    ensure!(
        !fs::canonicalize(dir)?.starts_with(fs::canonicalize(framework)?),
        crate::tr!("Il framework contiene la destinazione della build")
    );
    if framework.is_file() {
        ensure!(
            !dest.try_exists()?,
            crate::tr!("Libreria duplicata: {}", dest.display())
        );
        fs::copy(framework, &dest)?;
    } else {
        copy_bundle(framework, framework, &dest, destination.mac())?;
    }
    let binary = if dest.is_dir() {
        dest.join(
            dest.file_stem()
                .context(crate::tr!("Nome del framework mancante"))?,
        )
    } else {
        dest
    };
    let data = fs::read(&binary)?;
    let selected = project::framework::slice(&data, destination)?;
    if destination.mac() {
        super::super::macos::validate_load_paths(selected, minimum)?;
    }
    if selected.len() != data.len() {
        fs::write(binary, selected)?;
    }
    Ok(())
}

pub(super) fn copy_bundle(base: &Path, dir: &Path, to: &Path, allow_symlinks: bool) -> Result<()> {
    fs::create_dir(to)?;
    for item in fs::read_dir(dir)? {
        let item = item?;
        let path = local(base, &item.path())?;
        let dest = to.join(item.file_name());
        if item.file_type()?.is_symlink() && allow_symlinks {
            let link = fs::read_link(&path)?;
            let mut depth = dir.strip_prefix(base)?.components().count();
            for component in link.components() {
                match component {
                    std::path::Component::Normal(_) => depth += 1,
                    std::path::Component::CurDir => (),
                    std::path::Component::ParentDir if depth > 0 => depth -= 1,
                    _ => bail!("Framework symlink escapes the bundle: {}", path.display()),
                }
            }
            create_symlink(&link, &dest, path.is_dir())?;
            continue;
        }
        ensure!(
            !item.file_type()?.is_symlink()
                && fs::canonicalize(&path)?.parent() == Some(&fs::canonicalize(dir)?),
            crate::tr!("Collegamento non consentito nella risorsa")
        );
        if path.is_dir() {
            copy_bundle(base, &path, &dest, allow_symlinks)?;
        } else {
            fs::copy(path, dest)?;
        }
    }
    Ok(())
}

fn create_symlink(target: &Path, link: &Path, _directory: bool) -> Result<()> {
    #[cfg(unix)]
    let result = std::os::unix::fs::symlink(target, link);
    #[cfg(windows)]
    let result = if _directory {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    };
    result.with_context(|| format!("Create framework symlink {} -> {}. On Windows, enable symbolic-link creation for the build user.", link.display(), target.display()))
}

fn framework_version(target: &Target) -> Result<String> {
    let version = resolve(&target.settings, "FRAMEWORK_VERSION", "A")?;
    file_name(&version)?;
    ensure!(version != "Current", "FRAMEWORK_VERSION cannot be Current");
    Ok(version)
}

fn desktop_framework(target: &Target, dir: &Path, products: &Path) -> Result<()> {
    let version = framework_version(target)?;
    let entries = fs::read_dir(dir)?.collect::<std::io::Result<Vec<_>>>()?;
    let version_dir = dir.join("Versions").join(&version);
    let resources = version_dir.join("Resources");
    fs::create_dir_all(&resources)?;
    for entry in entries {
        let name = entry.file_name();
        let destination = if name == target.product.as_str()
            || matches!(
                name.to_str(),
                Some("Frameworks" | "Headers" | "PrivateHeaders" | "Modules")
            ) {
            &version_dir
        } else {
            &resources
        };
        fs::rename(entry.path(), destination.join(name))?;
    }
    for (relative, source) in &target.framework_files {
        let destination = version_dir.join(relative);
        fs::create_dir_all(
            destination
                .parent()
                .context("Framework file has no parent")?,
        )?;
        ensure!(
            !destination.try_exists()?,
            "Duplicate framework file {}",
            destination.display()
        );
        fs::copy(source, destination)?;
    }
    let map = version_dir.join("Modules/module.modulemap");
    if resolve(&target.settings, "DEFINES_MODULE", "NO")? == "YES"
        && !map.exists()
        && version_dir.join("Headers").is_dir()
    {
        let module = &target.settings["PRODUCT_MODULE_NAME"];
        ensure!(
            !module.is_empty()
                && !module.as_bytes()[0].is_ascii_digit()
                && module
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_'),
            "Invalid Clang framework module name {module}"
        );
        let umbrella = format!("{}.h", target.product);
        let mut contents = format!("framework module {module} {{\n");
        if version_dir.join("Headers").join(&umbrella).is_file() {
            contents.push_str(&format!(
                "  umbrella header \"{umbrella}\"\n  export *\n  module * {{ export * }}\n"
            ));
        } else {
            for path in target
                .framework_files
                .keys()
                .filter(|path| path.starts_with("Headers"))
            {
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .context("Invalid framework header name")?;
                contents.push_str(&format!("  header \"{name}\"\n"));
            }
            contents.push_str("  export *\n");
        }
        contents.push_str("}\n");
        fs::create_dir_all(map.parent().context("Missing framework module directory")?)?;
        fs::write(map, contents)?;
    }
    create_symlink(Path::new(&version), &dir.join("Versions/Current"), true)?;
    for (name, directory) in [(target.product.as_str(), false), ("Resources", true)] {
        create_symlink(
            &Path::new("Versions/Current").join(name),
            &dir.join(name),
            directory,
        )?;
    }
    for folder in ["Frameworks", "Headers", "PrivateHeaders"] {
        if version_dir.join(folder).is_dir() {
            create_symlink(
                &Path::new("Versions/Current").join(folder),
                &dir.join(folder),
                true,
            )?;
        }
    }
    desktop_swift_modules(target, &version_dir.join("Modules"), products)?;
    if version_dir.join("Modules").is_dir() {
        create_symlink(
            Path::new("Versions/Current/Modules"),
            &dir.join("Modules"),
            true,
        )?;
    }
    Ok(())
}

fn desktop_swift_modules(target: &Target, output: &Path, products: &Path) -> Result<()> {
    let module = &target.settings["PRODUCT_MODULE_NAME"];
    file_name(module)?;
    let module_file = products.join(format!("{module}.swiftmodule"));
    if module_file.is_file() {
        let modules = output.join(format!("{module}.swiftmodule"));
        fs::create_dir_all(&modules)?;
        for extension in [
            "swiftmodule",
            "swiftdoc",
            "swiftsourceinfo",
            "swiftinterface",
            "private.swiftinterface",
            "abi.json",
        ] {
            let source = products.join(format!("{module}.{extension}"));
            if source.is_file() {
                fs::copy(
                    source,
                    modules.join(format!(
                        "{}-apple-macos.{extension}",
                        target.destination.arch()
                    )),
                )?;
            }
        }
    }
    Ok(())
}

/// Use the same Darwin-capable archiver for Xcode and SwiftPM products.
pub(super) fn archiver() -> Result<PathBuf> {
    tools::llvm("XAPP_AR", "llvm-ar")
}

/// Keep intermediate Darwin archives outside Payload, including when multiple consumers share them.
fn archive(target: &Target, products: &Path, objects: &[PathBuf]) -> Result<()> {
    let path = products.join(format!("lib{}.a", target.product));
    let ar = archiver()?;
    run(
        Command::new(ar)
            .args(["--format=darwin", "rcs"])
            .arg(&path)
            .args(objects),
        crate::tr!("Creazione libreria statica con llvm-ar"),
    )?;
    ensure!(
        path.is_file(),
        crate::tr!("Archivio non prodotto per {}", target.name)
    );
    Ok(())
}
