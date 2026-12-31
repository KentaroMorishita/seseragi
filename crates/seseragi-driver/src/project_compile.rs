use crate::{
    compile::compile_analyzed_module_with_output_paths, generated_output_paths,
    provider_plan::plan_project_providers, CompiledModule, LinkedCompileError,
    ProjectProviderConfiguration, ProjectProviderDiagnostic, ProviderResolution,
};
use seseragi_project::{
    link_module_recovering, standard_module_target, LinkError, LinkTargetError, ModuleGraph,
    ModuleGraphError, ModuleLinkTarget,
};
use seseragi_semantics::{
    analysis_document_with_source, analyze_linked_module, analyze_linked_module_recovering,
    AnalysisDocument, AnalyzedModule, TypedModuleInterface,
};
use seseragi_syntax::{
    parse_diagnostics, parse_unlinked_module_interface, parse_unlinked_module_interface_recovering,
    DiagnosticArtifact, DiagnosticSeverity, ModuleHeader, ModuleInterface, UnlinkedModuleInterface,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

mod outputs;
mod reuse;
mod validation;

pub use reuse::{analyze_project_reusing, AnalysisCache};
use reuse::{CachedModule, Offer};

#[cfg(test)]
mod initialization_tests;
#[cfg(test)]
mod package_scope_tests;
#[cfg(test)]
mod provider_resolution_tests;
#[cfg(test)]
mod reuse_tests;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectModuleInput {
    pub source_name: String,
    pub runtime_source_path: String,
    pub module_id: String,
    pub source: String,
    pub output_path: String,
    pub package_scope: Option<String>,
    pub profile: seseragi_project::BuildProfile,
}

impl ProjectModuleInput {
    pub fn new(
        source_name: impl Into<String>,
        module_id: impl Into<String>,
        source: impl Into<String>,
        output_path: impl Into<String>,
    ) -> Self {
        let source_name = source_name.into();
        Self {
            runtime_source_path: seseragi_project::runtime_source_path(&source_name),
            source_name,
            module_id: module_id.into(),
            source: source.into(),
            output_path: output_path.into(),
            package_scope: None,
            profile: seseragi_project::BuildProfile::Development,
        }
    }

    pub fn with_profile(mut self, profile: seseragi_project::BuildProfile) -> Self {
        self.profile = profile;
        self
    }

    pub fn with_runtime_source_path(mut self, path: impl Into<String>) -> Self {
        self.runtime_source_path = seseragi_project::runtime_source_path(&path.into());
        self
    }

    /// Assigns an opaque project-owned package scope for visibility linking.
    /// Modules in different scopes expose only their public interface.
    pub fn with_package_scope(mut self, package_scope: impl Into<String>) -> Self {
        self.package_scope = Some(package_scope.into());
        self
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompiledProject {
    pub order: Vec<String>,
    pub modules: BTreeMap<String, CompiledModule>,
    pub provider_resolution: Option<ProviderResolution>,
}

/// Dependency-ordered, checked input shared by targets, before any TypeScript
/// output planning, lowering, runtime staging, or emission.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoreProject {
    /// Checking order, distinct from source-import runtime initialization order.
    pub order: Vec<String>,
    pub modules: BTreeMap<String, crate::CoreCompilation>,
}

pub fn compile_core_project(
    graph: ModuleGraph<String>,
    input_iter: impl IntoIterator<Item = ProjectModuleInput>,
) -> Result<CoreProject, ProjectCompileError> {
    let order = graph
        .topological_order()
        .map_err(ProjectCompileError::Graph)?;
    let inputs = validation::index_project_inputs(&order, input_iter)?;
    let frontend = analyze_project_frontend(&graph, &order, &inputs, FrontendRecovery::None, None)?;
    if !frontend.diagnostics.is_empty() {
        return Err(ProjectCompileError::Diagnostics {
            modules: frontend.diagnostics,
        });
    }
    Ok(CoreProject {
        order,
        modules: frontend
            .analyzed
            .into_iter()
            .map(|(module, analyzed)| {
                crate::lower_analyzed_module(analyzed)
                    .map(|compiled| (module.clone(), compiled))
                    .map_err(|diagnostics| ProjectCompileError::Diagnostics {
                        modules: vec![ProjectModuleDiagnostics {
                            module,
                            diagnostics,
                        }],
                    })
            })
            .collect::<Result<_, _>>()?,
    })
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AnalyzedProject {
    pub order: Vec<String>,
    pub documents: BTreeMap<String, AnalysisDocument>,
    pub provider_resolution: Option<ProviderResolution>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectModuleDiagnostics {
    pub module: String,
    pub diagnostics: DiagnosticArtifact,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProjectCompileError {
    MixedProfiles {
        module: String,
    },
    Graph(ModuleGraphError<String>),
    DuplicateInput {
        module: String,
    },
    UnexpectedInput {
        module: String,
    },
    MissingInput {
        module: String,
    },
    DuplicateOutputPath {
        path: String,
        first_module: String,
        second_module: String,
    },
    GraphImportMismatch {
        module: String,
        graph_specifiers: Vec<String>,
        source_specifiers: Vec<String>,
    },
    Diagnostics {
        modules: Vec<ProjectModuleDiagnostics>,
    },
    LinkTarget {
        module: String,
        error: LinkTargetError,
    },
    OutputPlan {
        module: String,
        error: crate::TypeScriptOutputPlanError,
    },
    Compile {
        module: String,
        error: LinkedCompileError,
    },
    Provider {
        diagnostic: ProjectProviderDiagnostic,
    },
}

impl std::fmt::Display for ProjectCompileError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MixedProfiles { module } => write!(
                formatter,
                "module `{module}` was given another build profile than the other modules"
            ),
            Self::Graph(error) => match error {
                ModuleGraphError::DuplicateModule { module } => {
                    write!(formatter, "module `{module}` is in the package twice")
                }
                ModuleGraphError::DuplicateSpecifier { module, specifier } => {
                    write!(formatter, "module `{module}` lists `{specifier}` twice")
                }
                ModuleGraphError::MissingModule { module, dependency } => write!(
                    formatter,
                    "module `{module}` imports `{dependency}`, which is not loaded"
                ),
                ModuleGraphError::Cycle { modules } => {
                    write!(
                        formatter,
                        "modules import each other: {}",
                        modules.join(" -> ")
                    )
                }
            },
            Self::DuplicateInput { module } => {
                write!(formatter, "module `{module}` was given twice")
            }
            Self::UnexpectedInput { module } => {
                write!(formatter, "module `{module}` is not part of the package")
            }
            Self::MissingInput { module } => {
                write!(formatter, "the source of module `{module}` is missing")
            }
            Self::DuplicateOutputPath {
                path,
                first_module,
                second_module,
            } => write!(
                formatter,
                "modules `{first_module}` and `{second_module}` have the same output path {path}"
            ),
            Self::GraphImportMismatch { module, .. } => write!(
                formatter,
                "the imports of module `{module}` changed while the package was loading"
            ),
            Self::Diagnostics { modules } => {
                let modules = modules
                    .iter()
                    .map(|entry| format!("`{}`", entry.module))
                    .collect::<Vec<_>>();
                write!(formatter, "errors in {}", modules.join(", "))
            }
            Self::LinkTarget { module, .. } => write!(
                formatter,
                "internal compiler error: the exports of module `{module}` are inconsistent"
            ),
            Self::OutputPlan { module, .. } => write!(
                formatter,
                "internal compiler error: module `{module}` has no valid output path"
            ),
            Self::Compile { module, error } => match error {
                LinkedCompileError::Diagnostics(_) => write!(formatter, "errors in `{module}`"),
                LinkedCompileError::TypeScriptPlan(_) => write!(
                    formatter,
                    "internal compiler error: module `{module}` cannot be written as TypeScript"
                ),
            },
            Self::Provider { diagnostic } => write!(
                formatter,
                "{} {}: {}",
                diagnostic.code, diagnostic.label, diagnostic.message
            ),
        }
    }
}

/// Compiles a closed project graph in dependency order.
///
/// The caller owns filesystem discovery and supplies one source plus one
/// generated output path per graph node. Source import specifiers are matched
/// only against the graph's labeled edges; no path or module identity is
/// inferred inside the compiler pipeline.
pub fn compile_project(
    graph: ModuleGraph<String>,
    input_iter: impl IntoIterator<Item = ProjectModuleInput>,
) -> Result<CompiledProject, ProjectCompileError> {
    compile_project_inner(graph, input_iter, None)
}

pub fn compile_project_with_providers(
    graph: ModuleGraph<String>,
    input_iter: impl IntoIterator<Item = ProjectModuleInput>,
    configuration: ProjectProviderConfiguration,
) -> Result<CompiledProject, ProjectCompileError> {
    compile_project_inner(graph, input_iter, Some(configuration))
}

fn compile_project_inner(
    graph: ModuleGraph<String>,
    input_iter: impl IntoIterator<Item = ProjectModuleInput>,
    configuration: Option<ProjectProviderConfiguration>,
) -> Result<CompiledProject, ProjectCompileError> {
    let order = graph
        .topological_order()
        .map_err(ProjectCompileError::Graph)?;
    let inputs = validation::index_project_inputs(&order, input_iter)?;
    let mut frontend =
        analyze_project_frontend(&graph, &order, &inputs, FrontendRecovery::None, None)?;
    let project_newtypes = frontend
        .analyzed
        .values()
        .flat_map(|analyzed| analyzed.typed_hir.declarations.iter())
        .filter_map(|decl| match decl {
            seseragi_semantics::TypedDecl::Adt {
                newtype: true,
                variants,
                ..
            } => Some(variants),
            _ => None,
        })
        .flatten()
        .map(|variant| variant.symbol.clone())
        .collect::<BTreeSet<_>>();

    if !frontend.diagnostics.is_empty() {
        return Err(ProjectCompileError::Diagnostics {
            modules: frontend.diagnostics,
        });
    }
    let provider_resolution = configuration
        .as_ref()
        .map(|configuration| plan_project_providers(&frontend.analyzed, &inputs, configuration))
        .transpose()
        .map_err(|diagnostic| ProjectCompileError::Provider { diagnostic })?;

    let source_modules = crate::generated_metadata::source_modules(
        inputs
            .values()
            .map(|input| (input.source_name.as_str(), input.module_id.as_str())),
    );
    let mut compiled: BTreeMap<String, CompiledModule> = BTreeMap::new();
    let mut initialization_requirements = BTreeMap::new();
    let mut scalar_globals = seseragi_lowering::CoreScalarGlobals::default();
    for module in &order {
        let input = inputs.get(module).expect("graph input was validated");
        // Inferred public contracts can carry a nominal type from a transitive
        // source provider without inventing a direct Seseragi import edge.
        // Every reachable provider compiled earlier in the closed graph is
        // therefore available under its project-owned output path. Unrelated
        // predecessor modules do not become implicit import edges.
        let provider_outputs =
            outputs::reachable_compiled_module_outputs(module, &graph, &inputs, &compiled);
        let output_plan = crate::plan_typescript_outputs(&input.output_path, provider_outputs)
            .map_err(|error| ProjectCompileError::OutputPlan {
                module: module.clone(),
                error,
            })?
            .with_initialization_requirements(initialization_requirements.clone())
            .with_scalar_globals(scalar_globals.clone());
        let output_paths = generated_output_paths(&input.output_path).map_err(|error| {
            ProjectCompileError::OutputPlan {
                module: module.clone(),
                error,
            }
        })?;
        let analyzed = frontend
            .analyzed
            .remove(module)
            .expect("error-free frontend analyzed every module");
        let mut compiled_module = compile_analyzed_module_with_output_paths(
            analyzed,
            &input.runtime_source_path,
            &input.source,
            &output_plan,
            output_paths,
            input.profile,
            &project_newtypes,
        )
        .map_err(|error| ProjectCompileError::Compile {
            module: module.clone(),
            error,
        })?;
        crate::generated_metadata::retain_deprecations(
            &compiled_module.typed_interface,
            &mut compiled_module.generated,
            &source_modules,
        );
        initialization_requirements.insert(
            module.clone(),
            seseragi_lowering::core_module_requires_initialization(
                &compiled_module.core_ir,
                &initialization_requirements,
            ),
        );
        scalar_globals = scalar_globals.with_module(&compiled_module.core_ir);
        compiled.insert(module.clone(), compiled_module);
    }

    Ok(CompiledProject {
        order,
        modules: compiled,
        provider_resolution,
    })
}

/// Analyzes a closed project graph in dependency order without lowering or
/// code generation.
///
/// Like [`compile_project`], the caller owns source discovery and graph
/// identity. Public interfaces from already-analyzed dependencies are linked
/// before each document is resolved and typed, so imported symbols and types
/// are available to browser and editor queries.
pub fn analyze_project(
    graph: ModuleGraph<String>,
    input_iter: impl IntoIterator<Item = ProjectModuleInput>,
) -> Result<AnalyzedProject, ProjectCompileError> {
    analyze_project_inner(graph, input_iter, None, FrontendRecovery::Semantic)
}

pub fn analyze_project_with_providers(
    graph: ModuleGraph<String>,
    input_iter: impl IntoIterator<Item = ProjectModuleInput>,
    configuration: ProjectProviderConfiguration,
) -> Result<AnalyzedProject, ProjectCompileError> {
    analyze_project_inner(
        graph,
        input_iter,
        Some(configuration),
        FrontendRecovery::Semantic,
    )
}

/// Build editor query snapshots through syntax and semantic recovery. This
/// retains diagnostics and invalid holes; it never lowers or generates code.
pub fn analyze_project_recovering(
    graph: ModuleGraph<String>,
    input_iter: impl IntoIterator<Item = ProjectModuleInput>,
) -> Result<AnalyzedProject, ProjectCompileError> {
    analyze_project_inner(graph, input_iter, None, FrontendRecovery::SyntaxAndSemantic)
}

pub fn analyze_project_recovering_with_providers(
    graph: ModuleGraph<String>,
    input_iter: impl IntoIterator<Item = ProjectModuleInput>,
    configuration: ProjectProviderConfiguration,
) -> Result<AnalyzedProject, ProjectCompileError> {
    analyze_project_inner(
        graph,
        input_iter,
        Some(configuration),
        FrontendRecovery::SyntaxAndSemantic,
    )
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum FrontendRecovery {
    None,
    Semantic,
    SyntaxAndSemantic,
}

fn analyze_project_inner(
    graph: ModuleGraph<String>,
    input_iter: impl IntoIterator<Item = ProjectModuleInput>,
    configuration: Option<ProjectProviderConfiguration>,
    recovery: FrontendRecovery,
) -> Result<AnalyzedProject, ProjectCompileError> {
    let order = graph
        .topological_order()
        .map_err(ProjectCompileError::Graph)?;
    let inputs = validation::index_project_inputs(&order, input_iter)?;
    let frontend = analyze_project_frontend(&graph, &order, &inputs, recovery, None)?;
    if frontend.has_link_errors
        || (frontend.has_parse_errors && recovery != FrontendRecovery::SyntaxAndSemantic)
    {
        return Err(ProjectCompileError::Diagnostics {
            modules: frontend.diagnostics,
        });
    }
    let provider_resolution = if frontend.diagnostics.is_empty() {
        configuration
            .as_ref()
            .map(|configuration| plan_project_providers(&frontend.analyzed, &inputs, configuration))
            .transpose()
            .map_err(|diagnostic| ProjectCompileError::Provider { diagnostic })?
    } else {
        None
    };

    let documents = frontend
        .analyzed
        .into_iter()
        .map(|(module, analyzed)| {
            let document = analysis_document_with_source(
                analyzed.diagnostics,
                analyzed.resolved,
                &analyzed.typed_hir,
                analyzed.nominal_bindings,
                Some(&inputs[&module].source),
            );
            (module, document)
        })
        .collect();
    Ok(AnalyzedProject {
        order,
        documents,
        provider_resolution,
    })
}

struct ProjectFrontend {
    // With a cache, the modules in `reused` are not in `analyzed`.
    reused: BTreeMap<String, Arc<CachedModule>>,
    headers: BTreeMap<String, ModuleHeader>,
    incomplete: BTreeSet<String>,
    analyzed: BTreeMap<String, AnalyzedModule>,
    diagnostics: Vec<ProjectModuleDiagnostics>,
    has_parse_errors: bool,
    /// A module whose imports do not link has no analysis, except for an editor.
    has_link_errors: bool,
}

fn parse_checked_interface(
    input: &ProjectModuleInput,
    graph: &ModuleGraph<String>,
    recovery: FrontendRecovery,
) -> Result<UnlinkedModuleInterface, ProjectCompileError> {
    let parse = if recovery == FrontendRecovery::SyntaxAndSemantic {
        parse_unlinked_module_interface_recovering
    } else {
        parse_unlinked_module_interface
    };
    let unlinked = parse(
        input.source_name.clone(),
        input.module_id.clone(),
        &input.source,
    );
    validation::ensure_graph_imports_match(
        &input.module_id,
        graph
            .dependencies_for(&input.module_id)
            .expect("graph order contains only registered modules"),
        &unlinked,
        // An editor's graph has no edge for an import without a source.
        recovery == FrontendRecovery::SyntaxAndSemantic,
    )?;
    Ok(unlinked)
}

fn module_header(input: &ProjectModuleInput) -> ModuleHeader {
    parse_unlinked_module_interface(
        input.source_name.clone(),
        input.module_id.clone(),
        &input.source,
    )
    .header
}

fn typed_interface<'a>(
    analyzed: &'a BTreeMap<String, AnalyzedModule>,
    reused: &'a BTreeMap<String, Arc<CachedModule>>,
    module: &str,
) -> Option<&'a TypedModuleInterface> {
    analyzed
        .get(module)
        .map(|module| &module.typed_interface)
        .or_else(|| reused.get(module).map(|module| &module.offer.interface))
}

fn analyze_project_frontend(
    graph: &ModuleGraph<String>,
    order: &[String],
    inputs: &BTreeMap<String, ProjectModuleInput>,
    recovery: FrontendRecovery,
    cache: Option<&AnalysisCache>,
) -> Result<ProjectFrontend, ProjectCompileError> {
    let mut parsed = BTreeMap::new();
    let mut diagnostics_by_module = BTreeMap::new();
    let mut has_parse_errors = false;
    let mut has_link_errors = false;

    for module in order {
        let input = inputs.get(module).expect("graph input was validated");
        if cache.is_some_and(|cache| cache.candidate(input, graph).is_some()) {
            // Parsed below, unless its last analysis is still right.
            continue;
        }
        let diagnostics = parse_diagnostics(input.source_name.clone(), &input.source);
        if has_errors(&diagnostics) {
            has_parse_errors = true;
            if recovery != FrontendRecovery::SyntaxAndSemantic {
                diagnostics_by_module.insert(module.clone(), diagnostics);
                continue;
            }
        }
        let unlinked = parse_checked_interface(input, graph, recovery)?;
        parsed.insert(module.clone(), (diagnostics, unlinked));
    }

    let mut analyzed: BTreeMap<String, AnalyzedModule> = BTreeMap::new();
    let mut reused: BTreeMap<String, Arc<CachedModule>> = BTreeMap::new();
    // The modules that offer the same to their users as in the last analysis.
    let mut unchanged = BTreeSet::new();
    let mut headers: BTreeMap<String, ModuleHeader> = BTreeMap::new();
    // The interface of each analyzed module that a later one can reach.
    let mut link_interfaces: BTreeMap<String, ModuleInterface> = BTreeMap::new();
    // The modules with an import that does not link, and those that import them.
    let mut incomplete = BTreeSet::new();
    for module in order {
        let input = inputs.get(module).expect("graph input was validated");
        if let Some(cached) = cache.and_then(|cache| cache.reusable(input, graph, &unchanged)) {
            if has_errors(&cached.document.diagnostics) {
                diagnostics_by_module.insert(module.clone(), cached.document.diagnostics.clone());
            }
            if cached.offer.incomplete {
                incomplete.insert(module.clone());
            }
            headers.insert(module.clone(), cached.offer.header.clone());
            unchanged.insert(module.clone());
            reused.insert(module.clone(), Arc::clone(cached));
            continue;
        }
        let (mut diagnostics, unlinked) = match parsed.remove(module) {
            Some(parsed) => parsed,
            None if cache.is_some_and(|cache| cache.candidate(input, graph).is_some()) => (
                parse_diagnostics(input.source_name.clone(), &input.source),
                parse_checked_interface(input, graph, recovery)?,
            ),
            None => continue,
        };
        let dependencies = graph
            .dependencies_for(module)
            .expect("graph order contains only registered modules");
        if dependencies.iter().any(|(_, dependency)| {
            !analyzed.contains_key(dependency) && !reused.contains_key(dependency)
        }) {
            continue;
        }

        let reachable = outputs::reachable_modules(module, graph);
        for provider in &reachable {
            if link_interfaces.contains_key(provider) {
                continue;
            }
            if let Some(interface) = typed_interface(&analyzed, &reused, provider) {
                link_interfaces.insert(provider.clone(), interface.clone().into_link_interface());
            }
        }

        let mut targets = unlinked
            .imports
            .iter()
            .filter_map(|import| {
                standard_module_target(&import.specifier)
                    .map(|target| (import.specifier.clone(), target))
            })
            .collect::<BTreeMap<_, _>>();
        for (specifier, dependency) in dependencies {
            let dependency_input = inputs.get(&dependency).expect("graph input was validated");
            let dependency_interface = link_interfaces
                .get(&dependency)
                .expect("invalid dependencies were filtered before linking")
                .clone();
            let same_package = match (&input.package_scope, &dependency_input.package_scope) {
                (None, None) => true,
                (Some(importer), Some(dependency)) => importer == dependency,
                _ => false,
            };
            let target = if same_package {
                ModuleLinkTarget::same_package(headers[&dependency].clone(), dependency_interface)
                    .map_err(|error| ProjectCompileError::LinkTarget {
                    module: module.clone(),
                    error,
                })?
            } else {
                ModuleLinkTarget::external(dependency_interface)
            };
            targets.insert(specifier, target);
        }
        let type_providers = reachable
            .iter()
            .filter_map(|provider| link_interfaces.get(provider))
            .collect::<Vec<_>>();
        let incomplete_dependencies = graph
            .dependencies_for(module)
            .expect("graph order contains only registered modules")
            .into_iter()
            .filter(|(_, dependency)| incomplete.contains(dependency))
            .map(|(specifier, _)| specifier)
            .collect::<BTreeSet<_>>();
        let (linked, mut errors) = link_module_recovering(unlinked, &targets, &type_providers);
        // The module that lacks the export already reports why.
        errors.retain(|error| match error {
            LinkError::MissingExport { specifier, .. } => {
                !incomplete_dependencies.contains(specifier)
            }
            _ => true,
        });
        let is_incomplete = !errors.is_empty() || !incomplete_dependencies.is_empty();
        if !errors.is_empty() {
            crate::dependencies::append_link_diagnostics(errors, &input.source, &mut diagnostics);
            if recovery != FrontendRecovery::SyntaxAndSemantic {
                has_link_errors = true;
                diagnostics_by_module.insert(module.clone(), diagnostics);
                continue;
            }
        }
        let analysis = if is_incomplete {
            // An error about a name or a type can come from the missing import.
            incomplete.insert(module.clone());
            analyze_linked_module_recovering(diagnostics.clone(), linked, &input.source).map(
                |document| AnalyzedModule {
                    diagnostics,
                    ..document
                },
            )
        } else if recovery != FrontendRecovery::None {
            analyze_linked_module_recovering(diagnostics, linked, &input.source)
        } else {
            analyze_linked_module(diagnostics, linked, &input.source)
        };
        match analysis {
            Ok(document) => {
                if has_errors(&document.diagnostics) {
                    diagnostics_by_module.insert(module.clone(), document.diagnostics.clone());
                }
                let header = module_header(input);
                if cache.is_some_and(|cache| {
                    cache.offers(
                        module,
                        &Offer {
                            package_scope: input.package_scope.clone(),
                            header: header.clone(),
                            interface: document.typed_interface.clone(),
                            incomplete: incomplete.contains(module),
                        },
                    )
                }) {
                    unchanged.insert(module.clone());
                }
                headers.insert(module.clone(), header);
                analyzed.insert(module.clone(), document);
            }
            Err(diagnostics) => {
                diagnostics_by_module.insert(module.clone(), diagnostics);
            }
        }
    }

    let diagnostics = order
        .iter()
        .filter_map(|module| {
            diagnostics_by_module
                .remove(module)
                .map(|diagnostics| ProjectModuleDiagnostics {
                    module: module.clone(),
                    diagnostics,
                })
        })
        .collect();
    Ok(ProjectFrontend {
        analyzed,
        reused,
        headers,
        incomplete,
        diagnostics,
        has_parse_errors,
        has_link_errors,
    })
}

fn has_errors(diagnostics: &DiagnosticArtifact) -> bool {
    diagnostics
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == DiagnosticSeverity::Error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_dependency_and_entry_through_the_linked_pipeline() {
        let mut graph = ModuleGraph::new();
        graph
            .add_module(
                "fixture/game::main".to_owned(),
                [("./domain".to_owned(), "fixture/game::domain".to_owned())],
            )
            .unwrap();
        graph
            .add_module("fixture/game::domain".to_owned(), [])
            .unwrap();

        let project = compile_project(
            graph,
            [
                ProjectModuleInput::new(
                    "domain.ssrg",
                    "fixture/game::domain",
                    "pub fn increment value: Int -> Int = value + 1\n",
                    "dist/game/domain.js",
                ),
                ProjectModuleInput::new(
                    "main.ssrg",
                    "fixture/game::main",
                    "import { increment as next } from \"./domain\"\n\npub fn run value: Int -> Int = next value\n",
                    "dist/game/main.js",
                ),
            ],
        )
        .unwrap();

        assert_eq!(
            project.order,
            ["fixture/game::domain", "fixture/game::main"]
        );
        let main = project.modules.get("fixture/game::main").unwrap();
        assert!(main.generated.typescript.contains("from \"./domain.js\""));
        assert_eq!(
            main.generated.metadata.outputs.typescript,
            "dist/game/main.ts"
        );
        assert_eq!(
            main.generated.metadata.outputs.source_map,
            "dist/game/main.ts.map"
        );
        assert_eq!(main.generated.source_map.file, "dist/game/main.ts");
    }

    #[test]
    fn accepts_an_imported_parameterized_explicit_success_contract() {
        let mut graph = ModuleGraph::new();
        graph
            .add_module(
                "fixture/result::main".to_owned(),
                [(
                    "./provider".to_owned(),
                    "fixture/result::provider".to_owned(),
                )],
            )
            .unwrap();
        graph
            .add_module("fixture/result::provider".to_owned(), [])
            .unwrap();

        let project = compile_project(
            graph,
            [
                ProjectModuleInput::new(
                    "provider.ssrg",
                    "fixture/result::provider",
                    "pub type Result<A> = | Result A\n\npub effect fn produce -> Result<String>\nfails Never =\n  succeed (Result \"ok\")\n",
                    "dist/result/provider.js",
                ),
                ProjectModuleInput::new(
                    "main.ssrg",
                    "fixture/result::main",
                    "import { Result, produce } from \"./provider\"\n\npub effect fn main -> Result<String>\nfails Never =\n  produce ()\n",
                    "dist/result/main.js",
                ),
            ],
        )
        .expect("imported parameterized success identity must satisfy the explicit contract");

        let main = project.modules.get("fixture/result::main").unwrap();
        assert!(main.diagnostics.diagnostics.is_empty());
        assert!(main.generated.typescript.contains("produce"));
        assert!(main
            .typed_interface
            .exports
            .iter()
            .any(|export| export.name == "main"));
    }

    #[test]
    fn preserves_external_result_types_for_imported_component_calls() {
        let mut graph = ModuleGraph::new();
        graph
            .add_module(
                "fixture/components::parent".to_owned(),
                [("./child".to_owned(), "fixture/components::child".to_owned())],
            )
            .unwrap();
        graph
            .add_module("fixture/components::child".to_owned(), [])
            .unwrap();

        let project = compile_project(
            graph,
            [
                ProjectModuleInput::new(
                    "child.ssrg",
                    "fixture/components::child",
                    "import * as html from \"std/web/html\"\n\nstruct ChildState { count: Int }\n\ntype ChildAction =\n  | Increment\n\npub fn component action: Effect<{}, Never, Unit> -> html.Html<Effect<{}, Never, Unit>> =\n  html.button { onClick: action, children: \"Child\" }\n",
                    "dist/components/child.js",
                ),
                ProjectModuleInput::new(
                    "parent.ssrg",
                    "fixture/components::parent",
                    "import * as html from \"std/web/html\"\nimport { component } from \"./child\"\n\npub fn parent action: Effect<{}, Never, Unit> -> html.Html<Effect<{}, Never, Unit>> =\n  html.section { children: [component action] }\n",
                    "dist/components/parent.js",
                ),
            ],
        )
        .unwrap();

        let child = project.modules.get("fixture/components::child").unwrap();
        let component = child
            .typed_interface
            .exports
            .iter()
            .find(|export| export.name == "component")
            .unwrap();
        let seseragi_syntax::InterfaceType::Function { result, .. } = &component.scheme.type_ref
        else {
            panic!("component must expose a function contract");
        };
        assert!(matches!(
            result.as_ref(),
            seseragi_syntax::InterfaceType::ExternalNamed {
                canonical,
                provider_module,
                provider_export,
                ..
            } if canonical == "std/web/html::Html"
                && provider_module == "std/web/html"
                && provider_export == "Html"
        ));
        assert!(child
            .typed_interface
            .exports
            .iter()
            .all(|export| export.name != "ChildState" && export.name != "ChildAction"));

        let parent = project.modules.get("fixture/components::parent").unwrap();
        assert!(parent.generated.typescript.contains("from \"./child.js\""));
        assert!(parent.generated.typescript.contains("component(action)"));
    }

    #[test]
    fn expands_imported_public_aliases_without_runtime_edges() {
        let mut graph = ModuleGraph::new();
        graph
            .add_module(
                "fixture/alias::main".to_owned(),
                [("./domain".to_owned(), "fixture/alias::domain".to_owned())],
            )
            .unwrap();
        graph
            .add_module("fixture/alias::domain".to_owned(), [])
            .unwrap();

        let project = compile_project(
            graph,
            [
                ProjectModuleInput::new(
                    "domain.ssrg",
                    "fixture/alias::domain",
                    "pub alias Pair<A> = { left: A, right: A }\n\npub fn pair<A> value: A -> Pair<A> = { left: value, right: value }\n",
                    "dist/alias/domain.js",
                ),
                ProjectModuleInput::new(
                    "main.ssrg",
                    "fixture/alias::main",
                    "import { Pair, pair } from \"./domain\"\n\npub fn duplicate value: Int -> Pair<Int> = pair value\n",
                    "dist/alias/main.js",
                ),
            ],
        )
        .unwrap();

        let domain = project.modules.get("fixture/alias::domain").unwrap();
        let alias = domain
            .typed_interface
            .exports
            .iter()
            .find(|export| export.name == "Pair")
            .unwrap();
        assert!(matches!(
            alias.representation,
            Some(seseragi_syntax::InterfaceType::Record { .. })
        ));
        let main = project.modules.get("fixture/alias::main").unwrap();
        assert!(main.generated.typescript.contains("pair<number>(value)"));
        assert!(!main.generated.typescript.contains("type Pair"));
    }

    #[test]
    fn imported_constructor_results_keep_the_public_nominal_provider() {
        fn canonical_box_uses(value: &serde_json::Value) -> usize {
            match value {
                serde_json::Value::Object(object) => {
                    assert!(
                        !(object.get("kind").and_then(|value| value.as_str()) == Some("named")
                            && object.get("name").and_then(|value| value.as_str()) == Some("Box")),
                        "imported constructor lost its owner: {value}"
                    );
                    usize::from(
                        object.get("kind").and_then(|value| value.as_str())
                            == Some("external-named")
                            && object.get("canonical").and_then(|value| value.as_str())
                                == Some("fixture/namespace-owner::model::Box"),
                    ) + object.values().map(canonical_box_uses).sum::<usize>()
                }
                serde_json::Value::Array(values) => values.iter().map(canonical_box_uses).sum(),
                _ => 0,
            }
        }
        for (specifier, namespace) in [("./facade", true), ("./model", true), ("./facade", false)] {
            let mut graph = ModuleGraph::new();
            graph
                .add_module("fixture/namespace-owner::model".into(), [])
                .unwrap();
            graph
                .add_module(
                    "fixture/namespace-owner::facade".into(),
                    [("./model".into(), "fixture/namespace-owner::model".into())],
                )
                .unwrap();
            graph
                .add_module(
                    "fixture/namespace-owner::main".into(),
                    [(
                        specifier.into(),
                        format!("fixture/namespace-owner::{}", &specifier[2..]),
                    )],
                )
                .unwrap();
            let imports = if namespace {
                format!("import * as model from \"{specifier}\"\n")
            } else {
                format!("import {{ Box, read, keep }} from \"{specifier}\"\n")
            };
            let body = concat!(
                "pub fn probe -> String = {\n",
                "  let saved = model.read [model.keep (model.Box 42)]\n",
                "  let callback = match saved 0 { Just value -> value; Nothing -> model.keep (model.Box 0) }\n",
                "  show (callback 1)\n",
                "}\n",
            );
            let body = if namespace {
                body.to_owned()
            } else {
                body.replace("model.", "")
            };
            let project = compile_project(graph, [
                ProjectModuleInput::new("model.ssrg", "fixture/namespace-owner::model", concat!(
                    "pub type Box<A> = | Box A\n",
                    "instance<A> Show<Box<A>> where Show<A> { fn show value: Box<A> -> String = match value { Box item -> show item } }\n",
                    "pub fn read<A> values: Array<A> -> offset: Int -> Maybe<A> = values[offset]\n",
                    "pub fn keep<A> value: A -> (Int -> A) = \\_: Int -> value\n",
                ), "dist/namespace-owner/model.js"),
                ProjectModuleInput::new("facade.ssrg", "fixture/namespace-owner::facade", "pub import { Box, read, keep } from \"./model\"\n", "dist/namespace-owner/facade.js"),
                ProjectModuleInput::new("main.ssrg", "fixture/namespace-owner::main", imports + &body, "dist/namespace-owner/main.js"),
            ]).unwrap();
            let main = &project.modules["fixture/namespace-owner::main"];
            assert!(
                canonical_box_uses(&serde_json::to_value(&main.core_ir.functions).unwrap()) > 0
            );
            assert!(main
                .typescript_ir
                .source_imports
                .iter()
                .flat_map(|import| &import.bindings)
                .any(|binding| binding.canonical == "fixture/namespace-owner::model::Box"));
            if namespace {
                assert!(
                    main.generated
                        .typescript
                        .lines()
                        .any(|line| line.starts_with("import ")
                            && line.contains("type ")
                            && line.contains("Box")),
                    "{}",
                    main.generated.typescript
                );
            }
        }
    }

    #[test]
    fn imported_constructor_comparison_keeps_the_annotated_owner() {
        let mut graph = ModuleGraph::new();
        graph
            .add_module("fixture/tree-owner::domain".into(), [])
            .unwrap();
        graph
            .add_module(
                "fixture/tree-owner::main".into(),
                [("./domain".into(), "fixture/tree-owner::domain".into())],
            )
            .unwrap();
        let project = compile_project(graph, [
            ProjectModuleInput::new("domain.ssrg", "fixture/tree-owner::domain", "pub type Tree<A> deriving Eq, Ord = | Leaf A | Branch (Tree<A>, Tree<A>)\n", "dist/tree-owner/domain.js"),
            ProjectModuleInput::new("main.ssrg", "fixture/tree-owner::main", concat!(
                "import * as domain from \"./domain\"\n",
                "pub fn check -> Bool = {\n",
                "  let tree: domain.Tree<Int> = domain.Branch (domain.Leaf 1, domain.Leaf 2)\n",
                "  (tree == domain.Branch (domain.Leaf 1, domain.Leaf 2)) && (tree < domain.Branch (domain.Leaf 1, domain.Leaf 3))\n",
                "}\n",
            ), "dist/tree-owner/main.js"),
        ]).unwrap();
        let main = &project.modules["fixture/tree-owner::main"];
        assert!(main.generated.typescript.contains("__ssrg$instance$Eq$"));
        assert!(main.generated.typescript.contains("__ssrg$instance$Ord$"));
    }

    #[test]
    fn public_alias_projection_defines_facade_reexport_targets() {
        let mut graph = ModuleGraph::new();
        graph
            .add_module("fixture/public-alias::model".to_owned(), [])
            .unwrap();
        graph
            .add_module(
                "fixture/public-alias::facade".to_owned(),
                [(
                    "./model".to_owned(),
                    "fixture/public-alias::model".to_owned(),
                )],
            )
            .unwrap();
        graph
            .add_module(
                "fixture/public-alias::main".to_owned(),
                [(
                    "./facade".to_owned(),
                    "fixture/public-alias::facade".to_owned(),
                )],
            )
            .unwrap();
        let project = compile_project(graph, [
            ProjectModuleInput::new("model.ssrg", "fixture/public-alias::model", concat!(
                "pub type Box<A> = | Box A\n",
                "pub alias Wrapper<A> = Box<A>\n",
                "pub alias Chain<A> = Wrapper<A>\n",
                "pub alias MyUnit = Unit\n",
            ), "dist/public-alias/model.js"),
            ProjectModuleInput::new("facade.ssrg", "fixture/public-alias::facade",
                "pub import { Box, Wrapper as PublicWrapper, Chain, MyUnit } from \"./model\"\n",
                "dist/public-alias/facade.js"),
            ProjectModuleInput::new("main.ssrg", "fixture/public-alias::main", concat!(
                "import { PublicWrapper, Chain, MyUnit } from \"./facade\"\n",
                "pub fn keep value: PublicWrapper<Int> -> Chain<Int> = value\n",
                "pub fn pass value: MyUnit -> MyUnit = value\n",
            ), "dist/public-alias/main.js"),
        ]).unwrap();
        let model = project.modules.get("fixture/public-alias::model").unwrap();
        assert!(model
            .generated
            .typescript
            .contains("export type Wrapper<A> = Box<A>"));
        assert!(model
            .generated
            .typescript
            .contains("export type Chain<A> = Box<A>"));
        assert!(model
            .generated
            .typescript
            .contains("export type MyUnit = undefined"));
        assert!(!model
            .generated
            .metadata
            .exports
            .iter()
            .any(|name| matches!(name.as_str(), "Wrapper" | "Chain" | "MyUnit")));
        let facade = project.modules.get("fixture/public-alias::facade").unwrap();
        assert!(facade
            .generated
            .typescript
            .contains("type Wrapper as PublicWrapper"));
        assert!(facade.generated.typescript.contains("type Chain"));
        assert!(facade.generated.typescript.contains("type MyUnit"));
        let main = project.modules.get("fixture/public-alias::main").unwrap();
        assert!(!main.generated.typescript.contains("type PublicWrapper"));
        assert!(main.generated.typescript.contains("value: undefined"));
    }

    #[test]
    fn public_nominal_owners_do_not_capture_alias_or_function_binders() {
        let compiled = crate::compile_module(crate::CompileInput::new(
            "model.ssrg",
            "fixture/alias-binder::model",
            concat!(
                "pub type Box<A> = | Box A\n",
                "pub alias Identity<Box> = Box\n",
                "pub fn identity<Box> value: Identity<Box> -> Identity<Box> = value\n",
                "pub fn make value: Int -> Box<Int> = Box value\n",
            ),
        ))
        .unwrap();
        let identity_alias = compiled
            .typed_interface
            .exports
            .iter()
            .find(|export| export.name == "Identity")
            .unwrap();
        assert!(matches!(
            &identity_alias.representation,
            Some(seseragi_syntax::InterfaceType::Named { name, arguments })
                if name == "Box" && arguments.is_empty()
        ));
        let identity = compiled
            .typed_interface
            .exports
            .iter()
            .find(|export| export.name == "identity")
            .unwrap();
        assert!(matches!(
            &identity.scheme.type_ref,
            seseragi_syntax::InterfaceType::Function { parameter, result }
                if matches!(parameter.as_ref(), seseragi_syntax::InterfaceType::Named { name, arguments }
                    if name == "Box" && arguments.is_empty())
                && parameter == result
        ));
        let make = compiled
            .typed_interface
            .exports
            .iter()
            .find(|export| export.name == "make")
            .unwrap();
        assert!(matches!(
            &make.scheme.type_ref,
            seseragi_syntax::InterfaceType::Function { result, .. }
                if matches!(result.as_ref(), seseragi_syntax::InterfaceType::ExternalNamed { canonical, .. }
                    if canonical == "fixture/alias-binder::model::Box")
        ));
        assert!(compiled
            .generated
            .typescript
            .contains("export type Identity<Box> = Box"));
    }

    #[test]
    fn public_alias_opaque_target_and_callable_keep_their_defining_owner() {
        let mut graph = ModuleGraph::new();
        graph
            .add_module("fixture/opaque-alias::model".to_owned(), [])
            .unwrap();
        graph
            .add_module(
                "fixture/opaque-alias::facade".to_owned(),
                [(
                    "./model".to_owned(),
                    "fixture/opaque-alias::model".to_owned(),
                )],
            )
            .unwrap();
        graph
            .add_module(
                "fixture/opaque-alias::main".to_owned(),
                [(
                    "./facade".to_owned(),
                    "fixture/opaque-alias::facade".to_owned(),
                )],
            )
            .unwrap();
        let project = compile_project(
            graph,
            [
                ProjectModuleInput::new(
                    "model.ssrg",
                    "fixture/opaque-alias::model",
                    concat!(
                        "pub opaque struct Secret { value: Int }\n",
                        "pub alias Hidden = Secret\n",
                        "pub fn make value: Int -> Hidden = Secret { value }\n",
                        "pub fn read value: Hidden -> Int = value.value\n",
                    ),
                    "dist/opaque-alias/model.js",
                ),
                ProjectModuleInput::new(
                    "facade.ssrg",
                    "fixture/opaque-alias::facade",
                    "pub import { Hidden as PublicSecret, make, read } from \"./model\"\n",
                    "dist/opaque-alias/facade.js",
                ),
                ProjectModuleInput::new(
                    "main.ssrg",
                    "fixture/opaque-alias::main",
                    concat!(
                        "import { PublicSecret, make, read } from \"./facade\"\n",
                        "pub fn keep value: PublicSecret -> PublicSecret = value\n",
                        "pub fn use value: Int -> Int = read (make value)\n",
                    ),
                    "dist/opaque-alias/main.js",
                ),
            ],
        )
        .unwrap();
        let model = project.modules.get("fixture/opaque-alias::model").unwrap();
        let hidden = model
            .typed_interface
            .exports
            .iter()
            .find(|export| export.name == "Hidden")
            .unwrap();
        assert!(
            matches!(&hidden.representation, Some(seseragi_syntax::InterfaceType::ExternalNamed {
            canonical, provider_module, provider_export, arguments, ..
        }) if canonical == "fixture/opaque-alias::model::Secret"
            && provider_module == "fixture/opaque-alias::model" && provider_export == "Secret" && arguments.is_empty())
        );
        let main = project.modules.get("fixture/opaque-alias::main").unwrap();
        assert!(main
            .core_ir
            .external_type_bindings
            .iter()
            .any(|binding| binding.canonical == "fixture/opaque-alias::model::Secret"));
        assert!(main.generated.typescript.contains("from \"./model.js\""));
    }

    #[test]
    fn expands_imported_higher_kinded_aliases_with_standard_and_user_constructors() {
        let mut graph = ModuleGraph::new();
        graph
            .add_module(
                "fixture/hkt-alias::main".to_owned(),
                [(
                    "./domain".to_owned(),
                    "fixture/hkt-alias::domain".to_owned(),
                )],
            )
            .unwrap();
        graph
            .add_module("fixture/hkt-alias::domain".to_owned(), [])
            .unwrap();

        let project = compile_project(
            graph,
            [
                ProjectModuleInput::new(
                    "domain.ssrg",
                    "fixture/hkt-alias::domain",
                    concat!(
                        "pub type Box<A> = | Boxed A\n",
                        "pub alias StateT<S, M<_>, A> = S -> M<(A, S)>\n",
                        "pub fn keepMaybe value: StateT<Int, Maybe, String> -> StateT<Int, Maybe, String> = value\n",
                        "pub fn keepEither value: StateT<Int, Either<String, _>, Int> -> StateT<Int, Either<String, _>, Int> = value\n",
                        "pub fn keepBox value: StateT<Int, Box, String> -> StateT<Int, Box, String> = value\n",
                    ),
                    "dist/hkt-alias/domain.js",
                ),
                ProjectModuleInput::new(
                    "main.ssrg",
                    "fixture/hkt-alias::main",
                    concat!(
                        "import { Box, StateT, keepMaybe, keepEither } from \"./domain\"\n",
                        "pub fn useMaybe value: StateT<Int, Maybe, String> -> StateT<Int, Maybe, String> = keepMaybe value\n",
                        "pub fn useEither value: StateT<Int, Either<String, _>, Int> -> StateT<Int, Either<String, _>, Int> = keepEither value\n",
                        "pub fn useBox value: StateT<Int, Box, String> -> StateT<Int, Box, String> = value\n",
                    ),
                    "dist/hkt-alias/main.js",
                ),
            ],
        )
        .unwrap();

        let domain = project.modules.get("fixture/hkt-alias::domain").unwrap();
        let state = domain
            .typed_interface
            .exports
            .iter()
            .find(|export| export.name == "StateT")
            .expect("StateT export");
        assert_eq!(
            state.scheme.type_parameters[1],
            seseragi_syntax::TypeParameter::constructor("M", 1)
        );
        let main = project.modules.get("fixture/hkt-alias::main").unwrap();
        assert!(main.generated.typescript.contains("keepMaybe(value)"));
        assert!(main.generated.typescript.contains("keepEither(value)"));
        assert!(main.generated.typescript.contains("useBox"));
        assert!(!main.generated.typescript.contains("type StateT"));
    }

    #[test]
    fn rejects_a_graph_input_with_parse_errors_before_linking() {
        let mut graph = ModuleGraph::new();
        graph
            .add_module("fixture/game::main".to_owned(), [])
            .unwrap();

        let error = compile_project(
            graph,
            [ProjectModuleInput::new(
                "main.ssrg",
                "fixture/game::main",
                "pub let answer: Int =\n",
                "dist/main.js",
            )],
        )
        .unwrap_err();
        assert!(matches!(error, ProjectCompileError::Diagnostics { .. }));
    }

    #[test]
    fn aggregates_parse_and_semantic_diagnostics_in_stable_project_order() {
        let mut graph = ModuleGraph::new();
        graph
            .add_module("fixture/z-semantic".to_owned(), [])
            .unwrap();
        graph.add_module("fixture/a-parse".to_owned(), []).unwrap();
        let inputs = vec![
            ProjectModuleInput::new(
                "z-semantic.ssrg",
                "fixture/z-semantic",
                "pub fn wrong unit: Unit -> Int = \"wrong\"\n",
                "dist/z-semantic.js",
            ),
            ProjectModuleInput::new(
                "a-parse.ssrg",
                "fixture/a-parse",
                "pub let broken: Int =\n",
                "dist/a-parse.js",
            ),
        ];

        let compiled = compile_project(graph.clone(), inputs.clone()).unwrap_err();
        let analyzed = analyze_project(graph, inputs).unwrap_err();
        assert_eq!(compiled, analyzed);

        let ProjectCompileError::Diagnostics { modules } = compiled else {
            panic!("expected aggregated project diagnostics, received {compiled:#?}");
        };
        assert_eq!(
            modules
                .iter()
                .map(|diagnostics| diagnostics.module.as_str())
                .collect::<Vec<_>>(),
            ["fixture/a-parse", "fixture/z-semantic"]
        );
        assert!(modules[0]
            .diagnostics
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message_key.starts_with("parser.")));
        assert!(modules[1]
            .diagnostics
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "SES-T0101"));
    }

    #[test]
    fn compile_collects_every_shared_semantic_diagnostic_from_analysis() {
        let mut graph = ModuleGraph::new();
        graph.add_module("fixture/z-last".to_owned(), []).unwrap();
        graph.add_module("fixture/a-first".to_owned(), []).unwrap();
        let inputs = vec![
            ProjectModuleInput::new(
                "z-last.ssrg",
                "fixture/z-last",
                "pub fn wrong unit: Unit -> Int = \"last\"\n",
                "dist/z-last.js",
            ),
            ProjectModuleInput::new(
                "a-first.ssrg",
                "fixture/a-first",
                "pub fn wrong unit: Unit -> Bool = 1\n",
                "dist/a-first.js",
            ),
        ];

        let analyzed = analyze_project(graph.clone(), inputs.clone()).unwrap();
        let compiled = compile_project(graph, inputs).unwrap_err();
        let ProjectCompileError::Diagnostics { modules } = compiled else {
            panic!("expected aggregated semantic diagnostics, received {compiled:#?}");
        };

        assert_eq!(
            modules
                .iter()
                .map(|diagnostics| diagnostics.module.as_str())
                .collect::<Vec<_>>(),
            analyzed
                .order
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
        );
        for diagnostics in modules {
            assert_eq!(
                diagnostics.diagnostics,
                analyzed
                    .documents
                    .get(&diagnostics.module)
                    .expect("analysis document for diagnostic module")
                    .diagnostics
            );
        }
    }

    #[test]
    fn rejects_imported_opaque_struct_construction_before_codegen() {
        let mut graph = ModuleGraph::new();
        graph
            .add_module(
                "fixture/opaque-struct::main".to_owned(),
                [(
                    "./domain".to_owned(),
                    "fixture/opaque-struct::domain".to_owned(),
                )],
            )
            .unwrap();
        graph
            .add_module("fixture/opaque-struct::domain".to_owned(), [])
            .unwrap();

        let error = compile_project(
            graph,
            [
                ProjectModuleInput::new(
                    "domain.ssrg",
                    "fixture/opaque-struct::domain",
                    "pub opaque struct Secret { value: Int }\n\npub fn secret value: Int -> Secret = Secret { value }\n",
                    "dist/opaque-struct/domain.js",
                ),
                ProjectModuleInput::new(
                    "main.ssrg",
                    "fixture/opaque-struct::main",
                    "import { Secret } from \"./domain\"\n\npub fn forge unit: Unit -> Secret = Secret {}\n",
                    "dist/opaque-struct/main.js",
                ),
            ],
        )
        .unwrap_err();

        let ProjectCompileError::Diagnostics { modules } = error else {
            panic!("expected project diagnostics, received {error:#?}");
        };
        assert_eq!(modules.len(), 1);
        assert_eq!(modules[0].module, "fixture/opaque-struct::main");
        let diagnostics = &modules[0].diagnostics;
        assert!(diagnostics.diagnostics.iter().any(|diagnostic| {
            diagnostic.code == "SES-T0101"
                && diagnostic.message_key == "struct.representation-private"
        }));
    }

    #[test]
    fn requires_an_esm_javascript_output_path_for_each_project_module() {
        let mut graph = ModuleGraph::new();
        graph
            .add_module("fixture/game::main".to_owned(), [])
            .unwrap();

        let error = compile_project(
            graph,
            [ProjectModuleInput::new(
                "main.ssrg",
                "fixture/game::main",
                "pub let answer: Int = 42\n",
                "dist/main.ts",
            )],
        )
        .unwrap_err();
        assert!(matches!(
            error,
            ProjectCompileError::OutputPlan {
                error: crate::TypeScriptOutputPlanError::InvalidGeneratedOutputPath { .. },
                ..
            }
        ));
    }

    #[test]
    fn compiles_an_imported_adt_pattern_through_the_same_project_pipeline() {
        let mut graph = ModuleGraph::new();
        graph
            .add_module(
                "fixture/rps::main".to_owned(),
                [("./domain".to_owned(), "fixture/rps::domain".to_owned())],
            )
            .unwrap();
        graph
            .add_module("fixture/rps::domain".to_owned(), [])
            .unwrap();

        let project = compile_project(
            graph,
            [
                ProjectModuleInput::new(
                    "domain.ssrg",
                    "fixture/rps::domain",
                    "pub type Hand =\n  | Rock\n  | Paper\n  | Scissors\n",
                    "dist/rps/domain.js",
                ),
                ProjectModuleInput::new(
                    "main.ssrg",
                    "fixture/rps::main",
                    "import { Hand, Rock } from \"./domain\"\npub fn isRock hand: Hand -> Bool =\n  match hand {\n    Rock -> True\n    _ -> False\n  }\n",
                    "dist/rps/main.js",
                ),
            ],
        )
        .unwrap();

        let main = project.modules.get("fixture/rps::main").unwrap();
        assert_eq!(main.typed_hir.module_dependencies.len(), 1);
        assert!(main.generated.typescript.contains("from \"./domain.js\""));
        assert!(main.generated.typescript.contains("export const isRock"));
    }

    #[test]
    fn imports_a_direct_dependency_show_dictionary_from_generated_metadata() {
        let mut graph = ModuleGraph::new();
        graph
            .add_module(
                "fixture/game::main".to_owned(),
                [("./domain".to_owned(), "fixture/game::domain".to_owned())],
            )
            .unwrap();
        graph
            .add_module("fixture/game::domain".to_owned(), [])
            .unwrap();

        let project = compile_project(
            graph,
            [
                ProjectModuleInput::new(
                    "domain.ssrg",
                    "fixture/game::domain",
                    "type InternalError deriving Show =\n  | Internal\n\npub type ImportedError deriving Show =\n  | Message String\n",
                    "dist/game/domain.js",
                ),
                ProjectModuleInput::new(
                    "main.ssrg",
                    "fixture/game::main",
                    "import { ImportedError } from \"./domain\"\n\npub type AppError deriving Show =\n  | Invalid ImportedError\n",
                    "dist/game/main.js",
                ),
            ],
        )
        .unwrap();

        let domain = project.modules.get("fixture/game::domain").unwrap();
        let main = project.modules.get("fixture/game::main").unwrap();
        let domain_instance = domain
            .generated
            .metadata
            .instances
            .iter()
            .find(|instance| instance.identity == "Show<fixture/game::domain::ImportedError>")
            .unwrap();
        let main_instance = &main.generated.metadata.instances[0];
        assert_eq!(
            domain_instance.identity,
            "Show<fixture/game::domain::ImportedError>"
        );
        assert_eq!(main_instance.identity, "Show<fixture/game::main::AppError>");
        assert_ne!(domain_instance.identity, main_instance.identity);
        assert_eq!(domain_instance.dictionary_export, "__ssrg$instance$Show$1");
        assert!(main.generated.typescript.contains(
            "import { type ImportedError, __ssrg$instance$Show$1 } from \"./domain.js\""
        ));
        assert!(main
            .generated
            .typescript
            .contains("payload(__ssrg$instance$Show$1, value.value)"));
    }

    #[test]
    fn imports_a_public_inherent_method_with_its_nominal_owner() {
        let mut graph = ModuleGraph::new();
        graph
            .add_module(
                "fixture/method::main".to_owned(),
                [("./domain".to_owned(), "fixture/method::domain".to_owned())],
            )
            .unwrap();
        graph
            .add_module("fixture/method::domain".to_owned(), [])
            .unwrap();

        let project = compile_project(
            graph,
            [
                ProjectModuleInput::new(
                    "domain.ssrg",
                    "fixture/method::domain",
                    "pub opaque struct Box<A> {\n  value: A,\n}\n\npub fn box<A> value: A -> Box<A> = Box { value }\n\nimpl<A> Box<A> {\n  pub fn get self: Box<A> -> A = self.value\n\n  pub fn map self: Box<A> -> transform: (A -> A) -> Box<A> =\n    Box { value: transform self.value }\n}\n",
                    "dist/method/domain.js",
                ),
                ProjectModuleInput::new(
                    "main.ssrg",
                    "fixture/method::main",
                    "import { box } from \"./domain\"\n\npub fn run value: Int -> Int =\n  ((box value).map (\\item -> item + item)).get\n",
                    "dist/method/main.js",
                ),
            ],
        )
        .unwrap();

        let domain = project.modules.get("fixture/method::domain").unwrap();
        let owner = domain
            .typed_interface
            .exports
            .iter()
            .find(|export| export.namespace == "type" && export.name == "Box")
            .unwrap();
        let method = owner
            .methods
            .iter()
            .find(|method| method.name == "get")
            .unwrap();
        assert_eq!(method.scheme.type_parameters.len(), 1);
        assert_eq!(owner.methods.len(), 2);
        assert!(!domain
            .typed_interface
            .exports
            .iter()
            .any(|export| { export.namespace == "value" && export.name == "get" }));
        assert!(domain
            .generated
            .typescript
            .contains("export const __ssrg$method$Box$get"));
        assert!(domain
            .generated
            .typescript
            .contains("export const __ssrg$method$Box$map"));

        let main = project.modules.get("fixture/method::main").unwrap();
        assert!(main
            .generated
            .typescript
            .contains("__ssrg$method$Box$get as get"));
        assert!(main
            .generated
            .typescript
            .contains("__ssrg$method$Box$map as map"));
        assert!(
            main.generated
                .typescript
                .contains("get<number>($ssrg$atSource($ssrg$source66, () => map<number>($ssrg$atSource($ssrg$source67, () => box<number>(value), false))((item: number) => _ssrg_int_add(item, item, $ssrg$source92)), false))"),
            "{}",
            main.generated.typescript
        );
    }

    #[test]
    fn recovering_project_analysis_keeps_imported_query_facts_and_compile_stays_strict() {
        let mut graph = ModuleGraph::new();
        graph
            .add_module(
                "editing/main".to_owned(),
                [("./domain".to_owned(), "editing/domain".to_owned())],
            )
            .unwrap();
        graph.add_module("editing/domain".to_owned(), []).unwrap();
        let source =
            "import { double } from \"./domain\"\nlet answer = double 21\nlet unfinished = 1 +\n";
        let inputs = vec![
            ProjectModuleInput::new(
                "domain.ssrg",
                "editing/domain",
                "pub fn double value: Int -> Int = value + value\n",
                "domain.js",
            ),
            ProjectModuleInput::new("main.ssrg", "editing/main", source, "main.js"),
        ];
        assert!(analyze_project(graph.clone(), inputs.clone()).is_err());
        assert!(compile_project(graph.clone(), inputs.clone()).is_err());
        let recovered = analyze_project_recovering(graph, inputs).unwrap();
        let document = &recovered.documents["editing/main"];
        let offset = source.find("double 21").unwrap();
        assert_eq!(document.symbol_at(offset).unwrap().module, "editing/domain");
        assert_eq!(document.type_at(offset).unwrap().type_name, "Int -> Int");
        assert!(document
            .diagnostics
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == DiagnosticSeverity::Error));
        assert!(document.lint_diagnostics().diagnostics.is_empty());
    }

    #[test]
    fn analyzes_imported_symbols_and_types_across_the_project_graph() {
        let mut graph = ModuleGraph::new();
        graph
            .add_module(
                "playground/main".to_owned(),
                [("./domain".to_owned(), "playground/domain".to_owned())],
            )
            .unwrap();
        graph
            .add_module("playground/domain".to_owned(), [])
            .unwrap();
        let main_source = "import { double } from \"./domain\"\n\nlet answer = double 21\n";

        let project = analyze_project(
            graph,
            [
                ProjectModuleInput::new(
                    "domain.ssrg",
                    "playground/domain",
                    "pub fn double value: Int -> Int = value + value\n",
                    "domain.js",
                ),
                ProjectModuleInput::new("main.ssrg", "playground/main", main_source, "main.js"),
            ],
        )
        .unwrap();

        assert_eq!(project.order, ["playground/domain", "playground/main"]);
        let main = project.documents.get("playground/main").unwrap();
        let imported = main_source.rfind("double 21").unwrap();
        assert_eq!(main.symbol_at(imported).unwrap().name, "double");
        assert_eq!(main.type_at(imported).unwrap().type_name, "Int -> Int");
        assert_eq!(
            main.symbol_at(imported).unwrap().module,
            "playground/domain"
        );
    }
}

#[cfg(test)]
#[path = "project_compile/provider_tests.rs"]
mod provider_tests;
