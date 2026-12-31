//! Resolve project references, configurations, source groups and embed phases.
use super::*;
mod classic;
mod config;
mod dependencies;
mod flags;
pub(super) mod framework;
mod modern;
mod phases;
mod product;
pub(super) use config::words;
use config::{apply, read_config};
pub(super) use product::{TargetConfig, make_target, validate_extensions};
use quick_xml::{Reader, events::Event};

pub(super) fn files(path: &Path) -> Result<Vec<PathBuf>> {
    if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("xcodeproj"))
    {
        return Ok(vec![path.join("project.pbxproj")]);
    }
    if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("pbxproj") || s.eq_ignore_ascii_case("xcproj"))
    {
        return Ok(vec![path.to_owned()]);
    }
    let file = if path.is_dir() {
        path.join("contents.xcworkspacedata")
    } else {
        path.to_owned()
    };
    let ws = file.parent().context(crate::tr!("Workspace non valido"))?;
    let root = ws
        .parent()
        .context(crate::tr!("Cartella workspace assente"))?;
    let xml = fs::read_to_string(&file)
        .with_context(|| crate::tr!("Workspace non leggibile: {}", file.display()))?;
    let mut reader = Reader::from_str(&xml);
    let mut stack = vec![root.to_owned()];
    let mut files = BTreeSet::new();
    loop {
        let event = reader.read_event()?;
        match &event {
            Event::Start(e) | Event::Empty(e)
                if matches!(e.name().as_ref(), b"FileRef" | b"Group") =>
            {
                let attr = e
                    .try_get_attribute("location")?
                    .context(crate::tr!("Workspace privo di location"))?;
                let loc = attr.decode_and_unescape_value(reader.decoder())?;
                let (base, relative) = loc
                    .split_once(':')
                    .context(crate::tr!("Location workspace non valida"))?;
                let p = match base {
                    "self" => root.to_owned(),
                    "group" => stack
                        .last()
                        .context(crate::tr!("Gruppo mancante"))?
                        .join(relative),
                    "container" => root.join(relative),
                    _ => bail!(crate::tr!("Workspace location non supportata: {loc}",)),
                };
                if e.name().as_ref() == b"Group" {
                    if matches!(event, Event::Start(_)) {
                        stack.push(p);
                    }
                } else if p.extension().is_some_and(|s| s == "xcodeproj") {
                    files.insert(local(root, &p)?.join("project.pbxproj"));
                }
            }
            Event::End(e) if e.name().as_ref() == b"Group" => {
                ensure!(stack.len() > 1, crate::tr!("Gruppi sbilanciati"));
                stack.pop();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    ensure!(
        !files.is_empty(),
        crate::tr!("Nessun progetto locale nel workspace")
    );
    Ok(files.into_iter().collect())
}

pub(super) struct Project {
    root: PathBuf,
    objects: Dictionary,
    main: String,
    name: String,
    parent: BTreeMap<String, String>,
    bundle: PathBuf,
}

impl Project {
    pub fn load(file: &Path) -> Result<Self> {
        let bundle = file
            .parent()
            .context(crate::tr!("Percorso .xcodeproj mancante"))?;
        let json = if suffix(file).eq_ignore_ascii_case("xcproj") {
            file.to_owned()
        } else {
            bundle.join("project.xcproj")
        };
        let value = if suffix(file).eq_ignore_ascii_case("xcproj") || json.is_file() {
            ensure!(
                !bundle.join("project.pbxproj").exists(),
                crate::tr!("Progetto ambiguo. Sono presenti entrambi i formati Xcode")
            );
            modern::load(&json).context(crate::tr!("Formato project.xcproj di Xcode 27"))?
        } else {
            classic::load(file).with_context(|| crate::tr!("Lettura di {}", file.display()))?
        };
        let data = value
            .as_dictionary()
            .context(crate::tr!("Formato PBX non valido"))?;
        let main = scalar(data, "rootObject")?;
        let objects = data
            .get("objects")
            .and_then(Value::as_dictionary)
            .context(crate::tr!("Oggetti PBX mancanti"))?
            .clone();
        let mut parent = BTreeMap::new();
        for (id, v) in &objects {
            let item = v
                .as_dictionary()
                .context(crate::tr!("Oggetto PBX non valido"))?;
            for child in array(item, "children")? {
                parent.insert(child.to_owned(), id.to_owned());
            }
        }
        let root = bundle
            .parent()
            .context(crate::tr!("Cartella progetto mancante"))?
            .to_owned();
        let mut p = Self {
            root,
            main,
            name: bundle
                .file_stem()
                .and_then(|s| s.to_str())
                .context(crate::tr!("Nome del progetto non valido"))?
                .into(),
            objects,
            parent,
            bundle: bundle.to_owned(),
        };
        if let Some(path) = p
            .obj(&p.main)?
            .get("projectDirPath")
            .and_then(Value::as_string)
            .filter(|s| !s.is_empty())
        {
            p.root = local(&p.root, Path::new(path))?;
        }
        Ok(p)
    }
    fn obj(&self, id: &str) -> Result<&Dictionary> {
        self.objects
            .get(id)
            .and_then(Value::as_dictionary)
            .with_context(|| crate::tr!("Oggetto Xcode sconosciuto: {id}",))
    }
    fn targets(&self) -> Result<Vec<&str>> {
        array(self.obj(&self.main)?, "targets")
    }
    pub fn products(&self, include_libraries: bool) -> Result<Vec<(String, String, String)>> {
        let mut apps = Vec::new();
        for id in self.targets()? {
            let target = self.obj(id)?;
            let product = target.get("productType").and_then(Value::as_string);
            if product == Some(APP)
                || (include_libraries
                    && matches!(product, Some(STATIC | DYNAMIC | FRAMEWORK | BUNDLE)))
            {
                apps.push((
                    id.to_owned(),
                    scalar(target, "name")?,
                    target
                        .get("objectID")
                        .and_then(Value::as_string)
                        .unwrap_or(id)
                        .to_owned(),
                ));
            }
        }
        Ok(apps)
    }

    fn path(&self, id: &str) -> Result<PathBuf> {
        let mut current = id;
        let mut visited = BTreeSet::new();
        let mut parts = Vec::new();
        loop {
            ensure!(visited.insert(current), crate::tr!("Ciclo nei gruppi PBX"));
            let obj = self.obj(current)?;
            if let Some(p) = obj.get("path").and_then(Value::as_string) {
                parts.push(p);
            }
            match obj
                .get("sourceTree")
                .and_then(Value::as_string)
                .unwrap_or("<group>")
            {
                "SOURCE_ROOT" => break,
                "<group>" => {
                    if let Some(p) = self.parent.get(current) {
                        current = p;
                    } else {
                        break;
                    }
                }
                other => bail!(crate::tr!("sourceTree non supportato: {other}",)),
            }
        }
        let relative = parts.into_iter().rev().collect::<PathBuf>();
        local(&self.root, &relative)
    }

    fn settings(
        &self,
        owner: &Dictionary,
        configuration: &str,
        settings: &mut BTreeMap<String, String>,
    ) -> Result<()> {
        let Some(list) = owner
            .get("buildConfigurationList")
            .and_then(Value::as_string)
        else {
            return Ok(());
        };
        for id in array(self.obj(list)?, "buildConfigurations")? {
            let c = self.obj(id)?;
            if scalar(c, "name")? != configuration {
                continue;
            }
            let base = if let Some(id) = c
                .get("baseConfigurationReference")
                .and_then(Value::as_string)
            {
                Some(self.path(id)?)
            } else if let Some(path) = c
                .get("baseConfigurationReferenceRelativePath")
                .and_then(Value::as_string)
            {
                let folder = self.path(&scalar(c, "baseConfigurationReferenceAnchor")?)?;
                Some(local(&self.root, &folder.join(path))?)
            } else {
                None
            };
            if let Some(file) = base {
                read_config(&self.root, &file, settings, &mut BTreeSet::new())?;
            }
            let values = c
                .get("buildSettings")
                .and_then(Value::as_dictionary)
                .context(crate::tr!("buildSettings mancanti"))?;
            let mut rows = Vec::new();
            for (key, value) in values {
                let value = match value {
                    Value::String(s) => s.clone(),
                    Value::Integer(n) => n.to_string(),
                    Value::Array(_) => array(values, key)?
                        .iter()
                        .map(|arg| {
                            if arg.contains(char::is_whitespace) {
                                format!("\"{}\"", arg.replace('"', "\\\""))
                            } else {
                                arg.to_string()
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" "),
                    _ => bail!(crate::tr!("Valore non supportato in {key}",)),
                };
                rows.push((key.clone(), value));
            }
            apply(settings, rows)?;
            return Ok(());
        }
        bail!(crate::tr!("Configurazione {configuration} assente",))
    }

    pub fn plan(&self, id: &str, args: &BuildArgs) -> Result<Plan> {
        let configuration = match &args.configuration {
            Some(config) => config.clone(),
            None => {
                let list = self
                    .obj(&self.main)?
                    .get("buildConfigurationList")
                    .and_then(Value::as_string)
                    .map(|id| self.obj(id))
                    .transpose()?;
                list.and_then(|c| c.get("defaultConfigurationName"))
                    .and_then(Value::as_string)
                    .unwrap_or("Release")
                    .to_owned()
            }
        };
        let mut blockers = Vec::new();
        let build = TargetConfig {
            config: &configuration,
            args,
        };
        let (app, embedded) = self.target(id, build, &mut blockers)?;
        let mut extensions = Vec::new();
        let mut xpc_services = Vec::new();
        let mut helper_apps = Vec::new();
        let mut identifiers = BTreeSet::from([app.bundle_id.clone()]);
        let mut locations = BTreeSet::new();
        let mut pending = std::collections::VecDeque::from_iter(
            embedded
                .into_iter()
                .map(|(child, location)| (child, location, None::<PathBuf>, 1usize)),
        );
        while let Some((child, location, parent, depth)) = pending.pop_front() {
            let (mut child, nested) = self.target(&child, build, &mut blockers)?;
            ensure!(
                nested.is_empty() || app.destination.mac(),
                crate::tr!("Estensione annidata non supportata")
            );
            ensure!(depth <= 128, "Embedded macOS bundle graph is too deep");
            ensure!(
                identifiers.insert(child.bundle_id.clone()),
                "Duplicate embedded bundle identifier {}",
                child.bundle_id
            );
            child.embedded_location = Some(location);
            child.embedded_parent = parent.clone();
            let path = child
                .bundle_subpath()
                .context("Embedded target location missing")?;
            ensure!(
                locations.insert(path.to_string_lossy().to_ascii_lowercase()),
                "Duplicate embedded product path for {}",
                child.product
            );
            if app.destination.mac() && child.extension {
                let owner = if let Some(parent) = &parent {
                    extensions
                        .iter()
                        .chain(&xpc_services)
                        .chain(&helper_apps)
                        .find(|target: &&Target| target.bundle_subpath().as_ref() == Some(parent))
                        .context("Missing embedded extension owner")?
                } else {
                    &app
                };
                validate_extensions(owner, std::slice::from_ref(&child))?;
            }
            pending.extend(
                nested
                    .into_iter()
                    .map(|(target, location)| (target, location, Some(path.clone()), depth + 1)),
            );
            match location {
                EmbeddedLocation::Extension => {
                    ensure!(child.extension, "PlugIns requires an application extension");
                    extensions.push(child);
                }
                EmbeddedLocation::Xpc => {
                    ensure!(
                        child.xpc_service,
                        "XPCServices requires an XPC service target"
                    );
                    xpc_services.push(child);
                }
                EmbeddedLocation::LoginItem | EmbeddedLocation::HelperApp => {
                    ensure!(
                        !child.extension
                            && !child.xpc_service
                            && child.standalone_extension().is_none(),
                        "Helper location requires an application target"
                    );
                    helper_apps.push(child);
                }
            }
        }
        if !app.destination.mac() {
            validate_extensions(&app, &extensions)?;
        }
        let mut static_libraries = Vec::new();
        let mut visiting = BTreeSet::new();
        for consumer in std::iter::once(&app)
            .chain(&extensions)
            .chain(&xpc_services)
            .chain(&helper_apps)
        {
            for name in &consumer.dependencies {
                self.library(
                    consumer,
                    name,
                    build,
                    &mut blockers,
                    &mut visiting,
                    &mut static_libraries,
                )?;
            }
        }
        for target in std::iter::once(&app)
            .chain(&extensions)
            .chain(&xpc_services)
            .chain(&helper_apps)
            .chain(&static_libraries)
        {
            for name in &target.linked_targets {
                if app.standalone_extension().is_none()
                    && static_libraries
                        .iter()
                        .any(|lib| lib.name == *name && lib.dynamic())
                    && !app.embedded_targets.contains(name)
                    && !target.embedded_targets.contains(name)
                    && !target.embedded_parent.as_ref().is_some_and(|parent| {
                        extensions
                            .iter()
                            .chain(&xpc_services)
                            .chain(&helper_apps)
                            .any(|owner| {
                                owner
                                    .bundle_subpath()
                                    .is_some_and(|path| parent.starts_with(path))
                                    && owner.embedded_targets.contains(name)
                            })
                    })
                {
                    blockers.push(crate::tr!(
                        "{}: incorpora {name}.framework nella fase Frameworks di copia dell’app",
                        target.name
                    ));
                }
            }
        }
        let package_lock = if std::iter::once(&app)
            .chain(&extensions)
            .chain(&xpc_services)
            .chain(&helper_apps)
            .chain(&static_libraries)
            .any(|t| !t.packages.is_empty())
        {
            let workspace = if suffix(&args.project).eq_ignore_ascii_case("xcworkspace") {
                Some(std::path::absolute(&args.project)?)
            } else if suffix(&args.project).eq_ignore_ascii_case("xcworkspacedata") {
                std::path::absolute(&args.project)?
                    .parent()
                    .map(Path::to_owned)
            } else {
                None
            };
            let mut lock = None;
            for base in workspace
                .into_iter()
                .chain([self.bundle.join("project.xcworkspace")])
            {
                let f = base.join("xcshareddata/swiftpm/Package.resolved");
                if f.try_exists()? {
                    lock = Some(local(&base, &f)?);
                    break;
                }
            }
            lock
        } else {
            None
        };
        Ok(Plan {
            swift_package: false,
            package_lock,
            static_libraries,
            root: self.root.clone(),
            configuration,
            app,
            extensions,
            xpc_services,
            helper_apps,
            blockers,
        })
    }
}

pub(super) fn suffix(p: &Path) -> &str {
    p.extension().and_then(|e| e.to_str()).unwrap_or_default()
}

pub(super) fn resolve(s: &BTreeMap<String, String>, key: &str, default: &str) -> Result<String> {
    expand(s.get(key).map(String::as_str).unwrap_or(default), s)
}
pub(super) fn expand(input: &str, settings: &BTreeMap<String, String>) -> Result<String> {
    let mut value = input.to_owned();
    for _ in 0..64 {
        let Some(start) = value.find("$(").or_else(|| value.find("\u{24}{")) else {
            return Ok(value);
        };
        let end = if value.as_bytes()[start + 1] == b'(' {
            ')'
        } else {
            '}'
        };
        let pos = start
            + 2
            + value[start + 2..]
                .find(end)
                .context(crate::tr!("Variabile Xcode non chiusa"))?;
        let raw = &value[start + 2..pos];
        let (key, modifier) = raw.split_once(':').unwrap_or((raw, ""));
        let v = settings
            .get(key)
            .with_context(|| crate::tr!("Variabile Xcode non definita: {key}",))?;
        let replacement = match modifier {
            "" => v.clone(),
            "rfc1034identifier" => v.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "-"),
            "c99extidentifier" => v.replace(|c: char| !c.is_ascii_alphanumeric() && c != '_', "_"),
            _ => bail!(crate::tr!("Modificatore Xcode non supportato: {modifier}",)),
        };
        ensure!(
            value.len() + replacement.len() <= 1024 * 1024,
            crate::tr!("Espansione Xcode troppo grande")
        );
        value.replace_range(start..=pos, &replacement);
    }
    bail!(crate::tr!("Espansione Xcode ciclica o troppo profonda"))
}

fn expand_values(value: &mut Value, settings: &BTreeMap<String, String>) -> Result<()> {
    match value {
        Value::String(s) => *s = expand(s, settings)?,
        Value::Dictionary(d) => {
            for v in d.values_mut() {
                expand_values(v, settings)?;
            }
        }
        Value::Array(a) => {
            for v in a {
                expand_values(v, settings)?;
            }
        }
        _ => {}
    }
    Ok(())
}
