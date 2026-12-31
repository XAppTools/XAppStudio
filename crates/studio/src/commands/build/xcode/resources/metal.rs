//! Validate the AIR wrapper, LLVM module triple and Metal library section table.
use super::{Destination, Path, fs};
use crate::commands::build::sdk::version;
use anyhow::{Context, Result, bail, ensure};

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn u64_at(bytes: &[u8], at: usize) -> Result<usize> {
    Ok(usize::try_from(u64::from_le_bytes(
        bytes[at..at + 8].try_into().unwrap(),
    ))?)
}

/// LLVM's bitstream encoding reads little-endian bit fields and VBR integers.
struct Bitstream<'a> {
    bytes: &'a [u8],
    bit: usize,
    limit: usize,
}

impl Bitstream<'_> {
    fn read(&mut self, width: usize) -> Result<u64> {
        ensure!(
            width <= 32 && width <= self.limit.saturating_sub(self.bit),
            "Truncated AIR bitstream"
        );
        let mut result = 0;
        for index in 0..width {
            result |= u64::from((self.bytes[self.bit / 8] >> (self.bit % 8)) & 1) << index;
            self.bit += 1;
        }
        Ok(result)
    }

    fn vbr(&mut self, width: usize) -> Result<u64> {
        let continuation = 1 << (width - 1);
        let mut value = 0;
        let mut shift = 0;
        loop {
            let chunk = self.read(width)?;
            ensure!(shift <= 64 - width, "Invalid AIR VBR integer");
            value |= (chunk & (continuation - 1)) << shift;
            if chunk & continuation == 0 {
                return Ok(value);
            }
            shift += width - 1;
        }
    }

    /// ENTER_SUBBLOCK supplies its ID, code size and aligned word count.
    fn block(&mut self) -> Result<(u64, usize, usize)> {
        let id = self.vbr(8)?;
        let width = usize::try_from(self.vbr(4)?)?;
        ensure!((2..=32).contains(&width), "Invalid AIR block code size");
        self.bit = self.bit.checked_add(31).context("AIR block overflow")? & !31;
        let words = usize::try_from(self.read(32)?)?;
        let end = self
            .bit
            .checked_add(words.checked_mul(32).context("AIR block overflow")?)
            .context("AIR block overflow")?;
        ensure!(end <= self.limit, "Truncated AIR block");
        Ok((id, width, end))
    }
}

/// LLVM bitcode stores the target triple as MODULE_CODE_TRIPLE (record 2)
/// in MODULE_BLOCK_ID (8). Read the record rather than a debug/source string.
fn module_triple(bytes: &[u8]) -> Result<String> {
    ensure!(bytes.starts_with(b"BC\xc0\xde"), "Invalid AIR LLVM bitcode");
    let mut stream = Bitstream {
        bytes,
        bit: 32,
        limit: bytes
            .len()
            .checked_mul(8)
            .context("AIR bitstream overflow")?,
    };
    while stream.bit < stream.limit {
        if stream.read(2)? != 1 {
            break;
        }
        let (id, width, end) = stream.block()?;
        if id != 8 {
            stream.bit = end;
            continue;
        }
        stream.limit = end;
        while stream.bit < end {
            match stream.read(width)? {
                0 => break,
                1 => {
                    let (_, _, end) = stream.block()?;
                    stream.bit = end;
                }
                3 => {
                    let code = stream.vbr(6)?;
                    let count = usize::try_from(stream.vbr(6)?)?;
                    ensure!(
                        count <= (stream.limit - stream.bit) / 6,
                        "Truncated AIR record"
                    );
                    if code == 2 {
                        ensure!(count <= 128, "Invalid AIR target triple");
                        let triple = (0..count)
                            .map(|_| Ok(u8::try_from(stream.vbr(6)?)?))
                            .collect::<Result<Vec<_>>>()?;
                        return Ok(String::from_utf8(triple)?);
                    }
                    for _ in 0..count {
                        stream.vbr(6)?;
                    }
                }
                _ => bail!("Unsupported AIR module record before target triple"),
            }
        }
        break;
    }
    bail!("AIR LLVM module lacks a target triple")
}

fn validate_triple(triple: &str, destination: Destination, minimum: &str) -> Result<()> {
    let (arch, os) = triple
        .split_once("-apple-")
        .context("Invalid AIR target triple")?;
    ensure!(
        arch == "air64"
            || arch
                .strip_prefix("air64_v")
                .is_some_and(|v| { !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) }),
        "Invalid AIR target architecture: {triple}"
    );
    let expected = if destination.mac() { "macosx" } else { "ios" };
    let actual = os.strip_prefix(expected).with_context(|| {
        format!(
            "Metal target {triple} is incompatible with {}",
            destination.sdk()
        )
    })?;
    let actual = if destination.simulator() {
        actual.strip_suffix("-simulator").with_context(|| {
            format!(
                "Metal target {triple} is incompatible with {}",
                destination.sdk()
            )
        })?
    } else {
        ensure!(
            !actual.ends_with("-simulator"),
            "Metal target {triple} is incompatible with {}",
            destination.sdk()
        );
        actual
    };
    ensure!(
        version(actual)? <= version(minimum)?,
        "Metal target {triple} requires a newer deployment version than {minimum}"
    );
    Ok(())
}

/// AIR is LLVM bitcode in a 20-byte wrapper, padded to a 16-byte boundary.
fn air_module(bytes: &[u8], destination: Destination, minimum: &str) -> Result<usize> {
    ensure!(
        bytes.len() >= 20 && u32_at(bytes, 0) == 0x0b17_c0de && u32_at(bytes, 4) == 0,
        "Invalid AIR bitcode wrapper"
    );
    let offset = usize::try_from(u32_at(bytes, 8))?;
    let size = usize::try_from(u32_at(bytes, 12))?;
    let end = offset.checked_add(size).context("AIR wrapper overflow")?;
    let padded = end.checked_add(15).context("AIR wrapper overflow")? & !15;
    ensure!(offset >= 20 && end <= bytes.len(), "Truncated AIR wrapper");
    validate_triple(&module_triple(&bytes[offset..end])?, destination, minimum)?;
    let consumed = padded.min(bytes.len());
    ensure!(
        bytes[end..consumed].iter().all(|&b| b == 0),
        "Invalid AIR padding"
    );
    Ok(consumed)
}

pub(super) fn verify_air(path: &Path, destination: Destination, minimum: &str) -> Result<()> {
    super::verify(path)?;
    let bytes = fs::read(path)?;
    ensure!(
        air_module(&bytes, destination, minimum)? == bytes.len(),
        "Unexpected data after AIR bitcode"
    );
    Ok(())
}

fn library(bytes: &[u8], destination: Destination, minimum: &str) -> Result<()> {
    ensure!(
        bytes.len() >= 88 && bytes.starts_with(b"MTLB"),
        "Invalid Metal library header"
    );
    ensure!(
        u64_at(bytes, 16)? == bytes.len(),
        "Invalid Metal library file size"
    );
    let platform = u16_at(bytes, 4);
    ensure!(
        platform == if destination.mac() { 0x8001 } else { 1 },
        "Metal library platform {platform:#06x} is incompatible with {}",
        destination.sdk()
    );
    // The target OS and deployment fields supplement the AIR triples. Older
    // headers may leave the OS version fields at zero.
    let os = bytes[11];
    let expected_os = if destination.mac() {
        0x81
    } else if destination.simulator() {
        0x87
    } else {
        0x82
    };
    ensure!(
        os == 0 || os == expected_os,
        "Metal library target OS {os:#04x} is incompatible with {}",
        destination.sdk()
    );
    let major = u16_at(bytes, 12);
    let minor = u16_at(bytes, 14);
    if major != 0 {
        ensure!(
            version(&format!("{major}.{minor}"))? <= version(minimum)?,
            "Metal library requires deployment version {major}.{minor}"
        );
    }
    let mut last_end = 88;
    let mut bitcode = &[][..];
    for field in [24, 40, 56, 72] {
        let offset = u64_at(bytes, field)?;
        let size = u64_at(bytes, field + 8)?;
        if size == 0 {
            continue;
        }
        let end = offset
            .checked_add(size)
            .context("Metal library section overflow")?;
        ensure!(
            offset >= last_end && end <= bytes.len(),
            "Invalid Metal library section bounds"
        );
        last_end = end;
        if field == 72 {
            bitcode = &bytes[offset..end];
        }
    }
    ensure!(!bitcode.is_empty(), "Metal library has no AIR bitcode");
    while !bitcode.is_empty() {
        let used = air_module(bitcode, destination, minimum)?;
        bitcode = &bitcode[used..];
    }
    Ok(())
}

pub(super) fn verify_metallib(path: &Path, destination: Destination, minimum: &str) -> Result<()> {
    super::verify(path)?;
    library(&fs::read(path)?, destination, minimum)
        .with_context(|| format!("Metal library {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_bits(bytes: &mut Vec<u8>, bit: &mut usize, value: u64, width: usize) {
        for index in 0..width {
            if *bit % 8 == 0 {
                bytes.push(0);
            }
            bytes[*bit / 8] |= (((value >> index) & 1) as u8) << (*bit % 8);
            *bit += 1;
        }
    }

    fn write_vbr(bytes: &mut Vec<u8>, bit: &mut usize, mut value: u64, width: usize) {
        let continuation = 1 << (width - 1);
        while value >= continuation {
            write_bits(bytes, bit, value & (continuation - 1) | continuation, width);
            value >>= width - 1;
        }
        write_bits(bytes, bit, value, width);
    }

    fn air(triple: &str) -> Vec<u8> {
        let mut bits = b"BC\xc0\xde".to_vec();
        let mut bit = 32;
        write_bits(&mut bits, &mut bit, 1, 2); // ENTER_SUBBLOCK
        write_vbr(&mut bits, &mut bit, 8, 8); // MODULE_BLOCK_ID
        write_vbr(&mut bits, &mut bit, 3, 4); // module code width
        bits.resize(12, 0); // word alignment and placeholder size
        bit = 96;
        write_bits(&mut bits, &mut bit, 3, 3); // UNABBREV_RECORD
        write_vbr(&mut bits, &mut bit, 2, 6); // MODULE_CODE_TRIPLE
        write_vbr(&mut bits, &mut bit, triple.len() as u64, 6);
        for byte in triple.bytes() {
            write_vbr(&mut bits, &mut bit, u64::from(byte), 6);
        }
        write_bits(&mut bits, &mut bit, 0, 3); // END_BLOCK
        bits.resize((bits.len() + 3) & !3, 0);
        let words = ((bits.len() - 12) / 4) as u32;
        bits[8..12].copy_from_slice(&words.to_le_bytes());
        let mut wrapper = vec![0; 20];
        wrapper[0..4].copy_from_slice(&0x0b17_c0deu32.to_le_bytes());
        wrapper[8..12].copy_from_slice(&20u32.to_le_bytes());
        wrapper[12..16].copy_from_slice(&(bits.len() as u32).to_le_bytes());
        wrapper[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        wrapper.extend(bits);
        wrapper.resize((wrapper.len() + 15) & !15, 0);
        wrapper
    }

    fn metallib(platform: u16, os: u8, major: u16, air: &[u8]) -> Vec<u8> {
        let mut library = vec![0; 88];
        library[..4].copy_from_slice(b"MTLB");
        library[4..6].copy_from_slice(&platform.to_le_bytes());
        library[6..8].copy_from_slice(&2u16.to_le_bytes());
        library[8..10].copy_from_slice(&7u16.to_le_bytes());
        library[11] = os;
        library[12..14].copy_from_slice(&major.to_le_bytes());
        library[16..24].copy_from_slice(&((88 + air.len()) as u64).to_le_bytes());
        library[72..80].copy_from_slice(&88u64.to_le_bytes());
        library[80..88].copy_from_slice(&(air.len() as u64).to_le_bytes());
        library.extend_from_slice(air);
        library
    }

    #[test]
    fn target_and_format_validation() {
        let mac = air("air64_v25-apple-macosx13.0.0");
        let device = air("air64_v26-apple-ios17.0.0");
        let simulator = air("air64_v26-apple-ios17.0.0-simulator");
        for (destination, minimum, platform, os, major, air) in [
            (Destination::ArmMac, "13.0", 0x8001, 0x81, 13, &mac),
            (Destination::IntelMac, "14.0", 0x8001, 0x81, 13, &mac),
            (Destination::Device, "17.0", 1, 0x82, 17, &device),
            (Destination::ArmSimulator, "17.0", 1, 0x87, 17, &simulator),
            (Destination::IntelSimulator, "17.0", 1, 0x87, 17, &simulator),
        ] {
            assert_eq!(air_module(air, destination, minimum).unwrap(), air.len());
            let library_bytes = metallib(platform, os, major, air);
            library(&library_bytes, destination, minimum).unwrap();
            assert!(
                library(
                    &library_bytes[..library_bytes.len() - 1],
                    destination,
                    minimum
                )
                .is_err()
            );
            assert!(library(&library_bytes, destination, "12.0").is_err());
            let mut malformed = library_bytes;
            malformed[72..80].copy_from_slice(&20u64.to_le_bytes());
            assert!(library(&malformed, destination, minimum).is_err());
        }
        assert!(air_module(&mac, Destination::Device, "17.0").is_err());
        assert!(air_module(&device, Destination::IntelSimulator, "17.0").is_err());
        assert!(air_module(&simulator, Destination::Device, "17.0").is_err());
        assert!(air_module(&mac[..20], Destination::ArmMac, "13.0").is_err());
        let wrong_os = metallib(1, 0x82, 17, &simulator);
        assert!(library(&wrong_os, Destination::ArmSimulator, "17.0").is_err());
        let wrong_air = metallib(1, 0x87, 17, &device);
        assert!(library(&wrong_air, Destination::ArmSimulator, "17.0").is_err());
        let mut mixed = mac.clone();
        mixed.extend(device);
        assert!(
            library(
                &metallib(0x8001, 0x81, 13, &mixed),
                Destination::ArmMac,
                "13.0"
            )
            .is_err()
        );
    }

    #[test]
    #[ignore = "requires the Apple Metal validation workflow artifact"]
    fn apple_metal_reference() {
        let root = std::env::var_os("XAPP_METAL_REFERENCE").expect("Set XAPP_METAL_REFERENCE");
        let root = Path::new(&root);
        for (name, destination, minimum) in [
            ("macosx", Destination::ArmMac, "13.0"),
            ("iphoneos", Destination::Device, "17.0"),
            ("iphonesimulator", Destination::ArmSimulator, "17.0"),
        ] {
            verify_air(&root.join(format!("{name}.air")), destination, minimum).unwrap();
            verify_metallib(&root.join(format!("{name}.metallib")), destination, minimum).unwrap();
        }
    }

    #[test]
    #[ignore = "requires the Apple Metal multi-source validation workflow artifact"]
    fn apple_metal_multiple_reference() {
        let root = std::env::var_os("XAPP_METAL_REFERENCE").expect("Set XAPP_METAL_REFERENCE");
        let root = Path::new(&root);
        for (name, destination, minimum) in [
            ("macosx", Destination::ArmMac, "13.0"),
            ("iphoneos", Destination::Device, "17.0"),
            ("iphonesimulator", Destination::ArmSimulator, "17.0"),
        ] {
            verify_metallib(
                &root.join(format!("{name}-multiple.metallib")),
                destination,
                minimum,
            )
            .unwrap();
            let help = fs::read_to_string(root.join(format!("{name}-help.log"))).unwrap();
            assert!(super::super::metal_dependency_flags(&help));
        }
    }
}
