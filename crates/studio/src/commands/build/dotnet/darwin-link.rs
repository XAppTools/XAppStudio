//! rustc writes Windows response files. Darwin LLD tokenizes them as Unix paths.
use std::{
    env, fs, io,
    process::{Command, ExitCode},
};

fn main() -> io::Result<ExitCode> {
    let linker = env::var_os("XAPP_RUST_LLD")
        .ok_or_else(|| io::Error::other("Set XAPP_RUST_LLD to rust-lld"))?;
    let mut command = Command::new(linker);
    for arg in env::args().skip(1) {
        if cfg!(windows)
            && let Some(path) = arg.strip_prefix('@')
        {
            // rustc owns this temporary response file for the duration of this call.
            let data = fs::read(path)?;
            let text = if let Some(bytes) = data.strip_prefix(&[0xff, 0xfe]) {
                if bytes.len() % 2 != 0 {
                    return Err(io::Error::other("Truncated UTF-16 response file"));
                }
                let words = bytes
                    .chunks_exact(2)
                    .map(|p| u16::from_le_bytes([p[0], p[1]]))
                    .collect::<Vec<_>>();
                String::from_utf16(&words).map_err(io::Error::other)?
            } else {
                String::from_utf8(data).map_err(io::Error::other)?
            };
            fs::write(path, text.replace('\\', "/"))?;
        }
        command.arg(arg);
    }
    let sdk = env::var_os("SDKROOT").ok_or_else(|| io::Error::other("Set SDKROOT"))?;
    Ok(if command.arg("-syslibroot").arg(sdk).status()?.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
