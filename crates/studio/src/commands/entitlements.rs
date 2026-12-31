//! Offline entitlement checks shared by inspection and the USB installation gate.
use crate::{Bundle, BundleType, Package, PlistInfoTrait};
use crate::{
    MachO, MobileProvision,
    developer::v1::capabilities::{GROUPS, HEALTH, MULTICAST},
};
use anyhow::{Context, Result, ensure};
use plist::{Dictionary, Value};
use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Probe services without credentials. Never replay a login, 2FA or write.
pub async fn doctor() -> Result<()> {
    let client = crate::client()?;
    ensure!(
        crate::auth::anisette_data::local::ready(&crate::get_data_path()?)?,
        crate::tr!("Run xapp-signer anisette to install the local Apple libraries")
    );
    println!("{}", crate::tr!("Anisette locale: librerie verificate."));
    let mut failures = 0;
    for url in [
        crate::auth::GSA_ENDPOINT,
        &crate::developer_endpoint!("/v1/capabilities"),
    ] {
        for attempt in 1..=3 {
            let response = client.head(url).send().await;
            let transient = match response {
                Ok(r) => {
                    let status = r.status();
                    println!("{}", crate::tr!("{url} {status} (no credentials)",));
                    if status.is_success() || matches!(status.as_u16(), 401 | 403 | 405) {
                        break;
                    }
                    matches!(status.as_u16(), 502..=504)
                }
                Err(e) => {
                    eprintln!("{url}: {e:#}");
                    e.is_timeout() || e.is_connect()
                }
            };
            if !transient || attempt == 3 {
                failures += 1;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(attempt)).await;
        }
    }
    ensure!(
        failures == 0,
        crate::tr!("Check DNS, proxy, TLS and Apple service availability")
    );
    println!(
        "{}",
        crate::tr!("HTTP responses received. Authentication was not tested.")
    );
    Ok(())
}

pub struct Stage<'a>(pub &'a Package);
impl Drop for Stage<'_> {
    fn drop(&mut self) {
        self.0.remove_package_stage();
    }
}

use std::collections::{BTreeMap, BTreeSet};

const TEAM: &str = "com.apple.developer.team-identifier";

/// Capabilities are collected separately for each executable, including extensions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rights {
    pub health: bool,
    pub multicast: bool,
    pub groups: BTreeSet<String>,
    pub additional: BTreeMap<String, Value>,
}

impl Rights {
    pub(crate) fn read(d: &Dictionary) -> Result<Self> {
        Self::read_for_platform(d, false)
    }

    /// Collect declared capabilities during project planning. macOS also
    /// accepts team-qualified app group identifiers. Authorization against the
    /// signing certificate or provisioning profile belongs to the macOS signer.
    pub(crate) fn read_for_platform(d: &Dictionary, macos: bool) -> Result<Self> {
        let flag = |name: &str| -> Result<bool> {
            d.get(name)
                .map(|v| {
                    v.as_boolean()
                        .with_context(|| crate::tr!("Invalid flag {name}",))
                })
                .transpose()
                .map(|v| v.unwrap_or(false))
        };
        let mut groups = BTreeSet::new();
        if let Some(value) = d.get(GROUPS) {
            for group in value
                .as_array()
                .context(crate::tr!("Expected an App Groups array"))?
            {
                let name = group
                    .as_string()
                    .context(crate::tr!("Invalid group identifier"))?;
                let valid = if macos {
                    name.split_once('.').is_some_and(|(prefix, suffix)| {
                        !prefix.is_empty() && !suffix.is_empty() && !name.contains('*')
                    })
                } else {
                    name.starts_with("group.") && name.len() > 6
                };
                ensure!(valid, crate::tr!("Invalid App Group {name}",));
                groups.insert(name.to_owned());
            }
        }
        let additional = d
            .iter()
            .filter(|(key, value)| {
                let key = key.as_str();
                (key.starts_with("com.apple.developer.")
                    || key == "aps-environment"
                    || (macos
                        && (key.starts_with("com.apple.security.")
                            || key == "keychain-access-groups")))
                    && key != GROUPS
                    && !matches!(key, TEAM | HEALTH | MULTICAST)
                    && value.as_boolean() != Some(false)
                    && !value.as_array().is_some_and(|a| a.is_empty())
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        Ok(Self {
            additional,
            health: flag(HEALTH)?,
            multicast: flag(MULTICAST)?,
            groups,
        })
    }

    fn require(&self, actual: &Self, allow: bool) -> Result<()> {
        ensure!(
            !self.health || actual.health,
            crate::tr!("Missing HealthKit")
        );
        ensure!(
            allow || !self.multicast || actual.multicast,
            crate::tr!(
                "Missing multicast. Use --allow-missing-multicast to accept reduced LAN discovery."
            )
        );
        for (key, requested) in &self.additional {
            let granted = actual
                .additional
                .get(key)
                .with_context(|| crate::tr!("Missing entitlement {key}",))?;
            let matches = match (requested, granted) {
                (Value::Array(want), Value::Array(have)) => want.iter().all(|v| have.contains(v)),
                _ => requested == granted,
            };
            ensure!(matches, crate::tr!("Entitlement value differs for {key}",));
        }
        for group in &self.groups {
            ensure!(
                actual.groups.contains(group),
                crate::tr!("Missing App Group {group}",)
            );
        }
        Ok(())
    }
    pub fn enabled(&self) -> bool {
        self.health || self.multicast || !self.groups.is_empty() || !self.additional.is_empty()
    }
}

#[derive(Default, Debug, Clone)]
pub struct Requirements {
    by_path: BTreeMap<PathBuf, Rights>,
    ids: BTreeSet<String>,
}

impl Requirements {
    pub fn into_bundle_ids(self) -> BTreeSet<String> {
        self.ids
    }

    pub fn summary(&self) -> Rights {
        let mut result = Rights::default();
        for r in self.by_path.values() {
            result.health |= r.health;
            result.multicast |= r.multicast;
            result.additional.extend(r.additional.clone());
            result.groups.extend(r.groups.iter().cloned());
        }
        result
    }
    pub fn len(&self) -> usize {
        self.by_path.len()
    }
    pub fn is_empty(&self) -> bool {
        self.by_path.is_empty()
    }
    fn verify(&self, current: &Self, allow: bool) -> Result<()> {
        ensure!(
            self.len() == current.len(),
            crate::tr!("Number of app bundles changed")
        );
        for (path, rights) in &self.by_path {
            let actual = current
                .by_path
                .get(path)
                .with_context(|| crate::tr!("Missing bundle {}", path.display()))?;
            rights
                .require(actual, allow)
                .with_context(|| format!("Bundle ./{}", path.display()))?;
        }
        Ok(())
    }
}

fn targets(bundle: &Bundle) -> Result<(Vec<Bundle>, BTreeSet<String>)> {
    ensure!(
        *bundle.bundle_type() == BundleType::App,
        crate::tr!("Expected an app bundle")
    );
    let targets: Vec<_> = bundle
        .collect_bundles_sorted()?
        .into_iter()
        .filter(|b| b.bundle_type().should_have_entitlements())
        .collect();
    let mut ids = BTreeSet::new();
    for b in &targets {
        let id = b
            .get_bundle_identifier()
            .context(crate::tr!("Missing bundle ID"))?;
        ensure!(
            !id.is_empty()
                && id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'))
                && ids.insert(id.clone()),
            crate::tr!("Invalid or duplicate bundle identifier {id}",)
        );
    }
    Ok((targets, ids))
}

fn validate_profile(p: &MobileProvision, id: &str, now: SystemTime) -> Result<()> {
    ensure!(
        p.bundle_id().as_deref() == Some(id),
        crate::tr!("Profile does not match {id}",)
    );
    ensure!(
        SystemTime::from(*p.expiration_date()) > now,
        crate::tr!("Expired profile for {id}",)
    );
    Ok(())
}

fn profile(b: &Bundle) -> Result<MobileProvision> {
    let p = MobileProvision::load_with_path(b.bundle_dir().join("embedded.mobileprovision"))
        .context(crate::tr!("Missing or unreadable embedded.mobileprovision"))?;
    validate_profile(
        &p,
        &b.get_bundle_identifier()
            .context(crate::tr!("Missing bundle ID"))?,
        SystemTime::now(),
    )?;
    Ok(p)
}

/// Match by relative bundle path because signing can update bundle identifiers.
pub fn check_profiles(
    bundle: &Bundle,
    team: &str,
    expected: &Requirements,
    allow: bool,
) -> Result<()> {
    let mut profiles = Requirements::default();
    let (bundles, ids) = targets(bundle)?;
    profiles.ids = ids;
    for b in bundles {
        let p = profile(&b)?;
        ensure!(
            p.entitlements().get(TEAM).and_then(Value::as_string) == Some(team),
            crate::tr!("Wrong signing team")
        );
        profiles.by_path.insert(
            b.bundle_dir().strip_prefix(bundle.bundle_dir())?.into(),
            Rights::read(p.entitlements())?,
        );
    }
    expected.verify(&profiles, allow)
}

pub fn read(bundle: &Bundle, signed: bool, print: bool) -> Result<Requirements> {
    let mut snapshot = Requirements::default();
    let mut team = None;
    let (bundles, ids) = targets(bundle)?;
    snapshot.ids = ids;
    for b in bundles {
        let id = b
            .get_bundle_identifier()
            .context(crate::tr!("Missing bundle identifier"))?;
        let exe = b
            .get_executable()
            .context(crate::tr!("Missing executable name"))?;
        ensure!(
            Path::new(&exe).file_name() == Some(exe.as_ref()) && !exe.contains(':'),
            crate::tr!("Invalid executable path")
        );
        let binary = MachO::new(b.bundle_dir().join(exe))?;
        let empty = Dictionary::new();
        let rights = binary.entitlements().as_ref().unwrap_or(&empty);
        let r = Rights::read(rights)?;
        if print {
            println!(
                "{}",
                crate::tr!(
                    "{id} build {} | HealthKit={} multicast={} groups={:?} additional={:?}",
                    b.get_build_version().unwrap_or_default(),
                    r.health,
                    r.multicast,
                    r.groups,
                    r.additional.keys().collect::<Vec<_>>()
                )
            );
        }
        if signed {
            ensure!(
                binary.macho_file().iter_macho().count() == 1,
                crate::tr!("Expected a single signed device architecture")
            );
            let p = profile(&b)?;
            let t = p
                .entitlements()
                .get(TEAM)
                .and_then(Value::as_string)
                .context(crate::tr!("No team identifier"))?;
            ensure!(
                team.as_deref().is_none_or(|old| old == t),
                crate::tr!("Different signing teams")
            );
            team = Some(t.to_owned());
            for key in ["application-identifier", TEAM] {
                ensure!(
                    rights.get(key) == p.entitlements().get(key),
                    crate::tr!("{id}: profile and executable differ for {key}",)
                );
            }
            ensure!(
                r == Rights::read(p.entitlements())?,
                crate::tr!("{id}: capabilities differ from the profile",)
            );
            if print {
                println!(
                    "{}",
                    crate::tr!(
                        "Profile matches. Expires {}",
                        p.expiration_date().to_xml_format()
                    )
                );
            }
        }
        snapshot
            .by_path
            .insert(b.bundle_dir().strip_prefix(bundle.bundle_dir())?.into(), r);
    }
    Ok(snapshot)
}

pub fn verify(bundle: &Bundle, original: &Requirements, allow: bool) -> Result<Rights> {
    let current = read(bundle, true, false)?;
    original.verify(&current, allow)?;
    Ok(current.summary())
}

pub fn inspect(path: PathBuf, signed: bool, original: Option<PathBuf>, allow: bool) -> Result<()> {
    let package = Package::new(path)?;
    let _stage = Stage(&package);
    let current = read(&package.get_package_bundle()?, signed, true)?;
    if let Some(input) = original {
        let pkg = Package::new(input)?;
        let _source = Stage(&pkg);
        read(&pkg.get_package_bundle()?, false, false)?.verify(&current, allow)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rights_follow_each_input_not_a_fixed_group() {
        let mut d = Dictionary::new();
        let plain = Rights::read(&d).unwrap();
        assert!(!plain.enabled());
        d.insert(
            GROUPS.into(),
            Value::Array(vec!["group.test.one".into(), "group.test.two".into()]),
        );
        let grouped = Rights::read(&d).unwrap();
        d.insert(HEALTH.into(), true.into());
        let health = Rights::read(&d).unwrap();
        d.insert(MULTICAST.into(), true.into());
        let all = Rights::read(&d).unwrap();
        assert!(all.require(&health, false).is_err());
        assert!(all.require(&health, true).is_ok());
        assert!(health.require(&grouped, true).is_err());
        assert!(grouped.require(&plain, true).is_err());
        let mut changed = grouped.clone();
        changed.groups.remove("group.test.two");
        changed.groups.insert("group.test.two.TEAM".into());
        assert!(grouped.require(&changed, false).is_err());
    }

    #[test]
    fn desktop_rights_accept_team_groups_and_keep_ios_validation() {
        let mut d = Dictionary::new();
        d.insert(
            GROUPS.into(),
            Value::Array(vec!["TESTTEAM01.com.example.shared".into()]),
        );
        d.insert("com.apple.security.app-sandbox".into(), true.into());
        assert!(Rights::read(&d).is_err());
        let desktop = Rights::read_for_platform(&d, true).unwrap();
        assert!(desktop.groups.contains("TESTTEAM01.com.example.shared"));
        assert!(
            desktop
                .additional
                .contains_key("com.apple.security.app-sandbox")
        );
        assert!(!desktop.additional.contains_key(GROUPS));
        d.insert(GROUPS.into(), Value::Array(vec!["TESTTEAM01.*".into()]));
        assert!(Rights::read_for_platform(&d, true).is_err());
    }

    #[test]
    fn background_delivery_and_clinical_data_must_survive_resigning() {
        let mut d = Dictionary::new();
        d.insert(HEALTH.into(), true.into());
        let ordinary = Rights::read(&d).unwrap();
        d.insert(
            "com.apple.developer.healthkit.background-delivery".into(),
            true.into(),
        );
        let background = Rights::read(&d).unwrap();
        assert!(background.require(&ordinary, true).is_err());
        d.insert(
            "com.apple.developer.healthkit.access".into(),
            Value::Array(vec!["health-records".into()]),
        );
        let records = Rights::read(&d).unwrap();
        assert!(records.require(&background, true).is_err());
        records.require(&records, false).unwrap();
    }
    #[test]
    fn extensions_cannot_exchange_permissions() {
        let mut original = Requirements::default();
        original.by_path.insert(PathBuf::new(), Rights::default());
        original.by_path.insert(
            "PlugIns/One.appex".into(),
            Rights {
                health: true,
                ..Default::default()
            },
        );
        original
            .by_path
            .insert("PlugIns/Two.appex".into(), Rights::default());
        let mut current = original.clone();
        original.verify(&current, false).unwrap();
        current
            .by_path
            .get_mut(Path::new("PlugIns/One.appex"))
            .unwrap()
            .health = false;
        current
            .by_path
            .get_mut(Path::new("PlugIns/Two.appex"))
            .unwrap()
            .health = true;
        assert!(original.verify(&current, true).is_err());
    }
    #[test]
    fn profile_must_match_bundle_and_be_current() {
        let mut d = Dictionary::new();
        d.insert(
            "application-identifier".into(),
            "TESTTEAM01.com.test.widget".into(),
        );
        let expiry = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(3600);
        let mut plist = Dictionary::new();
        plist.insert("ExpirationDate".into(), Value::Date(expiry.into()));
        plist.insert("Entitlements".into(), Value::Dictionary(d));
        let mut encoded = Vec::new();
        plist::to_writer_xml(&mut encoded, &plist).unwrap();
        let p = MobileProvision::load_with_bytes(encoded).unwrap();
        assert!(validate_profile(&p, "com.test.widget", SystemTime::UNIX_EPOCH).is_ok());
        assert!(validate_profile(&p, "com.test", SystemTime::UNIX_EPOCH).is_err());
        assert!(validate_profile(&p, "com.test.widget", expiry).is_err());
        assert!(MobileProvision::load_with_bytes(b"</plist>broken<plist".to_vec()).is_err());
    }
}
