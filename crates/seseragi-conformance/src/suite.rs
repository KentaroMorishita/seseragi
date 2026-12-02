use crate::discovery::{
    discover_artifact_cases, discover_cases, discover_interface_cases, discover_resolved_ast_cases,
};
use crate::project_execution::has_project_execution_layout;
use std::path::{Path, PathBuf};

pub(crate) struct Suite {
    pub(crate) token_cases: Vec<PathBuf>,
    pub(crate) cst_cases: Vec<PathBuf>,
    pub(crate) diagnostics_cases: Vec<PathBuf>,
    pub(crate) semantic_diagnostics_cases: Vec<PathBuf>,
    pub(crate) analysis_cases: Vec<PathBuf>,
    pub(crate) surface_ast_cases: Vec<PathBuf>,
    pub(crate) interface_cases: Vec<PathBuf>,
    pub(crate) resolved_ast_cases: Vec<PathBuf>,
    pub(crate) typed_hir_cases: Vec<PathBuf>,
    pub(crate) typed_interface_cases: Vec<PathBuf>,
    pub(crate) core_ir_cases: Vec<PathBuf>,
    pub(crate) typescript_ir_cases: Vec<PathBuf>,
    pub(crate) generated_module_cases: Vec<PathBuf>,
    pub(crate) project_compile_cases: Vec<PathBuf>,
    pub(crate) project_execution_cases: Vec<PathBuf>,
    pub(crate) execution_cases: Vec<PathBuf>,
    pub(crate) provider_conformance_profile_cases: Vec<PathBuf>,
    pub(crate) provider_contract_cases: Vec<PathBuf>,
    pub(crate) provider_compatibility_cases: Vec<PathBuf>,
    pub(crate) provider_design_validation_cases: Vec<PathBuf>,
    pub(crate) provider_lifecycle_cases: Vec<PathBuf>,
    pub(crate) provider_manifest_cases: Vec<PathBuf>,
    pub(crate) provider_stream_cases: Vec<PathBuf>,
    pub(crate) provider_rust_abi_cases: Vec<PathBuf>,
    pub(crate) provider_typescript_abi_cases: Vec<PathBuf>,
    pub(crate) runtime_abi_cases: Vec<PathBuf>,
    pub(crate) standard_library_cases: Vec<PathBuf>,
}

impl Suite {
    pub(crate) fn discover(artifacts: &Path) -> Self {
        let frontend_cases = discover_cases(&artifacts.join("schema-1"));
        let mut token_cases = frontend_cases.clone();
        token_cases.extend(discover_cases(&artifacts.join("token-schema-1")));

        let diagnostics_cases =
            discover_artifact_cases(&artifacts.join("schema-1"), "diagnostics.json");
        let mut surface_ast_cases =
            discover_artifact_cases(&artifacts.join("schema-1"), "surface-ast.json");
        surface_ast_cases.extend(discover_artifact_cases(
            &artifacts.join("interface-schema-1"),
            "surface-ast.json",
        ));
        surface_ast_cases.extend(discover_artifact_cases(
            &artifacts.join("surface-schema-1"),
            "surface-ast.json",
        ));
        surface_ast_cases.extend(discover_artifact_cases(
            &artifacts.join("stage-schema-1"),
            "surface-ast.json",
        ));
        surface_ast_cases.sort();

        let mut interface_cases = discover_interface_cases(&artifacts.join("schema-1"));
        interface_cases.extend(discover_interface_cases(
            &artifacts.join("interface-schema-1"),
        ));

        let mut resolved_ast_cases = discover_resolved_ast_cases(&artifacts.join("schema-1"));
        resolved_ast_cases.extend(discover_artifact_cases(
            &artifacts.join("interface-schema-1"),
            "resolved-ast.json",
        ));
        resolved_ast_cases.sort();

        Self {
            token_cases,
            cst_cases: frontend_cases,
            diagnostics_cases,
            semantic_diagnostics_cases: discover_artifact_cases(
                artifacts,
                "semantic-diagnostics.json",
            ),
            analysis_cases: discover_artifact_cases(artifacts, "analysis.json"),
            surface_ast_cases,
            interface_cases,
            resolved_ast_cases,
            typed_hir_cases: discover_single_module_artifact_cases(artifacts, "typed-hir.json"),
            typed_interface_cases: discover_single_module_artifact_cases(
                artifacts,
                "typed-interface.json",
            ),
            core_ir_cases: discover_single_module_artifact_cases(artifacts, "core-ir.json"),
            typescript_ir_cases: discover_single_module_artifact_cases(
                artifacts,
                "typescript-ir.json",
            ),
            generated_module_cases: discover_single_module_artifact_cases(
                artifacts,
                "generated-module.json",
            ),
            project_compile_cases: discover_cases(&artifacts.join("project-schema-1"))
                .into_iter()
                .filter(|case| case.join("project.json").is_file())
                .collect(),
            project_execution_cases: discover_cases(&artifacts.join("project-schema-1"))
                .into_iter()
                .filter(|case| {
                    case.join("project.json").is_file() && has_project_execution_layout(case)
                })
                .collect(),
            execution_cases: discover_single_module_artifact_cases(artifacts, "run.json"),
            provider_conformance_profile_cases: discover_artifact_cases(
                &artifacts.join("provider-conformance-profile-schema-1"),
                "profile.json",
            ),
            provider_contract_cases: discover_artifact_cases(
                &artifacts.join("provider-contract-schema-1"),
                "contract.json",
            ),
            provider_compatibility_cases: discover_artifact_cases(
                &artifacts.join("provider-compatibility-schema-1"),
                "contract.json",
            ),
            provider_design_validation_cases: discover_artifact_cases(
                &artifacts.join("provider-design-validation-schema-1"),
                "validation.json",
            ),
            provider_lifecycle_cases: discover_artifact_cases(
                &artifacts.join("provider-lifecycle-schema-1"),
                "contract.json",
            ),
            provider_manifest_cases: discover_artifact_cases(
                &artifacts.join("provider-manifest-schema-1"),
                "provider.json",
            ),
            provider_stream_cases: discover_artifact_cases(
                &artifacts.join("provider-stream-schema-1"),
                "contract.json",
            ),
            provider_rust_abi_cases: discover_artifact_cases(
                &artifacts.join("provider-rust-abi-schema-1"),
                "abi.json",
            ),
            provider_typescript_abi_cases: discover_artifact_cases(
                &artifacts.join("provider-typescript-abi-schema-1"),
                "abi.json",
            ),
            runtime_abi_cases: discover_artifact_cases(
                &artifacts.join("runtime-schema-1"),
                "abi.json",
            ),
            standard_library_cases: discover_artifact_cases(
                &artifacts.join("stdlib-schema-1"),
                "module.json",
            ),
        }
    }
}

fn discover_single_module_artifact_cases(artifacts: &Path, artifact_name: &str) -> Vec<PathBuf> {
    let project_schema = artifacts.join("project-schema-1");
    discover_artifact_cases(artifacts, artifact_name)
        .into_iter()
        .filter(|case| !case.starts_with(&project_schema))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn keeps_nested_project_module_artifacts_out_of_single_module_checks() {
        let root = std::env::temp_dir().join(format!(
            "seseragi-suite-project-filter-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let single = root.join("schema-1/single");
        let project = root.join("project-schema-1/project/artifacts/main");
        fs::create_dir_all(&single).unwrap();
        fs::create_dir_all(&project).unwrap();
        fs::write(single.join("typed-hir.json"), "{}\n").unwrap();
        fs::write(project.join("typed-hir.json"), "{}\n").unwrap();

        assert_eq!(
            discover_single_module_artifact_cases(&root, "typed-hir.json"),
            vec![single]
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn discovers_root_and_nested_project_execution_layouts_once_per_project() {
        let root = std::env::temp_dir().join(format!(
            "seseragi-suite-project-execution-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let projects = root.join("project-schema-1");
        let singleton = projects.join("singleton");
        let nested = projects.join("nested/executions/success");
        let compile_only = projects.join("compile-only");
        fs::create_dir_all(&singleton).unwrap();
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir_all(&compile_only).unwrap();
        for project in [&singleton, &projects.join("nested"), &compile_only] {
            fs::write(project.join("project.json"), "{}\n").unwrap();
        }
        fs::write(singleton.join("execution.json"), "{}\n").unwrap();
        fs::write(nested.join("execution.json"), "{}\n").unwrap();

        let suite = Suite::discover(&root);

        assert_eq!(
            suite.project_execution_cases,
            vec![projects.join("nested"), singleton]
        );
        fs::remove_dir_all(root).unwrap();
    }
}

impl Suite {
    /// Each check kind, as failures report it, with its cases.
    fn kinds_mut(&mut self) -> [(&'static str, &mut Vec<PathBuf>); 27] {
        [
            ("tokenStream", &mut self.token_cases),
            ("losslessCst", &mut self.cst_cases),
            ("surfaceAst", &mut self.surface_ast_cases),
            ("diagnostics", &mut self.diagnostics_cases),
            ("semanticDiagnostics", &mut self.semantic_diagnostics_cases),
            ("analysis", &mut self.analysis_cases),
            ("moduleInterface", &mut self.interface_cases),
            ("resolvedAst", &mut self.resolved_ast_cases),
            ("typedHir", &mut self.typed_hir_cases),
            ("typedInterface", &mut self.typed_interface_cases),
            ("coreIr", &mut self.core_ir_cases),
            ("typescriptIr", &mut self.typescript_ir_cases),
            ("generatedModule", &mut self.generated_module_cases),
            ("projectCompile", &mut self.project_compile_cases),
            ("projectExecution", &mut self.project_execution_cases),
            ("execution", &mut self.execution_cases),
            ("providerContract", &mut self.provider_contract_cases),
            (
                "providerConformanceProfile",
                &mut self.provider_conformance_profile_cases,
            ),
            (
                "providerCompatibility",
                &mut self.provider_compatibility_cases,
            ),
            (
                "providerDesignValidation",
                &mut self.provider_design_validation_cases,
            ),
            ("providerLifecycle", &mut self.provider_lifecycle_cases),
            ("providerManifest", &mut self.provider_manifest_cases),
            ("providerRustAbi", &mut self.provider_rust_abi_cases),
            ("providerStream", &mut self.provider_stream_cases),
            (
                "providerTypescriptAbi",
                &mut self.provider_typescript_abi_cases,
            ),
            ("runtimeAbi", &mut self.runtime_abi_cases),
            ("standardLibrary", &mut self.standard_library_cases),
        ]
    }

    /// Keeps only the cases of the selected check kinds, so a short CI job can
    /// compare the compiler artifacts without the tools other kinds need.
    pub(crate) fn retain_kinds(&mut self, selected: &[String]) -> Result<(), String> {
        let mut kinds = self.kinds_mut();
        if let Some(unknown) = selected
            .iter()
            .find(|kind| !kinds.iter().any(|(known, _)| known == kind))
        {
            return Err(format!("unknown check kind `{unknown}`"));
        }
        for (kind, cases) in &mut kinds {
            if !selected.iter().any(|selected| selected == kind) {
                cases.clear();
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod retain_tests {
    use super::Suite;
    use std::path::Path;

    fn suite() -> Suite {
        Suite::discover(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec/artifacts"),
        )
    }

    #[test]
    fn retain_kinds_keeps_only_the_selected_kinds() {
        let mut suite = suite();
        let typescript_ir = suite.typescript_ir_cases.len();
        assert!(typescript_ir > 0);
        suite
            .retain_kinds(&["typescriptIr".into(), "coreIr".into()])
            .unwrap();
        assert_eq!(suite.typescript_ir_cases.len(), typescript_ir);
        assert!(!suite.core_ir_cases.is_empty());
        let mut kinds = suite.kinds_mut();
        for (kind, cases) in &mut kinds {
            if !matches!(*kind, "typescriptIr" | "coreIr") {
                assert!(cases.is_empty(), "{kind}");
            }
        }
    }

    #[test]
    fn retain_kinds_rejects_an_unknown_kind_without_changing_the_suite() {
        let mut suite = suite();
        let before = suite.typescript_ir_cases.len();
        let error = suite
            .retain_kinds(&["typescriptIr".into(), "typescript-ir".into()])
            .unwrap_err();
        assert!(error.contains("typescript-ir"), "{error}");
        assert_eq!(suite.typescript_ir_cases.len(), before);
    }
}
