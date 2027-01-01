use seseragi_lowering::{
    emit_typescript_module, lower_core_module_to_typescript_ir, lower_typed_module, CoreModule,
    CoreType, TypeScriptFunction, TypeScriptType,
};
use seseragi_project::{link_module, standard_module_target};
use seseragi_semantics::analyze_linked_module;
use seseragi_syntax::{parse_diagnostics, parse_unlinked_module_interface};
use std::collections::BTreeMap;

const WAIT: &str = "import * as effects from \"std/effect\"\nfn wait -> Effect<{}, Never, Unit> = effects.defer (\\_ -> wait ())\n";

fn core_with(source: &str, modules: &[&str]) -> CoreModule {
    let unlinked = parse_unlinked_module_interface("recursive.ssrg", "fixture/recursive", source);
    let linked = link_module(
        unlinked,
        &modules
            .iter()
            .map(|name| ((*name).to_owned(), standard_module_target(name).unwrap()))
            .collect::<BTreeMap<_, _>>(),
    )
    .unwrap();
    let analyzed =
        analyze_linked_module(parse_diagnostics("recursive.ssrg", source), linked, source).unwrap();
    lower_typed_module(analyzed.typed_hir).expect("valid test lowering input")
}

fn core(source: &str) -> CoreModule {
    core_with(source, &["std/effect"])
}

#[test]
fn checked_wait_defer_keeps_a_closed_annotation_and_effect_type_import() {
    let module = core(WAIT);
    assert!(!module.functions[0].is_effect);
    assert_eq!(module.functions[0].parameters.len(), 1);
    let typescript = lower_core_module_to_typescript_ir(module).expect("valid test lowering input");
    assert!(matches!(
        &typescript.functions[0],
        TypeScriptFunction::ConstFunction {
            is_effect: false,
            value_type: Some(TypeScriptType::Function { parameter, result }),
            parameters,
            ..
        } if parameters.len() == 1
            && parameter.as_ref() == &TypeScriptType::Undefined
            && matches!(result.as_ref(), TypeScriptType::Reference { name, arguments }
                if name == "Effect"
                    && arguments.as_slice() == [
                        TypeScriptType::Record { fields: Vec::new() },
                        TypeScriptType::Never,
                        TypeScriptType::Undefined,
                    ])
    ));
    assert_eq!(
        typescript
            .type_imports
            .iter()
            .filter(|import| import.feature == "effect.core.type")
            .count(),
        1
    );
    let generated = emit_typescript_module(typescript, WAIT).expect("valid test lowering input");
    assert!(generated.typescript.contains("type Effect as Effect"));
    assert!(generated
        .typescript
        .contains("const wait: (argument: undefined) => Effect<"));
    assert!(generated.typescript.contains("wait(undefined)"));
}

#[test]
fn nested_checked_effect_result_keeps_its_channels_and_one_import() {
    let source = "import * as effects from \"std/effect\"\nfn wait -> Effect<{}, Never, Effect<{}, Never, Unit>> = effects.defer (\\_ -> wait ())\n";
    let typescript =
        lower_core_module_to_typescript_ir(core(source)).expect("valid test lowering input");
    assert!(matches!(
        &typescript.functions[0],
        TypeScriptFunction::ConstFunction {
            value_type: Some(TypeScriptType::Function { result, .. }),
            ..
        } if matches!(result.as_ref(), TypeScriptType::Reference { arguments, .. }
            if matches!(&arguments[2], TypeScriptType::Reference { name, arguments }
                if name == "Effect" && arguments[1] == TypeScriptType::Never
                    && arguments[2] == TypeScriptType::Undefined))
    ));
    assert_eq!(
        typescript
            .type_imports
            .iter()
            .filter(|import| import.feature == "effect.core.type")
            .count(),
        1
    );
}

#[test]
fn canonical_effect_annotation_freshens_only_its_runtime_import() {
    let mut module = core(WAIT);
    let CoreType::Function { result, .. } = module.functions[0].value_type.as_mut().unwrap() else {
        panic!("expected checked function contract")
    };
    let arguments = match result.as_ref() {
        CoreType::Named { arguments, .. } | CoreType::ExternalNamed { arguments, .. } => {
            arguments.clone()
        }
        _ => panic!("expected checked Effect result"),
    };
    **result = CoreType::ExternalNamed {
        name: "ActualEffect".into(),
        canonical: "std/prelude::Effect".into(),
        arguments,
    };
    let nominal = lower_typed_module(seseragi_semantics::type_module(
        "nominal.ssrg",
        "type Effect = | LocalEffect\n",
    ))
    .expect("valid test lowering input");
    module.adts.extend(nominal.adts);
    let typescript = lower_core_module_to_typescript_ir(module).expect("valid test lowering input");
    let import = typescript
        .type_imports
        .iter()
        .find(|import| import.feature == "effect.core.type")
        .unwrap();
    assert_eq!(import.local, "__ssrg$Effect");
    assert_eq!(typescript.adts[0].name, "Effect");
    assert!(matches!(
        &typescript.functions[0],
        TypeScriptFunction::ConstFunction {
            value_type: Some(TypeScriptType::Function { result, .. }),
            ..
        } if matches!(result.as_ref(), TypeScriptType::Reference { name, .. }
            if name == &import.local)
    ));
    let generated = emit_typescript_module(typescript, WAIT).expect("valid test lowering input");
    assert!(generated
        .typescript
        .contains("type Effect as __ssrg$Effect"));
    assert!(generated.typescript.contains("type Effect ="));
}

#[test]
fn mutually_recursive_pure_functions_keep_type_annotations() {
    let source = concat!(
        "fn even n: Int -> Bool = if n == 0 then True else odd (n - 1)\n",
        "fn odd n: Int -> Bool = if n == 0 then False else even (n - 1)\n",
    );
    let typescript =
        lower_core_module_to_typescript_ir(core(source)).expect("valid test lowering input");
    let generated = emit_typescript_module(typescript, source).expect("valid test lowering input");
    assert!(
        generated
            .typescript
            .contains("const even: (argument: number) => boolean ="),
        "{}",
        generated.typescript
    );
    assert!(
        generated
            .typescript
            .contains("const odd: (argument: number) => boolean ="),
        "{}",
        generated.typescript
    );
}

#[test]
fn generic_range_parameter_avoids_dom_range_type() {
    let source = "fn rangeText<A> value: Range<A> -> String where Show<A> = show value\n";
    let typescript =
        lower_core_module_to_typescript_ir(core(source)).expect("valid test lowering input");
    let generated = emit_typescript_module(typescript, source).expect("valid test lowering input");
    assert!(
        !generated.typescript.contains("Range<A>"),
        "{}",
        generated.typescript
    );
    assert!(
        generated.typescript.contains(
            "{ readonly \"start\": A; readonly \"end\": A; readonly \"inclusive\": boolean }"
        ),
        "{}",
        generated.typescript
    );
}

#[test]
fn recursive_effect_and_list_functions_keep_type_annotations() {
    let source = concat!(
        "fn build n: Int -> List<Int> = if n == 0 then `[] else n : build (n - 1)\n",
        "rec {\n",
        "  effect fn countDown n: Int -> Unit with Console fails ConsoleError = if n == 0 then println \"go\" else tick n\n",
        "  effect fn tick n: Int -> Unit with Console fails ConsoleError = do {\n",
        "    println (show n)\n",
        "    countDown (n - 1)\n",
        "  }\n",
        "}\n",
    );
    let typescript =
        lower_core_module_to_typescript_ir(core(source)).expect("valid test lowering input");
    let generated = emit_typescript_module(typescript, source).expect("valid test lowering input");
    assert!(
        generated
            .typescript
            .contains("const build: (argument: number) => List<number> ="),
        "{}",
        generated.typescript
    );
    assert!(
        generated.typescript.contains(
            "const countDown: (argument: number) => Effect<{ readonly \"console\": Console }, ConsoleError, undefined> ="
        ),
        "{}",
        generated.typescript
    );
    assert!(
        generated.typescript.contains(
            "const tick: (argument: number) => Effect<{ readonly \"console\": Console }, ConsoleError, undefined> ="
        ),
        "{}",
        generated.typescript
    );
}

#[test]
fn multipart_empty_emits_explicit_type_arguments() {
    let source = concat!(
        "import * as multipart from \"std/http/multipart\"\n",
        "fn emptyBody -> multipart.Multipart<{}, String> = multipart.empty ()\n",
    );
    let typescript = lower_core_module_to_typescript_ir(core_with(source, &["std/http/multipart"]))
        .expect("valid test lowering input");
    let generated = emit_typescript_module(typescript, source).expect("valid test lowering input");
    assert!(
        generated
            .typescript
            .contains("_ssrg_multipart_empty<{  }, string>(undefined)"),
        "{}",
        generated.typescript
    );
}

#[test]
fn mutually_recursive_maybe_array_and_record_keep_type_annotations() {
    let source = concat!(
        "struct Counter { value: Int }\n",
        "rec {\n",
        "  fn maybeA n: Int -> Maybe<Int> = if n <= 0 then Nothing else maybeB (n - 1)\n",
        "  fn maybeB n: Int -> Maybe<Int> = if n <= 0 then Just 0 else maybeA (n - 1)\n",
        "  fn arrayA n: Int -> Array<Int> = if n <= 0 then [] else arrayB (n - 1)\n",
        "  fn arrayB n: Int -> Array<Int> = if n <= 0 then [0] else arrayA (n - 1)\n",
        "  fn recordA n: Int -> { value: Int } = if n <= 0 then { value: 0 } else recordB (n - 1)\n",
        "  fn recordB n: Int -> { value: Int } = if n <= 0 then { value: 1 } else recordA (n - 1)\n",
        "  fn structA n: Int -> Counter = if n <= 0 then Counter { value: 0 } else structB (n - 1)\n",
        "  fn structB n: Int -> Counter = if n <= 0 then Counter { value: 1 } else structA (n - 1)\n",
        "}\n",
    );
    let typescript =
        lower_core_module_to_typescript_ir(core(source)).expect("valid test lowering input");
    let generated = emit_typescript_module(typescript, source).expect("valid test lowering input");
    assert!(
        generated
            .typescript
            .contains("const maybeA: (argument: number) => { readonly tag: \"Nothing\" } | { readonly tag: \"Just\"; readonly value: number } ="),
        "{}",
        generated.typescript
    );
    assert!(
        generated
            .typescript
            .contains("const arrayA: (argument: number) => ReadonlyArray<number> ="),
        "{}",
        generated.typescript
    );
    assert!(
        generated
            .typescript
            .contains("const recordA: (argument: number) => { readonly \"value\": number } ="),
        "{}",
        generated.typescript
    );
    assert!(
        generated
            .typescript
            .contains("const structA: (argument: number) => Counter ="),
        "{}",
        generated.typescript
    );
}

#[test]
fn generic_recursive_effect_and_local_adt_keep_type_annotations() {
    let source = concat!(
        "import * as effects from \"std/effect\"\n",
        "type Step = | Done | More Int\n",
        "effect fn repeatItem<A> item: A -> n: Int -> A = if n <= 0 then effects.succeed item else repeatItem item (n - 1)\n",
        "rec {\n",
        "  fn stepA n: Int -> Step = if n <= 0 then Done else stepB (n - 1)\n",
        "  fn stepB n: Int -> Step = if n <= 0 then More 1 else stepA (n - 1)\n",
        "}\n",
    );
    let typescript =
        lower_core_module_to_typescript_ir(core(source)).expect("valid test lowering input");
    let generated = emit_typescript_module(typescript, source).expect("valid test lowering input");
    assert!(
        generated.typescript.contains(
            "const repeatItem: <A>(argument: A) => (argument: number) => Effect<{  }, never, A> ="
        ),
        "{}",
        generated.typescript
    );
    assert!(
        generated
            .typescript
            .contains("const stepA: (argument: number) => Step ="),
        "{}",
        generated.typescript
    );
    assert!(
        generated
            .typescript
            .contains("const stepB: (argument: number) => Step ="),
        "{}",
        generated.typescript
    );
}

#[test]
fn generic_recursive_effect_with_later_type_param_emits_self_type_args() {
    let source = concat!(
        "import * as effects from \"std/effect\"\n",
        "effect fn go<A> n: Int -> a: A -> A = if n <= 0 then effects.succeed a else go (n - 1) a\n",
        "effect fn goPair<A, B> n: Int -> a: A -> b: B -> (A, B) = if n <= 0 then effects.succeed (a, b) else goPair (n - 1) a b\n",
    );
    let typescript =
        lower_core_module_to_typescript_ir(core(source)).expect("valid test lowering input");
    let generated = emit_typescript_module(typescript, source).expect("valid test lowering input");
    assert!(
        generated.typescript.contains("go<A>("),
        "{}",
        generated.typescript
    );
    assert!(
        generated.typescript.contains("goPair<A, B>("),
        "{}",
        generated.typescript
    );
}

#[test]
fn http_empty_and_bytes_body_emit_explicit_type_arguments() {
    let source = concat!(
        "import * as http from \"std/http\"\n",
        "import * as bytes from \"std/bytes\"\n",
        "fn emptyBody -> http.Body<{}, String> = http.emptyBody ()\n",
        "fn rawBody -> http.Body<{}, String> = http.bytesBody (bytes.empty ())\n",
    );
    let typescript =
        lower_core_module_to_typescript_ir(core_with(source, &["std/http", "std/bytes"]))
            .expect("valid test lowering input");
    let generated = emit_typescript_module(typescript, source).expect("valid test lowering input");
    assert!(
        generated
            .typescript
            .contains("_ssrg_http_client_emptyBody<{  }, string>(undefined)"),
        "{}",
        generated.typescript
    );
    assert!(
        generated
            .typescript
            .contains("_ssrg_http_client_bytesBody<{  }, string>("),
        "{}",
        generated.typescript
    );
}
