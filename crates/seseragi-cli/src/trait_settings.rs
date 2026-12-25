//! `[tool.typescript-abi.traits]` (spec 7.14): reads the settings and finds
//! the traits their keys name, as an import in the package's source would.

use seseragi_backend_rust::TraitSetting;
use seseragi_driver::CompiledLocalProject;
use seseragi_project::{BuildProfile, Manifest, ModulePath, ModuleRoot, SourceOverlay};
use std::collections::BTreeMap;
use std::path::Path;

/// The settings, and the modules compiled to find their traits.
pub(crate) struct TraitSettings {
    pub settings: Vec<TraitSetting>,
    pub compiled: Vec<CompiledLocalProject>,
}

pub(crate) fn read(
    root: &Path,
    manifest: &Manifest,
    exported: &ModulePath,
    profile: BuildProfile,
) -> Result<TraitSettings, String> {
    let mut found = TraitSettings {
        settings: Vec::new(),
        compiled: Vec::new(),
    };
    let Some(table) = manifest.tool("typescript-abi") else {
        return Ok(found);
    };
    let manifest_path = root.join("seseragi.toml");
    let error = |place: &str, message: &str| {
        format!(
            "{}: SES-K0101: [tool.typescript-abi{place}] {message}",
            manifest_path.display()
        )
    };
    let table = table
        .as_table()
        .ok_or_else(|| error("", "must be a table"))?;
    if let Some(key) = table.keys().find(|key| *key != "traits") {
        return Err(error("", &format!("has an unknown key `{key}`")));
    }
    let Some(traits) = table.get("traits") else {
        return Ok(found);
    };
    let traits = traits
        .as_table()
        .ok_or_else(|| error(".traits", "must be a table"))?;
    for (key, setting) in traits {
        let error = |message: &str| error(&format!(".traits.{key:?}"), message);
        let setting = setting.as_table().ok_or_else(|| error("must be a table"))?;
        if let Some(key) = setting
            .keys()
            .find(|key| !matches!(key.as_str(), "name" | "methods"))
        {
            return Err(error(&format!("has an unknown key `{key}`")));
        }
        let name = setting
            .get("name")
            .and_then(toml::Value::as_str)
            .ok_or_else(|| error("needs a string `name`"))?;
        let methods = match setting.get("methods") {
            None => BTreeMap::new(),
            Some(methods) => methods
                .as_table()
                .ok_or_else(|| error("`methods` must be a table"))?
                .iter()
                .map(|(method, name)| match name.as_str() {
                    Some(name) if !name.is_empty() => Ok((method.clone(), name.to_owned())),
                    _ => Err(error(&format!("the name of `{method}` must be a string"))),
                })
                .collect::<Result<_, _>>()?,
        };
        let (identity, compiled) = resolve(root, exported, key, profile).map_err(|reason| {
            error(&reason.unwrap_or_else(|| "does not name a public trait".to_owned()))
        })?;
        found.settings.push(TraitSetting {
            key: key.to_string(),
            identity,
            name: name.to_owned(),
            methods,
        });
        found.compiled.extend(compiled);
    }
    Ok(found)
}

/// The identity of the trait. `None` in the error means that there is none.
fn resolve(
    root: &Path,
    exported: &ModulePath,
    key: &str,
    profile: BuildProfile,
) -> Result<(String, Option<CompiledLocalProject>), Option<String>> {
    let (specifier, name) = key
        .rsplit_once("::")
        .ok_or_else(|| Some("must be written as `<import path>::<trait>`".to_owned()))?;
    if specifier.starts_with("std/") {
        let (methods, _) = seseragi_backend_rust::standard_trait_declarations();
        return methods
            .iter()
            .any(|method| method.trait_identity == key)
            .then(|| (key.to_owned(), None))
            .ok_or(None);
    }
    let failed = |error: &dyn std::fmt::Display| Some(error.to_string());
    let (project, module) = match specifier.strip_prefix("self/") {
        Some(path) => {
            let path = ModulePath::parse(path).map_err(|error| failed(&error))?;
            let project = seseragi_project::load_local_project_module(root, &path)
                .map_err(|error| failed(&error))?;
            let module = seseragi_project::logical_module_id(project.entry());
            (project, module)
        }
        None => {
            // A module of the package imports the dependency, in memory only.
            let base = seseragi_project::load_local_project_module(root, exported)
                .map_err(|error| failed(&error))?;
            let target = base
                .packages()
                .resolve_package_import(base.packages().root(), specifier)
                .map_err(|error| failed(&error))?;
            let entry = base.entry().clone();
            let path = base
                .modules()
                .find(|(identity, _)| **identity == entry)
                .map(|(_, module)| module.source_path().to_owned())
                .ok_or_else(|| Some("the exported module is missing".to_owned()))?;
            let source = format!("import * as target from {specifier:?}\n");
            let project = seseragi_project::load_local_project_module_with_overlays(
                root,
                exported,
                [SourceOverlay::new(path, source)],
            )
            .map_err(|error| failed(&error))?;
            let module =
                seseragi_project::logical_module_id(&seseragi_project::ModuleIdentity::new(
                    target.package().clone(),
                    ModuleRoot::Source,
                    target.module().clone(),
                ));
            (project, module)
        }
    };
    let result = seseragi_driver::compile_local_project_with_profile(&project, Some(profile));
    let compiled =
        result.map_err(|_| Some(format!("the module `{specifier}` does not compile")))?;
    let identity = compiled
        .compiled
        .modules
        .get(&module)
        .and_then(|module| {
            module
                .typed_interface
                .exports
                .iter()
                .find(|export| export.namespace == "trait" && export.name == name)
        })
        .map(|export| export.symbol.clone())
        .ok_or(None)?;
    Ok((identity, Some(compiled)))
}
