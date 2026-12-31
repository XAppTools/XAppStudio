use clap::{Parser, Subcommand};

pub mod account;
pub mod build;
pub mod connect;
pub mod dev;
pub mod device;
pub mod entitlements;
pub mod macho;
pub mod new;
pub mod renewal;
pub mod sign;

#[derive(Debug, Parser)]
#[command(
    name = "xapp-signer",
    author,
    version = crate::VERSION,
    about = crate::tr!("Local project builds, iOS code signing and inspection"),
    disable_help_subcommand = true,
    arg_required_else_help = true
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Manage automatic USB renewals.
    #[command(subcommand)]
    Renewal(renewal::Renewal),
    /// Manage SDKs, configure editors and export projects.
    #[command(subcommand)]
    Tools(build::developer::Developer),
    /// Run the SourceKit-LSP build server on standard input and output.
    BuildServer {
        project: std::path::PathBuf,
        sdk: std::path::PathBuf,
        #[arg(long)]
        target: Option<String>,
        #[arg(long)]
        scheme: Option<String>,
        #[arg(long)]
        triple: Option<String>,
    },
    /// Manage provisioning profiles using an App Store Connect team key.
    Connect(connect::Connect),
    #[command(about = crate::tr!("Build, sign and install on iPhone"))]
    Dev(dev::DevArgs),
    #[command(about = crate::tr!("Launch an installed app"))]
    Launch(device::AppArgs),
    #[command(about = crate::tr!("Uninstall an app and delete its data"))]
    Uninstall(device::AppArgs),
    #[command(about = crate::tr!("Create an xtool v1 SwiftUI package in a new directory"))]
    New(new::NewArgs),
    #[command(about = crate::tr!("Compile an xtool package, Xcode project, workspace or trusted local sources"))]
    Build(build::BuildArgs),
    #[command(about = crate::tr!("Prepara gli strumenti di compilazione e l’SDK iOS"))]
    SetupIos {
        #[arg(long, help = crate::tr!("Installa solo gli archivi degli strumenti della release"))]
        tools_only: bool,
    },
    #[command(about = crate::tr!("Prepare local Anisette and verify Apple provisioning without account credentials"))]
    Anisette {
        #[arg(help = crate::tr!("Read the official Apple Music package from disk instead of downloading it"))]
        #[arg(long)]
        apk: Option<std::path::PathBuf>,
        #[arg(help = crate::tr!("Check OTP rotation after 35 seconds without printing authentication data"))]
        #[arg(long)]
        check_rotation: bool,
    },
    #[command(about = crate::tr!("Check Apple connectivity and Anisette prerequisites"))]
    Doctor {
        #[arg(help = crate::tr!("Only fetch Apple's service URLs without credentials or Anisette"))]
        #[arg(long)]
        apple_routing: bool,
        #[arg(help = crate::tr!("Run an interactive Apple login with sanitized HTTP diagnostics"))]
        #[arg(long, conflicts_with = "apple_routing")]
        apple_auth: bool,
        #[arg(help = crate::tr!("Use mac-ani.jkcoxson.com for the Anisette identifier and ADI data"))]
        #[arg(long, requires = "apple_auth", conflicts_with = "apple_routing")]
        remote_mac: bool,
    },
    #[command(about = crate::tr!("Count USB devices visible through usbmuxd"))]
    Devices {
        #[arg(long)]
        wifi: bool,
        #[arg(long)]
        show_udid: bool,
    },
    #[command(about = crate::tr!("Read app and extension entitlements before signing"))]
    Inspect { package: std::path::PathBuf },
    #[command(about = crate::tr!("Compare executable entitlements with the embedded profiles"))]
    Verify {
        package: std::path::PathBuf,
        #[arg(help = crate::tr!("Compare the signed app with the original IPA as well"))]
        #[arg(long)]
        original: Option<std::path::PathBuf>,
        #[arg(long, requires = "original")]
        allow_missing_multicast: bool,
    },
    #[command(about = crate::tr!("Sign an iOS app bundle with certificate and provisioning profile"))]
    Sign(sign::SignArgs),
    #[command(about = crate::tr!("Inspect Mach-O binaries"))]
    MachO(macho::MachArgs),
    #[command(about = crate::tr!("Manage Apple Developer account authentication"))]
    Account(account::AccountArgs),
    #[command(about = crate::tr!("Device management commands"))]
    Device(device::DeviceArgs),
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remote_mac_requires_an_explicit_login() {
        for enabled in [false, true] {
            let mut args = vec!["xapp-signer", "account", "login"];
            if enabled {
                args.push("--remote-mac");
            }
            let Commands::Account(account::AccountArgs {
                command: account::AccountCommands::Login(login),
            }) = Cli::try_parse_from(args).unwrap().command
            else {
                panic!("expected account login");
            };
            assert_eq!(login.remote_mac, enabled);
        }
        assert!(Cli::try_parse_from(["xapp-signer", "doctor", "--remote-mac"]).is_err());
        assert!(
            Cli::try_parse_from(["xapp-signer", "doctor", "--apple-routing", "--remote-mac"])
                .is_err()
        );
        assert!(
            Cli::try_parse_from(["xapp-signer", "doctor", "--apple-auth", "--remote-mac"]).is_ok()
        );
    }

    #[test]
    fn validate_cli() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
        let Commands::Anisette {
            apk,
            check_rotation,
        } = Cli::try_parse_from([
            "xapp-signer",
            "anisette",
            "--apk",
            "applemusic.apk",
            "--check-rotation",
        ])
        .unwrap()
        .command
        else {
            panic!("expected local Anisette");
        };
        assert_eq!(apk.as_deref(), Some(std::path::Path::new("applemusic.apk")));
        assert!(check_rotation);
    }

    #[test]
    fn validate_signing_cli() {
        assert!(Cli::try_parse_from(["xapp-signer", "account", "login"]).is_ok());
        assert!(
            Cli::try_parse_from([
                "xapp-signer",
                "sign",
                "--preserve-capabilities",
                "--apple-id",
                "-p",
                "input.ipa",
                "--register-and-install"
            ])
            .is_ok()
        );
    }
}
