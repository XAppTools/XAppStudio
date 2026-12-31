use super::*;
use ::windows::{
    Win32::System::{Com::*, TaskScheduler::*, Variant::VARIANT},
    core::{BSTR, Interface},
};
use quick_xml::escape::escape;

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn scheduler() -> Result<(Apartment, ITaskService, ITaskFolder)> {
    // All COM objects stay on the worker thread and drop before its apartment.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let apartment = Apartment;
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let empty = VARIANT::default();
        service.Connect(&empty, &empty, &empty, &empty)?;
        let root = service.GetFolder(&BSTR::from("\\"))?;
        Ok((apartment, service, root))
    }
}

fn action(job: &Job, cli: &Path) -> Result<(PathBuf, String)> {
    // The Windows subsystem entry point runs login checks without a console.
    let (exe, prefix) = if job.logon {
        (cli.with_file_name("xapp-gui.exe"), "--renew-usb")
    } else {
        (cli.to_owned(), "renewal run")
    };
    Ok((exe, format!("{prefix} {}", job.encode()?)))
}

fn definition(job: &Job, user: &str, exe: &str, args: &str) -> String {
    let user = escape(user);
    let date = job.first;
    let (interval, login, settings) = if job.logon {
        (
            1,
            format!("<LogonTrigger><UserId>{user}</UserId></LogonTrigger>"),
            "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT30M</ExecutionTimeLimit>",
        )
    } else {
        (6, String::new(), "")
    };
    let exe = escape(exe);
    format!(
        r#"<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<Triggers><CalendarTrigger><StartBoundary>{date}T19:00:00</StartBoundary><ScheduleByDay><DaysInterval>{interval}</DaysInterval></ScheduleByDay></CalendarTrigger>{login}</Triggers>
<Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType></Principal></Principals>
<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>{settings}</Settings>
<Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>{args}</Arguments></Exec></Actions></Task>"#
    )
}

pub(super) fn register(job: &Job) -> Result<()> {
    let (exe, args) = action(job, &signer(&std::env::current_exe()?)?)?;
    ensure!(exe.is_file(), "Install the XAppStudio GUI and CLI together");
    let (_apartment, service, root) = scheduler()?;
    unsafe {
        let user = format!(
            "{}\\{}",
            service.ConnectedDomain()?,
            service.ConnectedUser()?
        );
        let xml = definition(
            job,
            &user,
            exe.to_str().context("Invalid executable path")?,
            &args,
        );
        let empty = VARIANT::default();
        root.RegisterTask(
            &job.name().into(),
            &xml.into(),
            TASK_CREATE.0,
            &empty,
            &empty,
            TASK_LOGON_INTERACTIVE_TOKEN,
            &empty,
        )?;
    }
    Ok(())
}

fn owned(cli: &Path, name: &str, path: &Path, args: &str) -> Option<Job> {
    let (_, data) = args.rsplit_once(' ')?;
    let job = Job::decode(data).ok()?;
    let (expected, arguments) = action(&job, cli).ok()?;
    (job.name() == name && expected == path && arguments == args).then_some(job)
}

pub(super) fn tasks(remove: Option<&str>) -> Result<Vec<Schedule>> {
    let cli = signer(&std::env::current_exe()?)?;
    let (_apartment, _service, root) = scheduler()?;
    let mut items = Vec::new();
    unsafe {
        let tasks = root.GetTasks(0)?;
        for i in 1..=tasks.Count()? {
            let task = tasks.get_Item(&VARIANT::from(i))?;
            let name = task.Name()?.to_string();
            if !valid_name(&name) || remove.is_some_and(|s| s != name) {
                continue;
            }
            let actions = task.Definition()?.Actions()?;
            let mut count = 0;
            actions.Count(&mut count)?;
            if count != 1 {
                continue;
            }
            let Ok(exec) = actions.get_Item(1)?.cast::<IExecAction>() else {
                continue;
            };
            let mut path = BSTR::new();
            let mut args = BSTR::new();
            exec.Path(&mut path)?;
            exec.Arguments(&mut args)?;
            let Some(job) = owned(&cli, &name, Path::new(&path.to_string()), &args.to_string())
            else {
                continue;
            };
            if remove.is_some() {
                root.DeleteTask(&name.into(), 0)?;
                return Ok(items);
            }
            let next = if job.logon {
                job.due()?.format("%d/%m/%Y").to_string()
            } else {
                let date = task.NextRunTime()?;
                if date <= 0.0 {
                    String::new()
                } else {
                    // Automation DATE counts local days since 1899-12-30.
                    let epoch = NaiveDate::from_ymd_opt(1899, 12, 30)
                        .unwrap()
                        .and_hms_opt(0, 0, 0)
                        .unwrap();
                    (epoch + chrono::Duration::seconds((date * 86400.).round() as i64))
                        .format("%d/%m/%Y %H:%M")
                        .to_string()
                }
            };
            items.push(job.schedule(
                next,
                task.Enabled()?.as_bool(),
                task.LastTaskResult()? as u32 as i64,
            ));
        }
    }
    ensure!(remove.is_none(), "Renewal not found for this installation");
    Ok(items)
}

#[test]
fn triggers_and_ownership() {
    let cli = Path::new(r"C:\Apps & Tools\xapp-signer.exe");
    let mut job = example(r"C:\My Apps\A & B.ipa".into());
    for login in [false, true] {
        job.logon = login;
        let (exe, args) = action(&job, cli).unwrap();
        let xml = definition(&job, "test", exe.to_str().unwrap(), &args);
        assert!(xml.contains("2026-12-30T19:00:00") && xml.contains("Apps &amp; Tools"));
        assert_eq!(xml.contains("<LogonTrigger>"), login);
        assert_eq!(xml.contains("<DaysInterval>6</DaysInterval>"), !login);
        assert_eq!(xml.contains("PT30M"), login);
        assert!(owned(cli, &job.name(), &exe, &args).unwrap().multicast);
        assert!(owned(cli, &job.name(), Path::new("other.exe"), &args).is_none());
        assert!(owned(cli, "other", &exe, &args).is_none());
        assert!(owned(cli, &job.name(), &exe, &format!("{args} extra")).is_none());
    }
}
