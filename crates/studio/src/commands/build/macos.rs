//! Unsigned Mach-O app bundles for an explicitly selected desktop SDK.
use super::*;
use anyhow::bail;
use goblin::mach::{
    self,
    load_command::{CommandVariant, LC_CODE_SIGNATURE, PLATFORM_MACOS},
};
use serde_json::Value;
use std::io::Read;

pub(super) fn build(
    input: &Path,
    sdk_path: &Path,
    dest: &Path,
    bundle: &str,
    arch: &str,
    minimum: &str,
) -> Result<Value> {
    let dest = path::absolute(dest)?;
    ensure!(
        dest.extension().is_some_and(|s| s == "app") && !dest.try_exists()?,
        "Choose a new .app destination"
    );
    let name = dest
        .file_stem()
        .and_then(|s| s.to_str())
        .context("Invalid app name")?;
    xcode::file_name(name)?;
    ensure!(
        bundle
            .split('.')
            .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')),
        "Invalid bundle identifier"
    );
    let destination = match arch {
        "arm64" => Destination::ArmMac,
        "x86_64" => Destination::IntelMac,
        _ => anyhow::bail!("Choose arm64 or x86_64"),
    };
    let selected = sdk::locate_for(sdk_path, destination)?;
    selected.validate_minimum(destination, minimum)?;
    let sdk::DeviceSdk { root: sdk, version } = selected;
    let input = path::absolute(input)?;
    let triple = format!("{arch}-apple-macosx{minimum}");
    let stage = tempfile::tempdir_in(dest.parent().context("Missing parent")?)?;
    let app = stage.path().join("Product.app");
    let contents = app.join("Contents");
    let bin = contents.join("MacOS").join(name);
    fs::create_dir_all(contents.join("MacOS"))?;
    fs::create_dir(contents.join("Resources"))?;
    let mut link = xcode::linker()?;
    link.args([
        "-arch",
        arch,
        "-platform_version",
        "macos",
        minimum,
        &version,
        "-no_adhoc_codesign",
        "-syslibroot",
    ])
    .arg(&sdk)
    .arg("-o")
    .arg(&bin);
    let mut swift = vec![];
    let files = if input.is_dir() {
        let mut files = vec![];
        for item in fs::read_dir(&input)? {
            let item = item?;
            if item.file_type()?.is_file() && item.file_name() != "Package.swift" {
                files.push(item.path());
            }
        }
        files.sort();
        files
    } else {
        vec![input]
    };
    let mut count = 0;
    for (i, file) in files.iter().enumerate() {
        let ext = file.extension().and_then(|s| s.to_str()).unwrap_or("");
        if ext == "swift" {
            swift.push(file);
            continue;
        }
        if !matches!(ext, "c" | "m" | "mm" | "cc" | "cpp" | "cxx") {
            continue;
        }
        let obj = stage.path().join(format!("{i}.o"));
        let mut cc = Command::new(tools::llvm("XAPP_CC", "clang")?);
        cc.env_remove("SDKROOT")
            .args(["-target", &triple, "-isysroot"])
            .arg(&sdk)
            .arg("-c")
            .arg(file)
            .arg("-o")
            .arg(&obj);
        if matches!(ext, "m" | "mm") {
            cc.args(["-fobjc-arc", "-fblocks"]);
            link.args(["-lobjc", "-framework", "AppKit"]);
        }
        if matches!(ext, "mm" | "cc" | "cpp" | "cxx") {
            link.arg("-lc++");
        }
        run(&mut cc, "macOS Clang")?;
        link.arg(obj);
        count += 1;
    }
    ensure!(
        count > 0 || !swift.is_empty(),
        "Choose C, C++, Objective-C or Swift sources"
    );
    if !swift.is_empty() {
        let obj = stage.path().join("Swift.o");
        let mut cmd = swift_command(false)?;
        xcode::swift_plugins(&mut cmd, false)?;
        cmd.args(["-target", &triple, "-sdk"]).arg(&sdk).args([
            "-whole-module-optimization",
            "-emit-object",
            "-module-name",
            "Application",
        ]);
        if !swift
            .iter()
            .any(|s| s.file_name().is_some_and(|s| s == "main.swift"))
        {
            cmd.arg("-parse-as-library");
        }
        sdk::configure(&mut cmd, &sdk, false);
        if let Some(resources) = sdk::resources(&sdk) {
            link.arg("-L").arg(resources.join("macosx"));
        }
        run(cmd.args(swift).arg("-o").arg(&obj), "macOS Swift")?;
        link.arg(obj)
            .arg("-L")
            .arg(sdk.join("usr/lib/swift"))
            .arg("-lswiftCore")
            .args(["-rpath", "/usr/lib/swift"]);
    }
    run(link.arg("-lSystem"), "macOS ld64")?;
    verify(&bin, destination.cpu(), minimum)?;
    plist::to_file_xml(
        contents.join("Info.plist"),
        &json!({"CFBundleExecutable":name,"CFBundleName":name,"CFBundleIdentifier":bundle,"CFBundlePackageType":"APPL","CFBundleVersion":"1","CFBundleShortVersionString":"1.0","CFBundleSupportedPlatforms":["MacOSX"],"LSMinimumSystemVersion":minimum}),
    )?;
    tempfile::TempPath::try_from_path(app)?.persist_noclobber(&dest)?;
    Ok(json!({"output":dest,"triple":triple,"signed":false}))
}

pub(super) fn verify(bin: &Path, cpu: u32, minimum: &str) -> Result<()> {
    let expected = sdk::version(minimum)?;
    let bytes = fs::read(bin)?;
    let binary = mach::MachO::parse(&bytes, 0)?;
    ensure!(binary.header.cputype==cpu && binary.header.filetype==mach::header::MH_EXECUTE && binary.load_commands.iter().all(|c|c.command.cmd()!=LC_CODE_SIGNATURE) && binary.load_commands.iter().any(|c|matches!(&c.command,CommandVariant::BuildVersion(v) if v.platform==PLATFORM_MACOS && v.minos==expected) || matches!(&c.command, CommandVariant::VersionMinMacosx(v) if v.version == expected)),"Expected an unsigned macOS executable");
    validate_load_paths(&bytes, Some(minimum))?;
    Ok(())
}

pub(super) fn validate_load_paths(data: &[u8], minimum: Option<&str>) -> Result<()> {
    let binary = mach::MachO::parse(data, 0)?;
    if let Some(minimum) = minimum {
        let expected = sdk::version(minimum)?;
        ensure!(
            binary
                .load_commands
                .iter()
                .any(|command| match &command.command {
                    CommandVariant::BuildVersion(v) =>
                        v.platform == PLATFORM_MACOS && v.minos <= expected,
                    CommandVariant::VersionMinMacosx(v) => v.version <= expected,
                    _ => false,
                }),
            "Mach-O requires a newer macOS deployment target than {minimum}"
        );
    }
    let allowed = |path: &str| {
        path.starts_with("/usr/lib/")
            || path.starts_with("/System/Library/")
            || path.starts_with("@rpath/")
            || path.starts_with("@loader_path/")
            || path.starts_with("@executable_path/")
            || matches!(path, "@loader_path" | "@executable_path" | "/usr/lib")
    };
    for path in binary
        .name
        .into_iter()
        .chain(binary.libs.into_iter().skip(1))
        .chain(binary.rpaths)
    {
        ensure!(
            allowed(path),
            "Non-portable Mach-O install name or runtime search path: {path}"
        );
    }
    Ok(())
}

fn macho_magic(path: &Path) -> Result<Option<[u8; 4]>> {
    let mut file = fs::File::open(path)?;
    if file.metadata()?.len() < 4 {
        return Ok(None);
    }
    let mut magic = [0; 4];
    file.read_exact(&mut magic)?;
    if matches!(
        magic,
        [0xcf, 0xfa, 0xed, 0xfe]
            | [0xfe, 0xed, 0xfa, 0xcf]
            | [0xce, 0xfa, 0xed, 0xfe]
            | [0xfe, 0xed, 0xfa, 0xce]
            | [0xca, 0xfe, 0xba, 0xbe]
            | [0xca, 0xfe, 0xba, 0xbf]
    ) {
        Ok(Some(magic))
    } else {
        Ok(None)
    }
}

/// Verify Mach-O code copied by resource and framework phases as well as linked targets.
pub(super) fn validate_bundle_code(
    app: &Path,
    destination: Destination,
    minimum: &str,
) -> Result<()> {
    fn walk(base: &Path, dir: &Path, destination: Destination, minimum: &str) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                ensure!(
                    path.canonicalize()?.starts_with(base),
                    "Bundle symlink escapes the application: {}",
                    path.display()
                );
            } else if kind.is_dir() {
                walk(base, &path, destination, minimum)?;
            } else if kind.is_file() && macho_magic(&path)?.is_some() {
                let bytes = fs::read(&path)?;
                let mut found = false;
                let file = apple_codesign::MachFile::parse(&bytes)?;
                ensure!(
                    !file.has_archive_slices(),
                    "Embedded executable contains a static archive slice: {}",
                    path.display()
                );
                for slice in file.iter_macho() {
                    let binary = &slice.macho;
                    ensure!(binary.is_64 && matches!(binary.header.cputype, mach::cputype::CPU_TYPE_ARM64 | mach::cputype::CPU_TYPE_X86_64) && binary.load_commands.iter().any(|c| matches!(&c.command, CommandVariant::BuildVersion(v) if v.platform == PLATFORM_MACOS) || matches!(&c.command, CommandVariant::VersionMinMacosx(_))), "Embedded code is not macOS Mach-O: {}", path.display());
                    if binary.header.cputype == destination.cpu() {
                        found = true;
                    }
                    validate_load_paths(slice.data, Some(minimum))
                        .with_context(|| path.display().to_string())?;
                }
                ensure!(
                    found,
                    "Embedded code has no {} slice: {}",
                    destination.arch(),
                    path.display()
                );
            }
        }
        Ok(())
    }
    walk(&app.canonicalize()?, app, destination, minimum)
}

/// Merge complete, independently built desktop bundles before signing or publication.
pub(super) fn merge_universal(arm: &Path, intel: &Path) -> Result<()> {
    let entries = |dir: &Path| -> Result<std::collections::BTreeSet<std::ffi::OsString>> {
        Ok(fs::read_dir(dir)?
            .map(|e| e.map(|e| e.file_name()))
            .collect::<std::io::Result<_>>()?)
    };
    let names = entries(arm)?;
    let intel_names = entries(intel)?;
    if arm.extension().is_some_and(|ext| ext == "swiftmodule") {
        for name in intel_names.difference(&names) {
            let text = name.to_str().context("Invalid Swift module file name")?;
            ensure!(
                text.starts_with("x86_64-apple-macos.")
                    && names.contains(std::ffi::OsStr::new(&text.replacen("x86_64-", "arm64-", 1)))
                    && intel.join(name).symlink_metadata()?.is_file(),
                "Missing ARM64 counterpart for Swift module {text}"
            );
            fs::copy(intel.join(name), arm.join(name))?;
        }
        for name in names.difference(&intel_names) {
            let text = name.to_str().context("Invalid Swift module file name")?;
            ensure!(
                text.starts_with("arm64-apple-macos.")
                    && intel_names
                        .contains(std::ffi::OsStr::new(&text.replacen("arm64-", "x86_64-", 1))),
                "Missing Intel counterpart for Swift module {text}"
            );
        }
    } else {
        ensure!(
            names == intel_names,
            "Architecture-specific bundle contents differ at {}",
            arm.display()
        );
    }
    for name in names.intersection(&intel_names) {
        let a = arm.join(&name);
        let b = intel.join(&name);
        let a_meta = a.symlink_metadata()?;
        let b_meta = b.symlink_metadata()?;
        if a_meta.is_dir() && b_meta.is_dir() {
            merge_universal(&a, &b)?;
        } else if a_meta.is_file() && b_meta.is_file() {
            if macho_magic(&a)?.is_some() || macho_magic(&b)?.is_some() {
                let a_data = fs::read(&a)?;
                let b_data = fs::read(&b)?;
                if apple_codesign::universal_slices(&a_data)?.is_some() {
                    ensure!(
                        a_data == b_data,
                        "Prebuilt universal binary differs at {}",
                        a.display()
                    );
                    // The per-architecture bundle checks already validated the required slices.
                    continue;
                }
                let validate = |data: &[u8], cpu| -> Result<u32> {
                    let bin = mach::MachO::parse(data, 0)?;
                    ensure!(bin.header.cputype == cpu && bin.load_commands.iter().any(|c| matches!(&c.command, CommandVariant::BuildVersion(v) if v.platform == PLATFORM_MACOS) || matches!(&c.command, CommandVariant::VersionMinMacosx(_))),
                        "Expected a macOS architecture slice at {}", a.display());
                    ensure!(
                        bin.load_commands
                            .iter()
                            .all(|c| c.command.cmd() != LC_CODE_SIGNATURE),
                        "Remove existing signatures before universal assembly: {}",
                        a.display()
                    );
                    Ok(bin.header.filetype)
                };
                ensure!(
                    validate(&a_data, mach::cputype::CPU_TYPE_ARM64)?
                        == validate(&b_data, mach::cputype::CPU_TYPE_X86_64)?,
                    "Mach-O slice types differ at {}",
                    a.display()
                );
                let mut file = fs::File::create(&a)?;
                apple_codesign::create_universal_macho(
                    &mut file,
                    [a_data.as_slice(), b_data.as_slice()].into_iter(),
                )?;
                drop(file);
                let data = fs::read(&a)?;
                let arches = apple_codesign::universal_slices(&data)?
                    .context("Universal output missing FAT header")?;
                ensure!(
                    arches.len() == 2 && arches[0].data == a_data && arches[1].data == b_data,
                    "Universal output failed slice verification: {}",
                    a.display()
                );
            } else {
                ensure!(
                    a_meta.len() == b_meta.len(),
                    "Architecture-dependent resource differs at {}",
                    a.display()
                );
                let (mut a_file, mut b_file) = (fs::File::open(&a)?, fs::File::open(&b)?);
                let (mut a_buffer, mut b_buffer) = (vec![0; 64 * 1024], vec![0; 64 * 1024]);
                let mut remaining = a_meta.len();
                while remaining > 0 {
                    let size = remaining.min(a_buffer.len() as u64) as usize;
                    a_file.read_exact(&mut a_buffer[..size])?;
                    b_file.read_exact(&mut b_buffer[..size])?;
                    ensure!(
                        a_buffer[..size] == b_buffer[..size],
                        "Architecture-dependent resource differs at {}",
                        a.display()
                    );
                    remaining -= size as u64;
                }
            }
        } else if a_meta.file_type().is_symlink() && b_meta.file_type().is_symlink() {
            ensure!(
                fs::read_link(&a)? == fs::read_link(&b)?,
                "Architecture-specific symlinks differ at {}",
                a.display()
            );
        } else {
            bail!(
                "Architecture-specific bundle entry types differ at {}",
                a.display()
            );
        }
    }
    Ok(())
}
