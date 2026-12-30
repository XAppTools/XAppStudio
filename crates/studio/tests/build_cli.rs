//! Exercise the public JSON contract with a local SDK and no package feeds.
use std::{fs, path::Path, process::Command};

#[test]
fn setup_ios_does_not_save_an_incomplete_sdk() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let sdk = home.join("iPhoneOS.sdk");
    fs::create_dir_all(sdk.join("usr/lib")).unwrap();
    fs::create_dir_all(sdk.join("System/Library/Frameworks/UIKit.framework")).unwrap();
    fs::write(sdk.join("usr/lib/libSystem.tbd"), "stub").unwrap();
    fs::write(
        sdk.join("SDKSettings.json"),
        r#"{"Version":"27.0","CanonicalName":"iphoneos27.0"}"#,
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_xapp-signer"))
        .env("USERPROFILE", home)
        .env("HOME", home)
        .env("SDKROOT", &sdk)
        .env("LOCALAPPDATA", home)
        .env("XDG_CONFIG_HOME", home)
        .arg("setup-ios")
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("libswiftCore"));
    assert!(!home.join(".xcode/xapp-sdk.json").exists());
}

fn build_error(root: &Path, project: &str, options: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_xapp-signer"))
        .current_dir(root)
        .args(["build", project, "--json"])
        .args(options)
        .output()
        .unwrap();
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(1), "{response}");
    assert_eq!(response["ok"], false, "{response}");
    response["error"].as_str().unwrap().to_owned()
}

#[cfg(target_os = "linux")]
#[test]
fn linux_account_storage_stays_private_and_ignores_relative_xdg_paths() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path();
    let config = base.join("user config");
    let dir = config.join("XAppSigner");
    fs::create_dir_all(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    let list_accounts = |xdg: &Path| {
        Command::new(env!("CARGO_BIN_EXE_xapp-signer"))
            .current_dir(base)
            .env("XDG_CONFIG_HOME", xdg)
            .env("HOME", base)
            .args(["account", "list"])
            .output()
            .unwrap()
    };
    for (xdg, expected) in [
        (config, dir),
        ("relative".into(), base.join(".config/XAppSigner")),
    ] {
        let output = list_accounts(&xdg);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            expected.metadata().unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
    assert!(!base.join("relative").exists());

    // Refuse to change permissions on a directory outside the config tree.
    let linked = base.join("linked");
    let other = base.join("other");
    fs::create_dir(&linked).unwrap();
    fs::create_dir(&other).unwrap();
    fs::set_permissions(&other, fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink(&other, linked.join("XAppSigner")).unwrap();
    let output = list_accounts(&linked);
    assert!(!output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("XAppSigner"));
    assert_eq!(
        other.metadata().unwrap().permissions().mode() & 0o777,
        0o755
    );
    assert_eq!(fs::read_dir(other).unwrap().count(), 0);
}

#[test]
fn ios_project_output_is_reserved_before_running_msbuild() {
    let dir = tempfile::tempdir().unwrap();
    let ipa = dir.path().join("Device.ipa");
    fs::write(dir.path().join("Device.csproj"), "<Project />").unwrap();
    fs::write(&ipa, b"existing").unwrap();
    for mut options in [
        vec![],
        vec!["--component", "ios"],
        vec!["--sdk", "iPhoneOS.sdk"],
        vec!["--component", "ios", "--sdk", "iPhoneOS.sdk"],
    ] {
        options.extend(["--output", "Device.ipa"]);
        let error = build_error(dir.path(), "Device.csproj", &options);
        assert!(error.contains("destinazione"), "{options:?}: {error}");
        assert_eq!(fs::read(&ipa).unwrap(), b"existing");
    }
}

#[test]
fn dotnet_ipa_validates_the_selected_sdk_before_starting_msbuild() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("Device.csproj"), "<Project />").unwrap();
    fs::create_dir(root.join("Empty.sdk")).unwrap();
    fs::write(
        root.join("xapp.json"),
        r#"{"program":"xapp-dotnet-ios","args":["-Project","Device.csproj","-App","{app}"]}"#,
    )
    .unwrap();
    for (project, options) in [
        (
            "Device.csproj",
            &["--component", "ios", "--sdk", "Empty.sdk"][..],
        ),
        (
            "Device.csproj",
            &["--output", "Device.ipa", "--sdk", "Empty.sdk"],
        ),
        ("xapp.json", &["--sdk", "Empty.sdk"]),
    ] {
        let error = build_error(root, project, options);
        assert!(
            error.contains("Seleziona iPhoneOS.sdk, Developer o Xcode.app"),
            "{project} {options:?}: {error}"
        );
    }
    assert!(!root.join("Device.ipa").exists());
}

#[test]
fn managed_builds_and_external_manifests_reject_device_sdk_options() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("Device.csproj"), "<Project />").unwrap();
    fs::write(root.join("Device.sln"), "").unwrap();
    fs::write(root.join("Device.slnx"), "").unwrap();
    fs::write(
        root.join("xapp.json"),
        r#"{"program":"./compiler","args":["{ipa}"]}"#,
    )
    .unwrap();
    for project in ["Device.csproj", "Device.sln", "Device.slnx", "xapp.json"] {
        let error = build_error(root, project, &["--sdk", "iPhoneOS.sdk"]);
        assert!(error.contains("--sdk"), "{project}: {error}");
    }
    let error = build_error(
        root,
        "Device.csproj",
        &["--component", "managed", "--sdk", "iPhoneOS.sdk"],
    );
    assert!(error.contains("--sdk"), "{error}");
    let error = build_error(
        root,
        "Device.csproj",
        &["--component", "ios", "--ios-version", "17.0"],
    );
    assert!(error.contains("--ios-version"), "{error}");
    assert!(!root.join("artifacts").exists());
}

#[test]
fn same_timestamp_source_change_must_be_compiled() {
    let dir = tempfile::Builder::new()
        .prefix("project with spaces ")
        .tempdir()
        .unwrap();
    let project = dir.path().join("Sample.csproj");
    let source = project.with_extension("cs");
    fs::write(
        dir.path().join("NuGet.Config"),
        "<configuration><packageSources><clear/></packageSources></configuration>",
    )
    .unwrap();
    fs::write(&project,r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net11.0</TargetFramework></PropertyGroup></Project>"#).unwrap();
    fs::write(&source, "public class Sample {}").unwrap();
    let time = source.metadata().unwrap().modified().unwrap();
    let run = || {
        let result = Command::new(env!("CARGO_BIN_EXE_xapp-signer"))
            .arg("build")
            .arg(&project)
            .arg("--json")
            .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
            .env("DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE", "1")
            .output()
            .unwrap();
        let data: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        (result.status.code(), data)
    };
    let (status, product) = run();
    assert_eq!(status, Some(0), "{product}");
    assert_eq!(product["ok"], true);
    assert_eq!(product["kind"], "dotnet");
    assert_eq!(product["ipa"], false);
    assert!(std::path::Path::new(product["output"].as_str().unwrap()).is_dir());

    fs::write(&source, "public class {").unwrap();
    fs::File::options()
        .write(true)
        .open(&source)
        .unwrap()
        .set_modified(time)
        .unwrap();
    let (status, result) = run();
    assert_eq!(status, Some(1), "{result}");
    assert_eq!(result["ok"], false);
    assert!(
        result["error"].as_str().unwrap().contains("CS1001"),
        "{result}"
    );
}
