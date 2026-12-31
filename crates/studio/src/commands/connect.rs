//! Team keys remain on disk. Bearer tokens exist only for this request sequence.
use anyhow::{Context, Result, ensure};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as URL64},
};
use reqwest::{Client, Method, Url};
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair as SigningKey},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::Write,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Debug, clap::Args, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connect {
    #[arg(long)]
    pub key: PathBuf,
    #[arg(long)]
    pub key_id: String,
    #[arg(long)]
    pub issuer: String,
    #[command(subcommand)]
    pub action: Action,
}
#[derive(Debug, clap::Subcommand, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Action {
    /// Verify team access without modifying resources.
    Auth,
    Profiles,
    Certificates,
    Devices,
    Bundles,
    Download {
        id: String,
        output: PathBuf,
    },
    Create {
        #[arg(long)]
        name: String,
        #[arg(long)]
        profile_type: String,
        #[arg(long)]
        bundle: String,
        #[arg(long, value_delimiter = ',', required = true)]
        certificates: Vec<String>,
        #[arg(long, value_delimiter = ',')]
        #[serde(default)]
        devices: Vec<String>,
    },
    Delete {
        id: String,
        #[arg(long)]
        confirm: String,
    },
}
const BASE: &str = "https://api.appstoreconnect.apple.com/v1/";
fn id(s: &str) -> Result<&str> {
    ensure!(
        !s.is_empty()
            && s.len() <= 128
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
        "Expected an Apple resource ID"
    );
    Ok(s)
}
fn token(key: &SigningKey, kid: &str, issuer: &str, now: u64) -> Result<String> {
    let header = json!({"alg":"ES256","kid":id(kid)?,"typ":"JWT"});
    let claims = json!({"iss":uuid::Uuid::parse_str(issuer)?.to_string(),"iat":now,"exp":now+600,"aud":"appstoreconnect-v1"});
    let input = format!(
        "{}.{}",
        URL64.encode(header.to_string()),
        URL64.encode(claims.to_string())
    );
    let sig = key
        .sign(&SystemRandom::new(), input.as_bytes())
        .map_err(|_| anyhow::anyhow!("Unable to sign Apple token"))?;
    Ok(format!("{input}.{}", URL64.encode(sig.as_ref())))
}
fn links(kind: &str, ids: &[String]) -> Result<Value> {
    let items = ids
        .iter()
        .map(|s| Ok(json!({"type":kind,"id":id(s)?})))
        .collect::<Result<Vec<_>>>()?;
    Ok(json!({"data":items}))
}
fn profile(
    name: &str,
    ty: &str,
    bundle: &str,
    certs: &[String],
    devices: &[String],
) -> Result<Value> {
    ensure!(
        !name.trim().is_empty() && !ty.is_empty() && !certs.is_empty(),
        "Supply a profile name, type and certificate IDs"
    );
    let mut relations = json!({"bundleId":{"data":{"type":"bundleIds","id":id(bundle)?}},"certificates":links("certificates",certs)?});
    if !devices.is_empty() {
        relations["devices"] = links("devices", devices)?;
    }
    Ok(
        json!({"data":{"type":"profiles","attributes":{"name":name,"profileType":ty},"relationships":relations}}),
    )
}
fn page(url: &str, resource: &str) -> Result<Url> {
    let u = Url::parse(url)?;
    ensure!(
        u.origin() == Url::parse(BASE)?.origin()
            && u.username().is_empty()
            && u.password().is_none()
            && u.path() == format!("/v1/{resource}"),
        "Invalid Apple pagination link"
    );
    Ok(u)
}
impl Connect {
    pub async fn run(self) -> Result<Value> {
        use Action::*;
        let (method, resource, body) = match &self.action {
            Auth | Bundles => (Method::GET, "bundleIds".into(), None),
            Profiles => (Method::GET, "profiles".into(), None),
            Devices => (Method::GET, "devices".into(), None),
            Certificates => (Method::GET, "certificates".into(), None),
            Download { id: i, output } => {
                ensure!(!output.try_exists()?, "Choose a new profile destination");
                (Method::GET, format!("profiles/{}", id(i)?), None)
            }
            Delete { id: i, confirm } => {
                ensure!(
                    confirm == i,
                    "Repeat the profile ID with --confirm to delete it"
                );
                (Method::DELETE, format!("profiles/{}", id(i)?), None)
            }
            Create {
                name,
                profile_type,
                bundle,
                certificates,
                devices,
            } => (
                Method::POST,
                "profiles".into(),
                Some(profile(name, profile_type, bundle, certificates, devices)?),
            ),
        };
        let api = Api::open(&self.key, &self.key_id, &self.issuer)?;
        if matches!(self.action, Auth) {
            api.request(
                Method::GET,
                page(&format!("{BASE}{resource}?limit=1"), &resource)?,
                None,
            )
            .await?["data"]
                .as_array()
                .context("Expected Apple bundle IDs")?;
            return Ok(json!({"authenticated":true}));
        }
        let mut items = Vec::new();
        if let Download { id, output } = &self.action {
            let value = api
                .request(method, page(&format!("{BASE}{resource}"), &resource)?, None)
                .await?;
            ensure!(
                value["data"]["id"] == *id && value["data"]["type"] == "profiles",
                "Unexpected profile"
            );
            let bytes = STANDARD.decode(
                value["data"]["attributes"]["profileContent"]
                    .as_str()
                    .context("Missing profileContent")?,
            )?;
            ensure!(!bytes.is_empty(), "Empty profile");
            let path = std::path::absolute(output)?;
            let mut file =
                tempfile::NamedTempFile::new_in(path.parent().context("Invalid output")?)?;
            file.write_all(&bytes)?;
            file.persist_noclobber(&path)?;
            return Ok(json!({"output":path}));
        }
        if method == Method::DELETE {
            api.request(method, page(&format!("{BASE}{resource}"), &resource)?, None)
                .await?;
            return Ok(json!({"deleted":resource}));
        }
        for row in api.rows(&resource, body).await? {
            let a = &row["attributes"];
            items.push(json!({"id":row["id"].as_str().context("Missing Apple ID")?,"name":a["name"],"type":a["profileType"],"state":a["profileState"],"expires":a["expirationDate"],"uuid":a["uuid"],"identifier":a["identifier"],"serial":a["serialNumber"],"udid":a["udid"]}));
        }
        Ok(json!(items))
    }
}

struct Api<'a> {
    key: SigningKey,
    key_id: &'a str,
    issuer: &'a str,
    client: Client,
}

impl<'a> Api<'a> {
    fn open(path: &std::path::Path, key_id: &'a str, issuer: &'a str) -> Result<Self> {
        let pem = pem::parse(std::fs::read(path)?)?;
        ensure!(pem.tag() == "PRIVATE KEY", "Expected a PKCS#8 team key");
        let key = SigningKey::from_pkcs8(
            &ECDSA_P256_SHA256_FIXED_SIGNING,
            pem.contents(),
            &SystemRandom::new(),
        )
        .map_err(|_| anyhow::anyhow!("Expected an App Store Connect team key (.p8)"))?;
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(60))
            .build()?;
        Ok(Self {
            key,
            key_id,
            issuer,
            client,
        })
    }
    async fn request(&self, method: Method, url: Url, body: Option<&Value>) -> Result<Value> {
        let jwt = token(
            &self.key,
            self.key_id,
            self.issuer,
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
        )?;
        let mut request = self.client.request(method.clone(), url).bearer_auth(jwt);
        if let Some(value) = body {
            request = request.json(value);
        }
        let response = request.send().await?;
        let status = response.status();
        if !status.is_success() {
            let error = response.json::<Value>().await.unwrap_or_default();
            anyhow::bail!(
                "Apple {status}: {}",
                error["errors"][0]["detail"]
                    .as_str()
                    .unwrap_or("Check team key, role and resource IDs")
            );
        }
        if method == Method::DELETE {
            return Ok(Value::Null);
        }
        Ok(response.json().await?)
    }
    async fn rows(&self, resource: &str, body: Option<Value>) -> Result<Vec<Value>> {
        let method = if body.is_some() {
            Method::POST
        } else {
            Method::GET
        };
        let mut url = page(&format!("{BASE}{resource}"), &resource)?;
        if method == Method::GET {
            match resource {
                "profiles" => {
                    url.query_pairs_mut().append_pair(
                        "fields[profiles]",
                        "name,profileType,profileState,expirationDate,uuid,profileContent",
                    );
                }
                "certificates" => {
                    url.query_pairs_mut().append_pair("fields[certificates]","name,certificateType,serialNumber,expirationDate,certificateContent,activated");
                }
                _ => {}
            }
        }
        let mut seen = std::collections::HashSet::new();
        let mut items = Vec::new();
        loop {
            ensure!(seen.insert(url.clone()), "Repeated Apple pagination link");
            let mut value = self.request(method.clone(), url, body.as_ref()).await?;
            let rows = if method == Method::POST {
                vec![value["data"].take()]
            } else {
                value["data"]
                    .as_array_mut()
                    .map(std::mem::take)
                    .context("Expected Apple resource array")?
            };
            for row in rows {
                ensure!(row["type"] == resource, "Unexpected Apple resource");
                items.push(row);
            }
            if method == Method::POST || value["links"]["next"].is_null() {
                break;
            }
            url = page(
                value["links"]["next"]
                    .as_str()
                    .context("Invalid next link")?,
                &resource,
            )?;
        }
        Ok(items)
    }
}
#[derive(Debug, Default, clap::Args)]
pub struct KeyOptions {
    /// App Store Connect team key (.p8). Create or reuse a development identity. Supply --pem to select one.
    #[arg(long, requires_all=["key_id","issuer"])]
    pub api_key: Option<PathBuf>,
    #[arg(long, requires = "api_key")]
    key_id: Option<String>,
    #[arg(long, requires = "api_key")]
    issuer: Option<String>,
}

fn matching_profile(
    row: &Value,
    cert: &[u8],
    udid: &str,
) -> Result<Option<crate::MobileProvision>> {
    let a = &row["attributes"];
    if a["profileState"] != "ACTIVE" || a["profileType"] != "IOS_APP_DEVELOPMENT" {
        return Ok(None);
    }
    let bytes = STANDARD.decode(
        a["profileContent"]
            .as_str()
            .context("Missing profileContent")?,
    )?;
    let profile = crate::MobileProvision::load_with_bytes(bytes)?;
    let plist = crate::MobileProvision::profile_plist(&profile.data)?;
    if SystemTime::from(*profile.expiration_date()) <= SystemTime::now()
        || !plist
            .get("DeveloperCertificates")
            .and_then(plist::Value::as_array)
            .is_some_and(|cs| cs.iter().any(|c| c.as_data() == Some(cert)))
        || !plist
            .get("ProvisionedDevices")
            .and_then(plist::Value::as_array)
            .is_some_and(|ds| {
                ds.iter()
                    .any(|d| d.as_string().is_some_and(|s| s.eq_ignore_ascii_case(udid)))
            })
    {
        return Ok(None);
    }
    Ok(Some(profile))
}

fn resource_id(row: &Value) -> Result<String> {
    Ok(id(row["id"].as_str().context("Missing Apple resource ID")?)?.to_owned())
}

fn certificate_der(identity: &crate::CertificateIdentity) -> Result<Vec<u8>> {
    let cert = identity
        .cert
        .as_ref()
        .context("Supply a development certificate with --pem")?;
    let key = identity
        .key
        .as_ref()
        .context("Supply the signing private key with --pem")?;
    ensure!(
        key.as_key_info_signer().public_key_data() == cert.public_key_data(),
        "The private key does not match the development certificate"
    );
    ensure!(
        cert.time_constraints_valid(None),
        "Supply a currently valid development certificate"
    );
    Ok(cert.constructed_data().to_vec())
}

fn development_certificate(row: &Value) -> Result<Option<Vec<u8>>> {
    let a = &row["attributes"];
    if !matches!(
        a["certificateType"].as_str(),
        Some("IOS_DEVELOPMENT" | "DEVELOPMENT")
    ) || a["activated"] == false
    {
        return Ok(None);
    }
    Ok(Some(
        STANDARD.decode(
            a["certificateContent"]
                .as_str()
                .context("Missing development certificate content")?,
        )?,
    ))
}

async fn managed_certificate<F: std::future::Future<Output = Result<Vec<Value>>>>(
    key: &crate::DevelopmentKey,
    certificates: &[Value],
    rows: &mut impl FnMut(&'static str, Option<Value>) -> F,
) -> Result<(crate::CertificateIdentity, String)> {
    for row in certificates {
        if let Some(der) = development_certificate(row)?
            && let Some(identity) = key.identity(&der)?
        {
            return Ok((identity, resource_id(row)?));
        }
    }
    let body = json!({"data":{"type":"certificates","attributes":{"certificateType":"DEVELOPMENT","csrContent":key.request()?}}});
    let created = rows("certificates", Some(body)).await.context(
        "Cannot issue an Apple Development certificate. Check permissions and certificate limits. No certificate was revoked",
    )?;
    let row = created.first().context("Missing issued certificate")?;
    let der =
        development_certificate(row)?.context("Expected an active development certificate")?;
    let identity = key
        .identity(&der)?
        .context("Apple returned an expired or mismatched certificate")?;
    Ok((identity, resource_id(row)?))
}

impl KeyOptions {
    pub(super) async fn signing_material(
        &self,
        pem: Option<Vec<PathBuf>>,
        udid: &str,
        device_name: Option<&str>,
        bundles: std::collections::BTreeSet<String>,
    ) -> Result<(crate::CertificateIdentity, Vec<crate::MobileProvision>)> {
        let issuer = self.issuer.as_deref().context("Missing --issuer")?;
        let api = Api::open(
            self.api_key.as_deref().context("Missing --api-key")?,
            self.key_id.as_deref().context("Missing --key-id")?,
            issuer,
        )?;
        let mut rows = |resource: &'static str, body| api.rows(resource, body);
        // Acquire the lock before discovery so concurrent automatic jobs do not
        // act on a stale device list or issue certificates for the same key.
        enum Source {
            Supplied(crate::CertificateIdentity, Vec<u8>),
            Automatic(crate::DevelopmentKey),
        }
        let source = if let Some(files) = pem {
            let identity = crate::CertificateIdentity::new_with_paths(Some(files)).await?;
            let der = certificate_der(&identity)?;
            Source::Supplied(identity, der)
        } else {
            let issuer = uuid::Uuid::parse_str(issuer)?;
            Source::Automatic(
                tokio::task::spawn_blocking(move || {
                    crate::DevelopmentKey::open(crate::get_data_path()?, issuer)
                })
                .await??,
            )
        };
        let devices = rows("devices", None).await?;
        let device = find_device(&devices, udid)?;
        let registered = rows("bundleIds", None).await?;
        let certificates = rows("certificates", None).await?;
        let profiles = rows("profiles", None).await?;
        let (identity, certificate, der) = match source {
            Source::Supplied(identity, der) => {
                let mut found = None;
                for row in &certificates {
                    if development_certificate(row)?.as_deref() == Some(der.as_slice()) {
                        found = Some(resource_id(row)?);
                        break;
                    }
                }
                let id = found.context(
                "Supply a development certificate from this team or omit --pem for automatic issuance",
            )?;
                (identity, id, der)
            }
            Source::Automatic(ref key) => {
                let (identity, id) = managed_certificate(key, &certificates, &mut rows).await?;
                let der = certificate_der(&identity)?;
                (identity, id, der)
            }
        };
        let resources = Resources {
            device,
            device_name,
            udid,
            registered,
            profiles,
            certificate,
            der,
        };
        let profiles = provision(resources, bundles, rows).await?;
        Ok((identity, profiles))
    }
}

fn find_device(devices: &[Value], udid: &str) -> Result<Option<String>> {
    if let Some(row) = devices.iter().find(|r| {
        r["attributes"]["udid"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(udid))
    }) {
        let a = &row["attributes"];
        ensure!(
            a["platform"] == "IOS" && a["status"] == "ENABLED",
            "Enable the existing iOS device in the developer account"
        );
        return Ok(Some(resource_id(row)?));
    }
    let hex = |s: &str| s.bytes().all(|c| c.is_ascii_hexdigit());
    ensure!(
        udid.len() == 40 && hex(udid)
            || udid
                .split_once('-')
                .is_some_and(|(a, b)| a.len() == 8 && b.len() == 16 && hex(a) && hex(b)),
        "Supply a valid iOS device UDID"
    );
    Ok(None)
}

struct Resources<'a> {
    device: Option<String>,
    device_name: Option<&'a str>,
    udid: &'a str,
    registered: Vec<Value>,
    profiles: Vec<Value>,
    certificate: String,
    der: Vec<u8>,
}

async fn provision<F: std::future::Future<Output = Result<Vec<Value>>>>(
    resources: Resources<'_>,
    bundles: std::collections::BTreeSet<String>,
    mut rows: impl FnMut(&'static str, Option<Value>) -> F,
) -> Result<Vec<crate::MobileProvision>> {
    let Resources {
        device,
        device_name,
        udid,
        registered,
        profiles,
        certificate,
        der,
    } = resources;
    let der = der.as_slice();
    let device = if let Some(id) = device {
        id
    } else {
        let name = device_name
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("XAppStudio {}", &udid[udid.len() - 6..]));
        let body = json!({"data":{"type":"devices","attributes":{"platform":"IOS","udid":udid,"name":name}}});
        let created = rows("devices", Some(body)).await?;
        find_device(&created, udid)?.context("Apple did not return the registered device")?
    };
    let mut pending = std::collections::BTreeMap::new();
    for bundle in bundles {
        let matches = |row: &&Value| {
            row["attributes"]["identifier"] == bundle
                && matches!(
                    row["attributes"]["platform"].as_str(),
                    Some("IOS" | "UNIVERSAL")
                )
        };
        let resource = if let Some(row) = registered.iter().find(matches) {
            resource_id(row)?
        } else {
            let name = format!("XAppStudio {}", uuid::Uuid::new_v4());
            let body = json!({"data":{"type":"bundleIds","attributes":{"platform":"IOS","identifier":bundle,"name":name}}});
            let created = rows("bundleIds", Some(body))
                .await
                .with_context(|| format!("Cannot register {bundle}"))?;
            resource_id(
                created
                    .iter()
                    .find(matches)
                    .context("Apple returned a different bundle identifier or platform")?,
            )?
        };
        pending.insert(bundle, resource);
    }
    let mut result = Vec::new();
    for row in profiles {
        if let Some(provision) = matching_profile(&row, der, udid)?
            && let Some(bundle) = provision.bundle_id()
            && pending.remove(&bundle).is_some()
        {
            result.push(provision);
        }
    }
    for (bundle, resource) in pending {
        let name = format!("XAppStudio {}", uuid::Uuid::new_v4());
        let body = profile(
            &name,
            "IOS_APP_DEVELOPMENT",
            &resource,
            std::slice::from_ref(&certificate),
            std::slice::from_ref(&device),
        )?;
        let created = rows("profiles", Some(body)).await?;
        let provision = matching_profile(
            created.first().context("Missing created profile")?,
            der,
            udid,
        )?
        .filter(|p| p.bundle_id().as_ref() == Some(&bundle))
        .context("Created profile does not match the app, device and certificate")?;
        result.push(provision);
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample_profile(bundle: &str, udid: &str) -> Value {
        let xml = r#"<plist version="1.0"><dict>
        <key>ExpirationDate</key><date>2099-01-01T00:00:00Z</date>
        <key>Entitlements</key><dict><key>application-identifier</key><string>ABCDEFGHIJ.org.example.demo</string></dict>
        <key>ProvisionedDevices</key><array><string>DEVICE</string></array>
        <key>DeveloperCertificates</key><array><data>YWJj</data></array>
        </dict></plist>"#;
        json!({"attributes":{"profileType":"IOS_APP_DEVELOPMENT","profileState":"ACTIVE","profileContent":STANDARD.encode(xml.replace("org.example.demo",bundle).replace("DEVICE",udid))}})
    }

    #[tokio::test]
    async fn development_certificate_is_issued_once_and_checked() -> Result<()> {
        let root = tempfile::tempdir()?;
        let issuer = uuid::Uuid::new_v4();
        let key = crate::DevelopmentKey::open(root.path().to_owned(), issuer)?;
        // Use the temporary issuer key to stand in for Apple's certificate response.
        let path = root
            .path()
            .join("connect")
            .join(issuer.to_string())
            .join(if cfg!(windows) {
                "key.dpapi"
            } else {
                "key.pem"
            });
        let pem = xstore::secrets::decode(&std::fs::read(path)?)?;
        let mut params = rcgen::CertificateParams::new(vec![]);
        params.alg = &rcgen::PKCS_RSA_SHA256;
        params.key_pair = Some(rcgen::KeyPair::from_pem(std::str::from_utf8(&pem)?)?);
        let der = rcgen::Certificate::from_params(params)?.serialize_der()?;
        let record = json!({"id":"CERT","attributes":{"certificateContent":STANDARD.encode(&der),"certificateType":"DEVELOPMENT"}});
        let mut requests = 0;
        let mut issue = |resource: &'static str, body: Option<Value>| {
            requests += 1;
            assert_eq!(resource, "certificates");
            let body = body.unwrap();
            let attributes = &body["data"]["attributes"];
            assert_eq!(attributes["certificateType"], "DEVELOPMENT");
            assert!(
                attributes["csrContent"]
                    .as_str()
                    .unwrap()
                    .starts_with("-----BEGIN CERTIFICATE REQUEST-----")
            );
            assert!(!body.to_string().contains("PRIVATE KEY"));
            std::future::ready(Ok(vec![record.clone()]))
        };
        let (identity, cert) = managed_certificate(&key, &[], &mut issue).await?;
        assert_eq!(cert, "CERT");
        assert_eq!(certificate_der(&identity)?, der);
        let (_, same) =
            managed_certificate(&key, std::slice::from_ref(&record), &mut issue).await?;
        assert_eq!(same, cert);
        assert_eq!(requests, 1);
        let mut bad = record;
        bad["attributes"]["certificateContent"] = json!(STANDARD.encode(
            rcgen::generate_simple_self_signed(vec!["localhost".into()])?.serialize_der()?
        ));
        assert!(
            managed_certificate(&key, &[], &mut |_, _| std::future::ready(Ok(vec![
                bad.clone()
            ])))
            .await
            .is_err()
        );
        Ok(())
    }

    #[tokio::test]
    async fn register_missing_device_and_bundle_ids_before_profiles() -> Result<()> {
        let udid = "00000000-0123456789ABCDEF";
        let disabled =
            json!({"id":"PHONE","attributes":{"udid":udid,"platform":"IOS","status":"DISABLED"}});
        assert!(find_device(&[disabled], udid).is_err());
        assert!(find_device(&[], "short").is_err());
        let resources = Resources {
            device: find_device(&[], udid)?,
            device_name: Some("Test phone"),
            udid,
            registered: vec![],
            profiles: vec![],
            certificate: "CERT".into(),
            der: b"abc".to_vec(),
        };
        let mut calls = Vec::new();
        let bundles = ["app".to_owned(), "app.ext".to_owned()].into();
        let create = |resource: &'static str, body: Option<Value>| {
            calls.push(resource);
            let request = body.unwrap();
            let data = &request["data"];
            assert_eq!(data["type"], resource);
            let a = &data["attributes"];
            let row = match resource {
                "devices" => {
                    assert_eq!(
                        a,
                        &json!({"platform":"IOS","name":"Test phone","udid":udid})
                    );
                    json!({"id":"PHONE","attributes":{"status":"ENABLED","udid":udid,"platform":"IOS"}})
                }
                "bundleIds" => {
                    assert_eq!(a["platform"], "IOS");
                    assert!(!a["name"].as_str().unwrap().is_empty());
                    let id = match a["identifier"].as_str().unwrap() {
                        "app" => "A",
                        "app.ext" => "B",
                        _ => panic!(),
                    };
                    json!({"id":id,"attributes":a})
                }
                "profiles" => {
                    let rel = &data["relationships"];
                    assert_eq!(rel["devices"]["data"][0]["id"], "PHONE");
                    let bundle = match rel["bundleId"]["data"]["id"].as_str().unwrap() {
                        "A" => "app",
                        "B" => "app.ext",
                        _ => panic!(),
                    };
                    sample_profile(bundle, udid)
                }
                _ => panic!(),
            };
            std::future::ready(Ok(vec![row]))
        };
        let profiles = provision(resources, bundles, create).await?;
        assert_eq!(
            calls,
            ["devices", "bundleIds", "bundleIds", "profiles", "profiles"]
        );
        assert_eq!(profiles.len(), 2);
        Ok(())
    }
    #[tokio::test]
    async fn reuse_app_and_provision_extension() -> Result<()> {
        let mut writes = 0;
        let resources = Resources {
            device: Some("PHONE".into()),
            device_name: None,
            udid: "DEVICE",
            registered: vec![
                json!({"id":"A","attributes":{"identifier":"app","platform":"IOS"}}),
                json!({"id":"B","attributes":{"identifier":"app.ext","platform":"UNIVERSAL"}}),
            ],
            profiles: vec![sample_profile("app", "DEVICE")],
            certificate: "CERT".into(),
            der: b"abc".to_vec(),
        };
        let profiles = provision(
            resources,
            ["app".to_owned(), "app.ext".to_owned()].into(),
            |resource, body| {
                let rows = match (resource, body) {
                    ("profiles", Some(request)) => {
                        writes += 1;
                        let rel = &request["data"]["relationships"];
                        assert_eq!(rel["bundleId"]["data"]["id"], "B");
                        assert_eq!(rel["certificates"]["data"][0]["id"], "CERT");
                        assert_eq!(rel["devices"]["data"][0]["id"], "PHONE");
                        vec![sample_profile("app.ext", "DEVICE")]
                    }
                    _ => panic!("Unexpected resource {resource}"),
                };
                std::future::ready(Ok(rows))
            },
        )
        .await?;
        assert_eq!(writes, 1);
        assert_eq!(profiles.len(), 2);
        assert_eq!(profiles[1].bundle_id().as_deref(), Some("app.ext"));
        Ok(())
    }

    #[test]
    fn profile_selection_checks_certificate_device_and_state() {
        let mut row = sample_profile("org.example.demo", "DEVICE");
        let check = |row: &Value, cert: &[u8], device: &str| {
            matching_profile(row, cert, device)
                .unwrap()
                .and_then(|p| p.bundle_id())
        };
        assert_eq!(
            check(&row, b"abc", "device").as_deref(),
            Some("org.example.demo")
        );
        assert_eq!(check(&row, b"xyz", "device"), None);
        assert_eq!(check(&row, b"abc", "other"), None);
        row["attributes"]["profileState"] = json!("INVALID");
        assert_eq!(check(&row, b"abc", "device"), None);
    }
    #[test]
    fn credentials_and_team_commands() {
        use super::super::{
            Cli, Commands,
            account::{AccountArgs, AccountCommands},
        };
        use clap::Parser;
        assert!(matches!(
            Cli::try_parse_from(["xapp", "account", "teams", "--json"])
                .unwrap()
                .command,
            Commands::Account(AccountArgs {
                command: AccountCommands::Teams { json: true }
            })
        ));
        let args = [
            "--key-id",
            "TEST",
            "--issuer",
            "00000000-0000-0000-0000-000000000001",
        ];
        assert!(
            Cli::try_parse_from(
                ["xapp", "connect", "--key", "key.p8"]
                    .into_iter()
                    .chain(args)
                    .chain(["auth"])
            )
            .is_ok()
        );
        for command in [
            vec!["xapp", "dev"],
            vec!["xapp", "sign", "--package", "demo.ipa"],
        ] {
            let input = command
                .into_iter()
                .chain(["--api-key", "key.p8"])
                .chain(args);
            Cli::try_parse_from(input.clone()).unwrap();
            Cli::try_parse_from(input.chain(["--pem", "cert.pem", "key.pem"])).unwrap();
        }
    }
    #[test]
    fn team_token_and_profile() {
        use ring::signature::{ECDSA_P256_SHA256_FIXED, KeyPair, UnparsedPublicKey};
        let rng = SystemRandom::new();
        let data = SigningKey::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let key =
            SigningKey::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, data.as_ref(), &rng).unwrap();
        let jwt = token(&key, "TEST", "00000000-0000-0000-0000-000000000001", 50).unwrap();
        let (body, sig) = jwt.rsplit_once('.').unwrap();
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, key.public_key().as_ref())
            .verify(body.as_bytes(), &URL64.decode(sig).unwrap())
            .unwrap();
        let claims: Value =
            serde_json::from_slice(&URL64.decode(body.split_once('.').unwrap().1).unwrap())
                .unwrap();
        assert_eq!(claims["exp"], 650);
        assert!(page("https://example.org/v1/profiles", "profiles").is_err());
        assert!(
            page(
                "https://api.appstoreconnect.apple.com/v1/profiles?cursor=a",
                "profiles"
            )
            .is_ok()
        );
        let data = profile(
            "Demo",
            "IOS_APP_DEVELOPMENT",
            "APP",
            &["CERT".into()],
            &["DEVICE".into()],
        )
        .unwrap();
        assert_eq!(
            data["data"]["relationships"]["devices"]["data"][0]["id"],
            "DEVICE"
        );
    }
}
