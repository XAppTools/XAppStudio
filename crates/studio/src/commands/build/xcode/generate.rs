//! Generate PBX objects from the same package and product metadata used by builds.
use super::*;
use serde_json::{Value as Json, json};

pub(super) fn package(args: &BuildArgs, export: bool) -> Result<Plan> {
    let mut plan = swiftpm::plan(args, true)?;
    if !plan.swift_package {
        return Ok(plan);
    }
    let raw = super::super::run(
        super::super::swift_command(true)?
            .current_dir(&plan.root)
            .args(["package", "describe", "--type", "json"]),
        "SwiftPM package description",
    )?;
    let description: Json = serde_json::from_str(&raw)?;
    let products = description["products"]
        .as_array()
        .context("Missing products")?;
    let targets = description["targets"]
        .as_array()
        .context("Missing targets")?;
    for t in std::iter::once(&mut plan.app).chain(&mut plan.extensions) {
        let members = products
            .iter()
            .find(|p| p["name"] == t.product)
            .and_then(|p| p["targets"].as_array())
            .context("Product targets unavailable")?;
        ensure!(!members.is_empty(), "Product has no modules");
        let module = targets
            .iter()
            .find(|m| m["name"] == members[0])
            .context("Missing module")?;
        // Keep the original package as the compilation unit when its graph owns
        // dependencies, generated sources or a SwiftPM resource bundle.
        if export
            && (members.len() > 1
                || targets.iter().any(|m| m["type"] == "plugin")
                || [
                    "target_dependencies",
                    "product_dependencies",
                    "plugin_usages",
                    "resources",
                ]
                .iter()
                .any(|key| module[*key].as_array().is_some_and(|a| !a.is_empty()))
                || description["dependencies"]
                    .as_array()
                    .is_some_and(|a| !a.is_empty()))
        {
            t.packages.insert(packages::Dependency::read(
                &plan.root,
                &Dictionary::from_iter([
                    (
                        "isa".to_string(),
                        Value::from("XCLocalSwiftPackageReference"),
                    ),
                    ("relativePath".to_string(), Value::from(".")),
                ]),
                t.product.clone(),
                false,
            )?);
            continue;
        }
        let source_root = local(
            &plan.root,
            Path::new(
                module["path"]
                    .as_str()
                    .context("Missing source directory")?,
            ),
        )?;
        for source in module["sources"]
            .as_array()
            .context("Missing source files")?
        {
            t.sources.insert(local(
                &source_root,
                Path::new(source.as_str().context("Invalid source")?),
            )?);
        }
        t.settings.insert(
            "PRODUCT_MODULE_NAME".into(),
            module["c99name"]
                .as_str()
                .context("Missing module name")?
                .into(),
        );
    }
    Ok(plan)
}
#[derive(Default)]
struct Objects(BTreeMap<String, Json>);
impl Objects {
    fn add(&mut self, object: Json) -> String {
        let id = format!("{:024X}", self.0.len() + 1);
        self.0.insert(id.clone(), object);
        id
    }
    fn configs(&mut self, settings: Json) -> String {
        let ids = ["Debug", "Release"].map(|name| {
            self.add(json!({"isa":"XCBuildConfiguration","name":name,"buildSettings":settings}))
        });
        self.add(json!({"isa":"XCConfigurationList","defaultConfigurationName":"Release","defaultConfigurationIsVisible":"0","buildConfigurations":ids}))
    }
}
pub(in super::super) fn write(project: PathBuf, output: PathBuf) -> Result<Json> {
    let output = std::path::absolute(output)?;
    ensure!(
        swiftpm::matches(&project)
            && output.extension().is_some_and(|s| s == "xcodeproj")
            && !output.try_exists()?,
        "Select an xtool package and a new .xcodeproj"
    );
    let plan = package(
        &BuildArgs {
            project,
            ..Default::default()
        },
        true,
    )?;
    ensure!(
        plan.swift_package,
        "Select a Swift package to generate an Xcode project"
    );
    ensure!(
        output
            .parent()
            .context("Missing project directory")?
            .canonicalize()?
            == plan.root.canonicalize()?,
        "Create the project beside xtool.yml"
    );
    let stage = tempfile::Builder::new()
        .suffix(".xcodeproj")
        .tempdir_in(&plan.root)?;
    let mut catalog = None;
    let mut objects = Objects::default();
    let mut references = vec![];
    if plan.targets().any(|t| !t.packages.is_empty()) {
        references
            .push(objects.add(json!({"isa":"XCLocalSwiftPackageReference","relativePath":"."})));
    }
    let mut targets = vec![];
    let mut children = vec![];
    let mut products = vec![];
    let mut embedded = vec![];
    let mut deps = vec![];
    for t in plan.extensions.iter().chain(std::iter::once(&plan.app)) {
        let name = &t.product;
        let mut phases = vec![];
        for (isa, paths) in [
            ("PBXSourcesBuildPhase", &t.sources),
            ("PBXResourcesBuildPhase", &t.resources),
        ] {
            let mut files = vec![];
            for path in paths {
                let relative = path
                    .strip_prefix(&plan.root)?
                    .to_str()
                    .context("Non-UTF8 file name")?
                    .replace('\\', "/");
                let reference = objects.add(
                    json!({"isa":"PBXFileReference","path":relative,"sourceTree":"SOURCE_ROOT"}),
                );
                children.push(reference.clone());
                files.push(objects.add(json!({"isa":"PBXBuildFile","fileRef":reference})));
            }
            if isa == "PBXResourcesBuildPhase"
                && let Some(icon) = &t.icon
            {
                let path = stage.path().join("Icons.xcassets");
                assets::icon_catalog(icon, &path, t.destination)?;
                let reference=objects.add(json!({"isa":"PBXFileReference","path":path.strip_prefix(&plan.root)?.to_string_lossy().replace('\\',"/"),"sourceTree":"SOURCE_ROOT","lastKnownFileType":"folder.assetcatalog"}));
                children.push(reference.clone());
                files.push(objects.add(json!({"isa":"PBXBuildFile","fileRef":reference})));
                catalog = Some(reference);
            }
            phases.push(objects.add(json!({"isa":isa,"files":files,"buildActionMask":"2147483647","runOnlyForDeploymentPostprocessing":"0"})));
        }
        let mut dependencies = vec![];
        for dep in &t.packages {
            let item=objects.add(json!({"isa":"XCSwiftPackageProductDependency","package":references[0],"productName":dep.product}));
            let file = objects.add(json!({"isa":"PBXBuildFile","productRef":item}));
            phases.push(objects.add(json!({"isa":"PBXFrameworksBuildPhase","files":[file],"buildActionMask":"2147483647","runOnlyForDeploymentPostprocessing":"0"})));
            dependencies.push(item);
        }
        if !t.extension && !embedded.is_empty() {
            phases.push(objects.add(json!({"isa":"PBXCopyFilesBuildPhase","name":"Embed App Extensions","dstSubfolderSpec":"13","dstPath":"","files":embedded,"buildActionMask":"2147483647","runOnlyForDeploymentPostprocessing":"0"})));
        }
        let (ty, suffix, filetype) = if t.extension {
            (EXT, "appex", "wrapper.app-extension")
        } else {
            (APP, "app", "wrapper.application")
        };
        let product=objects.add(json!({"isa":"PBXFileReference","explicitFileType":filetype,"sourceTree":"BUILT_PRODUCTS_DIR","path":format!("{name}.{suffix}")}));
        products.push(product.clone());
        let mut settings = json!({"PRODUCT_NAME":name,"SWIFT_VERSION":"5.0","SDKROOT":"iphoneos","IPHONEOS_DEPLOYMENT_TARGET":t.minimum,"PRODUCT_BUNDLE_IDENTIFIER":t.bundle_id});
        for key in [
            "ASSETCATALOG_COMPILER_APPICON_NAME",
            "PRODUCT_MODULE_NAME",
            "CODE_SIGN_ENTITLEMENTS",
            "INFOPLIST_FILE",
            "GENERATE_INFOPLIST_FILE",
            "TARGETED_DEVICE_FAMILY",
            "INFOPLIST_KEY_UILaunchScreen_Generation",
        ] {
            if let Some(value) = t.settings.get(key) {
                settings[key] = json!(value);
            }
        }
        let configs = objects.configs(settings);
        let id=objects.add(json!({"isa":"PBXNativeTarget","name":name,"productName":name,"productType":ty,"productReference":product,"buildPhases":phases,"packageProductDependencies":dependencies,"buildConfigurationList":configs,"dependencies":if t.extension{vec![]}else{deps.clone()}}));
        if t.extension {
            embedded.push(objects.add(json!({"isa":"PBXBuildFile","fileRef":product})));
            deps.push(objects.add(json!({"isa":"PBXTargetDependency","target":id})));
        }
        targets.push(id);
    }
    let group = objects.add(
        json!({"isa":"PBXGroup","children":products,"name":"Products","sourceTree":"<group>"}),
    );
    children.push(group.clone());
    let main = objects.add(json!({"isa":"PBXGroup","sourceTree":"<group>","children":children}));
    let configs = objects.configs(json!({}));
    let root=objects.add(json!({"isa":"PBXProject","packageReferences":references,"mainGroup":main,"productRefGroup":group,"targets":targets,"buildConfigurationList":configs,"developmentRegion":"en","knownRegions":["en","Base"],"projectDirPath":"","compatibilityVersion":"Xcode 14.0"}));
    let mut document = json!({"archiveVersion":"1","objectVersion":"56","classes":{},"rootObject":root,"objects":objects.0});
    let file = stage.path().join("project.pbxproj");
    plist::to_file_xml(&file, &document)?;
    let id = targets.last().context("Missing app target")?;
    let scheme_dir = stage.path().join("xcshareddata/xcschemes");
    fs::create_dir_all(&scheme_dir)?;
    let scheme = scheme_dir.join(format!("{}.xcscheme", plan.app.product));
    let write_scheme = |container: &Path| -> Result<()> {
        let container = quick_xml::escape::escape(
            container
                .file_name()
                .and_then(|n| n.to_str())
                .context("Invalid project name")?,
        );
        let name = quick_xml::escape::escape(plan.app.product.as_str());
        let reference = format!(
            r#"<BuildableReference BuildableIdentifier="primary" BlueprintIdentifier="{id}" BuildableName="{name}.app" BlueprintName="{name}" ReferencedContainer="container:{container}"/>"#
        );
        fs::write(
            &scheme,
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<Scheme version="1.7">
  <BuildAction parallelizeBuildables="YES" buildImplicitDependencies="YES">
    <BuildActionEntries>
      <BuildActionEntry buildForTesting="YES" buildForRunning="YES" buildForProfiling="YES" buildForArchiving="YES" buildForAnalyzing="YES">{reference}</BuildActionEntry>
    </BuildActionEntries>
  </BuildAction>
  <LaunchAction buildConfiguration="Debug"><BuildableProductRunnable runnableDebuggingMode="0">{reference}</BuildableProductRunnable></LaunchAction>
  <ProfileAction buildConfiguration="Release"><BuildableProductRunnable runnableDebuggingMode="0">{reference}</BuildableProductRunnable></ProfileAction>
  <AnalyzeAction buildConfiguration="Debug"/>
  <ArchiveAction buildConfiguration="Release" revealArchiveInOrganizer="YES"/>
</Scheme>
"#
            ),
        )?;
        Ok(())
    };
    write_scheme(stage.path())?;
    let check = open(&BuildArgs {
        project: stage.path().to_owned(),
        ..Default::default()
    })?;
    ensure!(
        check.app.bundle_id == plan.app.bundle_id
            && check.extensions.len() == plan.extensions.len()
            && check
                .targets()
                .zip(plan.targets())
                .all(|(a, b)| a.packages == b.packages),
        "Generated project does not match package"
    );
    if let Some(id) = catalog {
        document["objects"][id]["path"] = json!(format!(
            "{}/Icons.xcassets",
            output
                .file_name()
                .and_then(|n| n.to_str())
                .context("Non-UTF8 project name")?
        ));
        plist::to_file_xml(&file, &document)?;
    }
    write_scheme(&output)?;
    tempfile::TempPath::try_from_path(stage.path())?.persist_noclobber(&output)?;
    Ok(json!({"output":output}))
}
