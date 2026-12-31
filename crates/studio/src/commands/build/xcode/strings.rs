//! Compile Xcode catalogs into ordinary strings and Foundation format rules.
use super::*;
use serde_json::Value as Json;

#[derive(Default)]
pub(super) struct Table {
    strings: Dictionary,
    rules: Dictionary,
}

fn unit(item: &Json) -> Result<&str> {
    item["stringUnit"]["value"]
        .as_str()
        .context("Expected stringUnit.value")
}

fn integer_type(spec: &str) -> bool {
    let Some(last) = spec.as_bytes().last() else {
        return false;
    };
    matches!(last, b'd' | b'i' | b'u' | b'o' | b'x' | b'X')
        && matches!(
            &spec[..spec.len() - 1],
            "" | "hh" | "h" | "l" | "ll" | "q" | "z" | "t" | "j"
        )
}

fn count_type(text: &str) -> Option<&str> {
    let mut parts = text.split('%');
    parts.next();
    while let Some(part) = parts.next() {
        if part.is_empty() {
            parts.next();
            continue;
        }
        let spec = part.trim_start_matches(|c: char| c.is_ascii_digit() || "$+- #.".contains(c));
        for n in 1..=3 {
            if let Some(s) = spec.get(..n)
                && integer_type(s)
            {
                return Some(s);
            }
        }
    }
    None
}

fn plural(variants: &Json, spec: &str, position: Option<u64>) -> Result<Value> {
    ensure!(integer_type(spec), "Invalid plural type {spec}");
    let mut rule = Dictionary::new();
    rule.insert(
        "NSStringFormatSpecTypeKey".into(),
        "NSStringPluralRuleType".into(),
    );
    rule.insert("NSStringFormatValueTypeKey".into(), spec.into());
    let forms = variants.as_object().context("Expected plural forms")?;
    ensure!(
        forms.contains_key("other"),
        "Missing plural fallback 'other'"
    );
    for (form, child) in forms {
        ensure!(
            matches!(
                form.as_str(),
                "zero" | "one" | "two" | "few" | "many" | "other"
            ),
            "Invalid plural form {form}"
        );
        let text = unit(child)?;
        let value = match position {
            Some(n) => text.replace("%arg", &format!("%{n}${spec}")),
            None => text.to_owned(),
        };
        rule.insert(form.clone(), value.into());
    }
    Ok(rule.into())
}

fn localization(key: &str, item: &Json, inherited: Option<&Json>) -> Result<Value> {
    let substitutions = item.get("substitutions").or(inherited);
    if let Some(variations) = item.get("variations") {
        let variants = variations.as_object().context("Varianti non valide")?;
        ensure!(variants.len() == 1, "Varianti non valide");
        if let Some(devices) = variants.get("device") {
            let devices = devices.as_object().context("Expected device variants")?;
            ensure!(!devices.is_empty(), "Missing device variants");
            let mut values = Dictionary::new();
            for (device, child) in devices {
                ensure!(
                    matches!(
                        device.as_str(),
                        "iphone"
                            | "ipad"
                            | "ipod"
                            | "mac"
                            | "applewatch"
                            | "appletv"
                            | "applevision"
                            | "other"
                    ),
                    "Unknown device {device}"
                );
                values.insert(device.clone(), localization(key, child, substitutions)?);
            }
            let mut rule = Dictionary::new();
            rule.insert("NSStringDeviceSpecificRuleType".into(), values.into());
            return Ok(rule.into());
        }
        let forms = variants.get("plural").context("Varianti non supportate")?;
        let spec = count_type(key)
            .or_else(|| {
                forms["other"]["stringUnit"]["value"]
                    .as_str()
                    .and_then(count_type)
            })
            .context("Supply an integer format in the plural key or other form")?;
        let mut rule = Dictionary::new();
        rule.insert("NSStringLocalizedFormatKey".into(), "%#@count@".into());
        rule.insert("count".into(), plural(forms, spec, None)?);
        return Ok(rule.into());
    }
    let text = unit(item)?;
    let Some(subs) = substitutions else {
        return Ok(text.into());
    };
    let subs = subs.as_object().context("Expected named substitutions")?;
    let mut rule = Dictionary::new();
    let mut format = String::new();
    let mut rest = text;
    while let Some((head, tail)) = rest.split_once("%#@") {
        let (name, after) = tail.split_once('@').context("Unterminated substitution")?;
        ensure!(
            !name.is_empty() && name != "NSStringLocalizedFormatKey",
            "Invalid substitution name"
        );
        let sub = subs
            .get(name)
            .with_context(|| format!("Missing substitution {name}"))?;
        let n = sub["argNum"]
            .as_u64()
            .filter(|n| *n > 0 && *n <= i32::MAX as u64)
            .context("Invalid substitution argNum")?;
        let spec = sub["formatSpecifier"]
            .as_str()
            .context("Missing formatSpecifier")?;
        rule.insert(
            name.into(),
            plural(&sub["variations"]["plural"], spec, Some(n))?,
        );
        format.push_str(head);
        format.push_str(&format!("%{n}$#@{name}@"));
        rest = after;
    }
    if rule.is_empty() {
        return Ok(text.into());
    }
    format.push_str(rest);
    rule.insert("NSStringLocalizedFormatKey".into(), format.into());
    Ok(rule.into())
}

pub(super) fn tables(path: &Path) -> Result<BTreeMap<String, Table>> {
    let input: Json = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(
        matches!(input["version"].as_str(), Some("1.0" | "1.1")),
        crate::tr!("Versione .xcstrings non supportata")
    );
    let source = input["sourceLanguage"]
        .as_str()
        .context(crate::tr!("sourceLanguage assente"))?;
    let mut tables = BTreeMap::<String, Table>::new();
    for (key, entry) in input["strings"]
        .as_object()
        .context(crate::tr!("Campo strings assente"))?
    {
        if entry["shouldTranslate"] == false {
            continue;
        }
        let mut has_source = false;
        if let Some(translations) = entry.get("localizations") {
            for (locale, item) in translations
                .as_object()
                .context(crate::tr!("Localizzazioni non valide"))?
            {
                has_source |= locale == source;
                let table = tables.entry(locale.clone()).or_default();
                let value =
                    localization(key, item, None).with_context(|| format!("{locale}/{key}"))?;
                let dest = if value.as_string().is_some() {
                    &mut table.strings
                } else {
                    &mut table.rules
                };
                dest.insert(key.clone(), value);
            }
        }
        if !has_source {
            tables
                .entry(source.into())
                .or_default()
                .strings
                .insert(key.clone(), key.clone().into());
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
        for (ext, values) in [("strings", table.strings), ("stringsdict", table.rules)] {
            if values.is_empty() {
                continue;
            }
            let file = dest.join(format!("{name}.{ext}"));
            ensure!(
                !file.try_exists()?,
                crate::tr!("Tabella di localizzazione duplicata: {}", file.display())
            );
            plist::to_file_binary(file, &values)?;
        }
    }
    Ok(())
}

#[test]
fn catalog_rules_round_trip() -> Result<()> {
    use serde_json::json;
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("Demo.xcstrings");
    let forms =
        json!({"one":{"stringUnit":{"value":"One"}},"other":{"stringUnit":{"value":"%lld items"}}});
    let mut input = json!({"version":"1.1","sourceLanguage":"en","strings":{
        "%lld items":{"localizations":{"en":{"variations":{"plural":forms}}}},
        "platform":{"localizations":{"en":{"variations":{"device":{"iphone":{"stringUnit":{"value":"Phone"}},"other":{"stringUnit":{"value":"Device"}}}}}}},
        "selected":{"localizations":{"en":{"stringUnit":{"value":"%#@files@"},"substitutions":{"files":{"argNum":2,"formatSpecifier":"ld","variations":{"plural":{"other":{"stringUnit":{"value":"%arg files"}}}}}}}}}
    }});
    fs::write(&path, serde_json::to_vec(&input)?)?;
    compile(&path, tmp.path())?;
    let value = Value::from_file(tmp.path().join("en.lproj/Demo.stringsdict"))?;
    let dict = value.as_dictionary().unwrap();
    let field = |key: &str, name: &str| &dict[key].as_dictionary().unwrap()[name];
    assert_eq!(
        field("%lld items", "count").as_dictionary().unwrap()["NSStringFormatValueTypeKey"]
            .as_string(),
        Some("lld")
    );
    assert_eq!(
        field("platform", "NSStringDeviceSpecificRuleType")
            .as_dictionary()
            .unwrap()["iphone"]
            .as_string(),
        Some("Phone")
    );
    assert_eq!(
        field("selected", "NSStringLocalizedFormatKey").as_string(),
        Some("%2$#@files@")
    );
    assert_eq!(
        field("selected", "files").as_dictionary().unwrap()["other"].as_string(),
        Some("%2$ld files")
    );
    assert!(compile(&path, tmp.path()).is_err());
    input["strings"]["%lld items"]["localizations"]["en"]["variations"]["plural"]
        .as_object_mut()
        .unwrap()
        .remove("other");
    fs::write(&path, serde_json::to_vec(&input)?)?;
    assert!(tables(&path).is_err());
    Ok(())
}
