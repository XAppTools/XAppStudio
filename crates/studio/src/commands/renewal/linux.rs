use super::*;
use std::io::Write;

struct Manager<F> {
    units: PathBuf,
    launcher: PathBuf,
    image: bool,
    control: F,
}

#[cfg(target_os = "linux")]
fn manager() -> Result<Manager<impl Fn(&[&str]) -> Result<String>>> {
    let exe = std::env::current_exe()?;
    let image = std::env::var_os("APPDIR")
        .map(PathBuf::from)
        .filter(|root| exe.starts_with(root.join("usr/bin")));
    let launcher = if image.is_some() {
        PathBuf::from(std::env::var_os("APPIMAGE").context("Missing persistent AppImage path")?)
    } else {
        signer(&exe)?
    };
    Ok(Manager {
        units: dirs::config_dir()
            .context("Missing user configuration directory")?
            .join("systemd/user"),
        launcher,
        image: image.is_some(),
        control: |args: &[&str]| {
            let out = std::process::Command::new("systemctl")
                .arg("--user")
                .args(args)
                .output()?;
            ensure!(
                out.status.success(),
                "Check the systemd user session. systemctl --user {} failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr)
            );
            Ok(String::from_utf8(out.stdout)?.trim().to_owned())
        },
    })
}
#[cfg(target_os = "linux")]
pub(super) fn register(job: &Job) -> Result<()> {
    manager()?.register(job)
}
#[cfg(target_os = "linux")]
pub(super) fn tasks(remove: Option<&str>) -> Result<Vec<Schedule>> {
    manager()?.tasks(remove)
}

impl<F: Fn(&[&str]) -> Result<String>> Manager<F> {
    fn contents(&self, job: &Job) -> Result<[String; 2]> {
        let path = self.launcher.to_str().context("Invalid launcher path")?;
        ensure!(
            self.launcher.is_absolute() && !path.chars().any(char::is_control),
            "Invalid launcher path"
        );
        let path = path
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('%', "%%")
            .replace('$', "$$");
        let cli = if self.image { " --cli" } else { "" };
        let startup = if job.logon { "OnStartupSec=30s\n" } else { "" };
        let data = job.encode()?;
        Ok([
            format!(
                "[Service]\nType=oneshot\nTimeoutStartSec=30min\nUMask=0077\nExecStart=\"{path}\"{cli} renewal run {data}\n"
            ),
            format!(
                "[Timer]\nOnCalendar=*-*-* 19:00:00\n{startup}AccuracySec=1s\n[Install]\nWantedBy=timers.target\n"
            ),
        ])
    }

    fn register(&self, job: &Job) -> Result<()> {
        ensure!(
            self.launcher.is_file(),
            "Install the XAppStudio CLI alongside the GUI"
        );
        let name = job.name();
        let unit = format!("xapp-signer-{}", &name[14..]);
        let timer = format!("{unit}.timer");
        let contents = self.contents(job)?;
        fs::create_dir_all(&self.units)?;
        let mut created = Vec::new();
        let result = (|| -> Result<()> {
            for (file, body) in [format!("{unit}.service"), timer.clone()]
                .into_iter()
                .zip(contents)
            {
                let path = self.units.join(file);
                let mut opts = fs::OpenOptions::new();
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
                let mut stream =
                    opts.create_new(true)
                        .write(true)
                        .open(&path)
                        .with_context(|| {
                            format!(
                                "Cannot create {}. Check for an existing renewal.",
                                path.display()
                            )
                        })?;
                created.push(path);
                stream.write_all(body.as_bytes())?;
            }
            (self.control)(&["daemon-reload"])?;
            (self.control)(&["enable", "--now", &timer])?;
            Ok(())
        })();
        if result.is_err() {
            if created.len() == 2
                && let Err(e) = (self.control)(&["disable", "--now", &timer])
            {
                log::warn!("{e}")
            }
            for path in created {
                fs::remove_file(path)?;
            }
        }
        result
    }

    fn tasks(&self, remove: Option<&str>) -> Result<Vec<Schedule>> {
        let mut items = Vec::new();
        if self.units.try_exists()? {
            for entry in fs::read_dir(&self.units)? {
                let entry = entry?;
                let service = entry.file_name();
                let Some(service) = service.to_str() else {
                    continue;
                };
                let Some(id) = service
                    .strip_prefix("xapp-signer-")
                    .and_then(|s| s.strip_suffix(".service"))
                else {
                    continue;
                };
                let name = format!("XApp Signer - {id}");
                if !valid_name(&name)
                    || remove.is_some_and(|s| s != name)
                    || !entry.file_type()?.is_file()
                {
                    continue;
                }
                let timer = format!("xapp-signer-{id}.timer");
                let path = self.units.join(&timer);
                if !path.try_exists()? || !path.symlink_metadata()?.is_file() {
                    continue;
                }
                let body = fs::read_to_string(entry.path())?;
                let Some(data) = body.split_whitespace().next_back() else {
                    continue;
                };
                let Ok(job) = Job::decode(data) else { continue };
                if job.name() != name || self.contents(&job)? != [body, fs::read_to_string(&path)?]
                {
                    continue;
                }
                if remove.is_some() {
                    (self.control)(&["disable", "--now", &timer])?;
                    fs::remove_file(path)?;
                    fs::remove_file(entry.path())?;
                    (self.control)(&["daemon-reload"])?;
                    return Ok(items);
                }
                let state =
                    (self.control)(&["show", &timer, "--property=UnitFileState", "--value"])?;
                let status =
                    (self.control)(&["show", service, "--property=ExecMainStatus", "--value"])?;
                let next = if job.logon {
                    job.due()?.format("%d/%m/%Y").to_string()
                } else {
                    interval(job.first, Local::now().naive_local())
                        .format("%d/%m/%Y %H:%M")
                        .to_string()
                };
                items.push(job.schedule(next, state == "enabled", status.parse()?));
            }
        }
        ensure!(remove.is_none(), "Renewal not found for this installation");
        Ok(items)
    }
}

fn interval(first: NaiveDate, now: chrono::NaiveDateTime) -> chrono::NaiveDateTime {
    let start = first.and_hms_opt(19, 0, 0).unwrap();
    let elapsed = (now - start).num_days().max(0);
    let date = start + chrono::Duration::days(elapsed / 6 * 6);
    if date < now {
        date + chrono::Duration::days(6)
    } else {
        date
    }
}

#[test]
fn user_units() {
    let tmp = tempfile::tempdir().unwrap();
    let mut job = example(tmp.path().join("A $ % B.ipa"));
    let launcher = tmp.path().join("My $ % AppImage");
    fs::write(&launcher, []).unwrap();
    let fail = std::cell::Cell::new(false);
    let mgr = Manager {
        units: tmp.path().join("units"),
        image: true,
        launcher,
        control: |args: &[&str]| match args {
            ["enable", "--now", _] if fail.get() => anyhow::bail!("enable failed"),
            ["enable" | "disable", "--now", _] | ["daemon-reload"] => Ok(String::new()),
            ["show", _, "--property=UnitFileState", "--value"] => Ok("enabled".into()),
            ["show", _, "--property=ExecMainStatus", "--value"] => Ok("42".into()),
            _ => panic!("{args:?}"),
        },
    };
    let start = job.first.and_hms_opt(19, 0, 0).unwrap();
    assert_eq!(interval(job.first, start), start);
    assert_eq!(
        interval(job.first, start + chrono::Duration::seconds(1)),
        start + chrono::Duration::days(6)
    );
    let [service, timer] = mgr.contents(&job).unwrap();
    assert!(service.contains("My $$ %% AppImage\" --cli renewal run "));
    assert!(!timer.contains("OnStartupSec"));
    mgr.register(&job).unwrap();
    assert!(mgr.register(&job).is_err());
    let list = mgr.tasks(None).unwrap();
    assert_eq!(list.len(), 1);
    assert!(list[0].enabled && list[0].result == 42 && list[0].ipa == job.ipa);
    let path = mgr
        .units
        .join(format!("xapp-signer-{}.timer", &job.name()[14..]));
    fs::write(&path, "changed").unwrap();
    assert!(mgr.tasks(Some(&job.name())).is_err());
    fs::write(path, timer).unwrap();
    mgr.tasks(Some(&job.name())).unwrap();
    job.logon = true;
    assert!(mgr.contents(&job).unwrap()[1].contains("OnStartupSec=30s"));
    fail.set(true);
    assert!(mgr.register(&job).is_err());
    assert_eq!(fs::read_dir(&mgr.units).unwrap().count(), 0);
}
