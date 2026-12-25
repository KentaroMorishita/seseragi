//! `build --emit library` (spec 7.12): wrappers and declarations for the
//! modules `[exports]` names.

use crate::diagnostics::{render_diagnostics, DiagnosticDocument};
use crate::host_embedding::{report_error, write};
use seseragi_project::{BuildProfile, LoadedLocalProject, Manifest};
use seseragi_runtime::{DiagnosticFormat, LibraryBuild, LibraryModule};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub(crate) struct LibraryOptions {
    pub profile: Option<BuildProfile>,
    pub format: DiagnosticFormat,
    pub deny_warnings: bool,
    pub source_map: Option<seseragi_runtime::artifact::SourceMapPolicy>,
    /// `--emit declarations`: write only the `.d.ts` files.
    pub declarations_only: bool,
}

pub(crate) fn build(
    root: &Path,
    manifest: &Manifest,
    output_directory: &Path,
    options: LibraryOptions,
) -> Result<i32, String> {
    let manifest_path = root.join("seseragi.toml");
    // Two exports can name one module.
    let exported = manifest.exports.values().collect::<BTreeSet<_>>();
    if exported.is_empty() {
        return Err(format!(
            "{}: --emit library writes the modules [exports] names; add [exports]",
            manifest_path.display()
        ));
    }
    let profile = options
        .profile
        .or(manifest.build_profile)
        .unwrap_or_default();
    seseragi_project::read_and_validate_lockfile(root)
        .map_err(|error| format!("{}: {error}", error.code()))?;

    let mut projects = Vec::new();
    let mut merged: Option<seseragi_driver::CompiledLocalProject> = None;
    for module in exported {
        let project = match seseragi_project::load_local_project_module(root, module) {
            Ok(project) => project,
            Err(error) => {
                crate::local_project::report_load_error(&error, options.format)?;
                return Ok(2);
            }
        };
        let result = seseragi_driver::compile_local_project_with_profile(&project, Some(profile));
        let Some(compiled) =
            crate::local_project::render_compile_result(&project, result, options.format)?
        else {
            return Ok(2);
        };
        match &mut merged {
            None => merged = Some(compiled),
            Some(merged) => merge(merged, compiled),
        }
        projects.push((module.as_str().to_owned(), project));
    }
    let compiled = merged.expect("[exports] names a module");
    let warned = report_warnings(&projects, &compiled, options.format)?;

    // After the package itself, so that its own errors are reported as such.
    let traits = crate::trait_settings::read(
        root,
        manifest,
        manifest
            .exports
            .values()
            .next()
            .expect("[exports] names a module"),
        profile,
    )?;
    // A setting can name a trait of a module that no exported one imports.
    let extra = traits
        .compiled
        .iter()
        .flat_map(|project| &project.compiled.modules)
        .filter(|(name, _)| !compiled.compiled.modules.contains_key(*name))
        .map(|(name, module)| (name, &module.core_ir))
        .collect::<BTreeMap<_, _>>();
    let cores = compiled
        .compiled
        .modules
        .values()
        .map(|module| &module.core_ir)
        .chain(extra.into_values())
        .collect::<Vec<_>>();
    let entries = projects
        .iter()
        .map(|(_, project)| seseragi_project::logical_module_id(project.entry()))
        .collect::<Vec<_>>();
    let files = seseragi_backend_rust::library(
        &cores,
        &entries.iter().map(String::as_str).collect::<Vec<_>>(),
        &|module, function, index| constraint(&projects, module, function, index),
        &traits.settings,
    )
    .and_then(|library| {
        let files = library.files(profile == BuildProfile::Release)?;
        Ok((files, library.trait_records()))
    });
    let (files, records) = match files {
        Ok(files) => files,
        Err(error) => {
            let project = projects
                .iter()
                .zip(&entries)
                .find(|((_, project), _)| {
                    project.modules().any(|(identity, _)| {
                        Some(seseragi_project::logical_module_id(identity)) == error.module
                    })
                })
                .map_or(&projects[0].1, |((_, project), _)| project);
            return report_error(&error, project, &manifest_path, options.format);
        }
    };
    if warned && options.deny_warnings {
        return Ok(1);
    }
    let library = LibraryBuild {
        modules: projects
            .iter()
            .zip(&entries)
            .zip(files.modules)
            .map(|(((path, _), entry), file)| LibraryModule {
                module: entry.clone(),
                path: path.clone(),
                javascript: file.javascript,
                declarations: file.declarations,
            })
            .collect(),
        types: files
            .types
            .map(|types| (seseragi_backend_rust::LIBRARY_TYPES.to_owned(), types)),
        application: seseragi_backend_rust::APPLICATION.to_owned(),
        traits: records
            .into_iter()
            .map(|(identity, name, methods)| {
                serde_json::json!({ "trait": identity, "name": name, "methods": methods })
            })
            .collect(),
    };
    if let Some((types, _)) = &library.types {
        if let Some(module) = library.modules.iter().find(|module| module.path == *types) {
            return Err(format!(
                "{}: the exported module `{}` is also written as {types}.d.ts, the shared types; rename it",
                manifest_path.display(),
                module.path
            ));
        }
    }
    if options.declarations_only {
        let mut outputs = library
            .modules
            .iter()
            .map(|module| {
                (
                    format!("{}.d.ts", module.path),
                    seseragi_runtime::library_types_import(module, &library),
                )
            })
            .collect::<Vec<_>>();
        if let Some((name, content)) = &library.types {
            outputs.push((format!("{name}.d.ts"), content.clone()));
        }
        for (name, content) in outputs {
            let destination = output_directory.join(&name);
            let directory = destination.parent().unwrap_or(output_directory);
            let file = destination
                .file_name()
                .expect("a module path has a name")
                .to_string_lossy();
            write(directory, &file, content.as_bytes())
                .map_err(|error| format!("failed to write {}: {error}", destination.display()))?;
        }
    } else {
        seseragi_runtime::build_library(
            &compiled,
            output_directory,
            &library,
            seseragi_runtime::artifact::ArtifactOptions {
                source_map: options.source_map,
                minify: None,
            },
        )
        .map_err(|error| error.to_string())?;
    }
    println!("Built {} -> {}", root.display(), output_directory.display());
    Ok(0)
}

fn merge(
    merged: &mut seseragi_driver::CompiledLocalProject,
    other: seseragi_driver::CompiledLocalProject,
) {
    for module in other.compiled.order {
        if !merged.compiled.modules.contains_key(&module) {
            merged.compiled.order.push(module);
        }
    }
    for (name, module) in other.compiled.modules {
        merged.compiled.modules.entry(name).or_insert(module);
    }
    for directory in other.foreign_host_directories {
        if !merged.foreign_host_directories.contains(&directory) {
            merged.foreign_host_directories.push(directory);
        }
    }
}

/// Reports each module once, although several exports can import it.
fn report_warnings(
    projects: &[(String, LoadedLocalProject)],
    compiled: &seseragi_driver::CompiledLocalProject,
    format: DiagnosticFormat,
) -> Result<bool, String> {
    let mut documents = BTreeMap::new();
    for (_, project) in projects {
        let root = project.packages().root();
        for (identity, module) in project.modules() {
            let id = seseragi_project::logical_module_id(identity);
            if identity.package() != root {
                continue;
            }
            let Some(artifact) = compiled.compiled.modules.get(&id).map(|m| &m.diagnostics) else {
                continue;
            };
            if !artifact.diagnostics.is_empty() {
                documents.entry(id).or_insert(DiagnosticDocument {
                    path: &artifact.source,
                    source: module.source(),
                    artifact,
                });
            }
        }
    }
    let documents = documents.into_values().collect::<Vec<_>>();
    if documents.is_empty() {
        return Ok(false);
    }
    eprint!("{}", render_diagnostics(format, &documents)?);
    Ok(crate::local_project::has_warning(
        documents.iter().map(|document| document.artifact),
    ))
}

/// The n-th trait constraint of a public function, from its source.
fn constraint(
    projects: &[(String, LoadedLocalProject)],
    module: &str,
    function: &str,
    index: usize,
) -> Option<seseragi_backend_rust::SourceSpan> {
    let (_, source) = projects
        .iter()
        .flat_map(|(_, project)| project.modules())
        .find(|(identity, _)| seseragi_project::logical_module_id(identity) == module)?;
    let surface = seseragi_syntax::parse_surface_ast(module, source.source());
    surface.declarations.iter().find_map(|declaration| {
        let constraints = match declaration {
            seseragi_syntax::SurfaceDecl::Fn {
                name, constraints, ..
            }
            | seseragi_syntax::SurfaceDecl::EffectFn {
                name, constraints, ..
            } if name == function => constraints,
            _ => return None,
        };
        let span = &constraints.get(index)?.span;
        Some(seseragi_backend_rust::SourceSpan {
            source: source.source_path().to_string_lossy().into_owned(),
            start: span.start,
            end: span.end,
        })
    })
}
