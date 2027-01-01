use crate::typed::{analyze_pure_function, TypedResolution};
use seseragi_syntax::{
    lex, parse_diagnostics, Diagnostic, DiagnosticArtifact, SurfaceDecl, SurfaceImplMember, Token,
};

mod aliases;
mod array;
mod conditional;
mod derived;
mod effect;
mod expression_annotation;
mod field_separator;
mod foreign_boundary;
mod function_body;
mod impl_blocks;
mod inference;
#[cfg(test)]
mod instance_method_tests;
mod instance_search;
mod let_binding;
mod match_arms;
mod match_expression;
mod monad_do;
mod pure_call;
mod range;
mod record;
mod recursive_effect;
mod resolution;
mod todo;
mod top_level_initialization;
mod traits;
mod type_difference;
pub(crate) mod type_labels;
mod web_html;

pub(crate) use aliases::{private_type_origins, EnvironmentParameters, TypeArityMismatches};

pub fn semantic_diagnostics(source_name: impl Into<String>, source: &str) -> DiagnosticArtifact {
    let source_name = source_name.into();
    let artifact = parse_diagnostics(source_name.clone(), source);
    if !artifact.diagnostics.is_empty() {
        return artifact;
    }

    let resolved = crate::resolve_module(source_name, source);
    semantic_diagnostics_from_resolved(artifact, &resolved, source)
}

pub(crate) fn semantic_diagnostics_from_resolved(
    mut artifact: DiagnosticArtifact,
    resolved: &crate::ResolvedModule,
    source: &str,
) -> DiagnosticArtifact {
    let has_effect_functions = resolved
        .declarations
        .iter()
        .any(|declaration| matches!(declaration, SurfaceDecl::EffectFn { .. }));
    let tokens = if has_effect_functions {
        lex(artifact.source.clone(), source).tokens
    } else {
        Vec::new()
    };
    let resolution = TypedResolution::new(resolved);
    let scope = type_labels::TypeScope::new(resolved);
    let mut diagnostics = Vec::new();

    for declaration in &resolved.declarations {
        collect_decl_diagnostics(declaration, &tokens, &resolution, &scope, &mut diagnostics);
        web_html::collect_html_diagnostics(declaration, &resolution, &mut diagnostics);
    }
    traits::collect_trait_diagnostics(resolved, &resolution, &mut diagnostics);
    impl_blocks::collect_impl_diagnostics(resolved, &resolution, &mut diagnostics);
    foreign_boundary::collect_foreign_boundary_diagnostics(resolved, &resolution, &mut diagnostics);
    aliases::collect_alias_diagnostics(resolved, &resolution, &mut diagnostics);
    todo::collect_todo_diagnostics(resolved, &mut diagnostics);
    top_level_initialization::collect_top_level_initialization_diagnostics(
        resolved,
        &resolution,
        &mut diagnostics,
    );
    recursive_effect::explain_missing_results(resolved, &mut diagnostics);
    let unresolved_types = resolution::unresolved_type_names(resolved);
    if !unresolved_types.is_empty() {
        diagnostics.retain(|diagnostic| {
            !resolution::follows_from_unresolved_type(resolved, diagnostic, &unresolved_types)
        });
    }
    // Before name resolution: a type written as an annotation is not an
    // unresolved value name.
    expression_annotation::guide_expression_annotations(&mut diagnostics, resolved, source);
    resolution::collect_resolution_diagnostics(
        resolved,
        source,
        &scope.undetermined,
        &mut diagnostics,
    );
    expression_annotation::guide_module_type_annotations(&mut diagnostics, source);
    let html_missing_prop_ranges = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.message_key == "web.html.missing-required-prop")
        .map(|diagnostic| diagnostic.primary)
        .collect::<Vec<_>>();
    diagnostics.retain(|diagnostic| {
        diagnostic.message_key != "call.argument-type-mismatch"
            || !html_missing_prop_ranges
                .iter()
                .any(|primary| *primary == diagnostic.primary)
    });
    let primary_diagnostics = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.message_key != "expression.invalid")
        .map(|diagnostic| diagnostic.primary)
        .collect::<Vec<_>>();
    diagnostics.retain(|diagnostic| {
        diagnostic.message_key != "expression.invalid"
            || !primary_diagnostics.iter().any(|primary| {
                diagnostic.primary.start <= primary.end && primary.start <= diagnostic.primary.end
            })
    });
    // An `operator` in an `impl` is also checked as an instance, which finds the
    // same errors again.
    let mut written = Vec::<Diagnostic>::new();
    diagnostics.retain(|diagnostic| {
        let first = !written.contains(diagnostic);
        if first {
            written.push(diagnostic.clone());
        }
        first
    });
    scope
        .undetermined
        .remove_derived(resolved, &mut diagnostics);
    field_separator::guide_field_separators(&mut diagnostics, source);
    match_arms::lay_out_arms(&mut diagnostics, source);
    instance_search::explain_missing_instances(&mut diagnostics, &scope, &resolution);

    seseragi_syntax::order_by_source_position(&mut diagnostics);
    artifact.diagnostics = diagnostics;
    artifact
}

fn collect_decl_diagnostics(
    declaration: &SurfaceDecl,
    tokens: &[Token],
    resolution: &TypedResolution<'_>,
    scope: &type_labels::TypeScope,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if let SurfaceDecl::Let {
        pattern,
        type_ref,
        body,
        span,
        ..
    } = declaration
    {
        let_binding::collect_let_binding_diagnostics(
            pattern,
            type_ref.as_ref(),
            body.as_ref(),
            *span,
            resolution,
            scope,
            diagnostics,
        );
        return;
    }

    if let SurfaceDecl::Fn {
        constraints,
        parameters,
        return_type,
        body,
        span,
        ..
    } = declaration
    {
        let scoped_evidence = crate::typed::scoped_call_evidence(constraints, resolution);
        collect_pure_body_diagnostics(
            body.as_ref(),
            parameters,
            return_type,
            *span,
            resolution,
            &scoped_evidence,
            scope,
            diagnostics,
        );
        return;
    }

    if let SurfaceDecl::Operator {
        constraints,
        parameters,
        return_type,
        body,
        span,
        ..
    } = declaration
    {
        let scoped_evidence = crate::typed::scoped_call_evidence(constraints, resolution);
        collect_pure_body_diagnostics(
            body.as_ref(),
            parameters,
            return_type,
            *span,
            resolution,
            &scoped_evidence,
            scope,
            diagnostics,
        );
        return;
    }

    if let SurfaceDecl::Instance {
        trait_name_span,
        arguments,
        constraints,
        methods,
        ..
    } = declaration
    {
        let typed_arguments = arguments
            .iter()
            .map(|argument| crate::typed::typed_type_from_type_ref(resolution.resolved(), argument))
            .collect::<Vec<_>>();
        let supertraits = crate::typed::direct_supertrait_constraints(
            *trait_name_span,
            &typed_arguments,
            resolution,
        );
        let mut scoped_evidence =
            crate::typed::scoped_resolved_call_evidence(&supertraits, resolution, 0);
        scoped_evidence.extend(crate::typed::scoped_call_evidence_from(
            constraints,
            resolution,
            supertraits.len(),
        ));
        for method in methods {
            let mut method_evidence = scoped_evidence.clone();
            let next_evidence_index = method_evidence
                .iter()
                .map(|evidence| evidence.index())
                .max()
                .map_or(0, |index| index + 1);
            method_evidence.extend(crate::typed::scoped_call_evidence_from(
                &method.constraints,
                resolution,
                next_evidence_index,
            ));
            collect_pure_body_diagnostics(
                method.body.as_ref(),
                &method.parameters,
                &method.return_type,
                method.span,
                resolution,
                &method_evidence,
                scope,
                diagnostics,
            );
        }
        return;
    }

    if let SurfaceDecl::Impl {
        constraints,
        members,
        ..
    } = declaration
    {
        for member in members {
            let SurfaceImplMember::Method { method, .. } = member else {
                continue;
            };
            let mut scoped_evidence = crate::typed::scoped_call_evidence(constraints, resolution);
            scoped_evidence.extend(crate::typed::scoped_call_evidence_from(
                &method.constraints,
                resolution,
                scoped_evidence.len(),
            ));
            collect_pure_body_diagnostics(
                method.body.as_ref(),
                &method.parameters,
                &method.return_type,
                method.span,
                resolution,
                &scoped_evidence,
                scope,
                diagnostics,
            );
        }
        return;
    }

    effect::collect_effect_fn_diagnostics(declaration, tokens, resolution, scope, diagnostics);
}

fn collect_pure_body_diagnostics(
    body: Option<&seseragi_syntax::SurfaceExpr>,
    parameters: &[seseragi_syntax::SurfaceParameter],
    return_type: &seseragi_syntax::TypeRef,
    span: seseragi_syntax::ByteSpan,
    resolution: &TypedResolution<'_>,
    scoped_evidence: &[crate::typed::ScopedCallEvidence],
    scope: &type_labels::TypeScope,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let analysis =
        analyze_pure_function(body, parameters, return_type, resolution, scoped_evidence);
    array::collect_array_diagnostic(analysis.array_issue.as_ref(), span, scope, diagnostics);
    record::collect_record_diagnostic(analysis.record_issue.as_ref(), span, scope, diagnostics);
    range::collect_range_diagnostic(analysis.range_issue.as_ref(), span, scope, diagnostics);
    conditional::collect_conditional_diagnostics(
        analysis.conditional_issue.as_ref(),
        span,
        scope,
        diagnostics,
    );
    function_body::collect_function_body_diagnostics(
        analysis.function_body_issue.as_ref(),
        span,
        scope,
        diagnostics,
    );
    pure_call::collect_pure_function_diagnostics(&analysis, span, scope, diagnostics);
    monad_do::collect_monad_do_diagnostic(
        analysis.monad_do_issue.as_ref(),
        span,
        scope,
        diagnostics,
    );
    match_expression::collect_match_diagnostics(&analysis.match_issues, scope, diagnostics);
}

#[cfg(test)]
mod tests {
    use super::*;
    use seseragi_syntax::ByteRange;

    #[test]
    fn accepts_task_alias_nested_in_a_generic_constructor_result() {
        let diagnostics = semantic_diagnostics(
            "artifact/nested-task-alias/main.ssrg",
            "type EventAction<A> =\n  | Dispatch A\n\nfn run unit: Unit -> EventAction<Task<Unit>> =\n  Dispatch (pure ())\n",
        );

        assert!(diagnostics.diagnostics.is_empty(), "{diagnostics:#?}");
    }

    #[test]
    fn reports_compact_effect_body_that_is_not_effect() {
        let diagnostics = semantic_diagnostics(
            "artifact/effect-compact-not-effect/main.ssrg",
            "pub effect fn greet name: String = name\n",
        );
        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].id, "d1");
        assert_eq!(diagnostics.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "effect.compact-body-not-effect"
        );
        assert_eq!(
            diagnostics.diagnostics[0].primary,
            ByteRange { start: 35, end: 39 }
        );
        assert_eq!(diagnostics.diagnostics[0].related.len(), 1);
        assert_eq!(
            diagnostics.diagnostics[0].related[0].primary,
            ByteRange { start: 0, end: 39 }
        );
    }

    #[test]
    fn reports_a_non_effectful_for_body() {
        let diagnostics = semantic_diagnostics(
            "artifact/effectful-for-body/main.ssrg",
            "pub effect fn main = for value <- [1] { value }\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "for.body-not-effect"
        );
    }

    #[test]
    fn reports_an_effectful_for_body_that_does_not_produce_unit() {
        let diagnostics = semantic_diagnostics(
            "artifact/effectful-for-success/main.ssrg",
            "pub effect fn main = for value <- [1] { succeed value }\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-T0101");
        assert_eq!(diagnostics.diagnostics[0].message_key, "for.body-not-unit");
    }

    #[test]
    fn reports_a_refutable_effectful_for_pattern() {
        let diagnostics = semantic_diagnostics(
            "artifact/effectful-for-pattern/main.ssrg",
            "pub effect fn main = for True <- [True] { println \"matched\" }\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "for.refutable-pattern"
        );
    }

    #[test]
    fn reports_unknown_compact_do_statement() {
        let diagnostics = semantic_diagnostics(
            "artifact/effect-compact-do-not-effect/main.ssrg",
            "pub effect fn greet =\n  do { name }\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-N0001");
        assert_eq!(
            diagnostics.diagnostics[0].primary,
            ByteRange { start: 29, end: 33 }
        );
    }

    #[test]
    fn reports_unknown_compact_do_statement_after_known_statement() {
        let diagnostics = semantic_diagnostics(
            "artifact/effect-compact-do-late-not-effect/main.ssrg",
            "pub effect fn greet =\n  do { println \"hello\"; name }\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-N0001");
        assert_eq!(
            diagnostics.diagnostics[0].primary,
            ByteRange { start: 46, end: 50 }
        );
    }

    #[test]
    fn reports_contract_clause_in_compact_effect_fn() {
        let diagnostics = semantic_diagnostics(
            "artifact/effect-compact-with-clause/main.ssrg",
            "pub effect fn main with Console =\n  println \"hello\"\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-P0001");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "effect.compact-contract-clause"
        );
        assert_eq!(
            diagnostics.diagnostics[0].primary,
            ByteRange { start: 19, end: 23 }
        );
        assert_eq!(
            diagnostics.diagnostics[0].related[0].primary,
            ByteRange { start: 0, end: 51 }
        );
    }

    #[test]
    fn reports_do_bind_without_final_monadic_expression() {
        let diagnostics = semantic_diagnostics(
            "artifact/effect-compact-do-bind/main.ssrg",
            "pub effect fn main =\n  do { line <- readLine () }\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-P0001");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "effect.do-missing-final-expression"
        );
    }

    #[test]
    fn accepts_do_bind_followed_by_final_monadic_expression() {
        let diagnostics = semantic_diagnostics(
            "artifact/effect-compact-do-bind-result/main.ssrg",
            "pub effect fn main =\n  do {\n    line <- readLine ()\n    succeed ()\n  }\n",
        );

        assert!(diagnostics.diagnostics.is_empty());
    }

    #[test]
    fn reports_multiple_non_never_failures_in_compact_effect() {
        let diagnostics = semantic_diagnostics(
            "artifact/effect-compact-failure-conflict/main.ssrg",
            "pub effect fn main =\n  do { readLine (); println \"done\" }\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-E0001");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "effect.compact-failure-conflict"
        );
        assert_eq!(diagnostics.diagnostics[0].related.len(), 2);
        // The first related entry labels the primary span, the later call.
        assert_eq!(
            diagnostics.diagnostics[0].related[0].message,
            "operation can fail with ConsoleError"
        );
        assert_eq!(
            diagnostics.diagnostics[0].related[1].message,
            "operation can fail with StdinError"
        );
    }

    #[test]
    fn reports_explicit_effect_failure_mismatches_at_the_declared_type() {
        let source = "pub effect fn main -> Unit\nwith Stdin, Console\nfails String =\n  do { readLine (); println \"done\" }\n";
        let diagnostics = semantic_diagnostics(
            "artifact/effect-explicit-failure-mismatch/main.ssrg",
            source,
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        let diagnostic = &diagnostics.diagnostics[0];
        assert_eq!(diagnostic.code, "SES-E0001");
        assert_eq!(diagnostic.message_key, "effect.explicit-failure-mismatch");
        let failure_start = source.find("String").unwrap();
        assert_eq!(
            diagnostic.primary,
            ByteRange {
                start: failure_start,
                end: failure_start + "String".len(),
            }
        );
        assert_eq!(diagnostic.related.len(), 3);
        assert_eq!(
            diagnostic.related[0].message,
            "declared failure type is String"
        );
        assert_eq!(
            diagnostic.related[1].message,
            "operation can fail with StdinError"
        );
        assert_eq!(
            diagnostic.related[2].message,
            "operation can fail with ConsoleError"
        );
        let difference = diagnostic
            .type_difference
            .as_ref()
            .expect("failure mismatch keeps structured type data");
        assert_eq!(difference.expected_type, "String");
        assert_eq!(difference.actual_type, "StdinError");
    }

    #[test]
    fn reports_explicit_effect_success_mismatches_at_the_declared_type() {
        let source = "effect fn main -> String\nfails Never =\n  succeed 1\n";
        let diagnostics = semantic_diagnostics(
            "artifact/effect-explicit-success-mismatch/main.ssrg",
            source,
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        let diagnostic = &diagnostics.diagnostics[0];
        assert_eq!(diagnostic.code, "SES-E0001");
        assert_eq!(diagnostic.message_key, "effect.explicit-success-mismatch");
        assert_eq!(
            diagnostic.related[0].message,
            "declared success type is String"
        );
        assert_eq!(diagnostic.related[1].message, "body succeeds with Int");
        let difference = diagnostic
            .type_difference
            .as_ref()
            .expect("success mismatch keeps structured type data");
        assert_eq!(difference.expected_type, "String");
        assert_eq!(difference.actual_type, "Int");
    }

    #[test]
    fn reports_missing_and_conflicting_explicit_environment_requirements() {
        let missing = semantic_diagnostics(
            "artifact/effect-explicit-environment-missing/main.ssrg",
            "effect fn main -> Unit\nfails ConsoleError =\n  println \"hello\"\n",
        );
        assert_eq!(missing.diagnostics.len(), 1);
        assert_eq!(
            missing.diagnostics[0].message_key,
            "effect.explicit-environment-mismatch"
        );
        assert_eq!(
            missing.diagnostics[0].related[1].message,
            "operation requires environment { console: Console }"
        );

        let conflicting = semantic_diagnostics(
            "artifact/effect-explicit-environment-conflict/main.ssrg",
            "effect fn first -> Unit\nwith service: Console\nfails Never =\n  succeed ()\n\neffect fn second -> Unit\nwith service: Stdin\nfails Never =\n  succeed ()\n\neffect fn main -> Unit\nwith service: Console\nfails Never =\n  do { first (); second () }\n",
        );
        assert_eq!(conflicting.diagnostics.len(), 1);
        assert_eq!(
            conflicting.diagnostics[0].message_key,
            "effect.explicit-environment-mismatch"
        );
        assert_eq!(conflicting.diagnostics[0].related.len(), 2);
        assert!(conflicting.diagnostics[0].related[1]
            .message
            .contains("service: Stdin"));
    }

    #[test]
    fn accepts_explicit_failure_aliases_and_never_widening() {
        let source = "type SourceError = | Source\ntype AppError = | Wrapped SourceError\nalias Failure = AppError\n\neffect fn mapped -> Never\nfails Failure =\n  mapError Wrapped (fail Source)\n\neffect fn infallible -> Unit\nfails AppError =\n  succeed ()\n\neffect fn generic<E> error: E -> Never\nfails E =\n  fail error\n";
        let diagnostics = semantic_diagnostics(
            "artifact/effect-explicit-failure-positive/main.ssrg",
            source,
        );

        assert!(
            diagnostics.diagnostics.is_empty(),
            "{:#?}",
            diagnostics.diagnostics
        );
    }

    #[test]
    fn accepts_canonical_explicit_success_types() {
        let source = r#"alias Text = String

type Box<A> = | Box A

effect fn aliased -> Text
fails Never =
  succeed "ok"

effect fn parameterized -> Box<String>
fails Never =
  succeed (Box "ok")

"#;
        let diagnostics = semantic_diagnostics(
            "artifact/effect-explicit-success-positive/main.ssrg",
            source,
        );

        assert!(diagnostics.diagnostics.is_empty(), "{diagnostics:#?}");
    }

    #[test]
    fn compares_parameterized_local_failures_by_canonical_identity() {
        let accepted = semantic_diagnostics(
            "artifact/effect-explicit-parameterized-positive/main.ssrg",
            "type Failure<A> = | Failed A\n\neffect fn main -> Never\nfails Failure<String> =\n  fail (Failed \"bad\")\n",
        );
        assert!(accepted.diagnostics.is_empty());

        let rejected = semantic_diagnostics(
            "artifact/effect-explicit-parameterized-negative/main.ssrg",
            "type Failure<A> = | Failed A\n\neffect fn main -> Never\nfails Failure<Int> =\n  fail (Failed \"bad\")\n",
        );
        assert_eq!(rejected.diagnostics.len(), 1);
        assert_eq!(
            rejected.diagnostics[0].message_key,
            "effect.explicit-failure-mismatch"
        );
    }

    #[test]
    fn treats_an_omitted_explicit_failure_as_never() {
        let diagnostics = semantic_diagnostics(
            "artifact/effect-explicit-implicit-never/main.ssrg",
            "effect fn main -> Never =\n  fail \"unexpected\"\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "effect.explicit-failure-mismatch"
        );
        let difference = diagnostics.diagnostics[0]
            .type_difference
            .as_ref()
            .expect("implicit Never mismatch keeps structured types");
        assert_eq!(difference.expected_type, "Never");
        assert_eq!(difference.actual_type, "String");
    }

    #[test]
    fn reports_unresolved_name_in_pure_function_body() {
        let diagnostics = semantic_diagnostics(
            "artifact/unknown-pure-name/main.ssrg",
            "pub fn useMissing value: Int -> Int = missing\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-N0001");
        assert_eq!(diagnostics.diagnostics[0].message_key, "name.unresolved");
        assert_eq!(
            diagnostics.diagnostics[0].primary,
            ByteRange { start: 38, end: 45 }
        );
    }

    #[test]
    fn accepts_top_level_binding_in_pure_function_body() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-binding/main.ssrg",
            "pub let answer: Int = 42\npub fn answerValue unit: Unit -> Int = answer\n",
        );

        assert!(diagnostics.diagnostics.is_empty());
    }

    #[test]
    fn rejects_a_direct_forward_top_level_value_reference() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-forward-value/main.ssrg",
            "let first: Int = second\nlet second: Int = 42\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-N0201");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "module.initialization-order"
        );
        assert_eq!(
            diagnostics.diagnostics[0].primary,
            ByteRange { start: 17, end: 23 }
        );
    }

    #[test]
    fn rejects_a_top_level_initializer_cycle_through_a_function() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-function-cycle/main.ssrg",
            "fn read unit: Unit -> Int = value\nlet value: Int = read ()\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-N0201");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "module.initialization-cycle"
        );
        assert!(diagnostics.diagnostics[0]
            .related
            .iter()
            .any(|related| related.message == "value is not initialized before this call"));
    }

    #[test]
    fn rejects_a_transitive_top_level_initializer_cycle_through_functions() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-transitive-function-cycle/main.ssrg",
            "fn outer unit: Unit -> Int = inner ()\n\
             fn inner unit: Unit -> Int = value\n\
             let value: Int = outer ()\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-N0201");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "module.initialization-cycle"
        );
    }

    #[test]
    fn rejects_a_top_level_initializer_cycle_through_an_immediately_invoked_lambda() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-immediate-lambda-cycle/main.ssrg",
            "let value: Int = (\\unit: Unit -> later) ()\nlet later: Int = 42\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1, "{diagnostics:#?}");
        assert_eq!(diagnostics.diagnostics[0].code, "SES-N0201");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "module.initialization-order"
        );
    }

    #[test]
    fn rejects_a_top_level_initializer_cycle_through_a_local_function() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-local-function-cycle/main.ssrg",
            "let value: Int = {\n  fn read unit: Unit -> Int = later\n  read ()\n}\nlet later: Int = 42\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1, "{diagnostics:#?}");
        assert_eq!(diagnostics.diagnostics[0].code, "SES-N0201");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "module.initialization-order"
        );
    }

    #[test]
    fn rejects_a_top_level_initializer_cycle_through_a_callable_alias() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-callable-alias-cycle/main.ssrg",
            "fn read unit: Unit -> Int = later\n\
             let callback = read\n\
             let value: Int = callback ()\n\
             let later: Int = 42\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1, "{diagnostics:#?}");
        assert_eq!(diagnostics.diagnostics[0].code, "SES-N0201");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "module.initialization-order"
        );
    }

    #[test]
    fn rejects_a_top_level_initializer_cycle_through_a_higher_order_argument() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-higher-order-argument-cycle/main.ssrg",
            "fn invoke callback: (Unit -> Int) -> Int = callback ()\n\
             fn read unit: Unit -> Int = later\n\
             let value: Int = invoke read\n\
             let later: Int = 42\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1, "{diagnostics:#?}");
        assert_eq!(diagnostics.diagnostics[0].code, "SES-N0201");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "module.initialization-order"
        );
    }

    #[test]
    fn rejects_a_top_level_initializer_cycle_through_a_higher_order_return() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-higher-order-return-cycle/main.ssrg",
            "fn choose unit: Unit -> (Unit -> Int) = read\n\
             fn read unit: Unit -> Int = later\n\
             let callback = choose ()\n\
             let value: Int = callback ()\n\
             let later: Int = 42\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1, "{diagnostics:#?}");
        assert_eq!(diagnostics.diagnostics[0].code, "SES-N0201");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "module.initialization-order"
        );
    }

    #[test]
    fn rejects_a_top_level_initializer_cycle_through_an_inherent_method() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-inherent-method-cycle/main.ssrg",
            "struct Box { value: Int }\n\
             impl Box {\n\
               fn read self: Box -> Int = later\n\
             }\n\
             let box = Box { value: 0 }\n\
             let value: Int = box.read\n\
             let later: Int = 42\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1, "{diagnostics:#?}");
        assert_eq!(diagnostics.diagnostics[0].code, "SES-N0201");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "module.initialization-order"
        );
    }

    #[test]
    fn rejects_a_top_level_initializer_cycle_through_a_qualified_type_method() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-qualified-type-method-cycle/main.ssrg",
            "struct Box { value: Int }\n\
             impl Box {\n\
               fn read self: Box -> Int = later\n\
             }\n\
             let box = Box { value: 0 }\n\
             let value: Int = Box.read box\n\
             let later: Int = 42\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1, "{diagnostics:#?}");
        assert_eq!(diagnostics.diagnostics[0].code, "SES-N0201");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "module.initialization-order"
        );
    }

    #[test]
    fn rejects_a_top_level_initializer_cycle_through_a_dictionary_method() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-dictionary-method-cycle/main.ssrg",
            "type Token = | Token\n\
             trait Read<A> { fn read value: A -> Int }\n\
             instance Read<Token> {\n\
               fn read value: Token -> Int = later\n\
             }\n\
             let token = Token\n\
             let value: Int = read token\n\
             let later: Int = 42\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1, "{diagnostics:#?}");
        assert_eq!(diagnostics.diagnostics[0].code, "SES-N0201");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "module.initialization-order"
        );
    }

    #[test]
    fn reports_one_initializer_diagnostic_for_a_destructuring_declaration() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-destructuring-cycle/main.ssrg",
            "fn read unit: Unit -> Int = later\n\
             let (left, right) = (read (), 0)\n\
             let later: Int = 42\n",
        );

        let initialization_diagnostics = diagnostics
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "SES-N0201")
            .count();
        assert_eq!(initialization_diagnostics, 1, "{diagnostics:#?}");
    }

    #[test]
    fn allows_a_lambda_to_capture_a_later_value_when_not_called_during_initialization() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-delayed-lambda/main.ssrg",
            "let callback = \\unit: Unit -> later\nlet later: Int = 42\n",
        );

        assert!(diagnostics.diagnostics.is_empty(), "{diagnostics:#?}");
    }

    #[test]
    fn allows_a_higher_order_callback_to_capture_a_later_value_when_not_called() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-delayed-higher-order-callback/main.ssrg",
            "fn keep callback: (Unit -> Int) -> (Unit -> Int) = callback\n\
             fn read unit: Unit -> Int = later\n\
             let callback = keep read\n\
             let later: Int = 42\n",
        );

        assert!(diagnostics.diagnostics.is_empty(), "{diagnostics:#?}");
    }

    #[test]
    fn allows_initializers_to_call_functions_that_read_earlier_values() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-acyclic-function-chain/main.ssrg",
            "let base: Int = 41\n\
             fn addOne unit: Unit -> Int = base + 1\n\
             let answer: Int = addOne ()\n\
             let copied: Int = answer\n",
        );

        assert!(diagnostics.diagnostics.is_empty(), "{diagnostics:#?}");
    }

    #[test]
    fn allows_a_function_body_to_read_a_later_value_when_not_called_during_initialization() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-delayed-value/main.ssrg",
            "fn read unit: Unit -> Int = value\n\
             let value: Int = 42\n\
             pub fn main unit: Unit -> Int = read ()\n",
        );

        assert!(diagnostics.diagnostics.is_empty(), "{diagnostics:#?}");
    }

    #[test]
    fn accepts_concrete_generic_call_results_in_unannotated_top_level_bindings() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-call-inference/main.ssrg",
            "fn addMaybe left: Maybe<Int> -> right: Maybe<Int> -> Maybe<Int> =\n\
               do { a <- left; b <- right; pure (a + b) }\n\
             fn wrap<A> value: A -> Maybe<A> = Just value\n\
             let success = addMaybe (Just 20) (Just 22)\n\
             let stopped = addMaybe (Just 20) Nothing\n\
             let wrapped = wrap 42\n\
             pub effect fn main = do {\n\
               debug success |> println\n\
               debug stopped |> println\n\
               debug wrapped |> println\n\
             }\n",
        );

        assert!(
            diagnostics.diagnostics.is_empty(),
            "concrete call results must reach later trait selection: {diagnostics:#?}"
        );
    }

    #[test]
    fn reports_the_concrete_top_level_call_result_when_an_instance_is_missing() {
        let diagnostics = semantic_diagnostics(
            "artifact/top-level-call-missing-instance/main.ssrg",
            "fn wrapEffect unit: Unit -> Effect<{}, Never, Unit> = pure ()\n\
             let effectValue = wrapEffect ()\n\
             pub fn render unit: Unit -> String = debug effectValue\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].message_key, "instance.missing");
        assert_eq!(
            diagnostics.diagnostics[0].related[0].message,
            "no Debug<Effect<{}, Never, Unit>> instance matches the inferred call arguments"
        );
    }

    #[test]
    fn reports_function_value_return_type_mismatch_instead_of_arity() {
        let diagnostics = semantic_diagnostics(
            "artifact/function-value-reference/main.ssrg",
            "fn source unit: Unit -> Int = 1\nfn proxy unit: Unit -> Int = source\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "function.return-type-mismatch"
        );
        assert_eq!(
            diagnostics.diagnostics[0].primary,
            ByteRange { start: 61, end: 67 }
        );
    }

    #[test]
    fn accepts_saturated_top_level_pure_function_call() {
        let diagnostics = semantic_diagnostics(
            "artifact/pure-call-diagnostics/main.ssrg",
            "fn identity value: Int -> Int = value\nfn use value: Int -> Int = identity value\n",
        );

        assert!(diagnostics.diagnostics.is_empty());
    }

    #[test]
    fn treats_too_few_arguments_as_partial_application() {
        let diagnostics = semantic_diagnostics(
            "artifact/pure-call-too-few/main.ssrg",
            "fn add left: Int -> right: Int -> Int = left + right\nfn use value: Int -> Int = add value\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "function.return-type-mismatch"
        );
        assert_eq!(
            diagnostics.diagnostics[0].related[0].message,
            "declared Int, body produces Int -> Int"
        );
    }

    #[test]
    fn reports_known_function_with_too_many_arguments_as_arity_mismatch() {
        let diagnostics = semantic_diagnostics(
            "artifact/pure-call-too-many/main.ssrg",
            "fn identity value: Int -> Int = value\nfn use value: Int -> Int = identity value 1\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "call.arity-mismatch"
        );
        assert_eq!(
            diagnostics.diagnostics[0].related[0].message,
            "expected 1 argument, received 2"
        );
    }

    #[test]
    fn reports_known_function_argument_type_mismatch() {
        let diagnostics = semantic_diagnostics(
            "artifact/pure-call-type-mismatch/main.ssrg",
            "fn identity value: Int -> Int = value\nfn use unit: Unit -> Int = identity \"wrong\"\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "call.argument-type-mismatch"
        );
        assert_eq!(
            diagnostics.diagnostics[0].related[0].message,
            "argument 1 expected Int, received String"
        );
        assert_ne!(diagnostics.diagnostics[0].message_key, "name.unresolved");
    }

    #[test]
    fn reports_inconsistent_local_generic_arguments_as_a_type_mismatch() {
        let diagnostics = semantic_diagnostics(
            "artifact/generic-call-type-mismatch/main.ssrg",
            "fn same<A> first: A -> second: A -> A = first\nfn invalid unit: Unit -> Int = same 1 \"wrong\"\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "call.argument-type-mismatch"
        );
        assert_eq!(
            diagnostics.diagnostics[0].related[0].message,
            "argument 2 expected Int, received String"
        );
    }

    #[test]
    fn reports_payload_constructor_argument_type_mismatch() {
        let diagnostics = semantic_diagnostics(
            "artifact/constructor-type-mismatch/main.ssrg",
            "type Label = | Present String\nfn invalid unit: Unit -> Label = Present 1\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "call.argument-type-mismatch"
        );
        assert_eq!(
            diagnostics.diagnostics[0].related[0].message,
            "argument 1 expected String, received Int"
        );
    }

    #[test]
    fn uses_the_declared_sum_result_to_check_a_generic_constructor_payload() {
        let diagnostics = semantic_diagnostics(
            "artifact/prelude-constructor-type-mismatch/main.ssrg",
            "type Hand = | Rock\ntype HandInputError = | InvalidHand\nfn invalid unit: Unit -> Either<HandInputError, Hand> = Right \"wrong\"\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "call.argument-type-mismatch"
        );
        assert_eq!(
            diagnostics.diagnostics[0].related[0].message,
            "argument 1 expected Hand, received String"
        );
    }

    #[test]
    fn reports_nullary_constructor_overapplication() {
        let diagnostics = semantic_diagnostics(
            "artifact/constructor-arity/main.ssrg",
            "type Hand = | Rock\nfn invalid unit: Unit -> Hand = Rock ()\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "call.arity-mismatch"
        );
        assert_eq!(
            diagnostics.diagnostics[0].related[0].message,
            "expected 0 arguments, received 1"
        );
    }

    #[test]
    fn reports_only_the_unknown_argument_of_a_known_function() {
        let diagnostics = semantic_diagnostics(
            "artifact/pure-call-unknown-argument/main.ssrg",
            "fn identity value: Int -> Int = value\nfn use unit: Unit -> Int = identity missing\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-N0001");
        assert_eq!(diagnostics.diagnostics[0].message_key, "name.unresolved");
        assert_eq!(
            diagnostics.diagnostics[0].primary,
            ByteRange { start: 74, end: 81 }
        );
    }

    #[test]
    fn accepts_nested_conditional_as_a_typed_call_argument() {
        let diagnostics = semantic_diagnostics(
            "artifact/pure-call-expression-argument/main.ssrg",
            "fn identity value: Int -> Int = value\nfn use unit: Unit -> Int = identity (if True then 1 else 2)\n",
        );

        assert!(diagnostics.diagnostics.is_empty());
    }

    #[test]
    fn reports_non_effect_value_in_explicit_do_bind() {
        let diagnostics = semantic_diagnostics(
            "artifact/invalid-do-bind/main.ssrg",
            "effect fn main -> Unit\nwith Console\nfails ConsoleError =\n  do { ignored <- 1 }\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "effect.bind-value-not-effect"
        );
    }

    #[test]
    fn reports_non_effect_statement_in_explicit_do_block() {
        let diagnostics = semantic_diagnostics(
            "artifact/invalid-explicit-do/main.ssrg",
            "effect fn main -> Unit\nwith Console\nfails ConsoleError =\n  do { 1 }\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "effect.do-statement-not-effect"
        );
    }

    #[test]
    fn accepts_pure_let_before_final_effect_expression() {
        let diagnostics = semantic_diagnostics(
            "artifact/effect-do-pure-let/main.ssrg",
            "effect fn main =\n  do {\n    let message = \"hello\"\n    println message\n  }\n",
        );

        assert!(diagnostics.diagnostics.is_empty());
    }

    #[test]
    fn does_not_treat_shadowed_println_as_a_prelude_effect() {
        let diagnostics = semantic_diagnostics(
            "artifact/effect-shadowed-prelude/main.ssrg",
            "effect fn main =\n  do {\n    let println = \"plain\"\n    println\n  }\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "effect.compact-body-not-effect"
        );
    }

    #[test]
    fn accepts_matching_map_error_constructor() {
        let diagnostics = semantic_diagnostics(
            "artifact/effect-map-error-adt/main.ssrg",
            "type SourceError = | Source\ntype AppError = | Wrapped SourceError\neffect fn main = mapError Wrapped (fail Source)\n",
        );

        assert!(diagnostics.diagnostics.is_empty());
    }

    #[test]
    fn reports_map_error_failure_type_mismatch() {
        let diagnostics = semantic_diagnostics(
            "artifact/effect-map-error-mismatch/main.ssrg",
            "type SourceError = | Source\ntype WrongError = | Wrong\ntype AppError = | Wrapped WrongError\neffect fn main = mapError Wrapped (fail Source)\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-E0001");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "effect.map-error-failure-mismatch"
        );
    }

    #[test]
    fn reports_non_function_map_error_mapper() {
        let diagnostics = semantic_diagnostics(
            "artifact/effect-map-error-mapper/main.ssrg",
            "effect fn main = mapError \"not a mapper\" (fail \"source\")\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "effect.map-error-mapper-not-function"
        );
    }

    #[test]
    fn reports_non_effect_map_error_source() {
        let diagnostics = semantic_diagnostics(
            "artifact/effect-map-error-source/main.ssrg",
            "fn wrap error: String -> String = error\neffect fn main = mapError wrap \"source\"\n",
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "effect.map-error-source-not-effect"
        );
    }
}
