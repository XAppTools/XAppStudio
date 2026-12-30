//! A device is not an authoritative list of Apple registrations.
use super::{
    applications, paired_device,
    preparation::{self, Profile},
};
use crate::MobileProvision;
use anyhow::{Context, Result, ensure};
use idevice::{IdeviceService, misagent::MisagentClient};
use plist::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    time::SystemTime,
};

#[derive(Clone, Default)]
pub struct Inventory {
    pub teams: BTreeMap<String, Team>,
    pub unreadable: usize,
    pub usb: bool,
}

#[derive(Clone, Default)]
pub struct Team {
    pub profiles: Vec<Entry>,
    pub active_ids: BTreeSet<String>,
    pub devices: BTreeSet<[u8; 32]>,
    pub installed: BTreeSet<String>,
}

#[derive(Clone)]
pub struct Entry {
    pub profile: Option<Profile>,
    pub app: String,
    pub expires: SystemTime,
    pub certificates: Vec<String>,
    pub covers_device: Option<bool>,
}

impl Inventory {
    pub fn usable_for_install(&self, bundle_ids: &BTreeSet<String>, now: SystemTime) -> bool {
        self.usable_for_signing(now)
            && self.teams.values().all(|team| {
                &team.active_ids == bundle_ids
                    && team.profiles.iter().all(|p| p.covers_device == Some(true))
            })
    }

    pub fn usable_for_signing(&self, now: SystemTime) -> bool {
        !self.usb
            && self.unreadable == 0
            && self.teams.len() == 1
            && self.teams.values().all(|team| {
                !team.profiles.is_empty()
                    && team.active_ids.len() == team.profiles.len()
                    && team
                        .profiles
                        .iter()
                        .all(|p| p.expires > now && !p.certificates.is_empty())
            })
    }

    /// Read selected files on the GUI worker. Do not retain profile bytes or device IDs.
    pub fn files(paths: &[PathBuf], device: Option<&str>) -> Result<Self> {
        let mut inventory = Self::default();
        let now = SystemTime::now();
        for path in paths {
            let file =
                std::fs::File::open(path).with_context(|| crate::tr!("Apri {}", path.display()))?;
            use std::io::Read;
            let mut data = Vec::new();
            const MAX: u64 = 16 * 1024 * 1024;
            ensure!(
                file.metadata()?.is_file(),
                crate::tr!("Seleziona un file di provisioning.")
            );
            file.take(MAX + 1).read_to_end(&mut data)?;
            ensure!(
                data.len() as u64 <= MAX,
                crate::tr!("Profilo oltre 16 MiB: {}", path.display())
            );
            inventory
                .add(&data, device, None, now)
                .with_context(|| crate::tr!("Profilo non leggibile: {}", path.display()))?;
        }
        inventory.sort();
        Ok(inventory)
    }

    pub async fn remove_profile(udid: String, target: &Profile) -> Result<()> {
        let (provider, _session, _) = paired_device(udid).await?;
        preparation::profiles(&provider, Some(target)).await?;
        Ok(())
    }

    pub async fn phone(udid: String) -> Result<Self> {
        let (provider, _session, _) = paired_device(udid.clone()).await?;
        let apps = applications(&provider)
            .await?
            .into_iter()
            .map(|app| app.id)
            .collect();
        let mut client = MisagentClient::connect(&provider).await?;
        let mut inventory = Self {
            usb: true,
            ..Self::default()
        };
        let now = SystemTime::now();
        for data in client.copy_all().await? {
            if inventory.add(&data, Some(&udid), Some(&apps), now).is_err() {
                inventory.unreadable += 1;
            }
        }
        inventory.sort();
        Ok(inventory)
    }

    fn sort(&mut self) {
        for team in self.teams.values_mut() {
            team.profiles
                .sort_by(|a, b| (&a.app, a.expires).cmp(&(&b.app, b.expires)));
        }
    }

    fn add(
        &mut self,
        data: &[u8],
        device: Option<&str>,
        apps: Option<&BTreeSet<String>>,
        now: SystemTime,
    ) -> Result<()> {
        let p = MobileProvision::profile_plist(data)?;
        let rights = p
            .get("Entitlements")
            .and_then(Value::as_dictionary)
            .context(crate::tr!("Entitlements assenti"))?;
        let team_id = rights
            .get("com.apple.developer.team-identifier")
            .and_then(Value::as_string)
            .filter(|s| !s.is_empty())
            .context(crate::tr!("Team ID assente"))?;
        let identifier = rights
            .get("application-identifier")
            .and_then(Value::as_string)
            .context(crate::tr!("App ID assente"))?;
        let (_, app) = identifier
            .split_once('.')
            .filter(|(_, app)| !app.is_empty())
            .context(crate::tr!("App ID assente"))?;
        let expires = SystemTime::from(
            p.get("ExpirationDate")
                .and_then(Value::as_date)
                .context(crate::tr!("Scadenza assente"))?,
        );
        let devices = p
            .get("ProvisionedDevices")
            .map(|v| {
                v.as_array()
                    .context(crate::tr!("Elenco dispositivi non valido"))
            })
            .transpose()?;
        let ids = devices
            .into_iter()
            .flatten()
            .map(|v| {
                v.as_string()
                    .filter(|s| !s.is_empty())
                    .context(crate::tr!("UDID non valido"))
            })
            .collect::<Result<Vec<_>>>()?;
        let certificates = p
            .get("DeveloperCertificates")
            .map(|v| {
                v.as_array()
                    .context(crate::tr!("Elenco certificati non valido"))
            })
            .transpose()?
            .into_iter()
            .flatten()
            .map(|cert| {
                let der = cert
                    .as_data()
                    .filter(|b| !b.is_empty())
                    .context(crate::tr!("Certificato non valido"))?;
                Ok(hex::encode_upper(Sha256::digest(der)))
            })
            .collect::<Result<Vec<_>>>()?;
        let team = self.teams.entry(team_id.into()).or_default();
        if expires > now {
            team.active_ids.insert(app.into());
            team.devices.extend(
                ids.iter()
                    .map(|id| <[u8; 32]>::from(Sha256::digest(id.to_ascii_lowercase()))),
            );
        }
        if apps.is_some_and(|a| a.contains(app)) {
            team.installed.insert(app.into());
        }
        team.profiles.push(Entry {
            profile: p
                .get("UUID")
                .and_then(Value::as_string)
                .filter(|id| uuid::Uuid::parse_str(id).is_ok())
                .map(|uuid| Profile {
                    uuid: uuid.to_owned(),
                    app: identifier.to_owned(),
                    expiry: plist::Date::from(expires).to_xml_format(),
                }),
            app: app.into(),
            expires,
            certificates,
            covers_device: device
                .zip(devices)
                .map(|(udid, _)| ids.iter().any(|id| id.eq_ignore_ascii_case(udid))),
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(team: &str, app: &str, day: u8, device: &str) -> Vec<u8> {
        format!(
            r#"<plist version="1.0"><dict>
        <key>ExpirationDate</key><date>2030-01-0{day}T00:00:00Z</date>
        <key>UUID</key><string>00000000-0000-4000-8000-000000000001</string>
        <key>ProvisionedDevices</key><array><string>{device}</string></array>
        <key>DeveloperCertificates</key><array><data>AQID</data></array>
        <key>Entitlements</key><dict>
        <key>com.apple.developer.team-identifier</key><string>{team}</string>
        <key>application-identifier</key><string>PREFIX.{app}</string>
        </dict></dict></plist>"#
        )
        .into_bytes()
    }

    #[test]
    fn personal_inventory_distinguishes_expiry_extensions_and_teams() {
        let now = SystemTime::from(plist::Date::from_xml_format("2030-01-02T00:00:00Z").unwrap());
        let apps = BTreeSet::from(["example.app".into()]);
        let mut inventory = Inventory::default();
        let data = fixture("TEAM1", "example.app", 5, "TEST");
        inventory
            .add(&data, Some("test"), Some(&apps), now)
            .unwrap();
        assert!(inventory.usable_for_signing(now));
        assert!(inventory.usable_for_install(&apps, now));
        assert!(!inventory.usable_for_install(&BTreeSet::from(["example.other".into()]), now));
        let entry = &inventory.teams["TEAM1"].profiles[0];
        let target = entry.profile.as_ref().unwrap();
        assert_eq!(target.app, "PREFIX.example.app");
        assert_eq!(target.uuid, "00000000-0000-4000-8000-000000000001");
        assert_eq!(target.expiry, "2030-01-05T00:00:00Z");
        assert_eq!(entry.covers_device, Some(true));
        assert!(!inventory.usable_for_signing(entry.expires));
        assert_eq!(
            entry.certificates[0],
            hex::encode_upper(Sha256::digest([1, 2, 3]))
        );
        for bytes in [
            data,
            fixture("TEAM1", "example.app.widget", 4, "test"),
            fixture("TEAM1", "expired", 2, "other"),
            fixture("TEAM2", "example.other", 6, "test"),
        ] {
            inventory
                .add(&bytes, Some("test"), Some(&apps), now)
                .unwrap();
        }
        inventory.sort();
        assert_eq!(inventory.teams.len(), 2);
        let team = &inventory.teams["TEAM1"];
        assert_eq!(team.active_ids.len(), 2);
        assert_eq!(team.installed, apps);
        assert_eq!(team.devices.len(), 1);
        assert_eq!(team.profiles[0].app, "example.app");
        assert_eq!(team.profiles[1].app, "example.app");
        assert_eq!(team.profiles[3].expires, now);
        assert_eq!(team.profiles[3].covers_device, Some(false));
        assert!(!inventory.usable_for_signing(now));
    }

    #[test]
    fn personal_local_files_reject_partial_imports() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.mobileprovision");
        let invalid = dir.path().join("invalid.mobileprovision");
        std::fs::write(&path, fixture("TEAM1", "sample", 3, "TEST")).unwrap();
        std::fs::write(&invalid, b"not a profile").unwrap();
        let inventory = Inventory::files(std::slice::from_ref(&path), None).unwrap();
        assert_eq!(inventory.teams["TEAM1"].profiles[0].covers_device, None);
        assert!(Inventory::files(&[path, invalid], None).is_err());
    }
}
