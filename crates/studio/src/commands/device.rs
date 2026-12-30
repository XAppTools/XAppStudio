pub mod debug;

use std::path::PathBuf;

use crate::{Device, Package};
use anyhow::{Context, Error, Ok, Result};
use clap::Args;
use dialoguer::Select;
use idevice::{
    IdeviceService,
    installation_proxy::InstallationProxyClient,
    usbmuxd::{UsbmuxdAddr, UsbmuxdConnection},
};

#[derive(Debug, Args)]
#[command(arg_required_else_help = true)]
pub struct DeviceArgs {
    #[arg(help = crate::tr!("Device UDID to target (optional, will prompt if not provided)"))]
    #[arg(short = 'u', long = "udid", value_name = "UDID")]
    pub udid: Option<String>,
    #[arg(help = crate::tr!("Install app at specified path to device (.ipa, .app)"))]
    #[arg(short = 'i', long = "install", value_name = "PATH")]
    pub install: Option<PathBuf>,
    #[arg(help = crate::tr!("Install pairing record from specified path to device"))]
    #[arg(short = 'p', long = "pairing", requires = "pairing_path")]
    pub pairing: bool,
    #[arg(help = crate::tr!("Path to pairing record to install (i.e. /Documents/pairingFile.plist)"))]
    #[arg(long = "pairing-path", value_name = "PATH", requires = "pairing")]
    pub pairing_path: Option<PathBuf>,
    #[arg(help = crate::tr!("App identifier for the app to use for pairing record installation (optional, will prompt if not provided)"))]
    #[arg(long = "pairing-app-identifier", value_name = "IDENTIFIER")]
    pub pairing_app_identifier: Option<String>,
}

pub(super) fn install_error(error: crate::Error) -> anyhow::Error {
    use idevice::{IdeviceError, installation_proxy::InstallationProxyError};
    let crate::Error::Idevice(IdeviceError::InstallationProxy(reason)) = &error else {
        return error.into();
    };
    let detail = match reason {
        InstallationProxyError::OperationFailed(message) => message.to_ascii_lowercase(),
        InstallationProxyError::MalformedPackageArchive(_) => "invalid package".into(),
        _ => return error.into(),
    };
    let hint = if detail.contains("entitlement") {
        crate::tr!("Verifica le capacità autorizzate dai profili dell’app e delle estensioni.")
    } else if detail.contains("provision") {
        crate::tr!("Verifica App ID, scadenza e UDID nei profili. Controlla anche Profili USB.")
    } else if detail.contains("signature") || detail.contains("verification failed") {
        crate::tr!("Verifica il certificato e la firma dell’app e dei componenti incorporati.")
    } else if detail.contains("minimumosversion") || detail.contains("requires a newer version") {
        crate::tr!("Confronta la versione minima dell’app con la versione iOS del dispositivo.")
    } else if detail.contains("not enough space") || detail.contains("no space left") {
        crate::tr!("Controlla lo spazio disponibile sull’iPhone nei dettagli avanzati.")
    } else if detail.contains("invalid package") {
        crate::tr!("Verifica la struttura del pacchetto e il contenuto di Payload.")
    } else {
        crate::tr!("Installazione rifiutata. Consulta il messaggio di iOS e il syslog USB.")
    };
    anyhow::Error::new(error).context(hint)
}

#[test]
fn installation_preserves_device_error_and_adds_relevant_hint() {
    use idevice::{IdeviceError, installation_proxy::InstallationProxyError};
    let reason = InstallationProxyError::OperationFailed("Invalid provisioning profile".into());
    let error = install_error(IdeviceError::InstallationProxy(reason).into());
    let message = format!("{error:#}");
    assert!(message.contains("UDID") && message.contains("Invalid provisioning profile"));
}

pub async fn execute(args: DeviceArgs) -> Result<()> {
    let device = select_device(args.udid).await?;

    if let Some(app_path) = args.install {
        let mut app_path = app_path;

        if !app_path.is_dir() {
            app_path = Package::new(app_path)?
                .get_package_bundle()?
                .bundle_dir()
                .clone();
        }

        log::info!(
            "{}",
            crate::tr!("Installing app at {:?} to device {}", app_path, device.name)
        );
        device
            .install_app(&app_path, |progress| async move {
                log::info!("{}", progress);
            })
            .await
            .map_err(install_error)?;
    }

    if args.pairing
        && let Some(pairing_path) = args.pairing_path
    {
        log::info!(
            "{}",
            crate::tr!(
                "Installing pairing record from {:?} to device {}",
                pairing_path,
                device.name
            )
        );
        let app_identifier = if let Some(identifier) = args.pairing_app_identifier {
            identifier
        } else {
            apps(&device).await?
        };
        device
            .install_pairing_record(&app_identifier, pairing_path.to_str().unwrap())
            .await?;
    }

    Ok(())
}

/// Keep network devices out of both device pickers.
pub async fn usb_devices() -> Result<Vec<idevice::usbmuxd::UsbmuxdDevice>> {
    let service = if cfg!(windows) {
        crate::tr!("Verifica che Apple Devices sia installato e attivo.")
    } else {
        crate::tr!("Verifica che usbmuxd sia installato, attivo e accessibile al tuo utente.")
    };
    let mut muxer = UsbmuxdConnection::default().await.context(service)?;
    let mut devices = muxer.get_devices().await.context(service)?;
    devices.retain(|d| matches!(d.connection_type, idevice::usbmuxd::Connection::Usb));
    Ok(devices)
}

pub async fn select_device(device_udid: Option<String>) -> Result<Device> {
    let mut devices = usb_devices().await?;
    if let Some(id) = device_udid {
        devices.retain(|d| id.eq_ignore_ascii_case(&d.udid));
        anyhow::ensure!(devices.len() <= 1, crate::tr!("Ambiguous USB identifier"));
    }
    if devices.len() == 1 {
        return Ok(Device::new(devices.remove(0)).await);
    }
    if devices.is_empty() {
        return Err(anyhow::anyhow!(crate::tr!(
            "No matching USB device. Unlock the iPhone, trust the PC and check --udid."
        )));
    }

    let mut devices = futures::future::join_all(devices.into_iter().map(Device::new)).await;

    let selection = Select::new()
        .with_prompt(crate::tr!("Select a device to register and install to"))
        .items(&devices)
        .default(0)
        .interact()?;

    Ok(devices.swap_remove(selection))
}

async fn apps(device: &Device) -> Result<String, Error> {
    const INSTALLATION_LABEL: &str = "App Installation";
    let p = device.usbmuxd_device.clone().unwrap().to_provider(
        UsbmuxdAddr::from_env_var().unwrap_or_default(),
        INSTALLATION_LABEL,
    );

    let mut lpc = InstallationProxyClient::connect(&p).await.map_err(|e| {
        anyhow::anyhow!(crate::tr!(
            "Failed to create installation proxy client: {}",
            e
        ))
    })?;

    let ia = lpc
        .get_apps(Some("User"), None)
        .await
        .map_err(|e| anyhow::anyhow!(crate::tr!("Failed to get installed apps: {}", e)))?;

    let app_names: Vec<_> = ia.keys().collect();

    let selection = Select::new()
        .items(&app_names)
        .default(0)
        .with_prompt(crate::tr!("Select an installed app"))
        .interact()?;

    Ok(app_names[selection].clone())
}
