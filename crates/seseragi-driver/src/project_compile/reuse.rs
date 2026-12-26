//! Reuse of the last editor analysis of a project.
//!
//! The analysis of a module depends on its own input, on its dependencies and
//! on what every module it reaches offers to it. A module for which all of
//! these are the same as in the last analysis has the same result.

use super::{
    analyze_project_frontend, outputs, validation, FrontendRecovery, ProjectCompileError,
    ProjectModuleInput,
};
use seseragi_project::ModuleGraph;
use seseragi_semantics::{analysis_document_with_source, AnalysisDocument, TypedModuleInterface};
use seseragi_syntax::ModuleHeader;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The last analysis of one project, for [`analyze_project_reusing`].
#[derive(Clone, Debug, Default)]
pub struct AnalysisCache {
    modules: BTreeMap<String, Arc<CachedModule>>,
}

#[derive(Debug)]
pub(super) struct CachedModule {
    input: ProjectModuleInput,
    dependencies: Vec<(String, String)>,
    reachable: BTreeSet<String>,
    pub(super) offer: Offer,
    pub(super) document: Arc<AnalysisDocument>,
}

/// Everything that the analysis of another module takes from a module.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Offer {
    pub(super) package_scope: Option<String>,
    pub(super) header: ModuleHeader,
    pub(super) interface: TypedModuleInterface,
    pub(super) incomplete: bool,
}

impl AnalysisCache {
    /// The last result of the module, when its own input and its dependencies
    /// are the same. What the dependencies offer is not compared.
    pub(super) fn candidate(
        &self,
        input: &ProjectModuleInput,
        graph: &ModuleGraph<String>,
    ) -> Option<&Arc<CachedModule>> {
        self.modules.get(&input.module_id).filter(|cached| {
            cached.input == *input && cached.dependencies == dependencies(&input.module_id, graph)
        })
    }

    /// The last result of the module, when it is still right. `unchanged` holds
    /// the modules that offer the same as in the last analysis.
    pub(super) fn reusable(
        &self,
        input: &ProjectModuleInput,
        graph: &ModuleGraph<String>,
        unchanged: &BTreeSet<String>,
    ) -> Option<&Arc<CachedModule>> {
        self.candidate(input, graph).filter(|cached| {
            cached.reachable.is_subset(unchanged)
                && cached.reachable == outputs::reachable_modules(&input.module_id, graph)
        })
    }

    pub(super) fn offers(&self, module: &str, offer: &Offer) -> bool {
        self.modules
            .get(module)
            .is_some_and(|cached| cached.offer == *offer)
    }
}

fn dependencies(module: &str, graph: &ModuleGraph<String>) -> Vec<(String, String)> {
    graph
        .dependencies_for(&module.to_owned())
        .expect("graph input was validated")
}

/// [`super::analyze_project_recovering`], which keeps the results in `cache`
/// and takes from it those that a change does not affect. On an error the
/// cache stays as it was.
pub fn analyze_project_reusing(
    graph: ModuleGraph<String>,
    input_iter: impl IntoIterator<Item = ProjectModuleInput>,
    cache: &mut AnalysisCache,
) -> Result<BTreeMap<String, Arc<AnalysisDocument>>, ProjectCompileError> {
    let order = graph
        .topological_order()
        .map_err(ProjectCompileError::Graph)?;
    let mut inputs = validation::index_project_inputs(&order, input_iter)?;
    let frontend = analyze_project_frontend(
        &graph,
        &order,
        &inputs,
        FrontendRecovery::SyntaxAndSemantic,
        Some(cache),
    )?;
    let mut modules = frontend.reused;
    for (module, analyzed) in frontend.analyzed {
        let input = inputs.remove(&module).expect("graph input was validated");
        let document = analysis_document_with_source(
            analyzed.diagnostics,
            analyzed.resolved,
            &analyzed.typed_hir,
            analyzed.nominal_bindings,
            Some(&input.source),
        );
        let cached = CachedModule {
            dependencies: dependencies(&module, &graph),
            reachable: outputs::reachable_modules(&module, &graph),
            offer: Offer {
                package_scope: input.package_scope.clone(),
                header: frontend.headers[&module].clone(),
                interface: analyzed.typed_interface,
                incomplete: frontend.incomplete.contains(&module),
            },
            document: Arc::new(document),
            input,
        };
        modules.insert(module, Arc::new(cached));
    }
    cache.modules = modules;
    Ok(cache
        .modules
        .iter()
        .map(|(module, cached)| (module.clone(), Arc::clone(&cached.document)))
        .collect())
}
