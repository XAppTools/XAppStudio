//! Validate compiler options and apply per-file and target settings.
use super::*;

/// Only pass known compiler options. Reject tool loading, response files and output overrides.
fn compile_options(value: &str, swift: bool, blockers: &mut Vec<String>) -> Result<Vec<String>> {
    let mut args = words(value)?.into_iter();
    let mut result = Vec::new();
    while let Some(mut arg) = args.next() {
        if arg == "-D" || (!swift && arg == "-U") {
            arg.push_str(&args.next().context(crate::tr!("Macro mancante"))?);
        }
        let define = arg
            .strip_prefix("-D")
            .or_else(|| (!swift).then(|| arg.strip_prefix("-U")).flatten());
        let allowed = if let Some(def) = define {
            let key = def.split('=').next().unwrap_or("");
            !key.is_empty() && key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        } else if swift {
            matches!(
                arg.as_str(),
                "-warnings-as-errors"
                    | "-enable-testing"
                    | "-whole-module-optimization"
                    | "-O"
                    | "-Osize"
                    | "-Onone"
            )
        } else {
            matches!(
                arg.as_str(),
                "-fobjc-arc"
                    | "-fno-objc-arc"
                    | "-fblocks"
                    | "-fmodules"
                    | "-fno-exceptions"
                    | "-fexceptions"
                    | "-fno-rtti"
                    | "-frtti"
                    | "-fvisibility=hidden"
                    | "-fvisibility-inlines-hidden"
                    | "-ffast-math"
                    | "-fno-common"
                    | "-Os"
                    | "-Oz"
                    | "-O0"
                    | "-O1"
                    | "-O2"
                    | "-O3"
                    | "-g"
                    | "-w"
                    | "-pedantic"
            ) || (arg.starts_with("-W") && !arg.contains([',', '@', '/', '\\']))
        };
        if allowed {
            result.push(arg)
        } else {
            blockers.push(crate::tr!("Opzione di compilazione non supportata: {arg}",));
        }
    }
    Ok(result)
}
pub(super) fn add_flags(
    target: &mut Target,
    path: &Path,
    args: &str,
    blockers: &mut Vec<String>,
) -> Result<()> {
    if suffix(path) == "swift" {
        blockers.push(crate::tr!("Flag Swift specifici per {}", path.display()));
        return Ok(());
    }
    let args = compile_options(&expand(args, &target.settings)?, false, blockers)?;
    target.file_flags.insert(path.to_owned(), args);
    Ok(())
}
pub(super) fn flags(root: &Path, target: &mut Target, blockers: &mut Vec<String>) -> Result<()> {
    for k in ["OTHER_CFLAGS", "OTHER_CPLUSPLUSFLAGS", "OTHER_SWIFT_FLAGS"] {
        let options = compile_options(
            &resolve(&target.settings, k, "")?,
            k == "OTHER_SWIFT_FLAGS",
            blockers,
        )?;
        if !options.is_empty() {
            target.flags.insert(k.into(), options);
        }
    }
    // Tokenize before expanding SRCROOT so spaces in the project path stay inside one argument.
    for key in [
        "HEADER_SEARCH_PATHS",
        "USER_HEADER_SEARCH_PATHS",
        "FRAMEWORK_SEARCH_PATHS",
        "LIBRARY_SEARCH_PATHS",
    ] {
        let Some(raw) = target.settings.get(key) else {
            continue;
        };
        for part in words(raw)? {
            let path = expand(&part, &target.settings)?;
            if path.is_empty() {
                continue;
            }
            let sdk = target
                .settings
                .get("SDKROOT")
                .map(Path::new)
                .filter(|sdk| target.destination.mac() && sdk.is_absolute() && sdk.is_dir());
            let base = sdk
                .filter(|sdk| Path::new(&path).starts_with(sdk))
                .unwrap_or(root);
            let dir = local(base, Path::new(&path)).with_context(|| format!("{key}: {path}"))?;
            ensure!(
                dir.is_dir(),
                crate::tr!("Cartella attesa per {key}: {path}",)
            );
            match key {
                "FRAMEWORK_SEARCH_PATHS" => target.framework_dirs.push(dir),
                "LIBRARY_SEARCH_PATHS" => target.library_dirs.push(dir),
                _ => target.include_dirs.push(dir),
            }
        }
    }
    for k in ["SWIFT_OBJC_BRIDGING_HEADER", "GCC_PREFIX_HEADER"] {
        let header = resolve(&target.settings, k, "")?;
        if !header.is_empty() {
            target
                .headers
                .insert(k.into(), local(root, Path::new(&header))?);
        }
    }
    if target.destination.mac() && target.dynamic_framework {
        let module_map = resolve(&target.settings, "MODULEMAP_FILE", "")?;
        if !module_map.is_empty() {
            let source = local(root, Path::new(&module_map))?;
            ensure!(source.is_file(), "MODULEMAP_FILE must name a file");
            target
                .framework_files
                .insert(PathBuf::from("Modules/module.modulemap"), source);
        }
    }
    let mut opts = words(&resolve(&target.settings, "OTHER_LDFLAGS", "")?)?.into_iter();
    let mut link = vec![];
    while let Some(arg) = opts.next() {
        match arg.as_str() {
            "-framework" => {
                let fw = opts
                    .next()
                    .context(crate::tr!("Nome del framework mancante"))?;
                file_name(&fw)?;
                target.frameworks.insert(fw);
            }
            "-weak_framework" => {
                let fw = opts
                    .next()
                    .context(crate::tr!("Nome del framework mancante"))?;
                file_name(&fw)?;
                link.extend([arg, fw]);
            }
            "-ObjC" | "-all_load" | "-dead_strip" | "-no_deduplicate" => link.push(arg),
            _ if arg.starts_with("-l")
                && arg.len() > 2
                && arg[2..]
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(&c)) =>
            {
                link.push(arg)
            }
            _ => blockers.push(crate::tr!("Opzione linker non supportata: {arg}",)),
        }
    }
    if !link.is_empty() {
        target.flags.insert("OTHER_LDFLAGS".into(), link);
    }
    if target.destination.mac()
        && let Some(paths) = target.settings.get("LD_RUNPATH_SEARCH_PATHS")
    {
        let mut runpaths = Vec::new();
        for path in words(paths)? {
            let path = expand(&path, &target.settings)?;
            if path.is_empty() {
                continue;
            }
            if path.starts_with("@executable_path/")
                || path.starts_with("@loader_path/")
                || matches!(
                    path.as_str(),
                    "@executable_path" | "@loader_path" | "/usr/lib/swift"
                )
            {
                if !runpaths.contains(&path) {
                    runpaths.push(path);
                }
            } else {
                blockers.push(format!(
                    "{}: non-portable LD_RUNPATH_SEARCH_PATHS entry {path}",
                    target.name
                ));
            }
        }
        if !runpaths.is_empty() {
            target
                .flags
                .insert("LD_RUNPATH_SEARCH_PATHS".into(), runpaths);
        }
    }
    Ok(())
}
