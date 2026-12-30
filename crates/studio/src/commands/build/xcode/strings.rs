//! Convert plain Xcode string catalog translations to binary .strings tables.
use super::*;
use serde_json::Value as Json;

pub(super) fn tables(path: &Path) -> Result<BTreeMap<String, Dictionary>> {
    let input: Json = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(
        matches!(input["version"].as_str(), Some("1.0" | "1.1")),
        crate::tr!("Versione .xcstrings non supportata")
    );
    let source = input["sourceLanguage"]
        .as_str()
        .context(crate::tr!("sourceLanguage assente"))?;
    let mut tables = BTreeMap::<String, Dictionary>::new();
    for (key, entry) in input["strings"]
        .as_object()
        .context(crate::tr!("Campo strings assente"))?
    {
        if entry["shouldTranslate"] == false {
            continue;
        }
        tables
            .entry(source.into())
            .or_default()
            .insert(key.clone(), key.clone().into());
        if let Some(translations) = entry.get("localizations") {
            for (locale, item) in translations
                .as_object()
                .context(crate::tr!("Localizzazioni non valide"))?
            {
                ensure!(
                    item.get("variations").is_none() && item.get("substitutions").is_none(),
                    crate::tr!("Varianti o sostituzioni non supportate per {key}",)
                );
                let value = item["stringUnit"]["value"]
                    .as_str()
                    .with_context(|| crate::tr!("Traduzione assente per {locale}/{key}",))?;
                tables
                    .entry(locale.clone())
                    .or_default()
                    .insert(key.clone(), value.into());
            }
        }
    }
    for locale in tables.keys() {
        ensure!(
            !locale.is_empty()
                && locale
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
            crate::tr!("Lingua non valida: {locale}",)
        );
    }
    Ok(tables)
}

pub(super) fn compile(path: &Path, dir: &Path) -> Result<()> {
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .context(crate::tr!("Nome del catalogo mancante"))?;
    file_name(name)?;
    for (locale, table) in tables(path)? {
        let dest = dir.join(format!("{locale}.lproj"));
        fs::create_dir_all(&dest)?;
        let file = dest.join(format!("{name}.strings"));
        ensure!(
            !file.exists(),
            crate::tr!("Tabella di localizzazione duplicata: {}", file.display())
        );
        plist::to_file_binary(file, &table)?;
    }
    Ok(())
}
