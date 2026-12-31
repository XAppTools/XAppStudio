//! Select the physical destination library from a local XCFramework.
use super::*;

pub(in crate::commands::build) fn platform_library(
    container: &Path,
    destination: Destination,
) -> Result<(PathBuf, Option<PathBuf>)> {
    let mut headers = None;
    let library = if suffix(container) == "xcframework" {
        let metadata = Value::from_file(local(container, Path::new("Info.plist"))?)?
            .into_dictionary()
            .context(crate::tr!("Info.plist XCFramework non valido"))?;
        let mut selected = None;
        for entry in metadata
            .get("AvailableLibraries")
            .and_then(Value::as_array)
            .context(crate::tr!("AvailableLibraries mancante"))?
        {
            let entry = entry
                .as_dictionary()
                .context(crate::tr!("Elemento XCFramework non valido"))?;
            if scalar(entry, "SupportedPlatform")? == destination.family()
                && entry
                    .get("SupportedPlatformVariant")
                    .and_then(Value::as_string)
                    == destination.simulator().then_some("simulator")
                && array(entry, "SupportedArchitectures")?.contains(&destination.arch())
            {
                ensure!(
                    selected.replace(entry).is_none(),
                    if destination == Destination::Device {
                        crate::tr!("Più librerie iOS ARM64 nello stesso XCFramework").to_owned()
                    } else {
                        crate::tr!(
                            "Più librerie per {} ({}) nello stesso XCFramework",
                            destination.sdk(),
                            destination.arch()
                        )
                    }
                );
            }
        }
        let entry = selected.with_context(|| {
            if destination == Destination::Device {
                crate::tr!(
                    "{} non contiene una libreria ARM64 per iPhone",
                    container.display()
                )
            } else {
                crate::tr!(
                    "{} non contiene una libreria per {} ({})",
                    container.display(),
                    destination.sdk(),
                    destination.arch()
                )
            }
        })?;
        let identifier = scalar(entry, "LibraryIdentifier")?;
        file_name(&identifier)?;
        let base = local(container, Path::new(&identifier))?;
        if let Some(p) = entry.get("HeadersPath").and_then(Value::as_string) {
            headers = Some(local(&base, Path::new(p))?);
        }
        local(&base, Path::new(&scalar(entry, "LibraryPath")?))?
    } else {
        container.to_owned()
    };
    Ok((library, headers))
}

pub(super) fn select(container: &Path, target: &mut Target, embed: bool) -> Result<()> {
    let (library, headers) = platform_library(container, target.destination)?;
    let binary = match suffix(&library) {
        "a" if !embed => {
            if target.destination.mac() {
                crate::commands::build::verify_archive(&library, target.destination)?;
            }
            library.clone()
        }
        "dylib" => {
            if target.destination.mac() {
                let data = fs::read(&library)?;
                super::super::super::macos::validate_load_paths(
                    slice(&data, target.destination)?,
                    Some(&target.minimum),
                )?;
            } else {
                validate(&library, target.destination)?;
            }
            if embed {
                target.embedded_frameworks.insert(library);
                return Ok(());
            }
            library.clone()
        }
        "framework" => {
            let name = library
                .file_stem()
                .context(crate::tr!("Nome del framework mancante"))?;
            let binary = local(&library, Path::new(name))?;
            if embed {
                validate(&binary, target.destination)?;
                target.embedded_frameworks.insert(library);
                return Ok(());
            }
            if target.destination.mac() {
                let data = fs::read(&binary)?;
                let selected = target.destination.select_slice(&data)?;
                if selected.starts_with(b"!<arch>\n") {
                    crate::commands::build::verify_archive_bytes(&data, target.destination)?;
                } else {
                    super::super::super::macos::validate_load_paths(
                        slice(&data, target.destination)?,
                        Some(&target.minimum),
                    )?;
                }
            }
            target.framework_dirs.push(
                library
                    .parent()
                    .context(crate::tr!("Cartella framework assente"))?
                    .to_owned(),
            );
            binary
        }
        _ => bail!(crate::tr!(
            "Libreria non supportata per questa fase: {}",
            library.display()
        )),
    };
    if let Some(path) = headers {
        ensure!(path.is_dir(), crate::tr!("Cartella HeadersPath assente"));
        target.include_dirs.push(path);
    }
    target.libraries.insert(binary);
    Ok(())
}

pub(in super::super) fn validate(binary: &Path, destination: Destination) -> Result<()> {
    slice(&fs::read(binary)?, destination)?;
    Ok(())
}

pub(in super::super) fn slice(data: &[u8], destination: Destination) -> Result<&[u8]> {
    use goblin::mach::{MachO, header::MH_DYLIB, load_command::CommandVariant};
    let selected = destination.select_slice(data)?;
    let macho = MachO::parse(selected, 0).with_context(|| {
        if destination == Destination::Device {
            crate::tr!("Il framework da incorporare richiede una libreria dinamica ARM64")
                .to_owned()
        } else {
            crate::tr!(
                "Il framework da incorporare richiede una libreria dinamica per {} ({})",
                destination.sdk(),
                destination.arch()
            )
        }
    })?;
    let platform = macho.load_commands.iter().any(|c| match &c.command {
        CommandVariant::BuildVersion(v) => v.platform == destination.platform(),
        CommandVariant::VersionMinIphoneos(_) => destination == Destination::Device,
        CommandVariant::VersionMinMacosx(_) => destination.mac(),
        _ => false,
    });
    ensure!(
        macho.header.filetype == MH_DYLIB && macho.header.cputype == destination.cpu() && platform,
        if destination == Destination::Device {
            crate::tr!("Framework dinamico non compatibile con iPhone").to_owned()
        } else {
            crate::tr!(
                "Framework dinamico non compatibile con {} ({})",
                destination.sdk(),
                destination.arch()
            )
        }
    );
    if destination.mac() {
        ensure!(
            macho.header.cpusubtype & 0x00ff_ffff
                == if destination.arch() == "arm64" { 0 } else { 3 },
            "Mach-O CPU subtype is incompatible with {}",
            destination.arch()
        );
    }
    Ok(selected)
}
