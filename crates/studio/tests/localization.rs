//! Exercise the real CLI without reading the user's preferences or account files.
use std::{fs, path::Path, process::Command};

fn cli(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xapp-signer"));
    command
        .current_dir(root)
        .env("LOCALAPPDATA", root)
        .env("XDG_CONFIG_HOME", root);
    command
}

#[test]
fn cli_uses_saved_language_for_help_and_build_errors() {
    let temp = tempfile::tempdir().unwrap();
    let settings = temp.path().join("XAppSigner");
    fs::create_dir(&settings).unwrap();
    for (language, command, error) in [
        ("it", "Gestisci i dispositivi", "File mancante"),
        ("en", "Device management commands", "Missing file"),
        ("es", "Gestiona los dispositivos", "Falta el archivo"),
        ("fr", "Gère les appareils", "Fichier"),
        ("zh", "管理设备", "缺少文件"),
        ("ja", "デバイスを管理", "ファイル"),
    ] {
        fs::write(settings.join("language.txt"), language).unwrap();
        let output = cli(temp.path()).arg("--help").output().unwrap();
        assert!(output.status.success(), "{language}: {output:?}");
        let help = String::from_utf8(output.stdout).unwrap();
        assert!(help.contains(command), "{language}: {help}");
        let output = cli(temp.path())
            .args(["build", "missing.csproj"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(
            text.contains(error) && text.contains("missing.csproj"),
            "{language}: {text}"
        );
    }
}

#[test]
fn json_build_errors_do_not_depend_on_the_gui_language() {
    let temp = tempfile::tempdir().unwrap();
    let settings = temp.path().join("XAppSigner");
    fs::create_dir(&settings).unwrap();
    fs::write(settings.join("language.txt"), "ja").unwrap();
    let help = cli(temp.path())
        .args(["build", "--json", "-h"])
        .output()
        .unwrap();
    assert!(help.status.success());
    let text = String::from_utf8(help.stdout).unwrap();
    assert!(
        text.contains("引数：") && text.contains("オプション："),
        "{text}"
    );
    for language in ["ja", "invalid"] {
        fs::write(settings.join("language.txt"), language).unwrap();
        let output = cli(temp.path())
            .args(["build", "missing.csproj", "--json"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(response["ok"], false);
        assert!(
            response["error"]
                .as_str()
                .unwrap()
                .contains("File mancante")
        );
    }
}
