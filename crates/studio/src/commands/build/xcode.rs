//! Read local Xcode metadata. Never invoke project shell phases implicitly.
mod assets;
mod compiler;
pub(super) use compiler::{embed, sign_binary};
pub(super) use project::framework::device_library;
pub(super) use resources::{compile_interface, verify as verify_resource};
mod packages;
mod project;
mod resources;
mod strings;
mod swiftpm;

use super::{BuildArgs, Product, ipa};
use anyhow::{Context, Result, bail, ensure};
use plist::{Dictionary, Value};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const APP: &str = "com.apple.product-type.application";
const FRAMEWORK: &str = "com.apple.product-type.framework";
const STATIC: &str = "com.apple.product-type.library.static";
const EXT: &str = "com.apple.product-type.app-extension";

#[derive(Debug, Serialize)]
struct Script {
    name: String,
    after: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    inputs: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    outputs: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    input_lists: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    output_lists: Vec<String>,
    #[serde(skip)]
    body: String,
}
#[derive(Debug, Serialize)]
struct Target {
    name: String,
    product: String,
    bundle_id: String,
    minimum: String,
    extension: bool,
    static_library: bool,
    dynamic_framework: bool,
    #[serde(skip)]
    external: BTreeMap<String, (PathBuf, String)>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    embedded_targets: BTreeSet<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    scripts: Vec<Script>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    linked_targets: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    dependencies: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    packages: BTreeSet<packages::Dependency>,
    sources: BTreeSet<PathBuf>,
    resources: BTreeSet<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<PathBuf>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    file_flags: BTreeMap<PathBuf, Vec<String>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    flags: BTreeMap<String, Vec<String>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    headers: BTreeMap<String, PathBuf>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    framework_dirs: Vec<PathBuf>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    include_dirs: Vec<PathBuf>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    library_dirs: Vec<PathBuf>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    embedded_frameworks: BTreeSet<PathBuf>,
    frameworks: BTreeSet<String>,
    libraries: BTreeSet<PathBuf>,
    info: Dictionary,
    entitlements: Dictionary,
    #[serde(skip)]
    settings: BTreeMap<String, String>,
}

#[derive(Debug, Serialize)]
struct Plan {
    root: PathBuf,
    configuration: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    package_lock: Option<PathBuf>,
    app: Target,
    extensions: Vec<Target>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    static_libraries: Vec<Target>,
    blockers: Vec<String>,
}

pub fn is_project(path: &Path) -> bool {
    swiftpm::matches(path)
        || path.extension().is_some_and(|s| {
            [
                "xcodeproj",
                "xcworkspace",
                "xcproj",
                "pbxproj",
                "xcworkspacedata",
            ]
            .iter()
            .any(|e| s.eq_ignore_ascii_case(e))
        })
}

/// The plugin path is a host preference, never taken from project settings.
fn swift_plugins(cmd: &mut std::process::Command, pm: bool) -> Result<()> {
    if let Some(paths) = std::env::var_os("XAPP_SWIFT_PLUGINS") {
        for path in std::env::split_paths(&paths) {
            ensure!(
                path.is_absolute() && path.is_dir(),
                crate::tr!(
                    "XAPP_SWIFT_PLUGINS richiede cartelle assolute di plugin Swift compatibili con il sistema host"
                )
            );
            if pm {
                cmd.arg("-Xswiftc");
            }
            cmd.arg("-plugin-path");
            if pm {
                cmd.arg("-Xswiftc");
            }
            cmd.arg(path);
        }
    }
    Ok(())
}

fn open(args: &BuildArgs) -> Result<Plan> {
    if swiftpm::matches(&args.project) {
        return swiftpm::plan(args, false);
    }
    ensure!(
        is_project(&args.project),
        crate::tr!("Seleziona un progetto .xcodeproj o un workspace .xcworkspace")
    );
    let source = std::path::absolute(&args.project)?;
    let mut projects = Vec::new();
    let mut selected = None;
    for file in project::files(&source)? {
        let project = project::Project::load(&file)?;
        let mut matched = false;
        for (id, name) in project.applications()? {
            if args.target.as_ref().is_none_or(|t| t == &name) {
                projects.push((id, name));
                matched = true;
            }
        }
        if matched {
            selected = Some(project);
        }
    }
    ensure!(
        !projects.is_empty(),
        crate::tr!("Nessun target applicazione corrispondente. Controlla il progetto e --target")
    );
    ensure!(
        projects.len() == 1,
        crate::tr!(
            "Seleziona un'app con --target. Candidati: {}",
            projects
                .iter()
                .map(|(_, name)| name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    );
    let (id, _) = projects.remove(0);
    selected
        .context(crate::tr!("Progetto non disponibile"))?
        .plan(&id, args)
}

impl Target {
    fn has_plugins(&self) -> bool {
        self.packages.iter().any(|dep| dep.plugin)
    }
    fn swift(&self) -> bool {
        self.sources.iter().any(|p| project::suffix(p) == "swift")
    }
    fn needs_sdk(&self) -> bool {
        self.swift()
            || !self.frameworks.is_empty()
            || self
                .flags
                .get("OTHER_LDFLAGS")
                .is_some_and(|args| args.iter().any(|a| a.starts_with("-l")))
            || self.libraries.iter().any(|p| p.is_relative())
    }
}

impl Plan {
    fn targets(&self) -> impl Iterator<Item = &Target> {
        std::iter::once(&self.app)
            .chain(self.extensions.iter())
            .chain(self.static_libraries.iter())
    }
}

/// Format a local, read-only inspection for the project screen.
pub fn summary(args: &BuildArgs) -> Result<String> {
    let plan = open(args)?;
    let mut lines = Vec::new();
    for target in plan.targets() {
        let rights = crate::commands::entitlements::Rights::read(&target.entitlements)?;
        let mut caps = Vec::new();
        if rights.health {
            caps.push("HealthKit".to_string());
        }
        if rights.multicast {
            caps.push("Multicast".to_string());
        }
        if !rights.groups.is_empty() {
            caps.push(format!("App Groups × {}", rights.groups.len()));
        }
        caps.extend(rights.additional.into_keys());
        let kind = if target.static_library {
            crate::tr!("Libreria statica")
        } else if target.dynamic_framework {
            crate::tr!("Framework dinamico")
        } else if !target.extension {
            crate::tr!("App")
        } else if target
            .info
            .get("NSExtension")
            .and_then(Value::as_dictionary)
            .and_then(|d| d.get("NSExtensionPointIdentifier"))
            .and_then(Value::as_string)
            == Some("com.apple.widgetkit-extension")
        {
            crate::tr!("Widget")
        } else {
            crate::tr!("Estensione")
        };
        let detail = if swiftpm::matches(&args.project) {
            format!("{}  ·  SwiftPM", target.bundle_id)
        } else {
            crate::tr!(
                "iOS {}  ·  {} sorgenti",
                target.minimum,
                target.sources.len()
            )
        };
        lines.push(format!("{kind}  /  {}  ·  {detail}", target.name));
        for script in &target.scripts {
            lines.push(crate::tr!("Script  /  {}", script.name));
        }
        for dep in &target.packages {
            let kind = if dep.plugin {
                crate::tr!("Plugin SwiftPM")
            } else {
                "SwiftPM"
            };
            lines.push(format!("{kind}  /  {}  ·  {}", dep.identity, dep.product));
            if let Some(traits) = &dep.traits {
                lines.push(crate::tr!(
                    "Traits  /  {}",
                    traits.iter().cloned().collect::<Vec<_>>().join(", ")
                ));
            }
        }
        for path in target.resources.iter().filter(|p| resources::generated(p)) {
            lines.push(crate::tr!("Risorsa da compilare  /  {}", path.display()));
        }
        if !caps.is_empty() {
            lines.push(caps.join("  ·  "));
        }
    }
    if swiftpm::matches(&args.project) {
        lines.push(
            crate::tr!("SwiftPM  /  verifica Package.swift solo durante la build. Richiede Swift e SDK iOS.")
                .into(),
        );
    }
    if plan.targets().any(|t| !t.packages.is_empty()) {
        lines.push(crate::tr!("La build esegue i manifesti SwiftPM, può avviare plugin e scaricare dipendenze. I moduli Swift richiedono l’SDK iPhoneOS.").into());
    }
    if plan.targets().any(Target::needs_sdk) {
        lines.push(crate::tr!("Richiede iPhoneOS.sdk.").into());
    }
    if plan.targets().any(Target::swift) {
        lines.push(crate::tr!("Richiede swiftc per iOS.").into());
    }
    if plan
        .targets()
        .any(|t| t.resources.iter().any(|p| assets::is_catalog(p)) || t.icon.is_some())
    {
        lines.push(crate::tr!("Cataloghi risorse  /  xactool").into());
    }
    for b in plan.blockers {
        lines.push(crate::tr!("Blocco  /  {b}",));
    }
    Ok(lines.join("\n"))
}

/// Inspect the same input graph that the compiler consumes, even without the SDK.
pub fn describe(args: &BuildArgs) -> Result<serde_json::Value> {
    let plan = open(args)?;
    let pm = swiftpm::matches(&args.project);
    let needs_sdk = pm || plan.targets().any(Target::needs_sdk);
    let needs_pm = pm || plan.targets().any(|t| !t.packages.is_empty());
    let needs_swift = needs_pm || plan.targets().any(Target::swift);
    let mut data = serde_json::to_value(plan)?;
    if let Some(libs) = data["static_libraries"].as_array_mut() {
        let frameworks = libs
            .extract_if(.., |lib| lib["dynamic_framework"] == true)
            .collect::<Vec<_>>();
        if !frameworks.is_empty() {
            data["dynamic_frameworks"] = frameworks.into();
        }
    }
    if pm && args.ios_version.is_none() {
        let clear = |v: &mut serde_json::Value| {
            v["minimum"] = serde_json::Value::Null;
            if let Some(info) = v["info"].as_object_mut() {
                info.remove("MinimumOSVersion");
            }
        };
        clear(&mut data["app"]);
        if let Some(extensions) = data["extensions"].as_array_mut() {
            for e in extensions {
                clear(e);
            }
        }
    }
    Ok(
        serde_json::json!({"ok":true,"kind":if pm {"xtool-plan"}else{"xcode-plan"},"ipa":false,"manifestEvaluated":false,"needsSwiftPM":needs_pm,"needsSdk":needs_sdk,"needsSwift":needs_swift,"project":data}),
    )
}

pub(super) fn compile(args: &BuildArgs) -> Result<Product> {
    let pm = swiftpm::matches(&args.project);
    let plan = if pm {
        swiftpm::plan(args, true)?
    } else {
        open(args)?
    };
    ensure!(
        plan.blockers.is_empty(),
        crate::tr!("Build non supportata:\n{}", plan.blockers.join("\n"))
    );
    ipa::publish(&plan.root, args.output.as_deref(), true, |app| {
        if pm {
            swiftpm::build(&plan, app, args)
        } else {
            compiler::build(&plan, app, args.sdk.as_deref())
        }
    })
}

fn scalar(d: &Dictionary, k: &str) -> Result<String> {
    d.get(k)
        .and_then(Value::as_string)
        .map(str::to_owned)
        .with_context(|| crate::tr!("Campo Xcode assente o non valido: {k}",))
}
fn array<'a>(d: &'a Dictionary, k: &str) -> Result<Vec<&'a str>> {
    match d.get(k) {
        None => Ok(Vec::new()),
        Some(v) => v
            .as_array()
            .with_context(|| crate::tr!("Elenco atteso: {k}",))?
            .iter()
            .map(|s| {
                s.as_string()
                    .with_context(|| crate::tr!("Riferimento non valido in {k}",))
            })
            .collect(),
    }
}

/// Validate filesystem inputs before passing them to a compiler or copying them.
fn local(root: &Path, path: &Path) -> Result<PathBuf> {
    let p = root.join(path);
    let absolute = fs::canonicalize(&p)
        .with_context(|| crate::tr!("Percorso non disponibile: {}", p.display()))?;
    ensure!(
        absolute.starts_with(fs::canonicalize(root)?),
        crate::tr!("Percorso esterno al progetto: {}", p.display())
    );
    Ok(p)
}

pub(super) fn file_name(value: &str) -> Result<()> {
    ensure!(
        !value.is_empty()
            && value.len() < 200
            && !value.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|', '\0'])
            && !value.starts_with('-')
            && !value.ends_with(['.', ' ']),
        crate::tr!("Nome di prodotto non valido: {value}",)
    );
    Ok(())
}
