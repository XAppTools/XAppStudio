//! Xcode configuration layers shared by OpenStep, JSON5 and included xcconfig files.
use super::*;

pub(super) fn sdk_name(args: &BuildArgs) -> Result<String> {
    let platform = args.destination()?.0.sdk();
    let Some(dir) = args.device_sdk_path() else {
        return Ok(platform.into());
    };
    if args.destination()?.0.mac() {
        let sdk = crate::commands::build::sdk::locate_for(&dir, args.destination()?.0)?;
        let meta = crate::commands::build::sdk::metadata(&sdk.root)?;
        return Ok(meta["CanonicalName"]
            .as_str()
            .unwrap_or(platform)
            .to_owned());
    }
    let path = dir.join("SDKSettings.json");
    if !path.is_file() {
        return Ok(platform.into());
    }
    let meta: serde_json::Value = serde_json::from_slice(&fs::read(path)?)?;
    Ok(meta["CanonicalName"]
        .as_str()
        .unwrap_or(platform)
        .to_owned())
}

pub(in super::super) fn words(value: &str) -> Result<Vec<String>> {
    shlex::split(value).context(crate::tr!("Virgolette non bilanciate nelle opzioni Xcode"))
}

fn assign(settings: &mut BTreeMap<String, String>, key: &str, value: &str) {
    let inherited = settings.get(key).map(String::as_str).unwrap_or("");
    settings.insert(
        key.to_owned(),
        value
            .replace("$(inherited)", inherited)
            .replace("${inherited}", inherited)
            .trim()
            .to_owned(),
    );
}

/// More specific selectors override defaults within one configuration layer.
pub(super) fn apply(
    settings: &mut BTreeMap<String, String>,
    rows: Vec<(String, String)>,
) -> Result<()> {
    let mut matched = Vec::new();
    for (key, value) in rows {
        let mut parts = key.split('[');
        let name = parts.next().unwrap_or_default().trim();
        ensure!(
            !name.is_empty() && !name.contains([' ', ']', '=']),
            crate::tr!("Nome impostazione non valido: {key}",)
        );
        let mut active = true;
        let mut count = 0;
        for filter in parts {
            let (field, pattern) = filter
                .trim()
                .strip_suffix(']')
                .and_then(|v| v.split_once('='))
                .context(crate::tr!("Condizione Xcode non valida"))?;
            let actual = match field.trim() {
                "config" => settings
                    .get("CONFIGURATION")
                    .map(String::as_str)
                    .unwrap_or("Release"),
                "arch" => settings
                    .get("CURRENT_ARCH")
                    .context("Missing architecture")?
                    .as_str(),
                "sdk" => settings
                    .get("SDK_NAME")
                    .map(String::as_str)
                    .unwrap_or("iphoneos"),
                "variant" => "normal",
                "platform" => settings
                    .get("PLATFORM_NAME")
                    .context("Missing platform")?
                    .as_str(),
                other => bail!(crate::tr!("Condizione Xcode non supportata: {other}",)),
            };
            active &= glob::Pattern::new(pattern.trim())?.matches(actual);
            count += 1;
        }
        if active {
            matched.push((count, name.to_owned(), value));
        }
    }
    matched.sort_by_key(|row| row.0);
    for (_, key, value) in matched {
        assign(settings, &key, &value);
    }
    Ok(())
}

pub(super) fn read_config(
    root: &Path,
    file: &Path,
    settings: &mut BTreeMap<String, String>,
    stack: &mut BTreeSet<PathBuf>,
) -> Result<()> {
    let path = fs::canonicalize(file)?;
    ensure!(
        stack.len() < 32 && stack.insert(path.clone()),
        crate::tr!(
            "Inclusione xcconfig ciclica o troppo profonda: {}",
            file.display()
        )
    );
    let text = fs::read_to_string(file)?;
    let mut block = false;
    let mut buffer = String::new();
    let mut rows = Vec::new();
    for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let mut quoted = false;
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            if block {
                if c == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    block = false;
                }
            } else if c == '/' && !quoted && chars.peek() == Some(&'/') {
                break;
            } else if c == '/' && !quoted && chars.peek() == Some(&'*') {
                chars.next();
                block = true;
                buffer.push(' ');
            } else {
                buffer.push(c);
                if c == '"' {
                    quoted = !quoted;
                }
                if c == '\\' && chars.peek() == Some(&'"') {
                    buffer.push(chars.next().unwrap());
                }
            }
        }
        if buffer.trim_end().ends_with('\\') {
            buffer.truncate(buffer.trim_end().len() - 1);
            buffer.push(' ');
            continue;
        }
        if block {
            continue;
        }
        let owned = std::mem::take(&mut buffer);
        let line = owned.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#include") {
            apply(settings, std::mem::take(&mut rows))?;
            let (optional, rest) = rest.strip_prefix('?').map_or((false, rest), |r| (true, r));
            let name = rest
                .trim()
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .context(crate::tr!("Percorso #include xcconfig non valido"))?;
            let next = file
                .parent()
                .context(crate::tr!("Cartella xcconfig mancante"))?
                .join(expand(name, settings)?);
            if optional && !next.try_exists()? {
                continue;
            }
            read_config(root, &local(root, &next)?, settings, stack)?;
        } else {
            let mut condition = false;
            let separator = line
                .char_indices()
                .find_map(|(idx, c)| {
                    match c {
                        '[' => condition = true,
                        ']' => condition = false,
                        '=' if !condition => return Some(idx),
                        _ => {}
                    }
                    None
                })
                .with_context(|| {
                    crate::tr!(
                        "Assegnazione non valida in {} riga {}",
                        file.display(),
                        i + 1
                    )
                })?;
            let key = line[..separator].trim();
            let value = line[separator + 1..].trim();
            ensure!(
                !quoted,
                crate::tr!("Virgolette non chiuse in {} riga {}", file.display(), i + 1)
            );
            let value = if !matches!(
                key.split('[').next(),
                Some(
                    "HEADER_SEARCH_PATHS"
                        | "USER_HEADER_SEARCH_PATHS"
                        | "FRAMEWORK_SEARCH_PATHS"
                        | "LIBRARY_SEARCH_PATHS"
                        | "OTHER_CFLAGS"
                        | "OTHER_CPLUSPLUSFLAGS"
                        | "OTHER_LDFLAGS"
                        | "OTHER_SWIFT_FLAGS"
                        | "GCC_PREPROCESSOR_DEFINITIONS"
                        | "EXCLUDED_SOURCE_FILE_NAMES"
                        | "INCLUDED_SOURCE_FILE_NAMES"
                )
            ) && value.matches('"').count() == 2
            {
                value
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .unwrap_or(value)
            } else {
                value
            };
            rows.push((key.to_owned(), value.to_owned()));
        }
    }
    ensure!(
        !block && buffer.is_empty(),
        crate::tr!("Configurazione incompleta: {}", file.display())
    );
    apply(settings, rows)?;
    stack.remove(&path);
    Ok(())
}
