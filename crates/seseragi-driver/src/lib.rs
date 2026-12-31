//! Pure compiler orchestration for one already-identified Seseragi module.
//!
//! Filesystem discovery, package identity, and import linking belong to the
//! project layer. This crate owns the ordered frontend-to-backend pipeline and
//! never derives logical identity from a physical path.

mod analyze;
mod application;
pub use application::{retain_application_outputs, ApplicationReachability};
mod compile;
mod core_compile;
pub use core_compile::{compile_core_module, lower_analyzed_module, CoreCompilation};
mod dependencies;
mod foreign_outputs;
pub use foreign_outputs::{bind_bundled_foreign_modules, relocate_foreign_outputs};
mod format;
mod generated_metadata;
mod input;
mod local_package;
mod local_project;
mod lowering_panic;
mod output;
mod output_plan;
mod project_compile;
mod provider_plan;
mod provider_requirements;
mod reporting;

pub use analyze::analyze_module;
pub use compile::{
    compile_linked_module, compile_linked_module_with_output_paths, compile_module,
    LinkedCompileError,
};
pub use format::{format_module, format_module_range, format_module_with_options};
pub use input::CompileInput;
pub use local_package::{compile_local_package, CompiledLocalPackage, LocalPackageCompileError};
pub use local_project::{
    compile_core_local_project, compile_core_local_project_with_profile, compile_local_benchmarks,
    compile_local_project, compile_local_project_with_profile,
    compile_local_project_with_providers, compile_local_tests,
    resolve_core_local_project_providers, resolve_host_service_providers,
    resolve_local_project_providers, test_aware_module_id, CompiledLocalBenchmarks,
    CompiledLocalProject, CompiledLocalTests, CompiledTestModule, CoreLocalProject,
    ForeignHostDirectory, LocalProjectCompileError, LocalTestCompileError,
};
pub use output::CompiledModule;
pub use output_plan::{
    generated_output_paths, plan_typescript_outputs, TypeScriptInstanceOutput,
    TypeScriptModuleOutput, TypeScriptOutputPlanError,
};
pub use project_compile::{
    analyze_project, analyze_project_recovering, analyze_project_recovering_with_providers,
    analyze_project_reusing, analyze_project_with_providers, compile_core_project, compile_project,
    compile_project_with_providers, AnalysisCache, AnalyzedProject, CompiledProject, CoreProject,
    ProjectCompileError, ProjectModuleDiagnostics, ProjectModuleInput,
};
pub use provider_plan::{
    resolve_main_providers, resolve_main_service_providers, validate_module_targets,
    ProjectProviderConfiguration, ProjectProviderDiagnostic, ProviderDiagnosticDetails,
};
pub use provider_requirements::{
    main_provider_requirements, stable_external_service_identity, ProviderRequirementError,
};
pub use reporting::{render_terminal_diagnostics, render_terminal_diagnostics_with_sources};
pub use seseragi_formatter::{FormatOptions, FormattedSource, DEFAULT_LINE_WIDTH};
pub use seseragi_provider::{
    builtin_services, is_builtin_service, validate_provider_target, CompilerFeatureRequirement,
    ProviderCompatibilityContext, ProviderCompatibilityError, ProviderConformanceRequirement,
    ProviderTargetMismatch, RuntimePackageCompatibility, TargetExtensionRequirement,
};
pub use seseragi_provider::{
    resolve_providers, CandidateRejection, CandidateRejectionReason, CandidateVisibility,
    ContractRequirement, ContractVersion, HostPackageRequirement, LogicalRecordField, LogicalType,
    OperationKind, Portability, PrimitiveType, ProviderBackend, ProviderBuildMetadata,
    ProviderCandidate, ProviderContract, ProviderContractError, ProviderContractKind,
    ProviderEntry, ProviderErrorContext, ProviderLockMetadata, ProviderManifest,
    ProviderManifestError, ProviderManifestKind, ProviderOperation, ProviderPackageMetadata,
    ProviderRequirements, ProviderResolution, ProviderResolutionContext, ProviderResolutionError,
    ProviderSelectionMetadata, ProviderSelectionSource, RequiredService, RequirementTrace,
    ResolvedHostPackage, ServiceRequirement,
};
pub use seseragi_semantics::{
    AnalysisCallable, AnalysisCallableOccurrence, AnalysisCompletionContext,
    AnalysisCompletionField, AnalysisDocument, AnalysisOutlineItem, AnalysisParameter,
    AnalysisReferenceItem, AnalysisSymbol, AnalysisSymbolOccurrence, AnalysisTypeOccurrence,
    TypeCallableDocument, TypeCallableParameterDocument, TypeConstraintDocument, TypeDocument,
    TypeDocumentField, TypeParameterDocument, TypeRenderLayout, TypeRenderMarkup,
    TypeRenderOptions, TypeSchemeDocument,
};

pub use seseragi_project::BuildProfile;
