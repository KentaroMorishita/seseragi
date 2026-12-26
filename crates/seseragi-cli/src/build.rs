use std::path::Path;

use crate::diagnostics::{render_diagnostics, DiagnosticDocument};
use crate::host_embedding::{HostOutput, HostTarget};
use crate::local_project::{compatible_targets, validate_file_target};
use crate::target::Target;
use seseragi_driver::{compile_module, CompileInput};
use seseragi_project::{select_project_target, ProjectCommand, ProjectTarget};
use seseragi_runtime::{main_contract, BuildTarget, DiagnosticFormat};

/// How a standard build reports diagnostics (12.13, 12.19).
#[derive(Clone, Copy)]
struct Reporting {
    format: DiagnosticFormat,
    /// `--deny-warnings`: a Warning fails the build with exit 1 before any
    /// output is written; the diagnostic keeps its severity and code.
    deny_warnings: bool,
}

/// What a standard build writes (12.19).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Emit {
    JavaScript,
    /// Check only: diagnostics are reported and no output is written.
    None,
    /// The functions `run.exports` selects for a Host Embedding (11.14).
    Host(HostOutput),
    /// The modules `[exports]` names, for TypeScript callers (7.12).
    Library,
}

impl Emit {
    fn parse(value: &str) -> Result<Self, String> {
        match value {
            "javascript" => Ok(Self::JavaScript),
            "none" => Ok(Self::None),
            "library" => Ok(Self::Library),
            "declarations" => Ok(Self::Host(HostOutput::Declarations)),
            "interface" => Ok(Self::Host(HostOutput::Interface)),
            "embedding" => Ok(Self::Host(HostOutput::Embedding(HostTarget::Bun))),
            _ => Err(
                "--emit requires javascript, library, embedding, declarations, interface, or none"
                    .to_owned(),
            ),
        }
    }
}

pub(crate) fn build(arguments: &[String]) -> Result<i32, String> {
    let mut path = None;
    let mut output_directory = None;
    let mut target = None;
    let mut profile = None;
    let mut source_map = None;
    let mut diagnostic_format = None;
    let mut deny_warnings = false;
    let mut emit = None;
    let mut host_target = None;
    let mut locked = false;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--out-dir" => {
                if output_directory.is_some() {
                    return Err("--out-dir may only be specified once".to_owned());
                }
                index += 1;
                output_directory = Some(
                    arguments
                        .get(index)
                        .filter(|value| !value.is_empty())
                        .ok_or_else(|| "--out-dir requires a directory".to_owned())?
                        .clone(),
                );
            }
            "--profile" => {
                if profile.is_some() {
                    return Err("--profile may only be specified once".to_owned());
                }
                index += 1;
                profile = Some(seseragi_project::BuildProfile::parse(
                    arguments.get(index).ok_or("--profile requires a value")?,
                )?);
            }
            "--emit" => {
                if emit.is_some() {
                    return Err("--emit may only be specified once".to_owned());
                }
                index += 1;
                emit = Some(Emit::parse(
                    arguments.get(index).ok_or("--emit requires a value")?,
                )?);
            }
            "--host-target" => {
                if host_target.is_some() {
                    return Err("--host-target may only be specified once".to_owned());
                }
                index += 1;
                host_target = Some(HostTarget::parse(
                    arguments
                        .get(index)
                        .ok_or("--host-target requires a value")?,
                )?);
            }
            "--source-map" => {
                if source_map.is_some() {
                    return Err("--source-map may only be specified once".to_owned());
                }
                index += 1;
                source_map = Some(match arguments.get(index).map(String::as_str) {
                    Some("emit") => seseragi_runtime::artifact::SourceMapPolicy::Emit,
                    Some("omit") => seseragi_runtime::artifact::SourceMapPolicy::Omit,
                    _ => return Err("--source-map requires emit or omit".to_owned()),
                });
            }
            "--diagnostic-format" => {
                if diagnostic_format.is_some() {
                    return Err("--diagnostic-format may only be specified once".to_owned());
                }
                index += 1;
                diagnostic_format = Some(match arguments.get(index).map(String::as_str) {
                    Some("text") => DiagnosticFormat::Text,
                    Some("json") => DiagnosticFormat::Json,
                    _ => return Err("--diagnostic-format requires text or json".to_owned()),
                });
            }
            "--deny-warnings" => {
                if deny_warnings {
                    return Err("--deny-warnings may only be specified once".to_owned());
                }
                deny_warnings = true;
            }
            "--locked" => {
                if locked {
                    return Err("--locked may only be specified once".to_owned());
                }
                locked = true;
            }
            "--target" => {
                if target.is_some() {
                    return Err("--target may only be specified once".to_owned());
                }
                index += 1;
                target = Some(match arguments.get(index).map(String::as_str) {
                    Some(value) => Target::parse(value)?,
                    None => {
                        return Err(
                            "--target requires `process`, `web`, `wasm` or `native`".to_owned()
                        )
                    }
                });
            }
            argument if argument.starts_with('-') => {
                return Err(format!("unknown build option `{argument}`"));
            }
            argument if path.is_none() => path = Some(argument.to_owned()),
            argument => return Err(format!("unexpected build argument `{argument}`")),
        }
        index += 1;
    }
    let output_directory = output_directory.unwrap_or_else(|| "dist".to_owned());
    let path = path.ok_or_else(|| "build requires a source file or package path".to_owned())?;
    crate::local_project::reject_other_file(Path::new(&path), ProjectCommand::Build)?;
    if let Some(host_target) = host_target {
        let Some(Emit::Host(HostOutput::Embedding(selected))) = &mut emit else {
            return Err("--host-target requires --emit embedding".to_owned());
        };
        *selected = host_target;
    }
    let reporting = Reporting {
        format: diagnostic_format.unwrap_or(DiagnosticFormat::Text),
        deny_warnings,
    };
    // The native and wasm builds report their own text diagnostics.
    let standard_only = || {
        if diagnostic_format == Some(DiagnosticFormat::Json) || deny_warnings {
            Err("--diagnostic-format json and --deny-warnings are not supported by the native or wasm target".to_owned())
        } else {
            Ok(())
        }
    };
    let stale = || Ok::<_, String>(locked && !crate::lock::is_current(Path::new(&path))?);
    if target == Some(Target::Native) {
        standard_only()?;
        if source_map.is_some() {
            return Err("--source-map is not supported by the native target".into());
        }
        let embedding = match emit {
            None => false,
            Some(Emit::Host(HostOutput::Embedding(_))) if host_target.is_none() => true,
            Some(Emit::Host(HostOutput::Embedding(_))) => {
                return Err("--host-target is not supported by the native target".into())
            }
            Some(_) => return Err("the native target supports only --emit embedding".into()),
        };
        if stale()? {
            return Ok(1);
        }
        if embedding {
            let built = crate::host_embedding::build(
                Path::new(&path),
                Path::new(&output_directory),
                None,
                profile,
                reporting.format,
                reporting.deny_warnings,
                None,
                HostOutput::NativeEmbedding,
            );
            return crate::lock::stale_status(locked, built);
        }
        let built = crate::experimental::build_native(
            Path::new(&path),
            Path::new(&output_directory),
            ProjectCommand::Build,
            profile,
        )
        .map(|()| {
            println!("Built {} -> {}", path, output_directory);
            0
        });
        return crate::lock::stale_status(locked, built);
    }
    if let Some(root) = wasm_package(Path::new(&path), target.and_then(Target::project))? {
        standard_only()?;
        if source_map.is_some() {
            return Err("--source-map is not supported by the wasm target".into());
        }
        if emit.is_some() {
            return Err("--emit is not supported by the wasm target".into());
        }
        if stale()? {
            return Ok(1);
        }
        let Some(built) = crate::experimental::program_wasm::build_package_program(
            &root,
            ProjectCommand::Build,
            profile,
            Path::new(&output_directory),
        )?
        else {
            return Ok(2);
        };
        println!("Built {} -> {}", path, built.display());
        return Ok(0);
    }
    if stale()? {
        return Ok(1);
    }
    if let Some((root, manifest)) = library_package(Path::new(&path), emit)? {
        if target.is_some_and(|target| target.project() != Some(ProjectTarget::Process)) {
            return Err("a library is built for the process target; remove --target".to_owned());
        }
        let built = crate::library::build(
            &root,
            &manifest,
            Path::new(&output_directory),
            crate::library::LibraryOptions {
                profile,
                format: reporting.format,
                deny_warnings: reporting.deny_warnings,
                source_map,
                declarations_only: emit == Some(Emit::Host(HostOutput::Declarations)),
            },
        );
        return crate::lock::stale_status(locked, built);
    }
    if emit == Some(Emit::Library) {
        return Err(
            "--emit library builds a package; set [exports] in its seseragi.toml".to_owned(),
        );
    }
    if let Some(Emit::Host(output)) = emit {
        let built = crate::host_embedding::build(
            Path::new(&path),
            Path::new(&output_directory),
            target.and_then(Target::project),
            profile,
            reporting.format,
            reporting.deny_warnings,
            source_map,
            output,
        );
        return crate::lock::stale_status(locked, built);
    }
    let built = build_path(
        Path::new(&path),
        Path::new(&output_directory),
        target.and_then(Target::project),
        profile,
        source_map,
        reporting,
        emit.unwrap_or(Emit::JavaScript),
    );
    crate::lock::stale_status(locked, built)
}

/// The package to build as a library: `--emit library` selects one, and a
/// package with `[exports]` and without `[run]` is one already.
fn library_package(
    path: &Path,
    emit: Option<Emit>,
) -> Result<Option<(std::path::PathBuf, seseragi_project::Manifest)>, String> {
    let path = &std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let root = crate::local_project::containing_package(path)
        .or_else(|| path.is_dir().then(|| path.to_owned()));
    let Some(root) = root else {
        return Ok(None);
    };
    let manifest_path = root.join("seseragi.toml");
    let manifest = std::fs::read_to_string(&manifest_path)
        .map_err(|error| error.to_string())
        .and_then(|source| {
            seseragi_project::parse_manifest(&source)
                .map_err(|error| format!("{}: {error}", error.code()))
        });
    let manifest = match manifest {
        Ok(manifest) => manifest,
        Err(error) if emit == Some(Emit::Library) => {
            return Err(format!("{}: {error}", manifest_path.display()))
        }
        // The ordinary package build reports it.
        Err(_) => return Ok(None),
    };
    let selected = match emit {
        Some(Emit::Library) => true,
        None | Some(Emit::JavaScript | Emit::Host(HostOutput::Declarations)) => {
            manifest.run.is_none() && !manifest.exports.is_empty()
        }
        Some(Emit::None | Emit::Host(_)) => false,
    };
    Ok(selected.then_some((root, manifest)))
}

/// The package root when the wasm target is selected, by the invocation or
/// by `run.target`. The wasm target builds a package's `run.entry` and
/// `run.exports`, so a single source file cannot select it.
pub(crate) fn wasm_package(
    path: &Path,
    invocation: Option<ProjectTarget>,
) -> Result<Option<std::path::PathBuf>, String> {
    let path = &std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let root = crate::local_project::containing_package(path)
        .or_else(|| path.is_dir().then(|| path.to_owned()));
    let Some(root) = root else {
        return if invocation == Some(ProjectTarget::Wasm) {
            Err("the wasm target builds a package; set run.entry and run.exports in its seseragi.toml".into())
        } else {
            Ok(None)
        };
    };
    let selected = match invocation {
        Some(target) => target == ProjectTarget::Wasm,
        None => {
            let manifest = root.join("seseragi.toml");
            let Ok(source) = std::fs::read_to_string(&manifest) else {
                return Ok(None);
            };
            // Other manifest errors belong to the ordinary package build.
            seseragi_project::parse_manifest(&source)
                .ok()
                .and_then(|manifest| manifest.run)
                .and_then(|run| run.target)
                .is_some_and(|target| target.as_str() == "wasm")
        }
    };
    Ok(selected.then_some(root))
}

fn build_path(
    path: &Path,
    output_directory: &Path,
    target: Option<ProjectTarget>,
    profile: Option<seseragi_project::BuildProfile>,
    source_map: Option<seseragi_runtime::artifact::SourceMapPolicy>,
    reporting: Reporting,
    emit: Emit,
) -> Result<i32, String> {
    if let Some(package) = crate::local_project::containing_package(path) {
        build_package(
            &package,
            output_directory,
            target,
            profile,
            source_map,
            reporting,
            emit,
        )
    } else if path.is_dir() {
        build_package(
            path,
            output_directory,
            target,
            profile,
            source_map,
            reporting,
            emit,
        )
    } else {
        build_file(
            path,
            output_directory,
            target,
            profile,
            source_map,
            reporting,
            emit,
        )
    }
}

fn build_file(
    path: &Path,
    output_directory: &Path,
    target: Option<ProjectTarget>,
    profile: Option<seseragi_project::BuildProfile>,
    source_map: Option<seseragi_runtime::artifact::SourceMapPolicy>,
    reporting: Reporting,
    emit: Emit,
) -> Result<i32, String> {
    if path.extension().and_then(|extension| extension.to_str()) != Some("ssrg") {
        return Err("build expects a .ssrg source file".to_owned());
    }
    let source = seseragi_source::read_source(path)
        .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
    let source_name = path.to_string_lossy();
    let compiled = match compile_module(
        CompileInput::new(&source_name, "single-file/main", &source)
            .with_profile(profile.unwrap_or_default()),
    ) {
        Ok(compiled) => compiled,
        Err(diagnostics) => {
            let document = DiagnosticDocument {
                path: &source_name,
                source: &source,
                artifact: &diagnostics,
            };
            eprint!("{}", render_diagnostics(reporting.format, &[document])?);
            return Ok(2);
        }
    };
    if !compiled.diagnostics.diagnostics.is_empty() {
        let document = DiagnosticDocument {
            path: &source_name,
            source: &source,
            artifact: &compiled.diagnostics,
        };
        eprint!("{}", render_diagnostics(reporting.format, &[document])?);
    }
    let contract =
        main_contract(&compiled).map_err(|error| format!("invalid entry point: {error}"))?;
    let mut compatible = compatible_targets(&contract);
    compatible.retain(|target| validate_file_target(&source_name, &source, *target).is_ok());
    let selection = select_project_target(
        ProjectCommand::Build,
        target,
        None,
        target.is_none().then_some(compatible.as_slice()),
    )
    .map_err(|error| error.to_string())?;
    validate_file_target(&source_name, &source, selection.target)?;
    if reporting.deny_warnings
        && crate::local_project::has_warning(std::iter::once(&compiled.diagnostics))
    {
        return Ok(1);
    }
    if emit == Emit::None {
        println!("Checked {}", path.display());
        return Ok(0);
    }
    let source_context = seseragi_runtime::SourceFileContext::new(path)?;
    seseragi_runtime::build_main_with_source_context(
        &compiled,
        output_directory,
        build_target(selection.target),
        seseragi_runtime::ProcessRunOptions::default(),
        seseragi_runtime::artifact::ArtifactOptions {
            source_map,
            minify: None,
        },
        &source_context,
    )
    .map_err(|error| error.to_string())?;
    println!("Built {} -> {}", path.display(), output_directory.display());
    Ok(0)
}

fn build_package(
    path: &Path,
    output_directory: &Path,
    target: Option<ProjectTarget>,
    profile: Option<seseragi_project::BuildProfile>,
    source_map: Option<seseragi_runtime::artifact::SourceMapPolicy>,
    reporting: Reporting,
    emit: Emit,
) -> Result<i32, String> {
    let Some(prepared) = crate::local_project::prepare_package_build(
        path,
        ProjectCommand::Build,
        target,
        profile,
        reporting.format,
    )?
    else {
        return Ok(2);
    };
    let compiled = prepared.project;
    if compiled.report_retained(reporting.format)? && reporting.deny_warnings {
        return Ok(1);
    }
    if emit == Emit::None {
        println!("Checked {}", path.display());
        return Ok(0);
    }
    let programs = prepared.programs;
    seseragi_runtime::build_local_project_with_programs(
        &compiled.compiled,
        output_directory,
        build_target(compiled.target),
        compiled.process_run_options,
        seseragi_runtime::artifact::ArtifactOptions {
            source_map,
            minify: None,
        },
        &programs,
    )
    .map_err(|error| error.to_string())?;
    println!("Built {} -> {}", path.display(), output_directory.display());
    Ok(0)
}

fn build_target(target: ProjectTarget) -> BuildTarget {
    match target {
        ProjectTarget::Process => BuildTarget::Process,
        ProjectTarget::Web => BuildTarget::Web,
        ProjectTarget::Wasm => unreachable!("the wasm target builds a program WASM library"),
    }
}
