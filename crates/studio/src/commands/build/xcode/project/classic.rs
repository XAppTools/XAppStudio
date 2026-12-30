//! OpenStep project tokens are strings, including decimal-looking object IDs.
//! The generic plist ASCII reader interprets bare numbers and requires spaces
//! before some delimiters. Preserve the tokens before plist decodes escapes.
use super::*;

pub(super) fn load(file: &Path) -> Result<Value> {
    let bytes = fs::read(file)?;
    if bytes.starts_with(b"bplist") || bytes.trim_ascii_start().starts_with(b"<") {
        return Ok(Value::from_reader(std::io::Cursor::new(bytes))?);
    }
    let raw = std::str::from_utf8(&bytes)?.trim_start_matches('\u{feff}');
    let mut input = raw;
    let mut output = String::with_capacity(raw.len());
    let mut stack = Vec::new();
    while !input.is_empty() {
        if input.starts_with("//") {
            input = input
                .split_once(['\n', '\r'])
                .map(|(_, rest)| rest)
                .unwrap_or("");
            continue;
        }
        if let Some(comment) = input.strip_prefix("/*") {
            input = comment
                .split_once("*/")
                .context(crate::tr!("Commento PBX non chiuso"))?
                .1;
            continue;
        }
        let first = input.as_bytes()[0];
        if first.is_ascii_whitespace() {
            input = &input[1..];
            continue;
        }
        if matches!(first, b'"' | b'\'') {
            let mut escaped = false;
            let end = input
                .as_bytes()
                .iter()
                .enumerate()
                .skip(1)
                .find_map(|(i, &b)| {
                    if escaped {
                        escaped = false;
                    } else if b == b'\\' {
                        escaped = true;
                    } else if b == first {
                        return Some(i + 1);
                    }
                    None
                })
                .context(crate::tr!("Stringa PBX non chiusa"))?;
            output.push_str(&input[..end]);
            input = &input[end..];
        } else if b"{}(),;=".contains(&first) {
            match first {
                b'{' | b'(' => {
                    ensure!(stack.len() < 128, crate::tr!("Annidamento PBX eccessivo"));
                    stack.push(first);
                }
                b'}' | b')' => ensure!(
                    stack.pop() == Some(if first == b'}' { b'{' } else { b'(' }),
                    crate::tr!("Parentesi PBX non bilanciate")
                ),
                _ => {}
            }
            output.push(char::from(first));
            input = &input[1..];
        } else {
            let end = input
                .as_bytes()
                .iter()
                .enumerate()
                .find_map(|(i, &b)| {
                    let comment =
                        b == b'/' && matches!(input.as_bytes().get(i + 1), Some(b'/' | b'*'));
                    (b.is_ascii_whitespace() || b"{}(),;=\"'".contains(&b) || comment).then_some(i)
                })
                .unwrap_or(input.len());
            ensure!(end > 0, crate::tr!("Token PBX non valido"));
            output.push('"');
            output.push_str(&input[..end]);
            output.push('"');
            input = &input[end..];
        }
        output.push(' ');
    }
    ensure!(stack.is_empty(), crate::tr!("Oggetto PBX non chiuso"));
    Ok(Value::from_reader_ascii(output.as_bytes())?)
}
