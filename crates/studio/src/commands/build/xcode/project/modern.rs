//! Map Apple's JSON project references into the same graph as OpenStep projects.
//! https://github.com/apple/xcode-project-format/tree/main/Sources/Library/Schema
use super::*;
use serde_json::{Value as Json, json};

#[derive(Default)]
struct Graph {
    nodes: BTreeMap<String, Json>,
    phases: BTreeMap<String, String>,
    products: BTreeMap<String, String>,
    files: BTreeMap<String, String>,
    configs: Vec<(String, Json)>,
}

fn list<'a>(item: &'a Json, key: &str) -> Result<&'a [Json]> {
    match item.get(key) {
        None => Ok(&[]),
        Some(Json::Array(a)) => Ok(a),
        _ => bail!(crate::tr!("Elenco atteso in {key}",)),
    }
}
fn string<'a>(item: &'a Json, key: &str) -> Result<&'a str> {
    item[key]
        .as_str()
        .with_context(|| crate::tr!("Stringa attesa in {key}",))
}
fn add(node: &mut Json, k: &str, id: &str) -> Result<()> {
    node[k]
        .as_array_mut()
        .with_context(|| crate::tr!("Elenco interno mancante: {k}",))?
        .push(json!(id));
    Ok(())
}

/// Apple encodes unambiguous references as paths, otherwise as arrays of components.
fn reference(value: &Json) -> Result<String> {
    if let Some(s) = value.as_str() {
        return Ok(s.to_owned());
    }
    let mut parts = vec![];
    for part in value
        .as_array()
        .context(crate::tr!("Percorso di riferimento Xcode non valido"))?
    {
        let name = part
            .as_str()
            .or_else(|| part["name"].as_str())
            .context(crate::tr!("Componente di percorso non valido"))?;
        parts.push(name);
    }
    Ok(parts.join("/"))
}

fn copy_destination(phase: &Json) -> Option<(&'static str, String)> {
    let base = phase["bundle-base-path"].as_str()?;
    let relative = phase["relative-path"].as_str().unwrap_or("");
    // Apple's XCSchema.BundleBasePath defines contents-directory as the
    // bundle's Contents directory and root as the bundle root.
    match (base, relative) {
        ("frameworks-directory", "") => Some(("10", String::new())),
        ("plugins-directory", "") => Some(("13", String::new())),
        ("contents-directory", "XPCServices" | "Library/LoginItems" | "Helpers") => {
            Some(("1", format!("Contents/{relative}")))
        }
        ("root", "Contents/XPCServices" | "Contents/Library/LoginItems" | "Contents/Helpers") => {
            Some(("1", relative.to_owned()))
        }
        ("build-products-directory", "$(CONTENTS_FOLDER_PATH)/XPCServices") => {
            Some(("16", relative.to_owned()))
        }
        _ => None,
    }
}

pub(super) fn load(file: &Path) -> Result<Value> {
    let source = fs::read_to_string(file)?;
    let project: Json = json5::from_str(source.trim_start_matches('\u{feff}'))?;
    ensure!(
        list(&project, "required-capabilities")?.is_empty(),
        crate::tr!("Capacità del formato progetto non supportate")
    );
    let mut graph = Graph::default();
    let mut root = json!({"isa":"PBXProject","targets":[],"developmentRegion":string(&project["localizations"],"development")?});
    let mut references = Vec::new();
    for package in list(&project, "packages")? {
        let mut item = match string(package, "kind")? {
            "local" => {
                json!({"isa":"XCLocalSwiftPackageReference","relativePath":string(package,"path")?})
            }
            "remote" => {
                let mut item = json!({"isa":"XCRemoteSwiftPackageReference","repositoryURL":string(package,"repository")?});
                if let Some(version) = package.get("version") {
                    item["requirement"] = version.clone();
                }
                item
            }
            other => bail!(crate::tr!(
                "Tipo di pacchetto Xcode non supportato: {other}",
            )),
        };
        if package.get("traits").is_some() {
            item["traits"] = json!(list(package, "traits")?);
        }
        references.push(graph.insert(item));
    }
    root["packageReferences"] = json!(references);
    let configs = list(&project, "configurations")?;
    let default = string(&project, "default-configuration")?;
    root["buildConfigurationList"] = json!(graph.configs(&project, configs, default)?);
    let mut portals = Vec::new();
    for target in list(&project, "targets")? {
        let name = string(target, "name")?;
        let key = format!("target:{name}");
        ensure!(
            !graph.nodes.contains_key(&key),
            crate::tr!("Target duplicato {name}",)
        );
        let ty = if let Some(short) = target["product-type"].as_str() {
            format!("com.apple.product-type.{short}")
        } else {
            target["full-product-type"].as_str().unwrap_or("").into()
        };
        let mut node = json!({"isa":"PBXNativeTarget","productType":ty,"name":name,"buildPhases":[],"dependencies":[],"fileSystemSynchronizedGroups":[]});
        if let Some(id) = target.get("id") {
            node["objectID"] = id.clone();
        }
        for phase in list(target, "build-phases")? {
            let kind = phase
                .as_str()
                .or_else(|| phase["kind"].as_str())
                .context(crate::tr!("Tipo fase mancante"))?;
            let copy = (kind == "copy").then(|| copy_destination(phase)).flatten();
            let isa = match kind {
                "compile-sources" => "PBXSourcesBuildPhase",
                "frameworks" => "PBXFrameworksBuildPhase",
                "headers" => "PBXHeadersBuildPhase",
                "resources" => "PBXResourcesBuildPhase",
                "copy" if copy.is_some() => "PBXCopyFilesBuildPhase",
                "script" => "PBXShellScriptBuildPhase",
                other => other,
            };
            let id = graph.insert(json!({"isa":isa,"files":[]}));
            if isa == "PBXShellScriptBuildPhase" {
                let script = graph
                    .nodes
                    .get_mut(&id)
                    .context(crate::tr!("Fase script assente"))?;
                script["name"] = json!(string(phase, "name")?);
                script["shellPath"] = json!(string(phase, "shell")?);
                script["shellScript"] = match &phase["script"] {
                    Json::String(text) => json!(text),
                    Json::Array(lines) => json!(
                        lines
                            .iter()
                            .map(|line| line.as_str().context(crate::tr!("Riga script non valida")))
                            .collect::<Result<Vec<_>>>()?
                            .join("\n")
                    ),
                    _ => bail!(crate::tr!("Script Xcode non valido")),
                };
                for (field, key) in [
                    ("inputPaths", "input-paths"),
                    ("outputPaths", "output-paths"),
                    ("inputFileListPaths", "input-file-list-paths"),
                    ("outputFileListPaths", "output-file-list-paths"),
                ] {
                    script[field] = json!(list(phase, key)?);
                }
                if let Some(dep) = phase.get("dependency-file") {
                    script["dependencyFile"] = dep.clone();
                }
                script["runOnlyForDeploymentPostprocessing"] = json!(match phase
                    .get("scope")
                    .and_then(Json::as_str)
                    .unwrap_or("always")
                {
                    "always" => "0",
                    "install" => "1",
                    other => bail!(crate::tr!("Ambito script sconosciuto: {other}",)),
                });
            }
            if let Some((destination, path)) = copy {
                let phase_node = graph
                    .nodes
                    .get_mut(&id)
                    .context(crate::tr!("Fase assente"))?;
                phase_node["dstSubfolderSpec"] = json!(destination);
                phase_node["dstPath"] = json!(path);
            }
            let mut reference = format!("{name}/{kind}");
            if let Some(label) = phase["name"].as_str() {
                reference.push('/');
                reference.push_str(label);
            }
            // Duplicate phase names are legal when callers disambiguate by object ID.
            graph
                .phases
                .entry(reference)
                .and_modify(|previous| previous.clear())
                .or_insert_with(|| id.clone());
            if let Some(uid) = phase["id"].as_str() {
                ensure!(
                    graph
                        .phases
                        .insert(format!("id:{uid}"), id.clone())
                        .is_none(),
                    crate::tr!("ID di fase duplicato {uid}",)
                );
            }
            add(&mut node, "buildPhases", &id)?;
        }
        for member in list(target, "package-product-members")? {
            let build = &member["build-phase"];
            let phase = reference(build.get("build-phase").unwrap_or(build))?;
            let key = if phase.starts_with("id:") {
                phase
            } else {
                format!("{name}/{phase}")
            };
            let phase_id = graph
                .phases
                .get(&key)
                .filter(|s| !s.is_empty())
                .with_context(|| crate::tr!("Fase SwiftPM sconosciuta o ambigua: {key}",))?
                .clone();
            ensure!(
                list(&node, "buildPhases")?.contains(&json!(phase_id)),
                crate::tr!("Fase SwiftPM in un altro target")
            );
            let product = graph.package_product(member)?;
            let build_id = graph
                .insert(json!({"productRef":product,"platformFilters":list(build,"platforms")?}));
            add(
                graph
                    .nodes
                    .get_mut(&phase_id)
                    .context(crate::tr!("Fase SwiftPM mancante"))?,
                "files",
                &build_id,
            )?;
        }
        if !list(target, "build-rules")?.is_empty() {
            let id = graph.insert(json!({"isa":"regole di build"}));
            add(&mut node, "buildPhases", &id)?;
        }
        for dep in list(target, "dependencies")? {
            let mut edge = json!({"platformFilters":list(dep,"platforms")?});
            if dep["kind"] == "package" {
                edge["productRef"] = json!(graph.package_product(dep)?);
            } else if dep["kind"] == "remoteTarget" {
                let proxy = graph.insert(json!({
                    "isa": "PBXContainerItemProxy",
                    "remoteGlobalIDString": string(dep, "target-id")?,
                    "remoteInfo": string(dep, "target")?
                }));
                portals.push((proxy.clone(), reference(&dep["project"])?));
                edge["targetProxy"] = json!(proxy);
            } else if dep["kind"].as_str().is_none_or(|k| k == "localTarget") {
                let target = dep
                    .as_str()
                    .or_else(|| dep["target"].as_str())
                    .context(crate::tr!("Nome dipendenza mancante"))?;
                edge["target"] = json!(format!("target:{target}"));
            }
            let id = graph.insert(edge);
            add(&mut node, "dependencies", &id)?;
        }
        if let Some(product) = target.get("product") {
            ensure!(
                graph
                    .products
                    .insert(reference(product)?, key.clone())
                    .is_none(),
                crate::tr!("Prodotto duplicato: {name}",)
            );
        }
        node["buildConfigurationList"] = json!(graph.configs(target, configs, default)?);
        graph.nodes.insert(key.clone(), node);
        add(&mut root, "targets", &key)?;
    }
    for item in list(&project, "files")? {
        graph.reference(item, "")?;
    }
    for item in list(&project, "imported-products")? {
        let proxy = graph.insert(json!({
            "isa": "PBXContainerItemProxy",
            "remoteGlobalIDString": string(item, "product-id")?,
            "remoteInfo": string(item, "target")?
        }));
        portals.push((proxy.clone(), reference(&item["project"])?));
        let path = item["name"]
            .as_str()
            .or_else(|| item["path"].as_str())
            .context(crate::tr!("Nome del prodotto importato mancante"))?;
        let file = graph.insert(json!({
            "isa": "PBXReferenceProxy",
            "remoteRef": proxy, "path": path, "sourceTree": "BUILT_PRODUCTS_DIR"
        }));
        graph.membership(item, &file, false)?;
    }
    for (id, reference) in portals {
        let file = graph
            .files
            .get(&reference)
            .filter(|v| !v.is_empty())
            .with_context(|| crate::tr!("Progetto esterno assente o ambiguo: {reference}",))?;
        graph
            .nodes
            .get_mut(&id)
            .context(crate::tr!("Proxy assente"))?["containerPortal"] = json!(file);
    }
    for (id, file) in graph.configs {
        let config = graph
            .nodes
            .get_mut(&id)
            .context(crate::tr!("Configurazione irrisolta"))?;
        let key = reference(file.get("anchor").unwrap_or(&file))?;
        let resolved = graph
            .files
            .get(&key)
            .filter(|s| !s.is_empty())
            .with_context(|| crate::tr!("Riferimento xcconfig assente o ambiguo: {key}",))?;
        if file.is_object() {
            config["baseConfigurationReferenceAnchor"] = json!(resolved);
            config["baseConfigurationReferenceRelativePath"] =
                json!(reference(&file["relative-path"])?);
        } else {
            config["baseConfigurationReference"] = json!(resolved);
        }
    }
    graph.nodes.insert("project".into(), root);
    Ok(plist::to_value(
        &json!({"rootObject":"project","objects":graph.nodes}),
    )?)
}

impl Graph {
    fn package_product(&mut self, item: &Json) -> Result<String> {
        let mut product = json!({"isa":"XCSwiftPackageProductDependency","productName":string(item,"product-name")?});
        if item.get("package").is_some() {
            product["packageName"] = json!(string(item, "package")?);
        }
        if item.get("product-type").is_some() {
            product["productType"] = json!(string(item, "product-type")?);
        }
        Ok(self.insert(product))
    }
    fn insert(&mut self, node: Json) -> String {
        let key = format!("node:{}", self.nodes.len());
        self.nodes.insert(key.clone(), node);
        key
    }
    fn configs(&mut self, owner: &Json, configs: &[Json], default: &str) -> Result<String> {
        let mut ids = Vec::new();
        let fallback = [json!(default)];
        let inherited = if configs.is_empty() {
            &fallback[..]
        } else {
            configs
        };
        let specialized = list(owner, "specialized-configurations")?;
        let mut names = BTreeSet::new();
        for config in inherited {
            let name = config
                .as_str()
                .or_else(|| config["name"].as_str())
                .context(crate::tr!("Nome della configurazione mancante"))?;
            ensure!(
                names.insert(name),
                crate::tr!("Configurazione duplicata: {name}",)
            );
            let settings = owner
                .get("build-settings")
                .cloned()
                .unwrap_or_else(|| json!({}));
            ensure!(
                settings.is_object(),
                crate::tr!("build-settings non valido")
            );
            let id = self.insert(json!({"name":name,"buildSettings":settings}));
            let selected = if owner.get("targets").is_some() {
                Some(config)
            } else {
                specialized.iter().find(|c| c["name"] == name)
            };
            if let Some(file) = selected.and_then(|c| c.get("file")) {
                self.configs.push((id.clone(), file.clone()));
            }
            ids.push(id);
        }
        for item in specialized {
            let name = string(item, "name")?;
            ensure!(
                names.remove(name),
                crate::tr!("Configurazione specializzata sconosciuta o duplicata: {name}",)
            );
        }
        Ok(self.insert(json!({"buildConfigurations":ids,"defaultConfigurationName":default})))
    }
    fn reference(&mut self, item: &Json, parent: &str) -> Result<String> {
        let raw = item["path"].as_str().unwrap_or("");
        let (tree, path) = if let Some(s) = raw.strip_prefix("<PROJECT>/") {
            ("SOURCE_ROOT", s)
        } else if let Some(s) = raw.strip_prefix("<SDK>/") {
            ("SDKROOT", s)
        } else if let Some(s) = raw.strip_prefix("<PRODUCTS>/") {
            ("BUILT_PRODUCTS_DIR", s)
        } else {
            ensure!(
                !raw.starts_with('<'),
                crate::tr!("Percorso JSON non supportato: {raw}",)
            );
            ("<group>", raw)
        };
        let name = item["name"]
            .as_str()
            .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(""));
        let key_path = format!("{parent}{name}");
        let mut node = json!({"path":path,"sourceTree":tree});
        let kind = item["kind"].as_str().unwrap_or("file-reference");
        match kind {
            "group" | "variant-group" | "version-group" => {
                node["isa"] = json!(match kind {
                    "variant-group" => "PBXVariantGroup",
                    "version-group" => "XCVersionGroup",
                    _ => "PBXGroup",
                });
                let mut children = Vec::new();
                for child in list(item, "children")? {
                    children.push(self.reference(child, &format!("{key_path}/"))?);
                }
                node["children"] = json!(children);
            }
            "folder" => {
                node["isa"] = json!("PBXFileSystemSynchronizedRootGroup");
                node["explicitFolders"] = json!(list(item, "opaque-folders")?);
                if let Some(types) = item.get("file-types") {
                    node["explicitFileTypes"] = types.clone();
                }
                let mut exceptions = Vec::new();
                for rule in list(item, "membership-exceptions")? {
                    let mut entry = json!({});
                    if let Some(target) = rule["target"].as_str() {
                        entry["target"] = json!(format!("target:{target}"));
                    } else {
                        let key = reference(&rule["build-phase"])?;
                        entry["buildPhase"] = json!(
                            self.phases
                                .get(&key)
                                .filter(|s| !s.is_empty())
                                .with_context(|| crate::tr!(
                                    "Fase cartella sconosciuta o ambigua: {key}",
                                ))?
                        );
                    }
                    ensure!(
                        !(rule.get("inclusions").is_some() && rule.get("exclusions").is_some()),
                        crate::tr!("Eccezione cartella ambigua")
                    );
                    if let Some(items) = rule.get("inclusions") {
                        entry["inclusions"] = items.clone();
                    }
                    entry["membershipExceptions"] = json!(list(rule, "exclusions")?);
                    if let Some(flags) = rule.get("compiler-flags") {
                        entry["additionalCompilerFlagsByRelativePath"] = flags.clone();
                    }
                    if let Some(filters) = rule.get("platforms") {
                        entry["platformFiltersByRelativePath"] = filters.clone();
                    }
                    exceptions.push(self.insert(entry));
                }
                node["exceptions"] = json!(exceptions);
            }
            "file-reference" => {
                node["isa"] = json!("PBXFileReference");
                if let Some(ty) = item.get("type") {
                    node["explicitFileType"] = ty.clone();
                }
            }
            _ => bail!(crate::tr!("Riferimento JSON non supportato: {kind}",)),
        }
        let id = self.insert(node);
        if let Some(uid) = item.get("id") {
            self.nodes
                .get_mut(&id)
                .context(crate::tr!("File assente"))?["objectID"] = uid.clone();
        }
        let uid = item["id"].as_str().map(|s| format!("id:{s}"));
        let unique = self
            .files
            .entry(key_path.clone())
            .or_insert_with(|| id.clone());
        if *unique != id {
            unique.clear();
        }
        if let Some(key) = &uid {
            ensure!(
                self.files.insert(key.clone(), id.clone()).is_none(),
                crate::tr!("ID file duplicato {key}",)
            );
        }
        if let Some(product) = self
            .products
            .get(&key_path)
            .or_else(|| uid.as_ref().and_then(|key| self.products.get(key)))
        {
            self.nodes
                .get_mut(product)
                .context(crate::tr!("Prodotto assente"))?["productReference"] = json!(id);
        }
        self.membership(item, &id, kind == "folder")?;
        Ok(id)
    }
    fn membership(&mut self, item: &Json, id: &str, folder: bool) -> Result<()> {
        for member in list(item, "target-membership")? {
            if folder {
                let name = member
                    .as_str()
                    .context(crate::tr!("Target cartella non valido"))?;
                add(
                    self.nodes
                        .get_mut(&format!("target:{name}"))
                        .context(crate::tr!("Target sconosciuto"))?,
                    "fileSystemSynchronizedGroups",
                    id,
                )?;
            } else {
                let phase = reference(member.get("build-phase").unwrap_or(member))?;
                let mut build = json!({"fileRef":id,"platformFilters":list(member,"platforms")?});
                if let Some(flags) = member.get("arguments") {
                    build["settings"] = json!({"COMPILER_FLAGS":flags});
                }
                let file = self.insert(build);
                let key = self
                    .phases
                    .get(&phase)
                    .filter(|s| !s.is_empty())
                    .with_context(|| crate::tr!("Fase sconosciuta o ambigua: {phase}",))?;
                add(
                    self.nodes
                        .get_mut(key)
                        .context(crate::tr!("Fase assente"))?,
                    "files",
                    &file,
                )?;
            }
        }
        Ok(())
    }
}
