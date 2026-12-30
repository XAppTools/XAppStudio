//! Publish only freshly built, structurally valid device archives.
use super::Product;
use crate::commands::entitlements;
use crate::{Package, PlistInfoTrait};
use anyhow::{Context, Result, ensure};
use goblin::mach::{
    self,
    load_command::{CommandVariant, PLATFORM_IOS},
};
use std::{
    fs,
    path::{self, Path},
};

/// Check the app and each extension before making a new IPA available.
fn validate(path: &Path) -> Result<()> {
    let package = Package::new(path.to_owned()).context(crate::tr!("IPA non leggibile"))?;
    let _stage = entitlements::Stage(&package);
    let bundle = package.get_package_bundle()?;
    entitlements::read(&bundle, false, false)?;
    for item in bundle
        .collect_bundles_sorted()?
        .into_iter()
        .filter(|b| b.bundle_type().should_have_entitlements())
    {
        let name = item
            .get_executable()
            .context(crate::tr!("Eseguibile mancante"))?;
        let data = fs::read(item.bundle_dir().join(&name))?;
        let binary = mach::MachO::parse(&data, 0)?;
        ensure!(
            binary.header.cputype == mach::cputype::CPU_TYPE_ARM64
                && binary.header.filetype == mach::header::MH_EXECUTE
                && binary.load_commands.iter().any(|c| match &c.command {
                    CommandVariant::BuildVersion(v) => v.platform == PLATFORM_IOS,
                    CommandVariant::VersionMinIphoneos(_) => true,
                    _ => false,
                }),
            crate::tr!("{name} non è un eseguibile ARM64 per iPhone",)
        );
    }
    Ok(())
}

pub(super) fn publish(
    root: &Path,
    out: Option<&Path>,
    bundle: bool,
    produce: impl FnOnce(&Path) -> Result<()>,
) -> Result<Product> {
    let dest = out.map(path::absolute).transpose()?;
    let dir = if let Some(file) = &dest {
        ensure!(
            file.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("ipa"))
                && !file.try_exists()?,
            crate::tr!("Indica una nuova destinazione .ipa")
        );
        file.parent()
            .context(crate::tr!("Cartella di destinazione mancante"))?
            .to_owned()
    } else {
        let dir = root.join("artifacts");
        fs::create_dir_all(&dir)?;
        dir
    };
    let stage = tempfile::Builder::new().prefix("build-").tempdir_in(&dir)?;
    let requested = if bundle {
        let payload = stage.path().join("Payload");
        fs::create_dir(&payload)?;
        payload.join("App.app")
    } else {
        stage.path().join("output.ipa")
    };
    produce(&requested)?;
    let meta = fs::symlink_metadata(&requested).context(crate::tr!(
        "Il compilatore non ha prodotto il percorso richiesto"
    ))?;
    ensure!(
        !meta.is_symlink()
            && (if bundle {
                meta.is_dir()
            } else {
                meta.is_file()
            }),
        crate::tr!("Destinazione di build non valida")
    );
    let ipa = if bundle {
        Package::archive_payload(stage.path())?
    } else {
        requested
    };
    validate(&ipa)?;
    let path = dest.unwrap_or_else(|| stage.path().with_extension("ipa"));
    tempfile::TempPath::try_from_path(ipa)?.persist_noclobber(&path)?;
    Ok(Product { kind: "ipa", path })
}
