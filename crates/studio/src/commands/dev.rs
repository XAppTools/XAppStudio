use super::{build, sign};
use clap::Args;
use std::path::PathBuf;

#[derive(Debug, Args)]
pub struct DevArgs {
    #[arg(default_value = "xtool.yml")]
    project: PathBuf,
    #[arg(long, help = crate::tr!("Xcode target or xtool library product"))]
    target: Option<String>,
    /// Select an Xcode scheme by name.
    #[arg(long)]
    scheme: Option<String>,
    /// Darwin target triple.
    #[arg(long)]
    triple: Option<String>,
    #[arg(long, help = crate::tr!("iOS configuration (Xcode project default, otherwise Release)"))]
    configuration: Option<String>,
    #[arg(long, help = crate::tr!("Path to iPhoneOS.sdk for native builds and local .NET IPAs"))]
    sdk: Option<PathBuf>,
    #[arg(long, help = crate::tr!("Minimum iOS version for native compilation (defaults to IPHONEOS_DEPLOYMENT_TARGET)"))]
    ios_version: Option<String>,
    #[arg(long, help = crate::tr!("Device UDID to target (optional, will prompt if not provided)"))]
    udid: Option<String>,
    #[arg(long)]
    wifi: bool,
    #[arg(long, help = crate::tr!("Launch after installation"))]
    launch: bool,
    #[arg(long, help = crate::tr!("Preserve HealthKit, original App Groups and multicast on each bundle"))]
    preserve_capabilities: bool,
    #[command(flatten)]
    connect: super::connect::KeyOptions,
    /// Existing signing certificate and private key for API signing.
    #[arg(long="pem",requires="api_key",num_args=1..)]
    pem_files: Option<Vec<PathBuf>>,
}

pub async fn execute(args: DevArgs) -> anyhow::Result<()> {
    let stage = tempfile::tempdir()?;
    let request = build::BuildArgs {
        project: args.project,
        target: args.target,
        scheme: args.scheme,
        triple: args.triple,
        configuration: args.configuration,
        sdk: args.sdk,
        ios_version: args.ios_version,
        output: Some(stage.path().join("development.ipa")),
        ..Default::default()
    };
    let product = tokio::task::spawn_blocking(move || build::compile(&request)).await??;
    anyhow::ensure!(product.kind == "ipa", crate::tr!("IPA non leggibile"));
    sign::execute(sign::SignArgs {
        package: product.path,
        apple_id: args.connect.api_key.is_none(),
        connect: args.connect,
        pem_files: args.pem_files,
        register_and_install: true,
        preserve_capabilities: args.preserve_capabilities,
        launch: args.launch,
        udid: args.udid,
        wifi: args.wifi,
        ..Default::default()
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::super::{Cli, Commands};
    use clap::Parser;

    #[test]
    fn dev_defaults_and_usb_selection() {
        let Commands::Dev(dev) = Cli::try_parse_from(["xapp-signer", "dev"]).unwrap().command
        else {
            panic!()
        };
        assert_eq!(dev.project, std::path::Path::new("xtool.yml"));
        assert!(!dev.launch);
        let Commands::Dev(dev) = Cli::try_parse_from([
            "xapp-signer",
            "dev",
            "Example.xcodeproj",
            "--launch",
            "--udid",
            "phone",
            "--configuration",
            "Debug",
        ])
        .unwrap()
        .command
        else {
            panic!()
        };
        assert!(dev.launch);
        assert_eq!(dev.udid.as_deref(), Some("phone"));
        assert_eq!(dev.configuration.as_deref(), Some("Debug"));
        for cmd in ["launch", "uninstall"] {
            let cli = Cli::try_parse_from(["xapp-signer", cmd, "org.example.app", "-u", "phone"])
                .unwrap();
            let (Commands::Launch(args) | Commands::Uninstall(args)) = cli.command else {
                panic!()
            };
            assert_eq!(args.bundle_id, "org.example.app");
            assert_eq!(args.udid.as_deref(), Some("phone"));
            assert!(Cli::try_parse_from(["xapp-signer", cmd, ""]).is_err());
        }
    }

    #[tokio::test]
    async fn dev_stops_before_usb_and_login_on_build_error() {
        let dir = tempfile::tempdir().unwrap();
        let Commands::Dev(args) = Cli::try_parse_from([
            "xapp-signer",
            "dev",
            dir.path().join("missing.csproj").to_str().unwrap(),
            "--launch",
        ])
        .unwrap()
        .command
        else {
            panic!()
        };
        assert!(
            super::execute(args)
                .await
                .unwrap_err()
                .to_string()
                .contains("missing.csproj")
        );
    }
}
