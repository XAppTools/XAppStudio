//! Order local products and resolve cross-project proxies.
use super::*;

impl Project {
    // Visit each local archive once in dependency order, including shared widget code.
    pub(super) fn library(
        &self,
        consumer: &Target,
        name: &str,
        build: TargetConfig<'_>,
        blockers: &mut Vec<String>,
        visiting: &mut BTreeSet<String>,
        built: &mut Vec<Target>,
    ) -> Result<()> {
        let remote = consumer.external.get(name);
        let loaded = remote
            .map(|(bundle, _)| Self::load(&bundle.join("project.pbxproj")))
            .transpose()?;
        let owner = loaded.as_ref().unwrap_or(self);
        if let Some(lib) = built.iter().find(|lib| lib.name == name) {
            ensure!(
                lib.settings["PROJECT_FILE_PATH"] == owner.bundle.to_string_lossy(),
                crate::tr!("Libreria ambigua tra progetti: {name}",)
            );
            return Ok(());
        }
        ensure!(
            visiting.len() < 128 && visiting.insert(name.to_owned()),
            crate::tr!("Dipendenza ciclica o troppo profonda: {name}",)
        );
        let mut found = None;
        for id in owner.targets()? {
            let target = owner.obj(id)?;
            if matches!(
                target.get("productType").and_then(Value::as_string),
                Some(STATIC | FRAMEWORK | DYNAMIC | BUNDLE)
            ) && remote.is_none_or(|(_, key)| key == id)
                && scalar(target, "name")? == name
            {
                ensure!(
                    found.replace(id).is_none(),
                    crate::tr!("Libreria ambigua: {name}",)
                );
            }
        }
        let (lib, embedded) = owner.target(
            found.context(crate::tr!("Libreria mancante"))?,
            build,
            blockers,
        )?;
        ensure!(
            embedded.is_empty()
                && (lib.dynamic_framework || lib.resource_bundle || lib.resources.is_empty()),
            crate::tr!("La libreria statica {name} deve fornire le risorse tramite il target app",)
        );
        for child in &lib.dependencies {
            owner.library(&lib, child, build, blockers, visiting, built)?;
        }
        ensure!(
            !built
                .iter()
                .any(|v| lib.product.eq_ignore_ascii_case(&v.product)),
            crate::tr!("Prodotto libreria duplicato: {}", lib.product)
        );
        visiting.remove(name);
        built.push(lib);
        Ok(())
    }

    pub(super) fn proxy(&self, proxy: &str, product: bool, out: &mut Target) -> Result<String> {
        let edge = self.obj(proxy)?;
        let bundle = self.path(&scalar(edge, "containerPortal")?)?;
        ensure!(
            suffix(&bundle) == "xcodeproj",
            crate::tr!("Il proxy richiede un progetto Xcode locale")
        );
        let project = Self::load(&bundle.join("project.pbxproj"))?;
        let key = scalar(edge, "remoteGlobalIDString")?;
        let mut found = None;
        for id in project.targets()? {
            let child = project.obj(id)?;
            let reference = if product {
                let Some(reference) = child.get("productReference").and_then(Value::as_string)
                else {
                    continue;
                };
                reference
            } else {
                id
            };
            let external_id = project
                .obj(reference)?
                .get("objectID")
                .and_then(Value::as_string)
                .unwrap_or(reference);
            if external_id == key {
                ensure!(
                    matches!(
                        scalar(child, "productType")?.as_str(),
                        STATIC | FRAMEWORK | DYNAMIC | BUNDLE
                    ),
                    crate::tr!(
                        "Il progetto esterno deve fornire una libreria statica o un framework dinamico"
                    )
                );
                ensure!(
                    found
                        .replace((scalar(child, "name")?, id.to_owned()))
                        .is_none(),
                    crate::tr!("Proxy ambiguo: {key}",)
                );
            }
        }
        let (name, id) = found.with_context(|| crate::tr!("Prodotto esterno assente: {key}",))?;
        let source = (bundle, id);
        if let Some(prev) = out.external.insert(name.clone(), source.clone()) {
            ensure!(
                prev == source,
                crate::tr!("Target esterno ambiguo: {name}",)
            );
        }
        out.dependencies.insert(name.clone());
        Ok(name)
    }
}
