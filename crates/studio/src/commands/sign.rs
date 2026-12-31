use std::path::PathBuf;

use anyhow::Result;
use clap::Args;

use crate::{Bundle, Package, Signer, SignerMode, SignerOptions};
use crate::{CertificateIdentity, MobileProvision};

use crate::{
    commands::{
        account::{get_authenticated_account, teams, terminal_team},
        device::{install_error, select_transport},
    },
    get_data_path,
};

pub struct P12 {
    pub path: PathBuf,
    pub password: String,
}

impl std::fmt::Debug for P12 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("P12(<redacted>)")
    }
}

#[derive(Debug, Args, Default)]
#[command(arg_required_else_help = true)]
pub struct SignArgs {
    /// Compare the staged file with the exact archive reviewed in the window.
    #[arg(skip)]
    pub reviewed_digest: Option<[u8; 32]>,
    #[arg(skip)]
    pub confirmed_email: Option<String>,
    #[arg(skip)]
    pub team_id: Option<String>,
    #[arg(skip)]
    pub renewal_team: Option<String>,
    #[arg(help = crate::tr!("Path to the app bundle or package to sign (.app or .ipa)"))]
    #[arg(long, short, value_name = "PACKAGE")]
    pub package: PathBuf,
    #[arg(help = crate::tr!("Preserve HealthKit, original App Groups and multicast on each bundle"))]
    #[arg(long, conflicts_with = "tweaks")]
    pub preserve_capabilities: bool,
    #[arg(help = crate::tr!("Explicitly accept a profile without Apple's restricted multicast capability"))]
    #[arg(long, requires = "preserve_capabilities")]
    pub allow_missing_multicast: bool,
    #[arg(skip)]
    pub p12: Option<P12>,
    #[arg(skip)]
    pub no_modify: bool,
    #[arg(help = crate::tr!("PEM files for certificate and private key"))]
    #[arg(long = "pem", value_name = "PEM", num_args = 1..)]
    pub pem_files: Option<Vec<PathBuf>>,
    #[arg(help = crate::tr!("Use Apple ID credentials for signing"))]
    #[arg(long = "apple-id")]
    pub apple_id: bool,
    #[command(flatten)]
    pub connect: super::connect::KeyOptions,
    #[arg(help = crate::tr!("Provisioning profile to embed (repeat for each extension)"))]
    #[arg(long = "provision", value_name = "PROVISION")]
    pub provisioning_files: Vec<PathBuf>,
    #[arg(help = crate::tr!("Custom bundle identifier to set"))]
    #[arg(long = "custom-identifier", value_name = "BUNDLE_ID")]
    pub bundle_identifier: Option<String>,
    #[arg(help = crate::tr!("Custom bundle name to set"))]
    #[arg(long = "custom-name", value_name = "NAME")]
    pub name: Option<String>,
    #[arg(help = crate::tr!("Custom bundle version to set"))]
    #[arg(long = "custom-version", value_name = "VERSION")]
    pub version: Option<String>,
    #[arg(skip)]
    pub icon: Option<PathBuf>,
    #[arg(skip)]
    pub file_sharing: bool,
    #[arg(help = crate::tr!("Additional tweak files"))]
    #[arg(long, short, num_args = 1..)]
    pub tweaks: Option<Vec<PathBuf>>,
    #[arg(help = crate::tr!("Register device and install after signing"))]
    #[arg(long)]
    pub register_and_install: bool,
    #[arg(skip)]
    pub launch: bool,
    #[arg(help = crate::tr!("Device UDID to register and install to (will prompt if not provided)"))]
    #[arg(long, value_name = "UDID")]
    pub udid: Option<String>,
    #[arg(long)]
    pub wifi: bool,
    #[arg(help = crate::tr!("Output path for signed .ipa (only for .ipa input)"))]
    #[arg(long, short, value_name = "OUTPUT")]
    pub output: Option<PathBuf>,
}

pub fn archive_digest(package: &Package) -> Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    let mut input = std::fs::File::open(package.package_file())?;
    use std::io::Read;
    let mut buffer = [0; 65536];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(hash.finalize().into())
}

#[derive(Debug, Clone, Copy)]
pub enum Phase {
    Reading,
    Account,
    Certificate,
    Profiles,
    Signing,
    Checking,
    Installing(i32),
    Saving,
}

pub async fn execute(args: SignArgs) -> Result<()> {
    run(args, terminal_team, |phase| {
        if let Phase::Installing(p) = phase {
            log::info!("{}", crate::tr!("Installation progress: {p}%",))
        }
    })
    .await
    .map(|_| ())
}

/// Both front ends use the same registration, signing and verification order.
pub async fn run(
    mut args: SignArgs,
    choose: impl FnOnce(Vec<String>) -> Result<usize>,
    report: impl Fn(Phase) + Clone + Send + 'static,
) -> Result<Option<super::entitlements::Rights>> {
    report(Phase::Reading);
    let api = args.connect.api_key.is_some();
    if api {
        anyhow::ensure!(
            !args.apple_id
                && args.p12.is_none()
                && args.provisioning_files.is_empty()
                && args.bundle_identifier.is_none()
                && !args.no_modify,
            "Use --api-key with original bundle IDs, without --apple-id or --provision"
        );
        anyhow::ensure!(
            args.register_and_install || args.udid.as_deref().is_some_and(|s| !s.trim().is_empty()),
            "Supply a device with --udid"
        );
        args.preserve_capabilities = true;
    }
    anyhow::ensure!(
        !args.preserve_capabilities || args.tweaks.as_ref().is_none_or(Vec::is_empty),
        crate::tr!("I tweak non sono compatibili con la conservazione dei permessi.")
    );
    let local = args.pem_files.is_some() || args.p12.is_some();
    anyhow::ensure!(
        !(args.pem_files.is_some() && args.p12.is_some()),
        crate::tr!("Scegli PEM o P12.")
    );
    anyhow::ensure!(
        !args.no_modify
            || (!local
                && !args.apple_id
                && !args.preserve_capabilities
                && args.provisioning_files.is_empty()
                && args.package.is_file()),
        crate::tr!("No Modify richiede un’IPA senza opzioni di firma.")
    );
    anyhow::ensure!(
        args.p12.is_none() || !args.provisioning_files.is_empty(),
        crate::tr!("Seleziona i profili di provisioning.")
    );
    if !args.package.is_dir()
        && !args.apple_id
        && args.output.is_none()
        && !(args.register_and_install && (api || args.reviewed_digest.is_some()))
    {
        return Err(anyhow::anyhow!(crate::tr!(
            "-o/--output is required when signing an .ipa without --apple-id (ad-hoc mode)."
        )));
    }

    anyhow::ensure!(
        !args.preserve_capabilities || args.package.is_file(),
        crate::tr!("Use an IPA to preserve the original bundle")
    );
    if let Some(output) = &args.output {
        anyhow::ensure!(
            !output.exists(),
            crate::tr!(
                "Choose a new output file. Existing file: {}",
                output.display()
            )
        );
    }
    anyhow::ensure!(
        !args.apple_id || (!local && args.provisioning_files.is_empty()),
        crate::tr!("Use either Apple ID or local signing credentials")
    );
    anyhow::ensure!(
        !args.preserve_capabilities
            || args.apple_id
            || api
            || (local && !args.provisioning_files.is_empty()),
        crate::tr!("Use --apple-id or --pem with one --provision per app and extension")
    );
    let mut options = SignerOptions {
        preserve_capabilities: args.preserve_capabilities,
        custom_identifier: args.bundle_identifier,
        custom_name: args.name,
        custom_version: args.version,
        custom_icon: args.icon,
        tweaks: args.tweaks,
        support_file_sharing: args.file_sharing,
        ..Default::default()
    };

    let package = if args.package.is_dir() {
        None
    } else {
        Some(Package::new(args.package.clone())?)
    };
    let _stage = package.as_ref().map(super::entitlements::Stage);
    if let Some(digest) = args.reviewed_digest {
        let pkg = package
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!(crate::tr!("Review an IPA before signing")))?;
        anyhow::ensure!(
            archive_digest(pkg)? == digest,
            crate::tr!("Il file IPA è cambiato. Selezionalo di nuovo.")
        );
    }
    let bundle = if let Some(pkg) = &package {
        pkg.get_package_bundle()?
    } else {
        log::warn!(
            "{}",
            crate::tr!("⚠️  Signing bundle in place: {}", args.package.display())
        );
        if args.output.is_some() {
            log::warn!(
                "{}",
                crate::tr!(
                    "Note: -o/--output flag is ignored for .app bundles (in-place signing only)"
                )
            );
        }
        Bundle::new(&args.package)?
    };

    let original = if args.preserve_capabilities {
        let expected = super::entitlements::read(&bundle, false, false)?;
        anyhow::ensure!(
            api || args.apple_id || args.provisioning_files.len() == expected.len(),
            crate::tr!("Expected one profile per bundle ({})", expected.len())
        );
        Some(expected)
    } else {
        None
    };
    let device = if args.register_and_install {
        Some(select_transport(args.udid.clone(), args.wifi).await?)
    } else {
        None
    };

    let (mut signer, team_id_opt) = if args.no_modify {
        options.mode = SignerMode::None;
        (Signer::new(None, options), None)
    } else if let Some(p12) = args.p12 {
        report(Phase::Certificate);
        let data = tokio::fs::read(p12.path).await?;
        let identity = CertificateIdentity::from_pkcs12(&data, &p12.password)?;
        options.mode = SignerMode::Pem;
        (Signer::new(Some(identity), options), None)
    } else if api {
        report(Phase::Certificate);
        let udid = device
            .as_ref()
            .map(|d| d.udid.as_str())
            .or(args.udid.as_deref())
            .ok_or_else(|| anyhow::anyhow!("Missing UDID"))?;
        let bundles = original
            .clone()
            .ok_or_else(|| anyhow::anyhow!("Missing original app identifiers"))?
            .into_bundle_ids();
        let (identity, profiles) = args
            .connect
            .signing_material(
                args.pem_files,
                udid,
                device.as_ref().map(|d| d.name.as_str()),
                bundles,
            )
            .await?;
        options.mode = SignerMode::Pem;
        let mut signer = Signer::new(Some(identity), options);
        signer.provisioning_files = profiles;
        (signer, None)
    } else if let Some(pem_files) = args.pem_files {
        let cert_identity = CertificateIdentity::new_with_paths(Some(pem_files)).await?;
        options.mode = SignerMode::Pem;
        (Signer::new(Some(cert_identity), options), None)
    } else if args.apple_id {
        report(Phase::Account);
        let session = get_authenticated_account(args.confirmed_email.as_deref()).await?;
        let team_id = if let Some(id) = args.team_id {
            super::account::verify_team(&session, &id).await?;
            id
        } else {
            teams(&session, choose).await?
        };
        anyhow::ensure!(
            args.renewal_team
                .as_ref()
                .is_none_or(|expected| expected == &team_id),
            crate::tr!("Il team Apple selezionato non corrisponde all’app da rinnovare.")
        );
        report(Phase::Certificate);
        let cert_identity = CertificateIdentity::new_with_session(
            &session,
            get_data_path()?,
            "XAppSigner",
            &team_id,
        )
        .await?;

        options.mode = SignerMode::Pem;
        (
            Signer::new(Some(cert_identity), options),
            Some((session, team_id)),
        )
    } else {
        options.mode = SignerMode::Adhoc;
        (Signer::new(None, options), None)
    };

    for provision_path in args.provisioning_files {
        let prov = MobileProvision::load_with_path(&provision_path)?;
        if let Some(team) = &args.renewal_team {
            anyhow::ensure!(
                prov.entitlements()
                    .get("com.apple.developer.team-identifier")
                    .and_then(plist::Value::as_string)
                    == Some(team.as_str()),
                crate::tr!("Il profilo non appartiene al team dell’app da rinnovare.")
            );
        }
        signer.provisioning_files.push(prov);
    }

    if let Some((session, team_id)) = team_id_opt {
        report(Phase::Profiles);
        signer
            .modify_bundle(&bundle, &Some(team_id.clone()))
            .await?;

        if let Some(ref dev) = device {
            log::info!(
                "{}",
                if args.wifi {
                    "Registering Wi-Fi device"
                } else {
                    crate::tr!("Registering USB device")
                }
            );
            session
                .qh_ensure_device(&team_id, &dev.name, &dev.udid)
                .await?;
        }

        signer.register_bundle(&bundle, &session, &team_id).await?;
        if let Some(expected) = &original {
            super::entitlements::check_profiles(
                &bundle,
                &team_id,
                expected,
                args.allow_missing_multicast,
            )?;
        }
    } else {
        signer.modify_bundle(&bundle, &None).await?;
    }
    if !args.no_modify {
        report(Phase::Signing);
        signer.sign_bundle(&bundle).await?;
        report(Phase::Checking);
    }
    let verified = if let Some(expected) = &original {
        Some(super::entitlements::verify(
            &bundle,
            expected,
            args.allow_missing_multicast,
        )?)
    } else if local && args.reviewed_digest.is_some() {
        // Check the embedded profiles even when the input requested no special capabilities.
        Some(super::entitlements::read(&bundle, true, false)?.summary())
    } else {
        None
    };

    if let Some(dev) = device {
        report(Phase::Installing(0));
        let notify = report.clone();
        let progress = move |p| {
            notify(Phase::Installing(p));
            async {}
        };
        log::info!("{}", crate::tr!("Installing to device: {}", dev.name));
        dev.install_app(bundle.bundle_dir(), progress)
            .await
            .map_err(install_error)?;

        log::info!("{}", crate::tr!("Installation complete!"));
        if args.launch {
            use crate::PlistInfoTrait;
            let bundle_id = bundle
                .get_bundle_identifier()
                .ok_or_else(|| anyhow::anyhow!(crate::tr!("Missing bundle ID")))?;
            let pid = super::device::debug::launch(dev, &bundle_id).await?;
            println!("{bundle_id}  PID {pid}");
        }
    }
    if let Some(pkg) = &package {
        if let Some(output_path) = args.output {
            report(Phase::Saving);
            let archived_path = if args.no_modify {
                pkg.package_file().clone()
            } else {
                pkg.get_archive_based_on_path(bundle.bundle_dir())?
            };
            tokio::fs::copy(&archived_path, &output_path).await?;
            log::info!(
                "{}",
                crate::tr!("Saved package to: {}", output_path.display())
            );
        } else if !args.no_modify {
            log::info!(
                "{}",
                crate::tr!("Signed .ipa successfully (not archived, use -o to save)")
            );
        }
    }

    Ok(verified)
}
