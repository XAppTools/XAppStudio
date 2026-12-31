//! Versioned, synchronous C boundary for the Swift package. The caller schedules
//! each operation on a worker and copies the response before the callback returns.
use crate::{
    Package, PlistInfoTrait,
    commands::{account, build, device, entitlements, sign},
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{ffi::c_void, path::PathBuf};

#[derive(Deserialize)]
#[serde(try_from = "PathBuf")]
struct FilePath(PathBuf);

impl TryFrom<PathBuf> for FilePath {
    type Error = anyhow::Error;
    fn try_from(path: PathBuf) -> Result<Self> {
        ensure!(path.is_absolute(), "Expected an absolute file path");
        Ok(Self(path))
    }
}

#[derive(Deserialize)]
#[serde(tag = "method", rename_all = "camelCase", deny_unknown_fields)]
enum Identity {
    AdHoc {},
    Pem {
        files: Vec<FilePath>,
        profiles: Vec<FilePath>,
    },
    Apple {
        email: String,
        team: String,
    },
}

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "camelCase", deny_unknown_fields)]
enum Request {
    Tools {
        request: build::developer::Developer,
    },
    Connect {
        request: crate::commands::connect::Connect,
    },
    Project {
        project: FilePath,
        target: Option<String>,
        scheme: Option<String>,
        triple: Option<String>,
        configuration: Option<String>,
        sdk: Option<FilePath>,
        minimum: Option<String>,
        #[serde(rename = "minimumMacOS")]
        minimum_macos: Option<String>,
        #[serde(rename = "macSigning", default)]
        mac_signing: build::MacSigningMode,
        #[serde(rename = "macIdentity")]
        mac_identity: Option<FilePath>,
        #[serde(rename = "macEntitlements")]
        mac_entitlements: Option<FilePath>,
        #[serde(rename = "macProvision")]
        mac_provision: Option<FilePath>,
        #[serde(rename = "macHardenedRuntime", default)]
        mac_hardened_runtime: bool,
        #[serde(rename = "macTimestamp", default)]
        mac_timestamp: bool,
        output: Option<FilePath>,
        plan: bool,
    },
    Inspect {
        package: FilePath,
        verify: bool,
    },
    Sign {
        package: FilePath,
        output: FilePath,
        identity: Identity,
        preserve: bool,
        wifi: Option<bool>,
        install: Option<String>,
    },
    Devices {
        wifi: Option<bool>,
    },
    Install {
        wifi: Option<bool>,
        udid: String,
        package: FilePath,
    },
    Launch {
        wifi: Option<bool>,
        udid: String,
        bundle: String,
    },
    Uninstall {
        wifi: Option<bool>,
        udid: String,
        bundle: String,
    },
    Teams {
        email: String,
    },
    AppIds {
        email: String,
        team: String,
    },
    Certificates {
        email: String,
        team: String,
    },
}

fn required(text: &str) -> Result<()> {
    ensure!(!text.trim().is_empty(), "Expected a nonempty identifier");
    Ok(())
}

async fn invoke(request: Request) -> Result<Value> {
    match request {
        Request::Tools { request } => request.run(),
        Request::Connect { request } => request.run().await,
        Request::Project {
            project,
            target,
            scheme,
            triple,
            configuration,
            sdk,
            minimum,
            minimum_macos,
            mac_signing,
            mac_identity,
            mac_entitlements,
            mac_provision,
            mac_hardened_runtime,
            mac_timestamp,
            output,
            plan,
        } => {
            let args = build::BuildArgs {
                project: project.0,
                target,
                scheme,
                triple,
                configuration,
                sdk: sdk.map(|p| p.0),
                explicit_sdk_only: true,
                ios_version: minimum,
                macos_version: minimum_macos,
                mac_signing,
                mac_identity: mac_identity.map(|p| p.0),
                mac_entitlements: mac_entitlements.map(|p| p.0),
                mac_provision: mac_provision.map(|p| p.0),
                mac_hardened_runtime,
                mac_timestamp,
                output: output.map(|p| p.0),
                plan,
                ..Default::default()
            };
            if plan {
                ensure!(args.output.is_none(), "A plan cannot have an output path");
                return build::xcode::describe(&args);
            }
            let (product, mut report) = build::compile_report(&args)?;
            report["kind"] = product.kind.into();
            report["path"] = product
                .path
                .to_str()
                .context("Non-UTF8 product path")?
                .into();
            Ok(report)
        }
        Request::Inspect { package, verify } => {
            let archive = Package::new(package.0)?;
            let _stage = entitlements::Stage(&archive);
            let bundle = archive.get_package_bundle()?;
            let requirements = entitlements::read(&bundle, verify, false)?;
            let rights = requirements.summary();
            Ok(json!({
                "bundleID": bundle.get_bundle_identifier().context("Missing bundle ID")?,
                "name":bundle.get_name(), "version":bundle.get_version(),
                "bundleIDs":requirements.into_bundle_ids(), "healthKit":rights.health,
                "multicast":rights.multicast, "appGroups":rights.groups,
                "additionalEntitlements":rights.additional.keys().collect::<Vec<_>>()
            }))
        }
        Request::Sign {
            package,
            output,
            identity,
            preserve,
            wifi,
            install,
        } => {
            ensure!(package.0.is_file(), "Select an IPA file");
            if let Some(id) = &install {
                required(id)?;
            }
            let mut args = sign::SignArgs {
                package: package.0,
                output: Some(output.0),
                preserve_capabilities: preserve,
                register_and_install: install.is_some(),
                udid: install,
                wifi: wifi.unwrap_or(false),
                ..Default::default()
            };
            match identity {
                Identity::AdHoc {} => ensure!(
                    !args.register_and_install,
                    "Ad hoc signing cannot install on an iPhone"
                ),
                Identity::Pem { files, profiles } => {
                    ensure!(
                        !files.is_empty() && !profiles.is_empty(),
                        "Provide PEM files and provisioning profiles"
                    );
                    args.pem_files = Some(files.into_iter().map(|p| p.0).collect());
                    args.provisioning_files = profiles.into_iter().map(|p| p.0).collect();
                }
                Identity::Apple { email, team } => {
                    required(&email)?;
                    required(&team)?;
                    args.apple_id = true;
                    args.confirmed_email = Some(email);
                    args.team_id = Some(team);
                }
            }
            sign::run(args, |_| anyhow::bail!("Select a team"), |_| {}).await?;
            Ok(Value::Null)
        }
        Request::Devices { wifi } => {
            let ids: Vec<_> = device::devices(wifi.unwrap_or(false))
                .await?
                .into_iter()
                .map(|d| d.udid)
                .collect();
            Ok(json!(ids))
        }
        Request::Install {
            wifi,
            udid,
            package,
        } => {
            required(&udid)?;
            ensure!(package.0.is_file(), "Select an IPA file");
            device::execute(device::DeviceArgs {
                udid: Some(udid),
                wifi: wifi.unwrap_or(false),
                install: Some(package.0),
                pairing: false,
                pairing_path: None,
                pairing_app_identifier: None,
            })
            .await?;
            Ok(Value::Null)
        }
        Request::Launch { wifi, udid, bundle } => {
            required(&udid)?;
            required(&bundle)?;
            let phone = device::select_transport(Some(udid), wifi.unwrap_or(false)).await?;
            Ok(json!(device::debug::launch(phone, &bundle).await?))
        }
        Request::Uninstall { wifi, udid, bundle } => {
            required(&udid)?;
            required(&bundle)?;
            let phone = device::select_transport(Some(udid), wifi.unwrap_or(false)).await?;
            device::uninstall_from(phone, &bundle).await?;
            Ok(Value::Null)
        }
        Request::Teams { email } => {
            required(&email)?;
            Ok(serde_json::to_value(
                account::list_teams(Some(&email)).await?,
            )?)
        }
        Request::AppIds { email, team } => {
            required(&email)?;
            required(&team)?;
            let session = account::get_authenticated_account(Some(&email)).await?;
            account::verify_team(&session, &team).await?;
            let apps = session.v1_list_app_ids(&team, None).await?.data;
            Ok(Value::Array(apps.into_iter().map(|app|json!({
                "id": app.id, "name":app.attributes.name, "bundleID":app.attributes.identifier,
                "wildcard":app.attributes.wildcard
            })).collect()))
        }
        Request::Certificates { email, team } => {
            required(&email)?;
            required(&team)?;
            let inventory = account::certificates::manage(email, Some(team), None, |_| {
                anyhow::bail!("Select a team")
            })
            .await?;
            Ok(Value::Array(inventory.entries.into_iter().map(|c|json!({
                "id":c.id,"serial":c.serial,"name":c.name,"expires":c.expires.to_xml_format()
            })).collect()))
        }
    }
}

fn call(bytes: &[u8]) -> Result<Vec<u8>> {
    let request: Request = serde_json::from_slice(bytes)?;
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    Ok(serde_json::to_vec(&runtime.block_on(invoke(request))?)?)
}

type Reply = extern "C" fn(*mut c_void, bool, *const u8, usize);

/// # Safety
/// The caller keeps input readable for len bytes and context valid during this
/// call. The reply callback must copy the borrowed bytes and must not unwind.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xapp_call_v1(
    input: *const u8,
    len: usize,
    context: *mut c_void,
    reply: Reply,
) {
    let result = std::panic::catch_unwind(|| {
        ensure!(
            !input.is_null() && len <= isize::MAX as usize,
            "Invalid request buffer"
        );
        call(unsafe { std::slice::from_raw_parts(input, len) })
    });
    let (ok, data) = match result {
        Ok(Ok(bytes)) => (true, bytes),
        Ok(Err(err)) => (false, format!("{err:#}").into_bytes()),
        Err(_) => (false, b"Internal XAppStudio failure".to_vec()),
    };
    reply(context, ok, data.as_ptr(), data.len());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_invalid_inputs_before_io() {
        assert!(
            serde_json::from_str::<Request>(r#"{"operation":"devices","unknown":true}"#).is_err()
        );
        for input in [
            r#"{"operation":"inspect","package":"relative.ipa","verify":false}"#,
            r#"{"operation":"launch","udid":"","bundle":"com.example.app"}"#,
            r#"{"operation":"uninstall","udid":"phone","bundle":" "}"#,
            r#"{"operation":"teams","email":""}"#,
        ] {
            assert!(call(input.as_bytes()).is_err(), "{input}");
        }
    }
}
