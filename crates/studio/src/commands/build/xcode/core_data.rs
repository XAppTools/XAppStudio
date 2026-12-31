//! Compile Core Data models into binary keyed archives.
// Model, archive and version logic adapted from Paron. See core_data/LICENSE-Paron.
mod archive;
mod hash;
mod model;
mod predicate;
mod xml;

use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use plist::{Dictionary, Value};
use std::{fs, path::Path};
use unicode_normalization::UnicodeNormalization;

fn regular(path: &Path, dir: bool) -> Result<bool> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            meta.file_attributes() & 0x400 == 0,
            "Core Data reparse point: {}",
            path.display()
        );
    }
    ensure!(
        if dir { meta.is_dir() } else { meta.is_file() },
        "Invalid Core Data path: {}",
        path.display()
    );
    Ok(true)
}
fn load(path: &Path, module: &str) -> Result<model::Model> {
    ensure!(regular(path, true)?, "Missing model directory");
    let file = path.join("contents");
    ensure!(regular(&file, false)?, "Missing {}", file.display());
    let model =
        model::Model::read(&fs::read_to_string(&file)?, module).map_err(anyhow::Error::msg)?;
    for warning in &model.warnings {
        eprintln!(
            "{}:{}: warning: {}",
            path.display(),
            warning.place,
            warning.message
        );
    }
    Ok(model)
}

fn write(path: &Path, value: Value) -> Result<()> {
    let mut f = fs::File::create_new(path)?;
    value.to_writer_binary(&mut f)?;
    Ok(())
}

pub(super) fn compile(source: &Path, out: &Path, module: &str) -> Result<()> {
    ensure!(
        !out.try_exists()?,
        "Resource already exists: {}",
        out.display()
    );
    let parent = out.parent().context("Missing resource directory")?;
    let stage = tempfile::tempdir_in(parent)?;
    let product = stage.path().join("model");
    if source.extension().is_some_and(|ext| ext == "xcdatamodel") {
        write(&product, archive::write(&load(source, module)?))?;
    } else {
        ensure!(regular(source, true)?, "Missing model bundle");
        let mut versions = Vec::new();
        for entry in fs::read_dir(source)? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "xcdatamodel") {
                let name = path
                    .file_stem()
                    .and_then(|v| v.to_str())
                    .context("Non-UTF8 model version")?;
                versions.push((name.to_owned(), path));
            }
        }
        ensure!(
            !versions.is_empty(),
            "No .xcdatamodel versions in {}",
            source.display()
        );
        versions.sort_by_cached_key(|(name, _)| model::as_in_finder(name));
        let mut info = Dictionary::new();
        let current = source.join(".xccurrentversion");
        if regular(&current, false)? {
            let plist = Value::from_file(current)?;
            let selected = plist
                .as_dictionary()
                .and_then(|d| d.get("_XCCurrentVersionName"))
                .and_then(Value::as_string)
                .context("Invalid _XCCurrentVersionName")?;
            let key = selected.nfc().collect::<String>().to_lowercase();
            let (name, _) = versions
                .iter()
                .find(|(n, _)| {
                    format!("{n}.xcdatamodel")
                        .nfc()
                        .collect::<String>()
                        .to_lowercase()
                        == key
                })
                .context("Unknown current Core Data version")?;
            info.insert(
                "NSManagedObjectModel_CurrentVersionName".into(),
                Value::String(name.clone()),
            );
        }
        fs::create_dir(&product)?;
        let mut hashes = Dictionary::new();
        let mut checksums = Dictionary::new();
        for (name, path) in versions {
            let m = load(&path, module).with_context(|| path.display().to_string())?;
            let normalized: String = name.nfd().collect();
            write(
                &product.join(format!("{normalized}.mom")),
                archive::write(&m),
            )?;
            if m.entities.iter().flat_map(|e| &e.properties).any(
                |p| matches!(&p.content,model::Content::Attribute(a) if a.derivation.is_some()),
            ) {
                // Core Data can compute these at load time. Never publish an ordinary
                // attribute hash for a derivation expression.
                eprintln!(
                    "{}: warning: Core Data will compute derived model hashes at load time",
                    path.display()
                );
                continue;
            }
            let (version, checksum) = hash::version(&m);
            let entities = m
                .entities
                .iter()
                .zip(version)
                .map(|(e, hash)| (e.name.clone(), Value::Data(hash.to_vec())))
                .collect();
            hashes.insert(name.clone(), Value::Dictionary(entities));
            checksums.insert(name, Value::String(STANDARD.encode(checksum)));
        }
        if !checksums.is_empty() {
            info.insert(
                "NSManagedObjectModel_VersionChecksums".into(),
                Value::Dictionary(checksums),
            );
            info.insert(
                "NSManagedObjectModel_VersionHashes".into(),
                Value::Dictionary(hashes),
            );
        }
        write(&product.join("VersionInfo.plist"), Value::Dictionary(info))?;
    }
    fs::rename(product, out)?;
    Ok(())
}

#[cfg(test)]
mod tests;
