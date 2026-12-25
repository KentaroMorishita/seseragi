//! `build --emit embedding|declarations|interface` (spec 11.14, 12.19): writes
//! the functions `run.exports` selects, as JavaScript a host can import, as
//! TypeScript declarations or as JSON. Only `embedding` holds JavaScript.

use crate::diagnostics::{render_diagnostics, DiagnosticDocument};
use crate::experimental::{check_project_entry, program_wasm, target_diagnostic};
use seseragi_backend_rust::{HostExportSelection, RustBackendError};
use seseragi_project::{BuildProfile, LoadedLocalProject, ProjectCommand, ProjectTarget};
use seseragi_runtime::DiagnosticFormat;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HostOutput {
    Embedding(HostTarget),
    /// A Rust crate, for `--target native`.
    NativeEmbedding,
    Declarations,
    Interface,
}

/// The host that runs an embedding. Its providers are chosen at build time.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HostTarget {
    Bun,
    Node,
    Workers,
}

impl HostTarget {
    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "bun-process" => Ok(Self::Bun),
            "node-process" => Ok(Self::Node),
            "workers" => Ok(Self::Workers),
            _ => Err("--host-target requires bun-process, node-process, or workers".to_owned()),
        }
    }

    fn providers(self) -> Result<seseragi_driver::ProjectProviderConfiguration, String> {
        match self {
            Self::Bun => seseragi_runtime::bun_process_provider_configuration(),
            Self::Node => seseragi_runtime::node_process_provider_configuration(),
            Self::Workers => seseragi_runtime::workers_provider_configuration(),
        }
    }
}

impl HostOutput {
    fn file_name(self) -> &'static str {
        match self {
            Self::Embedding(_) => "host-embedding.js",
            Self::NativeEmbedding => "Cargo.toml",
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
    source_map: Option<seseragi_runtime::artifact::SourceMapPolicy>,
    output: HostOutput,
) -> Result<i32, String> {
    let root = crate::local_project::containing_package(path).ok_or(
        "--emit embedding, declarations and interface build a package; set run.entry and run.exports in its seseragi.toml",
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
                "{}: --emit embedding, declarations and interface write the functions run.exports selects; add run.exports",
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
            "--emit embedding, declarations and interface are not supported by the web target; use --target process"
                .to_owned(),
        );
    }
    let selection = program_wasm::selection(&run.exports)?;
    let build_profile = profile.or(manifest.build_profile).unwrap_or_default();
    let bindings = std::cell::RefCell::new(None::<program_wasm::Bindings>);
    let Some((project, result)) = check_project_entry(
        &root.to_string_lossy(),
        Some(&run.entry),
        ProjectCommand::Build,
        build_profile,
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
    let interface =
        match seseragi_backend_rust::host_interface(&modules, &checked.entry_module, &exports) {
            Ok(interface) => interface,
            Err(error) => return report_error(&error, &project, &manifest_path, format),
        };
    if output == HostOutput::NativeEmbedding {
        let mut embedding = match crate::experimental::native_host_embedding(
            &project, &checked, &interface, &exports,
        )? {
            Ok(embedding) => embedding,
            Err(error) => return report_error(&error, &project, &manifest_path, format),
        };
        if warned && deny_warnings {
            return Ok(1);
        }
        replace_crates(output_directory, &mut embedding.files)?;
        for (name, content) in &embedding.files {
            let destination = output_directory.join(name);
            let directory = destination.parent().expect("a file has a directory");
            let file = destination.file_name().and_then(|name| name.to_str());
            write(directory, file.expect("a generated name"), content)
                .map_err(|error| format!("failed to write {}: {error}", destination.display()))?;
        }
        println!("Built {} -> {}", path.display(), output_directory.display());
        return Ok(0);
    }
    let content = match output {
        HostOutput::Interface => Ok(interface.to_json()),
        HostOutput::Embedding(_) | HostOutput::NativeEmbedding | HostOutput::Declarations => {
            interface.declarations()
        }
    };
    let content = match content {
        Ok(content) => content,
        Err(error) => return report_error(&error, &project, &manifest_path, format),
    };
    if let HostOutput::Embedding(target) = output {
        let embedding = match embedding(
            &project,
            &interface,
            &exports,
            &checked.entry_module,
            build_profile,
            target,
            content,
        )? {
            Ok(embedding) => embedding,
            Err(error) => return report_error(&error, &project, &manifest_path, format),
        };
        if warned && deny_warnings {
            return Ok(1);
        }
        let result =
            seseragi_driver::compile_local_project_with_profile(&project, Some(build_profile));
        let Some(compiled) = crate::local_project::render_compile_result(&project, result, format)?
        else {
            return Ok(2);
        };
        seseragi_runtime::build_host_embedding(
            &compiled,
            output_directory,
            &embedding,
            seseragi_runtime::artifact::ArtifactOptions {
                source_map,
                minify: None,
            },
        )
        .map_err(|error| error.to_string())?;
        println!("Built {} -> {}", path.display(), output_directory.display());
        return Ok(0);
    }
    if warned && deny_warnings {
        return Ok(1);
    }
    let destination = output_directory.join(output.file_name());
    write(output_directory, output.file_name(), content.as_bytes())
        .map_err(|error| format!("failed to write {}: {error}", destination.display()))?;
    println!("Built {} -> {}", path.display(), destination.display());
    Ok(0)
}

/// Selects the service and the provider of each environment field and writes
/// the table of the functions. The inner error is about the program.
fn embedding(
    project: &LoadedLocalProject,
    interface: &seseragi_backend_rust::HostInterface,
    exports: &[HostExportSelection],
    entry_module: &str,
    profile: BuildProfile,
    target: HostTarget,
    declarations: String,
) -> Result<Result<seseragi_runtime::HostEmbedding, RustBackendError>, String> {
    let artifacts = crate::provider_artifacts::read(project)?;
    let mut environment = match interface.environment() {
        Ok(environment) => environment,
        Err(error) => return Ok(Err(error)),
    };
    // A package's service carries its version here, and provider selection
    // knows it without one.
    for field in &mut environment {
        field.service = seseragi_driver::stable_external_service_identity(&field.service);
    }
    let problem =
        |field: &seseragi_backend_rust::HostEnvironmentField, code: &str, message: String| {
            let mut error = RustBackendError::from(format!(
                "`{}` needs the environment field `{}`: {message}",
                field.function, field.field
            ));
            error.code = code.to_owned();
            error.origin = Some(field.origin.clone());
            error.module = Some(entry_module.to_owned());
            error
        };
    let configuration = crate::local_project::with_root_selections(target.providers()?, project);
    let mut fields = Vec::new();
    for field in &environment {
        let service = seseragi_runtime::HostService::from_canonical(&field.service);
        let reason = match service {
            Some(service) => match seseragi_runtime::host_embedding_service(
                service,
                &configuration.context.target,
            ) {
                Ok(()) => {
                    fields.push(seseragi_runtime::HostEmbeddingField {
                        field: field.field.clone(),
                        service,
                        provider: None,
                    });
                    continue;
                }
                Err(reason) => reason,
            },
            None => "it is not a service that a host adapter provides",
        };
        return Ok(Err(problem(
            field,
            "SES-K0203",
            format!(
                "a Host Embedding cannot provide `{}`, because {reason}",
                field.service
            ),
        )));
    }
    let requirements = environment
        .iter()
        .map(|field| seseragi_driver::ServiceRequirement {
            field: field.field.clone(),
            service: field.service.clone(),
        })
        .collect::<Vec<_>>();
    let providers = match seseragi_driver::resolve_host_service_providers(
        project,
        &requirements,
        &configuration,
    ) {
        Ok(providers) => providers,
        Err((Some(index), mut diagnostic)) => {
            crate::provider_artifacts::explain(&mut diagnostic, &artifacts);
            return Ok(Err(problem(
                &environment[index],
                &diagnostic.code,
                diagnostic.message,
            )));
        }
        Err((None, diagnostic)) => {
            return Err(format!("{}: {}", diagnostic.code, diagnostic.message))
        }
    };
    for (field, provider) in fields.iter_mut().zip(providers) {
        field.provider = provider;
    }
    Ok(interface
        .export_table(exports, profile == BuildProfile::Release)
        .map(|table| seseragi_runtime::HostEmbedding {
            target: configuration.context.target.clone(),
            fields,
            definitions: table.definitions,
            functions: table.functions,
            declarations,
            bindings: exports
                .iter()
                .filter_map(|export| export.binding.clone())
                .collect(),
        }))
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

pub(crate) fn report_error(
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

/// The files under `crates/` that the last build wrote, one path a line.
const WRITTEN_CRATES: &str = "crates/.seseragi-files";

/// Removes the provider crates of the last build, whose files Cargo could
/// still find, such as a `build.rs`, and lists those of this one. Only listed
/// files are removed: the directory can hold the host's own files.
fn replace_crates(
    output_directory: &Path,
    files: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), String> {
    let list = output_directory.join(WRITTEN_CRATES);
    let written = match std::fs::read_to_string(&list) {
        Ok(written) => Some(written),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("{}: {error}", list.display())),
    };
    let crates = files
        .iter()
        .map(|(name, _)| name.as_str())
        .filter(|name| name.starts_with("crates/"))
        .collect::<Vec<_>>();
    let directory = output_directory.join("crates");
    if written.is_none() && !crates.is_empty() && directory.exists() {
        return Err(format!(
            "{} exists and was not written by seseragi; choose another --out-dir",
            directory.display()
        ));
    }
    for name in written.iter().flat_map(|written| written.lines()) {
        let inside = name.starts_with("crates/")
            && Path::new(name)
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)));
        if !inside || crates.contains(&name) {
            continue;
        }
        let path = output_directory.join(name);
        match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("failed to remove {}: {error}", path.display()));
            }
            _ => {}
        }
        // A directory that still has files stays.
        for parent in path.ancestors().skip(1) {
            if parent == directory || std::fs::remove_dir(parent).is_err() {
                break;
            }
        }
    }
    if !crates.is_empty() {
        let list = crates.join("\n") + "\n";
        // First, so that a build cut off here leaves no unlisted file.
        files.insert(0, (WRITTEN_CRATES.to_owned(), list.into_bytes()));
    } else if written.is_some() {
        std::fs::remove_file(&list)
            .map_err(|error| format!("failed to remove {}: {error}", list.display()))?;
        let _ = std::fs::remove_dir(&directory);
    }
    Ok(())
}

/// Replaces the file in one step, so a failed write leaves the previous one.
pub(crate) fn write(directory: &Path, name: &str, content: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(directory)?;
    let staged = directory.join(format!(".{name}.{}", std::process::id()));
    std::fs::write(&staged, content)
        .and_then(|()| std::fs::rename(&staged, directory.join(name)))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&staged);
        })
}
