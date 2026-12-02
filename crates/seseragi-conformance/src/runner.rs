use crate::checks::{
    check_analysis_json, check_core_ir_json, check_cst, check_diagnostics_json,
    check_interface_json, check_resolved_ast_json, check_semantic_diagnostics_json,
    check_surface_ast, check_tokens, check_typed_hir_json, check_typed_interface_json,
};
use crate::execution_case::check_execution_case;
use crate::generated_module::check_generated_module;
use crate::project_compile::check_project_compile_case;
use crate::project_execution::check_project_execution_case;
use crate::provider_compatibility::check_provider_compatibility_case;
use crate::provider_conformance_profile::check_provider_conformance_profile_case;
use crate::provider_contract::check_provider_contract_case;
use crate::provider_design_validation::check_provider_design_validation_case;
use crate::provider_lifecycle::check_provider_lifecycle_case;
use crate::provider_manifest::check_provider_manifest_case;
use crate::provider_rust_abi::check_provider_rust_abi_case;
use crate::provider_stream::check_provider_stream_case;
use crate::provider_typescript_abi::check_provider_typescript_abi_case;
use crate::report::{
    case_count, print_list_json, print_list_text, print_run_json, print_success_text, Failure,
};
use crate::runtime_abi::check_runtime_abi_case;
use crate::stdlib_surface::check_standard_library_case;
use crate::suite::Suite;
use crate::typescript_ir::check_typescript_ir_json;
use std::path::{Path, PathBuf};

pub(crate) fn run(root: PathBuf, list: bool, json: bool, only: Option<Vec<String>>) {
    let artifacts = root.join("examples/spec/artifacts");
    let mut suite = Suite::discover(&artifacts);
    if let Some(kinds) = &only {
        if let Err(error) = suite.retain_kinds(kinds) {
            eprintln!("{error}");
            std::process::exit(2);
        }
    }

    if case_count(&suite) == 0 {
        let failure = Failure {
            kind: "discovery",
            case: artifacts,
            error: "no conformance fixtures discovered; ROOT must be a repository root".to_owned(),
        };
        if json {
            print_run_json(&suite, &[failure]);
        } else {
            eprintln!("{}: {}", failure.case.display(), failure.error);
        }
        std::process::exit(2);
    }

    if list {
        if json {
            print_list_json(&suite);
        } else {
            print_list_text(&suite);
        }
        return;
    }

    let mut failures = Vec::new();
    for case in &suite.token_cases {
        record_failure("tokenStream", case, check_tokens(case), json, &mut failures);
    }
    for case in &suite.cst_cases {
        record_failure("losslessCst", case, check_cst(case), json, &mut failures);
    }
    for case in &suite.surface_ast_cases {
        record_failure(
            "surfaceAst",
            case,
            check_surface_ast(case),
            json,
            &mut failures,
        );
    }
    for case in &suite.diagnostics_cases {
        record_failure(
            "diagnostics",
            case,
            check_diagnostics_json(case),
            json,
            &mut failures,
        );
    }
    for case in &suite.semantic_diagnostics_cases {
        record_failure(
            "semanticDiagnostics",
            case,
            check_semantic_diagnostics_json(case),
            json,
            &mut failures,
        );
    }
    for case in &suite.analysis_cases {
        record_failure(
            "analysis",
            case,
            check_analysis_json(case),
            json,
            &mut failures,
        );
    }
    for case in &suite.interface_cases {
        record_failure(
            "moduleInterface",
            case,
            check_interface_json(case),
            json,
            &mut failures,
        );
    }
    for case in &suite.resolved_ast_cases {
        record_failure(
            "resolvedAst",
            case,
            check_resolved_ast_json(case),
            json,
            &mut failures,
        );
    }
    for case in &suite.typed_hir_cases {
        record_failure(
            "typedHir",
            case,
            check_typed_hir_json(case),
            json,
            &mut failures,
        );
    }
    for case in &suite.typed_interface_cases {
        record_failure(
            "typedInterface",
            case,
            check_typed_interface_json(case),
            json,
            &mut failures,
        );
    }
    for case in &suite.core_ir_cases {
        record_failure(
            "coreIr",
            case,
            check_core_ir_json(case),
            json,
            &mut failures,
        );
    }
    for case in &suite.typescript_ir_cases {
        record_failure(
            "typescriptIr",
            case,
            check_typescript_ir_json(&root, case),
            json,
            &mut failures,
        );
    }
    for case in &suite.generated_module_cases {
        record_failure(
            "generatedModule",
            case,
            check_generated_module(&root, case),
            json,
            &mut failures,
        );
    }
    for case in &suite.project_compile_cases {
        record_failure(
            "projectCompile",
            case,
            check_project_compile_case(&root, case),
            json,
            &mut failures,
        );
    }
    for case in &suite.project_execution_cases {
        record_failure(
            "projectExecution",
            case,
            check_project_execution_case(&root, case),
            json,
            &mut failures,
        );
    }
    for case in &suite.execution_cases {
        record_failure(
            "execution",
            case,
            check_execution_case(&root, case),
            json,
            &mut failures,
        );
    }
    for case in &suite.provider_contract_cases {
        record_failure(
            "providerContract",
            case,
            check_provider_contract_case(case),
            json,
            &mut failures,
        );
    }
    for case in &suite.provider_conformance_profile_cases {
        record_failure(
            "providerConformanceProfile",
            case,
            check_provider_conformance_profile_case(&root, case),
            json,
            &mut failures,
        );
    }
    for case in &suite.provider_compatibility_cases {
        record_failure(
            "providerCompatibility",
            case,
            check_provider_compatibility_case(case),
            json,
            &mut failures,
        );
    }
    for case in &suite.provider_design_validation_cases {
        record_failure(
            "providerDesignValidation",
            case,
            check_provider_design_validation_case(case),
            json,
            &mut failures,
        );
    }
    for case in &suite.provider_lifecycle_cases {
        record_failure(
            "providerLifecycle",
            case,
            check_provider_lifecycle_case(case),
            json,
            &mut failures,
        );
    }
    for case in &suite.provider_manifest_cases {
        record_failure(
            "providerManifest",
            case,
            check_provider_manifest_case(case),
            json,
            &mut failures,
        );
    }
    for case in &suite.provider_stream_cases {
        record_failure(
            "providerStream",
            case,
            check_provider_stream_case(case),
            json,
            &mut failures,
        );
    }
    for case in &suite.provider_rust_abi_cases {
        record_failure(
            "providerRustAbi",
            case,
            check_provider_rust_abi_case(case),
            json,
            &mut failures,
        );
    }
    for case in &suite.provider_typescript_abi_cases {
        record_failure(
            "providerTypescriptAbi",
            case,
            check_provider_typescript_abi_case(case),
            json,
            &mut failures,
        );
    }
    for case in &suite.runtime_abi_cases {
        record_failure(
            "runtimeAbi",
            case,
            check_runtime_abi_case(&root, case),
            json,
            &mut failures,
        );
    }
    for case in &suite.standard_library_cases {
        record_failure(
            "standardLibrary",
            case,
            check_standard_library_case(case),
            json,
            &mut failures,
        );
    }

    if json {
        print_run_json(&suite, &failures);
    }
    if !failures.is_empty() {
        std::process::exit(1);
    }
    if !json {
        print_success_text(&suite, only.is_some());
    }
}

fn record_failure(
    kind: &'static str,
    case: &Path,
    result: Result<(), String>,
    json: bool,
    failures: &mut Vec<Failure>,
) {
    if let Err(error) = result {
        if !json {
            eprintln!("{}: {error}", case.display());
        }
        failures.push(Failure {
            kind,
            case: case.to_path_buf(),
            error,
        });
    }
}
