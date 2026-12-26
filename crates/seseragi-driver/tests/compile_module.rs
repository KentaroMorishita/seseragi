use seseragi_driver::{
    compile_linked_module, compile_module, plan_typescript_outputs, CompileInput,
    LinkedCompileError, TypeScriptModuleOutput,
};
use seseragi_lowering::{
    GeneratedModule, TypeScriptFunction, TypeScriptLoweringError, TypeScriptOutputPlan,
};
use seseragi_project::{link_module, ModuleLinkTarget};
use seseragi_semantics::{TypedDecl, TypedModuleInterface};
use seseragi_syntax::parse_unlinked_module_interface;
use std::collections::BTreeMap;

fn with_unicode_header(imports: &str, declarations: &str) -> String {
    format!(
        "import {{ assertUnicodeVersion as $ssrg$assertUnicodeVersion }} from \"@seseragi/runtime/unicode-version\"\n{imports}$ssrg$assertUnicodeVersion({:?})\n\n{declarations}",
        seseragi_syntax::unicode::UNICODE_VERSION
    )
}

fn input<'source>(
    source_name: &'source str,
    module_id: &'source str,
    source: &'source str,
) -> CompileInput<'source> {
    CompileInput::new(source_name, module_id, source)
}

#[test]
fn deferred_allocation_retains_checked_payload_type_arguments() {
    let source = "import * as deferred from \"std/deferred\"\neffect fn fresh<E,A> -> deferred.Deferred<E,A> = deferred.make<E,A> ()\npub effect fn main -> deferred.Deferred<Never,Int> = deferred.make<Never,Int> ()\n";
    for profile in [
        seseragi_driver::BuildProfile::Development,
        seseragi_driver::BuildProfile::Release,
    ] {
        let compiled = compile_module(
            input("deferred.ssrg", "fixture/deferred", source).with_profile(profile),
        )
        .unwrap();
        assert!(
            compiled
                .generated
                .typescript
                .contains("_ssrg_deferred_make<E, A>(undefined)"),
            "{}",
            compiled.generated.typescript
        );
        assert!(
            compiled
                .generated
                .typescript
                .contains("_ssrg_deferred_make<never, number>(undefined)"),
            "{}",
            compiled.generated.typescript
        );
    }
}

#[test]
fn preserves_generic_unit_aliases_and_anonymous_unit_callbacks_through_lowering() {
    for source in [
        include_str!(
            "../../../examples/spec/fixtures/rust-backend/unit-binder-function-values.ssrg"
        ),
        include_str!(
            "../../../examples/spec/fixtures/rust-backend/unit-binder-function-callbacks.ssrg"
        ),
        include_str!(
            "../../../examples/spec/fixtures/rust-backend/unit-binder-function-effects.ssrg"
        ),
    ] {
        for profile in [
            seseragi_driver::BuildProfile::Development,
            seseragi_driver::BuildProfile::Release,
        ] {
            let compiled = compile_module(
                input(
                    "unit-binder-functions.ssrg",
                    "fixture/unit-binder-functions",
                    source,
                )
                .with_profile(profile),
            )
            .expect(
                "checked generic and anonymous Unit identities must survive every shared stage",
            );
            assert!(compiled.diagnostics.diagnostics.is_empty());
        }
    }
}

#[test]
fn recursive_effect_callback_arrays_keep_their_inferred_contract() {
    let source =
        include_str!("../../../examples/spec/fixtures/rust-backend/array-index-effects.ssrg");
    for profile in [
        seseragi_driver::BuildProfile::Development,
        seseragi_driver::BuildProfile::Release,
    ] {
        compile_module(
            input(
                "array-index-effects.ssrg",
                "fixture/array-index-effects",
                source,
            )
            .with_profile(profile),
        )
        .expect("the original callback Ref cycle must compile before native or TS emission");
    }
}

#[test]
fn an_invalid_html_action_is_reported_alike_whatever_the_action_type_is_called() {
    let source = r#"import * as html from "std/web/html"

type Action =
  | Increment

let invalid: html.Html<Action> = html.button { onClick: "Increment", children: "+" }
"#;
    // `std/web/html` calls its own type parameter `Action` too.
    for (name, profile) in ["Action", "Msg"].into_iter().flat_map(|name| {
        [
            seseragi_driver::BuildProfile::Development,
            seseragi_driver::BuildProfile::Release,
        ]
        .map(|profile| (name, profile))
    }) {
        let source = &source.replace("Action", name);
        let error = compile_module(
            input("diagnostic.ssrg", "fixture/tour-click", source).with_profile(profile),
        )
        .expect_err("a String cannot satisfy the declared Html<Action>");
        assert_eq!(error.diagnostics.len(), 1);
        let diagnostic = &error.diagnostics[0];
        assert_eq!(diagnostic.code, "SES-T0101");
        assert_eq!(diagnostic.message_key, "call.argument-type-mismatch");
        assert_eq!(
            diagnostic.primary.start as usize,
            source.find("{ onClick").unwrap()
        );

        let valid = source.replace("onClick: \"Increment\"", "onClick: Increment");
        compile_module(input("valid.ssrg", "fixture/tour-click", &valid).with_profile(profile))
            .expect("the same button with an Action is valid");
    }
}

#[test]
fn either_result_context_still_rejects_a_wrong_right_payload() {
    let source = r#"struct ErrorInfo { message: String }

fn tagError value: Either<String, Int> -> Either<ErrorInfo, Int> = match value {
  Left message -> Left (ErrorInfo { message })
  Right number -> Right (ErrorInfo { message: "wrong" })
}

pub effect fn main = println "Either"
"#;
    for profile in [
        seseragi_driver::BuildProfile::Development,
        seseragi_driver::BuildProfile::Release,
    ] {
        let error = compile_module(
            input("diagnostic.ssrg", "fixture/tour-either", source).with_profile(profile),
        )
        .expect_err("ErrorInfo cannot be the Right payload declared as Int");
        assert_eq!(error.diagnostics.len(), 1);
        assert_eq!(error.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            error.diagnostics[0].message_key,
            "call.argument-type-mismatch"
        );
        let valid = source.replace("Right (ErrorInfo { message: \"wrong\" })", "Right number");
        compile_module(input("valid.ssrg", "fixture/tour-either", &valid).with_profile(profile))
            .expect("the declared Int payload remains valid");
    }
}

#[test]
fn compiles_a_valid_module_through_every_owned_stage() {
    let compiled = compile_module(input(
        "artifact/driver-basic/main.ssrg",
        "artifact/driver-basic",
        "pub let answer: Int = 42\n",
    ))
    .expect("valid module should compile");

    assert!(compiled.diagnostics.diagnostics.is_empty());
    assert_eq!(compiled.typed_hir.stage, "typed-hir");
    assert_eq!(compiled.typed_interface.stage, "typed-interface");
    assert_eq!(compiled.core_ir.stage, "core-ir");
    assert_eq!(compiled.typescript_ir.stage, "typescript-ir");
    assert_eq!(compiled.generated.metadata.module, "artifact/driver-basic");
    assert_eq!(compiled.generated.metadata.exports, vec!["answer"]);
    assert_eq!(
        compiled.generated.typescript,
        with_unicode_header("", "export const answer: number = 42;\n")
    );
}

#[test]
fn compiles_lesson_16_through_structured_concurrency_runtime_surfaces() {
    const SOURCE: &str = include_str!("../../../examples/spec/lessons/16-concurrency.ssrg");
    let compiled = compile_module(input(
        "examples/spec/lessons/16-concurrency.ssrg",
        "examples/spec/lessons/16-concurrency",
        SOURCE,
    ))
    .expect("Lesson 16 structured concurrency source should compile");

    for expected in [
        "@seseragi/runtime/deferred",
        "_ssrg_deferred_make",
        "_ssrg_deferred_await",
        "_ssrg_effect_fork",
        "_ssrg_effect_join",
    ] {
        assert!(
            compiled.generated.typescript.contains(expected),
            "missing runtime surface {expected}"
        );
    }
}

#[test]
fn compiles_lesson_17_through_stream_runtime_surfaces() {
    const SOURCE: &str = include_str!("../../../examples/spec/lessons/17-streams.ssrg");
    let compiled = compile_module(input(
        "examples/spec/lessons/17-streams.ssrg",
        "examples/spec/lessons/17-streams",
        SOURCE,
    ))
    .expect("Lesson 17 Stream source should compile");

    for expected in [
        "@seseragi/runtime/stream",
        "_ssrg_stream_bufferCapacity",
        "_ssrg_stream_fromArray",
        "_ssrg_stream_map",
        "_ssrg_stream_filter",
        "_ssrg_stream_buffer",
        "_ssrg_stream_runCollect",
        "bufferCapacityErrorShow",
    ] {
        assert!(
            compiled.generated.typescript.contains(expected),
            "missing runtime surface {expected}"
        );
    }
}

#[test]
fn compiles_typeclass_operator_parity_through_every_owned_stage() {
    const SOURCE: &str = include_str!(
        "../../../examples/spec/fixtures/projects/typeclass-operator-parity/src/main.ssrg"
    );
    let compiled = compile_module(input(
        "examples/spec/fixtures/projects/typeclass-operator-parity/src/main.ssrg",
        "fixture/typeclass-operator-parity",
        SOURCE,
    ))
    .expect("typeclass operator parity fixture should compile");

    assert!(compiled.diagnostics.diagnostics.is_empty());
    assert_eq!(compiled.typed_hir.stage, "typed-hir");
    assert_eq!(compiled.core_ir.stage, "core-ir");
    assert_eq!(compiled.typescript_ir.stage, "typescript-ir");

    let typed_hir = serde_json::to_string(&compiled.typed_hir).unwrap();
    let core_ir = serde_json::to_string(&compiled.core_ir).unwrap();
    for operator in [
        "std/prelude::Functor::map",
        "std/prelude::Applicative::apply",
        "std/prelude::Monad::flatMap",
    ] {
        assert!(
            typed_hir.matches(operator).count() >= 2,
            "Typed HIR does not retain named/operator parity for {operator}"
        );
        assert!(
            core_ir.matches(operator).count() >= 2,
            "Core IR does not retain named/operator parity for {operator}"
        );
    }

    for dictionary in [
        "maybeFunctor",
        "maybeApplicative",
        "maybeMonad",
        "eitherFunctor",
        "eitherApplicative",
        "eitherMonad",
        "arrayFunctor",
        "arrayApplicative",
        "arrayMonad",
        "listFunctor",
        "listApplicative",
        "listMonad",
        "effectFunctor",
        "effectApplicative",
        "effectMonad",
        "streamFunctor",
        "streamApplicative",
        "streamMonad",
        "signalFunctor",
        "signalApplicative",
    ] {
        assert!(
            compiled.generated.typescript.contains(dictionary),
            "generated TypeScript missing {dictionary}"
        );
    }
}

#[test]
fn compiles_queue_semaphore_and_parallel_surfaces() {
    let source = r#"import * as effects from "std/effect"
import * as queues from "std/queue"
import * as semaphores from "std/semaphore"

pub effect fn newQueue -> queues.Queue<Int>
fails queues.QueueCreateError =
  queues.bounded<Int> 2

pub effect fn next queue: queues.Queue<Int> -> Int
fails queues.QueueClosed =
  queues.take queue

pub effect fn guarded semaphore: semaphores.Semaphore -> Int =
  semaphores.withPermit semaphore (effects.succeed 42)

pub effect fn parallel -> Array<Int> =
  (effects.traverseParallel
    (effects.unboundedParallelism ())
    (\value: Int -> effects.succeed (value + 1))
    [1, 2, 3])

effect fn one -> Int = effects.succeed 1
effect fn two -> Int = effects.succeed 2

pub effect fn parallelAll -> Array<Int> =
  effects.parallel [one (), two ()]
"#;
    let compiled = compile_module(input(
        "artifact/concurrency-surfaces/main.ssrg",
        "artifact/concurrency-surfaces",
        source,
    ))
    .expect("Queue, Semaphore, and parallel surfaces should compile");
    assert!(
        compiled.diagnostics.diagnostics.is_empty(),
        "unexpected diagnostics: {:#?}",
        compiled.diagnostics.diagnostics
    );

    for expected in [
        "@seseragi/runtime/queue",
        "@seseragi/runtime/semaphore",
        "_ssrg_queue_bounded",
        "_ssrg_queue_take",
        "_ssrg_semaphore_withPermit",
        "_ssrg_effect_traverseParallel",
        "_ssrg_effect_parallel",
        "arrayReducible",
    ] {
        assert!(
            compiled.generated.typescript.contains(expected),
            "missing runtime surface {expected}"
        );
    }
}

#[test]
fn compiles_typed_logical_operators_as_short_circuit_control_flow() {
    let compiled = compile_module(input(
        "artifact/driver-logical/main.ssrg",
        "artifact/driver-logical",
        concat!(
            "pub fn andValue left: Bool -> right: Bool -> Bool = left && right\n",
            "pub fn orValue left: Bool -> right: Bool -> Bool = left || right\n",
        ),
    ))
    .expect("logical operators should compile");

    assert!(compiled.diagnostics.diagnostics.is_empty());
    assert!(serde_json::to_string(&compiled.typed_hir)
        .unwrap()
        .contains("\"operator\":\"&&\""));
    assert!(compiled
        .core_ir
        .functions
        .iter()
        .all(|function| matches!(function.body, seseragi_lowering::CoreExpr::If { .. })));
    assert_eq!(
        compiled.generated.typescript,
        with_unicode_header(
            "",
            concat!(
            "export const andValue = (left: boolean) => (right: boolean) => left ? right : false\n",
            "export const orValue = (left: boolean) => (right: boolean) => left ? true : right\n",
        )
        )
    );
}

#[test]
fn rejects_non_bool_logical_operands() {
    for (name, expression) in [("left", "1 && True"), ("right", "False || 1")] {
        let source = format!("pub let invalid: Bool = {expression}\n");
        let diagnostics = compile_module(input(
            "artifact/driver-logical-invalid/main.ssrg",
            &format!("artifact/driver-logical-invalid-{name}"),
            &source,
        ))
        .expect_err("logical operands must be Bool");

        assert_eq!(diagnostics.diagnostics.len(), 1, "{diagnostics:#?}");
        assert_eq!(diagnostics.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "call.argument-type-mismatch"
        );
        assert!(diagnostics.diagnostics[0]
            .related
            .iter()
            .any(|related| related.message.contains("Bool")));
    }
}

#[test]
fn compiles_array_literals_through_every_owned_stage() {
    const SOURCE: &str =
        include_str!("../../../examples/spec/artifacts/schema-1/array-literal/main.ssrg");
    const EXPECTED_TYPESCRIPT: &str =
        include_str!("../../../examples/spec/artifacts/schema-1/array-literal/main.ts");
    let compiled = compile_module(input(
        "artifact/driver-array/main.ssrg",
        "artifact/driver-array",
        SOURCE,
    ))
    .expect("typed array literals should compile");

    assert!(compiled.diagnostics.diagnostics.is_empty());
    assert!(serde_json::to_string(&compiled.typed_hir)
        .unwrap()
        .contains("\"kind\":\"array\""));
    assert!(serde_json::to_string(&compiled.core_ir)
        .unwrap()
        .contains("\"kind\":\"array\""));
    assert!(serde_json::to_string(&compiled.typescript_ir)
        .unwrap()
        .contains("\"kind\":\"array\""));
    assert_eq!(compiled.generated.typescript, EXPECTED_TYPESCRIPT);
}

#[test]
fn compiles_a_higher_order_parameter_call_through_every_owned_stage() {
    let compiled = compile_module(input(
        "artifact/driver-higher-order/main.ssrg",
        "artifact/driver-higher-order",
        concat!(
            "pub fn apply f: (Int -> Int) -> value: Int -> Int = f value\n",
            "pub fn increment value: Int -> Int = value + 1\n",
            "pub fn example value: Int -> Int = apply increment value\n",
        ),
    ))
    .expect("higher-order parameter application should compile");

    assert!(compiled.diagnostics.diagnostics.is_empty());
    assert_eq!(
        compiled.generated.typescript,
        with_unicode_header(concat!(
            "import { atSource as $ssrg$atSource } from \"@seseragi/runtime/effect\"\n",
            "import { add as _ssrg_int_add } from \"@seseragi/runtime/int\"\n",
            "const $ssrg$source52 = { file: \"main.ssrg\", line: 1, column: 53, uri: \"seseragi://artifact/driver-higher-order\", start: 52, end: 59, function: \"apply\" };\n",
            "const $ssrg$source97 = { file: \"main.ssrg\", line: 2, column: 38, uri: \"seseragi://artifact/driver-higher-order\", start: 97, end: 106, function: \"increment\" };\n",
            "const $ssrg$source142 = { file: \"main.ssrg\", line: 3, column: 36, uri: \"seseragi://artifact/driver-higher-order\", start: 142, end: 163, function: \"example\" };\n",
        ), concat!(
            "export const apply = (f: (argument: number) => number) => (value: number) => $ssrg$atSource($ssrg$source52, () => f(value), false)\n",
            "export const increment = (value: number) => _ssrg_int_add(value, 1, $ssrg$source97)\n",
            "export const example = (value: number) => $ssrg$atSource($ssrg$source142, () => apply(increment)(value), false)\n",
        ))
    );
}

#[test]
fn instantiates_a_generic_higher_order_function() {
    const SOURCE: &str = include_str!(
        "../../../examples/spec/artifacts/schema-1/generic-higher-order-call/main.ssrg"
    );
    const EXPECTED_TYPESCRIPT: &str =
        include_str!("../../../examples/spec/artifacts/schema-1/generic-higher-order-call/main.ts");
    let compiled = compile_module(input(
        "artifact/generic-higher-order-call/main.ssrg",
        "artifact/generic-higher-order-call",
        SOURCE,
    ))
    .expect("generic higher-order application should compile");

    assert!(compiled.diagnostics.diagnostics.is_empty());
    assert!(compiled
        .generated
        .typescript
        .contains("export const apply = <A, B,>(f: (argument: A) => B)"));
    assert!(compiled
        .generated
        .typescript
        .contains("apply<number, number>(increment)(value)"));
    assert_eq!(compiled.generated.typescript, EXPECTED_TYPESCRIPT);
}

#[test]
fn passes_an_arithmetic_operator_as_a_function_value() {
    const SOURCE: &str =
        include_str!("../../../examples/spec/artifacts/schema-1/operator-reference/main.ssrg");
    const EXPECTED_TYPESCRIPT: &str =
        include_str!("../../../examples/spec/artifacts/schema-1/operator-reference/main.ts");
    let compiled = compile_module(input(
        "artifact/operator-reference/main.ssrg",
        "artifact/operator-reference",
        SOURCE,
    ))
    .expect("arithmetic operator reference should compile");

    assert!(compiled.diagnostics.diagnostics.is_empty());
    assert_eq!(compiled.generated.typescript, EXPECTED_TYPESCRIPT);
}

#[test]
fn passes_a_custom_operator_as_a_curried_function_value() {
    const SOURCE: &str =
        include_str!("../../../examples/spec/artifacts/schema-1/custom-operator-section/main.ssrg");
    const EXPECTED_TYPESCRIPT: &str =
        include_str!("../../../examples/spec/artifacts/schema-1/custom-operator-section/main.ts");
    let compiled = compile_module(input(
        "artifact/custom-operator-section/main.ssrg",
        "artifact/custom-operator-section",
        SOURCE,
    ))
    .expect("custom operator section should compile");

    assert!(compiled.diagnostics.diagnostics.is_empty());
    assert!(compiled.generated.typescript.contains(
        "__ssrg$operator$3c5e3e<number>(__ssrg$partial$0)(__ssrg$partial$1)(__ssrg$instance$Difference$0)"
    ));
    assert!(compiled
        .generated
        .typescript
        .contains("const __ssrg$partial$stage: (argument: number) => (argument: unknown) => number = ((__ssrg$operator$3c5e3e<number>(10))"));
    assert!(compiled.generated.typescript.contains(
        "return (__ssrg$partial$0: number) => __ssrg$partial$stage(__ssrg$partial$0)(__ssrg$instance$Difference$0)"
    ));
    // Only the name a failure reports keeps the operator's spelling.
    assert!(!compiled
        .generated
        .typescript
        .replace("function: \"<^>\"", "")
        .contains("<^>"));
    assert_eq!(compiled.generated.typescript, EXPECTED_TYPESCRIPT);
}

#[test]
fn passes_equality_operators_as_curried_function_values() {
    const SOURCE: &str = include_str!(
        "../../../examples/spec/artifacts/schema-1/equality-operator-section/main.ssrg"
    );
    const EXPECTED_TYPESCRIPT: &str =
        include_str!("../../../examples/spec/artifacts/schema-1/equality-operator-section/main.ts");
    let compiled = compile_module(input(
        "artifact/equality-operator-section/main.ssrg",
        "artifact/equality-operator-section",
        SOURCE,
    ))
    .expect("equality operator sections should compile");

    assert!(compiled.diagnostics.diagnostics.is_empty());
    assert!(compiled
        .generated
        .typescript
        .contains("((__ssrg$instance$Eq$0[\"eq\"]) as"));
    assert!(compiled
        .generated
        .typescript
        .contains("const __ssrg$equality$stage:"));
    assert!(compiled
        .generated
        .typescript
        .contains("__ssrg$equality$stage(__ssrg$equality$right) === false"));
    assert!(!compiled
        .generated
        .typescript
        .contains("__ssrg$instance$Eq$0[\"eq\"](_argument0)(_argument1)"));
    assert_eq!(compiled.generated.typescript, EXPECTED_TYPESCRIPT);
}

#[test]
fn passes_type_class_operators_as_source_order_function_values() {
    const SOURCE: &str = include_str!(
        "../../../examples/spec/artifacts/schema-1/type-class-operator-section/main.ssrg"
    );
    const EXPECTED_TYPESCRIPT: &str = include_str!(
        "../../../examples/spec/artifacts/schema-1/type-class-operator-section/main.ts"
    );
    let compiled = compile_module(input(
        "artifact/type-class-operator-section/main.ssrg",
        "artifact/type-class-operator-section",
        SOURCE,
    ))
    .expect("type-class operator sections should compile");

    assert!(compiled.diagnostics.diagnostics.is_empty());
    assert!(compiled
        .generated
        .typescript
        .contains("_ssrg_maybe_functor[\"map\"]"));
    assert!(compiled
        .generated
        .typescript
        .contains("_ssrg_maybe_applicative[\"apply\"]"));
    assert!(compiled
        .generated
        .typescript
        .contains("_ssrg_maybe_monad[\"flatMap\"]"));
    assert!(compiled
        .generated
        .typescript
        .contains("__ssrg$evidence$0[\"flatMap\"]"));
    assert_eq!(compiled.generated.typescript, EXPECTED_TYPESCRIPT);
}

#[test]
fn resolves_type_class_operator_sections_to_the_lexical_trait_identity() {
    let source = concat!(
        "pub type Box<A> = | Box A\n",
        "trait Monad<M<_>> {\n",
        "  fn flatMap<A, B> f: (A -> M<B>) -> value: M<A> -> M<B>\n",
        "}\n",
        "instance Monad<Box> {\n",
        "  fn flatMap<A, B> f: (A -> Box<B>) -> value: Box<A> -> Box<B> =\n",
        "    match value { Box item -> f item }\n",
        "}\n",
        "fn next value: Int -> Box<Int> = Box $ value + 1\n",
        "pub fn viaInfix value: Box<Int> -> Box<Int> = value >>= next\n",
        "pub fn viaSection value: Box<Int> -> Box<Int> = (>>=) value next\n",
    );
    let compiled = compile_module(input(
        "artifact/local-monad-operator-section/main.ssrg",
        "artifact/local-monad-operator-section",
        source,
    ))
    .expect("operator section should use the same lexical Monad as infix syntax");

    assert!(compiled.diagnostics.diagnostics.is_empty());
    for name in ["viaInfix", "viaSection"] {
        let declaration = compiled
            .generated
            .typescript
            .lines()
            .find(|line| {
                line.starts_with(&format!("export const {name} = (value: Box<number>) => "))
            })
            .expect("both operator forms retain the concrete Box parameter");
        // Method selection precedes the two saved source values. Separate
        // execution tests distinguish this order from the method's ABI order.
        assert!(
            declaration.contains("__ssrg$instance$Monad$0[\"flatMap\"]"),
            "{declaration}"
        );
        let left = declaration
            .find("$source0: Box<number> = value")
            .expect(declaration);
        let right = declaration
            .find("$source1: (argument: number) => Box<number> = next")
            .expect(declaration);
        assert!(left < right, "{declaration}");
    }
}

#[test]
fn preserves_constraint_arguments_through_owned_ir_stages() {
    const SOURCE: &str =
        include_str!("../../../examples/spec/artifacts/schema-1/constraint-arguments/main.ssrg");
    let compiled = compile_module(input(
        "artifact/constraint-arguments/main.ssrg",
        "artifact/constraint-arguments",
        SOURCE,
    ))
    .expect("structured constraints should compile");

    let TypedDecl::Fn { scheme, .. } = &compiled.typed_hir.declarations[0] else {
        panic!("expected a typed function");
    };
    assert_eq!(scheme.constraints[0].name, "Reducible");
    assert_eq!(scheme.constraints[0].arguments.len(), 2);
    assert_eq!(
        compiled.core_ir.functions[0].constraints[0].arguments.len(),
        2
    );
    let TypeScriptFunction::ConstFunction { constraints, .. } =
        &compiled.typescript_ir.functions[0];
    assert_eq!(constraints[0].name, "Reducible");
    assert_eq!(constraints[0].arguments.len(), 2);
}

#[test]
fn compiles_standard_array_reduce_with_selected_instance_evidence() {
    const SOURCE: &str =
        include_str!("../../../examples/spec/artifacts/schema-1/array-reduce/main.ssrg");
    const EXPECTED_TYPESCRIPT: &str =
        include_str!("../../../examples/spec/artifacts/schema-1/array-reduce/main.ts");
    let compiled = compile_module(input(
        "artifact/array-reduce/main.ssrg",
        "artifact/array-reduce",
        SOURCE,
    ))
    .expect("standard Array reduction should compile");

    let core = serde_json::to_string(&compiled.core_ir).unwrap();
    assert!(core.contains("std/array::Reducible"));
    assert_eq!(
        compiled.typescript_ir.runtime_requirements,
        vec![
            "core.unit",
            "core.bool",
            "core.array.reduce",
            "core.int",
            "core.int.add",
        ]
    );
    assert_eq!(compiled.generated.typescript, EXPECTED_TYPESCRIPT);
}

#[test]
fn keeps_physical_source_name_independent_from_logical_module_identity() {
    let compiled = compile_module(input(
        "/tmp/seseragi-cache/entry.ssrg",
        "game/domain",
        "pub let answer: Int = 42\n",
    ))
    .expect("explicit module identity should compile");

    assert_eq!(
        compiled.diagnostics.source,
        "/tmp/seseragi-cache/entry.ssrg"
    );
    assert_eq!(compiled.typed_hir.source, "entry.ssrg");
    assert_eq!(compiled.typed_hir.module, "game/domain");
    assert_eq!(compiled.typed_interface.module, "game/domain");
    assert_eq!(compiled.core_ir.module, "game/domain");
    assert_eq!(compiled.typescript_ir.module, "game/domain");
    assert_eq!(compiled.generated.metadata.module, "game/domain");
}

#[test]
fn carries_selected_derived_show_evidence_into_generated_metadata() {
    let source = "pub type AppError deriving Show =\n  | EndOfInput\n";
    let compiled = compile_module(input(
        "artifact/driver-show/main.ssrg",
        "artifact/driver-show",
        source,
    ))
    .expect("supported deriving clause should compile");

    assert_eq!(compiled.typed_hir.instances.len(), 1);
    assert_eq!(compiled.typed_interface.instances.len(), 1);
    assert_eq!(compiled.core_ir.instances.len(), 1);
    assert_eq!(compiled.typescript_ir.instances.len(), 1);
    assert_eq!(compiled.generated.metadata.instances.len(), 1);
    assert_eq!(
        compiled.generated.metadata.instances[0]
            .type_identity
            .as_deref(),
        Some("artifact/driver-show::AppError")
    );
    assert_eq!(
        compiled.generated.metadata.instances[0].dictionary_export,
        "__ssrg$instance$Show$0"
    );
}

#[test]
fn rejects_semantically_invalid_source_before_producing_outputs() {
    let diagnostics = compile_module(input(
        "artifact/driver-invalid/main.ssrg",
        "artifact/driver-invalid",
        "pub fn broken value: Int -> Int = missing\n",
    ))
    .expect_err("unresolved name must prevent emission");

    assert!(!diagnostics.diagnostics.is_empty());
    assert!(diagnostics
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.code == "SES-N0001"));
}

#[test]
fn compiles_an_unconstrained_let_lambda_at_independent_types() {
    let compiled = compile_module(input(
        "artifact/driver-inferred-lambda/main.ssrg",
        "artifact/driver-inferred-lambda",
        "let identity = \\value -> value\nlet number = identity 42\nlet text = identity \"hello\"\npub effect fn main = println text\n",
    )).expect("a non-recursive let lambda must acquire a polymorphic scheme");
    assert!(compiled.generated.typescript.contains("identity"));
}

#[test]
fn compiles_a_lambda_discard_parameter() {
    let compiled = compile_module(input(
        "artifact/driver-lambda-discard/main.ssrg",
        "artifact/driver-lambda-discard",
        "pub let keep: (Int -> String) = \\_ -> \"ok\"\n",
    ))
    .expect("a discard parameter should be typed from its function context");

    assert!(compiled.diagnostics.diagnostics.is_empty());
    assert_eq!(
        compiled.generated.typescript,
        with_unicode_header(
            "",
            "export const keep: (argument: number) => string = (_: number) => \"ok\";\n"
        )
    );
}

#[test]
fn compiles_effectful_for_through_iterable_evidence() {
    let compiled = compile_module(input(
        "artifact/driver-effectful-for/main.ssrg",
        "artifact/driver-effectful-for",
        "pub effect fn main = for n <- 1..=3 { println $ `${n}` }\n",
    ))
    .expect("effectful for should compile through standard Iterable evidence");

    assert!(compiled
        .generated
        .typescript
        .contains("_ssrg_collection_for_each"));
    assert!(compiled
        .generated
        .typescript
        .contains("_ssrg_range_iterable"));
}

#[test]
fn compiles_an_irrefutable_tuple_pattern_in_effectful_for() {
    let compiled = compile_module(input(
        "artifact/driver-effectful-for-tuple/main.ssrg",
        "artifact/driver-effectful-for-tuple",
        "pub effect fn main = for (label, value) <- [(\"answer\", 42)] { println $ `${label}: ${value}` }\n",
    ))
    .expect("effectful for should bind an irrefutable tuple pattern");

    assert!(compiled.diagnostics.diagnostics.is_empty());
    assert!(compiled
        .generated
        .typescript
        .contains("_ssrg_array_iterable"));
}

#[test]
fn compiles_the_implemented_benchmark_standard_module() {
    let compiled = compile_module(input(
        "entry.ssrg",
        "demo@1.2.3::game/domain",
        "import * as benchmark from \"std/benchmark\"\npub let answer: Int = 42\n",
    ))
    .expect("benchmark is now an available standard module");
    assert!(compiled.diagnostics.diagnostics.is_empty());
    assert!(compiled
        .typed_interface
        .dependencies
        .iter()
        .any(|dependency| dependency.specifier == "std/benchmark"));
}

#[test]
fn reports_unlinked_imports_in_source_order() {
    let diagnostics = compile_module(input(
        "entry.ssrg",
        "artifact/driver-imports",
        "import * as support from \"./support\"\nimport * as benchmark from \"./benchmark\"\npub let answer: Int = 42\n",
    ))
    .expect_err("a single-module driver cannot resolve imports");

    assert_eq!(diagnostics.diagnostics.len(), 2);
    assert_eq!(diagnostics.diagnostics[0].id, "d1");
    assert_eq!(diagnostics.diagnostics[0].code, "SES-N0104");
    // An unresolved module is reported at its quoted specifier.
    let primary = &diagnostics.diagnostics[0].primary;
    assert_eq!(
        (primary.start, primary.end),
        (25, 25 + "\"./support\"".len())
    );
    assert_eq!(diagnostics.diagnostics[1].id, "d2");
    assert_eq!(diagnostics.diagnostics[1].code, "SES-N0104");
    assert!(diagnostics.diagnostics[0].primary.start < diagnostics.diagnostics[1].primary.start);
}

#[test]
fn does_not_cascade_import_diagnostics_after_a_parse_error() {
    let diagnostics = compile_module(input(
        "entry.ssrg",
        "artifact/driver-parse-error",
        "import * as text from \"std/text\"\npub let answer: Int =",
    ))
    .expect_err("invalid source must stop before module linking");

    assert!(!diagnostics.diagnostics.is_empty());
    assert!(diagnostics
        .diagnostics
        .iter()
        .all(|diagnostic| diagnostic.code != "SES-N0104"));
}

#[test]
fn physical_directory_spelling_does_not_change_semantic_outputs() {
    let source = "pub fn identity value: Int -> Int = value\n";
    let first = compile_module(input(
        "/tmp/seseragi-cache-a/main.ssrg",
        "artifact/driver-identity",
        source,
    ))
    .expect("first physical source should compile");
    let second = compile_module(input(
        "/var/tmp/seseragi-cache-b/main.ssrg",
        "artifact/driver-identity",
        source,
    ))
    .expect("second physical source should compile");

    assert_ne!(first.diagnostics.source, second.diagnostics.source);
    assert_eq!(first.typed_hir, second.typed_hir);
    assert_eq!(first.typed_interface, second.typed_interface);
    assert_eq!(first.core_ir, second.core_ir);
    assert_eq!(first.typescript_ir, second.typescript_ir);
    assert_eq!(first.generated, second.generated);
}

#[test]
fn compiles_the_cumulative_phase_one_program_to_canonical_outputs() {
    const SOURCE: &str =
        include_str!("../../../examples/spec/artifacts/schema-1/rock-paper-scissors-cli/main.ssrg");
    const EXPECTED_TYPESCRIPT: &str =
        include_str!("../../../examples/spec/artifacts/schema-1/rock-paper-scissors-cli/main.ts");
    const EXPECTED_TYPED_INTERFACE: &str = include_str!(
        "../../../examples/spec/artifacts/schema-1/rock-paper-scissors-cli/typed-interface.json"
    );
    const EXPECTED_METADATA: &str = include_str!(
        "../../../examples/spec/artifacts/schema-1/rock-paper-scissors-cli/generated-module.json"
    );

    let compiled = compile_module(input(
        "artifact/rock-paper-scissors-cli/main.ssrg",
        "artifact/rock-paper-scissors-cli",
        SOURCE,
    ))
    .expect("the Phase 1 goal program should compile through the public driver");
    let expected_typed_interface: TypedModuleInterface =
        serde_json::from_str(EXPECTED_TYPED_INTERFACE).expect("typed interface fixture is valid");
    let expected_metadata: GeneratedModule =
        serde_json::from_str(EXPECTED_METADATA).expect("generated metadata fixture is valid");

    assert_eq!(compiled.typed_interface, expected_typed_interface);
    assert_eq!(compiled.generated.typescript, EXPECTED_TYPESCRIPT);
    assert_eq!(compiled.generated.metadata, expected_metadata);
}

#[test]
fn compiles_a_linked_module_through_planned_typescript_output() {
    let domain_source = "pub fn increment value: Int -> Int = value + 1\n";
    let main_source =
        "import { increment as next } from \"./domain\"\n\npub fn run value: Int -> Int = next value\n";
    let linked = linked_module(main_source, domain_source);
    let plan = plan_typescript_outputs(
        "dist/game/main.js",
        [TypeScriptModuleOutput::new(
            "fixture/game::domain",
            "dist/game/domain.js",
        )],
    )
    .unwrap();

    let compiled = compile_linked_module(linked, main_source, &plan)
        .expect("linked module and complete output plan should compile");

    assert_eq!(compiled.typed_hir.module_dependencies.len(), 1);
    assert_eq!(compiled.core_ir.module_dependencies.len(), 1);
    assert_eq!(compiled.typescript_ir.source_imports.len(), 1);
    assert!(compiled
        .generated
        .typescript
        .contains("import { increment as next } from \"./domain.js\""));
    assert!(compiled
        .generated
        .typescript
        .contains(&format!("export const run = (value: number) => $ssrg$atSource($ssrg$source{}, () => next(value), false)", main_source.find("next value").unwrap())));
}

#[test]
fn classifies_a_missing_linked_output_specifier_as_a_plan_error() {
    let domain_source = "pub fn increment value: Int -> Int = value + 1\n";
    let main_source =
        "import { increment } from \"./domain\"\n\npub fn run value: Int -> Int = increment value\n";
    let linked = linked_module(main_source, domain_source);

    let error = compile_linked_module(linked, main_source, &TypeScriptOutputPlan::default())
        .expect_err("linked emission requires one output specifier per dependency module");

    assert_eq!(
        error,
        LinkedCompileError::TypeScriptPlan(TypeScriptLoweringError::MissingOutputSpecifier {
            module: "fixture/game::domain".to_owned(),
            source_specifier: "./domain".to_owned(),
        })
    );
}

fn linked_module(main_source: &str, domain_source: &str) -> seseragi_project::LinkedModule {
    let domain =
        parse_unlinked_module_interface("domain.ssrg", "fixture/game::domain", domain_source);
    let interface = compile_module(input("domain.ssrg", "fixture/game::domain", domain_source))
        .expect("dependency module should compile through the public driver")
        .typed_interface
        .into_link_interface();
    let target = ModuleLinkTarget::same_package(domain.header, interface).unwrap();
    let main = parse_unlinked_module_interface("main.ssrg", "fixture/game::main", main_source);
    link_module(main, &BTreeMap::from([("./domain".to_owned(), target)])).unwrap()
}

#[test]
fn imported_omitted_unit_is_distinct_from_the_returned_generic_function() {
    let domain = "pub fn selected<Unit> -> (Unit -> Unit) = \\value -> value\n";
    let dependency = compile_module(input("domain.ssrg", "fixture/game::domain", domain))
        .expect("the dependency retains the generic return type");
    let export = &dependency.typed_interface.exports[0];
    assert_eq!(export.call_arity, Some(1));
    let seseragi_syntax::InterfaceType::Function { parameter, result } = &export.scheme.type_ref
    else {
        panic!("{export:#?}");
    };
    assert!(
        matches!(parameter.as_ref(), seseragi_syntax::InterfaceType::ExternalNamed { canonical, arguments, .. }
        if canonical == "std/prelude::Unit" && arguments.is_empty())
    );
    assert!(
        matches!(result.as_ref(), seseragi_syntax::InterfaceType::Function { parameter, result }
        if matches!(parameter.as_ref(), seseragi_syntax::InterfaceType::Named { name, arguments } if name == "Unit" && arguments.is_empty())
            && parameter == result)
    );
    assert_eq!(dependency.core_ir.functions[0].parameters.len(), 1);
    assert!(
        matches!(&dependency.core_ir.functions[0].parameters[0].type_ref,
        seseragi_lowering::CoreType::ExternalNamed { canonical, arguments, .. }
            if canonical == "std/prelude::Unit" && arguments.is_empty())
    );
    let plan = plan_typescript_outputs(
        "main.js",
        [TypeScriptModuleOutput::new(
            "fixture/game::domain",
            "domain.js",
        )],
    )
    .unwrap();
    for body in [
        "{ let unit = (); let next: Int -> Int = selected<Int> unit; next 7 }",
        "{ let saved = selected<Int>; let next: Int -> Int = saved (); next 7 }",
        "{ let saved = selected; let next: Int -> Int = saved<Int> (); next 7 }",
    ] {
        let source =
            format!("import {{ selected }} from \"./domain\"\npub fn probe -> Int = {body}\n");
        compile_linked_module(linked_module(&source, domain), &source, &plan)
            .expect("the source argument remains anonymous Unit after importing a generic scheme");
    }
    for bad in ["7", "True"] {
        let source = format!("import {{ selected }} from \"./domain\"\npub fn probe -> Int = {{ let next: Int -> Int = selected<Int> {bad}; next 7 }}\n");
        let error = compile_linked_module(linked_module(&source, domain), &source, &plan)
            .expect_err("a generic result cannot replace the anonymous source parameter");
        assert!(
            matches!(error, LinkedCompileError::Diagnostics(_)),
            "{error:#?}"
        );
    }
}
