//! Local command explicitly configured by the project.
use super::{Product, ipa, run};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    program: String,
    args: Vec<String>,
}

impl Manifest {
    fn read(path: &Path) -> Result<Self> {
        let value: Self = serde_json::from_slice(&fs::read(path)?)
            .context(crate::tr!("Formato xapp.json non valido"))?;
        ensure!(
            !value.program.trim().is_empty(),
            crate::tr!("Specifica program in xapp.json")
        );
        let has = |key: &str| value.args.iter().any(|a| a.contains(key));
        ensure!(
            has("{app}") ^ has("{ipa}"),
            crate::tr!("Usa un solo tipo di destinazione in args, {{app}} oppure {{ipa}}",)
        );
        Ok(value)
    }
}

pub(super) fn build(
    root: &Path,
    source: &Path,
    out: Option<&Path>,
    sdk: Option<&Path>,
) -> Result<Product> {
    let recipe = Manifest::read(source)?;
    let dotnet = recipe.program == "xapp-dotnet-ios";
    ensure!(
        sdk.is_none() || dotnet,
        crate::tr!("In xapp.json puoi usare --sdk solo con xapp-dotnet-ios")
    );
    let bundle = recipe.args.iter().any(|a| a.contains("{app}"));
    ipa::publish(root, out, bundle, super::Destination::Device, |requested| {
        if dotnet {
            ensure!(bundle, crate::tr!("xapp-dotnet-ios richiede {{app}}",));
            return super::dotnet::compile(root, requested, sdk, &recipe.args);
        }
        let program = PathBuf::from(recipe.program);
        let program = if program.components().count() > 1 {
            root.join(program)
        } else {
            program
        };
        let token = if bundle { "{app}" } else { "{ipa}" };
        let args = recipe
            .args
            .iter()
            .map(|arg| arg.replace(token, &requested.to_string_lossy()));
        run(
            Command::new(program).current_dir(root).args(args),
            crate::tr!("Compilazione del progetto iOS"),
        )?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ambiguous_output_is_rejected_before_launch() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("xapp.json");
        for args in [vec![], vec!["{ipa}", "{app}"]] {
            fs::write(
                &file,
                serde_json::json!({"program":"compiler","args":args}).to_string(),
            )
            .unwrap();
            assert!(Manifest::read(&file).is_err());
        }
    }

    #[test]
    fn refuses_overwrite_before_running_the_compiler() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("xapp.json");
        let out = dir.path().join("output.ipa");
        fs::write(&file, r#"{"program":"compiler","args":["{ipa}"]}"#).unwrap();
        fs::write(&out, b"existing").unwrap();
        assert!(
            build(dir.path(), &file, Some(&out), None)
                .unwrap_err()
                .to_string()
                .contains("destinazione")
        );
        assert_eq!(fs::read(out).unwrap(), b"existing");
    }
}
