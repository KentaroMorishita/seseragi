use seseragi_driver::{compile_core_module, CompileInput};
use std::{fs, path::PathBuf};
pub(crate) mod native_cargo;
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
    let mut provider = None;
    let mut profile = None;
    for pair in flags.chunks(2) {
        let [flag, value] = pair else {
            return Err(usage().into());
        };
        match flag.as_str() {
            "--entry" if entry.is_none() => entry = Some(value.as_str()),
            "--provider" if provider.is_none() => provider = Some(value.as_str()),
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
    let (artifact, source_paths) = compile_native(
        path,
        entry,
        ClockSelection::CommandLine(provider),
        seseragi_project::ProjectCommand::Build,
        profile.unwrap_or_default(),
    )?;
    publish_artifact(
        &artifact,
        &source_paths,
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
    profile: seseragi_project::BuildProfile,
) -> Result<(), String> {
    let package = crate::local_project::containing_package(path);
    let path = package.as_deref().unwrap_or(path);
    let path = path.to_str().ok_or("native source path must be UTF-8")?;
    let (artifact, source_paths) = compile_native(
        path,
        "main",
        ClockSelection::ToolchainDefault,
        command,
        profile,
    )?;
    publish_artifact(
        &artifact,
        &source_paths,
        destination,
        Some((std::path::Path::new(path), "main", profile)),
    )
}

/// How a native build picks the Clock provider.
#[derive(Clone, Copy)]
enum ClockSelection<'a> {
    /// `experimental` commands: only an explicit `--provider` selects one.
    CommandLine(Option<&'a str>),
    /// `run` / `build --target native`: the toolchain default applies.
    ToolchainDefault,
}

fn compile_native(
    path: &str,
    entry: &str,
    provider: ClockSelection<'_>,
    command: seseragi_project::ProjectCommand,
    profile: seseragi_project::BuildProfile,
) -> Result<(seseragi_backend_rust::RustArtifact, Vec<PathBuf>), String> {
    if std::path::Path::new(path).is_dir() {
        compile_project(path, entry, provider, command, profile)
    } else {
        if !path.ends_with(".ssrg") || !std::path::Path::new(path).is_file() {
            return Err("experimental Rust target accepts a .ssrg file or package root".into());
        }
        let source = fs::read_to_string(path).map_err(|e| e.to_string())?;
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
        let mut options = native_clock_options(provider)?;
        options.sources.insert(
            checked.core_ir.module.clone(),
            seseragi_backend_rust::RustSourceFile {
                path: seseragi_project::standalone_runtime_source_path(path),
                text: source,
            },
        );
        Ok((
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
                })?,
            vec![fs::canonicalize(path).map_err(|e| e.to_string())?],
        ))
    }
}

fn publish_artifact(
    artifact: &seseragi_backend_rust::RustArtifact,
    source_paths: &[PathBuf],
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
            native_cargo::build(path, entry, profile, &artifact.source, executable)?;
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
    let primary = seseragi_syntax::ByteRange {
        start: origin.start,
        end: origin.end,
    };
    let artifact = seseragi_syntax::DiagnosticArtifact {
        schema: 1,
        source: source_path.unwrap_or(&origin.source).to_owned(),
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
        }],
    };
    report(seseragi_driver::render_terminal_diagnostics(
        &artifact, source,
    ))
}

fn compile_project(
    path: &str,
    entry: &str,
    provider: ClockSelection<'_>,
    command: seseragi_project::ProjectCommand,
    profile: seseragi_project::BuildProfile,
) -> Result<(seseragi_backend_rust::RustArtifact, Vec<PathBuf>), String> {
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
    let mut options = native_clock_options(provider)?;
    if let Some(run) = &root.manifest().run {
        options.process.forward_signals = run.signal_mode == seseragi_project::SignalMode::Forward;
        options.process.shutdown_grace_ms = run.shutdown_grace_ms.unwrap_or(10_000);
    }
    options.sources = project
        .modules()
        .map(|(identity, module)| {
            (
                seseragi_project::logical_module_id(identity),
                seseragi_backend_rust::RustSourceFile {
                    path: module.runtime_source_path(
                        project
                            .packages()
                            .package(identity.package())
                            .expect("checked source package")
                            .root(),
                    ),
                    text: module.source().to_owned(),
                },
            )
        })
        .collect();
    let artifact = seseragi_backend_rust::emit_rust_project_with_options(
        &modules,
        &checked.entry_module,
        entry,
        &options,
    )
    .map_err(|error| project_target_error(error, &project))?;
    if artifact
        .metadata
        .capabilities
        .iter()
        .any(|c| matches!(c.as_str(), "clock-sleep" | "clock-now"))
    {
        reject_clock_manifest_pin(
            root.manifest()
                .providers
                .get("std/clock::Clock")
                .map(String::as_str),
            &manifest_path,
        )?;
        for (identity, package) in project.packages().packages() {
            if !package.manifest().provider_artifacts.is_empty()
                || (identity != project.packages().root()
                    && package
                        .manifest()
                        .providers
                        .contains_key("std/clock::Clock"))
            {
                return Err(format!("{}: SES-RUST-0001: native Clock requires the explicit native CLI selection; provider artifacts and dependency provider selections are not admitted", package.root().join("seseragi.toml").display()));
            }
        }
    }
    if artifact
        .metadata
        .capabilities
        .iter()
        .any(|capability| capability == "filesystem-async")
    {
        for (_, package) in project.packages().packages() {
            if package
                .manifest()
                .providers
                .contains_key("std/fs::FileSystem")
                || !package.manifest().provider_artifacts.is_empty()
            {
                return Err(format!("{}: SES-RUST-0001: unsupported native filesystem provider selection/artifact configuration; this target currently uses its built-in filesystem host", package.root().join("seseragi.toml").display()));
            }
        }
    }
    if artifact
        .metadata
        .capabilities
        .iter()
        .any(|capability| capability == "child-process")
    {
        for (_, package) in project.packages().packages() {
            if package
                .manifest()
                .providers
                .contains_key("std/child-process::ChildProcesses")
                || !package.manifest().provider_artifacts.is_empty()
            {
                return Err(format!("{}: SES-RUST-0001: unsupported native ChildProcesses provider selection/artifact configuration; this target currently uses its built-in child process host", package.root().join("seseragi.toml").display()));
            }
        }
    }
    if artifact
        .metadata
        .capabilities
        .iter()
        .any(|capability| capability == "random")
    {
        for (_, package) in project.packages().packages() {
            if package
                .manifest()
                .providers
                .contains_key("std/random::Random")
                || !package.manifest().provider_artifacts.is_empty()
            {
                return Err(format!("{}: SES-RUST-0001: unsupported native Random provider selection/artifact configuration; this target currently uses its built-in Random host", package.root().join("seseragi.toml").display()));
            }
        }
    }
    if artifact
        .metadata
        .capabilities
        .iter()
        .any(|capability| capability == "http-client")
    {
        for (_, package) in project.packages().packages() {
            if package
                .manifest()
                .providers
                .contains_key("std/http::HttpClient")
                || !package.manifest().provider_artifacts.is_empty()
            {
                return Err(format!("{}: SES-RUST-0001: unsupported native HttpClient provider selection/artifact configuration; this target currently uses its built-in HTTP/1.1 host", package.root().join("seseragi.toml").display()));
            }
        }
    }
    if artifact
        .metadata
        .capabilities
        .iter()
        .any(|capability| capability == "websocket-client")
    {
        for (_, package) in project.packages().packages() {
            if package
                .manifest()
                .providers
                .contains_key("std/websocket::WebSocketClient")
                || !package.manifest().provider_artifacts.is_empty()
            {
                return Err(format!("{}: SES-RUST-0001: unsupported native WebSocketClient provider selection/artifact configuration; this target currently uses its built-in WebSocket host", package.root().join("seseragi.toml").display()));
            }
        }
    }
    if artifact
        .metadata
        .capabilities
        .iter()
        .any(|capability| capability == "websocket-server")
    {
        for (_, package) in project.packages().packages() {
            if package
                .manifest()
                .providers
                .contains_key("std/websocket/server::WebSocketServer")
                || !package.manifest().provider_artifacts.is_empty()
            {
                return Err(format!("{}: SES-RUST-0001: unsupported native WebSocketServer provider selection/artifact configuration; this target currently uses its built-in WebSocket host", package.root().join("seseragi.toml").display()));
            }
        }
    }
    if artifact
        .metadata
        .capabilities
        .iter()
        .any(|capability| capability == "http-server")
    {
        for (_, package) in project.packages().packages() {
            if package
                .manifest()
                .providers
                .contains_key("std/http/server::HttpServer")
                || !package.manifest().provider_artifacts.is_empty()
            {
                return Err(format!("{}: SES-RUST-0001: unsupported native HttpServer provider selection/artifact configuration; this target currently uses its built-in HTTP/1.1 host", package.root().join("seseragi.toml").display()));
            }
        }
    }
    if artifact
        .metadata
        .capabilities
        .iter()
        .any(|capability| capability == "entropy")
    {
        for (_, package) in project.packages().packages() {
            if package
                .manifest()
                .providers
                .contains_key("std/entropy::Entropy")
                || !package.manifest().provider_artifacts.is_empty()
            {
                return Err(format!("{}: SES-RUST-0001: unsupported native Entropy provider selection/artifact configuration; this target currently uses its built-in Entropy host", package.root().join("seseragi.toml").display()));
            }
        }
    }
    let source_paths = project
        .modules()
        .map(|(_, module)| fs::canonicalize(module.source_path()).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    Ok((artifact, source_paths))
}

fn native_clock_options(
    selection: ClockSelection<'_>,
) -> Result<seseragi_backend_rust::RustTargetOptions, String> {
    use seseragi_backend_rust::{
        NativeClockProvider, NativeProviderSelectionOrigin, RustTargetOptions,
    };
    let command_line = match selection {
        ClockSelection::CommandLine(command_line) => command_line,
        ClockSelection::ToolchainDefault => {
            return Ok(RustTargetOptions {
                clock_provider: Some(NativeClockProvider::BuiltinClock),
                clock_selection_origin: NativeProviderSelectionOrigin::ToolchainDefault,
                ..RustTargetOptions::default()
            })
        }
    };
    let selected = command_line.map(|value| {
        let Some((service, provider)) = value.split_once('=') else {
            return Err("SES-RUST-0001: --provider requires std/clock::Clock=provider-identity".to_owned());
        };
        if service != "std/clock::Clock" {
            return Err(format!("SES-RUST-0001: unsupported native provider service {service}; this selection supports Clock only"));
        }
        Ok(provider)
    }).transpose()?;
    let Some(identity) = selected else {
        return Ok(RustTargetOptions::default());
    };
    let provider =
        NativeClockProvider::from_identity(identity).map_err(|error| error.to_string())?;
    Ok(RustTargetOptions {
        clock_provider: Some(provider),
        clock_selection_origin: NativeProviderSelectionOrigin::CommandLine,
        ..RustTargetOptions::default()
    })
}

fn reject_clock_manifest_pin(manifest: Option<&str>, path: &std::path::Path) -> Result<(), String> {
    if let Some(identity) = manifest {
        return Err(format!("{}: SES-RUST-0001: native Clock does not admit the target-shared manifest provider selection {identity}; use the explicit native --provider selection without a Clock manifest pin; JavaScript providers are not substituted", path.display()));
    }
    Ok(())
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
type Relocate<'a> = &'a dyn Fn(&str, &mut seseragi_syntax::DiagnosticArtifact);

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
    if command == seseragi_project::ProjectCommand::Dev {
        seseragi_project::read_and_validate_development_lockfile(path)
    } else {
        seseragi_project::read_and_validate_lockfile(path)
    }
    .map_err(|error| format!("{}: {error}", error.code()))?;
    let project = match module {
        Some(module) => seseragi_project::load_local_project_module(path, module),
        None => seseragi_project::load_local_project(path),
    }
    .map_err(|error| format!("{}: {error}", error.code()))?;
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
                format!("project compiler rejected package: {:?}", error.error())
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
    "usage: seseragi experimental emit-rust source.ssrg|package-root --entry function --output program.rs [--provider std/clock::Clock=seseragi/runtime-native#clock] | build-native source.ssrg|package-root --entry function --out-dir path [--profile development|release] [--provider std/clock::Clock=seseragi/runtime-native#clock]"
}
