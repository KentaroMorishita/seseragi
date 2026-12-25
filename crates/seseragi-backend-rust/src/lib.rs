//! Experimental Rust target. Checked CoreIr is the semantic authority;
//! rustc validates generated implementation code, not Seseragi source types.
mod clock_provider;
mod emit;
mod host_embedding;
pub mod native_runtime;
mod program_wasm;
mod program_wasm_effect;
mod project;
pub mod provider_abi_source;
mod type_names;
pub use clock_provider::{
    NativeClockProvider, NativeExternalProvider, NativeForeignBridge, NativeProviderReceipt,
    NativeProviderSelectionOrigin, RustTargetOptions, CHILD_PROCESSES_SERVICE, ENTROPY_SERVICE,
    FILESYSTEM_SERVICE, HTTP_CLIENT_SERVICE, HTTP_SERVER_SERVICE, NATIVE_CLOCK_PROVIDER,
    NATIVE_CLOCK_SLEEP_PROVIDER, NATIVE_PROCESS_TARGET, POSTGRES_SERVICE, RANDOM_SERVICE,
    RUST_ABI_MAJOR, RUST_BACKEND_FAMILY, SQLITE_SERVICE, TIMEZONES_SERVICE,
    WEBSOCKET_CLIENT_SERVICE, WEBSOCKET_SERVER_SERVICE,
};
pub use host_embedding::{
    emit_native_host_embedding, host_interface, library, HostEnvironmentField, HostExportSelection,
    HostExportTable, HostInterface, Library, LibraryFile, LibraryFiles, NativeHostEmbedding,
    TraitSetting, APPLICATION, LIBRARY_TYPES,
};
pub use program_wasm::{
    emit_program_wasm, emit_program_wasm_with_options, emit_program_wasm_with_sources,
    ProgramCodec, ProgramField, ProgramVariant, ProgramWasmArtifact, ProgramWasmExport,
    ProgramWasmInstantiation, ProgramWasmMetadata, ProgramWasmOptions, PROGRAM_WASM_ABI,
    PROGRAM_WASM_EFFECT_ABI, PROGRAM_WASM_HOST_EFFECT_ABI,
};
use serde::{Deserialize, Serialize};
use seseragi_lowering::CoreModule;
pub use seseragi_lowering::{standard_trait_declarations, SourceSpan};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RustSourceFile {
    /// Package-relative path displayed by runtime diagnostics.
    pub path: String,
    pub text: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeProcessOptions {
    pub forward_signals: bool,
    pub shutdown_grace_ms: u64,
}
impl Default for NativeProcessOptions {
    fn default() -> Self {
        Self {
            forward_signals: false,
            shutdown_grace_ms: 10_000,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RustBackendError {
    pub code: String,
    pub message: String,
    pub origin: Option<SourceSpan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
}
impl From<String> for RustBackendError {
    fn from(message: String) -> Self {
        Self {
            code: "SES-RUST-0001".into(),
            message,
            origin: None,
            module: None,
        }
    }
}
impl From<&str> for RustBackendError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}
impl std::fmt::Display for RustBackendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for RustBackendError {}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RustMetadata {
    pub schema: u32,
    pub backend: String,
    pub stability: String,
    pub abi: String,
    pub module: String,
    pub entry: String,
    pub edition: String,
    pub direct_calls: usize,
    pub self_tail_calls: usize,
    pub closed_dictionary_sites: usize,
    pub entry_kind: String,
    pub capabilities: Vec<String>,
    /// Canonical source module identities in runtime initialization order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modules: Vec<String>,
    /// Explicit finite native target bindings; absent for existing artifacts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub providers: Vec<NativeProviderReceipt>,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RustArtifact {
    pub source: String,
    pub metadata: RustMetadata,
    /// The global slot of each top-level value binding, by Core symbol.
    pub(crate) globals: std::collections::BTreeMap<String, usize>,
}

/// Emits an executable source file using `seseragi-native-runtime`. The explicit entry must be
/// an unconstrained Unit function. Pure entries print an inspection result;
/// Effect entries execute cold plans with native resource scopes and cooperative Fibers.
pub fn emit_rust_module(
    module: &CoreModule,
    entry: &str,
) -> Result<RustArtifact, RustBackendError> {
    emit_rust_project(&[module], &module.module, entry)
}

/// Links checked source modules without changing canonical symbols or passing
/// through TypeScript. `modules` must contain the closed dependency graph.
pub fn emit_rust_project(
    modules: &[&CoreModule],
    entry_module: &str,
    entry: &str,
) -> Result<RustArtifact, RustBackendError> {
    project::emit(modules, entry_module, entry)
}

/// Emits with explicit native target bindings. No binding is inferred from a
/// TypeScript provider selection; the default API continues to reject Clock.
pub fn emit_rust_module_with_options(
    module: &CoreModule,
    entry: &str,
    options: &RustTargetOptions,
) -> Result<RustArtifact, RustBackendError> {
    emit_rust_project_with_options(&[module], &module.module, entry, options)
}

/// Links a checked source graph with explicit native target bindings. Receipts
/// describe only the supported operations, not a general provider ABI.
pub fn emit_rust_project_with_options(
    modules: &[&CoreModule],
    entry_module: &str,
    entry: &str,
    options: &RustTargetOptions,
) -> Result<RustArtifact, RustBackendError> {
    project::emit_with_options(modules, entry_module, entry, options)
}

/// Emits a native test runner for checked exported Test bindings.
/// Each pair contains the displayed module name and the binding's canonical symbol.
pub fn emit_rust_tests(
    modules: &[&CoreModule],
    tests: &[(String, String)],
    sources: std::collections::BTreeMap<String, RustSourceFile>,
) -> Result<RustArtifact, RustBackendError> {
    project::emit_tests(modules, tests, sources)
}

/// Emits a native runner for checked exported Benchmark bindings.
/// Each pair contains the displayed module name and the binding's canonical symbol.
pub fn emit_rust_benchmarks(
    modules: &[&CoreModule],
    benchmarks: &[(String, String)],
    sources: std::collections::BTreeMap<String, RustSourceFile>,
) -> Result<RustArtifact, RustBackendError> {
    project::emit_benchmarks(modules, benchmarks, sources)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RustDiagnosticTarget {
    Native,
    ProgramWasm,
}

/// Checks source features with the target emitter without requiring an entry
/// function, compiling Rust, or executing the program.
pub fn diagnose_rust_project(
    modules: &[&CoreModule],
    entry_module: &str,
    target: RustDiagnosticTarget,
    options: &RustTargetOptions,
) -> Vec<RustBackendError> {
    project::diagnose(modules, entry_module, target, options)
}
