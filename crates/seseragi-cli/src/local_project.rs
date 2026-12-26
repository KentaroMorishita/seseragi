use seseragi_driver::{
    compile_local_project_with_profile, resolve_local_project_providers, CompiledLocalProject,
    LinkedCompileError, ProjectCompileError,
};
use seseragi_project::{
    select_project_target, LocalProjectLoadError, LockError, ProjectCommand, ProjectTarget,
    SourceDiagnostics,
};
use seseragi_runtime::{
    project_main_contract, validate_target, DiagnosticFormat, ExecutionTarget, ProcessRunOptions,
    ProcessSignalMode, RandomSeed,
};
use std::path::{Component, Path, PathBuf};

use crate::diagnostics::{render_diagnostics, DiagnosticDocument};

/// The nearest directory at or above `path` that has a `seseragi.toml`.
///
/// The result keeps the spelling of `path` for as long as it names the parent
/// directories. `.` and `..` do not, so the walk continues from the real path.
/// A path that does not exist belongs to no package, so a mistyped file name
/// is an error instead of a run of the package around it.
pub(crate) fn containing_package(path: &Path) -> Option<PathBuf> {
    let mut directory = if path.is_dir() {
        path.to_owned()
    } else if path.exists() {
        named_parent(path)?
    } else {
        return None;
    };
    loop {
        if directory.join("seseragi.toml").is_file() {
            return Some(directory);
        }
        directory = match directory.components().next_back()? {
            Component::Normal(_) => named_parent(&directory)?,
            Component::CurDir | Component::ParentDir => {
                directory.canonicalize().ok()?.parent()?.to_owned()
            }
            Component::RootDir | Component::Prefix(_) => return None,
        };
    }
}

/// `run`, `build` and `dev` take a file of a package for the package. A file
/// that the package does not start from would be left out without a word, so it
/// is an error (12.19).
pub(crate) fn reject_other_file(path: &Path, command: ProjectCommand) -> Result<(), String> {
    let is_source = path
        .extension()
        .is_some_and(|extension| extension == "ssrg");
    let Some(package) = containing_package(path).filter(|_| is_source && path.is_file()) else {
        return Ok(());
    };
    // The command reports a manifest that is not valid or names no entry.
    let Some(manifest) = std::fs::read_to_string(package.join("seseragi.toml"))
        .ok()
        .and_then(|source| seseragi_project::parse_manifest(&source).ok())
    else {
        return Ok(());
    };
    let mut modules = manifest
        .run
        .iter()
        .map(|run| &run.entry)
        .collect::<Vec<_>>();
    if command != ProjectCommand::Run {
        modules.extend(manifest.exports.values());
        modules.extend(
            manifest
                .web
                .iter()
                .flat_map(|web| web.programs.values().map(|program| &program.module)),
        );
    }
    let Some(first) = modules.first() else {
        return Ok(());
    };
    let source = package.join(manifest.layout.source.as_str());
    let file =
        |module: &seseragi_project::ModulePath| source.join(format!("{}.ssrg", module.as_str()));
    let named = path.canonicalize().ok();
    if modules
        .iter()
        .any(|module| file(module).canonicalize().ok() == named)
    {
        return Ok(());
    }
    Err(format!(
        "{} is not where the package starts; `seseragi {} {}` starts from {}",
        path.display(),
        command.as_str(),
        package.display(),
        file(first).display()
    ))
}

/// `Path::parent`, with the current directory spelled `.` instead of empty.
fn named_parent(path: &Path) -> Option<PathBuf> {
    let parent = path.parent()?;
    Some(if parent.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        parent.to_owned()
    })
}

pub(crate) enum LocalProjectCompilation {
    Compiled(ResolvedLocalProject),
    Diagnostics,
}

pub(crate) struct ResolvedLocalProject {
    pub compiled: seseragi_driver::CompiledLocalProject,
    pub target: ProjectTarget,
    pub process_run_options: ProcessRunOptions,
    pub source_snapshots: Vec<(PathBuf, Vec<u8>)>,
    /// Non-error diagnostics the compiler kept for root-package modules, as
    /// (path, source, diagnostics). Dependencies get no new warnings (12.13).
    pub retained: Vec<(String, String, seseragi_syntax::DiagnosticArtifact)>,
}

impl ResolvedLocalProject {
    /// Prints the retained diagnostics, as a single-file compile does, and
    /// says whether any of them is a Warning for `--deny-warnings` (12.13).
    pub(crate) fn report_retained(&self, format: DiagnosticFormat) -> Result<bool, String> {
        if self.retained.is_empty() {
            return Ok(false);
        }
        let documents = self
            .retained
            .iter()
            .map(|(path, source, artifact)| DiagnosticDocument {
                path,
                source,
                artifact,
            })
            .collect::<Vec<_>>();
        eprint!("{}", render_diagnostics(format, &documents)?);
        Ok(has_warning(
            self.retained.iter().map(|(_, _, artifact)| artifact),
        ))
    }
}

/// A release build with a fixed `hash_seed` works, but its `Map` and `Set`
/// layout is predictable (11.1).
fn fixed_hash_seed_warning(
    project: &seseragi_project::LoadedLocalProject,
    profile: Option<seseragi_project::BuildProfile>,
) -> Option<(String, String, seseragi_syntax::DiagnosticArtifact)> {
    let root = project.packages().package(project.packages().root())?;
    let profile = profile.or(root.manifest().build_profile);
    if profile != Some(seseragi_project::BuildProfile::Release) {
        return None;
    }
    let run = root.manifest().run.as_ref()?;
    if run.hash_seed == seseragi_project::RunSeed::Entropy {
        return None;
    }
    let path = root.root().join("seseragi.toml");
    let source = std::fs::read_to_string(&path).ok()?;
    let warning = seseragi_project::SourceDiagnostics::fixed_hash_seed(&path, &source)?;
    Some((
        warning.artifact.source.clone(),
        warning.source,
        warning.artifact,
    ))
}

/// Whether any of the artifacts holds a Warning.
pub(crate) fn has_warning<'a>(
    artifacts: impl IntoIterator<Item = &'a seseragi_syntax::DiagnosticArtifact>,
) -> bool {
    artifacts.into_iter().any(|artifact| {
        artifact
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == seseragi_syntax::DiagnosticSeverity::Warning)
    })
}

pub(crate) struct PreparedPackageBuild {
    pub project: ResolvedLocalProject,
    pub programs: Vec<seseragi_runtime::ProgramWasmAssets>,
}

// Standard build and dev use the same checked producer, UI compile and snapshot.
pub(crate) fn prepare_package_build(
    path: &Path,
    command: ProjectCommand,
    target: Option<ProjectTarget>,
    profile: Option<seseragi_project::BuildProfile>,
    diagnostic_format: DiagnosticFormat,
) -> Result<Option<PreparedPackageBuild>, String> {
    let loaded = match seseragi_project::load_local_project(path) {
        Ok(loaded) => loaded,
        Err(error) => {
            report_load_error(&error, diagnostic_format)?;
            return Ok(None);
        }
    };
    let root_package = loaded
        .packages()
        .package(loaded.packages().root())
        .expect("loaded root package");
    if command == ProjectCommand::Dev {
        // A process manifest must be rejected before any program Rust compiler
        // starts. Keep the same shared target selection as the UI compilation.
        select_project_target(
            command,
            target,
            root_package
                .manifest()
                .run
                .as_ref()
                .and_then(|run| run.target.as_ref()),
            None,
        )
        .map_err(|error| error.to_string())?;
    }
    let mut original_inputs = loaded
        .modules()
        .map(|(_, module)| {
            (
                module.source_path().to_owned(),
                module.source().as_bytes().to_vec(),
            )
        })
        .collect::<Vec<_>>();
    for (_, package) in loaded.packages().packages() {
        let manifest = package.root().join("seseragi.toml");
        original_inputs.push((
            manifest.clone(),
            std::fs::read(manifest).map_err(|e| e.to_string())?,
        ));
    }
    let mut programs = if let Some(web) = &root_package.manifest().web {
        if !web.programs.is_empty() && target.is_some_and(|target| target != ProjectTarget::Web) {
            return Err("web.programs requires --target web".into());
        }
        let Some(programs) = crate::experimental::program_wasm::package_assets(
            root_package.root(),
            &web.programs,
            command,
            profile
                .or(root_package.manifest().build_profile)
                .unwrap_or_default(),
        )?
        else {
            return Ok(None);
        };
        programs
    } else {
        Vec::new()
    };
    let mut produced = Vec::new();
    for program in &programs {
        use sha2::{Digest, Sha256};
        let metadata: serde_json::Value =
            serde_json::from_slice(&program.files["program-wasm.json"])
                .map_err(|e| e.to_string())?;
        produced.push(seseragi_project::GeneratedProgramRuntime::new(
            loaded.packages().root().clone(),
            program.name.clone(),
            metadata["module"]
                .as_str()
                .ok_or("program owner missing")?
                .to_owned(),
            format!("{:x}", Sha256::digest(&program.files["program.mjs"])),
        ));
    }
    let compiled = match compile_path_with_programs(
        path,
        command,
        target,
        diagnostic_format,
        profile,
        &produced,
    )? {
        LocalProjectCompilation::Compiled(compiled) => compiled,
        LocalProjectCompilation::Diagnostics => return Ok(None),
    };
    for program in &mut programs {
        program.inputs.extend(original_inputs.clone());
        program.inputs.extend(compiled.source_snapshots.clone());
    }
    Ok(Some(PreparedPackageBuild {
        project: compiled,
        programs,
    }))
}

/// Compiles without the lockfile on disk, with the packages of the one that
/// `lock update` is making.
/// `baseline` is the compiled package, which every target shares. The first
/// call fills it.
pub(crate) fn compile_path_unlocked(
    path: &Path,
    command: ProjectCommand,
    invocation_target: Option<ProjectTarget>,
    diagnostic_format: DiagnosticFormat,
    packages: &[seseragi_project::LockPackage],
    baseline: &mut Option<CompiledLocalProject>,
) -> Result<LocalProjectCompilation, String> {
    compile_path_inner(
        path,
        command,
        invocation_target,
        diagnostic_format,
        Some(packages),
        None,
        &[],
        baseline,
    )
}

pub(crate) fn compile_path_with_profile(
    path: &Path,
    command: ProjectCommand,
    invocation_target: Option<ProjectTarget>,
    diagnostic_format: DiagnosticFormat,
    profile: Option<seseragi_project::BuildProfile>,
) -> Result<LocalProjectCompilation, String> {
    compile_path_with_programs(
        path,
        command,
        invocation_target,
        diagnostic_format,
        profile,
        &[],
    )
}

pub(crate) fn compile_path_with_programs(
    path: &Path,
    command: ProjectCommand,
    invocation_target: Option<ProjectTarget>,
    diagnostic_format: DiagnosticFormat,
    profile: Option<seseragi_project::BuildProfile>,
    programs: &[seseragi_project::GeneratedProgramRuntime],
) -> Result<LocalProjectCompilation, String> {
    compile_path_inner(
        path,
        command,
        invocation_target,
        diagnostic_format,
        None,
        profile,
        programs,
        &mut None,
    )
}

fn compile_path_inner(
    path: &Path,
    command: ProjectCommand,
    invocation_target: Option<ProjectTarget>,
    diagnostic_format: DiagnosticFormat,
    unlocked: Option<&[seseragi_project::LockPackage]>,
    profile: Option<seseragi_project::BuildProfile>,
    programs: &[seseragi_project::GeneratedProgramRuntime],
    baseline: &mut Option<CompiledLocalProject>,
) -> Result<LocalProjectCompilation, String> {
    let lockfile = if unlocked.is_some() {
        Ok(None)
    } else if command == ProjectCommand::Dev {
        seseragi_project::read_and_validate_development_lockfile(path).map(Some)
    } else {
        seseragi_project::read_and_validate_lockfile(path).map(Some)
    };
    let lockfile = match lockfile {
        Ok(lockfile) => lockfile,
        Err(error) => {
            report_lock_error(&error, diagnostic_format)?;
            return Ok(LocalProjectCompilation::Diagnostics);
        }
    };
    let project = match seseragi_project::load_local_project(path) {
        Ok(project) => project,
        Err(error) => {
            report_load_error(&error, diagnostic_format)?;
            return Ok(LocalProjectCompilation::Diagnostics);
        }
    };
    if command == ProjectCommand::Dev
        && project
            .packages()
            .package(project.packages().root())
            .and_then(|package| package.manifest().web.as_ref())
            .is_some_and(|web| !web.programs.is_empty() && programs.is_empty())
    {
        return Err(
            "configured program WASM requires its checked producer before dev compilation".into(),
        );
    }
    let mut source_snapshots = project
        .modules()
        .map(|(_, module)| {
            (
                module.source_path().to_owned(),
                module.source().as_bytes().to_vec(),
            )
        })
        .collect::<Vec<_>>();
    for (_, package) in project.packages().packages() {
        let path = package.root().join("seseragi.toml");
        source_snapshots.push((
            path.clone(),
            std::fs::read(path).map_err(|e| e.to_string())?,
        ));
    }
    // Explicit targets and dev defaults can be checked before semantic compile.
    if let Some(target) =
        invocation_target.or((command == ProjectCommand::Dev).then_some(ProjectTarget::Web))
    {
        preflight_foreign_runtime(&project, target, diagnostic_format, programs)?;
    }
    let artifacts = crate::provider_artifacts::read(&project)?;
    let process_run_options = project_run_options(&project);
    if baseline.is_none() {
        *baseline = render_compile_result(
            &project,
            compile_local_project_with_profile(&project, profile),
            diagnostic_format,
        )?;
    }
    let Some(baseline) = baseline else {
        return Ok(LocalProjectCompilation::Diagnostics);
    };
    let manifest_target = project
        .packages()
        .package(project.packages().root())
        .expect("local project graph contains its root manifest")
        .manifest()
        .run
        .as_ref()
        .and_then(|run| run.target.as_ref());
    let contract = project_main_contract(&baseline.compiled, &baseline.entry_module)
        .map_err(|error| format!("invalid entry point: {error}"))?;
    let compatible_targets = compatible_targets(&contract);
    let infer_from_capabilities = command == ProjectCommand::Build
        && invocation_target.is_none()
        && manifest_target.is_none();
    let selection = select_project_target(
        command,
        invocation_target,
        manifest_target,
        infer_from_capabilities.then_some(compatible_targets.as_slice()),
    )
    .map_err(|error| error.to_string())?;
    preflight_foreign_runtime(&project, selection.target, diagnostic_format, programs)?;
    let (result, provider_target) = match selection.target {
        ProjectTarget::Process => {
            let mut configuration = with_root_selections(
                seseragi_runtime::bun_process_provider_configuration()?,
                &project,
            );
            crate::provider_artifacts::add_candidates(
                &mut configuration,
                &artifacts,
                unlocked
                    .or(lockfile
                        .as_ref()
                        .map(|lockfile| lockfile.packages.as_slice()))
                    .unwrap_or_default(),
            )?;
            let provider_target = configuration.context.target.clone();
            let resolved = resolve_local_project_providers(&project, baseline, configuration);
            let result = match resolved {
                Err(error)
                    if matches!(
                        error.error(),
                        ProjectCompileError::Provider { diagnostic }
                            if diagnostic.code == "SES-K0203"
                                && !diagnostic
                                    .details
                                    .reasons
                                    .iter()
                                    .any(|reason| reason == "standard-module-target")
                                && !artifacts.iter().any(|artifact| {
                                    diagnostic.details.provider.as_ref()
                                        == Some(&artifact.manifest.identity)
                                })
                    ) =>
                {
                    Ok(baseline.clone())
                }
                Ok(compiled) => Ok(compiled),
                other => other,
            };
            (result, provider_target)
        }
        ProjectTarget::Web => {
            let configuration = with_root_selections(
                seseragi_runtime::browser_provider_configuration()?,
                &project,
            );
            let provider_target = configuration.context.target.clone();
            (
                resolve_local_project_providers(&project, baseline, configuration),
                provider_target,
            )
        }
        // `build` and `dev` build the wasm target's program before reaching
        // the TS pipeline, and `run` rejects it during target selection.
        ProjectTarget::Wasm => {
            return Err("the wasm target builds a program WASM library, not a TS app".into())
        }
    };
    let result = result.map_err(|mut error| {
        if let ProjectCompileError::Provider { diagnostic } = error.error_mut() {
            crate::provider_artifacts::explain(diagnostic, &artifacts);
        }
        error
    });
    Ok(
        match render_compile_result(&project, result, diagnostic_format)? {
            Some(mut compiled) => {
                crate::provider_artifacts::stage_selected(&mut compiled, &artifacts)?;
                if let Some(lockfile) = lockfile {
                    let expected = lockfile
                        .providers
                        .into_iter()
                        .filter(|provider| provider.target == provider_target)
                        .collect::<Vec<_>>();
                    let actual = compiled
                        .compiled
                        .provider_resolution
                        .as_ref()
                        .map(|resolution| resolution.lock.project_lock_selections())
                        .unwrap_or_default();
                    if expected != actual {
                        return Err(
                        "SES-K0102: seseragi.lock is stale: provider selection metadata changed; run `seseragi lock update` explicitly"
                            .to_owned(),
                    );
                    }
                }
                let root = project.packages().root();
                let mut retained = project
                    .modules()
                    .filter(|(identity, _)| identity.package() == root)
                    .filter_map(|(identity, module)| {
                        let artifact = &compiled
                            .compiled
                            .modules
                            .get(&seseragi_project::logical_module_id(identity))?
                            .diagnostics;
                        (!artifact.diagnostics.is_empty()).then(|| {
                            (
                                artifact.source.clone(),
                                module.source().to_owned(),
                                artifact.clone(),
                            )
                        })
                    })
                    .collect::<Vec<_>>();
                if command == ProjectCommand::Build {
                    retained.extend(fixed_hash_seed_warning(&project, profile));
                }
                LocalProjectCompilation::Compiled(ResolvedLocalProject {
                    source_snapshots,
                    compiled,
                    target: selection.target,
                    process_run_options,
                    retained,
                })
            }
            None => LocalProjectCompilation::Diagnostics,
        },
    )
}

fn project_run_options(project: &seseragi_project::LoadedLocalProject) -> ProcessRunOptions {
    let run = project
        .packages()
        .package(project.packages().root())
        .and_then(|package| package.manifest().run.as_ref());
    let Some(run) = run else {
        return ProcessRunOptions::default();
    };
    ProcessRunOptions {
        signal_mode: match run.signal_mode {
            seseragi_project::SignalMode::Cancel => ProcessSignalMode::Cancel,
            seseragi_project::SignalMode::Forward => ProcessSignalMode::Forward,
        },
        shutdown_grace_ms: run.shutdown_grace_ms.unwrap_or(10_000),
        hash_seed: match run.hash_seed {
            seseragi_project::RunSeed::Entropy => RandomSeed::Entropy,
            seseragi_project::RunSeed::Fixed(value) => RandomSeed::Fixed(value),
        },
        random_seed: match run.random_seed {
            seseragi_project::RunSeed::Entropy => RandomSeed::Entropy,
            seseragi_project::RunSeed::Fixed(value) => RandomSeed::Fixed(value),
        },
        diagnostic_format: seseragi_runtime::DiagnosticFormat::Text,
        show_internals: false,
        arguments: Vec::new(),
    }
}

pub(crate) fn compatible_targets(contract: &seseragi_runtime::MainContract) -> Vec<ProjectTarget> {
    ProjectTarget::ALL
        .into_iter()
        .filter(|target| {
            let target = match target {
                ProjectTarget::Process => ExecutionTarget::Process,
                ProjectTarget::Web => ExecutionTarget::Browser,
                ProjectTarget::Wasm => return false,
            };
            validate_target(contract, target).is_ok()
        })
        .collect()
}

/// Rejects a single-file program that imports a standard module `target` does
/// not have. A package gets this check from its provider configuration.
pub(crate) fn validate_file_target(
    source_name: &str,
    source: &str,
    target: ProjectTarget,
) -> Result<(), String> {
    let target = match target {
        ProjectTarget::Process => "bun-process",
        ProjectTarget::Web => "browser",
        ProjectTarget::Wasm => return Ok(()),
    };
    let input =
        seseragi_driver::ProjectModuleInput::new(source_name, "single-file/main", source, "");
    seseragi_driver::validate_module_targets(&input, target)
        .map_err(|diagnostic| render_provider_diagnostic(&diagnostic))
}

/// Adds the providers that the root manifest selects (spec 15.13).
pub(crate) fn with_root_selections(
    mut configuration: seseragi_driver::ProjectProviderConfiguration,
    project: &seseragi_project::LoadedLocalProject,
) -> seseragi_driver::ProjectProviderConfiguration {
    let packages = project.packages();
    if let Some(root) = packages.package(packages.root()) {
        configuration.context.explicit = root.manifest().providers.clone();
    }
    configuration
}

/// Renders a provider resolution diagnostic (spec 15.14) as one error.
pub(crate) fn render_provider_diagnostic(
    diagnostic: &seseragi_driver::ProjectProviderDiagnostic,
) -> String {
    let origin = diagnostic.trace.as_ref().map_or_else(String::new, |trace| {
        format!("\n  at {}:{}..{}", trace.source, trace.start, trace.end)
    });
    let compatible = if diagnostic.details.compatible_targets.is_empty() {
        String::new()
    } else {
        format!(
            "\n  compatible targets: {}",
            diagnostic.details.compatible_targets.join(", ")
        )
    };
    let target = diagnostic
        .details
        .target
        .as_ref()
        .map_or_else(String::new, |target| format!("\n  target: {target}"));
    format!(
        "{} {}: {}{}{}{}",
        diagnostic.code, diagnostic.label, diagnostic.message, origin, target, compatible
    )
}

/// Prints the diagnostics of a package that could not be loaded. An error
/// that points at no source position is returned as a message instead.
pub(crate) fn report_load_error(
    error: &LocalProjectLoadError,
    diagnostic_format: DiagnosticFormat,
) -> Result<(), String> {
    let Some(diagnostics) = error.diagnostics() else {
        return Err(format!("{}: {error}", error.code()));
    };
    print_source_diagnostics(diagnostics, diagnostic_format)
}

/// Prints the diagnostics of a package whose lock file could not be checked.
/// An error that points at no source position is returned as a message.
pub(crate) fn report_lock_error(
    error: &LockError,
    diagnostic_format: DiagnosticFormat,
) -> Result<(), String> {
    let Some(diagnostics) = error.diagnostics() else {
        return Err(format!("{}: {error}", error.code()));
    };
    print_source_diagnostics(diagnostics, diagnostic_format)
}

fn print_source_diagnostics(
    diagnostics: &SourceDiagnostics,
    diagnostic_format: DiagnosticFormat,
) -> Result<(), String> {
    let document = DiagnosticDocument {
        path: &diagnostics.artifact.source,
        source: &diagnostics.source,
        artifact: &diagnostics.artifact,
    };
    eprint!("{}", render_diagnostics(diagnostic_format, &[document])?);
    Ok(())
}

/// Prints the diagnostics of a package that did not compile. Returns false
/// when the error carries none. `source` finds the text of a loaded module.
pub(crate) fn report_compile_diagnostics<'a>(
    error: &ProjectCompileError,
    source: impl Fn(&str) -> Option<&'a str>,
    diagnostic_format: DiagnosticFormat,
) -> Result<bool, String> {
    let modules = match error {
        ProjectCompileError::Diagnostics { modules } => modules
            .iter()
            .map(|entry| (entry.module.as_str(), &entry.diagnostics))
            .collect::<Vec<_>>(),
        ProjectCompileError::Compile {
            module,
            error: LinkedCompileError::Diagnostics(diagnostics),
        } => vec![(module.as_str(), diagnostics)],
        _ => Vec::new(),
    };
    if modules.is_empty() {
        return Ok(false);
    }
    let documents = modules
        .into_iter()
        .map(|(module, artifact)| {
            Ok(DiagnosticDocument {
                path: &artifact.source,
                source: source(module)
                    .ok_or_else(|| format!("compiler diagnostic module is missing: {module}"))?,
                artifact,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    eprint!("{}", render_diagnostics(diagnostic_format, &documents)?);
    Ok(true)
}

pub(crate) fn render_compile_result<T>(
    project: &seseragi_project::LoadedLocalProject,
    result: Result<T, seseragi_driver::LocalProjectCompileError>,
    diagnostic_format: DiagnosticFormat,
) -> Result<Option<T>, String> {
    match result {
        Ok(compiled) => Ok(Some(compiled)),
        Err(error) => {
            let source = |module: &str| {
                project
                    .modules()
                    .find(|(identity, _)| seseragi_project::logical_module_id(identity) == module)
                    .map(|(_, module)| module.source())
            };
            if report_compile_diagnostics(error.error(), source, diagnostic_format)? {
                return Ok(None);
            }
            if let ProjectCompileError::Provider { diagnostic } = error.error() {
                return Err(render_provider_diagnostic(diagnostic));
            }
            Err(format!(
                "project compiler rejected package: {}",
                error.error()
            ))
        }
    }
}

fn preflight_foreign_runtime(
    project: &seseragi_project::LoadedLocalProject,
    target: ProjectTarget,
    format: DiagnosticFormat,
    programs: &[seseragi_project::GeneratedProgramRuntime],
) -> Result<(), String> {
    // Process module-load failures are part of the lazy foreign Effect ABI
    // (#344), including declaration-only bindings not reached by a program.
    // Preserve that phase; the Web target must reject unavailable host APIs
    // before bundling or execution rather than manufacture browser polyfills.
    if target == ProjectTarget::Process {
        return Ok(());
    }
    let host = seseragi_project::RuntimeTarget::Browser;
    seseragi_project::validate_foreign_runtime_target_with_programs(project, host, programs)
        .map_err(|diagnostics| match format {
            DiagnosticFormat::Text => diagnostics
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
            DiagnosticFormat::Json => {
                serde_json::json!({"schema":1,"diagnostics":diagnostics}).to_string()
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `build`, `run` and `lock update` compile a package once and only then
    /// select the providers of a target.
    #[test]
    fn providers_selected_afterwards_match_a_compilation_with_them() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/samples/seseragi-landing-page");
        let project = seseragi_project::load_local_project(root).unwrap();
        let configuration = seseragi_runtime::browser_provider_configuration().unwrap();
        let baseline = seseragi_driver::compile_local_project(&project).unwrap();
        let selected =
            resolve_local_project_providers(&project, &baseline, configuration.clone()).unwrap();
        assert!(selected.compiled.provider_resolution.is_some());
        let together =
            seseragi_driver::compile_local_project_with_providers(&project, configuration).unwrap();
        assert!(selected == together);

        // The process target does not run a browser program.
        let configuration = seseragi_runtime::bun_process_provider_configuration().unwrap();
        let after = resolve_local_project_providers(&project, &baseline, configuration.clone());
        let together =
            seseragi_driver::compile_local_project_with_providers(&project, configuration);
        assert!(after.is_err());
        assert!(after == together);
    }
}
