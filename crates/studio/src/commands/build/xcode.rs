//! Read local Xcode metadata. Never invoke project shell phases implicitly.
mod assets;
mod compiler;
pub(super) use compiler::{embed, sign_binary};
pub(super) use project::framework::platform_library;
pub(super) use resources::{compile_interface, verify as verify_resource};
mod core_data;
pub mod editor;
pub(super) mod generate;
mod packages;
mod project;
mod resources;
mod scheme;
mod strings;
mod swiftpm;
pub(super) use compiler::linker;

use super::{BuildArgs, Destination, Product, ipa};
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
const DYNAMIC: &str = "com.apple.product-type.library.dynamic";
const BUNDLE: &str = "com.apple.product-type.bundle";
const EXT: &str = "com.apple.product-type.app-extension";
const XPC: &str = "com.apple.product-type.xpc-service";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EmbeddedLocation {
    Extension,
    Xpc,
    LoginItem,
    HelperApp,
}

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
    #[serde(skip)]
    destination: Destination,
    name: String,
    product: String,
    bundle_id: String,
    minimum: String,
    extension: bool,
    xpc_service: bool,
    #[serde(skip)]
    embedded_location: Option<EmbeddedLocation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    embedded_parent: Option<PathBuf>,
    static_library: bool,
    dynamic_framework: bool,
    dynamic_library: bool,
    resource_bundle: bool,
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
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    framework_files: BTreeMap<PathBuf, PathBuf>,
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
    #[serde(skip)]
    swift_package: bool,
    root: PathBuf,
    configuration: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    package_lock: Option<PathBuf>,
    app: Target,
    extensions: Vec<Target>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    xpc_services: Vec<Target>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    helper_apps: Vec<Target>,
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

/// Only host configuration can select native compiler plugins.
pub(super) fn swift_plugins(cmd: &mut std::process::Command, pm: bool) -> Result<()> {
    let compiler = PathBuf::from(cmd.get_program());
    for (flag, value) in macro_options(
        &compiler,
        std::env::var_os("XAPP_SWIFT_PLUGINS"),
        std::env::var_os("XAPP_SWIFT_MACROS"),
    )? {
        for arg in [std::ffi::OsStr::new(flag), value.as_os_str()] {
            if pm {
                cmd.arg("-Xswiftc");
            }
            cmd.arg(arg);
        }
    }
    Ok(())
}

fn macro_options(
    compiler: &Path,
    plugins: Option<std::ffi::OsString>,
    servers: Option<std::ffi::OsString>,
) -> Result<Vec<(&'static str, std::ffi::OsString)>> {
    // The SwiftData + SwiftUI overlay declares @Query. Non-Darwin hosts
    // do not enable automatic SDK overlay imports by default.
    let mut options = vec![(
        "-Xfrontend",
        std::ffi::OsString::from("-enable-cross-import-overlays"),
    )];
    if let Some(paths) = plugins {
        for path in std::env::split_paths(&paths) {
            ensure!(
                path.is_absolute() && (path.is_dir() || path.is_file()),
                "XAPP_SWIFT_PLUGINS requires absolute host plugin directories or libraries"
            );
            options.push((
                if path.is_dir() {
                    "-plugin-path"
                } else {
                    "-load-plugin-library"
                },
                path.into_os_string(),
            ));
        }
    }
    if let Some(paths) = servers {
        let mut modules = BTreeSet::new();
        for entry in std::env::split_paths(&paths) {
            let (path, names) = entry.to_str().and_then(|s| s.rsplit_once('#')).context(
                "Set XAPP_SWIFT_MACROS to an absolute executable path followed by #ModuleName",
            )?;
            let path = Path::new(path);
            ensure!(
                path.is_absolute() && path.is_file() && !path.to_string_lossy().contains('#'),
                "Invalid Swift macro executable {}",
                path.display()
            );
            for name in names.split(',') {
                ensure!(
                    !name.is_empty()
                        && !name.as_bytes()[0].is_ascii_digit()
                        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                        && modules.insert(name.to_owned()),
                    "Invalid or duplicate macro module {name}"
                );
            }
            options.push(("-load-plugin-executable", entry.into_os_string()));
        }
    } else if compiler.is_absolute() {
        let path = compiler.with_file_name(format!(
            "OpenAppleMacrosServer{}",
            std::env::consts::EXE_SUFFIX
        ));
        if path.try_exists()? {
            ensure!(
                path.is_file() && !path.to_string_lossy().contains('#'),
                "Invalid OpenAppleMacrosServer path"
            );
            let mut value = path.into_os_string();
            value.push("#SwiftDataMacros,SwiftUIMacros,PreviewsMacros,FoundationModelsMacros,FoundationMacros");
            options.push(("-load-plugin-executable", value));
        }
    }
    Ok(options)
}

#[test]
fn trusted_macro_options() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let server = dir.join(format!(
        "OpenAppleMacrosServer{}",
        std::env::consts::EXE_SUFFIX
    ));
    fs::write(&server, []).unwrap();
    let compiler = dir.join("swiftc");
    let opts = macro_options(&compiler, None, None).unwrap();
    assert_eq!(
        opts[0].1,
        std::ffi::OsStr::new("-enable-cross-import-overlays")
    );
    assert!(opts[1].1.to_string_lossy().contains("#SwiftDataMacros,"));
    let custom = format!("{}#Local,Extra", server.display());
    let opts = macro_options(
        &compiler,
        Some(std::env::join_paths([dir, server.as_path()]).unwrap()),
        Some(custom.clone().into()),
    )
    .unwrap();
    assert_eq!(
        opts.iter().map(|x| x.0).collect::<Vec<_>>(),
        [
            "-Xfrontend",
            "-plugin-path",
            "-load-plugin-library",
            "-load-plugin-executable"
        ]
    );
    assert_eq!(opts[3].1, std::ffi::OsStr::new(&custom));
    for suffix in [",Local", ",1bad", ","] {
        assert!(macro_options(&compiler, None, Some(format!("{custom}{suffix}").into())).is_err());
    }
    assert!(macro_options(&compiler, Some("relative".into()), None).is_err());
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
    let files = project::files(&source)?;
    let scheme = scheme::select(&source, &files, args)?;
    for file in files {
        let project = project::Project::load(&file)?;
        let mut matched = false;
        for (id, name, blueprint) in
            project.products(args.is_macos() && (args.target.is_some() || args.scheme.is_some()))?
        {
            if args.target.as_ref().is_none_or(|t| t == &name)
                && scheme
                    .as_ref()
                    .is_none_or(|s| s.matches(&file, &blueprint, &name))
            {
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
    let mut args = args.clone();
    if let Some(s) = scheme {
        args.configuration = args.configuration.or(s.configuration);
    }
    selected
        .context(crate::tr!("Progetto non disponibile"))?
        .plan(&id, &args)
}

impl Target {
    fn bundle_subpath(&self) -> Option<PathBuf> {
        let (directory, extension) = match self.embedded_location? {
            EmbeddedLocation::Extension => ("PlugIns", "appex"),
            EmbeddedLocation::Xpc => ("XPCServices", "xpc"),
            EmbeddedLocation::LoginItem => ("Library/LoginItems", "app"),
            EmbeddedLocation::HelperApp => ("Helpers", "app"),
        };
        Some(
            self.embedded_parent
                .as_deref()
                .unwrap_or_else(|| Path::new(""))
                .join(directory)
                .join(format!("{}.{extension}", self.product)),
        )
    }

    /// Bundle path relative to the containing application's Contents directory.
    fn desktop_bundle_subpath(&self) -> Option<PathBuf> {
        let staging = self.bundle_subpath()?;
        let mut path = PathBuf::new();
        let mut components = staging.components().peekable();
        while let Some(component) = components.next() {
            path.push(component.as_os_str());
            if components.peek().is_some()
                && matches!(
                    Path::new(component.as_os_str())
                        .extension()
                        .and_then(|s| s.to_str()),
                    Some("app" | "appex" | "xpc")
                )
            {
                path.push("Contents");
            }
        }
        Some(path)
    }

    fn framework_runpaths(&self) -> Vec<String> {
        if self.destination.mac()
            && let Some(path) = self.desktop_bundle_subpath()
        {
            let depth = path.components().count() + 2;
            let mut parents = path
                .components()
                .enumerate()
                .filter(|(index, component)| {
                    *index + 1 < depth - 2
                        && matches!(
                            Path::new(component.as_os_str())
                                .extension()
                                .and_then(|s| s.to_str()),
                            Some("app" | "appex" | "xpc")
                        )
                })
                .map(|(index, _)| depth - index - 2)
                .collect::<Vec<_>>();
            parents.reverse();
            return std::iter::once(1)
                .chain(parents)
                .chain(std::iter::once(depth))
                .map(|levels| format!("@executable_path/{}Frameworks", "../".repeat(levels)))
                .collect();
        }
        self.destination
            .framework_runpaths(self.embedded_location.is_some())
            .map(str::to_owned)
            .collect()
    }
    fn standalone_extension(&self) -> Option<&'static str> {
        if self.static_library {
            Some("a")
        } else if self.dynamic_library {
            Some("dylib")
        } else if self.dynamic_framework {
            Some("framework")
        } else if self.resource_bundle {
            Some("bundle")
        } else {
            None
        }
    }
    fn dynamic(&self) -> bool {
        self.dynamic_framework || self.dynamic_library
    }
    fn executable_name(&self) -> String {
        if self.dynamic_library {
            format!("lib{}.dylib", self.product)
        } else {
            self.product.clone()
        }
    }
    fn has_plugins(&self) -> bool {
        self.packages.iter().any(|dep| dep.plugin)
    }
    fn package_entry(&self) -> bool {
        self.sources.is_empty()
            && !self.static_library
            && !self.dynamic()
            && !self.resource_bundle
            && self
                .packages
                .iter()
                .any(|dep| !dep.plugin && dep.product == self.product)
    }
    fn swift(&self) -> bool {
        self.package_entry() || self.sources.iter().any(|p| project::suffix(p) == "swift")
    }
    fn needs_sdk(&self) -> bool {
        self.swift()
            || !self.frameworks.is_empty()
            || self.flags.get("OTHER_LDFLAGS").is_some_and(|args| {
                args.iter()
                    .any(|a| a.starts_with("-l") || a == "-weak_framework")
            })
            || self.libraries.iter().any(|p| p.is_relative())
    }
}

impl Plan {
    fn embedded(&self) -> impl Iterator<Item = &Target> {
        self.extensions
            .iter()
            .chain(&self.xpc_services)
            .chain(&self.helper_apps)
    }
    fn targets(&self) -> impl Iterator<Item = &Target> {
        std::iter::once(&self.app)
            .chain(self.embedded())
            .chain(self.static_libraries.iter())
    }
    fn helper_folders(&self, parent: Option<&Path>) -> Vec<&'static str> {
        self.helper_apps
            .iter()
            .filter(|target| target.embedded_parent.as_deref() == parent)
            .map(|target| match target.embedded_location {
                Some(EmbeddedLocation::LoginItem) => "Library",
                _ => "Helpers",
            })
            .collect()
    }
}

/// Format a local, read-only inspection for the project screen.
pub fn summary(args: &BuildArgs) -> Result<String> {
    let resolved = args.resolve_mac_sdk()?;
    let args = &resolved;
    args.validate_mac_signing()?;
    let requests = args.architecture_requests();
    if requests.len() > 1 {
        return requests
            .iter()
            .map(|request| {
                Ok(format!(
                    "{}\n{}",
                    request.destination()?.0.arch(),
                    summary(request)?
                ))
            })
            .collect::<Result<Vec<_>>>()
            .map(|reports| reports.join("\n\n"));
    }
    let plan = open(args)?;
    let mut lines = Vec::new();
    for target in plan.targets() {
        let rights = crate::commands::entitlements::Rights::read_for_platform(
            &target.entitlements,
            target.destination.mac(),
        )?;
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
        } else if target.dynamic_library {
            "Dylib"
        } else if target.resource_bundle {
            "Resource bundle"
        } else if target.xpc_service {
            "XPC"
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
        let detail = if plan.swift_package {
            format!("{}  ·  SwiftPM", target.bundle_id)
        } else if target.destination.mac() {
            format!(
                "macOS {} · {} · {}",
                target.minimum,
                target.destination.arch(),
                target.sources.len()
            )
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
    if plan.app.destination != Destination::Device {
        lines.push(format!(
            "{} / {}",
            plan.app.destination.triple(&plan.app.minimum),
            plan.app.destination.sdk()
        ));
    } else if plan.swift_package {
        lines.push(
            crate::tr!("SwiftPM  /  verifica Package.swift solo durante la build. Richiede Swift e SDK iOS.")
                .into(),
        );
    }
    if plan.targets().any(|t| !t.packages.is_empty()) {
        let sdk = match plan.app.destination {
            Destination::Device => "iPhoneOS",
            Destination::ArmSimulator | Destination::IntelSimulator => "iPhoneSimulator",
            Destination::ArmMac | Destination::IntelMac => "MacOSX",
        };
        lines.push(crate::tr!("La build esegue i manifesti SwiftPM, può avviare plugin e scaricare dipendenze. I moduli Swift richiedono l’SDK {}.", sdk).into());
    }
    if plan.app.destination == Destination::Device && plan.targets().any(Target::needs_sdk) {
        lines.push(crate::tr!("Richiede iPhoneOS.sdk.").into());
    }
    if plan.app.destination == Destination::Device && plan.targets().any(Target::swift) {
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
    let resolved = args.resolve_mac_sdk()?;
    let args = &resolved;
    args.validate_mac_signing()?;
    let requests = args.architecture_requests();
    if requests.len() > 1 {
        let reports = requests.iter().map(describe).collect::<Result<Vec<_>>>()?;
        let mut report = reports[0].clone();
        report["project"]["triple"] = serde_json::json!(args.triple);
        report["architectures"] = serde_json::json!(["arm64", "x86_64"]);
        report["project"]["blockers"] = serde_json::json!(
            reports
                .iter()
                .flat_map(|report| report["project"]["blockers"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(move |blocker| format!(
                        "{}: {}",
                        report["architectures"][0].as_str().unwrap_or_default(),
                        blocker.as_str().unwrap_or_default()
                    )))
                .collect::<Vec<_>>()
        );
        report["architecturePlans"] = serde_json::json!(reports);
        return Ok(report);
    }
    let plan = open(args)?;
    let pm = plan.swift_package;
    if plan.app.destination.mac()
        && (!pm || args.destination()?.1.is_some())
        && args.device_sdk_path().is_some()
    {
        compiler::device_sdk(&plan, args)?;
    }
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
    for (field, property) in [
        ("dynamic_libraries", "dynamic_library"),
        ("resource_bundles", "resource_bundle"),
    ] {
        if let Some(libs) = data["static_libraries"].as_array_mut() {
            let products = libs
                .extract_if(.., |lib| lib[property] == true)
                .collect::<Vec<_>>();
            if !products.is_empty() {
                data[field] = products.into();
            }
        }
    }
    if let Some(triple) = &args.triple {
        data["triple"] = triple.clone().into()
    }
    if pm && args.destination()?.1.is_none() {
        let clear = |v: &mut serde_json::Value| {
            v["minimum"] = serde_json::Value::Null;
            if let Some(info) = v["info"].as_object_mut() {
                info.remove(if args.is_macos() {
                    "LSMinimumSystemVersion"
                } else {
                    "MinimumOSVersion"
                });
            }
        };
        clear(&mut data["app"]);
        if let Some(extensions) = data["extensions"].as_array_mut() {
            for e in extensions {
                clear(e);
            }
        }
    }
    let destination = args.destination()?.0;
    Ok(
        serde_json::json!({"ok":true,"kind":if pm {"xtool-plan"}else{"xcode-plan"},"ipa":false,"manifestEvaluated":false,"needsSwiftPM":needs_pm,"needsSdk":needs_sdk,"needsSwift":needs_swift,"platform":destination.sdk(),"architectures":[destination.arch()],"sdk":args.device_sdk_path(),"signing":args.mac_signing,"project":data}),
    )
}

pub(super) fn compile(args: &BuildArgs, report: &mut serde_json::Value) -> Result<Product> {
    let resolved = args.resolve_mac_sdk()?;
    let args = &resolved;
    let (destination, _) = args.destination()?;
    ensure!(
        destination == Destination::Device
            || args
                .output
                .as_deref()
                .is_some_and(|p| project::suffix(p) == "app"
                    || (destination.mac()
                        && matches!(
                            project::suffix(p),
                            "zip" | "a" | "dylib" | "framework" | "bundle"
                        ))),
        "Simulator builds require a new .app; macOS builds require a matching .app, .zip, .a, .dylib, .framework or .bundle output"
    );
    if destination.mac() {
        let path = std::path::absolute(
            args.output
                .as_deref()
                .context("Specify a macOS .app output")?,
        )?;
        ensure!(
            matches!(
                project::suffix(&path),
                "app" | "zip" | "a" | "dylib" | "framework" | "bundle"
            ) && !path.try_exists()?,
            "Select a new macOS product destination"
        );
        ensure!(args.device_sdk_path().is_some(), "Specify --sdk MacOSX.sdk");
        let stage = if project::suffix(&path) == "zip" {
            tempfile::tempdir()?
        } else {
            tempfile::tempdir_in(path.parent().context("Missing output folder")?)?
        };
        let requests = args.architecture_requests();
        let mut slices = Vec::new();
        let mut plans = Vec::new();
        for request in &requests {
            let plan = build_plan(request)?;
            let standalone = plan.app.standalone_extension();
            ensure!(
                standalone.map_or(matches!(project::suffix(&path), "app" | "zip"), |ext| {
                    project::suffix(&path) == ext
                }),
                "The selected target requires a .{} output",
                standalone.unwrap_or("app or .zip")
            );
            if standalone.is_some() {
                ensure!(
                    args.mac_signing == super::MacSigningMode::Unsigned,
                    "Standalone macOS library and resource targets require unsigned output"
                );
                ensure!(
                    !plan.swift_package,
                    "Standalone library targets require an Xcode project"
                );
                if plan.app.dynamic_framework {
                    ensure!(
                        path.file_stem().and_then(|name| name.to_str()) == Some(&plan.app.product),
                        "The framework output name must match {}",
                        plan.app.product
                    );
                }
            }
            let app = stage.path().join(format!(
                "{}.{}",
                request.destination()?.0.arch(),
                standalone.unwrap_or("app")
            ));
            build_product(&plan, &app, request)?;
            let mut embedded = plan.embedded().collect::<Vec<_>>();
            embedded.sort_by_key(|target| {
                std::cmp::Reverse(
                    target
                        .bundle_subpath()
                        .map(|path| path.components().count())
                        .unwrap_or_default(),
                )
            });
            for ext in embedded {
                let path = ext
                    .bundle_subpath()
                    .context("Embedded target location missing")?;
                desktop_layout(&app.join(&path), ext, &plan.helper_folders(Some(&path)))?;
            }
            if standalone.is_none() {
                desktop_layout(&app, &plan.app, &plan.helper_folders(None))?;
            }
            if !plan.app.static_library {
                super::macos::validate_bundle_code(&app, plan.app.destination, &plan.app.minimum)?;
            }
            plans.push(plan);
            slices.push(app);
        }
        if slices.len() > 1 {
            ensure!(
                plans[0].app.entitlements == plans[1].app.entitlements
                    && plans[0]
                        .embedded()
                        .map(|t| (t.bundle_subpath(), &t.entitlements))
                        .eq(plans[1]
                            .embedded()
                            .map(|t| (t.bundle_subpath(), &t.entitlements))),
                "Universal build requires identical entitlements across architectures"
            );
            if plans[0].app.static_library {
                let name = format!("lib{}.a", plans[0].app.product);
                let archive = stage.path().join(&name);
                if std::env::var_os("XAPP_LIPO").is_some() {
                    let mut lipo =
                        std::process::Command::new(super::tools::llvm("XAPP_LIPO", "llvm-lipo")?);
                    if fs::metadata(slices[0].join(&name))?
                        .len()
                        .saturating_add(fs::metadata(slices[1].join(&name))?.len())
                        .saturating_add(32768)
                        > u64::from(u32::MAX)
                    {
                        lipo.arg("-fat64");
                    }
                    super::run(
                        lipo.arg("-create")
                            .arg(slices[0].join(&name))
                            .arg(slices[1].join(&name))
                            .arg("-output")
                            .arg(&archive),
                        "Assemble universal macOS static archive",
                    )?;
                } else {
                    let arm = fs::read(slices[0].join(&name))?;
                    let intel = fs::read(slices[1].join(&name))?;
                    apple_codesign::create_universal_macho(
                        &mut fs::File::create(&archive)?,
                        [arm.as_slice(), intel.as_slice()].into_iter(),
                    )?;
                }
                for plan in &plans {
                    super::verify_archive(&archive, plan.app.destination)?;
                }
                fs::rename(archive, slices[0].join(format!("Universal-{name}")))?;
                let module = format!(
                    "{}.swiftmodule",
                    plans[0].app.settings["PRODUCT_MODULE_NAME"]
                );
                let arm_modules = slices[0].join(&module);
                let intel_modules = slices[1].join(&module);
                ensure!(
                    arm_modules.is_dir() == intel_modules.is_dir(),
                    "Missing architecture-specific Swift module for {module}"
                );
                if arm_modules.is_dir() {
                    super::macos::merge_universal(&arm_modules, &intel_modules)?;
                }
            } else {
                super::macos::merge_universal(&slices[0], &slices[1])?;
            }
        }
        if args.mac_signing != super::MacSigningMode::Unsigned {
            sign_desktop(args, &plans[0], stage.path(), &slices[0])?;
        }
        if !report.is_null() {
            let sdk_version = args
                .sdk
                .as_deref()
                .map(super::sdk::metadata)
                .transpose()?
                .map(|metadata| metadata["Version"].clone());
            *report = serde_json::json!({
                "platform":"macosx", "architectures":plans.iter().map(|plan| plan.app.destination.arch()).collect::<Vec<_>>(),
                "deploymentTarget":plans[0].app.minimum, "sdk":args.device_sdk_path(),
                "sdkVersion":sdk_version,
                "signing":args.mac_signing, "signed":args.mac_signing != super::MacSigningMode::Unsigned,
                "architecturePlans":plans,
            });
        }
        if project::suffix(&path) == "zip" {
            let name = path
                .file_stem()
                .and_then(|name| name.to_str())
                .context("Invalid macOS archive name")?;
            file_name(name)?;
            let folder = stage.path().join("archive");
            fs::create_dir(&folder)?;
            let app = folder.join(format!("{name}.app"));
            fs::rename(&slices[0], &app)?;
            crate::archive_macos_app(&app, &path)?;
            return Ok(Product { kind: "zip", path });
        }
        if let Some(ext) = plans[0].app.standalone_extension() {
            let source = if plans[0].app.static_library {
                let name = format!("lib{}.a", plans[0].app.product);
                slices[0].join(if slices.len() > 1 {
                    format!("Universal-{name}")
                } else {
                    name
                })
            } else if plans[0].app.dynamic_library {
                slices[0].join(plans[0].app.executable_name())
            } else {
                slices[0].clone()
            };
            let module = format!(
                "{}.swiftmodule",
                plans[0].app.settings["PRODUCT_MODULE_NAME"]
            );
            let modules = slices[0].join(&module);
            if matches!(ext, "a" | "dylib") && modules.is_dir() {
                let destination = path
                    .parent()
                    .context("Missing output folder")?
                    .join(&module);
                ensure!(
                    !destination.try_exists()?,
                    "Select an output directory without existing Swift modules: {}",
                    destination.display()
                );
                let source = tempfile::TempPath::try_from_path(source)?;
                tempfile::TempPath::try_from_path(modules)?.persist_noclobber(&destination)?;
                if let Err(error) = source.persist_noclobber(&path) {
                    fs::remove_dir_all(&destination)
                        .context("Remove incomplete Swift module publication")?;
                    return Err(error.into());
                }
                if !report.is_null() {
                    report["swiftModuleDirectory"] = serde_json::json!(destination);
                }
            } else {
                tempfile::TempPath::try_from_path(source)?.persist_noclobber(&path)?;
            }
            return Ok(Product { kind: ext, path });
        }
        tempfile::TempPath::try_from_path(slices.remove(0))?.persist_noclobber(&path)?;
        return Ok(Product { kind: "app", path });
    }
    let plan = build_plan(args)?;
    ipa::publish(
        &plan.root,
        args.output.as_deref(),
        true,
        plan.app.destination,
        |app| build_product(&plan, app, args),
    )
}

fn build_plan(args: &BuildArgs) -> Result<Plan> {
    let plan = if swiftpm::matches(&args.project) {
        swiftpm::plan(args, true)?
    } else {
        open(args)?
    };
    ensure!(
        plan.blockers.is_empty(),
        crate::tr!("Build non supportata:\n{}", plan.blockers.join("\n"))
    );
    Ok(plan)
}

fn build_product(plan: &Plan, app: &Path, args: &BuildArgs) -> Result<()> {
    if plan.swift_package {
        swiftpm::build(plan, app, args)
    } else {
        compiler::build(plan, app, args)
    }
}

fn sign_desktop(args: &BuildArgs, plan: &Plan, stage: &Path, app: &Path) -> Result<()> {
    let identity = args
        .mac_identity
        .as_ref()
        .map(|path| -> Result<_> {
            let password = std::env::var("XAPP_MAC_P12_PASSWORD").unwrap_or_default();
            Ok(crate::CertificateIdentity::from_pkcs12(
                &fs::read(path)?,
                &password,
            )?)
        })
        .transpose()?;
    let generated = stage.join("entitlements.plist");
    let entitlements = if let Some(path) = &args.mac_entitlements {
        path.as_path()
    } else {
        plist::to_file_xml(&generated, &plan.app.entitlements)?;
        &generated
    };
    let nested_entitlements = plan
        .embedded()
        .map(|target| {
            Ok((
                PathBuf::from("Contents")
                    .join(
                        target
                            .desktop_bundle_subpath()
                            .context("Embedded target location missing")?,
                    )
                    .join("Contents/MacOS")
                    .join(&target.product),
                target.entitlements.clone(),
            ))
        })
        .collect::<Result<_>>()?;
    crate::sign_macos_app(
        app,
        &crate::MacSigningOptions {
            identity: identity.as_ref(),
            entitlements: Some(entitlements),
            provisioning_profile: args.mac_provision.as_deref(),
            hardened_runtime: args.mac_hardened_runtime,
            secure_timestamp: args.mac_timestamp,
            nested_entitlements,
        },
    )
}

fn desktop_layout(dir: &Path, target: &Target, helper_folders: &[&str]) -> Result<()> {
    let binary = dir.join(&target.product);
    if !target.resource_bundle {
        super::macos::verify(&binary, target.destination.cpu(), &target.minimum)?;
    }
    let entries = fs::read_dir(dir)?.collect::<std::io::Result<Vec<_>>>()?;
    let contents = dir.join("Contents");
    fs::create_dir(&contents)?;
    if !target.resource_bundle {
        fs::create_dir(contents.join("MacOS"))?;
    }
    let resources = contents.join("Resources");
    if target.resource_bundle {
        fs::create_dir(&resources)?;
    }
    for entry in entries {
        let name = entry.file_name();
        let base = if !target.resource_bundle && entry.path() == binary {
            contents.join("MacOS")
        } else if name == "Info.plist"
            || (!target.resource_bundle
                && (matches!(
                    name.to_str(),
                    Some("Frameworks" | "PlugIns" | "SharedSupport" | "XPCServices")
                ) || name
                    .to_str()
                    .is_some_and(|name| helper_folders.contains(&name))))
        {
            contents.clone()
        } else {
            fs::create_dir_all(&resources)?;
            resources.clone()
        };
        fs::rename(entry.path(), base.join(name))?;
    }
    #[cfg(unix)]
    if !target.resource_bundle {
        use std::os::unix::fs::PermissionsExt;
        let executable = contents.join("MacOS").join(&target.product);
        let mut permissions = fs::metadata(&executable)?.permissions();
        permissions.set_mode(permissions.mode() | 0o111);
        fs::set_permissions(executable, permissions)?;
    }
    Ok(())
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
