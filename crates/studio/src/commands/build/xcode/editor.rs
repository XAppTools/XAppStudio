//! SourceKit-LSP BSP transport. Standard output carries framed JSON-RPC only.
use super::*;
use serde_json::{Value as Json, json};
use std::io::{BufRead, Read, Write};
use url::Url;

fn graph(args: &BuildArgs) -> Result<Plan> {
    if swiftpm::matches(&args.project) {
        generate::package(args, false)
    } else {
        open(args)
    }
}
pub(in super::super) fn configure(
    project: PathBuf,
    sdk: PathBuf,
    cli: PathBuf,
    target: Option<String>,
    scheme: Option<String>,
    triple: Option<String>,
) -> Result<Json> {
    let project = std::path::absolute(project)?;
    let mut args = BuildArgs {
        project: project.clone(),
        target: target.clone(),
        scheme: scheme.clone(),
        triple: triple.clone(),
        ..Default::default()
    };
    let sdk = super::super::sdk::DeviceSdk::for_target(&sdk, args.destination()?.0)?.root;
    args.sdk = Some(sdk.clone());
    let cli = std::path::absolute(cli)?;
    ensure!(
        cli.is_file(),
        "Select the xapp-signer command line executable"
    );
    let plan = graph(&args)?;
    let dir = plan.root.join(".bsp");
    fs::create_dir_all(&dir)?;
    ensure!(
        dir.canonicalize()?.parent() == Some(plan.root.canonicalize()?.as_path()),
        "Unsafe .bsp directory"
    );
    let dest = dir.join("xapp.json");
    let mut argv = vec![
        json!(cli),
        json!("build-server"),
        json!(project),
        json!(sdk),
    ];
    if let Some(t) = target {
        argv.extend([json!("--target"), json!(t)]);
    }
    if let Some(s) = scheme {
        argv.extend([json!("--scheme"), json!(s)])
    }
    if let Some(t) = triple {
        argv.extend([json!("--triple"), json!(t)])
    }
    let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
    serde_json::to_writer_pretty(
        &mut tmp,
        &json!({"name":"XAppStudio","version":crate::VERSION,"bspVersion":"2.2.0","languages":["swift","c","cpp","objective-c","objective-cpp"],"argv":argv}),
    )?;
    tmp.persist_noclobber(&dest)
        .context("Move the existing .bsp/xapp.json before reconfiguring")?;
    Ok(json!({"output":dest}))
}
fn uri(path: &Path) -> Result<String> {
    Ok(Url::from_file_path(path)
        .map_err(|_| anyhow::anyhow!("Expected an absolute path"))?
        .into())
}
fn id(t: &Target) -> Json {
    json!({"uri":format!("xapp:///{}",url::form_urlencoded::byte_serialize(t.name.as_bytes()).collect::<String>())})
}
fn options(t: &Target, source: &Path, sdk: &Path, plan: &Plan) -> Result<Json> {
    let swift = project::suffix(source) == "swift";
    let mut args = vec![
        "-target".to_string(),
        t.destination.triple(&t.minimum),
        if swift { "-sdk" } else { "-isysroot" }.into(),
        sdk.display().to_string(),
    ];
    for dir in &t.include_dirs {
        args.extend(["-I".into(), dir.display().to_string()]);
    }
    for dir in &t.framework_dirs {
        args.extend(["-F".into(), dir.display().to_string()]);
    }
    if swift {
        let mut compiler = super::super::swift_command(false)?;
        swift_plugins(&mut compiler, false)?;
        for option in compiler.get_args() {
            args.push(
                option
                    .to_str()
                    .context("Non-UTF8 Swift compiler option")?
                    .into(),
            );
        }
        args.extend([
            "-module-name".into(),
            t.settings["PRODUCT_MODULE_NAME"].clone(),
        ]);
        if !t
            .sources
            .iter()
            .any(|s| s.file_name().is_some_and(|s| s == "main.swift"))
        {
            args.push("-parse-as-library".into());
        }
        if t.extension {
            args.push("-application-extension".into());
        }
        if let Some(path) = super::super::sdk::resources(sdk) {
            args.extend(["-resource-dir".into(), path.display().to_string()]);
        }
        if let Some(path) = t.headers.get("SWIFT_OBJC_BRIDGING_HEADER") {
            args.extend(["-import-objc-header".into(), path.display().to_string()]);
        }
        if let Some(version) = t.settings.get("SWIFT_VERSION") {
            args.extend([
                "-swift-version".into(),
                version.trim_end_matches(".0").to_string(),
            ]);
        }
        for def in project::resolve(&t.settings, "SWIFT_ACTIVE_COMPILATION_CONDITIONS", "")?
            .split_whitespace()
        {
            args.extend(["-D".into(), def.into()]);
        }
        if let Some(flags) = t.flags.get("OTHER_SWIFT_FLAGS") {
            args.extend(flags.clone());
        }
        args.extend(
            t.sources
                .iter()
                .filter(|s| project::suffix(s) == "swift")
                .map(|s| s.display().to_string()),
        );
    } else {
        let cpp = matches!(project::suffix(source), "cc" | "cpp" | "cxx" | "mm");
        let key = if cpp && t.flags.contains_key("OTHER_CPLUSPLUSFLAGS") {
            "OTHER_CPLUSPLUSFLAGS"
        } else {
            "OTHER_CFLAGS"
        };
        if let Some(flags) = t.flags.get(key) {
            args.extend(flags.clone());
        }
        for def in project::words(&project::resolve(
            &t.settings,
            "GCC_PREPROCESSOR_DEFINITIONS",
            "",
        )?)? {
            args.push(format!("-D{def}"));
        }
        if let Some(flags) = t.file_flags.get(source) {
            args.extend(flags.clone());
        }
        if matches!(project::suffix(source), "m" | "mm") {
            args.push("-fblocks".into());
            if t.settings
                .get("CLANG_ENABLE_OBJC_ARC")
                .is_some_and(|s| s == "YES")
            {
                args.push("-fobjc-arc".into());
            }
        }
        args.push(source.display().to_string());
    }
    Ok(json!({"compilerArguments":args,"workingDirectory":plan.root}))
}
fn query(plan: &Plan, sdk: &Path, method: &str, p: &Json) -> Result<Json> {
    let find = |key: &Json| {
        plan.targets()
            .find(|t| id(t) == *key)
            .context("Unknown target")
    };
    match method {
        "workspace/buildTargets" => {
            let mut rows = vec![];
            for t in plan.targets() {
                let deps = plan
                    .targets()
                    .filter(|d| {
                        t.dependencies.contains(&d.name) || t.linked_targets.contains(&d.name)
                    })
                    .map(id)
                    .collect::<Vec<_>>();
                rows.push(json!({"id":id(t),"displayName":t.name,"baseDirectory":uri(&plan.root)?,"tags":[if t.static_library||t.dynamic_framework{"library"}else{"application"}],"languageIds":["swift","c","cpp","objective-c","objective-cpp"],"dependencies":deps,"capabilities":{"canCompile":false,"canTest":false,"canRun":false}}));
            }
            Ok(json!({"targets":rows}))
        }
        "buildTarget/sources" => {
            let mut items = vec![];
            for key in p["targets"].as_array().context("Missing targets")? {
                let mut sources = vec![];
                for path in &find(key)?.sources {
                    sources.push(json!({"uri":uri(path)?,"kind":1,"generated":false}));
                }
                items.push(json!({"target":key,"sources":sources}));
            }
            Ok(json!({"items":items}))
        }
        "textDocument/sourceKitOptions" | "sourcekit/textDocument/sourceKitOptions" => {
            let t = find(&p["target"])?;
            let source = Url::parse(
                p["textDocument"]["uri"]
                    .as_str()
                    .context("Missing document URI")?,
            )?
            .to_file_path()
            .map_err(|_| anyhow::anyhow!("Expected file URL"))?;
            let Some(file) = t.sources.get(&source) else {
                return Ok(Json::Null);
            };
            options(t, file, sdk, plan)
        }
        "workspace/waitForBuildSystemUpdates" | "sourcekit/workspace/waitForBuildSystemUpdates" => {
            Ok(Json::Null)
        }
        _ => anyhow::bail!("Method not found"),
    }
}
fn frame(input: &mut impl BufRead) -> Result<Option<Json>> {
    let mut size = None;
    let mut remaining = 8192u64;
    loop {
        let mut line = String::new();
        let n = input.by_ref().take(remaining).read_line(&mut line)?;
        if n == 0 && remaining == 8192 {
            return Ok(None);
        }
        ensure!(n > 0 && line.ends_with('\n'), "Invalid BSP headers");
        remaining -= n as u64;
        if line.trim().is_empty() {
            break;
        }
        let (key, value) = line.split_once(':').context("Missing header separator")?;
        if key.eq_ignore_ascii_case("Content-Length") {
            ensure!(size.is_none(), "Duplicate length");
            size = Some(value.trim().parse::<usize>()?);
        }
    }
    let size = size.context("Missing BSP length")?;
    ensure!(size <= 16 * 1024 * 1024, "BSP message exceeds 16 MiB");
    let mut bytes = vec![0; size];
    input.read_exact(&mut bytes)?;
    Ok(Some(serde_json::from_slice(&bytes)?))
}
fn send(out: &mut impl Write, value: Json) -> Result<()> {
    let bytes = serde_json::to_vec(&value)?;
    write!(out, "Content-Length: {}\r\n\r\n", bytes.len())?;
    out.write_all(&bytes)?;
    out.flush()?;
    Ok(())
}
pub fn serve(
    project: PathBuf,
    sdk: PathBuf,
    target: Option<String>,
    scheme: Option<String>,
    triple: Option<String>,
) -> Result<()> {
    let mut args = BuildArgs {
        project: project.clone(),
        target: target.clone(),
        scheme: scheme.clone(),
        triple: triple.clone(),
        ..Default::default()
    };
    let sdk = super::super::sdk::DeviceSdk::for_target(&sdk, args.destination()?.0)?.root;
    args.sdk = Some(sdk.clone());

    let mut input = std::io::stdin().lock();
    let mut out = std::io::stdout().lock();
    let mut plan = graph(&args)?;
    let mut ready = false;
    let mut shutdown = false;
    while let Some(msg) = frame(&mut input)? {
        let method = msg["method"].as_str().unwrap_or("");
        let Some(key) = msg.get("id") else {
            match method {
                "build/exit" => break,
                "build/initialized" => ready = true,
                "buildTarget/didChangeWatchedFiles"
                | "workspace/didChangeWatchedFiles"
                | "sourcekit/workspace/didChangeWatchedFiles"
                    if ready =>
                {
                    plan = graph(&args)?;
                    send(
                        &mut out,
                        json!({"jsonrpc":"2.0","method":"buildTarget/didChange","params":{"changes":plan.targets().map(|t|json!({"target":id(t),"kind":2})).collect::<Vec<_>>()}}),
                    )?;
                }
                _ => {}
            }
            continue;
        };
        let result = match method {
            "build/initialize" if !ready => Ok(
                json!({"displayName":"XAppStudio","version":crate::VERSION,"bspVersion":"2.2.0","capabilities":{"buildTargetChangedProvider":true},"dataKind":"sourceKit","data":{"sourceKitOptionsProvider":true,"watchers":[{"globPattern":"**/{Package.swift,xtool.yml,project.pbxproj,project.xcproj,*.xcconfig}"},{"globPattern":"**/*.{swift,c,m,mm,cpp}","kind":5}]}}),
            ),
            "build/shutdown" => {
                shutdown = true;
                Ok(Json::Null)
            }
            _ if !ready || shutdown => Err(anyhow::anyhow!("Build server not initialized")),
            _ => query(&plan, &sdk, method, &msg["params"]),
        };
        let response = match result {
            Ok(data) => json!({"jsonrpc":"2.0","id":key,"result":data}),
            Err(err) => {
                json!({"jsonrpc":"2.0","id":key,"error":{"code":if err.to_string()=="Method not found"{-32601}else{-32602},"message":err.to_string()}})
            }
        };
        send(&mut out, response)?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn framed_messages() {
        let mut output = vec![];
        let msg = json!({"id":3,"method":"build/initialize","params":{"name":"è"}});
        send(&mut output, msg.clone()).unwrap();
        assert_eq!(frame(&mut output.as_slice()).unwrap(), Some(msg));
        assert!(frame(&mut &b"Content-Length: 99999999\r\n\r\n"[..]).is_err());
    }
}
