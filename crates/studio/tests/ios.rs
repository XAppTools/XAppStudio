//! Offline project planning, device binary compilation, and per-bundle capability checks.
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};
use xapp_signer::commands::build::{BuildArgs, xcode};
const PBX: &str = include_str!("fixtures/project.pbxproj");

#[test]
fn deb_extraction_supports_the_bundled_framework_and_data_archives() {
    let dir = tempfile::tempdir().unwrap();
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../xsigner/src/ellekit.deb");
    let opts = decompress::ExtractOptsBuilder::default().build().unwrap();
    decompress::decompress(package.as_path(), dir.path(), &opts).unwrap();
    let data = dir.path().join("data.tar.xz");
    decompress::decompress(data.as_path(), dir.path(), &opts).unwrap();
    let framework = dir
        .path()
        .join("Library/Frameworks/CydiaSubstrate.framework");
    assert!(framework.join("CydiaSubstrate").is_file());
    assert!(framework.join("Info.plist").is_file());
    for member in ["data.tar", "data.tar.gz", "data.tar.bz2", "data.tar.lzma"] {
        assert!(decompress::can_decompress(member), "{member}");
    }
}

#[test]
fn unsigned_desktop_binaries() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    std::fs::create_dir_all(root.join("usr/lib")).unwrap();
    std::fs::write(
        root.join("SDKSettings.json"),
        r#"{"CanonicalName":"macosx14.0","Version":"14.0"}"#,
    )
    .unwrap();
    std::fs::write(root.join("usr/lib/libSystem.tbd"),"--- !tapi-tbd\ntbd-version: 4\ntargets: [ arm64-macos, x86_64-macos ]\ninstall-name: '/usr/lib/libSystem.B.dylib'\nexports:\n  - targets: [ arm64-macos, x86_64-macos ]\n    symbols: [ dyld_stub_binder ]\n...\n").unwrap();
    let src = root.join("main.c");
    std::fs::write(&src, "int main(void){return 0;}").unwrap();
    for arch in ["arm64", "x86_64"] {
        let dest = root.join(format!("{arch}.app"));
        let out = Command::new(env!("CARGO_BIN_EXE_xapp-signer"))
            .args(["tools", "macos"])
            .arg(&src)
            .arg(root)
            .arg(&dest)
            .args(["org.example.test", "--arch", arch])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(dest.join("Contents/MacOS").join(arch).is_file());
        assert!(dest.join("Contents/Info.plist").is_file());
    }
}

#[test]
fn generated_package_project() {
    let dir = tempfile::tempdir().unwrap();
    let cli = env!("CARGO_BIN_EXE_xapp-signer");
    let new = Command::new(cli)
        .current_dir(dir.path())
        .args([
            "new",
            "Daily",
            "--bundle-id",
            "org.example.daily",
            "--widget",
        ])
        .output()
        .unwrap();
    assert!(
        new.status.success(),
        "{}",
        String::from_utf8_lossy(&new.stderr)
    );
    let root = dir.path().join("Daily");
    let icon = root.join("AppIcon.png");
    image::RgbaImage::new(1024, 1024).save(&icon).unwrap();
    let manifest = root.join("xtool.yml");
    let mut yaml = fs::read_to_string(&manifest).unwrap();
    yaml.push_str("\niconPath: AppIcon.png\n");
    fs::write(manifest, yaml).unwrap();
    let out = Command::new(cli)
        .current_dir(&root)
        .args(["tools", "xcode", "xtool.yml", "Daily.xcodeproj"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let plan = build(&root.join("Daily.xcodeproj"), &["--plan"], true);
    assert!(
        root.join("Daily.xcodeproj/xcshareddata/xcschemes/Daily.xcscheme")
            .is_file()
    );
    assert_eq!(plan["project"]["configuration"], "Debug");
    assert!(
        root.join("Daily.xcodeproj/Icons.xcassets/AppIcon.appiconset/icon.png")
            .is_file()
    );
    assert_eq!(plan["project"]["app"]["bundle_id"], "org.example.daily");
    assert_eq!(plan["project"]["extensions"].as_array().unwrap().len(), 1);
    assert_eq!(
        plan["project"]["app"]["sources"].as_array().unwrap().len(),
        1
    );
}

#[test]
fn editor_serves_xcode_build_settings() {
    use std::{io::Write, process::Stdio};
    let root = fixture();
    let dir = root.path();
    let sdk = dir.join("iPhoneOS.sdk");
    fs::create_dir_all(sdk.join("usr/lib")).unwrap();
    fs::create_dir_all(sdk.join("System/Library/Frameworks/UIKit.framework")).unwrap();
    fs::write(sdk.join("usr/lib/libSystem.tbd"), "").unwrap();
    fs::write(
        sdk.join("SDKSettings.json"),
        r#"{"CanonicalName":"iphoneos27.0","Version":"27.0"}"#,
    )
    .unwrap();
    let cli = env!("CARGO_BIN_EXE_xapp-signer");
    let configure = Command::new(cli)
        .current_dir(dir)
        .args(["tools", "editor", "Sample.xcodeproj", "iPhoneOS.sdk", cli])
        .output()
        .unwrap();
    assert!(
        configure.status.success(),
        "{}",
        String::from_utf8_lossy(&configure.stderr)
    );
    let descriptor: Value =
        serde_json::from_slice(&fs::read(dir.join(".bsp/xapp.json")).unwrap()).unwrap();
    let argv = descriptor["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|arg| arg.as_str().unwrap())
        .collect::<Vec<_>>();
    let mut child = Command::new(argv[0])
        .args(&argv[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let source = url::Url::from_file_path(dir.join("App Code/main.m")).unwrap();
    let key = json!({"uri":"xapp:///Example"});
    for (i, (method, params)) in [
        ("build/initialize", json!({})),
        ("build/initialized", json!({})),
        ("workspace/buildTargets", json!({})),
        ("buildTarget/sources", json!({"targets":[key]})),
        (
            "sourcekit/textDocument/sourceKitOptions",
            json!({"target":key,"textDocument":{"uri":source.as_str()},"language":"objective-c"}),
        ),
        ("build/shutdown", json!({})),
        ("build/exit", json!({})),
    ]
    .into_iter()
    .enumerate()
    {
        let mut req = json!({"jsonrpc":"2.0","method":method,"params":params});
        if i != 1 && i != 6 {
            req["id"] = json!(i);
        }
        let body = req.to_string();
        write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    }
    drop(stdin);
    let response = child.wait_with_output().unwrap();
    assert!(response.status.success());
    let stream = String::from_utf8(response.stdout).unwrap();
    let replies = stream
        .split("Content-Length: ")
        .skip(1)
        .map(|frame| {
            let (size, body) = frame.split_once("\r\n\r\n").unwrap();
            assert_eq!(size.parse::<usize>().unwrap(), body.len());
            serde_json::from_str::<Value>(body).unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(replies.len(), 5);
    assert_eq!(
        replies[0]["result"]["data"]["sourceKitOptionsProvider"],
        true
    );
    assert_eq!(replies[1]["result"]["targets"][0]["id"], key);
    assert_eq!(
        replies[2]["result"]["items"][0]["sources"][0]["uri"],
        source.as_str()
    );
    let args = replies[3]["result"]["compilerArguments"]
        .as_array()
        .unwrap();
    assert!(args.contains(&json!("arm64-apple-ios16.0")));
    assert!(args.contains(&json!("-fobjc-arc")));
    assert!(args.contains(&json!(sdk)));
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::Builder::new()
        .prefix("iphone test ")
        .tempdir()
        .unwrap();
    let root = dir.path();
    for folder in [
        "Sample.xcodeproj",
        "Example.xcworkspace",
        "App Code",
        "Widget",
    ] {
        fs::create_dir(root.join(folder)).unwrap();
    }
    for (name, text) in [
        ("Sample.xcodeproj/project.pbxproj", PBX),
        (
            "Example.xcworkspace/contents.xcworkspacedata",
            r#"<Workspace><FileRef location="group:Sample.xcodeproj"/></Workspace>"#,
        ),
        ("App Code/main.m", "int main(void){return 0;}"),
        ("App Code/labels.txt", "Hello"),
        ("Widget/entry.c", "int main(void){return 0;}"),
        ("Widget/ignored.m", "#error excluded"),
    ] {
        fs::write(root.join(name), text).unwrap();
    }
    let mut rights =
        json!({"com.apple.security.application-groups":["group.com.example.progress"]});
    plist::to_file_xml(root.join("Widget/Widget.entitlements"), &rights).unwrap();
    rights["com.apple.developer.healthkit"] = true.into();
    rights["com.apple.developer.healthkit.background-delivery"] = true.into();
    plist::to_file_xml(root.join("App Code/App.entitlements"), &rights).unwrap();
    plist::to_file_xml(
        root.join("Widget/Info.plist"),
        &json!({"NSExtension":{"NSExtensionPointIdentifier":"com.apple.widgetkit-extension"}}),
    )
    .unwrap();
    dir
}

fn build(source: &Path, opts: &[&str], ok: bool) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_xapp-signer"))
        .arg("build")
        .arg(source)
        .env_remove("XAPP_COREMLC")
        .env_remove("XAPP_MOMC")
        .env_remove("SDKROOT")
        .env_remove("XAPP_SWIFT_SDK")
        .args(opts)
        .arg("--json")
        .output()
        .unwrap();
    let result: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|error| {
        panic!(
            "Invalid build JSON ({error}), status {:?}, stdout: {}, stderr: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    assert_eq!(
        out.status.code(),
        Some(if ok { 0 } else { 1 }),
        "{result} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(result["ok"], ok);
    result
}

#[test]
fn advanced_options_reject_invalid_library_and_framework_paths() {
    use xapp_signer::{Bundle, Tweak};
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("Demo.app");
    let framework = dir.path().join("Bad.framework");
    let lib = dir.path().join("Bad.dylib");
    fs::create_dir(&app).unwrap();
    fs::create_dir(&framework).unwrap();
    plist::to_file_xml(app.join("Info.plist"), &json!({})).unwrap();
    plist::to_file_xml(
        framework.join("Info.plist"),
        &json!({"CFBundleExecutable": "../outside"}),
    )
    .unwrap();
    fs::write(&lib, b"not a library").unwrap();
    let bundle = Bundle::new(&app).unwrap();
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let err = Tweak::new(framework, &bundle)
            .await
            .unwrap()
            .apply()
            .await
            .unwrap_err();
        assert!(err.to_string().contains("CFBundleExecutable"));
        let err = Tweak::new(lib, &bundle)
            .await
            .unwrap()
            .apply()
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            xapp_signer::Error::Signing(xapp_signer::SigningError::Codesign(_))
        ));
    });
}

#[test]
fn advanced_options_modify_only_the_exported_app() {
    use xapp_signer::commands::{entitlements::Stage, sign};
    use xapp_signer::{Package, PlistInfoTrait};
    let dir = fixture();
    let result = build(
        &dir.path().join("Sample.xcodeproj"),
        &["--target", "Example"],
        true,
    );
    let input = Path::new(result["output"].as_str().unwrap());
    {
        let mut zip = zip::ZipArchive::new(fs::File::open(input).unwrap()).unwrap();
        let mut executables = 0;
        for i in 0..zip.len() {
            let entry = zip.by_index(i).unwrap();
            if entry.is_file() && entry.unix_mode().unwrap() & 0o111 != 0 {
                assert!(
                    entry.name().rsplit('/').nth(1).unwrap().ends_with(".app")
                        || entry.name().rsplit('/').nth(1).unwrap().ends_with(".appex")
                );
                executables += 1;
            }
        }
        assert_eq!(executables, 2);
    }
    let original = fs::read(input).unwrap();
    let output = dir.path().join("edited.ipa");
    let icon = dir.path().join("icon.png");
    image::RgbImage::new(32, 32).save(&icon).unwrap();
    let framework = dir.path().join("Sample.framework");
    fs::create_dir(&framework).unwrap();
    plist::to_file_xml(
        framework.join("Info.plist"),
        &json!({
            "CFBundleExecutable": "Sample",
            "CFBundleIdentifier": "com.example.sample",
            "CFBundlePackageType": "FMWK",
            "CFBundleVersion": "1"
        }),
    )
    .unwrap();
    let library = dir.path().join("Extra.dylib");
    let rust = Command::new("rustc")
        .args(["--print", "target-libdir"])
        .output()
        .unwrap();
    let libdir = String::from_utf8(rust.stdout).unwrap();
    let linker = Path::new(libdir.trim()).parent().unwrap().join(format!(
        "bin/gcc-ld/ld64.lld{}",
        std::env::consts::EXE_SUFFIX
    ));
    for path in [&library, &framework.join("Sample")] {
        let linked = Command::new(&linker)
            .args([
                "-arch",
                "arm64",
                "-platform_version",
                "ios",
                "16.0",
                "16.0",
                "-dylib",
                "-sectcreate",
                "__DATA",
                "__sample",
            ])
            .arg(dir.path().join("App Code/labels.txt"))
            .arg("-o")
            .arg(path)
            .output()
            .unwrap();
        assert!(
            linked.status.success(),
            "{}",
            String::from_utf8_lossy(&linked.stderr)
        );
    }
    let args = sign::SignArgs {
        package: input.into(),
        output: Some(output.clone()),
        name: Some("New Name".into()),
        version: Some("2.3.4".into()),
        icon: Some(icon),
        file_sharing: true,
        tweaks: Some(vec![library, framework]),
        ..Default::default()
    };
    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(sign::execute(args))
        .unwrap();
    assert_eq!(fs::read(input).unwrap(), original);
    let pkg = Package::new(output).unwrap();
    let _stage = Stage(&pkg);
    assert_eq!(pkg.get_name().as_deref(), Some("New Name"));
    assert_eq!(pkg.get_version().as_deref(), Some("2.3.4"));
    assert_eq!(pkg.get_build_version().as_deref(), Some("2.3.4"));
    let bundle = pkg.get_package_bundle().unwrap();
    use xapp_signer::{MachO, MachOExt};
    let host = MachO::new(bundle.bundle_dir().join(bundle.get_executable().unwrap())).unwrap();
    let imports = host
        .macho_file()
        .nth_macho(0)
        .unwrap()
        .dylib_load_paths()
        .unwrap();
    for item in ["Extra.dylib", "Sample.framework/Sample"] {
        assert!(bundle.bundle_dir().join("Frameworks").join(item).is_file());
        assert!(imports.contains(&format!("@rpath/{item}")), "{imports:?}");
    }
    let file = host.macho_file();
    let binary = file.nth_macho(0).unwrap();
    let old = "@rpath/Extra.dylib";
    assert_eq!(binary.add_dylib_load_path(old).unwrap(), binary.data);
    let new = "@rpath/New.dylib";
    let updated = binary.replace_dylib_load_path(old, new).unwrap();
    let parsed = apple_codesign::MachFile::parse(&updated).unwrap();
    let paths = parsed.nth_macho(0).unwrap().dylib_load_paths().unwrap();
    let expected: Vec<_> = imports
        .iter()
        .map(|p| if p == old { new } else { p.as_str() })
        .collect();
    assert_eq!(paths, expected);
    let info = plist::Value::from_file(bundle.bundle_dir().join("Info.plist")).unwrap();
    let dict = info.as_dictionary().unwrap();
    for key in ["UIFileSharingEnabled", "LSSupportsOpeningDocumentsInPlace"] {
        assert_eq!(dict[key].as_boolean(), Some(true));
    }
    let icon = image::load_from_memory(pkg.app_icon_data.as_ref().unwrap()).unwrap();
    assert_eq!((icon.width(), icon.height()), (180, 180));
}

#[test]
fn build_device_binaries_and_check_separate_entitlements() {
    let dir = fixture();
    let project = dir.path().join("Sample.xcodeproj");
    let opts = ["--target", "Example"];
    let result = build(&project, &opts, true);
    assert_eq!(result["ipa"], true);
    let ipa = Path::new(result["output"].as_str().unwrap());
    let inspect = Command::new(env!("CARGO_BIN_EXE_xapp-signer"))
        .arg("inspect")
        .arg(ipa)
        .output()
        .unwrap();
    assert!(inspect.status.success());
    let report = String::from_utf8(inspect.stdout).unwrap();
    assert!(
        report.contains("com.example.progress.widget build 7 | HealthKit=false"),
        "{report}"
    );
    assert!(
        report.contains("com.example.progress build 7 | HealthKit=true"),
        "{report}"
    );
    assert!(report.contains("com.apple.developer.healthkit.background-delivery"));
    assert_eq!(report.matches("group.com.example.progress").count(), 2);
    build(&project, &["--output", ipa.to_str().unwrap()], false);
    let app = dir.path().join("Example.app");
    let export = ["--target", "Example", "--output", app.to_str().unwrap()];
    let result = build(&project, &export, true);
    assert_eq!(result["kind"], "app");
    assert_eq!(result["ipa"], false);
    assert!(app.join("Info.plist").is_file());
    assert!(
        app.join("PlugIns/ProgressWidget.appex/Info.plist")
            .is_file()
    );
    build(&project, &export, false);
    assert!(app.join("Info.plist").is_file());
    fs::write(dir.path().join("App Code/main.m"), "#error changed").unwrap();
    assert!(
        build(&project, &opts, false)["error"]
            .as_str()
            .unwrap()
            .contains("changed")
    );
}

#[test]
fn workspace_resolves_xcconfig_includes_and_blocks_cycles() {
    let dir = fixture();
    let root = dir.path();
    let ws = root.join("Example.xcworkspace");
    fs::write(root.join("Sample.xcodeproj/project.pbxproj"),PBX.replace("BASE_ID = com.example.progress;","").replace("PROJECT = {","BASE = { isa = PBXFileReference; path = config.xcconfig; sourceTree = SOURCE_ROOT; }; PROJECT = { baseConfigurationReference = BASE;")).unwrap();
    fs::write(
        root.join("common.xcconfig"),
        "BASE_ID = com.example\nCURRENT_PROJECT_VERSION = 3",
    )
    .unwrap();
    fs::write(
        root.join("config.xcconfig"),
        "#include \"common.xcconfig\"\n#include? \"local.xcconfig\"\nBASE_ID = $(inherited).demo",
    )
    .unwrap();
    let p = build(&ws, &["--plan"], true);
    assert_eq!(p["project"]["app"]["bundle_id"], "com.example.demo");
    assert_eq!(p["project"]["app"]["info"]["CFBundleVersion"], "7");
    assert_eq!(
        p["project"]["extensions"][0]["sources"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    fs::write(root.join("common.xcconfig"), "#include \"config.xcconfig\"").unwrap();
    assert!(
        build(&ws, &["--plan"], false)["error"]
            .as_str()
            .unwrap()
            .contains("ciclica")
    );
}

#[test]
fn swift_requires_device_sdk_and_host_must_own_extension() {
    let dir = fixture();
    let root = dir.path();
    let proj = root.join("Sample.xcodeproj/project.pbxproj");
    fs::write(root.join("Widget/Model.swift"), "import WidgetKit\n").unwrap();
    let plan = build(&proj, &["--plan"], true);
    assert_eq!(plan["needsSwift"], true);
    assert_eq!(plan["needsSdk"], true);
    assert!(
        build(&proj, &[], false)["error"]
            .as_str()
            .unwrap()
            .contains("iPhoneOS.sdk")
    );
    fs::write(&proj, PBX.replace("$(BASE_ID).widget", "com.other.widget")).unwrap();
    assert!(
        build(&proj, &["--plan"], false)["error"]
            .as_str()
            .unwrap()
            .contains("estensione")
    );
}

#[test]
fn missing_health_description_and_script_are_explicit_blockers() {
    let dir = fixture();
    let proj = dir.path().join("Sample.xcodeproj/project.pbxproj");
    fs::write(
        &proj,
        PBX.replace("NSHealthShareUsageDescription", "CFBundleDisplayName")
            .replace("PBXResourcesBuildPhase", "PBXShellScriptBuildPhase"),
    )
    .unwrap();
    let p = build(&proj, &["--plan"], true);
    let blockers = p["project"]["blockers"].to_string();
    assert!(blockers.contains("HealthKit") && blockers.contains("PBXShellScriptBuildPhase"));
    assert!(
        build(&proj, &[], false)["error"]
            .as_str()
            .unwrap()
            .contains("HealthKit")
    );
    build(&proj, &["--plan", "--configuration", "Debug"], false);
    build(&proj, &["--plan", "--target", "Unknown"], false);
}

#[test]
fn xtool_manifest_is_inspected_without_evaluating_package_code() {
    let dir = fixture();
    let root = dir.path();
    fs::write(root.join("Package.swift"), "fatalError()").unwrap();
    let yml = root.join("xtool.yml");
    plist::to_file_xml(
        root.join("Info.plist"),
        &json!({"NSHealthShareUsageDescription":"Read steps."}),
    )
    .unwrap();
    let text = r#"version: 1
orgID: com.example
product: Host
entitlementsPath: App Code/App.entitlements
infoPath: Info.plist
resources: [App Code/labels.txt]
extensions:
- product: Tile
  infoPath: Widget/Info.plist
  entitlementsPath: Widget/Widget.entitlements
"#;
    fs::write(&yml, text).unwrap();
    let p = build(&root.join("Package.swift"), &["--plan"], true);
    assert_eq!(p["kind"], "xtool-plan");
    assert_eq!(p["ipa"], false);
    assert_eq!(
        p["project"]["extensions"][0]["bundle_id"],
        "com.example.Host.Tile"
    );
    assert_eq!(p["project"]["blockers"], json!([]));
    let msg = xcode::summary(&BuildArgs {
        project: yml.clone(),
        ..Default::default()
    })
    .unwrap();
    assert!(msg.contains("Widget") && msg.contains("HealthKit"));
    assert_eq!(p["project"]["app"]["info"]["UILaunchScreen"], json!({}));
    plist::to_file_xml(
        root.join("Info.plist"),
        &json!({
            "NSHealthShareUsageDescription":"Read steps.",
            "UILaunchStoryboardName":"LaunchScreen"
        }),
    )
    .unwrap();
    let launch = build(&yml, &["--plan"], true);
    let info = &launch["project"]["app"]["info"];
    assert_eq!(info["UILaunchStoryboardName"], "LaunchScreen");
    assert!(info.get("UILaunchScreen").is_none());
    fs::write(&yml, text.replace("App Code/labels.txt", "../outside.txt")).unwrap();
    build(&yml, &["--plan"], false);
    fs::write(&yml, text.replace("version: 1", "version: 2")).unwrap();
    build(&yml, &["--plan"], false);
}

#[test]
fn create_xtool_project_with_widget_and_healthkit() {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("Daily");
    let create = || {
        Command::new(env!("CARGO_BIN_EXE_xapp-signer"))
            .arg("new")
            .arg(&dest)
            .args([
                "--bundle-id",
                "com.example.daily",
                "--widget",
                "--healthkit",
                "--app-group",
                "group.com.example.daily",
            ])
            .output()
            .unwrap()
    };
    let output = create();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!create().status.success());
    let p = build(
        &dest.join("xtool.yml"),
        &["--plan", "--ios-version", "27.0"],
        true,
    );
    let app = &p["project"]["app"];
    let widget = &p["project"]["extensions"][0];
    assert_eq!(app["entitlements"]["com.apple.developer.healthkit"], true);
    assert!(widget["entitlements"]["com.apple.developer.healthkit"].is_null());
    assert_eq!(
        widget["entitlements"]["com.apple.security.application-groups"][0],
        "group.com.example.daily"
    );
    assert_eq!(widget["bundle_id"], "com.example.daily.DailyWidget");
    assert_eq!(p["project"]["blockers"], json!([]));
}

#[test]
fn xcode_27_json_folder_and_embedded_product_build_for_ios_27() {
    let dir = fixture();
    let root = dir.path();
    let bundle = root.join("New.xcodeproj");
    fs::create_dir(&bundle).unwrap();
    let project = json!({
        "configurations":["Debug","Release"],"default-configuration":"Release",
        "localizations":{"development":"en","supported":["en"]},
        "build-settings":{"IPHONEOS_DEPLOYMENT_TARGET":"27.0","SDKROOT":"iphoneos","GENERATE_INFOPLIST_FILE":"YES"},
        "files":[
            {"kind":"folder","path":"App Code","target-membership":["Main"]},
            {"kind":"folder","path":"Widget","target-membership":["Tile"],"membership-exceptions":[{"target":"Tile","exclusions":["ignored.m"]}]},
            {"path":"<PRODUCTS>/Tile.appex","target-membership":["Main/copy/Embed"]}
        ],
        "targets":[
            {"name":"Main","id":"111111111111111111111111","product-type":"application",
             "build-settings":{"PRODUCT_BUNDLE_IDENTIFIER":"org.example.main","CODE_SIGN_ENTITLEMENTS":"App Code/App.entitlements","INFOPLIST_KEY_NSHealthShareUsageDescription":"Read steps"},
             "build-phases":[{"kind":"compile-sources"},{"kind":"resources"},{"kind":"copy","name":"Embed","bundle-base-path":"plugins-directory"}]},
            {"name":"Tile","id":"222222222222222222222222","product-type":"app-extension","product":"Tile.appex",
             "build-settings":{"PRODUCT_BUNDLE_IDENTIFIER":"org.example.main.tile","INFOPLIST_FILE":"Widget/Info.plist"},
             "build-phases":[{"kind":"compile-sources"}]}
        ]
    });
    let config = bundle.join("project.xcproj");
    fs::write(&config, project.to_string()).unwrap();
    let plan = build(&config, &["--plan"], true);
    assert_eq!(plan["project"]["app"]["minimum"], "27.0");
    assert_eq!(
        plan["project"]["extensions"][0]["info"]["MinimumOSVersion"],
        "27.0"
    );
    assert_eq!(build(&bundle, &[], true)["ipa"], true);
}

#[test]
fn prevent_using_an_old_or_simulator_sdk_for_ios_27() {
    let dir = fixture();
    let root = dir.path();
    let proj = root.join("Sample.xcodeproj");
    let sdk = root.join("sdk");
    fs::create_dir_all(sdk.join("System/Library/Frameworks/UIKit.framework")).unwrap();
    fs::create_dir_all(sdk.join("usr/lib")).unwrap();
    fs::write(sdk.join("usr/lib/libSystem.tbd"), "").unwrap();
    for (name, version, message) in [
        ("iphoneos26.0", "26.0", "26.0"),
        ("iphonesimulator27.2", "27.2", "simulatore"),
    ] {
        fs::write(
            sdk.join("SDKSettings.json"),
            json!({"Version":version,"CanonicalName":name}).to_string(),
        )
        .unwrap();
        let data = build(
            &proj,
            &["--ios-version", "27.0", "--sdk", sdk.to_str().unwrap()],
            false,
        );
        assert!(data["error"].as_str().unwrap().contains(message), "{data}");
    }
}

#[test]
fn export_original_and_sign_local_app_and_widget() {
    use xapp_signer::CertificateIdentity;
    use xapp_signer::commands::{entitlements, sign};
    let dir = fixture();
    let root = dir.path();
    let result = build(
        &root.join("Sample.xcodeproj"),
        &["--target", "Example"],
        true,
    );
    let input = Path::new(result["output"].as_str().unwrap());
    let rt = tokio::runtime::Runtime::new().unwrap();
    let copy = root.join("copy.ipa");
    rt.block_on(sign::execute(sign::SignArgs {
        package: input.into(),
        output: Some(copy.clone()),
        no_modify: true,
        ..Default::default()
    }))
    .unwrap();
    assert_eq!(fs::read(input).unwrap(), fs::read(copy).unwrap());

    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let pem = [
        cert.serialize_pem().unwrap().into_bytes(),
        cert.serialize_private_key_pem().into_bytes(),
    ];
    let paths = vec![root.join("cert.pem"), root.join("key.pem")];
    for (path, bytes) in paths.iter().zip(&pem) {
        fs::write(path, bytes).unwrap();
    }
    let identity = rt
        .block_on(CertificateIdentity::new_with_paths(Some(paths.clone())))
        .unwrap();
    let archive = root.join("identity.p12");
    fs::write(&archive, identity.create_pkcs12(&pem).unwrap()).unwrap();

    let mut profiles = vec![];
    for (id, source) in [
        ("com.example.progress.widget", "Widget/Widget.entitlements"),
        ("com.example.progress", "App Code/App.entitlements"),
    ] {
        let mut rights = plist::Value::from_file(root.join(source))
            .unwrap()
            .into_dictionary()
            .unwrap();
        rights.insert(
            "application-identifier".into(),
            format!("TESTTEAM01.{id}").into(),
        );
        rights.insert(
            "com.apple.developer.team-identifier".into(),
            "TESTTEAM01".into(),
        );
        let mut profile = plist::Dictionary::new();
        profile.insert("Entitlements".into(), rights.into());
        profile.insert(
            "ExpirationDate".into(),
            plist::Value::Date(
                (std::time::SystemTime::now() + std::time::Duration::from_secs(3600)).into(),
            ),
        );
        let path = root.join(format!("{id}.mobileprovision"));
        plist::to_file_xml(&path, &profile).unwrap();
        profiles.push(path);
    }
    for p12 in [true, false] {
        let output = root.join(if p12 { "p12.ipa" } else { "pem.ipa" });
        let args = sign::SignArgs {
            package: input.into(),
            output: Some(output.clone()),
            preserve_capabilities: true,
            provisioning_files: profiles.clone(),
            pem_files: (!p12).then(|| paths.clone()),
            p12: p12.then(|| sign::P12 {
                path: archive.clone(),
                password: String::new(),
            }),
            ..Default::default()
        };
        rt.block_on(sign::execute(args)).unwrap();
        entitlements::inspect(output, true, Some(input.into()), false).unwrap();
    }
}

// Normalized by apple/xcode-project-format xcprojformatter at 0a7242a.
const MODERN: &str = include_str!("fixtures/project.xcproj");

#[test]
fn apple_json5_and_openstep_plan_and_build_the_same_products() {
    let dir = fixture();
    let root = dir.path();
    let modern = root.join("New.xcodeproj");
    let classic = root.join("Sample.xcodeproj");
    fs::create_dir(&modern).unwrap();
    fs::write(modern.join("project.xcproj"), MODERN).unwrap();
    fs::create_dir(root.join("Config")).unwrap();
    fs::write(root.join("Config/Common.xcconfig"),"GCC_PREPROCESSOR_DEFINITIONS = SHARED=1\nGCC_PREPROCESSOR_DEFINITIONS[sdk=iphonesimulator*] = WRONG=1\n").unwrap();
    fs::write(root.join("Host.xcconfig"),"OTHER_CFLAGS[arch=arm64][sdk=iphoneos*] = -DHOST=1\nGCC_PREFIX_HEADER = App Code/Prefix.h\nHEADER_SEARCH_PATHS = $(SRCROOT)/Config\n").unwrap();
    fs::write(root.join("Config/Search.h"), "#define PREFIX 1\n").unwrap();
    fs::write(root.join("App Code/Prefix.h"), "#include <Search.h>\n").unwrap();
    fs::write(root.join("App Code/main.m"),"#if !SHARED || LOCAL!=7 || !HOST || !PREFIX\n#error missing app options\n#endif\nint main(void){return 0;}").unwrap();
    fs::write(root.join("Widget/entry.c"),"#if !WIDGET || !SHARED || HOST\n#error incorrect extension options\n#endif\nint main(void){return 0;}").unwrap();
    for lang in ["en", "it"] {
        let lproj = root.join("App Code").join(format!("{lang}.lproj"));
        fs::create_dir(&lproj).unwrap();
        fs::write(lproj.join("Strings.strings"), lang).unwrap();
    }
    let text=PBX.replace("objects = {",r#"objects = {
        CFG = { isa = PBXFileReference; path = "Config/Common.xcconfig"; sourceTree = SOURCE_ROOT; };
        HOSTCFG = { isa = PBXFileReference; path = Host.xcconfig; sourceTree = SOURCE_ROOT; };
        LOC = { isa = PBXVariantGroup; children = (EN,IT,); name = Strings.strings; sourceTree = "<group>"; };
        EN = { isa = PBXFileReference; path = "en.lproj/Strings.strings"; sourceTree = "<group>"; };
        IT = { isa = PBXFileReference; path = "it.lproj/Strings.strings"; sourceTree = "<group>"; };
        LOCAL = {isa = PBXBuildFile; fileRef = LOC; };
        DESKTOP = { isa = PBXBuildFile; fileRef = MISSING; platformFilter = macos; };
        "#).replace("children = (M,R,);","children = (M,R,LOC,);")
        .replace("files = (RES,);","files = (RES,LOCAL,);")
        .replace("files = (BUILD,);","files = (BUILD,DESKTOP,);")
        .replace("fileRef = M;",r#"fileRef = M; platformFilters = (ios,); settings = {COMPILER_FLAGS = "-DLOCAL=7";};"#)
        .replace("membershipExceptions =",r#"additionalCompilerFlagsByRelativePath = { "entry.c" = "-DWIDGET=1"; }; membershipExceptions ="#)
        .replace("PROJECT = {","PROJECT = { baseConfigurationReference = CFG;")
        .replace("APPSET = {","APPSET = { baseConfigurationReference = HOSTCFG;")
        .replace("TARGET = 16.0","TARGET = 27.0");
    fs::write(classic.join("project.pbxproj"), text).unwrap();
    let modern_plan = build(&modern, &["--plan"], true);
    let classic_plan = build(&classic, &["--plan"], true);
    assert_eq!(modern_plan["project"]["blockers"], json!([]));
    assert_eq!(modern_plan, classic_plan);
    assert_eq!(
        modern_plan["project"]["app"]["resources"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    for project in [&modern, &classic] {
        assert_eq!(build(project, &[], true)["ipa"], true);
    }
    let debug = build(&modern, &["--plan", "--configuration", "Debug"], true);
    assert_eq!(debug["project"]["app"]["info"]["CFBundleVersion"], "8");
}

#[test]
fn shared_static_library_is_built_once_and_linked_into_both_products() {
    let dir = fixture();
    let root = dir.path();
    let code = "extern int shared(void); int main(void){return shared();}";
    fs::write(root.join("App Code/main.m"), code).unwrap();
    fs::write(root.join("Widget/entry.c"), code).unwrap();
    fs::write(root.join("shared.c"), "int shared(void){return 0;}").unwrap();
    let classic = root.join("Sample.xcodeproj/project.pbxproj");
    let text=PBX.replace("targets = (HOST,EXT,);","targets = (HOST,EXT,LIB,);")
        .replace("buildPhases = (SRC,DATA,EMBED,);","buildPhases = (SRC,DATA,EMBED,LINK,);")
        .replace("buildPhases = ();","buildPhases = (LINK,);")
        .replace("objects = {",r#"objects = {
           LIB = {isa=PBXNativeTarget; name=Shared; productType="com.apple.product-type.library.static"; productReference=ARCH; buildPhases=(CSRC,);};
           ARCH = {isa=PBXFileReference;path=libShared.a;sourceTree=BUILT_PRODUCTS_DIR;};
           C = {isa=PBXFileReference;path=shared.c;sourceTree=SOURCE_ROOT;};
           CUNIT = {isa=PBXBuildFile;fileRef=C;};
           CSRC = {isa=PBXSourcesBuildPhase;files=(CUNIT,);};
           LINK = {isa=PBXFrameworksBuildPhase;files=(LREF,);};
           LREF = {isa=PBXBuildFile;fileRef=ARCH;};
        "#);
    fs::write(&classic, &text).unwrap();
    let plan = build(&classic, &["--plan", "--ios-version", "27.0"], true);
    assert_eq!(
        plan["project"]["static_libraries"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        plan["project"]["extensions"][0]["linked_targets"][0],
        "Shared"
    );
    assert_eq!(
        build(&classic, &["--ios-version", "27.0"], true)["ipa"],
        true
    );
    fs::write(
        &classic,
        text.replace("buildPhases=(CSRC,);", "buildPhases=(CSRC,LINK,);"),
    )
    .unwrap();
    assert!(
        build(&classic, &["--plan"], false)["error"]
            .as_str()
            .unwrap()
            .contains("ciclica")
    );
    let modern = root.join("Client.xcodeproj");
    fs::create_dir(&modern).unwrap();
    let project = json!({
        "localizations":{"development":"en"},"configurations":["Release"],"default-configuration":"Release",
        "build-settings":{"IPHONEOS_DEPLOYMENT_TARGET":"27.0","SDKROOT":"iphoneos","GENERATE_INFOPLIST_FILE":"YES"},
        "files":[
          {"path":"App Code/main.m","target-membership":["Main/compile-sources"]},
          {"path":"Widget/entry.c","target-membership":["Tile/compile-sources"]},
          {"path":"shared.c","target-membership":["Shared/compile-sources"]},
          {"path":"<PRODUCTS>/libShared.a","target-membership":["Main/frameworks","Tile/frameworks"]},
          {"path":"<PRODUCTS>/Tile.appex","target-membership":["Main/copy/Embed"]}
        ],
        "targets":[
          {"name":"Main","id":"111111111111111111111111","product-type":"application",
           "build-settings":{"PRODUCT_BUNDLE_IDENTIFIER":"org.example.client"},"dependencies":["Shared","Tile"],
           "build-phases":["compile-sources","frameworks",{"kind":"copy","name":"Embed","bundle-base-path":"plugins-directory"}]},
          {"name":"Tile","id":"222222222222222222222222","product-type":"app-extension","product":"Tile.appex",
           "build-settings":{"PRODUCT_BUNDLE_IDENTIFIER":"org.example.client.tile","INFOPLIST_FILE":"Widget/Info.plist"},
           "build-phases":["compile-sources","frameworks"]},
          {"name":"Shared","id":"333333333333333333333333","product-type":"library.static","product":"libShared.a","build-phases":["compile-sources"]}
        ]
    });
    fs::write(modern.join("project.xcproj"), project.to_string()).unwrap();
    assert_eq!(build(&modern, &[], true)["ipa"], true);
    fs::write(root.join("shared.c"), "int missing(void){return 0;}").unwrap();
    assert!(
        build(&modern, &[], false)["error"]
            .as_str()
            .unwrap()
            .contains("_shared")
    );
}

#[test]
fn localized_navigation_archive_in_ipa() {
    use xapp_signer::{Package, commands::entitlements::Stage};
    let dir = fixture();
    let root = dir.path();
    let proj = root.join("Sample.xcodeproj/project.pbxproj");
    let base = root.join("App Code/Base.lproj");
    fs::create_dir(&base).unwrap();
    fs::write(
        base.join("Navigation.storyboard"),
        include_bytes!("../../../../xibtool/tests/fixtures/Navigation.storyboard"),
    )
    .unwrap();
    fs::write(
        &proj,
        PBX.replace("labels.txt", "Base.lproj/Navigation.storyboard"),
    )
    .unwrap();
    let product = build(&proj, &[], true);
    let package = Package::new(product["output"].as_str().unwrap().into()).unwrap();
    let _stage = Stage(&package);
    let bundle = package.get_package_bundle().unwrap();
    let base = bundle.bundle_dir().join("Base.lproj");
    assert!(!base.join("Navigation.storyboard").exists());
    let compiled = base.join("Navigation.storyboardc");
    let info: Value = plist::from_file(compiled.join("Info.plist")).unwrap();
    assert_eq!(info["UIStoryboardDesignatedEntryPointIdentifier"], "Start");
    for (name, marker) in [
        ("Start", "UIStoryboardShowSegueTemplate"),
        ("home-view-main", "didTap:"),
        ("Detail", "detail-view-content"),
        ("detail-view-content", "UIView"),
    ] {
        let bytes = fs::read(compiled.join(format!("{name}.nib"))).unwrap();
        assert!(bytes.starts_with(b"NIBArchive"));
        assert!(bytes.windows(marker.len()).any(|s| s == marker.as_bytes()));
    }
}

#[test]
fn icon_composer_builds_a_static_app_icon_without_xcode() {
    use xapp_signer::{Package, commands::entitlements::Stage};
    let dir = fixture();
    let root = dir.path();
    let proj = root.join("Sample.xcodeproj/project.pbxproj");
    let icon = root.join("App Code/AppIcon.icon");
    fs::create_dir_all(icon.join("Assets")).unwrap();
    fs::write(icon.join("icon.json"),json!({"fill":{"solid":"srgb:0,0,1,1"},"groups":[{"layers":[{"image-name":"dot.svg","position":{"scale":2.0,"translation-in-points":[0,0]}}]}]}).to_string()).unwrap();
    fs::write(icon.join("Assets/dot.svg"),r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><circle fill="red" cx="50" cy="50" r="50"/></svg>"#).unwrap();
    fs::write(
        &proj,
        PBX.replace("labels.txt", "AppIcon.icon").replace(
            "GENERATE_INFOPLIST_FILE = YES;",
            "GENERATE_INFOPLIST_FILE = YES; ASSETCATALOG_COMPILER_APPICON_NAME = AppIcon;",
        ),
    )
    .unwrap();
    let plan = build(&proj, &["--plan"], true);
    assert_eq!(plan["project"]["blockers"], json!([]));
    let product = build(&proj, &[], true);
    let package = Package::new(product["output"].as_str().unwrap().into()).unwrap();
    let _stage = Stage(&package);
    let bundle = package.get_package_bundle().unwrap();
    let app = bundle.bundle_dir();
    assert!(app.join("Assets.car").is_file());
    assert!(!app.join("AppIcon.icon").exists());
    let icon = image::open(app.join("AppIcon60x60@2x.png"))
        .unwrap()
        .into_rgba8();
    assert_eq!(icon.get_pixel(60, 60).0, [255, 0, 0, 255]);
    assert_eq!(icon.get_pixel(0, 0).0, [0, 0, 255, 255]);
}

#[test]
fn localized_sticker_labels_in_extension_bundle() {
    use xapp_signer::{Package, commands::entitlements::Stage};
    let dir = fixture();
    let root = dir.path();
    let project = root.join("Sample.xcodeproj/project.pbxproj");
    fs::write(&project,PBX.replace("INFOPLIST_FILE = Widget/Info.plist;",r#"
        INFOPLIST_FILE = Widget/Info.plist;
        ASSETCATALOG_COMPILER_STICKER_PACK_STRINGS = "Faces:it:$(SRCROOT)/it.strings Faces:de:de.strings";
        ASSETCATALOG_COMPILER_INCLUDED_LANGUAGES = it;
    "#)).unwrap();
    plist::to_file_xml(root.join("Widget/Info.plist"),&json!({"NSExtension":{"NSExtensionPointIdentifier":"com.apple.message-payload-provider"},"CFBundleLocalizations":["en"]})).unwrap();
    let pack = root.join("Widget/Set.xcstickers/Faces.stickerpack");
    let sticker = pack.join("Smile.sticker");
    fs::create_dir_all(&sticker).unwrap();
    fs::write(
        pack.join("Contents.json"),
        r#"{"stickers":[{"filename":"Smile.sticker"}]}"#,
    )
    .unwrap();
    fs::write(
        sticker.join("Contents.json"),
        r#"{"properties":{"accessibility-label":"Smile","filename":"Smile.png"}}"#,
    )
    .unwrap();
    image::RgbImage::new(120, 120)
        .save(sticker.join("Smile.png"))
        .unwrap();
    let labels = r#""Smile" = "Sorriso";"#;
    fs::write(root.join("it.strings"), labels).unwrap();
    fs::write(root.join("de.strings"), r#""Smile" = "Lächeln";"#).unwrap();
    let product = build(&project, &["--ios-version", "27.0"], true);
    let package = Package::new(product["output"].as_str().unwrap().into()).unwrap();
    let _stage = Stage(&package);
    let ext = package
        .get_package_bundle()
        .unwrap()
        .bundle_dir()
        .join("PlugIns/ProgressWidget.appex");
    let info: Value = plist::from_file(ext.join("Info.plist")).unwrap();
    assert_eq!(info["CFBundleLocalizations"], json!(["en", "it"]));
    let folder = ext.join("Faces.stickerpack");
    let spec: Value = plist::from_file(folder.join("Info.plist")).unwrap();
    assert_eq!(
        spec["IMStickers"][0]["IMStickerAccessibilityLabel"],
        "Smile"
    );
    assert_eq!(
        fs::read_to_string(folder.join("it.lproj/Faces.strings")).unwrap(),
        labels
    );
    assert!(!folder.join("de.lproj").exists());
}

#[test]
fn build_real_catalog_and_merge_app_icon_metadata() {
    use xapp_signer::Package;
    use xapp_signer::commands::entitlements::Stage;
    let dir = fixture();
    let root = dir.path();
    let proj = root.join("Sample.xcodeproj/project.pbxproj");
    let text=PBX.replace("objects = {",r#"objects = {
        ASSET = { isa = PBXFileReference; path = "App Code/Assets.xcassets"; sourceTree = SOURCE_ROOT; };
        CAT = { isa = PBXBuildFile; fileRef = ASSET; };
        TRACKING = { isa = PBXFileReference; path = "App Code/Part.referenceobject"; sourceTree = SOURCE_ROOT; };
        OBJECTFILE = { isa = PBXBuildFile; fileRef = TRACKING; };
    "#).replace("files = (RES,);","files = (RES,CAT,OBJECTFILE,);")
        .replace("GENERATE_INFOPLIST_FILE = YES;", "GENERATE_INFOPLIST_FILE = YES; ASSETCATALOG_COMPILER_APPICON_NAME = AppIcon; ENABLE_INCREMENTAL_DISTILL = YES; ENABLE_ON_DEMAND_RESOURCES = YES; ON_DEMAND_RESOURCES_PREFETCH_ORDER = chapter1; ASSETCATALOG_COMPILER_LAUNCHIMAGE_NAME = Start; ASSETCATALOG_COMPILER_ALTERNATE_APPICON_NAMES = Holiday; ASSETCATALOG_COMPILER_GLOBAL_ACCENT_COLOR_NAME = Accent; ASSETCATALOG_COMPILER_WIDGET_BACKGROUND_COLOR_NAME = Accent;");
    let archive_bytes = b"\0opaque ARKit archive\xff";
    fs::write(root.join("App Code/Part.referenceobject"), archive_bytes).unwrap();
    fs::write(&proj, text).unwrap();
    let catalog = root.join("App Code/Assets.xcassets");
    let set = catalog.join("AppIcon.appiconset");
    fs::create_dir_all(&set).unwrap();
    fs::write(
        catalog.join("Contents.json"),
        r#"{"info":{"version":1,"author":"xcode"}}"#,
    )
    .unwrap();
    fs::write(set.join("Contents.json"),r#"{"images":[{"filename":"icon.png","idiom":"universal","platform":"ios","size":"1024x1024"}],"info":{"version":1,"author":"xcode"}}"#).unwrap();
    image::RgbImage::from_pixel(1024, 1024, image::Rgb([17u8, 120, 190]))
        .save(set.join("icon.png"))
        .unwrap();
    let pack = catalog.join("Chapter.dataset");
    fs::create_dir(&pack).unwrap();
    fs::write(pack.join("Contents.json"),r#"{"data":[{"filename":"part.txt"}],"properties":{"on-demand-resource-tags":["chapter1"]}}"#).unwrap();
    fs::write(pack.join("part.txt"), "chapter payload").unwrap();
    let sprite = catalog.join("Game.spriteatlas/Star.imageset");
    fs::create_dir_all(&sprite).unwrap();
    fs::write(
        sprite.join("Contents.json"),
        r#"{"images":[{"filename":"star.png","idiom":"universal","scale":"1x"}]}"#,
    )
    .unwrap();
    image::RgbImage::from_pixel(8, 6, image::Rgb([17u8, 120, 190]))
        .save(sprite.join("star.png"))
        .unwrap();
    let launch = catalog.join("Start.launchimage");
    fs::create_dir(&launch).unwrap();
    fs::write(launch.join("Contents.json"),r#"{"images":[{"filename":"start.png","idiom":"iphone","orientation":"portrait","scale":"2x","minimum-system-version":"8.0"}]}"#).unwrap();
    image::RgbImage::from_pixel(640, 1136, image::Rgb([17u8, 120, 190]))
        .save(launch.join("start.png"))
        .unwrap();
    let alternate = catalog.join("Holiday.appiconset");
    fs::create_dir(&alternate).unwrap();
    fs::write(alternate.join("Contents.json"),r#"{"images":[{"filename":"holiday.png","idiom":"iphone","size":"60x60","scale":"2x"}],"info":{"version":1,"author":"xcode"}}"#).unwrap();
    image::RgbImage::from_pixel(120, 120, image::Rgb([90, 12, 45]))
        .save(alternate.join("holiday.png"))
        .unwrap();
    let accent = catalog.join("Accent.colorset");
    fs::create_dir(&accent).unwrap();
    fs::write(accent.join("Contents.json"), r#"{"colors":[{"idiom":"universal","color":{"reference":"systemBlueColor"}}],"info":{"version":1,"author":"xcode"}}"#).unwrap();
    let product = build(&proj, &["--ios-version", "27.0"], true);
    let package = Package::new(product["output"].as_str().unwrap().into()).unwrap();
    let _stage = Stage(&package);
    let bundle = package.get_package_bundle().unwrap();
    let app = bundle.bundle_dir();
    assert!(
        fs::read(app.join("Assets.car"))
            .unwrap()
            .starts_with(b"BOMStore")
    );
    assert!(!app.join("Assets.xcassets").exists());
    assert_eq!(
        fs::read(app.join("Part.referenceobject")).unwrap(),
        archive_bytes
    );
    let info = plist::Value::from_file(app.join("Info.plist"))
        .unwrap()
        .into_dictionary()
        .unwrap();
    assert_eq!(info["CFBundleIconName"].as_string(), Some("AppIcon"));
    let icons = info["CFBundleIcons"].as_dictionary().unwrap();
    let alternates = icons["CFBundleAlternateIcons"].as_dictionary().unwrap();
    let manifest: serde_json::Value =
        plist::from_file(app.join("AssetPackManifest.plist")).unwrap();
    let link = &manifest["resources"][0];
    assert_eq!(link["downloadPriority"], 0.5);
    let packed = app.join(link["URL"].as_str().unwrap());
    let pack_info: Value = plist::from_file(packed.join("Info.plist")).unwrap();
    assert_eq!(pack_info["Priority"], link["downloadPriority"]);
    assert!(packed.join("Info.plist").is_file());
    assert!(
        fs::read(packed.join("Assets.car"))
            .unwrap()
            .windows(15)
            .any(|s| s == b"chapter payload")
    );
    let index: serde_json::Value = plist::from_file(app.join("OnDemandResources.plist")).unwrap();
    assert_eq!(
        index["NSBundleResourceRequestTags"]["chapter1"]["NSAssetPacks"][0],
        link["bundleKey"]
    );
    let atlas = app.join("Game.atlasc");
    assert!(atlas.join("Game.plist").is_file());
    assert_eq!(
        image::open(atlas.join("Game.1.png")).unwrap().into_rgb8()[(1, 1)].0,
        [17, 120, 190]
    );
    let start = info["UILaunchImages"].as_array().unwrap()[0]
        .as_dictionary()
        .unwrap();
    assert_eq!(start["UILaunchImageSize"].as_string(), Some("{320, 568}"));
    let name = start["UILaunchImageName"].as_string().unwrap();
    assert_eq!(
        fs::read(app.join(format!("{name}@2x.png"))).unwrap(),
        fs::read(launch.join("start.png")).unwrap()
    );
    assert!(alternates.contains_key("Holiday"));
    assert!(app.join("Holiday60x60@2x.png").is_file());
    assert_eq!(info["NSAccentColorName"].as_string(), Some("Accent"));
    assert_eq!(
        info["NSWidgetBackgroundColorName"].as_string(),
        Some("Accent")
    );
    assert!(
        fs::read_dir(app).unwrap().any(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".png"))
    );
    fs::write(set.join("icon.png"), "invalid image").unwrap();
    assert!(
        build(&proj, &[], false)["error"]
            .as_str()
            .unwrap()
            .contains("xcassets")
    );
}

#[test]
fn localized_string_tables_are_compiled_and_checked_before_writing() {
    use xapp_signer::Package;
    use xapp_signer::commands::entitlements::Stage;
    let dir = fixture();
    let root = dir.path();
    let proj = root.join("Sample.xcodeproj/project.pbxproj");
    fs::write(&proj, PBX.replace("labels.txt", "Localizable.xcstrings")).unwrap();
    let catalog = root.join("App Code/Localizable.xcstrings");
    let text = json!({"version":"1.0","sourceLanguage":"en","strings":{
        "Welcome":{"localizations":{"it":{"stringUnit":{"state":"translated","value":"Benvenuto"}}}}
    }})
    .to_string();
    fs::write(&catalog, &text).unwrap();
    let product = build(&proj, &[], true);
    let package = Package::new(product["output"].as_str().unwrap().into()).unwrap();
    let _stage = Stage(&package);
    let bundle = package.get_package_bundle().unwrap();
    for (language, expected) in [("it", "Benvenuto"), ("en", "Welcome")] {
        let path = bundle
            .bundle_dir()
            .join(format!("{language}.lproj/Localizable.strings"));
        let table = plist::Value::from_file(path)
            .unwrap()
            .into_dictionary()
            .unwrap();
        assert_eq!(table["Welcome"].as_string(), Some(expected));
    }
    fs::write(&catalog, text.replace("\"it\"", "\"../it\"")).unwrap();
    assert!(
        build(&proj, &["--plan"], true)["project"]["blockers"]
            .to_string()
            .contains("Lingua non valida")
    );
    fs::write(&catalog, text.replace("stringUnit", "variations")).unwrap();
    assert!(
        build(&proj, &[], false)["error"]
            .as_str()
            .unwrap()
            .contains("Varianti")
    );
}

#[test]
fn xcframework_selects_device_library_and_confines_paths() {
    let dir = fixture();
    let root = dir.path();
    let proj = root.join("Sample.xcodeproj/project.pbxproj");
    let project = PBX
        .replace(
            "objects = {",
            r#"objects = {
        KIT = { isa = PBXFileReference; path = Kit.xcframework; sourceTree = SOURCE_ROOT; };
        KBUILD = { isa = PBXBuildFile; fileRef = KIT; };
        LIBS = { isa = PBXFrameworksBuildPhase; files = (KBUILD,); };
    "#,
        )
        .replace(
            "buildPhases = (SRC,DATA,EMBED,);",
            "buildPhases = (SRC,DATA,EMBED,LIBS,);",
        );
    fs::write(&proj, project).unwrap();
    let lib = root.join("Kit.xcframework");
    fs::create_dir_all(lib.join("ios-arm64/Headers")).unwrap();
    fs::write(lib.join("ios-arm64/libKit.a"), b"!<arch>\n").unwrap();
    let mut device = json!({"LibraryIdentifier":"ios-arm64","SupportedArchitectures":["arm64"],"SupportedPlatform":"ios","LibraryPath":"libKit.a","HeadersPath":"Headers"});
    let mut sim = device.clone();
    sim["SupportedPlatformVariant"] = json!("simulator");
    sim["LibraryIdentifier"] = json!("ios-arm64-simulator");
    let save = |libs: Value| {
        plist::to_file_xml(lib.join("Info.plist"), &json!({"AvailableLibraries":libs})).unwrap()
    };
    save(json!([sim, device]));
    assert_eq!(
        build(&proj, &["--plan"], true)["project"]["blockers"],
        json!([])
    );
    save(json!([sim]));
    assert!(
        build(&proj, &["--plan"], false)["error"]
            .as_str()
            .unwrap()
            .contains("ARM64 per iPhone")
    );
    device["LibraryPath"] = json!("../../App Code/main.m");
    save(json!([device]));
    build(&proj, &["--plan"], false);
}

#[test]
fn json_phase_ids_resolve_ambiguous_names() {
    let dir = fixture();
    let proj = dir.path().join("Demo.xcodeproj");
    fs::create_dir(&proj).unwrap();
    let file = proj.join("project.xcproj");
    let mut project = json!({
        "localizations":{"development":"en"},"configurations":["Release"],"default-configuration":"Release",
        "build-settings":{"IPHONEOS_DEPLOYMENT_TARGET":"27.0","GENERATE_INFOPLIST_FILE":"YES","PRODUCT_BUNDLE_IDENTIFIER":"org.example.demo"},
        "files":[{"path":"App Code/main.m","target-membership":["Demo/compile-sources"]},
          {"path":"App Code/labels.txt","target-membership":["id:333333333333333333333333"]}],
        "targets":[{"name":"Demo","id":"111111111111111111111111","product-type":"application",
          "build-phases":["compile-sources",{"kind":"resources","id":"222222222222222222222222"},{"kind":"resources","id":"333333333333333333333333"}]}]
    });
    fs::write(&file, project.to_string()).unwrap();
    assert_eq!(
        build(&file, &["--plan"], true)["project"]["blockers"],
        json!([])
    );
    project["files"][1]["target-membership"][0] = json!("Demo/resources");
    fs::write(&file, project.to_string()).unwrap();
    assert!(
        build(&file, &["--plan"], false)["error"]
            .as_str()
            .unwrap()
            .contains("ambigua")
    );
}

const SWIFTPM_JSON: &str = include_str!("fixtures/swiftpm.xcproj");

/// Both Xcode readers must link the real SwiftPM archive, not just recognize its metadata.
#[test]
fn swiftpm_products_build_for_classic_and_json_projects() {
    let dir = fixture();
    let root = dir.path();
    let classic = root.join("Sample.xcodeproj");
    let modern = root.join("Modern.xcodeproj");
    fs::create_dir(&modern).unwrap();
    fs::write(modern.join("project.xcproj"), SWIFTPM_JSON).unwrap();
    let pbx = PBX
        .replace(
            "objects = {",
            r#"objects = {
        REF={isa=XCLocalSwiftPackageReference; relativePath=Packages/CounterKit;traits=(Telemetry,);};
        PRODUCT={isa=XCSwiftPackageProductDependency; package=REF; productName=CounterLib;};
        LINK={isa=PBXBuildFile; productRef=PRODUCT;};
        LIBS={isa=PBXFrameworksBuildPhase;files=(LINK,);};
    "#,
        )
        .replace("mainGroup = G;", "mainGroup = G; packageReferences=(REF,);")
        .replace(
            "buildPhases = (SRC,DATA,EMBED,);",
            "buildPhases=(SRC,DATA,EMBED,LIBS,); packageProductDependencies=(PRODUCT,);",
        );
    let pbx = pbx
        .replace(
            "buildPhases = (); fileSystemSynchronizedGroups",
            "buildPhases = (LIBS,); fileSystemSynchronizedGroups",
        )
        .replace(
            "CLANG_ENABLE_OBJC_ARC = YES;",
            "CLANG_ENABLE_OBJC_ARC = YES; CLANG_ENABLE_MODULES = YES;",
        );
    fs::write(classic.join("project.pbxproj"), pbx).unwrap();
    fs::write(
        root.join("Widget/entry.c"),
        "#include <Counter.h>\nint main(void){return counter();}",
    )
    .unwrap();
    let package = root.join("Packages/CounterKit");
    let source = package.join("Sources/Counter");
    fs::create_dir_all(source.join("Public")).unwrap();
    let manifest = package.join("Package.swift");
    fs::write(&manifest, "fatalError()").unwrap();
    for project in [&classic, &modern] {
        let plan = build(project, &["--plan"], true);
        assert_eq!(plan["manifestEvaluated"], false);
        assert_eq!(plan["needsSwiftPM"], true);
        assert_eq!(plan["project"]["blockers"], json!([]));
        let deps = plan["project"]["app"]["packages"].as_array().unwrap();
        assert_eq!(deps.len(), 1);
        assert_eq!(deps[0]["identity"], "counterkit");
        assert_eq!(deps[0]["product"], "CounterLib");
        if project == &classic {
            assert_eq!(deps[0]["traits"], json!(["Telemetry"]));
        }
    }
    fs::write(
        &manifest,
        r#"// swift-tools-version: 6.1
import PackageDescription
let package = Package(name: "CounterKit", products: [
    .library(name: "CounterLib", targets: ["Counter"])
], traits: ["Telemetry"], targets: [
    .target(name: "Counter", dependencies: ["MathCore"], publicHeadersPath: "Public"),
    .target(name: "MathCore")
])
"#,
    )
    .unwrap();
    let math = package.join("Sources/MathCore");
    fs::create_dir_all(math.join("include")).unwrap();
    fs::write(math.join("include/MathCore.h"), "int next(int x);").unwrap();
    fs::write(math.join("math.c"), "int next(int x){return x+1;}").unwrap();
    fs::write(source.join("Public/Counter.h"), "int counter(void);").unwrap();
    fs::write(
        source.join("counter.c"),
        "#include <MathCore.h>\nint counter(void){return next(4);}",
    )
    .unwrap();
    for project in [&classic, &modern] {
        let import = if project == &classic {
            "@import Counter;"
        } else {
            "#include <Counter.h>"
        };
        fs::write(
            root.join("App Code/main.m"),
            format!("{import}\nint main(void){{return counter();}}"),
        )
        .unwrap();
        let result = build(project, &["--ios-version", "27.0"], true);
        assert_eq!(result["ipa"], true);
    }
    assert!(!package.join(".build").exists());
    fs::write(math.join("math.c"), "int wrong(void){return 1;}").unwrap();
    assert!(
        build(&modern, &[], false)["error"]
            .as_str()
            .unwrap()
            .contains("_next")
    );
}

#[test]
fn swiftpm_remote_constraints_and_workspace_lock_are_planned_offline() {
    let dir = fixture();
    let root = dir.path();
    let file = root.join("Sample.xcodeproj/project.pbxproj");
    let workspace = root.join("Example.xcworkspace");
    let lock = workspace.join("xcshareddata/swiftpm/Package.resolved");
    fs::create_dir_all(lock.parent().unwrap()).unwrap();
    fs::write(&lock, r#"{"version":2,"pins":[]}"#).unwrap();
    let pbx=PBX.replace("objects = {",r#"objects = {
        REF={isa=XCRemoteSwiftPackageReference; repositoryURL="https://example.invalid/Unused.git"; requirement={kind=upToNextMajorVersion; minimumVersion=1.0.0;};};
        PRODUCT={isa=XCSwiftPackageProductDependency;package=REF;productName=Desktop;};
    "#).replace("buildConfigurationList = HC;", "buildConfigurationList = HC; packageProductDependencies=(PRODUCT,);");
    fs::write(&file, &pbx).unwrap();
    let old = build(&workspace, &["--plan"], true);
    assert_eq!(old["project"]["package_lock"], lock.to_str().unwrap());
    let json = root.join("New.xcodeproj");
    fs::create_dir(&json).unwrap();
    let modern = SWIFTPM_JSON
        .replace("\"ios\"", "\"tvos\"")
        .replace("\"macos\"", "\"ios\"");
    fs::write(json.join("project.xcproj"), &modern).unwrap();
    let new = build(&json, &["--plan"], true);
    let products = &new["project"]["app"]["packages"];
    assert_eq!(products, &old["project"]["app"]["packages"]);
    assert_eq!(
        products[0]["source"]["remote"]["requirement"]["major"],
        "1.0.0"
    );
    fs::write(&file, pbx.replace("https://", "file://")).unwrap();
    build(&workspace, &["--plan"], false);
    fs::write(
        json.join("project.xcproj"),
        modern.replace("Unused.git", "Else.git"),
    )
    .unwrap();
    build(&json, &["--plan"], false);
}

#[test]
fn external_dynamic_framework_is_linked_and_embedded() {
    use xapp_signer::{Package, commands::entitlements::Stage};
    let temp = fixture();
    let root = temp.path();
    let lib = root.join("Kit.xcodeproj");
    fs::create_dir(&lib).unwrap();
    fs::write(root.join("kit.c"), "int answer(void){return 42;}").unwrap();
    fs::write(lib.join("project.pbxproj"),r#"{
      rootObject=ROOT; objects={
        ROOT={isa=PBXProject;targets=(K,);};
        K={isa=PBXNativeTarget;name=Kit;productType=com.apple.product-type.framework;productReference=KP;buildPhases=(S,);buildConfigurationList=C;};
        C={isa=XCConfigurationList;buildConfigurations=(R,);};
        R={isa=XCBuildConfiguration;name=Release;buildSettings={GENERATE_INFOPLIST_FILE=YES;PRODUCT_BUNDLE_IDENTIFIER=org.example.kit;IPHONEOS_DEPLOYMENT_TARGET=16.0;};};
        S={isa=PBXSourcesBuildPhase;files=(F,);};
        F={isa=PBXBuildFile;fileRef=SRC;};
        SRC={isa=PBXFileReference;path=kit.c;sourceTree=SOURCE_ROOT;};
        KP={isa=PBXFileReference;path=Kit.framework;sourceTree=BUILT_PRODUCTS_DIR;};
      };
    }"#).unwrap();
    fs::write(
        root.join("App Code/main.m"),
        "extern int answer(void); int main(void){return answer();}",
    )
    .unwrap();
    let file = root.join("Sample.xcodeproj/project.pbxproj");
    let pbx = PBX
        .replace(
            "objects = {",
            r#"objects = {
        REF={isa=PBXFileReference;path=Kit.xcodeproj;sourceTree=SOURCE_ROOT;};
        TP={isa=PBXContainerItemProxy;containerPortal=REF;remoteGlobalIDString=K;};
        RP={isa=PBXContainerItemProxy;containerPortal=REF;remoteGlobalIDString=KP;};
        DEP={isa=PBXTargetDependency;targetProxy=TP;};
        PROXY={isa=PBXReferenceProxy;remoteRef=RP;path=Kit.framework;};
        BF={isa=PBXBuildFile;fileRef=PROXY;};
        LINK={isa=PBXFrameworksBuildPhase;files=(BF,);};
        COPY={isa=PBXCopyFilesBuildPhase;dstSubfolderSpec=10;files=(BF,);};
    "#,
        )
        .replace("SRC,DATA,", "SRC,LINK,COPY,DATA,")
        .replace("(D,);", "(D,DEP,);");
    fs::write(&file, &pbx).unwrap();
    let plan = build(&file, &["--plan"], true);
    assert_eq!(plan["project"]["dynamic_frameworks"][0]["name"], "Kit");
    let ipa = build(&file, &[], true);
    let package = Package::new(ipa["output"].as_str().unwrap().into()).unwrap();
    let _stage = Stage(&package);
    let bundle = package.get_package_bundle().unwrap();
    let path = bundle.bundle_dir().join("Frameworks/Kit.framework");
    let data = fs::read(path.join("Kit")).unwrap();
    assert_eq!(
        goblin::mach::MachO::parse(&data, 0).unwrap().name,
        Some("@rpath/Kit.framework/Kit")
    );
    // Reuse the real dylib as the device slice of a prebuilt XCFramework.
    let kit = root.join("Kit.xcframework");
    let slice = kit.join("ios-arm64/Kit.framework");
    fs::create_dir_all(&slice).unwrap();
    for entry in ["Kit", "Info.plist"] {
        fs::copy(path.join(entry), slice.join(entry)).unwrap();
    }
    plist::to_file_xml(kit.join("Info.plist"),&json!({"AvailableLibraries":[{
        "SupportedPlatform":"ios","SupportedArchitectures":["arm64"],"LibraryIdentifier":"ios-arm64","LibraryPath":"Kit.framework"
    }]})).unwrap();
    let prebuilt = pbx
        .replace(
            "isa=PBXReferenceProxy;remoteRef=RP;path=Kit.framework;",
            "isa=PBXFileReference;path=Kit.xcframework;sourceTree=SOURCE_ROOT;",
        )
        .replace("(D,DEP,);", "(D,);");
    fs::write(&file, prebuilt).unwrap();
    let second = build(&file, &[], true);
    let package2 = Package::new(second["output"].as_str().unwrap().into()).unwrap();
    let _stage2 = Stage(&package2);
    let app = package2.get_package_bundle().unwrap();
    assert_eq!(
        fs::read(app.bundle_dir().join("Frameworks/Kit.framework/Kit")).unwrap(),
        data
    );
    // A device-only XCFramework may still use the fat Mach-O container.
    let mut universal = [
        0xcafebabeu32,
        1,
        goblin::mach::cputype::CPU_TYPE_ARM64,
        0,
        16384,
        data.len() as u32,
        14,
    ]
    .into_iter()
    .flat_map(u32::to_be_bytes)
    .collect::<Vec<_>>();
    universal.resize(16384, 0);
    universal.extend_from_slice(&data);
    fs::write(slice.join("Kit"), &universal).unwrap();
    let fat = build(&file, &[], true);
    let package_fat = Package::new(fat["output"].as_str().unwrap().into()).unwrap();
    let _stage_fat = Stage(&package_fat);
    let host = package_fat.get_package_bundle().unwrap();
    assert_eq!(
        fs::read(host.bundle_dir().join("Frameworks/Kit.framework/Kit")).unwrap(),
        data
    );
    assert_eq!(fs::read(slice.join("Kit")).unwrap(), universal);
    fs::write(slice.join("Kit"), &data).unwrap();
    let pkg = root.join("BinaryKit");
    fs::create_dir_all(pkg.join("Kit.xcframework/ios-arm64/Kit.framework")).unwrap();
    for file in [
        "Info.plist",
        "ios-arm64/Kit.framework/Kit",
        "ios-arm64/Kit.framework/Info.plist",
    ] {
        fs::copy(kit.join(file), pkg.join("Kit.xcframework").join(file)).unwrap();
    }
    fs::write(
        pkg.join("Package.swift"),
        r#"// swift-tools-version: 6.1
import PackageDescription
let package = Package(name: "BinaryKit", products: [
    .library(name: "BinaryKit", targets: ["Kit"])
], targets: [.binaryTarget(name: "Kit", path: "Kit.xcframework")])
"#,
    )
    .unwrap();
    let client = root.join("Client.xcodeproj");
    fs::create_dir(&client).unwrap();
    let spec = SWIFTPM_JSON
        .replace("Packages/CounterKit", "BinaryKit")
        .replace("CounterKit", "BinaryKit")
        .replace("CounterLib", "BinaryKit");
    fs::write(client.join("project.xcproj"), spec).unwrap();
    let third = build(&client, &[], true);
    let package3 = Package::new(third["output"].as_str().unwrap().into()).unwrap();
    let _stage3 = Stage(&package3);
    let app3 = package3.get_package_bundle().unwrap();
    assert_eq!(
        fs::read(app3.bundle_dir().join("Frameworks/Kit.framework/Kit")).unwrap(),
        data
    );
    fs::write(slice.join("Kit"), b"invalid").unwrap();
    assert!(
        build(&file, &["--plan"], false)["error"]
            .as_str()
            .unwrap()
            .contains("dinamica ARM64")
    );
    fs::write(&file, pbx.replace("LINK,COPY,", "LINK,")).unwrap();
    assert!(
        build(&file, &["--plan"], true)["project"]["blockers"]
            .to_string()
            .contains("incorpora")
    );
}

#[test]
fn xtool_plans_device_icons_and_reports_missing_resource_tools() {
    let dir = fixture();
    let root = dir.path();
    fs::write(root.join("Package.swift"), "fatalError()").unwrap();
    let file = root.join("xtool.yml");
    image::RgbImage::new(1024, 1024)
        .save(root.join("Logo.png"))
        .unwrap();
    let mut names = vec![];
    for ext in ["storyboard", "xib", "xcdatamodel", "metal", "mlmodel"] {
        let name = format!("Device.{ext}");
        fs::write(root.join(&name), "uncompiled").unwrap();
        names.push(name);
    }
    fs::write(
        &file,
        format!(
            "version: 1\nproduct: Demo\norgID: org.example\niconPath: Logo.png\nresources: [{}]\n",
            names.join(", ")
        ),
    )
    .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xapp-signer"));
    let keys = [
        "XAPP_IBTOOL",
        "XAPP_MOMC",
        "XAPP_COREMLC",
        "XAPP_METAL",
        "XAPP_METALLIB",
    ];
    for key in keys {
        cmd.env(key, root.join("missing-tool"));
    }
    let output = cmd
        .arg("build")
        .arg(&file)
        .args(["--plan", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        data["project"]["app"]["icon"],
        root.join("Logo.png").to_str().unwrap()
    );
    for key in keys {
        assert!(data["project"]["blockers"].to_string().contains(key));
    }
    let summary = xcode::summary(&BuildArgs {
        project: file.clone(),
        ..Default::default()
    })
    .unwrap();
    for name in names {
        assert!(
            summary
                .lines()
                .any(|line| line.starts_with("Risorsa da compilare") && line.ends_with(&name))
        );
    }
    image::RgbImage::new(32, 32)
        .save(root.join("Logo.png"))
        .unwrap();
    assert!(
        build(&file, &["--plan"], false)["error"]
            .as_str()
            .unwrap()
            .contains("1024")
    );
}

#[test]
fn compiled_resource_directories_remain_intact_in_the_ipa() {
    use xapp_signer::{Package, commands::entitlements::Stage};
    let temp = fixture();
    let root = temp.path();
    let names = [
        "Main.storyboardc",
        "View.nib",
        "Data.momd",
        "Model.mlmodelc",
    ];
    for name in names {
        let folder = root.join("Widget").join(name);
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("part"), name).unwrap();
    }
    let version = root.join("Widget/Tasks.xcdatamodeld/Tasks.xcdatamodel");
    fs::create_dir_all(&version).unwrap();
    fs::write(
        version.join("contents"),
        r#"<model><entity name="Task"><attribute name="done" attributeType="Boolean"/></entity></model>"#,
    )
    .unwrap();
    let model = include_bytes!("../../../../xcoreml/src/Activation.mlmodel");
    fs::write(root.join("Widget/Activation.mlmodel"), model).unwrap();
    let source = root.join("Widget/Packaged.mlpackage");
    fs::create_dir_all(source.join("Data/com.apple.CoreML")).unwrap();
    fs::write(source.join("Data/com.apple.CoreML/model.mlmodel"), model).unwrap();
    fs::write(
        source.join("Manifest.json"),
        r#"{"rootModelIdentifier":"model","itemInfoEntries":{"model":{"path":"com.apple.CoreML/model.mlmodel"}}}"#,
    )
    .unwrap();
    let ipa = build(&root.join("Sample.xcodeproj"), &[], true);
    let package = Package::new(ipa["output"].as_str().unwrap().into()).unwrap();
    let _stage = Stage(&package);
    let bundle = package.get_package_bundle().unwrap();
    let compiled = bundle
        .bundle_dir()
        .join("PlugIns/ProgressWidget.appex/Activation.mlmodelc");
    let data = compiled.with_file_name("Tasks.momd");
    let info = plist::Value::from_file(data.join("VersionInfo.plist")).unwrap();
    assert!(
        info.as_dictionary()
            .unwrap()
            .contains_key("NSManagedObjectModel_VersionHashes")
    );
    let archive = plist::Value::from_file(data.join("Tasks.mom")).unwrap();
    assert_eq!(
        archive.as_dictionary().unwrap()["$archiver"].as_string(),
        Some("NSKeyedArchiver")
    );
    let packaged = compiled.with_file_name("Packaged.mlmodelc");
    for file in [
        "coremldata.bin",
        "analytics/coremldata.bin",
        "metadata.json",
        "model.mil",
    ] {
        assert_eq!(
            fs::read(compiled.join(file)).unwrap(),
            fs::read(packaged.join(file)).unwrap()
        );
    }
    assert!(
        fs::read_to_string(compiled.join("model.mil"))
            .unwrap()
            .contains("relu(x = values)")
    );
    for name in names {
        assert_eq!(
            fs::read_to_string(
                bundle
                    .bundle_dir()
                    .join("PlugIns/ProgressWidget.appex")
                    .join(name)
                    .join("part")
            )
            .unwrap(),
            name
        );
    }
}

#[test]
fn json_remote_target_and_product_use_distinct_object_ids() {
    let dir = fixture();
    let root = dir.path();
    let kit = root.join("Kit.xcodeproj");
    let app = root.join("Client.xcodeproj");
    fs::create_dir(&kit).unwrap();
    fs::create_dir(&app).unwrap();
    let mut library = json!({
        "localizations":{"development":"en"},"configurations":["Release"],"default-configuration":"Release",
        "build-settings":{"IPHONEOS_DEPLOYMENT_TARGET":"27.0","GENERATE_INFOPLIST_FILE":"YES","PRODUCT_BUNDLE_IDENTIFIER":"org.example.kit"},
        "files":[{"path":"api.c","target-membership":["Kit/compile-sources"]},{"path":"<PRODUCTS>/Kit.framework","id":"111111111111111111111111"}],
        "targets":[{"name":"Kit","id":"222222222222222222222222","product-type":"framework","product":"Kit.framework","build-phases":["compile-sources"]}]
    });
    let client = json!({
        "localizations":{"development":"en"},"configurations":["Release"],"default-configuration":"Release",
        "build-settings":{"IPHONEOS_DEPLOYMENT_TARGET":"27.0","GENERATE_INFOPLIST_FILE":"YES","PRODUCT_BUNDLE_IDENTIFIER":"org.example.host"},
        "files":[{"path":"Kit.xcodeproj","id":"333333333333333333333333"},{"path":"entry.c","target-membership":["Host/compile-sources"]}],
        "imported-products":[{"name":"Kit.framework","project":"id:333333333333333333333333","target":"Kit","product-id":"111111111111111111111111","target-membership":["Host/frameworks","Host/copy/Embed"]}],
        "targets":[{"name":"Host","product-type":"application","dependencies":[{"kind":"remoteTarget","project":"Kit.xcodeproj","target":"Kit","target-id":"222222222222222222222222"}],
            "build-phases":["compile-sources","frameworks",{"kind":"copy","name":"Embed","bundle-base-path":"frameworks-directory"}]}]
    });
    fs::write(kit.join("project.xcproj"), library.to_string()).unwrap();
    fs::write(app.join("project.xcproj"), client.to_string()).unwrap();
    fs::write(root.join("api.c"), "int answer(void){return 42;}").unwrap();
    fs::write(
        root.join("entry.c"),
        "int answer(void); int main(void){return answer();}",
    )
    .unwrap();
    assert_eq!(build(&app, &[], true)["ipa"], true);
    for (field, idx) in [("targets", 0), ("files", 1)] {
        let id = library[field][idx]["id"].take();
        library[field][idx]["id"] = json!("FFFFFFFFFFFFFFFFFFFFFFFF");
        fs::write(kit.join("project.xcproj"), library.to_string()).unwrap();
        assert!(
            build(&app, &["--plan"], false)["error"]
                .as_str()
                .unwrap()
                .contains("Prodotto esterno assente")
        );
        library[field][idx]["id"] = id;
    }
}

#[test]
fn json_script_paths_are_planned_without_running_the_shell() {
    let dir = fixture();
    let file = dir.path().join("Sample.xcodeproj/project.xcproj");
    fs::remove_file(dir.path().join("Sample.xcodeproj/project.pbxproj")).unwrap();
    let project = json!({
        "localizations":{"development":"en"},"configurations":["Release"],"default-configuration":"Release",
        "build-settings":{"IPHONEOS_DEPLOYMENT_TARGET":"27.0","GENERATE_INFOPLIST_FILE":"YES","PRODUCT_BUNDLE_IDENTIFIER":"org.example.script"},
        "files":[{"path":"App Code/main.m","target-membership":["Host/compile-sources"]}],
        "targets":[{"name":"Host","product-type":"application","build-phases":["compile-sources",{"kind":"script","shell":"/bin/sh","name":"Metadata","script":["set -e","touch unexpected"],"input-paths":["$(SRCROOT)/App Code/main.m"],"output-paths":["$(TARGET_BUILD_DIR)/$(WRAPPER_NAME)/metadata.txt"]}]}]
    });
    fs::write(&file, project.to_string()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xapp-signer"))
        .arg("build")
        .arg(&file)
        .args(["--plan", "--json"])
        .env_remove("XAPP_BUILD_SHELL")
        .output()
        .unwrap();
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        data["project"]["blockers"]
            .to_string()
            .contains("XAPP_BUILD_SHELL")
    );
    let script = &data["project"]["app"]["scripts"][0];
    assert_eq!(script["name"], "Metadata");
    assert_eq!(script["after"], true);
    assert_eq!(script["inputs"][0], "$(SRCROOT)/App Code/main.m");
    assert_eq!(
        script["outputs"][0],
        "$(TARGET_BUILD_DIR)/$(WRAPPER_NAME)/metadata.txt"
    );
    assert!(!dir.path().join("unexpected").exists());
}

#[test]
fn xcode_build_plugin_is_scoped_to_its_swift_consumer_without_running_the_manifest() {
    let dir = fixture();
    let root = dir.path();
    fs::create_dir(root.join("Codegen")).unwrap();
    fs::write(root.join("Codegen/Package.swift"), "fatalError()").unwrap();
    fs::write(
        root.join("Client.swift"),
        "@main struct Client { static func main() {} }",
    )
    .unwrap();
    fs::create_dir(root.join("Client.xcodeproj")).unwrap();
    let file = root.join("Client.xcodeproj/project.xcproj");
    let mut spec = json!({
        "localizations":{"development":"en"},"configurations":["Release"],"default-configuration":"Release",
        "build-settings":{"IPHONEOS_DEPLOYMENT_TARGET":"27.0","GENERATE_INFOPLIST_FILE":"YES","PRODUCT_BUNDLE_IDENTIFIER":"org.example.client"},
        "packages":[{"kind":"local","path":"Codegen","traits":[]}],
        "files":[{"path":"Client.swift","target-membership":["Client/compile-sources"]}],
        "targets":[{"name":"Client","product-type":"application","build-phases":["compile-sources"],
          "dependencies":[{"kind":"package","package":"Codegen","product-name":"Labels","product-type":"build-tool-plugin"}]}]
    });
    fs::write(&file, spec.to_string()).unwrap();
    let plan = build(&file, &["--plan"], true);
    assert_eq!(plan["manifestEvaluated"], false);
    assert_eq!(plan["project"]["blockers"], json!([]));
    let dep = &plan["project"]["app"]["packages"][0];
    assert_eq!(dep["plugin"], true);
    assert_eq!(dep["traits"], json!([]));
    assert_eq!(dep["product"], "Labels");
    let summary = xcode::summary(&BuildArgs {
        project: file.clone(),
        ..Default::default()
    })
    .unwrap();
    assert!(summary.contains("Plugin SwiftPM  /  codegen  ·  Labels"));
    assert!(summary.contains("SDK iPhoneOS"));
    spec["build-settings"]["MACOSX_DEPLOYMENT_TARGET"] = json!("13.0");
    fs::write(&file, spec.to_string()).unwrap();
    let desktop = xcode::summary(&BuildArgs {
        project: file.clone(),
        triple: Some("arm64-apple-macosx13.0".into()),
        ..Default::default()
    })
    .unwrap();
    assert!(desktop.contains("SDK MacOSX"));
    assert!(!desktop.contains("SDK iPhoneOS"));
    spec["targets"][0]["id"] = json!("CLIENT_ID");
    spec["files"]
        .as_array_mut()
        .unwrap()
        .push(json!({"path":"App Code/main.m","target-membership":["Client/compile-sources"]}));
    spec["build-settings"]["HEADER_SEARCH_PATHS"] = json!("Widget");
    let schemes = root.join("Client.xcodeproj/xcshareddata/xcschemes");
    fs::create_dir_all(&schemes).unwrap();
    fs::write(schemes.join("Run.xcscheme"),r#"<Scheme><LaunchAction buildConfiguration="Release"><BuildableProductRunnable><BuildableReference BlueprintIdentifier="CLIENT_ID" ReferencedContainer="container:Client.xcodeproj"/></BuildableProductRunnable></LaunchAction></Scheme>"#).unwrap();
    fs::write(&file, spec.to_string()).unwrap();
    let mixed = build(&file, &["--plan", "--scheme", "Run"], true);
    assert_eq!(mixed["project"]["blockers"], json!([]));
    assert_eq!(
        mixed["project"]["app"]["sources"].as_array().unwrap().len(),
        2
    );
    spec["files"].as_array_mut().unwrap().pop();
    spec["files"][0]["path"] = json!("App Code/main.m");
    fs::write(&file, spec.to_string()).unwrap();
    assert!(
        build(&file, &["--plan"], true)["project"]["blockers"]
            .to_string()
            .contains("@main")
    );
}

#[test]
fn scheme_resolves_workspace_owner_and_manifest_override() {
    let dir = fixture();
    let root = dir.path();
    let schemes = root.join("Example.xcworkspace/xcshareddata/xcschemes");
    fs::create_dir_all(&schemes).unwrap();
    let xml = r#"<Scheme><BuildAction><BuildActionEntries><BuildActionEntry buildForRunning="YES"><BuildableReference BlueprintIdentifier="HOST" ReferencedContainer="container:Sample.xcodeproj"/></BuildActionEntry></BuildActionEntries></BuildAction><LaunchAction buildConfiguration="Release"/></Scheme>"#;
    fs::write(schemes.join("Daily.xcscheme"), xml).unwrap();
    let ws = root.join("Example.xcworkspace");
    let plan = build(&ws, &["--plan"], true);
    assert_eq!(plan["project"]["app"]["name"], "Example");
    fs::write(schemes.join("Other.xcscheme"), xml.replace("HOST", "EXT")).unwrap();
    assert!(
        build(&ws, &["--plan"], false)["error"]
            .as_str()
            .unwrap()
            .contains("--scheme")
    );
    let yaml = root.join("xtool.yml");
    fs::write(
        &yaml,
        "version: 1\nproject: Example.xcworkspace\nscheme: Other\n",
    )
    .unwrap();
    build(&yaml, &["--plan"], false);
    assert_eq!(build(&yaml, &["--plan", "--scheme", "Daily"], true), plan);
    build(&ws, &["--plan", "--scheme", "../Daily"], false);
    build(
        &ws,
        &["--plan", "--scheme", "Daily", "--target", "Wrong"],
        false,
    );
}

#[test]
fn triples_select_macho_platform_architecture_and_output() {
    use goblin::mach::{MachO, cputype, load_command::*};
    let d = fixture();
    let root = d.path();
    let project = root.join("Sample.xcodeproj");
    let path = project.join("project.pbxproj");
    fs::write(&path, PBX.replace("main.m", "main.c")).unwrap();
    fs::write(root.join("App Code/main.c"), "int main(void){return 0;}").unwrap();
    for (triple, cpu, platform) in [
        ("arm64-apple-ios17.2", cputype::CPU_TYPE_ARM64, PLATFORM_IOS),
        (
            "arm64-apple-ios17.2-simulator",
            cputype::CPU_TYPE_ARM64,
            PLATFORM_IOSSIMULATOR,
        ),
        (
            "x86_64-apple-ios17.2-simulator",
            cputype::CPU_TYPE_X86_64,
            PLATFORM_IOSSIMULATOR,
        ),
    ] {
        let output = root.join(format!("{triple}.app"));
        build(
            &project,
            &["--triple", triple, "--output", output.to_str().unwrap()],
            true,
        );
        let bytes = fs::read(output.join("Example")).unwrap();
        let binary = MachO::parse(&bytes, 0).unwrap();
        assert_eq!(binary.header.cputype, cpu);
        assert!(binary.load_commands.iter().any(|c|matches!(&c.command,CommandVariant::BuildVersion(v) if v.platform==platform && v.minos==0x110200)));
    }
    for triple in [
        "x86_64-apple-ios17",
        "arm64-apple-ios17-watch",
        "arm64-apple-ios17.1.1.1",
    ] {
        build(&project, &["--plan", "--triple", triple], false);
    }
    build(
        &project,
        &[
            "--plan",
            "--triple",
            "arm64-apple-ios17",
            "--ios-version",
            "16",
        ],
        false,
    );
    build(&project, &["--triple", "arm64-apple-ios-simulator"], false);
}

#[test]
fn macos_storyboard_and_empty_desktop_catalog_publish() {
    let dir = fixture();
    let root = dir.path();
    fs::create_dir_all(root.join("usr/lib")).unwrap();
    fs::write(
        root.join("SDKSettings.json"),
        r#"{"CanonicalName":"macosx14.0","Version":"14.0"}"#,
    )
    .unwrap();
    fs::write(root.join("usr/lib/libSystem.tbd"), "--- !tapi-tbd\ntbd-version: 4\ntargets: [ arm64-macos, x86_64-macos ]\ninstall-name: '/usr/lib/libSystem.B.dylib'\nexports:\n  - targets: [ arm64-macos, x86_64-macos ]\n    symbols: [ dyld_stub_binder ]\n...\n").unwrap();
    fs::write(root.join("App Code/main.c"), "int main(void){return 0;}").unwrap();
    let project = root.join("Sample.xcodeproj");
    let pbx = PBX.replace("objects = {", r#"objects = {
        ASSET = { isa = PBXFileReference; path = "App Code/Assets.xcassets"; sourceTree = SOURCE_ROOT; };
        CAT = { isa = PBXBuildFile; fileRef = ASSET; };
        BOARD = { isa = PBXFileReference; path = "App Code/Base.lproj/Main.storyboard"; sourceTree = SOURCE_ROOT; };
        IBFILE = { isa = PBXBuildFile; fileRef = BOARD; };
    "#).replace("main.m", "main.c")
        .replace("SDKROOT = iphoneos", "SDKROOT = macosx")
        .replace("IPHONEOS_DEPLOYMENT_TARGET", "MACOSX_DEPLOYMENT_TARGET")
        .replace("SRC,DATA,EMBED,", "SRC,DATA,")
        .replace("dependencies = (D,);", "dependencies = ();")
        .replace("files = (RES,);", "files = (RES,CAT,IBFILE,);")
        .replace("GENERATE_INFOPLIST_FILE = YES;", "GENERATE_INFOPLIST_FILE = YES; INFOPLIST_KEY_NSMainStoryboardFile = Main;");
    fs::write(project.join("project.pbxproj"), pbx).unwrap();
    let base = root.join("App Code/Base.lproj");
    fs::create_dir_all(&base).unwrap();
    fs::write(
        base.join("Main.storyboard"),
        include_str!("fixtures/macos/StoryboardApp/Base.lproj/Main.storyboard"),
    )
    .unwrap();
    let catalog = root.join("App Code/Assets.xcassets");
    let mip = catalog.join("Standalone.mipmapset");
    fs::create_dir_all(&mip).unwrap();
    fs::write(
        catalog.join("Contents.json"),
        r#"{"info":{"version":1,"author":"xcode"}}"#,
    )
    .unwrap();
    fs::write(mip.join("Contents.json"), r#"{"levels":[{"filename":"base.png","mipmap-level":"base"}],"info":{"version":1,"author":"xcode"}}"#).unwrap();
    image::RgbImage::from_pixel(8, 8, image::Rgb([17u8, 120, 190]))
        .save(mip.join("base.png"))
        .unwrap();
    let app = root.join("Storyboard.app");
    build(
        &project,
        &[
            "--triple",
            "universal-apple-macosx13.0",
            "--sdk",
            root.to_str().unwrap(),
            "--output",
            app.to_str().unwrap(),
        ],
        true,
    );
    let resources = app.join("Contents/Resources");
    assert!(!resources.join("Assets.car").exists());
    let storyboard = resources.join("Base.lproj/Main.storyboardc");
    let info = plist::Value::from_file(storyboard.join("Info.plist")).unwrap();
    assert_eq!(
        info.as_dictionary().unwrap()["NSStoryboardVersion"].as_signed_integer(),
        Some(1)
    );
    assert!(
        storyboard
            .join("NSWindowController-Win-Ct-a01.nib")
            .is_file()
    );
    assert!(
        fs::read(storyboard.join("MainMenu.nib"))
            .unwrap()
            .starts_with(b"NIBArchive")
    );
}

#[test]
fn macos_project_triples_publish_desktop_layout() {
    let dir = fixture();
    let root = dir.path();
    fs::create_dir_all(root.join("usr/lib")).unwrap();
    fs::write(
        root.join("SDKSettings.json"),
        r#"{"CanonicalName":"macosx14.0","Version":"14.0"}"#,
    )
    .unwrap();
    fs::write(root.join("usr/lib/libSystem.tbd"),"--- !tapi-tbd\ntbd-version: 4\ntargets: [ arm64-macos, x86_64-macos ]\ninstall-name: '/usr/lib/libSystem.B.dylib'\nexports:\n  - targets: [ arm64-macos, x86_64-macos ]\n    symbols: [ dyld_stub_binder ]\n...\n").unwrap();
    let project = root.join("Sample.xcodeproj");
    fs::write(
        project.join("project.pbxproj"),
        PBX.replace("main.m", "main.c")
            .replace("SDKROOT = iphoneos", "SDKROOT = macosx")
            .replace("IPHONEOS_DEPLOYMENT_TARGET", "MACOSX_DEPLOYMENT_TARGET")
            .replace("SRC,DATA,EMBED,", "SRC,DATA,")
            .replace("dependencies = (D,);", "dependencies = ();"),
    )
    .unwrap();
    fs::write(root.join("App Code/main.c"), "int main(void){return 0;}").unwrap();
    for arch in ["arm64", "x86_64"] {
        let dest = root.join(format!("{arch}.app"));
        build(
            &project,
            &[
                "--triple",
                &format!("{arch}-apple-macosx13.0"),
                "--sdk",
                root.to_str().unwrap(),
                "--output",
                dest.to_str().unwrap(),
            ],
            true,
        );
        assert!(dest.join("Contents/MacOS/Example").is_file());
        assert!(dest.join("Contents/Resources/labels.txt").is_file());
        let info = plist::Value::from_file(dest.join("Contents/Info.plist")).unwrap();
        assert_eq!(
            info.as_dictionary().unwrap()["LSMinimumSystemVersion"].as_string(),
            Some("13.0")
        );
    }
    let plan = build(
        &project,
        &["--plan", "--triple", "universal-apple-macosx13.0"],
        true,
    );
    assert_eq!(plan["architectures"], json!(["arm64", "x86_64"]));
    let explicit = build(
        &project,
        &[
            "--plan",
            "--triple",
            "universal-apple-macosx",
            "--macos-version",
            "13.0",
        ],
        true,
    );
    assert_eq!(
        explicit["architecturePlans"][1]["project"]["app"]["minimum"],
        "13.0"
    );
    build(
        &project,
        &[
            "--plan",
            "--triple",
            "arm64-apple-macosx13.0",
            "--macos-version",
            "14.0",
        ],
        false,
    );
    let universal = root.join("Universal.app");
    let report = build(
        &project,
        &[
            "--triple",
            "universal-apple-macosx13.0",
            "--sdk",
            root.to_str().unwrap(),
            "--output",
            universal.to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(report["platform"], "macosx");
    assert_eq!(report["architectures"], json!(["arm64", "x86_64"]));
    let data = fs::read(universal.join("Contents/MacOS/Example")).unwrap();
    let goblin::mach::Mach::Fat(fat) = goblin::mach::Mach::parse(&data).unwrap() else {
        panic!("expected universal binary")
    };
    assert_eq!(fat.narches, 2);
    for (arch, cpu) in fat.iter_arches().zip([
        goblin::mach::cputype::CPU_TYPE_ARM64,
        goblin::mach::cputype::CPU_TYPE_X86_64,
    ]) {
        let arch = arch.unwrap();
        assert_eq!(arch.cputype, cpu);
        assert_eq!(arch.offset % (1 << arch.align), 0);
        let bin = goblin::mach::MachO::parse(arch.slice(&data), 0).unwrap();
        assert_eq!(bin.header.cputype, cpu);
    }
    let signed = root.join("Signed.app");
    let entitlements = root.join("Mac.entitlements");
    plist::to_file_xml(
        &entitlements,
        &json!({"com.apple.security.app-sandbox":true}),
    )
    .unwrap();
    build(
        &project,
        &[
            "--triple",
            "universal-apple-macosx13.0",
            "--sdk",
            root.to_str().unwrap(),
            "--output",
            signed.to_str().unwrap(),
            "--mac-signing",
            "ad-hoc",
            "--mac-entitlements",
            entitlements.to_str().unwrap(),
            "--mac-hardened-runtime",
        ],
        true,
    );
    xapp_signer::verify_macos_app(&signed).unwrap();
    fs::write(signed.join("Contents/Resources/labels.txt"), "modified").unwrap();
    assert!(xapp_signer::verify_macos_app(&signed).is_err());

    let team_group = "TESTTEAM01.com.example.progress";
    plist::to_file_xml(
        root.join("App Code/App.entitlements"),
        &json!({"com.apple.security.app-sandbox":true,"com.apple.security.application-groups":[team_group]}),
    )
    .unwrap();
    let plan = build(
        &project,
        &["--plan", "--triple", "arm64-apple-macosx13.0"],
        true,
    );
    assert_eq!(
        plan["project"]["app"]["entitlements"]["com.apple.security.application-groups"],
        json!([team_group])
    );
    let summary = xcode::summary(&BuildArgs {
        project: project.clone(),
        triple: Some("arm64-apple-macosx13.0".into()),
        ..Default::default()
    })
    .unwrap();
    assert!(
        summary.contains("App Groups × 1") && summary.contains("com.apple.security.app-sandbox")
    );
    let rejected = root.join("UnauthorizedTeamGroup.app");
    let result = build(
        &project,
        &[
            "--triple",
            "arm64-apple-macosx13.0",
            "--sdk",
            root.to_str().unwrap(),
            "--mac-signing",
            "ad-hoc",
            "--output",
            rejected.to_str().unwrap(),
        ],
        false,
    );
    assert!(
        result["error"]
            .as_str()
            .unwrap()
            .contains("must use the signing Apple team's identifier")
    );
    assert!(!rejected.exists());
}

#[test]
fn macos_universal_dylib_resource_bundle_and_zip() {
    let dir = fixture();
    let root = dir.path();
    fs::create_dir_all(root.join("usr/lib")).unwrap();
    fs::write(
        root.join("SDKSettings.json"),
        r#"{"CanonicalName":"macosx14.0","Version":"14.0"}"#,
    )
    .unwrap();
    fs::write(root.join("usr/lib/libSystem.tbd"), "--- !tapi-tbd\ntbd-version: 4\ntargets: [ arm64-macos, x86_64-macos ]\ninstall-name: '/usr/lib/libSystem.B.dylib'\nexports:\n  - targets: [ arm64-macos, x86_64-macos ]\n    symbols: [ dyld_stub_binder ]\n...\n").unwrap();
    fs::write(root.join("kit.c"), "int answer(void){return 42;}").unwrap();
    fs::write(
        root.join("App Code/main.c"),
        "extern int answer(void); int main(void){return answer();}",
    )
    .unwrap();
    let pbx = PBX.replace("objects = {", r#"objects = {
        KIT={isa=PBXNativeTarget;name=Kit;productType=com.apple.product-type.library.dynamic;productReference=KP;buildPhases=(KS,);buildConfigurationList=KC;};
        STATIC={isa=PBXNativeTarget;name=StaticKit;productType=com.apple.product-type.library.static;productReference=SP;buildPhases=(KS,);buildConfigurationList=KC;};
        SP={isa=PBXFileReference;path=libStaticKit.a;sourceTree=BUILT_PRODUCTS_DIR;};
        KC={isa=XCConfigurationList;buildConfigurations=(KSET,);}; KSET={isa=XCBuildConfiguration;name=Release;buildSettings={};};
        KS={isa=PBXSourcesBuildPhase;files=(KF,);}; KF={isa=PBXBuildFile;fileRef=KFILE;};
        KFILE={isa=PBXFileReference;path=kit.c;sourceTree=SOURCE_ROOT;}; KP={isa=PBXFileReference;path=libKit.dylib;sourceTree=BUILT_PRODUCTS_DIR;};
        LINK={isa=PBXFrameworksBuildPhase;files=(KL,);}; KL={isa=PBXBuildFile;fileRef=KP;};
        COPY={isa=PBXCopyFilesBuildPhase;dstSubfolderSpec=10;files=(KL,);};
        B={isa=PBXNativeTarget;name=Texts;productType=com.apple.product-type.bundle;productReference=BP;buildPhases=(BR,);buildConfigurationList=BC;};
        BC={isa=XCConfigurationList;buildConfigurations=(BSET,);}; BSET={isa=XCBuildConfiguration;name=Release;buildSettings={PRODUCT_BUNDLE_IDENTIFIER=org.example.texts;GENERATE_INFOPLIST_FILE=YES;};};
        BR={isa=PBXResourcesBuildPhase;files=(RES,);}; BP={isa=PBXFileReference;path=Texts.bundle;sourceTree=BUILT_PRODUCTS_DIR;};
        BF={isa=PBXBuildFile;fileRef=BP;}; KD={isa=PBXTargetDependency;target=KIT;}; BD={isa=PBXTargetDependency;target=B;};
    "#).replace("targets = (HOST,EXT,)", "targets = (HOST,KIT,B,STATIC,)")
        .replace("main.m", "main.c").replace("SDKROOT = iphoneos", "SDKROOT = macosx")
        .replace("IPHONEOS_DEPLOYMENT_TARGET", "MACOSX_DEPLOYMENT_TARGET")
        .replace("SRC,DATA,EMBED,", "SRC,LINK,COPY,DATA,").replace("dependencies = (D,);", "dependencies = (KD,BD,);")
        .replace("files = (RES,);", "files = (RES,BF,);");
    let project = root.join("Sample.xcodeproj");
    fs::write(project.join("project.pbxproj"), &pbx).unwrap();
    let plan = build(
        &project,
        &["--plan", "--triple", "universal-apple-macosx13.0"],
        true,
    );
    assert_eq!(plan["project"]["dynamic_libraries"][0]["name"], "Kit");
    assert_eq!(plan["project"]["resource_bundles"][0]["name"], "Texts");
    let archive = root.join("Universal.zip");
    build(
        &project,
        &[
            "--triple",
            "universal-apple-macosx13.0",
            "--sdk",
            root.to_str().unwrap(),
            "--output",
            archive.to_str().unwrap(),
        ],
        true,
    );
    let mut zip = zip::ZipArchive::new(fs::File::open(archive).unwrap()).unwrap();
    use std::io::Read;
    let mut lib = Vec::new();
    let mut entry = zip
        .by_name("Universal.app/Contents/Frameworks/libKit.dylib")
        .unwrap();
    assert_eq!(entry.unix_mode().unwrap() & 0o111, 0o111);
    entry.read_to_end(&mut lib).unwrap();
    drop(entry);
    let goblin::mach::Mach::Fat(fat) = goblin::mach::Mach::parse(&lib).unwrap() else {
        panic!("expected universal dylib")
    };
    assert_eq!(fat.narches, 2);
    for slice in fat.iter_arches() {
        let slice = slice.unwrap();
        let binary = goblin::mach::MachO::parse(slice.slice(&lib), 0).unwrap();
        assert_eq!(binary.name, Some("@rpath/libKit.dylib"));
    }
    let mut labels = String::new();
    zip.by_name("Universal.app/Contents/Resources/Texts.bundle/Contents/Resources/labels.txt")
        .unwrap()
        .read_to_string(&mut labels)
        .unwrap();
    assert_eq!(labels, "Hello");
    let static_archive = root.join("libStaticKit.a");
    let dynamic_library = root.join("libKit.dylib");
    let bundle = root.join("Texts.bundle");
    for (target, output, kind) in [
        ("StaticKit", &static_archive, "a"),
        ("Kit", &dynamic_library, "dylib"),
        ("Texts", &bundle, "bundle"),
    ] {
        let report = build(
            &project,
            &[
                "--target",
                target,
                "--triple",
                "universal-apple-macosx",
                "--macos-version",
                "13.0",
                "--sdk",
                root.to_str().unwrap(),
                "--output",
                output.to_str().unwrap(),
            ],
            true,
        );
        assert_eq!(report["kind"], kind);
        assert_eq!(report["architectures"], json!(["arm64", "x86_64"]));
    }
    assert_eq!(
        fs::read_to_string(bundle.join("Contents/Resources/labels.txt")).unwrap(),
        "Hello"
    );
    for output in [&static_archive, &dynamic_library] {
        let data = fs::read(output).unwrap();
        let goblin::mach::Mach::Fat(fat) = goblin::mach::Mach::parse(&data).unwrap() else {
            panic!("expected universal binary")
        };
        assert_eq!(fat.narches, 2);
    }
    // Use the universal static library as an external XCFramework dependency.
    // Apple-generated metadata has one macOS library with both architectures.
    let xcframework = root.join("StaticKit.xcframework");
    let mac_library = xcframework.join("macos-arm64_x86_64");
    fs::create_dir_all(mac_library.join("Headers")).unwrap();
    fs::copy(&static_archive, mac_library.join("libStaticKit.a")).unwrap();
    fs::write(mac_library.join("Headers/Kit.h"), "int answer(void);\n").unwrap();
    plist::to_file_xml(
        xcframework.join("Info.plist"),
        &json!({"AvailableLibraries":[
            {"LibraryIdentifier":"ios-arm64","SupportedArchitectures":["arm64"],"SupportedPlatform":"ios","LibraryPath":"libStaticKit.a"},
            {"LibraryIdentifier":"macos-arm64_x86_64","SupportedArchitectures":["arm64","x86_64"],"SupportedPlatform":"macos","LibraryPath":"libStaticKit.a","HeadersPath":"Headers"}
        ]}),
    )
    .unwrap();
    let external = root.join("External.xcodeproj");
    fs::create_dir(&external).unwrap();
    fs::write(
        root.join("external.c"),
        "#include \"Kit.h\"\nint main(void){return answer() == 42 ? 0 : 1;}\n",
    )
    .unwrap();
    fs::write(external.join("project.xcproj"), json!({
        "localizations":{"development":"en"},"configurations":["Release"],"default-configuration":"Release",
        "build-settings":{"MACOSX_DEPLOYMENT_TARGET":"13.0","GENERATE_INFOPLIST_FILE":"YES","PRODUCT_BUNDLE_IDENTIFIER":"org.example.external"},
        "files":[{"path":"external.c","target-membership":["External/compile-sources"]},
            {"path":"StaticKit.xcframework","target-membership":["External/frameworks"]}],
        "targets":[{"name":"External","product-type":"application","build-phases":["compile-sources","frameworks"]}]
    }).to_string()).unwrap();
    let external_app = root.join("External.app");
    let report = build(
        &external,
        &[
            "--triple",
            "universal-apple-macosx13.0",
            "--sdk",
            root.to_str().unwrap(),
            "--output",
            external_app.to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(report["architectures"], json!(["arm64", "x86_64"]));
    for plan in report["architecturePlans"].as_array().unwrap() {
        assert!(
            plan["app"]["libraries"][0]
                .as_str()
                .unwrap()
                .contains("macos-arm64_x86_64")
        );
        assert!(
            plan["app"]["include_dirs"][0]
                .as_str()
                .unwrap()
                .contains("macos-arm64_x86_64")
        );
    }
    assert!(external_app.join("Contents/MacOS/External").is_file());
    #[cfg(unix)]
    {
        // A versioned framework uses real relative links on the Linux host.
        // Reuse the same native C sources and SDK metadata to exercise staging.
        let framework_project = pbx
            .replace("com.apple.product-type.library.dynamic", "com.apple.product-type.framework")
            .replace("path=libKit.dylib", "path=Kit.framework")
            .replace("KSET={isa=XCBuildConfiguration;name=Release;buildSettings={};}", "KSET={isa=XCBuildConfiguration;name=Release;buildSettings={PRODUCT_BUNDLE_IDENTIFIER=org.example.kit;GENERATE_INFOPLIST_FILE=YES;FRAMEWORK_VERSION=B;};}");
        fs::write(project.join("project.pbxproj"), framework_project).unwrap();
        let entitlements = root.join("Mac.entitlements");
        plist::to_file_xml(
            &entitlements,
            &json!({"com.apple.security.app-sandbox":true}),
        )
        .unwrap();
        let archive = root.join("Versioned.zip");
        build(
            &project,
            &[
                "--triple",
                "universal-apple-macosx13.0",
                "--sdk",
                root.to_str().unwrap(),
                "--mac-signing",
                "ad-hoc",
                "--mac-entitlements",
                entitlements.to_str().unwrap(),
                "--output",
                archive.to_str().unwrap(),
            ],
            true,
        );
        let mut zip = zip::ZipArchive::new(fs::File::open(archive).unwrap()).unwrap();
        let prefix = "Versioned.app/Contents/Frameworks/Kit.framework";
        for (name, target) in [
            ("Versions/Current", "B"),
            ("Kit", "Versions/Current/Kit"),
            ("Resources", "Versions/Current/Resources"),
        ] {
            let mut entry = zip.by_name(&format!("{prefix}/{name}")).unwrap();
            assert_eq!(entry.unix_mode().unwrap() & 0o170000, 0o120000);
            let mut actual = String::new();
            entry.read_to_string(&mut actual).unwrap();
            assert_eq!(actual, target);
        }
        let mut binary = Vec::new();
        zip.by_name(&format!("{prefix}/Versions/B/Kit"))
            .unwrap()
            .read_to_end(&mut binary)
            .unwrap();
        let goblin::mach::Mach::Fat(fat) = goblin::mach::Mach::parse(&binary).unwrap() else {
            panic!("expected universal framework")
        };
        assert_eq!(fat.narches, 2);
        for slice in fat.iter_arches() {
            let slice = slice.unwrap();
            let macho = goblin::mach::MachO::parse(slice.slice(&binary), 0).unwrap();
            assert_eq!(macho.name, Some("@rpath/Kit.framework/Versions/B/Kit"));
        }
        fs::write(project.join("project.pbxproj"), &pbx).unwrap();
    }
    let newer_library = root.join("Newer.dylib");
    build(
        &project,
        &[
            "--target",
            "Kit",
            "--triple",
            "arm64-apple-macosx14.0",
            "--sdk",
            root.to_str().unwrap(),
            "--output",
            newer_library.to_str().unwrap(),
        ],
        true,
    );
    fs::copy(&newer_library, root.join("App Code/labels.txt")).unwrap();
    let rejected = root.join("Incompatible.app");
    let result = build(
        &project,
        &[
            "--triple",
            "arm64-apple-macosx13.0",
            "--sdk",
            root.to_str().unwrap(),
            "--output",
            rejected.to_str().unwrap(),
        ],
        false,
    );
    assert!(
        result["error"]
            .as_str()
            .unwrap()
            .contains("newer macOS deployment target than 13.0"),
        "{result}"
    );
    assert!(!rejected.exists());
}

#[test]
fn macos_json_project_embeds_and_signs_xpc_and_helpers() {
    let dir = fixture();
    let root = dir.path();
    fs::create_dir_all(root.join("usr/lib")).unwrap();
    fs::write(
        root.join("SDKSettings.json"),
        r#"{"CanonicalName":"macosx14.0","Version":"14.0"}"#,
    )
    .unwrap();
    fs::write(root.join("usr/lib/libSystem.tbd"), "--- !tapi-tbd\ntbd-version: 4\ntargets: [ arm64-macos, x86_64-macos ]\ninstall-name: '/usr/lib/libSystem.B.dylib'\nexports:\n  - targets: [ arm64-macos, x86_64-macos ]\n    symbols: [ dyld_stub_binder ]\n...\n").unwrap();
    for source in ["Host.c", "Greeting.c", "Login.c", "Helper.c"] {
        fs::write(root.join(source), "int main(void){return 0;}").unwrap();
    }
    plist::to_file_xml(
        root.join("Service.plist"),
        &json!({"XPCService":{"ServiceType":"Application"}}),
    )
    .unwrap();
    let project = root.join("NativeJSON.xcodeproj");
    fs::create_dir(&project).unwrap();
    fs::write(project.join("project.xcproj"), json!({
        "configurations":["Release"],"default-configuration":"Release",
        "localizations":{"development":"en","supported":["en"]},
        "build-settings":{"MACOSX_DEPLOYMENT_TARGET":"13.0","SDKROOT":"macosx","GENERATE_INFOPLIST_FILE":"YES"},
        "files":[
            {"path":"Host.c","target-membership":["Host/compile-sources"]},
            {"path":"Greeting.c","target-membership":["Greeting/compile-sources"]},
            {"path":"Login.c","target-membership":["Login/compile-sources"]},
            {"path":"Helper.c","target-membership":["Helper/compile-sources"]},
            {"path":"<PRODUCTS>/Greeting.xpc","target-membership":["Host/copy/Services"]},
            {"path":"<PRODUCTS>/Login.app","target-membership":["Host/copy/LoginItems"]},
            {"path":"<PRODUCTS>/Helper.app","target-membership":["Host/copy/Helpers"]}
        ],
        "targets":[
            {"name":"Host","product-type":"application","product":"Host.app","dependencies":["Greeting","Login","Helper"],"build-settings":{"PRODUCT_BUNDLE_IDENTIFIER":"org.example.host"},
             "build-phases":[{"kind":"compile-sources"},{"kind":"copy","name":"Services","bundle-base-path":"contents-directory","relative-path":"XPCServices"},{"kind":"copy","name":"LoginItems","bundle-base-path":"contents-directory","relative-path":"Library/LoginItems"},{"kind":"copy","name":"Helpers","bundle-base-path":"root","relative-path":"Contents/Helpers"}]},
            {"name":"Greeting","product-type":"xpc-service","product":"Greeting.xpc","build-settings":{"PRODUCT_BUNDLE_IDENTIFIER":"org.example.host.service","INFOPLIST_FILE":"Service.plist"},"build-phases":[{"kind":"compile-sources"}]},
            {"name":"Login","product-type":"application","product":"Login.app","build-settings":{"PRODUCT_BUNDLE_IDENTIFIER":"org.example.host.login"},"build-phases":[{"kind":"compile-sources"}]},
            {"name":"Helper","product-type":"application","product":"Helper.app","build-settings":{"PRODUCT_BUNDLE_IDENTIFIER":"org.example.host.helper"},"build-phases":[{"kind":"compile-sources"}]}
        ]
    }).to_string()).unwrap();
    let app = root.join("Host.app");
    build(
        &project,
        &[
            "--target",
            "Host",
            "--triple",
            "universal-apple-macosx13.0",
            "--sdk",
            root.to_str().unwrap(),
            "--mac-signing",
            "ad-hoc",
            "--output",
            app.to_str().unwrap(),
        ],
        true,
    );
    xapp_signer::verify_macos_app(&app).unwrap();
    for executable in [
        "XPCServices/Greeting.xpc/Contents/MacOS/Greeting",
        "Library/LoginItems/Login.app/Contents/MacOS/Login",
        "Helpers/Helper.app/Contents/MacOS/Helper",
    ] {
        assert!(app.join("Contents").join(executable).is_file());
    }
}

#[test]
fn macos_nested_helper_xpc_and_extension_are_signed() {
    let dir = fixture();
    let root = dir.path();
    fs::create_dir_all(root.join("usr/lib")).unwrap();
    fs::write(
        root.join("SDKSettings.json"),
        r#"{"CanonicalName":"macosx14.0","Version":"14.0"}"#,
    )
    .unwrap();
    fs::write(root.join("usr/lib/libSystem.tbd"), "--- !tapi-tbd\ntbd-version: 4\ntargets: [ arm64-macos, x86_64-macos ]\ninstall-name: '/usr/lib/libSystem.B.dylib'\nexports:\n  - targets: [ arm64-macos, x86_64-macos ]\n    symbols: [ dyld_stub_binder ]\n...\n").unwrap();
    for file in ["App Code/main.c", "helper.c", "service.c"] {
        fs::write(root.join(file), "int main(void){return 0;}").unwrap();
    }
    let entitlements = root.join("Nested.entitlements");
    plist::to_file_xml(
        &entitlements,
        &json!({"com.apple.security.app-sandbox":true}),
    )
    .unwrap();
    plist::to_file_xml(
        root.join("Service.plist"),
        &json!({"XPCService":{"ServiceType":"Application"}}),
    )
    .unwrap();
    let pbx = PBX.replace("objects = {", r#"objects = {
        H={isa=PBXNativeTarget;name=Helper;productType=com.apple.product-type.application;productReference=HP;buildPhases=(HS,);buildConfigurationList=HX;};
        HP={isa=PBXFileReference;path=Helper.app;sourceTree=BUILT_PRODUCTS_DIR;}; HX={isa=XCConfigurationList;buildConfigurations=(HSET,);};
        HSET={isa=XCBuildConfiguration;name=Release;buildSettings={PRODUCT_BUNDLE_IDENTIFIER=com.example.progress.helper;GENERATE_INFOPLIST_FILE=YES;INFOPLIST_KEY_LSUIElement=YES;CODE_SIGN_ENTITLEMENTS=Nested.entitlements;};};
        HS={isa=PBXSourcesBuildPhase;files=(HF,);}; HF={isa=PBXBuildFile;fileRef=HCFILE;}; HCFILE={isa=PBXFileReference;path=helper.c;sourceTree=SOURCE_ROOT;};
        SERVICE={isa=PBXNativeTarget;name=Service;productType=com.apple.product-type.xpc-service;productReference=SP;buildPhases=(SS,);buildConfigurationList=SX;};
        SP={isa=PBXFileReference;path=Service.xpc;sourceTree=BUILT_PRODUCTS_DIR;}; SX={isa=XCConfigurationList;buildConfigurations=(SSET,);};
        SSET={isa=XCBuildConfiguration;name=Release;buildSettings={PRODUCT_BUNDLE_IDENTIFIER=com.example.progress.service;INFOPLIST_FILE=Service.plist;CODE_SIGN_ENTITLEMENTS=Nested.entitlements;};};
        SS={isa=PBXSourcesBuildPhase;files=(SF,);}; SF={isa=PBXBuildFile;fileRef=SCFILE;}; SCFILE={isa=PBXFileReference;path=service.c;sourceTree=SOURCE_ROOT;};
        HD={isa=PBXTargetDependency;target=H;}; SD={isa=PBXTargetDependency;target=SERVICE;};
        HBF={isa=PBXBuildFile;fileRef=HP;}; SBF={isa=PBXBuildFile;fileRef=SP;};
        LOGIN={isa=PBXCopyFilesBuildPhase;dstSubfolderSpec=1;dstPath=Contents/Library/LoginItems;files=(HBF,);};
        XPC={isa=PBXCopyFilesBuildPhase;dstSubfolderSpec=16;dstPath="$(CONTENTS_FOLDER_PATH)/XPCServices";files=(SBF,);};
    "#).replace("targets = (HOST,EXT,)", "targets = (HOST,EXT,H,SERVICE,)")
       .replace("main.m", "main.c").replace("SDKROOT = iphoneos", "SDKROOT = macosx")
       .replace("IPHONEOS_DEPLOYMENT_TARGET", "MACOSX_DEPLOYMENT_TARGET")
       .replace("SRC,DATA,EMBED,", "SRC,DATA,EMBED,LOGIN,XPC,").replace("dependencies = (D,);", "dependencies = (D,HD,SD,);");
    let project = root.join("Sample.xcodeproj");
    fs::write(project.join("project.pbxproj"), &pbx).unwrap();
    let plan = build(
        &project,
        &[
            "--target",
            "Example",
            "--plan",
            "--triple",
            "universal-apple-macosx13.0",
        ],
        true,
    );
    assert_eq!(plan["project"]["xpc_services"][0]["name"], "Service");
    assert_eq!(plan["project"]["helper_apps"][0]["name"], "Helper");
    let rejected = root.join("UnauthorizedGroup.app");
    let result = build(
        &project,
        &[
            "--target",
            "Example",
            "--triple",
            "arm64-apple-macosx13.0",
            "--sdk",
            root.to_str().unwrap(),
            "--mac-signing",
            "ad-hoc",
            "--mac-entitlements",
            entitlements.to_str().unwrap(),
            "--output",
            rejected.to_str().unwrap(),
        ],
        false,
    );
    assert!(
        result["error"].as_str().unwrap().contains(
            "Registered application groups require a matching macOS provisioning profile"
        )
    );
    assert!(!rejected.exists());
    fs::copy(&entitlements, root.join("Widget/Widget.entitlements")).unwrap();
    fs::copy(&entitlements, root.join("App Code/App.entitlements")).unwrap();
    let app = root.join("SignedNested.app");
    build(
        &project,
        &[
            "--target",
            "Example",
            "--triple",
            "universal-apple-macosx13.0",
            "--sdk",
            root.to_str().unwrap(),
            "--mac-signing",
            "ad-hoc",
            "--mac-entitlements",
            entitlements.to_str().unwrap(),
            "--output",
            app.to_str().unwrap(),
        ],
        true,
    );
    xapp_signer::verify_macos_app(&app).unwrap();
    for (bundle, name) in [
        ("Library/LoginItems/Helper.app", "Helper"),
        ("XPCServices/Service.xpc", "Service"),
        ("PlugIns/ProgressWidget.appex", "ProgressWidget"),
    ] {
        let bundle = app.join("Contents").join(bundle).join("Contents");
        assert!(bundle.join("_CodeSignature/CodeResources").is_file());
        let data = fs::read(bundle.join("MacOS").join(name)).unwrap();
        let goblin::mach::Mach::Fat(fat) = goblin::mach::Mach::parse(&data).unwrap() else {
            panic!("expected universal binary")
        };
        assert_eq!(fat.narches, 2);
    }
    let recursive = pbx
        .replace(
            "buildPhases=(HS,);buildConfigurationList=HX;",
            "buildPhases=(HS,XPC,);dependencies=(SD,);buildConfigurationList=HX;",
        )
        .replace("SRC,DATA,EMBED,LOGIN,XPC,", "SRC,DATA,EMBED,LOGIN,")
        .replace("dependencies = (D,HD,SD,);", "dependencies = (D,HD,);");
    fs::write(project.join("project.pbxproj"), recursive).unwrap();
    let app = root.join("Recursive.app");
    build(
        &project,
        &[
            "--target",
            "Example",
            "--triple",
            "universal-apple-macosx13.0",
            "--sdk",
            root.to_str().unwrap(),
            "--mac-signing",
            "ad-hoc",
            "--output",
            app.to_str().unwrap(),
        ],
        true,
    );
    xapp_signer::verify_macos_app(&app).unwrap();
    let service = app
        .join("Contents/Library/LoginItems/Helper.app/Contents/XPCServices/Service.xpc/Contents");
    assert!(service.join("_CodeSignature/CodeResources").is_file());
    let bytes = fs::read(service.join("MacOS/Service")).unwrap();
    let goblin::mach::Mach::Fat(fat) = goblin::mach::Mach::parse(&bytes).unwrap() else {
        panic!("expected universal XPC")
    };
    assert_eq!(fat.narches, 2);
    for slice in fat.iter_arches() {
        let slice = slice.unwrap();
        let macho = goblin::mach::MachO::parse(slice.slice(&bytes), 0).unwrap();
        assert!(
            macho
                .rpaths
                .contains(&"@executable_path/../../../../Frameworks")
        );
        assert!(
            macho
                .rpaths
                .contains(&"@executable_path/../../../../../../../../Frameworks")
        );
    }
}

#[test]
fn generated_project_preserves_package_modules_and_plugins() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    for dir in ["Sources/Client", "Sources/Support", "Plugins/Labels"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    fs::write(
        root.join("Package.swift"),
        r#"// swift-tools-version: 6.1
import PackageDescription
let package=Package(name:"Client",platforms:[.iOS("17.0")],
    products:[.library(name:"Client",targets:["Client","Support"])],
    targets:[.target(name:"Client",dependencies:["Support"],plugins:[.plugin(name:"Labels")]),
             .target(name:"Support"),.plugin(name:"Labels",capability:.buildTool())])
"#,
    )
    .unwrap();
    fs::write(
        root.join("xtool.yml"),
        "version: 1\nbundleID: org.example.client\nproduct: Client\n",
    )
    .unwrap();
    fs::write(
        root.join("Sources/Client/App.swift"),
        "import Support\n@main struct Client { static func main(){print(message)} }",
    )
    .unwrap();
    fs::write(
        root.join("Sources/Support/Support.swift"),
        "public let message = 42",
    )
    .unwrap();
    fs::write(
        root.join("Plugins/Labels/Labels.swift"),
        r#"import PackagePlugin
@main struct Labels: BuildToolPlugin {
    func createBuildCommands(context: PluginContext, target: Target) throws -> [Command] {
        fatalError("Generation must not execute a plugin")
    }
}"#,
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_xapp-signer"))
        .current_dir(root)
        .args(["tools", "xcode", "xtool.yml", "Export.xcodeproj"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    fs::write(root.join("Package.swift"), "fatalError()").unwrap();
    let plan = build(
        &root.join("Export.xcodeproj"),
        &["--plan", "--scheme", "Client", "--configuration", "Release"],
        true,
    );
    assert_eq!(plan["project"]["configuration"], "Release");
    assert_eq!(plan["project"]["blockers"], json!([]));
    assert_eq!(plan["project"]["app"]["packages"][0]["product"], "Client");
    assert_eq!(plan["needsSwiftPM"], true);
    assert_eq!(plan["manifestEvaluated"], false);
}
