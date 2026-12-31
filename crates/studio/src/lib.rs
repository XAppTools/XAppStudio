//! Shared operations for the console and the native GUI.
#[cfg(not(any(windows, target_os = "linux")))]
compile_error!("XAppStudio supports Windows and Linux hosts only.");

pub const VERSION: &str = match option_env!("XAPP_RELEASE_VERSION") {
    Some(version) if !version.is_empty() => version,
    _ => env!("CARGO_PKG_VERSION"),
};
pub const REPOSITORY: &str = match option_env!("GITHUB_REPOSITORY") {
    Some(repo) => repo,
    None => "XAppTools/XAppStudio",
};
pub mod commands;
pub mod i18n;
#[cfg(feature = "swift")]
mod swift;
pub use xsigner::*;
