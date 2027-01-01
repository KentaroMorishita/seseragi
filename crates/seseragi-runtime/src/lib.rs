//! Host execution boundary for compiled Seseragi programs.
//!
//! This crate does not parse, resolve, type-check, or lower source. It accepts
//! one [`seseragi_driver::CompiledModule`], validates the public `main`
//! contract, stages the versioned TypeScript runtime, and invokes the target
//! adapter. CLI, conformance, and future interactive surfaces can therefore
//! share compiler output without reimplementing language semantics.

#[cfg(not(target_arch = "wasm32"))]
pub mod artifact;
mod contract;
#[cfg(not(target_arch = "wasm32"))]
mod package;
#[cfg(not(target_arch = "wasm32"))]
mod process;
mod provider_catalog;
#[cfg(not(target_arch = "wasm32"))]
mod source_maps;
mod target;

pub use contract::{
    main_contract, project_main_contract, DisplayDictionary, EnvironmentBinding, FailureRenderer,
    HostService, MainContract,
};
#[cfg(not(target_arch = "wasm32"))]
pub use package::stage_typescript_package;
#[cfg(not(target_arch = "wasm32"))]
pub use process::{
    build_host_embedding, build_library, build_local_project,
    build_local_project_with_artifact_options, build_local_project_with_options,
    build_local_project_with_programs, build_main, build_main_with_artifact_options,
    build_main_with_options, build_main_with_source_context, hold_interrupts,
    host_embedding_service, interrupted, library_types_import, run_document_entry_in_directory,
    run_local_benchmarks_in_directory, run_local_package, run_local_package_with_options,
    run_local_project, run_local_project_in_directory_with_options, run_local_project_with_options,
    run_local_tests_in_directory, run_main, run_main_with_options, run_main_with_source_context,
    run_program, run_program_captured, validate_main_process_entry, BenchmarkConfig,
    BenchmarkRunOptions, BuildError, BuildTarget, CapturedRunOutcome, DiagnosticFormat,
    HostEmbedding, HostEmbeddingField, LibraryBuild, LibraryModule, ProcessRunOptions,
    ProcessSignalMode, RandomSeed, RunError, RunOutcome, SourceFileContext, TestRunOptions,
    API_DOCUMENT_DIRECTORY, API_DOCUMENT_MARKER, API_DOCUMENT_OWNER, EXTERNAL_PROVIDER_DIRECTORY,
};
pub use provider_catalog::{
    browser_provider_configuration, browser_provider_selections,
    bun_process_provider_configuration, native_contract_artifact,
    native_process_provider_configuration, node_process_provider_configuration,
    workers_provider_configuration, BrowserProviderSelection, NATIVE_PROCESS_TARGET,
};
#[cfg(not(target_arch = "wasm32"))]
mod program_assets;
#[cfg(not(target_arch = "wasm32"))]
pub use program_assets::ProgramWasmAssets;
pub use target::{validate_target, ExecutionTarget, TargetMismatch};
