use std::fs;
use std::path::Path;
use std::process::Command;

use seseragi_driver::CompiledModule;
use tempfile::TempDir;

use crate::{main_contract, validate_target, ExecutionTarget, TargetMismatch};

#[cfg(test)]
mod directory_tests;
mod entry;
mod host_embedding;
mod interrupt;
mod library;
mod local_package;
mod source_file;
pub use source_file::SourceFileContext;
#[cfg(test)]
mod startup_tests;
mod web_entry;

pub use build::{
    build_local_project, build_local_project_with_artifact_options,
    build_local_project_with_options, build_local_project_with_programs, build_main,
    build_main_with_artifact_options, build_main_with_options, build_main_with_source_context,
    BuildError, BuildTarget, API_DOCUMENT_DIRECTORY, API_DOCUMENT_MARKER, API_DOCUMENT_OWNER,
};
use entry::entry_source;
pub use entry::EXTERNAL_PROVIDER_DIRECTORY;
pub(crate) use host_embedding::HOST_ENTRY;
pub use host_embedding::{
    build_host_embedding, host_embedding_service, HostEmbedding, HostEmbeddingField,
};
pub use interrupt::{hold_interrupts, interrupted, run_program, run_program_captured};
pub use library::{build_library, library_types_import, LibraryBuild, LibraryModule};
pub use local_package::{
    run_document_entry_in_directory, run_local_benchmarks_in_directory, run_local_package,
    run_local_package_with_options, run_local_project, run_local_project_in_directory_with_options,
    run_local_project_with_options, run_local_tests_in_directory, BenchmarkConfig,
    BenchmarkRunOptions, TestRunOptions,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProcessSignalMode {
    Cancel,
    Forward,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RandomSeed {
    Entropy,
    Fixed(i64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiagnosticFormat {
    Text,
    Json,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessRunOptions {
    pub signal_mode: ProcessSignalMode,
    pub shutdown_grace_ms: u64,
    pub hash_seed: RandomSeed,
    pub random_seed: RandomSeed,
    pub show_internals: bool,
    pub diagnostic_format: DiagnosticFormat,
    /// Command-line arguments the program reads with `process.arguments ()`.
    pub arguments: Vec<String>,
}

impl Default for ProcessRunOptions {
    fn default() -> Self {
        Self {
            signal_mode: ProcessSignalMode::Cancel,
            shutdown_grace_ms: 10_000,
            hash_seed: RandomSeed::Entropy,
            random_seed: RandomSeed::Entropy,
            diagnostic_format: DiagnosticFormat::Text,
            show_internals: false,
            arguments: Vec::new(),
        }
    }
}

mod build;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RunOutcome {
    pub exit_code: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapturedRunOutcome {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug)]
pub enum RunError {
    InvalidEntry(String),
    TargetMismatch(TargetMismatch),
    Host(String),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidEntry(message) => write!(formatter, "invalid entry point: {message}"),
            Self::TargetMismatch(mismatch) => mismatch.fmt(formatter),
            Self::Host(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for RunError {}

/// Runs a compiled single-file `main` with the process Console and Stdin.
/// Child standard streams are inherited, so this is interactive as well as
/// suitable for subprocess integration tests.
pub fn run_main(compiled: &CompiledModule) -> Result<RunOutcome, RunError> {
    run_main_with_options(compiled, ProcessRunOptions::default())
}

pub fn run_main_with_options(
    compiled: &CompiledModule,
    options: ProcessRunOptions,
) -> Result<RunOutcome, RunError> {
    run_main_with_optional_source(compiled, options, None)
}

pub fn run_main_with_source_context(
    compiled: &CompiledModule,
    options: ProcessRunOptions,
    source: &SourceFileContext,
) -> Result<RunOutcome, RunError> {
    run_main_with_optional_source(compiled, options, Some(source))
}

/// Checks a single-file process entry without staging files or starting a host.
pub fn validate_main_process_entry(compiled: &CompiledModule) -> Result<(), RunError> {
    main_entry_source(compiled, ProcessRunOptions::default()).map(|_| ())
}

fn main_entry_source(
    compiled: &CompiledModule,
    options: ProcessRunOptions,
) -> Result<String, RunError> {
    let contract = main_contract(compiled).map_err(RunError::InvalidEntry)?;
    validate_target(&contract, ExecutionTarget::Process).map_err(RunError::TargetMismatch)?;
    let providers = standalone_process_providers(compiled);
    entry_source(
        &contract,
        "./main.ts",
        providers.as_ref(),
        options,
        calls_foreign(compiled),
    )
    .map_err(RunError::InvalidEntry)
}

pub(super) fn calls_foreign(module: &CompiledModule) -> bool {
    !module.typescript_ir.foreign_modules.is_empty()
}

/// Selects the providers a standalone source file uses on the process target.
///
/// A single file has no manifest to select providers in, so the toolchain
/// default for each service applies (spec 15.13). When no default fits, the
/// entry reports the unresolved field instead of guessing a provider.
pub(super) fn standalone_process_providers(
    compiled: &CompiledModule,
) -> Option<seseragi_driver::ProviderResolution> {
    let configuration = crate::bun_process_provider_configuration().ok()?;
    standalone_providers(compiled, &configuration).ok()
}

/// Selects the providers a standalone source file uses in a browser.
///
/// The entry of a browser reads its environment only once the page is open,
/// so a service without a provider has to stop the build here.
pub(super) fn standalone_browser_providers(
    compiled: &CompiledModule,
) -> Result<seseragi_driver::ProviderResolution, String> {
    let configuration = crate::browser_provider_configuration()?;
    standalone_providers(compiled, &configuration).map_err(|diagnostic| diagnostic.message)
}

fn standalone_providers(
    compiled: &CompiledModule,
    configuration: &seseragi_driver::ProjectProviderConfiguration,
) -> Result<seseragi_driver::ProviderResolution, seseragi_driver::ProjectProviderDiagnostic> {
    let module = &compiled.generated.metadata.module;
    let input = seseragi_driver::ProjectModuleInput::new(module, module, "", "main.ts");
    seseragi_driver::resolve_main_providers(&compiled.typed_hir, &input, configuration)
}

fn run_main_with_optional_source(
    compiled: &CompiledModule,
    options: ProcessRunOptions,
    source: Option<&SourceFileContext>,
) -> Result<RunOutcome, RunError> {
    let arguments = options.arguments.clone();
    let entry = main_entry_source(compiled, options)?;
    hold_interrupts();
    let owned_directory = prepare_directory().map_err(RunError::Host)?;
    let directory = owned_directory.path();
    let result = (|| {
        let prepared = source
            .map(|source| source.prepare(compiled, false))
            .transpose()
            .map_err(RunError::Host)?;
        if let Some(prepared) = &prepared {
            prepared.stage(directory, true).map_err(RunError::Host)?;
        }
        let compiled = prepared
            .as_ref()
            .map_or(compiled, |prepared| &prepared.compiled);
        run_in_directory(compiled, &entry, directory, &arguments)
    })();
    finish_run(result, owned_directory)
}

pub(super) fn finish_run<Outcome>(
    result: Result<Outcome, RunError>,
    directory: TempDir,
) -> Result<Outcome, RunError> {
    let cleanup = directory
        .close()
        .map_err(|error| RunError::Host(format!("failed to clean execution directory: {error}")));
    match (result, cleanup) {
        (Ok(outcome), Ok(())) => Ok(outcome),
        (Err(error), _) => Err(error),
        (Ok(_), Err(error)) => Err(error),
    }
}

fn run_in_directory(
    compiled: &CompiledModule,
    entry: &str,
    directory: &Path,
    arguments: &[String],
) -> Result<RunOutcome, RunError> {
    stage_main_program(compiled, directory, entry).map_err(RunError::Host)?;

    run_target(directory, None, arguments)
}

fn stage_main_program(
    compiled: &CompiledModule,
    directory: &Path,
    entry: &str,
) -> Result<(), String> {
    stage_main_module(compiled, directory)?;
    fs::write(directory.join("entry.ts"), entry)
        .map_err(|error| format!("failed to stage runtime entry: {error}"))
}

fn stage_main_module(compiled: &CompiledModule, directory: &Path) -> Result<(), String> {
    fs::write(directory.join("main.ts"), &compiled.generated.typescript)
        .map_err(|error| format!("failed to stage generated TypeScript: {error}"))?;
    crate::stage_typescript_package(directory)
}

/// Bun with the staged entry. It must not read the `.env` and `bunfig.toml` of
/// the working directory: those would change the environment, or run code, that
/// the program does not name.
fn bun_command(directory: &Path) -> Result<Command, String> {
    let configuration = directory.join("bunfig.toml");
    fs::write(&configuration, "")
        .map_err(|error| format!("failed to stage Bun configuration: {error}"))?;
    let mut argument = std::ffi::OsString::from("--config=");
    argument.push(&configuration);
    let mut command = Command::new("bun");
    command
        .args(["run", "--no-env-file"])
        .arg(argument)
        .arg(directory.join("entry.ts"));
    Ok(command)
}

/// Runs the staged entry in the application directory. A single source file
/// has none and runs where the caller is, as its native executable does.
pub(super) fn run_target(
    directory: &Path,
    application_directory: Option<&Path>,
    arguments: &[String],
) -> Result<RunOutcome, RunError> {
    let mut command = bun_command(directory).map_err(RunError::Host)?;
    // Bun passes everything after the entry file to the program unread.
    command.args(arguments);
    if let Some(application_directory) = application_directory {
        command
            .current_dir(application_directory)
            .env("SESERAGI_APPLICATION_ROOT", application_directory);
    }
    let exit_code = run_program(&mut command)
        .map_err(|error| RunError::Host(format!("failed to launch Bun target adapter: {error}")))?
        .map_err(|_| {
            RunError::Host("Bun target adapter terminated without an exit code".to_owned())
        })?;
    Ok(RunOutcome { exit_code })
}

pub(super) fn run_target_captured(
    directory: &Path,
    application_directory: &Path,
) -> Result<CapturedRunOutcome, RunError> {
    let mut command = bun_command(directory).map_err(RunError::Host)?;
    command
        .current_dir(application_directory)
        .env("SESERAGI_APPLICATION_ROOT", application_directory);
    let output = run_program_captured(&mut command)
        .map_err(|error| RunError::Host(format!("failed to launch Bun target adapter: {error}")))?
        .ok_or_else(|| RunError::Host("interrupted".to_owned()))?;
    let exit_code = output.status.code().ok_or_else(|| {
        RunError::Host("Bun target adapter terminated without an exit code".to_owned())
    })?;
    Ok(CapturedRunOutcome {
        exit_code,
        stdout: String::from_utf8(output.stdout)
            .map_err(|_| RunError::Host("documentation stdout was not UTF-8".to_owned()))?,
        stderr: String::from_utf8(output.stderr)
            .map_err(|_| RunError::Host("documentation stderr was not UTF-8".to_owned()))?,
    })
}

pub(super) fn prepare_directory() -> Result<TempDir, String> {
    prepare_directory_in(&std::env::temp_dir())
}

fn prepare_directory_in(root: &Path) -> Result<TempDir, String> {
    let mut builder = tempfile::Builder::new();
    // Create directly in the trusted temp root. A shared, pre-existing parent
    // must never redirect staging or make another run's files ours to reset.
    builder.prefix("seseragi-run-").rand_bytes(32);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder
        .tempdir_in(root)
        .map_err(|error| format!("failed to create execution directory: {error}"))
}
