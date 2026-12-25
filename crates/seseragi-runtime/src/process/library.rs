//! `build --emit library` (spec 7.12): the program's modules, the runtime and
//! one wrapper with its declarations for each exported module.

use super::build::{
    prepare_marker, publish_build, remove_compiler_maps, stage_local_modules,
    stage_process_javascript, BuildError, BuildTarget,
};
use super::local_package::{
    canonical_output_path, stage_foreign_host_directories, stage_project_modules,
};
use crate::artifact::{ArtifactOptions, SourceMapPolicy};
use seseragi_driver::CompiledLocalProject;
use std::fs;
use std::path::Path;

/// One wrapper of an exported module.
#[derive(Clone, Debug)]
pub struct LibraryModule {
    /// The identity of the compiled module.
    pub module: String,
    /// The module path without an extension, as `[exports]` gives it.
    pub path: String,
    pub javascript: String,
    pub declarations: String,
}

/// What `build --emit library` writes beside the program's modules.
#[derive(Clone, Debug)]
pub struct LibraryBuild {
    pub modules: Vec<LibraryModule>,
    /// The file name without an extension and the content of the
    /// declarations the modules share.
    pub types: Option<(String, String)>,
    /// What `javascript` imports in place of the compiled module.
    pub application: String,
}

/// `project` holds the modules of every exported module.
pub fn build_library(
    project: &CompiledLocalProject,
    output_directory: &Path,
    library: &LibraryBuild,
    artifact_options: ArtifactOptions,
) -> Result<(), BuildError> {
    let entry = project
        .compiled
        .modules
        .get(&project.entry_module)
        .ok_or_else(|| BuildError::InvalidEntry("compiled package omitted its entry".to_owned()))?;
    let profile = entry.generated.metadata.profile.clone();
    let mut files = Vec::new();
    for module in &library.modules {
        let compiled = project
            .compiled
            .modules
            .get(&module.module)
            .ok_or_else(|| {
                BuildError::InvalidEntry(format!("compiled package omitted {}", module.module))
            })?;
        let output = canonical_output_path(&compiled.generated.metadata.outputs.typescript)
            .map_err(BuildError::Host)?;
        let import = format!(
            "{}{}",
            up(&module.path),
            output
                .with_extension("js")
                .to_string_lossy()
                .replace('\\', "/")
        );
        files.push((
            format!("{}.js", module.path),
            module.javascript.replace(&library.application, &import),
        ));
        files.push((
            format!("{}.d.ts", module.path),
            library_types_import(module, library),
        ));
    }
    if let Some((name, content)) = &library.types {
        files.push((format!("{name}.d.ts"), content.clone()));
    }
    publish_build(output_directory, |staging| {
        stage_project_modules(&project.compiled, staging)?;
        stage_foreign_host_directories(&project.foreign_host_directories, staging)?;
        let modules = stage_local_modules(project, staging)?;
        crate::stage_typescript_package(staging)?;
        let mut generated = project
            .compiled
            .modules
            .values()
            .map(|module| module.generated.metadata.outputs.typescript.clone())
            .collect::<Vec<_>>();
        generated.sort();
        let emit_maps = artifact_options.source_map(&profile) == SourceMapPolicy::Emit;
        stage_process_javascript(staging, &generated, emit_maps)?;
        if !emit_maps {
            remove_compiler_maps(staging)?;
        }
        for (name, content) in &files {
            let path = staging.join(name);
            if path.exists() {
                return Err(format!(
                    "a module or host file of the package is also written as {name}; rename it"
                ));
            }
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|error| format!("failed to stage {name}: {error}"))?;
            }
            fs::write(&path, content)
                .map_err(|error| format!("failed to stage {name}: {error}"))?;
        }
        prepare_marker(
            staging,
            &serde_json::json!({
                "schema": 1,
                "kind": "library",
                "profile": profile,
                "target": "process",
                "entry": files[0].0,
                "entryModule": project.entry_module,
                "modules": modules,
                "runtime": "node_modules/@seseragi/runtime",
            }),
        )?;
        crate::artifact::write_manifest(
            staging,
            BuildTarget::Process,
            &project.entry_module,
            project.compiled.modules.values(),
            None,
        )
    })
}

/// The way from a file at `path` back to the output directory.
fn up(path: &str) -> String {
    match path.matches('/').count() {
        0 => "./".to_owned(),
        depth => "../".repeat(depth),
    }
}

/// The declarations import the shared types from the output directory.
pub fn library_types_import(module: &LibraryModule, library: &LibraryBuild) -> String {
    match &library.types {
        Some((name, _)) => module.declarations.replace(
            &format!("\"./{name}.js\""),
            &format!("\"{}{name}.js\"", up(&module.path)),
        ),
        None => module.declarations.clone(),
    }
}
