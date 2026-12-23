//! `build --emit declarations|interface` (spec 11.14, 12.19): writes the
//! functions `run.exports` selects, as TypeScript declarations or as JSON.
//! Neither output holds JavaScript.

use crate::diagnostics::{render_diagnostics, DiagnosticDocument};
use crate::experimental::{check_project_entry, program_wasm, target_diagnostic};
use seseragi_backend_rust::{HostExportSelection, RustBackendError};
use seseragi_project::{BuildProfile, LoadedLocalProject, ProjectCommand, ProjectTarget};
use seseragi_runtime::DiagnosticFormat;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HostOutput {
    Declarations,
    Interface,
}

impl HostOutput {
    fn file_name(self) -> &'static str {
        match self {
            Self::Declarations => "host-embedding.d.ts",
            Self::Interface => "host-embedding.json",
        }
    }
}

pub(crate) fn build(
    path: &Path,
    output_directory: &Path,
    target: Option<ProjectTarget>,
    profile: Option<BuildProfile>,
    format: DiagnosticFormat,
    deny_warnings: bool,
    output: HostOutput,
) -> Result<i32, String> {
    let root = crate::local_project::containing_package(path).ok_or(
        "--emit declarations and interface build a package; set run.entry and run.exports in its seseragi.toml",
    )?;
    let manifest_path = root.join("seseragi.toml");
    let source = std::fs::read_to_string(&manifest_path)
        .map_err(|error| format!("failed to read {}: {error}", manifest_path.display()))?;
    let manifest = seseragi_project::parse_manifest(&source)
        .map_err(|error| format!("{}: {}: {error}", manifest_path.display(), error.code()))?;
    let run = manifest
        .run
        .as_ref()
        .filter(|run| !run.exports.is_empty())
        .ok_or_else(|| {
            format!(
                "{}: --emit declarations and interface write the functions run.exports selects; add run.exports",
                manifest_path.display()
            )
        })?;
    let web = match target {
        Some(target) => target == ProjectTarget::Web,
        None => run
            .target
            .as_ref()
            .is_some_and(|target| target.as_str() == "web"),
    };
    if web {
        return Err(
            "--emit declarations and interface are not supported by the web target; use --target process"
                .to_owned(),
        );
    }
    let selection = program_wasm::selection(&run.exports)?;
    let bindings = std::cell::RefCell::new(None::<program_wasm::Bindings>);
    let Some((project, result)) = check_project_entry(
        &root.to_string_lossy(),
        Some(&run.entry),
        ProjectCommand::Build,
        profile.or(manifest.build_profile).unwrap_or_default(),
        &|entry| {
            let bound = selection.bind(entry, "Host Embedding");
            let extension = bound.extension.clone();
            *bindings.borrow_mut() = Some(bound);
            extension
        },
        &|entry, artifact| {
            if let Some(bindings) = bindings.borrow().as_ref() {
                bindings.relocate(entry, artifact);
            }
        },
        format,
    )?
    else {
        return Ok(2);
    };
    let Some(checked) = crate::local_project::render_compile_result(&project, result, format)?
    else {
        return Ok(2);
    };
    let warned = report_retained(&project, &checked, format)?;

    let instantiations = bindings
        .into_inner()
        .map(|bindings| bindings.instantiations)
        .unwrap_or_default();
    let exports = selection
        .names
        .iter()
        .map(|name| {
            let instance = instantiations
                .iter()
                .find(|instance| &instance.name == name);
            HostExportSelection {
                name: name.clone(),
                function: instance.map_or(name, |instance| &instance.function).clone(),
                binding: instance.map(|instance| instance.binding.clone()),
            }
        })
        .collect::<Vec<_>>();
    let modules = checked
        .compiled
        .order
        .iter()
        .map(|id| &checked.compiled.modules[id].core_ir)
        .collect::<Vec<_>>();
    let content = seseragi_backend_rust::host_interface(&modules, &checked.entry_module, &exports)
        .and_then(|interface| match output {
            HostOutput::Declarations => interface.declarations(),
            HostOutput::Interface => Ok(interface.to_json()),
        });
    let content = match content {
        Ok(content) => content,
        Err(error) => return report_error(&error, &project, &manifest_path, format),
    };
    if warned && deny_warnings {
        return Ok(1);
    }
    let destination = output_directory.join(output.file_name());
    write(output_directory, output.file_name(), &content)
        .map_err(|error| format!("failed to write {}: {error}", destination.display()))?;
    println!("Built {} -> {}", path.display(), destination.display());
    Ok(0)
}

/// Prints the diagnostics kept for the root package's modules and says
/// whether any is a Warning, as other package builds do (12.13).
fn report_retained(
    project: &LoadedLocalProject,
    checked: &seseragi_driver::CoreLocalProject,
    format: DiagnosticFormat,
) -> Result<bool, String> {
    let root = project.packages().root();
    let documents = project
        .modules()
        .filter(|(identity, _)| identity.package() == root)
        .filter_map(|(identity, module)| {
            let artifact = &checked
                .compiled
                .modules
                .get(&seseragi_project::logical_module_id(identity))?
                .diagnostics;
            (!artifact.diagnostics.is_empty()).then(|| DiagnosticDocument {
                path: &artifact.source,
                source: module.source(),
                artifact,
            })
        })
        .collect::<Vec<_>>();
    if documents.is_empty() {
        return Ok(false);
    }
    eprint!("{}", render_diagnostics(format, &documents)?);
    Ok(crate::local_project::has_warning(
        documents.iter().map(|document| document.artifact),
    ))
}

fn report_error(
    error: &RustBackendError,
    project: &LoadedLocalProject,
    manifest_path: &Path,
    format: DiagnosticFormat,
) -> Result<i32, String> {
    let module = project
        .modules()
        .find(|(identity, _)| Some(seseragi_project::logical_module_id(identity)) == error.module)
        .map(|(_, module)| module);
    let (Some(module), Some(origin)) = (module, &error.origin) else {
        return Err(format!("{}: {error}", manifest_path.display()));
    };
    let path = module.source_path().to_string_lossy();
    let artifact = target_diagnostic(error, origin, &path);
    let document = DiagnosticDocument {
        path: &path,
        source: module.source(),
        artifact: &artifact,
    };
    eprint!("{}", render_diagnostics(format, &[document])?);
    Ok(2)
}

/// Replaces the file in one step, so a failed write leaves the previous one.
fn write(directory: &Path, name: &str, content: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(directory)?;
    let staged = directory.join(format!(".{name}.{}", std::process::id()));
    std::fs::write(&staged, content)
        .and_then(|()| std::fs::rename(&staged, directory.join(name)))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&staged);
        })
}
