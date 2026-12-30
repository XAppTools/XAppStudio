//! Generate a SwiftPM project without developer credentials or network access.
use super::build::{BuildArgs, xcode};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{fs, path::PathBuf};

#[derive(Debug, clap::Args)]
pub struct NewArgs {
    #[arg(help = crate::tr!("New directory. Its name becomes the Swift package name."))]
    pub directory: PathBuf,
    #[arg(long)]
    pub bundle_id: String,
    #[arg(help = crate::tr!("Include a WidgetKit extension"))]
    #[arg(long)]
    pub widget: bool,
    #[arg(help = crate::tr!("Include a read-only HealthKit step count view"))]
    #[arg(long)]
    pub healthkit: bool,
    #[arg(help = crate::tr!("Request the same App Group in the app and widget"))]
    #[arg(long, requires = "widget")]
    pub app_group: Option<String>,
}

pub fn create(args: NewArgs) -> Result<()> {
    let dest = std::path::absolute(&args.directory)?;
    let name = dest
        .file_name()
        .and_then(|v| v.to_str())
        .context(crate::tr!("Nome del progetto mancante"))?;
    ensure!(!dest.try_exists()?, crate::tr!("Il percorso esiste già"));
    ensure!(
        name.starts_with(|c: char| c.is_ascii_alphabetic())
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
        crate::tr!("Usa un nome Swift con lettere ASCII, cifre e _")
    );
    let temp = tempfile::Builder::new().prefix("project-").tempdir_in(
        dest.parent()
            .context(crate::tr!("Cartella padre assente"))?,
    )?;
    let root = temp.path();
    let mut manifest =
        json!({"version":1,"bundleID":args.bundle_id,"product":name,"infoPath":"Info.plist"});
    let mut info = json!({"CFBundleDisplayName":name});
    let mut rights = json!({});
    if let Some(group) = &args.app_group {
        ensure!(
            group.starts_with("group.")
                && group.split('.').all(|part| !part.is_empty()
                    && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')),
            crate::tr!("Identificativo App Group non valido")
        );
        rights["com.apple.security.application-groups"] = json!([group]);
    }
    let mut targets = vec![name.to_owned()];
    if args.widget {
        let product = format!("{name}Widget");
        let src = root.join("Sources").join(&product);
        fs::create_dir_all(&src)?;
        fs::write(
            src.join("DayWidget.swift"),
            include_str!("templates/DayWidget.swift").replace("__NAME__", name),
        )?;
        plist::to_file_xml(
            root.join("Widget.plist"),
            &json!({"NSExtension":{"NSExtensionPointIdentifier":"com.apple.widgetkit-extension"}}),
        )?;
        let mut extension = json!({"product":product,"infoPath":"Widget.plist"});
        if args.app_group.is_some() {
            plist::to_file_xml(root.join("Widget.entitlements"), &rights)?;
            extension["entitlementsPath"] = "Widget.entitlements".into();
        }
        manifest["extensions"] = json!([extension]);
        targets.push(product);
    }
    let src = root.join("Sources").join(name);
    fs::create_dir_all(&src)?;
    let body = if args.healthkit {
        rights["com.apple.developer.healthkit"] = true.into();
        info["NSHealthShareUsageDescription"] = "Mostra il numero dei tuoi passi di oggi.".into();
        fs::write(
            src.join("Steps.swift"),
            include_str!("templates/Steps.swift"),
        )?;
        "Steps()".to_owned()
    } else {
        format!(r#"Text("{name}")"#)
    };
    if rights != json!({}) {
        plist::to_file_xml(root.join("App.entitlements"), &rights)?;
        manifest["entitlementsPath"] = "App.entitlements".into();
    }
    plist::to_file_xml(root.join("Info.plist"), &info)?;
    fs::write(
        src.join("Application.swift"),
        format!(
            "import SwiftUI\n\n@main\nstruct Application: App {{\n    var body: some Scene {{\n        WindowGroup {{ {body} }}\n    }}\n}}\n"
        ),
    )?;
    let products = targets
        .iter()
        .map(|t| format!(r#".library(name: "{t}", targets: ["{t}"])"#))
        .collect::<Vec<_>>()
        .join(",\n        ");
    let targets = targets
        .iter()
        .map(|t| format!(r#".target(name: "{t}")"#))
        .collect::<Vec<_>>()
        .join(",\n        ");
    fs::write(
        root.join("Package.swift"),
        format!(
            r#"// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "{name}",
    platforms: [.iOS("27.0")],
    products: [
        {products}
    ],
    targets: [
        {targets}
    ]
)
"#
        ),
    )?;
    fs::write(root.join("xtool.yml"), serde_yaml_ng::to_string(&manifest)?)?;
    fs::write(
        root.join(".gitignore"),
        "/.build/\n/.swiftpm/\n/artifacts/\n*.ipa\n",
    )?;
    xcode::describe(&BuildArgs {
        project: root.join("xtool.yml"),
        ..Default::default()
    })?;
    fs::rename(root, &dest)?;
    println!("{}", dest.join("xtool.yml").display());
    Ok(())
}
