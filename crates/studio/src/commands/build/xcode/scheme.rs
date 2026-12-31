//! Resolve runnable Xcode scheme references without evaluating scheme actions.
use super::*;
use quick_xml::{Reader, events::Event};

#[derive(Default)]
pub(super) struct Scheme {
    pub configuration: Option<String>,
    references: Vec<(PathBuf, String, String)>,
}
impl Scheme {
    pub fn matches(&self, file: &Path, id: &str, name: &str) -> bool {
        self.references.iter().any(|(container, key, label)| {
            file.parent() == Some(container)
                && if key.is_empty() {
                    name == label
                } else {
                    id == key
                }
        })
    }
}

pub(super) fn select(source: &Path, files: &[PathBuf], args: &BuildArgs) -> Result<Option<Scheme>> {
    if args.target.is_some() && args.scheme.is_none() {
        return Ok(None);
    }
    let container = if source.is_dir() {
        source
    } else {
        source.parent().context("Missing Xcode container")?
    };
    let mut choices = BTreeMap::<String, Vec<(&Path, PathBuf)>>::new();
    let containers = std::iter::once(container)
        .chain(files.iter().filter_map(|f| f.parent()))
        .collect::<BTreeSet<_>>();
    for base in containers {
        let mut dirs = vec![base.join("xcshareddata/xcschemes")];
        let users = base.join("xcuserdata");
        if users.try_exists()? {
            for user in fs::read_dir(local(base, &users)?)? {
                let p = user?.path();
                if p.extension().is_some_and(|e| e == "xcuserdatad") {
                    dirs.push(p.join("xcschemes"))
                }
            }
        }
        for dir in dirs {
            if !dir.try_exists()? {
                continue;
            }
            for item in fs::read_dir(local(base, &dir)?)? {
                let p = item?.path();
                if project::suffix(&p) != "xcscheme" {
                    continue;
                }
                let name = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .context("Invalid scheme name")?;
                choices
                    .entry(name.into())
                    .or_default()
                    .push((base, local(base, &p)?));
            }
        }
    }
    if choices.is_empty() && args.scheme.is_none() {
        return Ok(None);
    }
    let names = choices.keys().cloned().collect::<Vec<_>>().join(", ");
    let entries = match &args.scheme {
        Some(name) => choices
            .get(name)
            .with_context(|| format!("Unknown Xcode scheme {name}. Available: {names}"))?,
        None if choices.len() == 1 => choices.values().next().unwrap(),
        None => bail!(
            "Select an Xcode scheme with --scheme or a target with --target. Available: {names}"
        ),
    };
    ensure!(
        entries.len() == 1,
        "Ambiguous scheme. Open the owning project or select --target"
    );
    let (base, path) = &entries[0];
    let xml = fs::read_to_string(path)?;
    let mut reader = Reader::from_str(&xml);
    let mut scheme = Scheme::default();
    let mut build = vec![];
    let mut runnable = false;
    let mut enabled = false;
    let mut launch = false;
    loop {
        let event = reader.read_event()?;
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                let attr = |name: &str| -> Result<Option<String>> {
                    e.try_get_attribute(name)?
                        .map(|a| Ok(a.decode_and_unescape_value(reader.decoder())?.into_owned()))
                        .transpose()
                };
                match e.name().as_ref() {
                    b"LaunchAction" => {
                        scheme.configuration = attr("buildConfiguration")?;
                        launch = matches!(event, Event::Start(_));
                    }
                    b"BuildableProductRunnable" if launch => {
                        runnable = matches!(event, Event::Start(_))
                    }
                    b"BuildActionEntry" => {
                        enabled = matches!(event, Event::Start(_))
                            && attr("buildForRunning")?.as_deref() != Some("NO")
                    }
                    b"BuildableReference" if runnable || enabled => {
                        let location =
                            attr("ReferencedContainer")?.context("Missing scheme container")?;
                        let relative = location
                            .strip_prefix("container:")
                            .context("Expected container: in Xcode scheme")?;
                        let root = base.parent().context("Missing scheme root")?;
                        let path = local(root, Path::new(relative))?.canonicalize()?;
                        let file = files
                            .iter()
                            .find(|f| {
                                f.parent()
                                    .is_some_and(|p| p.canonicalize().is_ok_and(|x| x == path))
                            })
                            .context("Scheme refers to a project outside this workspace")?;
                        let reference = (
                            file.parent().unwrap().to_owned(),
                            attr("BlueprintIdentifier")?.unwrap_or_default(),
                            attr("BlueprintName")?.unwrap_or_default(),
                        );
                        if runnable {
                            scheme.references.push(reference)
                        } else {
                            build.push(reference)
                        }
                    }
                    _ => {}
                }
            }
            Event::End(e) => match e.name().as_ref() {
                b"LaunchAction" => launch = false,
                b"BuildableProductRunnable" => runnable = false,
                b"BuildActionEntry" => enabled = false,
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    if scheme.references.is_empty() {
        scheme.references = build
    }
    ensure!(
        !scheme.references.is_empty(),
        "Scheme has no runnable build target"
    );
    Ok(Some(scheme))
}
