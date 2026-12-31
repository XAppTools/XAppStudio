//! XIP import. Read XAR, PBZX and Apple octal CPIO without invoking macOS tools.
//! Keep links virtual until they resolve to data in the bounded temporary stream.
use super::*;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::io::{self, BufReader, Seek, SeekFrom};

#[derive(Deserialize)]
struct Xar {
    toc: Toc,
}
#[derive(Deserialize)]
struct Toc {
    checksum: IndexChecksum,
    file: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    name: String,
    data: Option<Data>,
}
#[derive(Deserialize)]
struct IndexChecksum {
    #[serde(rename = "@style")]
    style: String,
    offset: u64,
    size: u64,
}
#[derive(Deserialize)]
struct Checksum {
    #[serde(rename = "@style")]
    style: String,
    #[serde(rename = "$text")]
    value: String,
}
#[derive(Deserialize)]
struct Data {
    #[serde(rename = "archived-checksum")]
    checksum: Checksum,
    offset: u64,
    length: u64,
}

fn bytes<const N: usize>(r: &mut impl Read) -> io::Result<[u8; N]> {
    let mut buf = [0; N];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

fn hasher(style: &str) -> Result<Box<dyn sha2::digest::DynDigest>> {
    match style {
        "sha1" => Ok(Box::<sha1::Sha1>::default()),
        "sha256" => Ok(Box::<sha2::Sha256>::default()),
        "sha512" => Ok(Box::<sha2::Sha512>::default()),
        _ => bail!(crate::tr!("Algoritmo di integrità XAR non supportato")),
    }
}

fn payload(
    mut file: fs::File,
    member: &str,
    cancel: &AtomicBool,
    status: &dyn Fn(String),
) -> Result<io::Take<fs::File>> {
    ensure!(
        &bytes::<4>(&mut file)? == b"xar!",
        crate::tr!("Il file non è un archivio XIP")
    );
    let header = u16::from_be_bytes(bytes(&mut file)?) as u64;
    ensure!(
        header >= 28 && u16::from_be_bytes(bytes(&mut file)?) == 1,
        crate::tr!("Intestazione XAR non valida")
    );
    let compressed = u64::from_be_bytes(bytes(&mut file)?);
    let plain = u64::from_be_bytes(bytes(&mut file)?);
    ensure!(
        compressed <= 8 << 20 && plain <= 16 << 20,
        crate::tr!("Indice XAR troppo grande")
    );
    let style = match u32::from_be_bytes(bytes(&mut file)?) {
        1 => "sha1",
        3 => "sha256",
        4 => "sha512",
        _ => bail!(crate::tr!("Checksum XAR mancante o non supportato")),
    };
    file.seek(SeekFrom::Start(header))?;
    let mut encoded = vec![0; compressed as usize];
    file.read_exact(&mut encoded)?;
    let mut xml = Vec::new();
    flate2::read::ZlibDecoder::new(encoded.as_slice())
        .take(plain + 1)
        .read_to_end(&mut xml)?;
    ensure!(
        xml.len() as u64 == plain,
        crate::tr!("Indice XAR incompleto")
    );
    let xar: Xar = quick_xml::de::from_reader(xml.as_slice())?;
    let heap = header + compressed;
    let size = file.metadata()?.len();
    let checksum = xar.toc.checksum;
    let mut hash = hasher(style)?;
    ensure!(
        checksum.style == style && checksum.size == hash.output_size() as u64,
        crate::tr!("Checksum indice XAR non valido")
    );
    hash.update(&encoded);
    let mut expected = vec![0; hash.output_size()];
    file.seek(SeekFrom::Start(
        heap.checked_add(checksum.offset)
            .context(crate::tr!("Offset checksum non valido"))?,
    ))?;
    file.read_exact(&mut expected)?;
    ensure!(
        hash.finalize().as_ref() == expected,
        crate::tr!("Indice XAR alterato")
    );

    let mut content = None;
    let mut buf = vec![0; 1024 * 1024];
    let mut checked = 0u64;
    for entry in xar.toc.file {
        check(cancel)?;
        let data = entry.data.context(crate::tr!("Dati XAR mancanti"))?;
        let pos = heap
            .checked_add(data.offset)
            .context(crate::tr!("Posizione XAR non valida"))?;
        ensure!(
            pos <= size && data.length <= size - pos && data.length <= size - checked,
            crate::tr!("Archivio XIP incompleto")
        );
        if entry.name == member {
            ensure!(
                content.is_none() && data.length >= 12,
                crate::tr!("Elemento XAR non valido: {member}",)
            );
            content = Some((pos, data.length));
        }
        let mut hash = hasher(&data.checksum.style)?;
        let expected = hex::decode(data.checksum.value.trim())?;
        ensure!(
            hash.output_size() == expected.len(),
            crate::tr!("Checksum XAR non valido")
        );
        file.seek(SeekFrom::Start(pos))?;
        let mut remaining = data.length;
        while remaining > 0 {
            check(cancel)?;
            let n = remaining.min(buf.len() as u64) as usize;
            file.read_exact(&mut buf[..n])?;
            hash.update(&buf[..n]);
            remaining -= n as u64;
            checked += n as u64;
            if remaining % (32 << 20) < n as u64 {
                status(crate::tr!(
                    "Verifica XAR · {}%",
                    checked.saturating_mul(100) / size
                ));
            }
        }
        ensure!(
            hash.finalize().as_ref() == expected,
            crate::tr!("Contenuto XIP alterato")
        );
    }
    let (pos, length) =
        content.with_context(|| crate::tr!("{member} mancante nell’archivio Apple",))?;
    file.seek(SeekFrom::Start(pos))?;
    Ok(file.take(length))
}

/// Spool the stream on disk. A device header can be a hard link to an earlier
/// entry from an unrelated SDK, even when symlinks are unavailable on Windows.
fn decompress(
    file: fs::File,
    member: &str,
    out: &mut fs::File,
    cancel: &AtomicBool,
    status: &dyn Fn(String),
) -> Result<()> {
    let mut input = payload(file, member, cancel, status)?;
    let total = input.limit();
    ensure!(
        &bytes::<4>(&mut input)? == b"pbzx",
        crate::tr!("Compressione XIP non supportata")
    );
    let block = u64::from_be_bytes(bytes(&mut input)?);
    ensure!(
        (1..=64 << 20).contains(&block),
        crate::tr!("Dimensione PBZX non valida")
    );
    let mut written = 0u64;
    while input.limit() > 0 {
        check(cancel)?;
        let size = u64::from_be_bytes(bytes(&mut input)?);
        let packed = u64::from_be_bytes(bytes(&mut input)?);
        ensure!(
            size > 0
                && size <= block
                && packed > 0
                && packed <= input.limit()
                && packed <= 64 << 20,
            crate::tr!("Blocco PBZX non valido")
        );
        written += size;
        ensure!(
            written <= 32u64 << 30,
            crate::tr!("XIP oltre il limite di 32 GiB")
        );
        let mut buf = vec![0; packed as usize];
        input.read_exact(&mut buf)?;
        if packed == size {
            out.write_all(&buf)?;
        } else {
            let stream = xz2::stream::Stream::new_stream_decoder(128 << 20, 0)?;
            let decoder = xz2::read::XzDecoder::new_stream(&buf[..], stream);
            let mut chunk = Vec::with_capacity(size as usize);
            decoder.take(size + 1).read_to_end(&mut chunk)?;
            ensure!(
                chunk.len() as u64 == size,
                crate::tr!("Blocco XZ incompleto")
            );
            out.write_all(&chunk)?;
        }
        status(crate::tr!(
            "Decompressione Xcode · {}%",
            (total - input.limit()) * 100 / total
        ));
    }
    out.rewind()?;
    Ok(())
}

#[derive(Clone)]
enum Item {
    File(u64),
    Alias(String),
}
type Index = BTreeMap<String, Item>;

fn octal(field: &[u8]) -> Result<u64> {
    Ok(u64::from_str_radix(std::str::from_utf8(field)?, 8)?)
}
fn desktop_sdk(path: &str) -> bool {
    path.strip_prefix("Platforms/MacOSX.platform/Developer/SDKs/")
        .and_then(|p| p.split_once('/'))
        .is_some_and(|(key, file)| {
            // macOS ships Unix manual pages and scripts with non-portable names.
            // Only index compiler inputs. Validate every selected component below.
            key.starts_with("MacOSX")
                && key.ends_with(".sdk")
                && (matches!(file, "SDKSettings.json" | "SDKSettings.plist")
                    || [
                        "usr/include/",
                        "usr/lib/",
                        "System/Library/Frameworks/",
                        "System/Library/PrivateFrameworks/",
                        "Library/Frameworks/",
                    ]
                    .iter()
                    .any(|prefix| file.starts_with(prefix) || file == prefix.trim_end_matches('/')))
        })
}
fn wanted(path: &str) -> bool {
    let sdk = path
        .strip_prefix(SDKS)
        .and_then(|s| s.strip_prefix('/'))
        .and_then(|s| s.split_once('/'));
    sdk.is_some_and(|(key, _)| key.starts_with("iPhoneOS") && key.ends_with(".sdk"))
        || path.starts_with("Toolchains/XcodeDefault.xctoolchain/usr/lib/swift/")
        || path.starts_with("Toolchains/XcodeDefault.xctoolchain/usr/lib/clang/")
}

/// Reject Windows path syntax, reserved names, drive changes and alternate streams.
fn valid(part: &str) -> bool {
    let stem = part
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !part.is_empty()
        && !part.ends_with(['.', ' '])
        && !part.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
        && !part.contains(char::is_control)
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "NUL" | "AUX" | "CONIN$" | "CONOUT$"
        )
        && !(stem.len() == 4
            && (stem.starts_with("LPT") || stem.starts_with("COM"))
            && stem.as_bytes()[3].is_ascii_digit())
}

fn alias(path: &str, to: &str) -> Result<String> {
    ensure!(
        !to.starts_with('/'),
        crate::tr!("Link assoluto non ammesso: {path}",)
    );
    let mut parts: Vec<_> = path.split('/').collect();
    parts.pop();
    for p in to.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts
                    .pop()
                    .context(crate::tr!("Link esterno a Developer"))?;
            }
            _ => {
                ensure!(valid(p), crate::tr!("Link non valido: {path}",));
                parts.push(p);
            }
        }
    }
    Ok(parts.join("/"))
}

/// Materialize file and directory aliases within the index. Never create an
/// operating-system link or interpret a link target as a local filesystem path.
fn visit(
    index: &Index,
    desktop: bool,
    key: &str,
    output: &str,
    depth: u8,
    directories: &mut Vec<String>,
    budget: &mut usize,
    write: &mut impl FnMut(&str, u64) -> Result<()>,
) -> Result<()> {
    ensure!(
        depth < 32 && output.len() <= 4096 && *budget > 0,
        crate::tr!("Troppi link o link ciclico nell’SDK: {output}",)
    );
    *budget -= 1;
    match index.get(key) {
        Some(Item::File(id)) => return write(output, *id),
        Some(Item::Alias(target)) => {
            return visit(
                index,
                desktop,
                target,
                output,
                depth + 1,
                directories,
                budget,
                write,
            );
        }
        None => {}
    }
    if !(wanted(key) || desktop && desktop_sdk(key)) {
        // References to other platform SDKs are outside the device installation.
        return Ok(());
    }
    // A framework may use Versions/Current as an intermediate directory.
    for (pos, _) in key.rmatch_indices('/') {
        if let Some(Item::Alias(parent)) = index.get(&key[..pos]) {
            return visit(
                index,
                desktop,
                &format!("{parent}{}", &key[pos..]),
                output,
                depth + 1,
                directories,
                budget,
                write,
            );
        }
    }
    // Some desktop framework include paths point back to a parent directory.
    // Materialize the first level, never recurse into the same directory twice.
    // Pure alias cycles still fail the depth check above.
    if desktop && desktop_sdk(key) && directories.iter().any(|d| d == key) {
        return Ok(());
    }
    directories.push(key.to_owned());
    let prefix = format!("{key}/");
    let mut found = false;
    for (child, _) in index.range(prefix.clone()..) {
        let Some(suffix) = child.strip_prefix(&prefix) else {
            break;
        };
        found = true;
        visit(
            index,
            desktop,
            child,
            &format!("{output}/{suffix}"),
            depth + 1,
            directories,
            budget,
            write,
        )?;
    }
    directories.pop();
    ensure!(found, crate::tr!("Link SDK senza destinazione: {output}",));
    Ok(())
}

struct Record {
    name: String,
    id: u64,
    kind: u64,
    links: u64,
    size: u64,
    offset: u64,
}

fn record(input: &mut BufReader<fs::File>, length: u64, count: usize) -> Result<Record> {
    let h = bytes::<76>(input)?;
    ensure!(
        &h[..6] == b"070707",
        crate::tr!("Formato CPIO di Xcode non supportato")
    );
    let namesize = octal(&h[59..65])?;
    ensure!(
        (1..=4096).contains(&namesize) && count <= 1_000_000,
        crate::tr!("Indice CPIO non valido")
    );
    let mut name = vec![0; namesize as usize];
    input.read_exact(&mut name)?;
    ensure!(name.pop() == Some(0), crate::tr!("Nome CPIO incompleto"));
    let offset = input.stream_position()?;
    let size = octal(&h[65..])?;
    ensure!(
        offset + size <= length,
        crate::tr!("Contenuto CPIO troncato")
    );
    Ok(Record {
        name: String::from_utf8(name)?,
        id: octal(&h[6..18])?,
        kind: octal(&h[18..24])? & 0o170000,
        links: octal(&h[36..42])?,
        size,
        offset,
    })
}

// Both the outer XIP and its resource package contain a PBZX/CPIO stream.
// Never run package scripts or materialize paths supplied by the archive.
fn single(
    file: fs::File,
    member: &str,
    wanted: &str,
    out: &mut fs::File,
    cancel: &AtomicBool,
    status: &dyn Fn(String),
) -> Result<()> {
    let mut spool = tempfile::tempfile()?;
    decompress(file, member, &mut spool, cancel, status)?;
    let length = spool.metadata()?.len();
    let mut input = BufReader::new(spool);
    let mut found = false;
    for count in 1.. {
        check(cancel)?;
        let item = record(&mut input, length, count)?;
        if item.name == "TRAILER!!!" {
            break;
        }
        let name = item.name.strip_prefix("./").unwrap_or(&item.name);
        let wanted = wanted.trim_start_matches("./");
        if name == wanted
            || matches!((name.strip_prefix("Xcode-beta.app/"),wanted.strip_prefix("Xcode.app/")),
            (Some(actual),Some(expected)) if actual==expected)
        {
            ensure!(
                !found && item.kind == 0o100000 && (1..=512 << 20).contains(&item.size),
                crate::tr!("Elemento DDI duplicato o non valido")
            );
            ensure!(
                io::copy(&mut (&mut input).take(item.size), out)? == item.size,
                crate::tr!("Elemento DDI incompleto")
            );
            found = true;
        }
        input.seek(SeekFrom::Start(item.offset + item.size))?;
    }
    ensure!(
        found,
        crate::tr!("File assente nel pacchetto Xcode: {wanted}",)
    );
    out.rewind()?;
    Ok(())
}

pub(super) fn ddi(
    file: fs::File,
    out: &mut fs::File,
    cancel: &AtomicBool,
    status: &dyn Fn(String),
) -> Result<()> {
    let mut pkg = tempfile::tempfile()?;
    single(
        file,
        "Content",
        "./Xcode.app/Contents/Resources/Packages/XcodeSystemResources.pkg",
        &mut pkg,
        cancel,
        status,
    )?;
    status(crate::tr!("Estrazione immagine di sviluppo iOS…").into());
    single(
        pkg,
        "Payload",
        "./Library/Developer/CoreDevice/CandidateDDIs/iOS_DDI.dmg",
        out,
        cancel,
        status,
    )
}

pub(super) fn extract(
    file: fs::File,
    dest: &Path,
    cancel: &AtomicBool,
    status: &dyn Fn(String),
    desktop: bool,
) -> Result<()> {
    status(crate::tr!("Apertura Xcode.xip…").into());
    let mut spool = tempfile::tempfile().context(crate::tr!(
        "Usa una cartella temporanea su un volume che supporta file oltre 4 GiB"
    ))?;
    decompress(file, "Content", &mut spool, cancel, status)?;
    status(crate::tr!("Indicizzazione SDK e Swift…").into());
    let mut data = HashMap::<u64, (u64, u64)>::new();
    let mut entries = Index::new();
    let mut input = BufReader::new(spool);
    let length = input.get_ref().metadata()?.len();
    let mut count = 0;
    loop {
        check(cancel)?;
        count += 1;
        let Record {
            name,
            id,
            kind,
            links,
            size,
            offset,
        } = record(&mut input, length, count)?;
        if name == "TRAILER!!!" {
            break;
        }
        if kind == 0o100000 {
            // Apple stores same-sized placeholders for additional CPIO hard links.
            // Their order relative to the real payload is not significant.
            let placeholder = if links > 1 && size >= 10 {
                bytes::<10>(&mut input)? == *b"NULLcanary"
            } else {
                false
            };
            if size == 0 {
                data.entry(id).or_insert((offset, 0));
            } else if !placeholder {
                data.insert(id, (offset, size));
            }
        }
        if let Some((app, path)) = name
            .trim_start_matches("./")
            .split_once(".app/Contents/Developer/")
            && app.starts_with("Xcode")
            && (wanted(path) || (desktop && desktop_sdk(path)))
            && matches!(kind, 0o100000 | 0o120000)
        {
            ensure!(
                path.split('/').all(valid),
                crate::tr!("Percorso SDK non sicuro: {path}",)
            );
            let item = if kind == 0o120000 {
                ensure!(size <= 4096, crate::tr!("Link SDK troppo lungo"));
                let mut to = vec![0; size as usize];
                input.read_exact(&mut to)?;
                Item::Alias(alias(
                    path,
                    std::str::from_utf8(&to)?.trim_end_matches('\0'),
                )?)
            } else {
                Item::File(id)
            };
            ensure!(
                entries.insert(path.to_owned(), item).is_none(),
                crate::tr!("Voce SDK duplicata: {path}",)
            );
        }
        input.seek(SeekFrom::Start(offset + size))?;
    }
    let mut written = 0;
    let mut budget = 2_000_000;
    for (i, key) in entries.keys().enumerate() {
        check(cancel)?;
        if i % 500 == 0 {
            status(crate::tr!(
                "Installazione SDK e Swift · {}%",
                i * 100 / entries.len()
            ));
        }
        visit(
            &entries,
            desktop,
            key,
            key,
            0,
            &mut Vec::new(),
            &mut budget,
            &mut |key, id| {
                check(cancel)?;
                let &(offset, size) = data.get(&id).context(crate::tr!("Dati CPIO mancanti"))?;
                written += size;
                ensure!(
                    written <= 16u64 << 30,
                    crate::tr!("SDK oltre il limite di 16 GiB")
                );
                let out = dest.join(key);
                fs::create_dir_all(out.parent().context(crate::tr!("Cartella SDK mancante"))?)?;
                let mut file = fs::File::create_new(&out)
                    .with_context(|| crate::tr!("Creazione di {key}",))?;
                input.seek(SeekFrom::Start(offset))?;
                ensure!(
                    io::copy(&mut (&mut input).take(size), &mut file)? == size,
                    crate::tr!("File SDK incompleto")
                );
                Ok(())
            },
        )?;
    }
    Ok(())
}
