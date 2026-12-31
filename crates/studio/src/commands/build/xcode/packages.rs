//! Resolve only the Xcode products used by one device build. Planning never runs SwiftPM.
use super::{
    super::{run, swift_command, verify_archive},
    *,
};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub(super) struct Dependency {
    pub identity: String,
    pub product: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub plugin: bool,
    source: Source,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub traits: Option<BTreeSet<String>>,
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
enum Source {
    Local(PathBuf),
    Remote {
        url: String,
        requirement: Requirement,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
enum Requirement {
    Revision(String),
    Branch(String),
    Exact(String),
    Major(String),
    Minor(String),
    Range(String, String),
}

pub(super) fn identity(root: &Path, package: &Dictionary) -> Result<String> {
    let location = match scalar(package, "isa")?.as_str() {
        "XCLocalSwiftPackageReference" => scalar(package, "relativePath")?,
        "XCRemoteSwiftPackageReference" => scalar(package, "repositoryURL")?,
        _ => bail!(crate::tr!("Riferimento SwiftPM non valido")),
    };
    if location == "." && scalar(package, "isa")? == "XCLocalSwiftPackageReference" {
        return Ok(root
            .file_name()
            .and_then(|s| s.to_str())
            .context("Missing local package name")?
            .to_ascii_lowercase());
    }
    let last = location
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let name = last.strip_suffix(".git").unwrap_or(&last);
    file_name(name)?;
    Ok(name.into())
}

impl Requirement {
    // OpenStep uses a discriminator, JSON Xcode 27 uses one keyed constraint.
    fn read(d: &Dictionary) -> Result<Self> {
        if let Some(kind) = d.get("kind").and_then(Value::as_string) {
            return Ok(match kind {
                "revision" => Self::Revision(scalar(d, "revision")?),
                "branch" => Self::Branch(scalar(d, "branch")?),
                "exactVersion" => Self::Exact(scalar(d, "version")?),
                "upToNextMajorVersion" => Self::Major(scalar(d, "minimumVersion")?),
                "upToNextMinorVersion" => Self::Minor(scalar(d, "minimumVersion")?),
                "versionRange" => {
                    Self::Range(scalar(d, "minimumVersion")?, scalar(d, "maximumVersion")?)
                }
                _ => bail!(crate::tr!("Requisito SwiftPM sconosciuto: {kind}",)),
            });
        }
        if d.len() == 2 && d.contains_key("version-range-min") {
            return Ok(Self::Range(
                scalar(d, "version-range-min")?,
                scalar(d, "version-range-max")?,
            ));
        }
        ensure!(
            d.len() == 1,
            crate::tr!("Requisito di versione SwiftPM ambiguo")
        );
        let (key, value) = d.iter().next().context(crate::tr!("Versione mancante"))?;
        let v = value
            .as_string()
            .context(crate::tr!("Valore SwiftPM non valido"))?
            .to_owned();
        Ok(match key.as_str() {
            "revision" => Self::Revision(v),
            "branch" => Self::Branch(v),
            "version" => Self::Exact(v),
            "up-to-next-major-version" => Self::Major(v),
            "up-to-next-minor-version" => Self::Minor(v),
            "version-range" => {
                let (min, max) = v
                    .split_once("..<")
                    .context(crate::tr!("Intervallo di versioni SwiftPM non valido"))?;
                Self::Range(min.into(), max.into())
            }
            _ => bail!(crate::tr!("Vincolo SwiftPM sconosciuto: {key}",)),
        })
    }

    fn swift(&self) -> String {
        match self {
            Self::Revision(v) => format!("revision: {}", literal(v)),
            Self::Branch(v) => format!("branch: {}", literal(v)),
            Self::Exact(v) => format!("exact: {}", literal(v)),
            Self::Major(v) => format!("from: {}", literal(v)),
            Self::Minor(v) => format!(".upToNextMinor(from: {})", literal(v)),
            Self::Range(min, max) => format!("{}..<{}", literal(min), literal(max)),
        }
    }
}

impl Dependency {
    pub fn read(root: &Path, package: &Dictionary, product: String, plugin: bool) -> Result<Self> {
        file_name(&product)?;
        let identity = identity(root, package)?;
        let traits = package
            .get("traits")
            .map(|_| {
                array(package, "traits")
                    .map(|values| values.into_iter().map(str::to_owned).collect())
            })
            .transpose()?;
        let source = if scalar(package, "isa")? == "XCLocalSwiftPackageReference" {
            let path = scalar(package, "relativePath")?;
            let dir = local(
                root,
                Path::new(path.strip_prefix("<PROJECT>/").unwrap_or(&path)),
            )?;
            ensure!(
                local(&dir, Path::new("Package.swift"))?.is_file(),
                crate::tr!("Manifesto SwiftPM assente in {}", dir.display())
            );
            Source::Local(if path == "." { root.to_owned() } else { dir })
        } else {
            let url = scalar(package, "repositoryURL")?;
            ensure!(
                url.strip_prefix("https://")
                    .and_then(|s| s.split_once('/'))
                    .is_some_and(|(host, path)| !host.is_empty() && !path.is_empty())
                    && !url.contains(['@', '?', '#', '\\', '"'])
                    && !url.contains(char::is_whitespace),
                crate::tr!("Per SwiftPM usa URL HTTPS privi di credenziali")
            );
            let requirement = Requirement::read(
                package
                    .get("requirement")
                    .and_then(Value::as_dictionary)
                    .context(crate::tr!(
                        "Specifica il vincolo di versione del pacchetto SwiftPM"
                    ))?,
            )?;
            Source::Remote { url, requirement }
        };
        Ok(Self {
            identity,
            product,
            plugin,
            source,
            traits,
        })
    }
}

/// Encode Swift string literals without enabling interpolation in generated manifests.
fn literal(text: &str) -> String {
    let mut value = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => value.push_str("\\\""),
            '\\' => value.push_str("\\\\"),
            c if c.is_control() => value.push_str(&format!("\\u{{{:x}}}", c as u32)),
            _ => value.push(c),
        }
    }
    value.push('"');
    value
}

/// A single product lets SwiftPM resolve shared transitive modules before the Xcode link.
fn manifest(deps: &BTreeSet<Dependency>, target: &Target, products_dir: &Path) -> Result<String> {
    let mut packages = BTreeMap::new();
    let mut products = vec![];
    let mut plugins = vec![];
    for dep in deps {
        let mut declaration = match &dep.source {
            Source::Local(path) => format!(
                ".package(path: {})",
                literal(
                    &path
                        .to_str()
                        .context(crate::tr!("Percorso non Unicode"))?
                        .replace('\\', "/")
                )
            ),
            Source::Remote { url, requirement } => {
                format!(".package(url: {}, {})", literal(url), requirement.swift())
            }
        };
        if let Some(traits) = &dep.traits {
            declaration.pop();
            let names = traits
                .iter()
                .map(|t| literal(t))
                .collect::<Vec<_>>()
                .join(", ");
            declaration.push_str(&format!(", traits: [{names}])"));
        }
        if let Some(previous) = packages.insert(&dep.identity, declaration.clone()) {
            ensure!(
                previous == declaration,
                crate::tr!("Origini SwiftPM in conflitto per {}", dep.identity)
            );
        }
        let args = format!(
            "name: {}, package: {}",
            literal(&dep.product),
            literal(&dep.identity)
        );
        if dep.plugin {
            plugins.push(format!(".plugin({args})"));
        } else {
            products.push(format!(".product({args})"));
        }
    }
    let imports = products.join(",\n");
    let mut targets = vec![format!(
        r#".target(name: "XAppBridge", dependencies: [{imports}], publicHeadersPath: ".")"#
    )];
    let mut names = vec![literal("XAppBridge")];
    if !plugins.is_empty() {
        let module = literal(&target.settings["PRODUCT_MODULE_NAME"]);
        let mut flags = target
            .flags
            .get("OTHER_SWIFT_FLAGS")
            .cloned()
            .unwrap_or_default();
        for condition in
            project::resolve(&target.settings, "SWIFT_ACTIVE_COMPILATION_CONDITIONS", "")?
                .split_whitespace()
        {
            flags.push(format!("-D{condition}"));
        }
        // SwiftPM compiles the consumer in isolation. Keep the resolved
        // Xcode import paths absolute, including the built sibling modules.
        for (option, path) in std::iter::once(("-I", products_dir))
            .chain(target.include_dirs.iter().map(|p| ("-I", p.as_path())))
            .chain(target.framework_dirs.iter().map(|p| ("-F", p.as_path())))
        {
            flags.push(option.into());
            flags.push(path.to_str().context("Non-UTF8 import path")?.to_owned());
        }
        if let Some(header) = target.headers.get("SWIFT_OBJC_BRIDGING_HEADER") {
            flags.push("-import-objc-header".into());
            flags.push(
                header
                    .to_str()
                    .context("Non-UTF8 bridging header")?
                    .to_owned(),
            );
        }
        let version = target
            .settings
            .get("SWIFT_VERSION")
            .map(|v| v.trim_end_matches(".0"))
            .unwrap_or("5");
        ensure!(
            matches!(version, "4" | "4.2" | "5" | "6"),
            crate::tr!("SWIFT_VERSION non supportata: {version}",)
        );
        let flags = flags
            .iter()
            .map(|arg| literal(arg))
            .collect::<Vec<_>>()
            .join(", ");
        let plugins = plugins.join(", ");
        targets.push(format!(r#".target(name: {module}, dependencies: [{imports}], path: "PluginSources", swiftSettings: [.swiftLanguageMode(.version("{version}")), .unsafeFlags([{flags}])], plugins: [{plugins}])"#));
        names.push(module);
    }
    Ok(format!(
        r#"// swift-tools-version: 6.1
import PackageDescription
let package = Package(
    name: "XAppDependencyGraph", platforms: [.{}({})],
    products: [.library(name: "XAppDependencies", type: .static, targets: [{}])],
    dependencies: [{}],
    targets: [{}]
)
"#,
        if target.destination.mac() {
            "macOS"
        } else {
            "iOS"
        },
        literal(&target.minimum),
        names.join(", "),
        packages.into_values().collect::<Vec<_>>().join(",\n"),
        targets.join(",\n")
    ))
}

pub(super) struct Artifacts {
    pub archive: PathBuf,
    modules: Option<PathBuf>,
    headers: Vec<PathBuf>,
    maps: Vec<PathBuf>,
    bundles: Vec<PathBuf>,
    pub dynamic: Vec<PathBuf>,
    pub libraries: Vec<PathBuf>,
    framework_dir: Option<PathBuf>,
}

impl Artifacts {
    pub fn imports(&self, cmd: &mut Command, swift: bool) {
        if swift && let Some(dir) = &self.modules {
            cmd.arg("-I").arg(dir);
        }
        if let Some(dir) = &self.framework_dir {
            cmd.arg("-F").arg(dir);
        }
        for path in &self.headers {
            cmd.arg("-I").arg(path);
        }
        for map in &self.maps {
            if swift {
                cmd.arg("-Xcc");
            }
            cmd.arg(format!("-fmodule-map-file={}", map.display()));
        }
    }

    /// The bridge's Clang job contains the actual public include paths, even for custom layouts.
    fn discover(work: &Path, bin: &Path, config: &str, destination: Destination) -> Result<Self> {
        let archive = local(bin, Path::new("libXAppDependencies.a"))?;
        verify_archive(&archive, destination)?;
        let modules = bin.join("Modules");
        let mut result = Self {
            archive,
            modules: modules.is_dir().then_some(modules),
            headers: vec![],
            maps: vec![],
            bundles: vec![],
            dynamic: vec![],
            libraries: vec![],
            framework_dir: None,
        };
        let yaml = fs::read(work.join(format!(".build/{config}.yaml")))?;
        let graph: serde_yaml_ng::Value = serde_yaml_ng::from_slice(&yaml)?;
        let job = graph["commands"]
            .as_mapping()
            .context(crate::tr!("Piano di compilazione SwiftPM assente"))?
            .values()
            .find(|job| {
                job["tool"].as_str() == Some("clang")
                    && job["args"].as_sequence().is_some_and(|args| {
                        args.iter()
                            .any(|arg| arg.as_str() == Some("-fmodule-name=XAppBridge"))
                    })
            })
            .context(crate::tr!("Istruzioni di importazione SwiftPM mancanti"))?;
        let mut args = job["args"]
            .as_sequence()
            .context(crate::tr!("Argomenti SwiftPM mancanti"))?
            .iter()
            .filter_map(|s| s.as_str());
        while let Some(arg) = args.next() {
            if arg == "-I" {
                let path = PathBuf::from(
                    args.next()
                        .context(crate::tr!("Percorso header SwiftPM assente"))?,
                );
                if !path.starts_with(work.join("Sources")) {
                    result.headers.push(path);
                }
            } else if let Some(path) = arg.strip_prefix("-fmodule-map-file=") {
                result.maps.push(path.into());
            }
        }
        Ok(result)
    }
}

/// The cache exists for one plan, configuration and SDK. Extension-safe builds
/// cannot share objects with normal application builds.
pub(super) struct Cache<'a> {
    plan: &'a Plan,
    sdk: Option<&'a super::super::sdk::DeviceSdk>,
    builds: BTreeMap<(String, bool, BTreeSet<Dependency>, Option<String>), Artifacts>,
}

impl<'a> Cache<'a> {
    pub fn new(plan: &'a Plan, sdk: Option<&'a super::super::sdk::DeviceSdk>) -> Self {
        Self {
            plan,
            sdk,
            builds: BTreeMap::new(),
        }
    }

    pub fn prepare(
        &mut self,
        target: &Target,
        deps: &[&Target],
        products: &Path,
        dir: &Path,
        symbols: Option<&Path>,
    ) -> Result<Option<&Artifacts>> {
        let selected: BTreeSet<_> = target
            .packages
            .iter()
            .chain(
                deps.iter()
                    .filter(|lib| lib.static_library)
                    .flat_map(|lib| &lib.packages)
                    .filter(|dep| !dep.plugin),
            )
            .cloned()
            .collect();
        if selected.is_empty() {
            return Ok(None);
        }
        // A plugin compiles its consuming module and must never reuse another target's output.
        let key = (
            target.minimum.clone(),
            target.extension,
            selected,
            target.has_plugins().then(|| target.name.clone()),
        );
        let index = self.builds.len();
        let artifacts = match self.builds.entry(key) {
            std::collections::btree_map::Entry::Occupied(slot) => slot.into_mut(),
            std::collections::btree_map::Entry::Vacant(slot) => {
                let root = products.join(format!("SwiftPM-{index}"));
                let output = build(self.plan, target, &slot.key().2, self.sdk, &root, symbols)?;
                slot.insert(output)
            }
        };
        if !target.static_library {
            for path in &artifacts.dynamic {
                compiler::embed(path, dir, target.destination, Some(&target.minimum))?;
            }
            for bundle in &artifacts.bundles {
                let name = bundle
                    .file_name()
                    .context(crate::tr!("Nome bundle SwiftPM non valido"))?;
                compiler::copy_bundle(bundle, bundle, &dir.join(name), false)?;
            }
        }
        Ok(Some(artifacts))
    }
}

/// The native backend supports a Darwin triple and LLVM's archiver via LIBTOOL.
fn build(
    plan: &Plan,
    target: &Target,
    selected: &BTreeSet<Dependency>,
    sdk: Option<&super::super::sdk::DeviceSdk>,
    root: &Path,
    symbols: Option<&Path>,
) -> Result<Artifacts> {
    let config = if plan.configuration == "Debug" {
        "debug"
    } else {
        "release"
    };
    fs::create_dir_all(root.join("Sources/XAppBridge"))?;
    fs::write(
        root.join("Sources/XAppBridge/bridge.c"),
        "/* Dependency aggregation unit. */\n",
    )?;
    if target.has_plugins() {
        let source_root = Path::new(&target.settings["SRCROOT"]).canonicalize()?;
        let sources = root.join("PluginSources");
        for file in target
            .sources
            .iter()
            .filter(|p| project::suffix(p) == "swift")
        {
            let path = file.canonicalize()?;
            let relative = path
                .strip_prefix(&source_root)
                .context(crate::tr!("Sorgente plugin esterno al progetto"))?;
            let dest = sources.join(relative);
            fs::create_dir_all(
                dest.parent()
                    .context(crate::tr!("Cartella sorgente plugin assente"))?,
            )?;
            ensure!(
                !dest.try_exists()?,
                crate::tr!("Sorgente plugin duplicato: {}", file.display())
            );
            fs::copy(file, dest)?;
        }
        if let Some(file) = symbols {
            let dest = sources.join("GeneratedAssetSymbols.swift");
            ensure!(
                !dest.try_exists()?,
                crate::tr!("GeneratedAssetSymbols.swift duplicato")
            );
            fs::copy(file, dest)?;
        }
    }
    fs::write(
        root.join("Package.swift"),
        manifest(
            selected,
            target,
            root.parent().context("Missing build products directory")?,
        )?,
    )?;
    let mut cmd = swift_command(true)?;

    cmd.current_dir(root)
        .env("LIBTOOL", compiler::archiver()?)
        .args([
            "build",
            "--build-system",
            "native",
            "--disable-index-store",
            "--configuration",
            config,
            "--product",
            "XAppDependencies",
            "--triple",
        ])
        .arg(target.destination.triple(&target.minimum));
    swift_plugins(&mut cmd, true)?;
    if let Some(lock) = &plan.package_lock {
        fs::copy(lock, root.join("Package.resolved"))?;
        cmd.arg("--only-use-versions-from-resolved-file");
    }
    if let Some(sdk) = sdk {
        cmd.arg("--sdk").arg(&sdk.root);
        sdk.swift_link(&mut cmd, &target.minimum, true, target.destination)?;
        super::super::sdk::configure(&mut cmd, &sdk.root, true);
    } else {
        cmd.args(["-Xcc", "-nostdlibinc"]);
    }
    if target.extension {
        cmd.args([
            "-Xswiftc",
            "-application-extension",
            "-Xcc",
            "-fapplication-extension",
        ]);
    }
    run(
        &mut cmd,
        &if target.destination.mac() {
            crate::tr!(
                "SwiftPM / {}. Usa --sdk MacOSX.sdk e strumenti compatibili con macOS",
                target.name
            )
        } else {
            crate::tr!(
                "SwiftPM / {}. Per codice Swift o framework Apple serve --sdk iPhoneOS.sdk",
                target.name
            )
        },
    )?;
    let output = run(
        cmd.arg("--show-bin-path"),
        crate::tr!("Ricerca dei moduli SwiftPM"),
    )?;
    let bin = local(root, Path::new(output.trim()))?;
    let mut artifacts = Artifacts::discover(root, &bin, config, target.destination)?;
    if target.has_plugins() && (target.static_library || target.dynamic()) {
        let module = &target.settings["PRODUCT_MODULE_NAME"];
        file_name(module)?;
        let name = format!("{module}.swiftmodule");
        let from = local(
            artifacts
                .modules
                .as_deref()
                .context("Missing SwiftPM modules")?,
            Path::new(&name),
        )?;
        let to = root
            .parent()
            .context("Missing build products directory")?
            .join(name);
        ensure!(!to.try_exists()?, "Duplicate Swift module {module}");
        fs::copy(from, to)?;
    }
    for item in fs::read_dir(&bin)? {
        let item = item?;
        let path = item.path();
        match project::suffix(&path) {
            "bundle" => artifacts.bundles.push(local(&bin, &path)?),
            "framework" | "dylib" => {
                let path = local(&bin, &path)?;
                let (binary, dynamic) = library(&path, target.destination)?;
                if project::suffix(&path) == "framework" {
                    artifacts.framework_dir = Some(bin.clone());
                }
                artifacts.libraries.push(binary);
                if dynamic {
                    artifacts.dynamic.push(path);
                }
            }
            "resources" => bail!(crate::tr!(
                "Prodotto SwiftPM non statico o risorsa non supportata: {}",
                path.display()
            )),
            _ => {}
        }
    }
    Ok(artifacts)
}

/// Inspect the product SwiftPM staged for this destination. Link static
/// frameworks directly and copy only dynamic device libraries into Payload.
pub(super) fn library(path: &Path, destination: Destination) -> Result<(PathBuf, bool)> {
    let binary = if project::suffix(path) == "framework" {
        let name = path
            .file_stem()
            .and_then(|n| n.to_str())
            .context(crate::tr!("Nome del framework SwiftPM mancante"))?;
        let binary = local(path, Path::new(name))?;
        let data = fs::read(&binary)?;
        if destination.select_slice(&data)?.starts_with(b"!<arch>\n") {
            super::super::verify_archive_bytes(&data, destination)?;
            return Ok((binary, false));
        }
        let info_path = if destination.mac() && !path.join("Info.plist").is_file() {
            "Resources/Info.plist"
        } else {
            "Info.plist"
        };
        let info = Value::from_file(local(path, Path::new(info_path))?)?;
        ensure!(
            info.as_dictionary()
                .and_then(|d| d.get("CFBundleExecutable"))
                .and_then(Value::as_string)
                == Some(name),
            crate::tr!(
                "CFBundleExecutable non valido nel framework SwiftPM {}",
                path.display()
            )
        );
        binary
    } else {
        path.to_owned()
    };
    project::framework::validate(&binary, destination)?;
    Ok((binary, true))
}
