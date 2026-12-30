//! Compile and link each target independently. Embed its own ad hoc entitlement request.
use super::super::sdk::{self, DeviceSdk, version};
use super::super::{darwin_ld, run, swift_command, tools};
use super::{
    project::{resolve, suffix, words},
    *,
};
use crate::MachO;
use apple_codesign::{SettingsScope, SigningSettings, UnifiedSigner};
use std::{env, process::Command};

fn linker() -> Result<Command> {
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

pub(super) fn device_sdk(plan: &Plan, sdk: Option<&Path>) -> Result<Option<DeviceSdk>> {
    let sdk = sdk
        .map(PathBuf::from)
        .or_else(|| env::var_os("SDKROOT").map(PathBuf::from))
        .map(std::path::absolute)
        .transpose()?;
    if let Some(path) = &sdk {
        let sdk = DeviceSdk::read(path)?;
        let release = &sdk.version;
        let supported = version(release)?;
        for target in plan.targets() {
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
pub(super) fn build(plan: &Plan, app: &Path, sdk: Option<&Path>) -> Result<()> {
    let sdk = device_sdk(plan, sdk)?;
    for target in plan.targets() {
        if sdk.is_none() && target.needs_sdk() {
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
        } else {
            products.to_owned()
        };
        compile_target(plan, lib, &dir, sdk.as_ref(), products, &mut packages)
            .with_context(|| crate::tr!("Libreria {}", lib.name))?;
        if plan.app.embedded_targets.contains(&lib.name) {
            ensure!(
                lib.dynamic_framework,
                crate::tr!("Solo i framework dinamici possono essere incorporati")
            );
            let folder = app.join("Frameworks");
            fs::create_dir_all(&folder)?;
            copy_bundle(
                &dir,
                &dir,
                &folder.join(format!("{}.framework", lib.product)),
            )?;
        }
    }
    for ext in &plan.extensions {
        let dir = app.join("PlugIns").join(format!("{}.appex", ext.product));
        compile_target(plan, ext, &dir, sdk.as_ref(), products, &mut packages)
            .with_context(|| crate::tr!("Estensione {}", ext.name))?;
    }
    compile_target(plan, &plan.app, app, sdk.as_ref(), products, &mut packages)
        .with_context(|| crate::tr!("App {}", plan.app.name))
}

fn scripts(target: &Target, dir: &Path, sdk: Option<&Path>, after: bool) -> Result<()> {
    for script in target.scripts.iter().filter(|s| s.after == after) {
        let mut cmd = resources::tool("XAPP_BUILD_SHELL")?;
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
            "IPHONEOS_DEPLOYMENT_TARGET",
            "PLATFORM_NAME",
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
    let output = dir.join(&target.product);
    let mut objects = Vec::new();
    scripts(target, dir, sdk, false)?;
    let assets = assets::compile(target, work.path())?;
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
        cmd.current_dir(root);
        cmd.arg("-target")
            .arg(format!("arm64-apple-ios{}", target.minimum));
        if let Some(sdk) = sdk {
            cmd.arg("-isysroot")
                .arg(sdk)
                .arg("-F")
                .arg(sdk.join("System/Library/Frameworks"));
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
    let mut link = if swift.is_empty() {
        if target.static_library {
            return archive(target, products, &objects);
        }

        let mut cmd = linker()?;
        let sdk_version = device
            .map(|s| s.version.as_str())
            .unwrap_or(&target.minimum);
        cmd.args([
            "-arch",
            "arm64",
            "-platform_version",
            "ios",
            &target.minimum,
            sdk_version,
        ]);
        if target.dynamic_framework {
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
            device.swift_link(&mut cmd, &target.minimum, false)?;
        }
        if target.dynamic_framework {
            let module = products.join(format!(
                "{}.swiftmodule",
                target.settings["PRODUCT_MODULE_NAME"]
            ));
            ensure!(!module.exists(), crate::tr!("Modulo Swift duplicato"));
            cmd.args(["-emit-library", "-emit-module", "-emit-module-path"])
                .arg(module);
        }
        cmd.arg("-I").arg(products);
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
            .arg(format!("arm64-apple-ios{}", target.minimum))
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
                "-Xlinker",
                "-rpath",
                "-Xlinker",
                "@executable_path/../../Frameworks",
            ]);
        }
        if let Some(header) = target.headers.get("SWIFT_OBJC_BRIDGING_HEADER") {
            cmd.arg("-import-objc-header").arg(header);
        }
        if let Some(flags) = target.flags.get("OTHER_SWIFT_FLAGS") {
            cmd.args(flags);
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
        if target.has_plugins() {
            // SwiftPM already compiled this module with its generated sources.
            cmd.arg("-emit-executable");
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
    if target.dynamic_framework {
        let id = format!("@rpath/{0}.framework/{0}", target.product);
        if target.swift() {
            link.args(["-Xlinker", "-install_name", "-Xlinker", &id]);
        } else {
            link.args(["-install_name", &id]);
        }
    }
    let linked_dynamic = deps.iter().any(|lib| lib.dynamic_framework);
    for lib in &deps {
        if lib.dynamic_framework {
            link.arg(
                products
                    .join(format!("{}.framework", lib.product))
                    .join(&lib.product),
            );
        } else {
            link.arg(products.join(format!("lib{}.a", lib.product)));
        }
    }
    if let Some(pm) = packages {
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
    if packages.is_some_and(|pm| !pm.dynamic.is_empty())
        || linked_dynamic
        || !target.framework_dirs.is_empty()
        || !target.embedded_frameworks.is_empty()
    {
        for runpath in [
            "@executable_path/Frameworks",
            "@executable_path/../../Frameworks",
        ]
        .into_iter()
        .take(if target.extension { 2 } else { 1 })
        {
            if target.swift() {
                link.args(["-Xlinker", "-rpath", "-Xlinker", runpath]);
            } else {
                link.args(["-rpath", runpath]);
            }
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
    let output = dir.join(&target.product);
    // Reject a compiler or Swift SDK that silently changed the deployment target.
    use goblin::mach::load_command::{CommandVariant, PLATFORM_IOS};
    let data = fs::read(&output)?;
    let macho = goblin::mach::MachO::parse(&data, 0)?;
    let expected = version(&target.minimum)?;
    ensure!(
        macho.header.cputype == goblin::mach::cputype::CPU_TYPE_ARM64
            && macho.header.filetype
                == if target.dynamic_framework {
                    goblin::mach::header::MH_DYLIB
                } else {
                    goblin::mach::header::MH_EXECUTE
                },
        crate::tr!("{}: eseguibile ARM64 atteso", target.name)
    );
    ensure!(
        macho.load_commands.iter().any(|cmd| match &cmd.command {
            CommandVariant::BuildVersion(v) => v.platform == PLATFORM_IOS && v.minos == expected,
            CommandVariant::VersionMinIphoneos(v) => v.version == expected,
            _ => false,
        }),
        crate::tr!(
            "{}: il Mach-O non corrisponde al target iOS {}",
            target.name,
            target.minimum
        )
    );
    let plist = dir.join("Info.plist");
    ensure!(!plist.exists(), crate::tr!("Nome di eseguibile riservato"));
    let mut info = target.info.clone();
    if let Some(artifacts) = assets {
        artifacts.install(dir, &mut info)?;
    }
    plist::to_file_binary(&plist, &info)?;
    for framework in &target.embedded_frameworks {
        embed(framework, dir)?;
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
            copy_bundle(src, src, &dest)?;
        } else {
            fs::copy(src, dest)?;
        }
    }

    scripts(target, dir, sdk, true)?;
    sign_binary(&output, &target.bundle_id, &target.entitlements)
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

pub(in crate::commands::build) fn embed(framework: &Path, dir: &Path) -> Result<()> {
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
        copy_bundle(framework, framework, &dest)?;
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
    let selected = project::framework::device_slice(&data)?;
    if selected.len() != data.len() {
        fs::write(binary, selected)?;
    }
    Ok(())
}

pub(super) fn copy_bundle(base: &Path, dir: &Path, to: &Path) -> Result<()> {
    fs::create_dir(to)?;
    for item in fs::read_dir(dir)? {
        let item = item?;
        let path = local(base, &item.path())?;
        ensure!(
            !item.file_type()?.is_symlink()
                && fs::canonicalize(&path)?.parent() == Some(&fs::canonicalize(dir)?),
            crate::tr!("Collegamento non consentito nella risorsa")
        );
        let dest = to.join(item.file_name());
        if path.is_dir() {
            copy_bundle(base, &path, &dest)?;
        } else {
            fs::copy(path, dest)?;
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
