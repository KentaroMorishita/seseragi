use serde::{Deserialize, Serialize};
use seseragi_driver::{
    analyze_project as analyze_driver_project, analyze_project_recovering,
    analyze_project_recovering_with_providers, analyze_project_with_providers,
    compile_project as compile_driver_project, compile_project_with_providers, format_module,
    format_module_with_options, CandidateVisibility, CompilerFeatureRequirement, ContractVersion,
    FormatOptions, LinkedCompileError, ProjectCompileError, ProjectModuleInput,
    ProjectProviderConfiguration, ProviderCandidate, ProviderCompatibilityContext,
    ProviderConformanceRequirement, ProviderContract, ProviderManifest, ProviderPackageMetadata,
    ProviderResolutionContext, RequiredService, RequirementTrace, ResolvedHostPackage,
    RuntimePackageCompatibility, ServiceRequirement, TargetExtensionRequirement,
    TypeScriptOutputPlanError,
};
use seseragi_lowering::{GeneratedBundle, TypeScriptLoweringError};
use seseragi_project::{
    load_virtual_package_with_generated, logical_module_id, logical_package_scope, LinkTargetError,
    LoadedVirtualPackage, ModuleGraph, ModuleGraphError, ModuleIdentity, ModulePath,
    VirtualGeneratedFile, VirtualPackageLoadError, VirtualSourceFile,
};
use seseragi_runtime::{project_main_contract, MainContract};
use seseragi_syntax::{
    parse_diagnostics, ByteRange, ByteSpan, DiagnosticArtifact, DiagnosticSeverity,
};
use std::collections::{BTreeMap, BTreeSet};
use wasm_bindgen::prelude::*;

const PROJECT_SCHEMA: u32 = 1;
const PACKAGE_SCOPE: &str = "playground";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectRequest {
    schema: u32,
    /// Explicitly retain best-effort query documents for editor-only analysis.
    /// Compilation always remains strict, regardless of this flag.
    #[serde(default)]
    editor_recovery: bool,
    #[serde(default)]
    manifest: Option<String>,
    #[serde(default)]
    entry: Option<String>,
    files: Vec<ProjectSource>,
    #[serde(default)]
    generated_files: Vec<ProjectGeneratedSource>,
    #[serde(default)]
    provider: Option<ProjectProviderRequest>,
}

#[derive(Clone, Deserialize)]
struct ProjectSource {
    path: String,
    source: String,
}

#[derive(Clone, Deserialize)]
struct ProjectGeneratedSource {
    module: String,
    path: String,
    source: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProjectProviderRequest {
    target: String,
    backend_family: String,
    backend_abi_major: u64,
    #[serde(default)]
    runtime_features: Vec<String>,
    #[serde(default)]
    explicit: BTreeMap<String, String>,
    #[serde(default)]
    defaults: BTreeMap<String, String>,
    #[serde(default)]
    contracts: Vec<serde_json::Value>,
    #[serde(default)]
    candidates: Vec<ProjectProviderCandidate>,
    #[serde(default)]
    transitive_requirements: Vec<ProjectRequiredService>,
    #[serde(default)]
    compatibility: ProjectProviderCompatibility,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProjectProviderCandidate {
    manifest: serde_json::Value,
    contract: serde_json::Value,
    visibility: ProjectProviderVisibility,
    package: ProjectProviderPackage,
    artifact_digest: String,
    #[serde(default)]
    host_packages: Vec<ProjectResolvedHostPackage>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum ProjectProviderVisibility {
    ToolchainBuiltin,
    RootDirectDependency,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProjectProviderPackage {
    version: String,
    source_identity: String,
    content_digest: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProjectResolvedHostPackage {
    name: String,
    version: String,
    source_identity: String,
    content_digest: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProjectRequiredService {
    field: String,
    service: String,
    contract_version: ContractVersion,
    traces: Vec<ProjectRequirementTrace>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProjectRequirementTrace {
    package: String,
    module: String,
    source: String,
    start: u32,
    end: u32,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProjectProviderCompatibility {
    #[serde(default)]
    target_extensions: Vec<ProjectTargetExtension>,
    #[serde(default)]
    runtime_packages: Vec<ProjectRuntimePackage>,
    #[serde(default)]
    compiler_features: Vec<ProjectCompilerFeatures>,
    #[serde(default)]
    conformance: Vec<ProjectProviderConformance>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProjectTargetExtension {
    extension: String,
    trace: ProjectRequirementTrace,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProjectRuntimePackage {
    provider: String,
    required_identity: String,
    required_digest: String,
    actual_identity: String,
    actual_digest: String,
    trace: ProjectRequirementTrace,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProjectCompilerFeatures {
    provider: String,
    required: Vec<String>,
    supported: Vec<String>,
    trace: ProjectRequirementTrace,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProjectProviderConformance {
    provider: String,
    required_profile: String,
    required_digest: String,
    actual_profile: Option<String>,
    actual_digest: Option<String>,
    trace: ProjectRequirementTrace,
}

struct BrowserProject {
    graph: ModuleGraph<String>,
    inputs: Vec<ProjectModuleInput>,
    entry_module: String,
    paths: BTreeMap<String, String>,
    provider: Option<ProjectProviderConfiguration>,
}

#[derive(Clone, Copy, Serialize)]
struct SourceRange {
    start: usize,
    end: usize,
}

impl From<ByteSpan> for SourceRange {
    fn from(value: ByteSpan) -> Self {
        Self {
            start: value.start,
            end: value.end,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectProblem {
    code: String,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    primary: Option<SourceRange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<ProjectProviderProblemDetails>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectProviderProblemDetails {
    #[serde(skip_serializing_if = "Option::is_none")]
    service: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    backend_family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    backend_abi_major: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    candidates: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    compatible_targets: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    reasons: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    required: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    actual: Vec<String>,
}

impl ProjectProblem {
    fn workspace(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
            path: None,
            primary: None,
            label: None,
            details: None,
        }
    }

    fn file(
        code: &str,
        message: impl Into<String>,
        path: impl Into<String>,
        primary: Option<ByteSpan>,
    ) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
            path: Some(path.into()),
            primary: primary.map(SourceRange::from),
            label: None,
            details: None,
        }
    }
}

#[derive(Serialize)]
struct ProjectFileDiagnostics {
    path: String,
    diagnostics: DiagnosticArtifact,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectGeneratedModule {
    path: String,
    module: String,
    generated: GeneratedBundle,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectEntry {
    path: String,
    module: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    contract: Option<ProjectBrowserEntryContract>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectBrowserEntryContract {
    #[serde(flatten)]
    contract: MainContract,
    providers: Vec<seseragi_runtime::BrowserProviderSelection>,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
enum ProjectCompileResponse {
    Success {
        schema: u32,
        diagnostics: Vec<ProjectFileDiagnostics>,
        modules: Vec<ProjectGeneratedModule>,
        entry: ProjectEntry,
    },
    Failure {
        schema: u32,
        diagnostics: Vec<ProjectFileDiagnostics>,
        problems: Vec<ProjectProblem>,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectAnalysisDocument {
    path: String,
    module: String,
    document: seseragi_driver::AnalysisDocument,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
enum ProjectAnalysisResponse {
    Success {
        schema: u32,
        documents: Vec<ProjectAnalysisDocument>,
    },
    Failure {
        schema: u32,
        diagnostics: Vec<ProjectFileDiagnostics>,
        problems: Vec<ProjectProblem>,
    },
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
enum ProjectFormatResponse {
    Success {
        schema: u32,
        path: String,
        source: String,
        changed: bool,
    },
    Failure {
        schema: u32,
        diagnostics: Vec<ProjectFileDiagnostics>,
        problems: Vec<ProjectProblem>,
    },
}

struct ProjectFailure {
    diagnostics: Vec<ProjectFileDiagnostics>,
    problems: Vec<ProjectProblem>,
}

impl ProjectFailure {
    fn problem(problem: ProjectProblem) -> Self {
        Self {
            diagnostics: Vec::new(),
            problems: vec![problem],
        }
    }

    fn diagnostics(path: impl Into<String>, diagnostics: DiagnosticArtifact) -> Self {
        Self {
            diagnostics: vec![ProjectFileDiagnostics {
                path: path.into(),
                diagnostics,
            }],
            problems: Vec::new(),
        }
    }

    fn diagnostics_many(diagnostics: Vec<ProjectFileDiagnostics>) -> Self {
        Self {
            diagnostics,
            problems: Vec::new(),
        }
    }
}

/// Compiles an in-memory browser workspace through the shared project driver.
#[wasm_bindgen]
pub fn compile_project(request: &str) -> String {
    let response = match prepare_project(request, false) {
        Ok(project) => compile_prepared_project(project),
        Err(failure) => ProjectCompileResponse::Failure {
            schema: PROJECT_SCHEMA,
            diagnostics: failure.diagnostics,
            problems: failure.problems,
        },
    };
    serde_json::to_string(&response).expect("project compile response must serialize")
}

/// Analyzes every source in an in-memory browser workspace after linking its
/// local imports to the same typed public interfaces used by compilation.
#[wasm_bindgen]
pub fn analyze_project(request: &str) -> String {
    let prepared = parse_request(request).and_then(|request| {
        let editor_recovery = request.editor_recovery;
        prepare_project_request(request, editor_recovery).map(|project| (project, editor_recovery))
    });
    let response = match prepared {
        Ok((project, editor_recovery)) => analyze_prepared_project(project, editor_recovery),
        Err(failure) => ProjectAnalysisResponse::Failure {
            schema: PROJECT_SCHEMA,
            diagnostics: failure.diagnostics,
            problems: failure.problems,
        },
    };
    serde_json::to_string(&response).expect("project analysis response must serialize")
}

/// Formats one path selected from the versioned workspace request.
#[wasm_bindgen]
pub fn format_project_file(request: &str, path: &str) -> String {
    format_project_file_response(request, path, None)
}

/// Formats one workspace path with an explicit source-column width.
#[wasm_bindgen]
pub fn format_project_file_with_options(request: &str, path: &str, line_width: u32) -> String {
    format_project_file_response(request, path, Some(FormatOptions::new(line_width as usize)))
}

fn format_project_file_response(
    request: &str,
    path: &str,
    options: Option<FormatOptions>,
) -> String {
    let response =
        match parse_request(request).and_then(|request| select_format_source(request, path)) {
            Ok(source) => match options.map_or_else(
                || format_module(path, &source),
                |options| format_module_with_options(path, &source, options),
            ) {
                Ok(formatted) => ProjectFormatResponse::Success {
                    schema: PROJECT_SCHEMA,
                    path: path.to_owned(),
                    source: formatted.text,
                    changed: formatted.changed,
                },
                Err(diagnostics) => ProjectFormatResponse::Failure {
                    schema: PROJECT_SCHEMA,
                    diagnostics: vec![ProjectFileDiagnostics {
                        path: path.to_owned(),
                        diagnostics,
                    }],
                    problems: Vec::new(),
                },
            },
            Err(failure) => ProjectFormatResponse::Failure {
                schema: PROJECT_SCHEMA,
                diagnostics: failure.diagnostics,
                problems: failure.problems,
            },
        };
    serde_json::to_string(&response).expect("project format response must serialize")
}

fn compile_prepared_project(project: BrowserProject) -> ProjectCompileResponse {
    let BrowserProject {
        graph,
        inputs,
        entry_module,
        paths,
        provider,
    } = project;
    let compiled = match provider {
        Some(configuration) => compile_project_with_providers(graph, inputs, configuration),
        None => compile_driver_project(graph, inputs),
    };
    match compiled {
        Ok(compiled) => {
            let diagnostics = compiled
                .order
                .iter()
                .filter_map(|module| {
                    let compiled_module = compiled.modules.get(module)?;
                    (!compiled_module.diagnostics.diagnostics.is_empty()).then(|| {
                        ProjectFileDiagnostics {
                            path: path_for_module(&paths, module),
                            diagnostics: compiled_module.diagnostics.clone(),
                        }
                    })
                })
                .collect();
            let modules = compiled
                .order
                .iter()
                .map(|module| ProjectGeneratedModule {
                    path: path_for_module(&paths, module),
                    module: module.clone(),
                    generated: compiled
                        .modules
                        .get(module)
                        .expect("compiled order names a module")
                        .generated
                        .clone(),
                })
                .collect();
            let providers = seseragi_runtime::browser_provider_selections(
                compiled.provider_resolution.as_ref(),
            );
            let (contract, error) = match project_main_contract(&compiled, &entry_module) {
                Ok(contract) => (
                    Some(ProjectBrowserEntryContract {
                        contract,
                        providers,
                    }),
                    None,
                ),
                Err(error) => (None, Some(error)),
            };
            ProjectCompileResponse::Success {
                schema: PROJECT_SCHEMA,
                diagnostics,
                modules,
                entry: ProjectEntry {
                    path: path_for_module(&paths, &entry_module),
                    module: entry_module,
                    contract,
                    error,
                },
            }
        }
        Err(error) => {
            let failure = driver_failure(error, &paths);
            ProjectCompileResponse::Failure {
                schema: PROJECT_SCHEMA,
                diagnostics: failure.diagnostics,
                problems: failure.problems,
            }
        }
    }
}

fn analyze_prepared_project(
    project: BrowserProject,
    editor_recovery: bool,
) -> ProjectAnalysisResponse {
    let BrowserProject {
        graph,
        inputs,
        paths,
        provider,
        ..
    } = project;
    let analyzed = match (provider, editor_recovery) {
        (Some(configuration), true) => {
            analyze_project_recovering_with_providers(graph, inputs, configuration)
        }
        (None, true) => analyze_project_recovering(graph, inputs),
        (Some(configuration), false) => {
            analyze_project_with_providers(graph, inputs, configuration)
        }
        (None, false) => analyze_driver_project(graph, inputs),
    };
    match analyzed {
        Ok(analyzed) => ProjectAnalysisResponse::Success {
            schema: PROJECT_SCHEMA,
            documents: analyzed
                .order
                .iter()
                .map(|module| ProjectAnalysisDocument {
                    path: path_for_module(&paths, module),
                    module: module.clone(),
                    document: analyzed
                        .documents
                        .get(module)
                        .expect("analysis order names a document")
                        .clone(),
                })
                .collect(),
        },
        Err(error) => {
            let failure = driver_failure(error, &paths);
            ProjectAnalysisResponse::Failure {
                schema: PROJECT_SCHEMA,
                diagnostics: failure.diagnostics,
                problems: failure.problems,
            }
        }
    }
}

fn prepare_project(request: &str, recover_syntax: bool) -> Result<BrowserProject, ProjectFailure> {
    prepare_project_request(parse_request(request)?, recover_syntax)
}

fn prepare_project_request(
    request: ProjectRequest,
    recover_syntax: bool,
) -> Result<BrowserProject, ProjectFailure> {
    if request.files.is_empty() {
        return Err(ProjectFailure::problem(ProjectProblem::workspace(
            "SES-K0001",
            "workspace must contain at least one source file",
        )));
    }

    let ProjectRequest {
        files,
        generated_files,
        entry,
        manifest,
        provider,
        ..
    } = request;
    let legacy_workspace = manifest.is_none();
    let manifest = match manifest {
        Some(manifest) => manifest,
        None => legacy_workspace_manifest(entry.as_deref().ok_or_else(|| {
            ProjectFailure::problem(ProjectProblem::workspace(
                "SES-K0001",
                "project request requires a package manifest",
            ))
        })?)?,
    };
    let package = load_virtual_package_with_generated(
        PACKAGE_SCOPE,
        &manifest,
        files
            .iter()
            .map(|file| VirtualSourceFile::new(&file.path, &file.source)),
        generated_files
            .iter()
            .map(|file| VirtualGeneratedFile::new(&file.module, &file.path, &file.source)),
    )
    .map_err(virtual_package_failure)?;

    prepare_virtual_package(package, provider, legacy_workspace, recover_syntax)
}

fn prepare_virtual_package(
    package: LoadedVirtualPackage,
    provider: Option<ProjectProviderRequest>,
    legacy_workspace: bool,
    recover_syntax: bool,
) -> Result<BrowserProject, ProjectFailure> {
    let package_scope = if legacy_workspace {
        PACKAGE_SCOPE.to_owned()
    } else {
        logical_package_scope(package.identity())
    };
    let mut paths = BTreeMap::<String, String>::new();
    let mut graph = ModuleGraph::new();
    let mut inputs = Vec::new();
    for (identity, module) in package.modules() {
        let id = browser_module_id(identity, legacy_workspace);
        let path = module.source_path();
        paths.insert(id.clone(), path.to_owned());
        let diagnostics = parse_diagnostics(path, module.source());
        let has_parse_errors = diagnostics
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == DiagnosticSeverity::Error);
        let dependencies = if has_parse_errors && !recover_syntax {
            Vec::new()
        } else {
            package
                .graph()
                .dependencies_for(identity)
                .expect("virtual package graph contains every source module")
                .into_iter()
                .map(|(specifier, dependency)| {
                    (specifier, browser_module_id(&dependency, legacy_workspace))
                })
                .collect()
        };
        graph
            .add_module(id.clone(), dependencies)
            .map_err(|error| graph_failure(error, &paths))?;
        inputs.push(
            ProjectModuleInput::new(
                path,
                id,
                module.source(),
                format!("{}.js", path.trim_end_matches(".ssrg")),
            )
            .with_package_scope(&package_scope),
        );
    }
    graph
        .topological_order()
        .map_err(|error| graph_failure(error, &paths))?;
    let entry_module = browser_module_id(package.entry(), legacy_workspace);
    let entry_path = package
        .module(package.entry())
        .expect("virtual package contains its entry module")
        .source_path()
        .to_owned();
    let provider = match provider {
        Some(provider) => Some(prepare_provider_configuration(
            provider,
            &entry_module,
            &entry_path,
        )?),
        None => {
            let mut configuration = seseragi_runtime::browser_provider_configuration()
                .map_err(|error| provider_request_failure(&entry_path, error))?;
            configuration.entry_module = entry_module.clone();
            Some(configuration)
        }
    };

    Ok(BrowserProject {
        graph,
        inputs,
        entry_module,
        paths,
        provider,
    })
}

fn browser_module_id(module: &ModuleIdentity, legacy_workspace: bool) -> String {
    if legacy_workspace {
        format!("{PACKAGE_SCOPE}/{}", module.path().as_str())
    } else {
        logical_module_id(module)
    }
}

fn legacy_workspace_manifest(entry: &str) -> Result<String, ProjectFailure> {
    let (canonical, module, _) = source_identity(entry)?;
    if canonical != entry {
        return Err(ProjectFailure::problem(ProjectProblem::file(
            "SES-K0001",
            format!("source path must be normalized as `{canonical}`"),
            entry,
            None,
        )));
    }
    Ok(format!(
        "[package]\nname = \"playground/workspace\"\nversion = \"0.0.0\"\nlanguage = \"^0.1.0\"\n\n[run]\nentry = {}\n",
        serde_json::to_string(&module).expect("module path serializes as a TOML basic string")
    ))
}

fn virtual_package_failure(error: VirtualPackageLoadError) -> ProjectFailure {
    match error {
        VirtualPackageLoadError::InvalidSourcePath { path, reason } => {
            ProjectFailure::problem(ProjectProblem::file("SES-K0001", reason, path, None))
        }
        VirtualPackageLoadError::NonCanonicalSourcePath { path, canonical } => {
            ProjectFailure::problem(ProjectProblem::file(
                "SES-K0001",
                format!("source path must be normalized as `{canonical}`"),
                path,
                None,
            ))
        }
        VirtualPackageLoadError::DuplicateModule { module } => {
            ProjectFailure::problem(ProjectProblem::file(
                "SES-K0001",
                "workspace contains a duplicate source path or module identity",
                format!("{}.ssrg", module.as_str()),
                None,
            ))
        }
        VirtualPackageLoadError::Import {
            path,
            specifier,
            origin,
            code,
            reason,
            ..
        } => ProjectFailure::problem(ProjectProblem::file(
            code,
            format!("cannot resolve import `{specifier}`: {reason}"),
            path,
            Some(specifier_span(origin)),
        )),
        VirtualPackageLoadError::MissingModule {
            path,
            specifier,
            origin,
            dependency,
            ..
        } => ProjectFailure::problem(ProjectProblem::file(
            "SES-N0104",
            format!(
                "import `{specifier}` resolves to missing module `{}`",
                dependency.as_str()
            ),
            path,
            Some(specifier_span(origin)),
        )),
        VirtualPackageLoadError::ImportCycle {
            path,
            origin,
            cycle,
        } => ProjectFailure::problem(ProjectProblem::file(
            "SES-N0103",
            format!("this import closes the cycle {cycle}"),
            path,
            origin.map(specifier_span),
        )),
        VirtualPackageLoadError::GeneratedCollision {
            path,
            module,
            reason,
        } => ProjectFailure::problem(ProjectProblem::file(
            "SES-K0001",
            format!(
                "generated artifact collides with an existing {reason} `{}`",
                module.as_str()
            ),
            path,
            None,
        )),
        VirtualPackageLoadError::Graph(error) => virtual_graph_failure(error),
        error @ VirtualPackageLoadError::Manifest(_) => {
            ProjectFailure::problem(ProjectProblem::workspace("SES-K0101", error.to_string()))
        }
        other => ProjectFailure::problem(ProjectProblem::workspace("SES-K0001", other.to_string())),
    }
}

fn specifier_span(range: ByteRange) -> ByteSpan {
    ByteSpan {
        start: range.start,
        end: range.end,
    }
}

fn virtual_graph_failure(error: ModuleGraphError<ModuleIdentity>) -> ProjectFailure {
    let string_error = match error {
        ModuleGraphError::Cycle { modules } => ModuleGraphError::Cycle {
            modules: modules
                .into_iter()
                .map(|module| logical_module_id(&module))
                .collect(),
        },
        ModuleGraphError::MissingModule { module, dependency } => ModuleGraphError::MissingModule {
            module: logical_module_id(&module),
            dependency: logical_module_id(&dependency),
        },
        ModuleGraphError::DuplicateModule { module } => ModuleGraphError::DuplicateModule {
            module: logical_module_id(&module),
        },
        ModuleGraphError::DuplicateSpecifier { module, specifier } => {
            ModuleGraphError::DuplicateSpecifier {
                module: logical_module_id(&module),
                specifier,
            }
        }
    };
    let paths = match &string_error {
        ModuleGraphError::MissingModule { module, .. }
        | ModuleGraphError::DuplicateModule { module }
        | ModuleGraphError::DuplicateSpecifier { module, .. } => {
            BTreeMap::from([(module.clone(), source_path_for_logical_id(module))])
        }
        ModuleGraphError::Cycle { modules } => modules
            .iter()
            .map(|module| (module.clone(), source_path_for_logical_id(module)))
            .collect(),
    };
    graph_failure(string_error, &paths)
}

fn source_path_for_logical_id(module: &str) -> String {
    module
        .rsplit_once("::")
        .map_or_else(|| module.to_owned(), |(_, path)| format!("{path}.ssrg"))
}

fn prepare_provider_configuration(
    request: ProjectProviderRequest,
    entry_module: &str,
    entry_path: &str,
) -> Result<ProjectProviderConfiguration, ProjectFailure> {
    if request.target.trim().is_empty()
        || request.backend_family.trim().is_empty()
        || request.backend_abi_major == 0
    {
        return Err(provider_request_failure(
            entry_path,
            "provider target, backend family and non-zero ABI major are required",
        ));
    }
    let contracts = request
        .contracts
        .into_iter()
        .map(|contract| {
            ProviderContract::from_json(&contract.to_string()).map_err(|error| {
                provider_request_failure(
                    entry_path,
                    format!("invalid Provider Contract artifact: {error}"),
                )
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let candidates = request
        .candidates
        .into_iter()
        .map(|candidate| {
            let manifest =
                ProviderManifest::from_json(&candidate.manifest.to_string()).map_err(|error| {
                    provider_request_failure(
                        entry_path,
                        format!("invalid provider manifest artifact: {error}"),
                    )
                })?;
            let contract =
                ProviderContract::from_json(&candidate.contract.to_string()).map_err(|error| {
                    provider_request_failure(
                        entry_path,
                        format!("invalid provider Contract artifact: {error}"),
                    )
                })?;
            Ok(ProviderCandidate {
                manifest,
                contract,
                visibility: match candidate.visibility {
                    ProjectProviderVisibility::ToolchainBuiltin => {
                        CandidateVisibility::ToolchainBuiltin
                    }
                    ProjectProviderVisibility::RootDirectDependency => {
                        CandidateVisibility::RootDirectDependency
                    }
                },
                package: ProviderPackageMetadata {
                    version: candidate.package.version,
                    source_identity: candidate.package.source_identity,
                    content_digest: candidate.package.content_digest,
                },
                artifact_digest: candidate.artifact_digest,
                host_packages: candidate
                    .host_packages
                    .into_iter()
                    .map(|package| ResolvedHostPackage {
                        name: package.name,
                        version: package.version,
                        source_identity: package.source_identity,
                        content_digest: package.content_digest,
                    })
                    .collect(),
            })
        })
        .collect::<Result<Vec<_>, ProjectFailure>>()?;
    let transitive_requirements = request
        .transitive_requirements
        .into_iter()
        .map(|requirement| RequiredService {
            requirement: ServiceRequirement {
                field: requirement.field,
                service: requirement.service,
            },
            contract_version: requirement.contract_version,
            traces: requirement
                .traces
                .into_iter()
                .map(requirement_trace)
                .collect(),
        })
        .collect();
    let compatibility = ProviderCompatibilityContext {
        target_extensions: request
            .compatibility
            .target_extensions
            .into_iter()
            .map(|requirement| TargetExtensionRequirement {
                extension: requirement.extension,
                trace: requirement_trace(requirement.trace),
            })
            .collect(),
        runtime_packages: request
            .compatibility
            .runtime_packages
            .into_iter()
            .map(|requirement| RuntimePackageCompatibility {
                provider: requirement.provider,
                required_identity: requirement.required_identity,
                required_digest: requirement.required_digest,
                actual_identity: requirement.actual_identity,
                actual_digest: requirement.actual_digest,
                trace: requirement_trace(requirement.trace),
            })
            .collect(),
        compiler_features: request
            .compatibility
            .compiler_features
            .into_iter()
            .map(|requirement| CompilerFeatureRequirement {
                provider: requirement.provider,
                required: requirement.required.into_iter().collect(),
                supported: requirement.supported.into_iter().collect(),
                trace: requirement_trace(requirement.trace),
            })
            .collect(),
        conformance: request
            .compatibility
            .conformance
            .into_iter()
            .map(|requirement| ProviderConformanceRequirement {
                provider: requirement.provider,
                required_profile: requirement.required_profile,
                required_digest: requirement.required_digest,
                actual_profile: requirement.actual_profile,
                actual_digest: requirement.actual_digest,
                trace: requirement_trace(requirement.trace),
            })
            .collect(),
    };
    Ok(ProjectProviderConfiguration {
        entry_module: entry_module.to_owned(),
        contracts,
        candidates,
        context: ProviderResolutionContext {
            target: request.target,
            backend_family: request.backend_family,
            backend_abi_major: request.backend_abi_major,
            runtime_features: request.runtime_features.into_iter().collect(),
            explicit: request.explicit,
            defaults: request.defaults,
        },
        transitive_requirements,
        compatibility,
    })
}

fn requirement_trace(trace: ProjectRequirementTrace) -> RequirementTrace {
    RequirementTrace {
        package: trace.package,
        module: trace.module,
        source: trace.source,
        start: trace.start,
        end: trace.end,
    }
}

fn provider_request_failure(path: &str, message: impl Into<String>) -> ProjectFailure {
    let mut problem = ProjectProblem::file("SES-K0200", message, path, None);
    problem.label = Some("provider.invalid-catalog".to_owned());
    ProjectFailure::problem(problem)
}

fn parse_request(request: &str) -> Result<ProjectRequest, ProjectFailure> {
    let request: ProjectRequest = serde_json::from_str(request).map_err(|error| {
        ProjectFailure::problem(ProjectProblem::workspace(
            "SES-K0001",
            format!("invalid project request JSON: {error}"),
        ))
    })?;
    if request.schema != PROJECT_SCHEMA {
        return Err(ProjectFailure::problem(ProjectProblem::workspace(
            "SES-K0001",
            format!("project request schema must be {PROJECT_SCHEMA}"),
        )));
    }
    Ok(request)
}

fn select_format_source(request: ProjectRequest, path: &str) -> Result<String, ProjectFailure> {
    let (canonical, _, _) = source_identity(path)?;
    if canonical != path {
        return Err(ProjectFailure::problem(ProjectProblem::file(
            "SES-K0001",
            format!("source path must be normalized as `{canonical}`"),
            path,
            None,
        )));
    }
    let mut seen = BTreeSet::new();
    let mut selected = None;
    for file in request.files {
        let (file_path, _, _) = source_identity(&file.path)?;
        if file_path != file.path || !seen.insert(file_path.clone()) {
            return Err(ProjectFailure::problem(ProjectProblem::file(
                "SES-K0001",
                "workspace contains a non-normalized or duplicate source path",
                file.path,
                None,
            )));
        }
        if file_path == path {
            selected = Some(file.source);
        }
    }
    selected.ok_or_else(|| {
        ProjectFailure::problem(ProjectProblem::file(
            "SES-K0001",
            "format target is not present in the workspace",
            path,
            None,
        ))
    })
}

fn source_identity(path: &str) -> Result<(String, String, String), ProjectFailure> {
    if path.contains('\0') {
        return Err(ProjectFailure::problem(ProjectProblem::file(
            "SES-K0001",
            "source path must not contain NUL",
            path,
            None,
        )));
    }
    let Some(module_path) = path.strip_suffix(".ssrg") else {
        return Err(ProjectFailure::problem(ProjectProblem::file(
            "SES-K0001",
            "source path must end in `.ssrg`",
            path,
            None,
        )));
    };
    let module_path = ModulePath::parse(module_path).map_err(|error| {
        ProjectFailure::problem(ProjectProblem::file(
            "SES-K0001",
            format!("invalid source path `{path}`: {error}"),
            path,
            None,
        ))
    })?;
    let module_path = module_path.as_str().to_owned();
    let canonical_path = format!("{module_path}.ssrg");
    let module = format!("{PACKAGE_SCOPE}/{module_path}");
    Ok((canonical_path, module_path, module))
}

fn graph_failure(
    error: ModuleGraphError<String>,
    paths: &BTreeMap<String, String>,
) -> ProjectFailure {
    let (code, message, module) = match error {
        ModuleGraphError::Cycle { modules } => (
            "SES-N0103",
            format!(
                "module import graph contains a cycle: {}",
                modules.join(" -> ")
            ),
            modules.first().cloned(),
        ),
        ModuleGraphError::MissingModule { module, dependency } => (
            "SES-N0104",
            format!("module `{module}` depends on missing module `{dependency}`"),
            Some(module),
        ),
        ModuleGraphError::DuplicateModule { module } => (
            "SES-K0001",
            format!("duplicate module `{module}`"),
            Some(module),
        ),
        ModuleGraphError::DuplicateSpecifier { module, specifier } => (
            "SES-N0101",
            format!("module `{module}` contains duplicate specifier `{specifier}`"),
            Some(module),
        ),
    };
    ProjectFailure::problem(ProjectProblem {
        code: code.to_owned(),
        message,
        path: module.map(|module| path_for_module(paths, &module)),
        primary: None,
        label: None,
        details: None,
    })
}

fn driver_failure(error: ProjectCompileError, paths: &BTreeMap<String, String>) -> ProjectFailure {
    match error {
        ProjectCompileError::Diagnostics { modules } => ProjectFailure::diagnostics_many(
            modules
                .into_iter()
                .map(|module| ProjectFileDiagnostics {
                    path: path_for_module(paths, &module.module),
                    diagnostics: module.diagnostics,
                })
                .collect(),
        ),
        ProjectCompileError::MixedProfiles { module } => {
            ProjectFailure::problem(ProjectProblem::file(
                "SES-K0001",
                "project modules must use the same build profile".to_owned(),
                path_for_module(paths, &module),
                None,
            ))
        }
        ProjectCompileError::Graph(error) => graph_failure(error, paths),
        ProjectCompileError::DuplicateInput { module } => {
            ProjectFailure::problem(ProjectProblem::file(
                "SES-K0001",
                format!("duplicate project input `{module}`"),
                path_for_module(paths, &module),
                None,
            ))
        }
        ProjectCompileError::UnexpectedInput { module } => {
            ProjectFailure::problem(ProjectProblem::file(
                "SES-K0001",
                format!("unexpected project input `{module}`"),
                path_for_module(paths, &module),
                None,
            ))
        }
        ProjectCompileError::MissingInput { module } => {
            ProjectFailure::problem(ProjectProblem::file(
                "SES-K0001",
                format!("missing project input `{module}`"),
                path_for_module(paths, &module),
                None,
            ))
        }
        ProjectCompileError::DuplicateOutputPath {
            path,
            first_module,
            second_module,
        } => ProjectFailure::problem(ProjectProblem::file(
            "SES-K0001",
            format!("modules `{first_module}` and `{second_module}` both generate output `{path}`"),
            path_for_module(paths, &first_module),
            None,
        )),
        ProjectCompileError::GraphImportMismatch {
            module,
            graph_specifiers,
            source_specifiers,
        } => ProjectFailure::problem(ProjectProblem::file(
            "SES-K0001",
            format!(
                "project graph imports do not match source imports (graph: {}; source: {})",
                format_specifiers(&graph_specifiers),
                format_specifiers(&source_specifiers)
            ),
            path_for_module(paths, &module),
            None,
        )),
        ProjectCompileError::LinkTarget { module, error } => ProjectFailure::problem(
            link_target_problem(error, paths, path_for_module(paths, &module)),
        ),
        ProjectCompileError::OutputPlan { module, error } => {
            ProjectFailure::problem(output_plan_problem(error, path_for_module(paths, &module)))
        }
        ProjectCompileError::Compile {
            module,
            error: LinkedCompileError::Diagnostics(diagnostics),
        } => ProjectFailure::diagnostics(path_for_module(paths, &module), diagnostics),
        ProjectCompileError::Compile {
            module,
            error: LinkedCompileError::TypeScriptPlan(error),
        } => ProjectFailure::problem(typescript_plan_problem(
            error,
            path_for_module(paths, &module),
        )),
        ProjectCompileError::Provider { diagnostic } => {
            let trace = diagnostic.trace.as_ref();
            ProjectFailure::problem(ProjectProblem {
                code: diagnostic.code,
                message: diagnostic.message,
                path: trace.map(|trace| trace.source.clone()),
                primary: trace.map(|trace| SourceRange {
                    start: trace.start as usize,
                    end: trace.end as usize,
                }),
                label: Some(diagnostic.label),
                details: Some(ProjectProviderProblemDetails {
                    service: diagnostic.details.service,
                    target: diagnostic.details.target,
                    backend_family: diagnostic.details.backend_family,
                    backend_abi_major: diagnostic.details.backend_abi_major,
                    provider: diagnostic.details.provider,
                    candidates: diagnostic.details.candidates,
                    compatible_targets: diagnostic.details.compatible_targets,
                    reasons: diagnostic.details.reasons,
                    required: diagnostic.details.required,
                    actual: diagnostic.details.actual,
                }),
            })
        }
    }
}

fn format_specifiers(specifiers: &[String]) -> String {
    if specifiers.is_empty() {
        "none".to_owned()
    } else {
        specifiers
            .iter()
            .map(|specifier| format!("`{specifier}`"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn link_target_problem(
    error: LinkTargetError,
    paths: &BTreeMap<String, String>,
    fallback_path: String,
) -> ProjectProblem {
    let (code, message, path, primary) = match error {
        LinkTargetError::ModuleMismatch { header, interface } => {
            let path = path_for_module(paths, &header);
            (
                "SES-K0001",
                format!(
                    "linked module identity differs between source header `{header}` and interface `{interface}`"
                ),
                path,
                None,
            )
        }
        LinkTargetError::SourceMismatch { header, interface } => (
            "SES-K0001",
            format!(
                "linked source identity differs between source header `{header}` and interface `{interface}`"
            ),
            fallback_path,
            None,
        ),
        LinkTargetError::MissingPublicExport {
            module,
            namespace,
            name,
            declaration,
        } => {
            let path = path_for_module(paths, &module);
            (
                "SES-N0104",
                format!("module `{module}` does not publicly export `{namespace}.{name}`"),
                path,
                Some(declaration),
            )
        }
    };
    ProjectProblem::file(code, message, path, primary)
}

fn output_plan_problem(error: TypeScriptOutputPlanError, path: String) -> ProjectProblem {
    let message = match error {
        TypeScriptOutputPlanError::InvalidImporterPath { path } => {
            format!("generated importer path `{path}` is invalid")
        }
        TypeScriptOutputPlanError::InvalidDependencyPath { module, path } => {
            format!("generated dependency path `{path}` for module `{module}` is invalid")
        }
        TypeScriptOutputPlanError::InvalidGeneratedOutputPath { path } => {
            format!("generated output path `{path}` is invalid")
        }
        TypeScriptOutputPlanError::DuplicateModule { module } => {
            format!("module `{module}` appears more than once in the TypeScript output plan")
        }
        TypeScriptOutputPlanError::DuplicateOutputPath { path } => {
            format!("TypeScript output path `{path}` is assigned more than once")
        }
        TypeScriptOutputPlanError::DuplicateInstanceIdentity { module, identity } => format!(
            "instance `{identity}` from module `{module}` appears more than once in the TypeScript output plan"
        ),
        TypeScriptOutputPlanError::DuplicateInstanceExport {
            module,
            dictionary_export,
        } => format!(
            "instance export `{dictionary_export}` from module `{module}` appears more than once"
        ),
    };
    ProjectProblem::file("SES-K0001", message, path, None)
}

fn typescript_plan_problem(error: TypeScriptLoweringError, path: String) -> ProjectProblem {
    let message = match error {
        // The driver turns lowering invariants into located diagnostics; keep
        // a direct caller's failure distinct from project configuration.
        TypeScriptLoweringError::Internal(error) => {
            return ProjectProblem::file(
                "SES-I0001",
                format!("Internal compiler error: {error}"),
                path,
                None,
            );
        }
        TypeScriptLoweringError::MissingOutputSpecifier {
            module,
            source_specifier,
        } => format!(
            "TypeScript output for module `{module}` has no mapping for source import `{source_specifier}`"
        ),
        TypeScriptLoweringError::MissingInstanceOutput { module, identity } => format!(
            "TypeScript output for module `{module}` has no instance output for `{identity}`"
        ),
        TypeScriptLoweringError::MissingInstanceOutputSpecifier { module, identity } => format!(
            "TypeScript output for module `{module}` has no output specifier for instance `{identity}`"
        ),
        TypeScriptLoweringError::MissingExternalTypeBinding { canonical } => {
            format!("TypeScript output has no external type binding for `{canonical}`")
        }
        TypeScriptLoweringError::MissingSourceTypeProvider { canonical } => {
            format!("TypeScript output has no source type provider for `{canonical}`")
        }
        TypeScriptLoweringError::AmbiguousSourceTypeProvider { canonical } => {
            format!("TypeScript output has multiple source type providers for `{canonical}`")
        }
        TypeScriptLoweringError::MissingTypeOutputSpecifier { module, canonical } => format!(
            "TypeScript output for module `{module}` has no output specifier for type `{canonical}`"
        ),
        TypeScriptLoweringError::ImportNameCollision { local } => {
            format!("TypeScript import name `{local}` is assigned more than once")
        }
    };
    ProjectProblem::file("SES-K0001", message, path, None)
}

fn path_for_module(paths: &BTreeMap<String, String>, module: &str) -> String {
    paths
        .get(module)
        .cloned()
        .unwrap_or_else(|| format!("{module}.ssrg"))
}

#[cfg(test)]
#[path = "project/facade_rename_tests.rs"]
mod facade_rename_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn request(files: Value, entry: &str) -> String {
        json!({ "schema": 1, "entry": entry, "files": files }).to_string()
    }

    fn request_with_provider(files: Value, entry: &str, provider: Value) -> String {
        json!({
            "schema": 1,
            "entry": entry,
            "files": files,
            "provider": provider
        })
        .to_string()
    }

    fn provider_request(service: &str) -> Value {
        json!({
            "target": "bun-process",
            "backendFamily": "typescript",
            "backendAbiMajor": 1,
            "runtimeFeatures": ["foreign.task-load"],
            "contracts": [{
                "schema": 1,
                "kind": "provider-contract",
                "identity": service,
                "version": { "major": 1, "minor": 0 },
                "requirement": { "field": "clock", "type": service },
                "operations": [{
                    "identity": format!("{service}#now"),
                    "kind": "one-shot",
                    "input": { "kind": "unit" },
                    "success": { "kind": "primitive", "name": "int" },
                    "failure": { "kind": "never" },
                    "portability": { "kind": "portable" },
                    "summary": "Read the clock."
                }]
            }]
        })
    }

    #[test]
    fn returns_the_same_structured_provider_problem_from_analyze_and_compile() {
        let source = concat!(
            "pub type Clock = | Clock\n\n",
            "pub effect fn main -> Unit with clock: Clock =\n",
            "  succeed ()\n"
        );
        let request = request_with_provider(
            json!([{ "path": "main.ssrg", "source": source }]),
            "main.ssrg",
            provider_request("playground/main::Clock"),
        );

        let analyzed: Value = serde_json::from_str(&analyze_project(&request)).unwrap();
        let compiled: Value = serde_json::from_str(&compile_project(&request)).unwrap();
        assert_eq!(analyzed["status"], "failure");
        assert_eq!(compiled["status"], "failure");
        assert_eq!(compiled["problems"], analyzed["problems"]);
        assert_eq!(compiled["problems"].as_array().unwrap().len(), 1);
        let problem = &compiled["problems"][0];
        assert_eq!(problem["code"], "SES-K0201");
        assert_eq!(problem["label"], "provider.missing");
        assert_eq!(problem["path"], "main.ssrg");
        assert!(
            problem["primary"]["end"].as_u64().unwrap()
                > problem["primary"]["start"].as_u64().unwrap()
        );
        assert_eq!(problem["details"]["service"], "playground/main::Clock");
        assert_eq!(problem["details"]["target"], "bun-process");
        assert_eq!(problem["details"]["backendFamily"], "typescript");
        assert_eq!(problem["details"]["backendAbiMajor"], 1);
        assert!(compiled.get("modules").is_none());
    }

    #[test]
    fn target_prefilter_reports_one_problem_before_provider_resolution() {
        let source = "pub effect fn main -> Unit with Dom =\n  succeed ()\n";
        let request = request_with_provider(
            json!([{ "path": "main.ssrg", "source": source }]),
            "main.ssrg",
            json!({
                "target": "bun-process",
                "backendFamily": "typescript",
                "backendAbiMajor": 1
            }),
        );

        let analyzed: Value = serde_json::from_str(&analyze_project(&request)).unwrap();
        let compiled: Value = serde_json::from_str(&compile_project(&request)).unwrap();
        assert_eq!(compiled["problems"], analyzed["problems"]);
        assert_eq!(compiled["problems"].as_array().unwrap().len(), 1);
        assert_eq!(compiled["problems"][0]["code"], "SES-K0203");
        assert_eq!(
            compiled["problems"][0]["details"]["compatibleTargets"],
            json!(["browser"])
        );
        assert!(compiled.get("modules").is_none());
    }

    #[test]
    fn imported_nominal_unit_construction_keeps_its_owner_and_anonymous_entry() {
        let source = concat!(
            "import {Unit, genuine} from \"./bridge\"\n",
            "pub effect fn main = do {\n",
            "  let owned: Unit = Unit {value: 42}\n",
            "  genuine ()\n",
            "}\n"
        );
        let make_request = |main: &str| {
            request(
                json!([
                    {
                        "path": "domain.ssrg",
                        "source": include_str!("../../../examples/spec/fixtures/rust-backend-projects/imported-unit-identity/src/domain.ssrg")
                    },
                    {
                        "path": "bridge.ssrg",
                        "source": "pub import {Unit, genuine} from \"./domain\"\n"
                    },
                    {"path": "main.ssrg", "source": main}
                ]),
                "main.ssrg",
            )
        };
        let compiled: Value =
            serde_json::from_str(&compile_project(&make_request(source))).unwrap();
        assert_eq!(compiled["status"], "success", "{compiled}");
        assert!(compiled["entry"].get("error").is_none(), "{compiled}");
        assert!(compiled["entry"]["contract"].is_object(), "{compiled}");
        let main = compiled["modules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|module| module["path"] == "main.ssrg")
            .unwrap();
        let typescript = main["generated"]["typescript"].as_str().unwrap();
        assert!(typescript.contains("as unknown as Unit"), "{typescript}");
        assert!(typescript.contains("genuine(undefined)"), "{typescript}");

        let wrong_argument = source.replace("genuine ()", "genuine (Unit {value: 42})");
        let refused: Value =
            serde_json::from_str(&compile_project(&make_request(&wrong_argument))).unwrap();
        assert_eq!(refused["status"], "failure", "{refused}");
        assert!(refused.get("modules").is_none(), "{refused}");
        assert!(refused["diagnostics"]
            .as_array()
            .is_some_and(|d| !d.is_empty()));
    }

    #[test]
    fn compiles_and_analyzes_a_multi_module_browser_workspace() {
        let request = request(
            json!([
                {
                    "path": "domain.ssrg",
                    "source": "pub fn double value: Int -> Int = value + value\n"
                },
                {
                    "path": "main.ssrg",
                    "source": "import { double } from \"./domain\"\n\npub effect fn main -> Unit with Console fails ConsoleError =\n  double 21 |> debug |> println\n"
                }
            ]),
            "main.ssrg",
        );

        let compiled: Value = serde_json::from_str(&compile_project(&request)).unwrap();
        assert_eq!(compiled["status"], "success");
        assert_eq!(compiled["modules"].as_array().unwrap().len(), 2);
        assert_eq!(compiled["entry"]["path"], "main.ssrg");
        assert_eq!(
            compiled["entry"]["contract"]["environment"][0]["service"],
            "console"
        );
        assert!(compiled["modules"][1]["generated"]["typescript"]
            .as_str()
            .unwrap()
            .contains("from \"./domain.js\""));

        let analyzed: Value = serde_json::from_str(&analyze_project(&request)).unwrap();
        assert_eq!(analyzed["status"], "success");
        assert_eq!(analyzed["documents"].as_array().unwrap().len(), 2);
        let main = analyzed["documents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|document| document["path"] == "main.ssrg")
            .unwrap();
        assert!(main["document"]["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .any(|symbol| symbol["name"] == "double" && symbol["module"] == "playground/domain"));
    }

    #[test]
    fn editor_analysis_retains_linked_queries_with_an_invalid_tail_but_compile_rejects_it() {
        let source =
            "import { double } from \"./domain\"\nlet answer = double 21\nlet unfinished = 1 +\n";
        let input = request(
            json!([
                {"path":"domain.ssrg","source":"pub fn double value: Int -> Int = value + value\n"},
                {"path":"main.ssrg","source":source}
            ]),
            "main.ssrg",
        );
        let strict: Value = serde_json::from_str(&analyze_project(&input)).unwrap();
        let mut editor_request: Value = serde_json::from_str(&input).unwrap();
        editor_request["editorRecovery"] = json!(true);
        let analyzed: Value =
            serde_json::from_str(&analyze_project(&editor_request.to_string())).unwrap();
        assert_eq!(analyzed["status"], "success", "{analyzed}");
        let main = analyzed["documents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|document| document["path"] == "main.ssrg")
            .unwrap();
        assert!(main["document"]["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .any(|symbol| symbol["name"] == "double" && symbol["module"] == "playground/domain"));
        assert!(!main["document"]["diagnostics"]["diagnostics"]
            .as_array()
            .unwrap()
            .is_empty());
        let compiled: Value = serde_json::from_str(&compile_project(&input)).unwrap();
        assert_eq!(compiled["status"], "failure");
        assert_eq!(strict["status"], "failure");
        assert_eq!(strict["diagnostics"], compiled["diagnostics"]);
        let editor_compile: Value =
            serde_json::from_str(&compile_project(&editor_request.to_string())).unwrap();
        assert_eq!(editor_compile["status"], "failure");
        assert_eq!(editor_compile["diagnostics"], compiled["diagnostics"]);
        assert!(compiled.get("modules").is_none());
    }

    #[test]
    fn uses_manifest_package_identity_for_virtual_workspace_modules() {
        let request = json!({
            "schema": 1,
            "manifest": concat!(
                "[package]\n",
                "name = \"acme/web-app\"\n",
                "version = \"1.2.3\"\n",
                "language = \"^0.1.0\"\n\n",
                "[run]\n",
                "entry = \"main\"\n"
            ),
            "files": [
                {
                    "path": "domain.ssrg",
                    "source": "pub fn double value: Int -> Int = value + value\n"
                },
                {
                    "path": "main.ssrg",
                    "source": "import { double } from \"./domain\"\npub effect fn main -> Unit with Console fails ConsoleError =\n  double 21 |> debug |> println\n"
                }
            ]
        })
        .to_string();

        let analyzed: Value = serde_json::from_str(&analyze_project(&request)).unwrap();
        assert_eq!(analyzed["status"], "success", "{analyzed}");
        let main = analyzed["documents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|document| document["path"] == "main.ssrg")
            .unwrap();
        assert_eq!(main["module"], "acme/web-app@1.2.3::main");
        assert!(
            main["document"]
                .to_string()
                .contains("acme/web-app@1.2.3::domain"),
            "{main}"
        );
    }

    #[test]
    fn selects_toolchain_browser_providers_for_standard_clock_and_http_apis() {
        let source = concat!(
            "import * as clock from \"std/clock\"\n",
            "import * as effects from \"std/effect\"\n",
            "import * as http from \"std/http\"\n\n",
            "import * as text from \"std/text\"\n\n",
            "pub type AppError deriving Show =\n",
            "  | BuildFailure http.HttpBuildError\n",
            "  | HttpFailure String\n",
            "  | TextFailure text.Utf8DecodeError\n",
            "  | ConsoleFailure ConsoleError\n\n",
            "fn httpFailure error: http.HttpError -> AppError =\n",
            "  HttpFailure (http.errorMessage error)\n\n",
            "pub effect fn main -> Unit\n",
            "with Console, clock: clock.Clock, httpClient: http.HttpClient\n",
            "fails AppError =\n",
            "  do {\n",
            "    instant <- clock.now ()\n",
            "    url <- http.parseUrl \"https://example.test/seseragi\"\n",
            "      |> effects.fromEither\n",
            "      |> effects.mapError BuildFailure\n",
            "    response <- http.request http.get url\n",
            "      |> http.sendEmpty (http.defaultBodyLimit ())\n",
            "      |> mapError httpFailure\n",
            "    body <- http.responseBody response\n",
            "      |> text.decodeUtf8\n",
            "      |> effects.fromEither\n",
            "      |> effects.mapError TextFailure\n",
            "    println body |> mapError ConsoleFailure\n",
            "  }\n",
        );
        let request = request(
            json!([{ "path": "main.ssrg", "source": source }]),
            "main.ssrg",
        );

        let compiled: Value = serde_json::from_str(&compile_project(&request)).unwrap();
        assert_eq!(compiled["status"], "success", "{compiled}");
        let providers = compiled["entry"]["contract"]["providers"]
            .as_array()
            .unwrap();
        assert_eq!(providers.len(), 2);
        assert_eq!(providers[0]["provider"], "seseragi/runtime-browser#clock");
        assert_eq!(
            providers[0]["entryModule"],
            "seseragi/runtime-browser/clock"
        );
        assert_eq!(
            providers[1]["provider"],
            "seseragi/runtime-browser#http-client"
        );
        assert_eq!(
            providers[1]["entryModule"],
            "seseragi/runtime-browser/http-client"
        );
        let generated = compiled["modules"][0]["generated"]["typescript"]
            .as_str()
            .unwrap();
        assert!(generated.contains("@seseragi/runtime/clock"));
        assert!(generated.contains("@seseragi/runtime/http-client"));
        assert!(!source.contains("runtime-browser"));
    }

    #[test]
    fn selects_browser_navigation_and_lowers_location_history_operations() {
        let source = concat!(
            "import * as navigation from \"std/web/navigation\"\n\n",
            "pub type AppError deriving Show =\n",
            "  | NavigationFailure navigation.NavigationError\n\n",
            "pub effect fn main -> Unit\n",
            "with navigation: navigation.Navigation\n",
            "fails AppError =\n",
            "  do {\n",
            "    location <- navigation.current () |> mapError NavigationFailure\n",
            "    _ <- navigation.replace (navigation.locationUrl location)\n",
            "      |> mapError NavigationFailure\n",
            "    succeed ()\n",
            "  }\n",
        );
        let request = request(
            json!([{ "path": "main.ssrg", "source": source }]),
            "main.ssrg",
        );

        let compiled: Value = serde_json::from_str(&compile_project(&request)).unwrap();
        assert_eq!(compiled["status"], "success", "{compiled}");
        let providers = compiled["entry"]["contract"]["providers"]
            .as_array()
            .unwrap_or_else(|| panic!("{compiled}"));
        assert_eq!(providers.len(), 1);
        assert_eq!(
            providers[0]["provider"],
            "seseragi/runtime-browser#navigation"
        );
        assert_eq!(
            providers[0]["entryModule"],
            "seseragi/runtime-browser/navigation"
        );
        let generated = compiled["modules"][0]["generated"]["typescript"]
            .as_str()
            .unwrap();
        assert!(generated.contains("@seseragi/runtime/navigation"));
        assert!(generated.contains("locationUrl"));
        assert!(generated.contains("replace"));
        assert!(!source.contains("runtime-browser"));
    }

    #[test]
    fn selects_browser_storage_and_lowers_string_storage_operations() {
        let source = concat!(
            "import * as storage from \"std/web/storage\"\n\n",
            "pub type AppError deriving Show =\n",
            "  | StorageFailure storage.StorageError\n\n",
            "pub effect fn main -> Unit\n",
            "with storage: storage.Storage\n",
            "fails AppError =\n",
            "  do {\n",
            "    _ <- storage.set storage.Local \"profile\" \"seseragi\"\n",
            "      |> mapError StorageFailure\n",
            "    _ <- storage.get storage.Local \"profile\"\n",
            "      |> mapError StorageFailure\n",
            "    _ <- storage.remove storage.Local \"profile\"\n",
            "      |> mapError StorageFailure\n",
            "    succeed ()\n",
            "  }\n",
        );
        let request = request(
            json!([{ "path": "main.ssrg", "source": source }]),
            "main.ssrg",
        );

        let compiled: Value = serde_json::from_str(&compile_project(&request)).unwrap();
        assert_eq!(compiled["status"], "success", "{compiled}");
        let providers = compiled["entry"]["contract"]["providers"]
            .as_array()
            .unwrap_or_else(|| panic!("{compiled}"));
        assert_eq!(providers.len(), 1);
        assert_eq!(providers[0]["provider"], "seseragi/runtime-browser#storage");
        assert_eq!(
            providers[0]["entryModule"],
            "seseragi/runtime-browser/storage"
        );
        let generated = compiled["modules"][0]["generated"]["typescript"]
            .as_str()
            .unwrap();
        assert!(generated.contains("@seseragi/runtime/storage"));
        assert!(generated.contains("Local"));
        assert!(generated.contains("set"));
        assert!(generated.contains("get"));
        assert!(generated.contains("remove"));
        assert!(!source.contains("runtime-browser"));
    }

    #[test]
    fn rejects_browser_unsupported_standard_imports_before_execution() {
        let source = concat!(
            "import * as server from \"std/http/server\"\n\n",
            "pub effect fn main -> Unit with httpServer: server.HttpServer =\n",
            "  succeed ()\n",
        );
        let request = request(
            json!([{ "path": "main.ssrg", "source": source }]),
            "main.ssrg",
        );

        let compiled: Value = serde_json::from_str(&compile_project(&request)).unwrap();
        assert_eq!(compiled["status"], "failure");
        assert_eq!(compiled["problems"][0]["code"], "SES-K0203");
        assert_eq!(
            compiled["problems"][0]["details"]["required"],
            json!(["std/http/server"])
        );
        assert_eq!(
            compiled["problems"][0]["details"]["compatibleTargets"],
            json!(["process"])
        );
        assert_eq!(
            compiled["problems"][0]["details"]["reasons"],
            json!(["standard-module-target"])
        );
        assert!(compiled.get("modules").is_none());
    }

    #[test]
    fn returns_nested_never_evidence_for_a_project_dom_runtime_failure() {
        let request = request(
            json!([{
                "path": "main.ssrg",
                "source": "import * as dom from \"std/web/dom\"\n\npub effect fn main -> Unit\nfails dom.DomRuntimeError<Never> =\n  succeed ()\n"
            }]),
            "main.ssrg",
        );

        let compiled: Value = serde_json::from_str(&compile_project(&request)).unwrap();

        assert_eq!(compiled["status"], "success");
        assert_eq!(
            compiled["entry"]["contract"]["failureRenderer"],
            json!({
                "kind": "show",
                "module": "@seseragi/runtime/show",
                "export": "domRuntimeErrorShow",
                "arguments": [{
                    "module": "@seseragi/runtime/show",
                    "export": "neverShow"
                }]
            })
        );
    }

    #[test]
    fn selects_a_failure_dictionary_from_a_generated_provider_module() {
        let request = request(
            json!([
                {
                    "path": "domain/provider.ssrg",
                    "source": "pub type InputError deriving Show =\n  | InvalidInput String\n"
                },
                {
                    "path": "effects/facade.ssrg",
                    "source": "import { InputError, InvalidInput } from \"../domain/provider\"\n\npub effect fn reject input: String =\n  fail (InvalidInput input)\n"
                },
                {
                    "path": "app/main.ssrg",
                    "source": "import { reject } from \"../effects/facade\"\n\npub effect fn main =\n  do {\n    reject \"lizard\"\n    succeed ()\n  }\n"
                }
            ]),
            "app/main.ssrg",
        );

        let compiled: Value = serde_json::from_str(&compile_project(&request)).unwrap();
        assert_eq!(compiled["status"], "success");
        assert_eq!(
            compiled["entry"]["contract"]["failureRenderer"]["module"], "./domain/provider.ts",
            "{compiled}"
        );
        assert_eq!(
            compiled["entry"]["contract"]["failureRenderer"]["export"],
            "__ssrg$instance$Show$0"
        );
    }

    #[test]
    fn reports_imports_and_paths_as_the_cli_does() {
        let manifest = "[package]\nname = \"me/app\"\nversion = \"1.0.0\"\nlanguage = \"^0.1.0\"\n\n[exports]\n\".\" = \"lib\"\n\"sub\" = \"lib\"\n\n[run]\nentry = \"main\"\n";
        let compile = |specifier: &str, manifest: &str| -> Value {
            let main = format!(
                "import {{ one }} from \"{specifier}\"\n\npub effect fn main = println (show one)\n"
            );
            let request = json!({
                "schema": 1,
                "manifest": manifest,
                "files": [
                    { "path": "lib.ssrg", "source": "pub let one: Int = 1\n" },
                    { "path": "main.ssrg", "source": main }
                ]
            });
            serde_json::from_str(&compile_project(&request.to_string())).unwrap()
        };
        for specifier in ["me/app", "me/app/sub"] {
            let compiled = compile(specifier, manifest);
            assert_eq!(compiled["status"], "success", "{compiled}");
        }
        for (specifier, code) in [
            ("me/app/other", "SES-N0104"),
            ("me/apple", "SES-K0103"),
            ("other/pkg", "SES-K0103"),
            ("./missing", "SES-N0104"),
            ("../outside", "SES-N0104"),
        ] {
            let compiled = compile(specifier, manifest);
            let problem = &compiled["problems"][0];
            assert_eq!(problem["code"], code, "{compiled}");
            assert_eq!(problem["path"], "main.ssrg");
            // The specifier with its quotes.
            assert_eq!(
                problem["primary"],
                json!({ "start": 20, "end": 22 + specifier.len() }),
                "{specifier}"
            );
        }
        let declared = format!("{manifest}\n[dependencies]\n\"other/pkg\" = \"^1.0.0\"\n");
        for (specifier, code, reason) in [
            ("other/pkg", "SES-N0104", "cannot load other packages"),
            ("other/pkg/sub", "SES-N0104", "cannot load other packages"),
            ("other/pkgs", "SES-K0103", "undeclared dependency"),
        ] {
            let compiled = compile(specifier, &declared);
            let problem = &compiled["problems"][0];
            assert_eq!(problem["code"], code, "{compiled}");
            let message = problem["message"].as_str().unwrap();
            assert!(message.contains(reason), "{message}");
        }
        let nul = json!({
            "schema": 1,
            "manifest": manifest,
            "files": [
                { "path": "main.ssrg", "source": "pub effect fn main = println \"a\"\n" },
                { "path": "a\u{0}.ssrg", "source": "" }
            ]
        });
        let nul: Value = serde_json::from_str(&compile_project(&nul.to_string())).unwrap();
        assert_eq!(nul["problems"][0]["code"], "SES-K0001", "{nul}");
        let broken = compile("./lib", "[package\n");
        assert_eq!(broken["problems"][0]["code"], "SES-K0101", "{broken}");
    }

    #[test]
    fn reports_missing_modules_cycles_duplicates_and_file_diagnostics() {
        let missing = request(
            json!([{ "path": "main.ssrg", "source": "import { value } from \"./missing\"\n" }]),
            "main.ssrg",
        );
        let missing: Value = serde_json::from_str(&compile_project(&missing)).unwrap();
        assert_eq!(missing["status"], "failure");
        assert_eq!(missing["problems"][0]["code"], "SES-N0104");
        assert_eq!(missing["problems"][0]["path"], "main.ssrg");
        assert!(missing["problems"][0]["primary"]["end"].as_u64().unwrap() > 0);

        let cycle = request(
            json!([
                { "path": "a.ssrg", "source": "import { b } from \"./b\"\npub let a: Int = b\n" },
                { "path": "b.ssrg", "source": "import { a } from \"./a\"\npub let b: Int = a\n" }
            ]),
            "a.ssrg",
        );
        let cycle: Value = serde_json::from_str(&analyze_project(&cycle)).unwrap();
        assert_eq!(cycle["problems"][0]["code"], "SES-N0103");
        assert_eq!(cycle["problems"][0]["path"], "b.ssrg");
        assert_eq!(
            cycle["problems"][0]["primary"],
            json!({ "start": 18, "end": 23 })
        );
        assert_eq!(
            cycle["problems"][0]["message"],
            "this import closes the cycle `a` -> `b` -> `a`"
        );

        let duplicate = request(
            json!([
                { "path": "main.ssrg", "source": "pub let first: Int = 1\n" },
                { "path": "main.ssrg", "source": "pub let second: Int = 2\n" }
            ]),
            "main.ssrg",
        );
        let duplicate: Value = serde_json::from_str(&compile_project(&duplicate)).unwrap();
        assert_eq!(duplicate["problems"][0]["code"], "SES-K0001");

        let invalid = request(
            json!([{ "path": "main.ssrg", "source": "pub let broken: Int =\n" }]),
            "main.ssrg",
        );
        let invalid: Value = serde_json::from_str(&analyze_project(&invalid)).unwrap();
        assert_eq!(invalid["status"], "failure");
        assert_eq!(invalid["diagnostics"][0]["path"], "main.ssrg");
        assert!(
            invalid["diagnostics"][0]["diagnostics"]["diagnostics"][0]["primary"]["end"]
                .as_u64()
                .is_some()
        );
    }

    #[test]
    fn rejects_noncanonical_and_empty_browser_source_module_paths() {
        let decomposed = request(
            json!([{ "path": "cafe\u{301}.ssrg", "source": "pub let answer: Int = 42\n" }]),
            "cafe\u{301}.ssrg",
        );
        let decomposed: Value = serde_json::from_str(&compile_project(&decomposed)).unwrap();
        assert_eq!(decomposed["status"], "failure");
        assert_eq!(decomposed["problems"][0]["code"], "SES-K0001");
        assert_eq!(decomposed["problems"][0]["path"], "cafe\u{301}.ssrg");
        assert_eq!(
            decomposed["problems"][0]["message"],
            "source path must be normalized as `café.ssrg`"
        );

        let empty_module = request(
            json!([{ "path": ".ssrg", "source": "pub let answer: Int = 42\n" }]),
            ".ssrg",
        );
        let empty_module: Value = serde_json::from_str(&compile_project(&empty_module)).unwrap();
        assert_eq!(empty_module["status"], "failure");
        assert_eq!(empty_module["problems"][0]["code"], "SES-K0001");
        assert_eq!(
            empty_module["problems"][0]["message"],
            "invalid source path `.ssrg`: module path must not be empty"
        );
    }

    #[test]
    fn preserves_single_file_semantic_diagnostics_between_analysis_and_compile() {
        let request = request(
            json!([{
                "path": "main.ssrg",
                "source": "pub fn wrong unit: Unit -> Int = \"wrong\"\n"
            }]),
            "main.ssrg",
        );

        let analyzed: Value = serde_json::from_str(&analyze_project(&request)).unwrap();
        assert_eq!(analyzed["status"], "success");
        let analysis_diagnostics = analyzed["documents"][0]["document"]["diagnostics"].clone();
        assert_eq!(analysis_diagnostics["diagnostics"][0]["code"], "SES-T0101");

        let compiled: Value = serde_json::from_str(&compile_project(&request)).unwrap();
        assert_eq!(compiled["status"], "failure");
        assert_eq!(compiled["diagnostics"][0]["path"], "main.ssrg");
        assert_eq!(
            compiled["diagnostics"][0]["diagnostics"],
            analysis_diagnostics
        );
        assert_eq!(compiled["problems"], json!([]));
    }

    #[test]
    fn preserves_explicit_failure_contract_diagnostics_between_analysis_and_compile() {
        let request = request(
            json!([{
                "path": "main.ssrg",
                "source": "pub effect fn main -> Unit\nwith Stdin, Console\nfails String =\n  do { readLine (); println \"done\" }\n"
            }]),
            "main.ssrg",
        );

        let analyzed: Value = serde_json::from_str(&analyze_project(&request)).unwrap();
        assert_eq!(analyzed["status"], "success");
        let analysis_diagnostics = analyzed["documents"][0]["document"]["diagnostics"].clone();
        let diagnostic = &analysis_diagnostics["diagnostics"][0];
        assert_eq!(diagnostic["messageKey"], "effect.explicit-failure-mismatch");
        assert_eq!(diagnostic["primary"], json!({ "start": 53, "end": 59 }));
        assert_eq!(diagnostic["related"].as_array().unwrap().len(), 3);
        assert_eq!(diagnostic["typeDifference"]["expectedType"], "String");
        assert_eq!(diagnostic["typeDifference"]["actualType"], "StdinError");

        let compiled: Value = serde_json::from_str(&compile_project(&request)).unwrap();
        assert_eq!(compiled["status"], "failure");
        assert_eq!(compiled["diagnostics"][0]["path"], "main.ssrg");
        assert_eq!(
            compiled["diagnostics"][0]["diagnostics"],
            analysis_diagnostics
        );
        assert_eq!(compiled["problems"], json!([]));
    }

    #[test]
    fn preserves_dependency_semantic_diagnostics_between_analysis_and_compile() {
        let request = request(
            json!([
                {
                    "path": "domain.ssrg",
                    "source": "pub fn wrong unit: Unit -> Int = \"wrong\"\n"
                },
                {
                    "path": "main.ssrg",
                    "source": "import { wrong } from \"./domain\"\n\npub let value: Int = wrong ()\n"
                }
            ]),
            "main.ssrg",
        );

        let analyzed: Value = serde_json::from_str(&analyze_project(&request)).unwrap();
        assert_eq!(analyzed["status"], "success");
        let domain = analyzed["documents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|document| document["path"] == "domain.ssrg")
            .unwrap();
        let analysis_diagnostics = domain["document"]["diagnostics"].clone();
        assert_eq!(analysis_diagnostics["diagnostics"][0]["code"], "SES-T0101");

        let compiled: Value = serde_json::from_str(&compile_project(&request)).unwrap();
        assert_eq!(compiled["status"], "failure");
        assert_eq!(compiled["diagnostics"][0]["path"], "domain.ssrg");
        assert_eq!(
            compiled["diagnostics"][0]["diagnostics"],
            analysis_diagnostics
        );
        assert_eq!(compiled["problems"], json!([]));
    }

    #[test]
    fn generated_modules_are_shared_by_compile_and_analysis() {
        let mut input: Value = serde_json::from_str(&request(json!([
            {"path": "main.ssrg", "source": "import * as api from \"gen/sdk/api\"\npub let answer: Int = api.value\n\npub effect fn main -> Unit\nwith Console\nfails ConsoleError = println \"generated\"\n"}
        ]), "main.ssrg")).unwrap();
        input["generatedFiles"] = json!([
            {"module":"sdk/api", "path":"custom/generated/sdk/api.ssrg", "source":"import { value as inner } from \"./value\"\npub let value: Int = inner\n"},
            {"module":"sdk/value", "path":"custom/generated/sdk/value.ssrg", "source":"pub let value: Int = 42\n"}
        ]);
        let input = input.to_string();
        let analyzed: Value = serde_json::from_str(&analyze_project(&input)).unwrap();
        let compiled: Value = serde_json::from_str(&compile_project(&input)).unwrap();
        assert_eq!(compiled["status"], "success", "{compiled}");
        assert_eq!(analyzed["status"], "success", "{analyzed}");
        let main = compiled["modules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|module| module["path"] == "main.ssrg")
            .unwrap();
        assert!(main["generated"]["typescript"]
            .as_str()
            .unwrap()
            .contains("./custom/generated/sdk/api.js"));
        let api = compiled["modules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|module| module["path"] == "custom/generated/sdk/api.ssrg")
            .unwrap();
        assert!(api["generated"]["typescript"]
            .as_str()
            .unwrap()
            .contains("./value.js"));
        for path in [
            "main.ssrg",
            "custom/generated/sdk/api.ssrg",
            "custom/generated/sdk/value.ssrg",
        ] {
            assert!(analyzed["documents"]
                .as_array()
                .unwrap()
                .iter()
                .any(|document| document["path"] == path));
            assert!(compiled["modules"]
                .as_array()
                .unwrap()
                .iter()
                .any(|module| module["path"] == path));
        }
    }

    #[test]
    fn generated_collisions_and_diagnostics_agree_across_surfaces() {
        let mut input: Value = serde_json::from_str(&request(json!([
            {"path":"main.ssrg", "source":"import * as api from \"gen/api\"\npub let answer: Int = api.value\n"}
        ]), "main.ssrg")).unwrap();
        input["generatedFiles"] = json!([{"module":"api","path":"custom/api.ssrg","source":"pub let value: Int = \"wrong\"\n"}]);
        let compiled: Value = serde_json::from_str(&compile_project(&input.to_string())).unwrap();
        let analyzed: Value = serde_json::from_str(&analyze_project(&input.to_string())).unwrap();
        assert_eq!(compiled["status"], "failure");
        assert_eq!(compiled["diagnostics"][0]["path"], "custom/api.ssrg");
        let document = analyzed["documents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|doc| doc["path"] == "custom/api.ssrg")
            .unwrap();
        assert_eq!(
            compiled["diagnostics"][0]["diagnostics"],
            document["document"]["diagnostics"]
        );
        input["generatedFiles"][0]["module"] = json!("main");
        let compiled: Value = serde_json::from_str(&compile_project(&input.to_string())).unwrap();
        let analyzed: Value = serde_json::from_str(&analyze_project(&input.to_string())).unwrap();
        assert_eq!(compiled["problems"], analyzed["problems"]);
        assert_eq!(compiled["problems"][0]["path"], "custom/api.ssrg");
        assert_eq!(compiled["problems"][0]["code"], "SES-K0001");
    }

    #[test]
    fn recovering_editor_documents_preserve_every_strict_compile_diagnostic() {
        let request = request(
            json!([
                {
                    "path": "z-semantic.ssrg",
                    "source": "pub fn wrong unit: Unit -> Int = \"wrong\"\n"
                },
                {
                    "path": "a-parse.ssrg",
                    "source": "pub let broken: Int =\n"
                }
            ]),
            "z-semantic.ssrg",
        );

        let strict: Value = serde_json::from_str(&analyze_project(&request)).unwrap();
        let mut editor_request: Value = serde_json::from_str(&request).unwrap();
        editor_request["editorRecovery"] = json!(true);
        let analyzed: Value =
            serde_json::from_str(&analyze_project(&editor_request.to_string())).unwrap();
        let compiled: Value = serde_json::from_str(&compile_project(&request)).unwrap();
        assert_eq!(analyzed["status"], "success");
        assert_eq!(compiled["status"], "failure");
        assert_eq!(strict["status"], "failure");
        assert_eq!(strict["diagnostics"], compiled["diagnostics"]);
        let editor_compile: Value =
            serde_json::from_str(&compile_project(&editor_request.to_string())).unwrap();
        assert_eq!(editor_compile["status"], "failure");
        assert_eq!(editor_compile["diagnostics"], compiled["diagnostics"]);
        let editor_diagnostics = analyzed["documents"].as_array().unwrap().iter()
            .filter(|document| !document["document"]["diagnostics"]["diagnostics"].as_array().unwrap().is_empty())
            .map(|document| json!({"path": document["path"], "diagnostics": document["document"]["diagnostics"]}))
            .collect::<Vec<_>>();
        assert_eq!(compiled["diagnostics"], json!(editor_diagnostics));
        assert_eq!(
            compiled["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .map(|diagnostics| diagnostics["path"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["a-parse.ssrg", "z-semantic.ssrg"]
        );
        assert!(compiled["diagnostics"][0]["diagnostics"]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| diagnostic["messageKey"]
                .as_str()
                .unwrap()
                .starts_with("parser.")));
        assert_eq!(
            compiled["diagnostics"][1]["diagnostics"]["diagnostics"][0]["code"],
            "SES-T0101"
        );
        assert_eq!(compiled["problems"], json!([]));
    }

    #[test]
    fn keeps_multiple_semantic_diagnostics_identical_between_analysis_and_compile() {
        let request = request(
            json!([
                {
                    "path": "z-last.ssrg",
                    "source": "pub fn wrong unit: Unit -> Int = \"last\"\n"
                },
                {
                    "path": "a-first.ssrg",
                    "source": "pub fn wrong unit: Unit -> Bool = 1\n"
                }
            ]),
            "a-first.ssrg",
        );

        let analyzed: Value = serde_json::from_str(&analyze_project(&request)).unwrap();
        assert_eq!(analyzed["status"], "success");
        let analysis_diagnostics = analyzed["documents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|document| {
                json!({
                    "path": document["path"].clone(),
                    "diagnostics": document["document"]["diagnostics"].clone()
                })
            })
            .collect::<Vec<_>>();

        let compiled: Value = serde_json::from_str(&compile_project(&request)).unwrap();
        assert_eq!(compiled["status"], "failure");
        assert_eq!(compiled["diagnostics"], json!(analysis_diagnostics));
        assert_eq!(compiled["problems"], json!([]));
    }

    #[test]
    fn reports_compile_only_failures_without_debug_formatting() {
        let paths = BTreeMap::from([("playground/main".to_owned(), "main.ssrg".to_owned())]);
        let failure = driver_failure(
            ProjectCompileError::Compile {
                module: "playground/main".to_owned(),
                error: LinkedCompileError::TypeScriptPlan(
                    TypeScriptLoweringError::MissingOutputSpecifier {
                        module: "playground/domain".to_owned(),
                        source_specifier: "./domain".to_owned(),
                    },
                ),
            },
            &paths,
        );
        assert!(failure.diagnostics.is_empty());
        let problem = &failure.problems[0];

        assert_eq!(problem.code, "SES-K0001");
        assert_eq!(problem.path.as_deref(), Some("main.ssrg"));
        assert_eq!(
            problem.message,
            "TypeScript output for module `playground/domain` has no mapping for source import `./domain`"
        );
    }

    #[test]
    fn formats_one_file_through_the_workspace_request_shape() {
        let request = request(
            json!([{ "path": "main.ssrg", "source": "pub let value: Int = 1   \r\n" }]),
            "main.ssrg",
        );
        let formatted: Value =
            serde_json::from_str(&format_project_file(&request, "main.ssrg")).unwrap();

        assert_eq!(formatted["status"], "success");
        assert_eq!(formatted["path"], "main.ssrg");
        assert_eq!(formatted["source"], "pub let value: Int = 1\n");
        assert_eq!(formatted["changed"], true);
    }

    #[test]
    fn formats_one_workspace_file_with_an_explicit_line_width() {
        let request = request(
            json!([{
                "path": "main.ssrg",
                "source": "let labels = [\"formatter\", \"playground\", \"curriculum\", \"diagnostics\"]\n"
            }]),
            "main.ssrg",
        );
        let default: Value =
            serde_json::from_str(&format_project_file(&request, "main.ssrg")).unwrap();
        let narrow: Value =
            serde_json::from_str(&format_project_file_with_options(&request, "main.ssrg", 48))
                .unwrap();

        assert_eq!(narrow["status"], "success");
        assert_ne!(narrow["source"], default["source"]);
        assert!(narrow["source"].as_str().unwrap().contains("[\n"));
    }
}
