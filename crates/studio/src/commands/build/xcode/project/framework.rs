//! Select the physical iPhone library from a local XCFramework.
use super::*;

pub(in crate::commands::build) fn device_library(
    container: &Path,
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
            if scalar(entry, "SupportedPlatform")? == "ios"
                && !entry.contains_key("SupportedPlatformVariant")
                && array(entry, "SupportedArchitectures")?.contains(&"arm64")
            {
                ensure!(
                    selected.replace(entry).is_none(),
                    crate::tr!("Più librerie iOS ARM64 nello stesso XCFramework")
                );
            }
        }
        let entry = selected.with_context(|| {
            crate::tr!(
                "{} non contiene una libreria ARM64 per iPhone",
                container.display()
            )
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
    let (library, headers) = device_library(container)?;
    let binary = match suffix(&library) {
        "a" if !embed => library.clone(),
        "dylib" => {
            validate(&library)?;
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
                validate(&binary)?;
                target.embedded_frameworks.insert(library);
                return Ok(());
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

pub(in super::super) fn validate(binary: &Path) -> Result<()> {
    device_slice(&fs::read(binary)?)?;
    Ok(())
}

pub(in super::super) fn device_slice(data: &[u8]) -> Result<&[u8]> {
    use goblin::mach::{
        Mach, MachO,
        cputype::CPU_TYPE_ARM64,
        header::MH_DYLIB,
        load_command::{CommandVariant, PLATFORM_IOS},
    };
    let (macho, selected) = match Mach::parse(data).context(crate::tr!(
        "Il framework da incorporare richiede una libreria dinamica ARM64"
    ))? {
        Mach::Binary(binary) => (binary, data),
        Mach::Fat(container) => {
            let mut selected = None;
            for entry in container.iter_arches() {
                let entry = entry?;
                if entry.cputype == CPU_TYPE_ARM64 && entry.cpusubtype & 0x00ff_ffff == 0 {
                    ensure!(
                        selected.is_none(),
                        crate::tr!("Più sezioni ARM64 nel framework")
                    );
                    selected = Some(entry.slice(data));
                }
            }
            let slice = selected.context(crate::tr!("Nessuna sezione ARM64 per iPhone"))?;
            (MachO::parse(slice, 0)?, slice)
        }
    };
    let ios = macho.load_commands.iter().any(|c| match &c.command {
        CommandVariant::BuildVersion(v) => v.platform == PLATFORM_IOS,
        CommandVariant::VersionMinIphoneos(_) => true,
        _ => false,
    });
    ensure!(
        macho.header.filetype == MH_DYLIB && macho.header.cputype == CPU_TYPE_ARM64 && ios,
        crate::tr!("Framework dinamico non compatibile con iPhone")
    );
    Ok(selected)
}
