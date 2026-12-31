use super::sign;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[cfg(test)]
fn example(ipa: PathBuf) -> Job {
    Job {
        ipa,
        device: "AB12-09".into(),
        multicast: true,
        logon: false,
        first: NaiveDate::from_ymd_opt(2026, 12, 30).unwrap(),
    }
}

#[test]
fn interval_and_success_date() {
    let tmp = tempfile::tempdir().unwrap();
    let mut job = example(tmp.path().join("A B.ipa"));
    for n in -1..=13 {
        assert_eq!(
            job.scheduled(job.first + chrono::Duration::days(n), job.first),
            matches!(n, 0 | 6 | 12)
        );
    }
    job.logon = true;
    let stamp = tmp.path().join("test.last");
    assert_eq!(job.due_from(&stamp).unwrap(), job.first);
    let date = job.first + chrono::Days::new(2);
    let success = date
        .and_hms_opt(12, 0, 0)
        .unwrap()
        .and_local_timezone(Local)
        .unwrap();
    fs::File::create(&stamp)
        .unwrap()
        .set_modified(success.into())
        .unwrap();
    assert_eq!(job.due_from(&stamp).unwrap(), date + chrono::Days::new(6));
    job.device = "bad device".into();
    assert!(Job::decode(&job.encode().unwrap()).is_err());
}

#[tokio::test]
async fn retry_until_success() {
    let tmp = tempfile::tempdir().unwrap();
    let ipa = tmp.path().join("A B.ipa");
    let stamp = tmp.path().join("stamp");
    let make_job = || Job {
        logon: true,
        ..example(ipa.clone())
    };
    let due = make_job().first;
    execute(
        make_job(),
        due.pred_opt().unwrap(),
        Some(stamp.clone()),
        async |_| panic!("too early"),
    )
    .await
    .unwrap();
    fs::write(&ipa, []).unwrap();
    assert!(
        execute(
            make_job(),
            due,
            Some(stamp.clone()),
            async |_| anyhow::bail!("offline")
        )
        .await
        .is_err()
    );
    assert!(!stamp.exists());
    execute(
        make_job(),
        due.succ_opt().unwrap(),
        Some(stamp.clone()),
        async |args| {
            assert!(
                args.apple_id
                    && args.preserve_capabilities
                    && args.register_and_install
                    && args.allow_missing_multicast
                    && !args.wifi
            );
            assert_eq!(args.package, ipa);
            assert_eq!(args.udid.as_deref(), Some("AB12-09"));
            Ok(())
        },
    )
    .await
    .unwrap();
    assert!(stamp.is_file());
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;
#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;

#[derive(Debug, clap::Subcommand)]
pub enum Renewal {
    /// Schedule USB signing and installation every six days.
    Add {
        ipa: PathBuf,
        #[arg(long)]
        udid: String,
        #[arg(long)]
        allow_missing_multicast: bool,
        #[arg(long)]
        at_logon: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// List this installation's renewals as JSON.
    List,
    /// Remove one renewal by name.
    Remove { name: String },
    #[command(hide = true)]
    Run { data: String },
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Schedule {
    pub name: String,
    pub ipa: PathBuf,
    pub device: String,
    pub next: String,
    pub enabled: bool,
    pub logon: bool,
    pub result: i64,
}

#[derive(Serialize, Deserialize)]
struct Job {
    ipa: PathBuf,
    device: String,
    multicast: bool,
    logon: bool,
    first: NaiveDate,
}

impl Job {
    fn validate(&self) -> Result<()> {
        ensure!(
            self.ipa.is_absolute()
                && self
                    .ipa
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("ipa"))
                && self
                    .ipa
                    .to_str()
                    .is_some_and(|s| !s.chars().any(char::is_control)),
            "Specify an absolute IPA path"
        );
        ensure!(
            !self.device.is_empty()
                && self
                    .device
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() || b == b'-'),
            "Specify a USB device UDID"
        );
        Ok(())
    }
    fn name(&self) -> String {
        let hash = Sha256::digest(format!("{}|{}", self.ipa.display(), self.device));
        format!("XApp Signer - {}", hex::encode_upper(&hash[..6]))
    }
    fn encode(&self) -> Result<String> {
        Ok(STANDARD.encode(serde_json::to_vec(self)?))
    }
    fn decode(data: &str) -> Result<Self> {
        let job: Self = serde_json::from_slice(&STANDARD.decode(data)?)?;
        job.validate()?;
        Ok(job)
    }
    fn stamp(&self) -> Result<PathBuf> {
        #[cfg(windows)]
        let root = dirs::data_local_dir();
        #[cfg(not(windows))]
        let root = dirs::config_dir();
        Ok(root
            .context("Missing user data directory")?
            .join("XAppSigner/renewals")
            .join(format!("{}.last", self.name())))
    }
    fn due(&self) -> Result<NaiveDate> {
        if !self.logon {
            return Ok(self.first);
        }
        self.due_from(&self.stamp()?)
    }
    fn due_from(&self, stamp: &Path) -> Result<NaiveDate> {
        let mut due = self.first;
        if self.logon {
            match fs::metadata(stamp) {
                Ok(meta) => {
                    due = due.max(
                        DateTime::<Local>::from(meta.modified()?).date_naive()
                            + chrono::Days::new(6),
                    )
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(due)
    }
    fn scheduled(&self, today: NaiveDate, due: NaiveDate) -> bool {
        let days = (today - due).num_days();
        days >= 0 && (self.logon || days % 6 == 0)
    }
    fn schedule(self, next: String, enabled: bool, result: i64) -> Schedule {
        Schedule {
            name: self.name(),
            ipa: self.ipa,
            device: self.device,
            next,
            enabled,
            logon: self.logon,
            result,
        }
    }
}

pub async fn run(data: &str) -> Result<()> {
    let job = Job::decode(data)?;
    let stamp = job.logon.then(|| job.stamp()).transpose()?;
    execute(job, Local::now().date_naive(), stamp, sign::execute).await
}

async fn execute(
    job: Job,
    today: NaiveDate,
    stamp: Option<PathBuf>,
    install: impl AsyncFnOnce(sign::SignArgs) -> Result<()>,
) -> Result<()> {
    let due = match &stamp {
        Some(path) => job.due_from(path)?,
        None => job.first,
    };
    if !job.scheduled(today, due) {
        return Ok(());
    }
    ensure!(job.ipa.is_file(), "Check the scheduled IPA path");
    install(sign::SignArgs {
        package: job.ipa,
        udid: Some(job.device),
        preserve_capabilities: true,
        apple_id: true,
        register_and_install: true,
        allow_missing_multicast: job.multicast,
        ..Default::default()
    })
    .await?;
    if let Some(path) = stamp {
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, [])?;
    }
    Ok(())
}

pub fn add(
    ipa: PathBuf,
    device: String,
    multicast: bool,
    logon: bool,
    dry_run: bool,
) -> Result<String> {
    ensure!(ipa.is_file(), "Specify an existing IPA file");
    let job = Job {
        ipa: std::path::absolute(ipa)?,
        device,
        multicast,
        logon,
        first: Local::now().date_naive() + chrono::Days::new(6),
    };
    job.validate()?;
    if !dry_run {
        platform::register(&job)?;
    }
    Ok(job.name())
}
pub fn list() -> Result<Vec<Schedule>> {
    platform::tasks(None)
}
pub fn remove(name: &str) -> Result<()> {
    ensure!(valid_name(name), "Invalid renewal name");
    platform::tasks(Some(name))?;
    Ok(())
}
fn valid_name(name: &str) -> bool {
    name.strip_prefix("XApp Signer - ").is_some_and(|s| {
        s.len() == 12
            && s.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase())
    })
}

fn signer(exe: &Path) -> Result<PathBuf> {
    let file = exe
        .file_name()
        .and_then(|v| v.to_str())
        .context("Missing executable name")?;
    Ok(if let Some(suffix) = file.strip_prefix("xapp-gui") {
        exe.with_file_name(format!("xapp-signer{suffix}"))
    } else {
        exe.to_owned()
    })
}

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    use super::*;
    pub(super) fn register(_: &Job) -> Result<()> {
        anyhow::bail!("Automatic renewal requires Windows or Linux")
    }
    pub(super) fn tasks(_: Option<&str>) -> Result<Vec<Schedule>> {
        anyhow::bail!("Automatic renewal requires Windows or Linux")
    }
}
