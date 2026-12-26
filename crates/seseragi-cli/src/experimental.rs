use seseragi_driver::{compile_core_module, CompileInput};
use std::{fs, path::PathBuf};
pub(crate) mod native_cargo;
pub(crate) mod native_clients;
pub(crate) mod native_embedded_crates;
pub(crate) mod native_provider_crates;
pub(crate) mod native_provider_vendor;
pub(crate) mod native_providers;
pub(crate) mod native_toolchain;
pub(crate) mod output;
pub(crate) mod program_wasm;

pub(crate) fn run(arguments: &[String]) -> Result<i32, String> {
    if let [operation, arguments @ ..] = arguments {
        if operation == "build-wasm" {
            return program_wasm::run(arguments);
        }
    }
    let [operation, path, flags @ ..] = arguments else {
        return Err(usage().into());
    };
    let native = match operation.as_str() {
        "emit-rust" => false,
        "build-native" => true,
        _ => return Err(usage().into()),
    };
    let mut entry = None;
    let mut destination = None;
    let mut providers = Vec::new();
    let mut profile = None;
    for pair in flags.chunks(2) {
        let [flag, value] = pair else {
            return Err(usage().into());
        };
        match flag.as_str() {
            "--entry" if entry.is_none() => entry = Some(value.as_str()),
            "--provider" => providers.push(native_providers::parse_flag(value)?),
            "--profile" if native && profile.is_none() => {
                profile = Some(seseragi_project::BuildProfile::parse(value)?)
            }
            "--output" if !native && destination.is_none() => {
                destination = Some(PathBuf::from(value))
            }
            "--out-dir" if native && destination.is_none() => {
                destination = Some(PathBuf::from(value))
            }
            _ => return Err(usage().into()),
        }
    }
    let entry = entry.ok_or_else(|| usage().to_owned())?;
    let destination = destination.ok_or_else(|| usage().to_owned())?;
    let (artifact, source_paths, providers) = compile_native(
        path,
        entry,
        NativeSelection::CommandLine(&providers),
        seseragi_project::ProjectCommand::Build,
        profile.unwrap_or_default(),
        false,
    )?;
    publish_artifact(
        &artifact,
        &source_paths,
        &providers,
        &destination,
        native.then_some((
            std::path::Path::new(path),
            entry,
            profile.unwrap_or_default(),
        )),
    )?;
    if native {
        println!("{}", destination.join(output::EXECUTABLE).display());
    } else {
        println!("{}", destination.display());
    }
    Ok(0)
}

pub(crate) fn build_native(
    path: &std::path::Path,
    destination: &std::path::Path,
    command: seseragi_project::ProjectCommand,
    profile: Option<seseragi_project::BuildProfile>,
) -> Result<(), String> {
    let package = crate::local_project::containing_package(path);
    let path = package.as_deref().unwrap_or(path);
    let profile = selected_profile(path, profile);
    let path = path.to_str().ok_or("native source path must be UTF-8")?;
    let (artifact, source_paths, providers) = compile_native(
        path,
        "main",
        NativeSelection::ToolchainDefault,
        command,
        profile,
        true,
    )?;
    publish_artifact(
        &artifact,
        &source_paths,
        &providers,
        destination,
        Some((std::path::Path::new(path), "main", profile)),
    )
}

/// The profile of a build (14.11): the invocation's, then the root manifest's,
/// then development. Loading the package reports a manifest that is not valid.
fn selected_profile(
    path: &std::path::Path,
    invocation: Option<seseragi_project::BuildProfile>,
) -> seseragi_project::BuildProfile {
    invocation
        .or_else(|| {
            let source = fs::read_to_string(path.join("seseragi.toml")).ok()?;
            seseragi_project::parse_manifest(&source)
                .ok()?
                .build_profile
        })
        .unwrap_or_default()
}

use native_providers::NativeSelection;

fn compile_native(
    path: &str,
    entry: &str,
    provider: NativeSelection<'_>,
    command: seseragi_project::ProjectCommand,
    profile: seseragi_project::BuildProfile,
    check_targets: bool,
) -> Result<NativeCompiled, String> {
    if std::path::Path::new(path).is_dir() {
        compile_project(path, entry, provider, command, profile, check_targets)
    } else {
        if !path.ends_with(".ssrg") || !std::path::Path::new(path).is_file() {
            return Err("experimental Rust target accepts a .ssrg file or package root".into());
        }
        let source = seseragi_source::read_source(path).map_err(|e| e.to_string())?;
        let checked = compile_core_module(
            CompileInput::new(path, "experimental/main", &source).with_profile(profile),
        )
        .map_err(|diagnostics| {
            report(seseragi_driver::render_terminal_diagnostics(
                &diagnostics,
                &source,
            ))
        })?;
        if !checked.diagnostics.diagnostics.is_empty() {
            eprint!(
                "{}",
                seseragi_driver::render_terminal_diagnostics(&checked.diagnostics, &source)
            );
        }
        // A single file has no manifest: only the command line selects.
        let explicit = native_providers::explicit_selections(provider, None)?;
        let mut configuration = native_providers::configuration(&explicit)?;
        configuration.entry_module = checked.core_ir.module.clone();
        let input = seseragi_driver::ProjectModuleInput::new(
            path,
            &checked.core_ir.module,
            &source,
            "main.rs",
        );
        if check_targets {
            seseragi_driver::validate_module_targets(&input, &configuration.context.target)
                .map_err(|diagnostic| {
                    crate::local_project::render_provider_diagnostic(&diagnostic)
                })?;
        }
        let has_requirements = entry == "main"
            && seseragi_driver::main_provider_requirements(&checked.typed_hir).is_ok();
        let resolution = native_providers::resolve(has_requirements, || {
            seseragi_driver::resolve_main_service_providers(
                &checked.typed_hir,
                &input,
                &configuration,
            )
        });
        let mut options =
            native_providers::target_options(&explicit, resolution.as_ref().map(Result::as_ref))?;
        options.sources.insert(
            checked.core_ir.module.clone(),
            seseragi_backend_rust::RustSourceFile {
                path: seseragi_project::standalone_runtime_source_path(path),
                text: source,
            },
        );
        let mut artifact =
            seseragi_backend_rust::emit_rust_module_with_options(&checked.core_ir, entry, &options)
                .map_err(|error| {
                    target_error(
                        error,
                        Some(path),
                        options
                            .sources
                            .get(&checked.core_ir.module)
                            .map(|file| file.text.as_str()),
                    )
                })?;
        let resolution = resolution
            .transpose()
            .map_err(|diagnostic| native_providers::render(&diagnostic, &explicit))?;
        native_providers::admit(
            &native_providers::used_services(resolution.as_ref(), &artifact.metadata.capabilities),
            &explicit,
            None,
        )?;
        native_providers::add_receipts(
            &mut artifact.metadata,
            resolution.as_ref(),
            &explicit,
            &std::collections::BTreeMap::from([(
                path.to_owned(),
                seseragi_project::standalone_runtime_source_path(path),
            )]),
        )?;
        let clients = native_clients::linked(&artifact, &options);
        Ok((
            artifact,
            vec![fs::canonicalize(path).map_err(|e| e.to_string())?],
            native_cargo::LinkedProviders {
                clients,
                external: Vec::new(),
            },
        ))
    }
}

/// A compiled native program: its artifact, its source files, and the
/// provider crates it links.
type NativeCompiled = (
    seseragi_backend_rust::RustArtifact,
    Vec<PathBuf>,
    native_cargo::LinkedProviders,
);

fn publish_artifact(
    artifact: &seseragi_backend_rust::RustArtifact,
    source_paths: &[PathBuf],
    providers: &native_cargo::LinkedProviders,
    destination: &std::path::Path,
    native: Option<(&std::path::Path, &str, seseragi_project::BuildProfile)>,
) -> Result<(), String> {
    // Target admission precedes filesystem changes. Prepare all outputs before
    // replacing the checked destination leaves together.
    let selected = if native.is_some() {
        output::Destination::Native(destination)
    } else {
        output::Destination::Rust(destination)
    };
    output::publish(selected, source_paths, |staged| {
        fs::write(&staged.rust, &artifact.source).map_err(|e| e.to_string())?;
        fs::write(
            &staged.metadata,
            serde_json::to_string_pretty(&artifact.metadata).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        if let Some(executable) = &staged.executable {
            let (path, entry, profile) = native.expect("native output has a build input");
            native_cargo::build(
                path,
                entry,
                profile,
                &artifact.source,
                executable,
                providers,
            )?;
        }
        Ok(())
    })?;
    Ok(())
}

/// Writes rendered diagnostics to stderr and returns the reported error.
pub(crate) fn report(rendered: String) -> String {
    eprint!("{rendered}");
    crate::REPORTED.to_owned()
}

/// Reports a backend error like any other diagnostic: `file:line:column`,
/// the code and the source line. An error without a source position stays a
/// one-line message.
pub(crate) fn target_error(
    error: seseragi_backend_rust::RustBackendError,
    source_path: Option<&str>,
    source: Option<&str>,
) -> String {
    let (Some(origin), Some(source)) = (&error.origin, source) else {
        return match &error.origin {
            Some(origin) => format!("{}: {error}", source_path.unwrap_or(&origin.source)),
            None => error.to_string(),
        };
    };
    let artifact = target_diagnostic(&error, origin, source_path.unwrap_or(&origin.source));
    report(seseragi_driver::render_terminal_diagnostics(
        &artifact, source,
    ))
}

pub(crate) fn target_diagnostic(
    error: &seseragi_backend_rust::RustBackendError,
    origin: &seseragi_backend_rust::SourceSpan,
    source_path: &str,
) -> seseragi_syntax::DiagnosticArtifact {
    let primary = seseragi_syntax::ByteRange {
        start: origin.start,
        end: origin.end,
    };
    seseragi_syntax::DiagnosticArtifact {
        schema: 1,
        source: source_path.to_owned(),
        position_encoding: "utf-8".to_owned(),
        diagnostics: vec![seseragi_syntax::Diagnostic {
            id: "target:0".to_owned(),
            code: error.code.clone(),
            severity: seseragi_syntax::DiagnosticSeverity::Error,
            message_key: "target.unsupported-feature".to_owned(),
            primary,
            related: vec![seseragi_syntax::RelatedDiagnostic {
                source: None,
                message: error.message.clone(),
                primary,
            }],
            fixes: Vec::new(),
            type_difference: None,
            inference_conflict: None,
        }],
    }
}

fn compile_project(
    path: &str,
    entry: &str,
    provider: NativeSelection<'_>,
    command: seseragi_project::ProjectCommand,
    profile: seseragi_project::BuildProfile,
    check_targets: bool,
) -> Result<NativeCompiled, String> {
    let (project, checked) = load_checked_project_entry_with_profile(
        path,
        None,
        command,
        profile,
        &|_| String::new(),
        &|_, _| {},
    )?
    .ok_or("project compiler did not produce a checked entry")?;
    let modules = checked
        .compiled
        .order
        .iter()
        .map(|id| &checked.compiled.modules[id].core_ir)
        .collect::<Vec<_>>();
    let root = project
        .packages()
        .package(project.packages().root())
        .expect("checked root package");
    let manifest_path = root.root().join("seseragi.toml");
    let lockfile = if command == seseragi_project::ProjectCommand::Dev {
        seseragi_project::read_and_validate_development_lockfile(path)
    } else {
        seseragi_project::read_and_validate_lockfile(path)
    }
    .map_err(|error| format!("{}: {error}", error.code()))?;
    let artifacts = crate::provider_artifacts::read(&project)?;
    let explicit = native_providers::explicit_selections(
        provider,
        Some((&root.manifest().providers, manifest_path.as_path())),
    )?
    .with_artifacts(&artifacts, &lockfile.packages)?;
    let configuration = native_providers::configuration(&explicit)?;
    if check_targets {
        for (identity, module) in project.modules() {
            let input = seseragi_driver::ProjectModuleInput::new(
                module.source_path().to_string_lossy(),
                seseragi_project::logical_module_id(identity),
                module.source(),
                "",
            );
            seseragi_driver::validate_module_targets(&input, &configuration.context.target)
                .map_err(|diagnostic| {
                    crate::local_project::render_provider_diagnostic(&diagnostic)
                })?;
        }
    }
    let entry_hir = &checked
        .compiled
        .modules
        .get(&checked.entry_module)
        .ok_or("project compiler did not check its entry module")?
        .typed_hir;
    let has_requirements =
        entry == "main" && seseragi_driver::main_provider_requirements(entry_hir).is_ok();
    let resolution = native_providers::resolve(has_requirements, || {
        seseragi_driver::resolve_core_local_project_providers(&project, entry_hir, configuration)
    });
    let mut options =
        native_providers::target_options(&explicit, resolution.as_ref().map(Result::as_ref))?;
    if let Some(run) = &root.manifest().run {
        options.process.forward_signals = run.signal_mode == seseragi_project::SignalMode::Forward;
        options.process.shutdown_grace_ms = run.shutdown_grace_ms.unwrap_or(10_000);
    }
    let (foreign_bridges, bridge_crates) = native_provider_crates::foreign_bridges(&project)?;
    options.foreign_bridges = foreign_bridges;
    options.sources = runtime_sources(project.packages(), project.modules());
    let mut artifact = seseragi_backend_rust::emit_rust_project_with_options(
        &modules,
        &checked.entry_module,
        entry,
        &options,
    )
    .map_err(|error| project_target_error(error, &project))?;
    let resolution = resolution
        .transpose()
        .map_err(|diagnostic| native_providers::render(&diagnostic, &explicit))?;
    native_providers::admit(
        &native_providers::used_services(resolution.as_ref(), &artifact.metadata.capabilities),
        &explicit,
        Some(&project),
    )?;
    native_providers::check_lock(&lockfile, resolution.as_ref(), &explicit)?;
    let relative_sources = project
        .modules()
        .map(|(identity, module)| {
            (
                module.source_path().to_string_lossy().into_owned(),
                module.runtime_source_path(
                    project
                        .packages()
                        .package(identity.package())
                        .expect("checked source package")
                        .root(),
                ),
            )
        })
        .collect();
    native_providers::add_receipts(
        &mut artifact.metadata,
        resolution.as_ref(),
        &explicit,
        &relative_sources,
    )?;
    let source_paths = project
        .modules()
        .map(|(_, module)| fs::canonicalize(module.source_path()).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    let mut linked = explicit.linked(&options);
    for bridge in bridge_crates {
        if !linked
            .iter()
            .any(|crate_| crate_.directory == bridge.directory)
        {
            linked.push(bridge);
        }
    }
    let linked = native_cargo::LinkedProviders {
        clients: native_clients::linked(&artifact, &options),
        external: linked,
    };
    Ok((artifact, source_paths, linked))
}

/// The Rust crate of `build --target native --emit embedding` (spec 11.14).
/// The inner error is about the program.
pub(crate) fn native_host_embedding(
    project: &seseragi_project::LoadedLocalProject,
    checked: &seseragi_driver::CoreLocalProject,
    interface: &seseragi_backend_rust::HostInterface,
    exports: &[seseragi_backend_rust::HostExportSelection],
) -> Result<
    Result<seseragi_backend_rust::NativeHostEmbedding, seseragi_backend_rust::RustBackendError>,
    String,
> {
    let environment = match interface.environment() {
        Ok(environment) => environment,
        Err(error) => return Ok(Err(error)),
    };
    let problem = |index: usize, code: &str, message: String| {
        let field: &seseragi_backend_rust::HostEnvironmentField = &environment[index];
        let mut error = seseragi_backend_rust::RustBackendError::from(format!(
            "`{}` needs the environment field `{}`: {message}",
            field.function, field.field
        ));
        error.code = code.to_owned();
        error.origin = Some(field.origin.clone());
        error.module = Some(checked.entry_module.clone());
        error
    };
    let requirements = environment
        .iter()
        .map(|field| seseragi_driver::ServiceRequirement {
            field: field.field.clone(),
            service: seseragi_driver::stable_external_service_identity(&field.service),
        })
        .collect::<Vec<_>>();
    if let Some((index, requirement)) = requirements
        .iter()
        .enumerate()
        .find(|(_, requirement)| !native_providers::embedded_service(&requirement.service))
    {
        return Ok(Err(problem(
            index,
            "SES-K0203",
            format!(
                "a native Host Embedding cannot provide `{}`",
                requirement.service
            ),
        )));
    }
    let root = project
        .packages()
        .package(project.packages().root())
        .expect("checked root package");
    let manifest = root.manifest();
    let manifest_path = root.root().join("seseragi.toml");
    let lockfile = seseragi_project::read_and_validate_lockfile(root.root())
        .map_err(|error| format!("{}: {error}", error.code()))?;
    let artifacts = crate::provider_artifacts::read(project)?;
    let mut explicit = native_providers::explicit_selections(
        NativeSelection::ToolchainDefault,
        Some((&manifest.providers, manifest_path.as_path())),
    )?
    .with_artifacts(&artifacts, &lockfile.packages)?;
    let providers = match seseragi_driver::resolve_host_service_providers(
        project,
        &requirements,
        &native_providers::configuration(&explicit)?,
    ) {
        Ok(providers) => providers,
        Err((Some(index), diagnostic)) => {
            return Ok(Err(problem(index, &diagnostic.code, diagnostic.message)))
        }
        Err((None, diagnostic)) => {
            return Err(format!("{}: {}", diagnostic.code, diagnostic.message))
        }
    };
    for (requirement, provider) in requirements.iter().zip(providers) {
        if let Some(provider) = provider {
            explicit.select(&requirement.service, &provider.provider);
        }
    }
    let mut options = native_providers::target_options(&explicit, None)?;
    let (foreign_bridges, bridge_crates) = native_provider_crates::foreign_bridges(project)?;
    options.foreign_bridges = foreign_bridges;
    options.sources = runtime_sources(project.packages(), project.modules());
    let modules = checked
        .compiled
        .order
        .iter()
        .map(|id| &checked.compiled.modules[id].core_ir)
        .collect::<Vec<_>>();
    let mut embedding = match seseragi_backend_rust::emit_native_host_embedding(
        &modules,
        &checked.entry_module,
        interface,
        exports,
        &options,
        manifest.package.name.as_str(),
    ) {
        Ok(embedding) => embedding,
        Err(error) => return Ok(Err(error)),
    };
    native_providers::admit(
        &native_providers::used_services(None, &embedding.artifact.metadata.capabilities),
        &explicit,
        Some(project),
    )?;
    let mut external = explicit.linked(&options);
    for bridge in bridge_crates {
        // The package can have a bridge that no function of the program uses.
        let used = options.foreign_bridges.values().any(|foreign| {
            foreign.crate_name == bridge.library
                && embedding
                    .artifact
                    .source
                    .contains(&format!("({}::{},", foreign.crate_name, foreign.export))
        });
        if used
            && !external
                .iter()
                .any(|crate_| crate_.directory == bridge.directory)
        {
            external.push(bridge);
        }
    }
    let crates = native_embedded_crates::EmbeddedCrates::new(
        &embedding.name,
        native_clients::linked(&embedding.artifact, &options),
        &external,
    )?;
    for warning in &crates.warnings {
        eprintln!("{}: warning: {warning}", manifest_path.display());
    }
    embedding.add_crates(&crates.dependencies, crates.files);
    Ok(Ok(embedding))
}

fn project_target_error(
    error: seseragi_backend_rust::RustBackendError,
    project: &seseragi_project::LoadedLocalProject,
) -> String {
    let module = error.module.as_deref().and_then(|id| {
        project
            .modules()
            .find(|(identity, _)| seseragi_project::logical_module_id(identity) == id)
            .map(|(_, module)| module)
    });
    let path = module.map(|module| module.source_path().to_string_lossy());
    target_error(error, path.as_deref(), module.map(|module| module.source()))
}

// `extension` gives, from the entry module's source, the source text added
// after it, such as the checked bindings of instantiated program WASM exports.
/// `relocate` receives the entry module's own source and each diagnostic
/// artifact of the entry module, to move diagnostics off `extension`.
pub(crate) type Relocate<'a> = &'a dyn Fn(&str, &mut seseragi_syntax::DiagnosticArtifact);

fn load_checked_project_entry_for_command(
    path: &str,
    module: Option<&seseragi_project::ModulePath>,
    command: seseragi_project::ProjectCommand,
    extension: &dyn Fn(&str) -> String,
    relocate: Relocate<'_>,
) -> Result<
    Option<(
        seseragi_project::LoadedLocalProject,
        seseragi_driver::CoreLocalProject,
    )>,
    String,
> {
    load_checked_project_entry_with_profile(
        path,
        module,
        command,
        seseragi_project::BuildProfile::Development,
        extension,
        relocate,
    )
}

/// A loaded package and the outcome of checking it, not yet reported.
type EntryCheck = (
    seseragi_project::LoadedLocalProject,
    Result<seseragi_driver::CoreLocalProject, seseragi_driver::LocalProjectCompileError>,
);

/// Loads a package from the given entry module and checks it, with
/// `extension` added after that module. `None` means the load error was
/// already reported in `format`.
pub(crate) fn check_project_entry(
    path: &str,
    module: Option<&seseragi_project::ModulePath>,
    command: seseragi_project::ProjectCommand,
    profile: seseragi_project::BuildProfile,
    extension: &dyn Fn(&str) -> String,
    relocate: Relocate<'_>,
    format: seseragi_runtime::DiagnosticFormat,
) -> Result<Option<EntryCheck>, String> {
    let lockfile = if command == seseragi_project::ProjectCommand::Dev {
        seseragi_project::read_and_validate_development_lockfile(path)
    } else {
        seseragi_project::read_and_validate_lockfile(path)
    };
    if let Err(error) = lockfile {
        crate::local_project::report_lock_error(&error, format)?;
        return Ok(None);
    }
    let loaded = match module {
        Some(module) => seseragi_project::load_local_project_module(path, module),
        None => seseragi_project::load_local_project(path),
    };
    let project = match loaded {
        Ok(project) => project,
        Err(error) => {
            crate::local_project::report_load_error(&error, format)?;
            return Ok(None);
        }
    };
    let entry_id = seseragi_project::logical_module_id(project.entry());
    let original = project
        .modules()
        .find(|(identity, _)| *identity == project.entry())
        .expect("a loaded project contains its entry module")
        .1
        .source()
        .to_owned();
    let overlay = {
        let (_, entry) = project
            .modules()
            .find(|(identity, _)| *identity == project.entry())
            .expect("a loaded project contains its entry module");
        let extension = extension(entry.source());
        (!extension.is_empty()).then(|| {
            seseragi_project::SourceOverlay::new(
                entry.source_path(),
                format!("{}{extension}", entry.source()),
            )
        })
    };
    let project = if let Some(overlay) = overlay {
        match module {
            Some(module) => {
                seseragi_project::load_local_project_module_with_overlays(path, module, [overlay])
            }
            None => seseragi_project::load_local_project_with_overlays(path, [overlay]),
        }
        .map_err(|error| format!("{}: {error}", error.code()))?
    } else {
        project
    };
    let mut result = seseragi_driver::compile_core_local_project_with_profile(&project, profile);
    match &mut result {
        Err(error) => match error.error_mut() {
            seseragi_driver::ProjectCompileError::Diagnostics { modules } => {
                for module in modules
                    .iter_mut()
                    .filter(|module| module.module == entry_id)
                {
                    relocate(&original, &mut module.diagnostics);
                }
            }
            seseragi_driver::ProjectCompileError::Compile {
                module,
                error: seseragi_driver::LinkedCompileError::Diagnostics(diagnostics),
            } if *module == entry_id => relocate(&original, diagnostics),
            _ => {}
        },
        Ok(checked) => {
            if let Some(module) = checked.compiled.modules.get_mut(&entry_id) {
                relocate(&original, &mut module.diagnostics);
            }
        }
    }
    Ok(Some((project, result)))
}

fn load_checked_project_entry_with_profile(
    path: &str,
    module: Option<&seseragi_project::ModulePath>,
    command: seseragi_project::ProjectCommand,
    profile: seseragi_project::BuildProfile,
    extension: &dyn Fn(&str) -> String,
    relocate: Relocate<'_>,
) -> Result<
    Option<(
        seseragi_project::LoadedLocalProject,
        seseragi_driver::CoreLocalProject,
    )>,
    String,
> {
    let Some((project, result)) = check_project_entry(
        path,
        module,
        command,
        profile,
        extension,
        relocate,
        seseragi_runtime::DiagnosticFormat::Text,
    )?
    else {
        return if command == seseragi_project::ProjectCommand::Dev {
            Ok(None)
        } else {
            Err(crate::REPORTED.to_owned())
        };
    };
    let checked = if command == seseragi_project::ProjectCommand::Dev {
        let Some(checked) = crate::local_project::render_compile_result(
            &project,
            result,
            seseragi_runtime::DiagnosticFormat::Text,
        )?
        else {
            return Ok(None);
        };
        checked
    } else {
        result.map_err(|error| {
            if let seseragi_driver::ProjectCompileError::Diagnostics { modules } = error.error() {
                report(
                    modules
                        .iter()
                        .map(|diagnostics| {
                            let source = project
                                .modules()
                                .find(|(identity, _)| {
                                    seseragi_project::logical_module_id(identity)
                                        == diagnostics.module
                                })
                                .expect("diagnostics belong to a loaded module")
                                .1
                                .source();
                            seseragi_driver::render_terminal_diagnostics(
                                &diagnostics.diagnostics,
                                source,
                            )
                        })
                        .collect::<String>(),
                )
            } else {
                format!("project compiler rejected package: {}", error.error())
            }
        })?
    };
    for (id, module) in &checked.compiled.modules {
        if !module.diagnostics.diagnostics.is_empty() {
            let source = project
                .modules()
                .find(|(identity, _)| seseragi_project::logical_module_id(identity) == *id)
                .expect("checked module was loaded")
                .1
                .source();
            eprint!(
                "{}",
                seseragi_driver::render_terminal_diagnostics(&module.diagnostics, source)
            );
        }
    }
    Ok(Some((project, checked)))
}

fn usage() -> &'static str {
    "usage: seseragi experimental emit-rust source.ssrg|package-root --entry function --output program.rs [--provider service=provider-identity ...] | build-native source.ssrg|package-root --entry function --out-dir path [--profile development|release] [--provider service=provider-identity ...]"
}

/// The source files that native runtime diagnostics name, by module.
pub(crate) fn runtime_sources<'a>(
    packages: &seseragi_project::LocalPackageGraph,
    modules: impl Iterator<
        Item = (
            &'a seseragi_project::ModuleIdentity,
            &'a seseragi_project::LoadedModule,
        ),
    >,
) -> std::collections::BTreeMap<String, seseragi_backend_rust::RustSourceFile> {
    modules
        .map(|(identity, module)| {
            (
                seseragi_driver::test_aware_module_id(identity),
                seseragi_backend_rust::RustSourceFile {
                    path: module.runtime_source_path(
                        packages
                            .package(identity.package())
                            .expect("checked source package")
                            .root(),
                    ),
                    text: module.source().to_owned(),
                },
            )
        })
        .collect()
}
