use seseragi_semantics::{semantic_diagnostics, type_module, TypedDecl, TypedParameter, TypedType};

#[test]
fn an_omitted_local_parameter_can_be_returned_as_a_unit_function() {
    for source in [
        "fn value -> Int = 42\npub fn make -> (Unit -> Int) = value\n",
        "pub fn make -> (Unit -> Int) = { fn value unit: Unit -> Int = 42; value }\n",
        "pub fn make -> (Unit -> Int) = {\n  fn value -> Int = 42\n  value\n}\n",
        "alias Thunk = Unit -> Int\npub fn make -> Thunk = { fn value -> Int = 42; value }\n",
        "pub fn make -> (Unit -> Int) = { fn value -> Int = 42; let saved: Unit -> Int = value; saved }\n",
        "pub fn make -> (Unit -> Int) = { fn factory -> (Unit -> Int) = { fn value -> Int = 42; value }; factory () }\n",
        "pub fn make -> (Unit -> Int) = { rec { fn value -> Int = other (); fn other -> Int = 42 }; value }\n",
        "fn invoke action: (Unit -> Int) -> Int = action ()\npub fn probe -> Int = { fn value -> Int = 42; invoke value }\n",
        "pub fn make -> Array<Unit -> Int> = { fn value -> Int = 42; [value] }\n",
        "pub fn make -> { value: Unit -> Int } = { fn value -> Int = 42; { value: value } }\n",
    ] {
        let diagnostics = semantic_diagnostics("returned-unit-function.ssrg", source);
        assert!(diagnostics.diagnostics.is_empty(), "{source}\n{diagnostics:#?}");
    }
}

#[test]
fn returned_local_functions_distinguish_prelude_unit_from_shadowing_types() {
    for source in [
        "pub type Unit = | FakeUnit\npub fn make -> (Unit -> Int) = { fn value -> Int = 42; value }\n",
        "pub struct Unit { value: Int }\npub fn make -> (Unit -> Int) = { fn value -> Int = 42; value }\n",
        "pub type Token = | FakeUnit\nalias Unit = Token\npub fn make -> (Unit -> Int) = { fn value -> Int = 42; value }\n",
        "pub fn make<Unit> -> (Unit -> Int) = { fn value -> Int = 42; value }\n",
        "alias PreludeUnit = Unit\npub fn make<Unit> -> (PreludeUnit -> Int) = { fn value unit: Unit -> Int = 42; value }\n",
    ] {
        let diagnostics = semantic_diagnostics("returned-unit-owner.ssrg", source);
        assert_eq!(diagnostics.diagnostics.len(), 1, "{source}\n{diagnostics:#?}");
        assert_eq!(diagnostics.diagnostics[0].code, "SES-T0101");
        assert_eq!(diagnostics.diagnostics[0].message_key, "function.return-type-mismatch");
    }
    for source in [
        "pub type Unit = | FakeUnit\npub fn make -> (Unit -> Int) = { fn value unit: Unit -> Int = 42; value }\n",
        "pub fn make<Unit> -> (Unit -> Int) = { fn value unit: Unit -> Int = 42; value }\n",
        "type Unit = | FakeUnit\npub fn probe -> Int = { fn value -> Int = 42; value () }\n",
    ] {
        let diagnostics = semantic_diagnostics("returned-own-unit.ssrg", source);
        assert!(diagnostics.diagnostics.is_empty(), "{source}\n{diagnostics:#?}");
    }
}

#[test]
fn a_function_annotation_keeps_a_constructor_binder_named_int() {
    for binder in ["Int", "F"] {
        let source = format!("trait Pick<{binder}<_>> {{ fn pick<A> left: {binder}<A> -> right: {binder}<A> -> Bool }}\ninstance Pick<Maybe> {{ fn pick<A> left: Maybe<A> -> (Maybe<A> -> Bool) = {{ let bad = 9007199254740991 + 1; \\right -> True }} }}\nfn selected<{binder}<_>, A> left: {binder}<A> -> ({binder}<A> -> Bool) where Pick<{binder}> = {{ let chosen: {binder}<A> -> {binder}<A> -> Bool = pick; chosen left }}\npub effect fn main = do {{ let saved = selected (Just 1); println \"created\" }}\n");
        let diagnostics = semantic_diagnostics("constructor-function-identity.ssrg", &source);
        assert!(
            diagnostics.diagnostics.is_empty(),
            "{source}\n{diagnostics:#?}"
        );
    }
}

#[test]
fn an_own_unit_binder_keeps_the_show_alias_argument_generic() {
    for binder in ["Unit", "A"] {
        let source = format!(
            "fn selected<{binder}> -> ({binder} -> String) where Show<{binder}> = {{ \
             let display: {binder} -> String = show; \
             \\value -> display value }}\n\
             pub effect fn main = {{ let saved = selected<Int> (); println (saved 7) }}"
        );
        let diagnostics = semantic_diagnostics("own-unit-show-alias.ssrg", &source);
        assert!(
            diagnostics.diagnostics.is_empty(),
            "{source}\n{diagnostics:#?}"
        );
    }
}

#[test]
fn an_own_unit_binder_keeps_a_closed_unit_callback_alias_canonical() {
    for binder in ["Unit", "A"] {
        let source = format!(
            "alias PreludeUnit = Unit\n\
             fn invoke<A> callback: (Unit -> A) -> A = callback ()\n\
             fn selected<{binder}> -> ({binder} -> String) where Show<{binder}> = \
             \\value -> invoke (\\_: PreludeUnit -> show value)\n\
             pub effect fn main = {{ let saved = selected<Int> (); println (saved 7) }}"
        );
        let diagnostics = semantic_diagnostics("own-unit-callback-alias.ssrg", &source);
        assert!(
            diagnostics.diagnostics.is_empty(),
            "{source}\n{diagnostics:#?}"
        );
    }
}

#[test]
fn generic_and_anonymous_unit_function_arguments_do_not_coerce_each_other() {
    for source in [
        "alias PreludeUnit = Unit\nfn selected<Unit> value: Unit -> String where Show<Unit> = { let display: Unit -> String = \\_: PreludeUnit -> \"wrong\"; display value }\n",
        "fn invoke<A> callback: (Unit -> A) -> A = callback ()\nfn selected<Unit> value: Unit -> String where Show<Unit> = invoke (\\_: Unit -> show value)\n",
    ] {
        let diagnostics = semantic_diagnostics("unit-function-identity-mismatch.ssrg", source);
        assert_eq!(diagnostics.diagnostics.len(), 1, "{source}\n{diagnostics:#?}");
        assert!([
            "lambda.parameter-type-mismatch",
            "call.argument-type-mismatch",
        ].contains(&diagnostics.diagnostics[0].message_key.as_str()), "{source}\n{diagnostics:#?}");
        assert!(diagnostics.diagnostics[0].primary.start > 0);
    }
}

#[test]
fn an_omitted_function_parameter_is_not_its_own_generic_unit_binder() {
    for binder in ["Unit", "A"] {
        for application in [
            "selected<Int> ()",
            "{ let unit = (); selected<Int> unit }",
            "{ let saved = selected<Int>; saved () }",
            "{ let saved = selected; saved<Int> () }",
            "{ let saved: Unit -> Int -> Bool = selected; saved () }",
        ] {
            let source = format!("fn selected<{binder}> -> ({binder} -> Bool) = \\value -> False\npub fn probe -> Bool = {{ let next: Int -> Bool = {application}; next 1 }}\n");
            let diagnostics = semantic_diagnostics("own-unit-function-λ.ssrg", &source);
            assert!(
                diagnostics.diagnostics.is_empty(),
                "{source}\n{diagnostics:#?}"
            );
        }
    }
}

#[test]
fn an_omitted_local_function_parameter_keeps_the_anonymous_owner() {
    let source = "pub fn probe -> Bool = { fn selected<Unit> -> (Unit -> Bool) = \\value -> False; let unit = (); let next: Int -> Bool = selected<Int> unit; next 1 }\n";
    let diagnostics = semantic_diagnostics("local-unit-function-λ.ssrg", source);
    assert!(diagnostics.diagnostics.is_empty(), "{diagnostics:#?}");
}

#[test]
fn omitted_function_parameters_keep_one_checked_unit_source_stage() {
    let source = "fn selected<Unit> -> (Unit -> Bool) = \\value -> False\n";
    let typed = type_module("unit-function-λ.ssrg", source);
    let TypedDecl::Fn {
        parameters, scheme, ..
    } = &typed.declarations[0]
    else {
        panic!("{typed:#?}")
    };
    assert!(
        matches!(parameters.as_slice(), [TypedParameter::ImplicitUnit {
        type_ref: TypedType::ExternalNamed { canonical, arguments, .. }
    }] if canonical == "std/prelude::Unit" && arguments.is_empty())
    );
    assert!(
        matches!(&scheme.type_ref, TypedType::Function { parameter, .. }
        if matches!(parameter.as_ref(), TypedType::Named { name, arguments }
            if name == "Unit" && arguments.is_empty())),
        "{scheme:#?}"
    );
}

#[test]
fn an_explicit_generic_unit_parameter_remains_generic() {
    let source =
        "fn selected<Unit> value: Unit -> Unit = value\npub fn probe -> Int = selected<Int> 7\n";
    let diagnostics = semantic_diagnostics("explicit-unit-function-λ.ssrg", source);
    assert!(diagnostics.diagnostics.is_empty(), "{diagnostics:#?}");
    for argument in ["()", "{ let unit = (); unit }"] {
        let source = format!("fn selected<Unit> value: Unit -> Unit = value\npub fn probe -> Int = selected<Int> {argument}\n");
        let diagnostics = semantic_diagnostics("invalid-unit-function-λ.ssrg", &source);
        assert_eq!(
            diagnostics.diagnostics.len(),
            1,
            "{source}\n{diagnostics:#?}"
        );
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "call.argument-type-mismatch"
        );
    }
}

#[test]
fn omitted_unit_is_distinct_from_a_nominal_and_a_caller_parameter() {
    for source in [
        "type Unit = | LocalUnit\nfn selected<A> -> (A -> Bool) = \\value -> False\npub fn probe -> Bool = { let next = selected<Int> LocalUnit; next 1 }\n",
        "fn selected<Unit> -> (Unit -> Bool) = \\value -> False\npub fn probe<A> value: A -> Bool = { let next = selected<Int> value; next 1 }\n",
    ] {
        let diagnostics = semantic_diagnostics("wrong-unit-owner-λ.ssrg", source);
        assert_eq!(diagnostics.diagnostics.len(), 1, "{source}\n{diagnostics:#?}");
        assert_eq!(diagnostics.diagnostics[0].message_key, "call.argument-type-mismatch");
        assert!(diagnostics.diagnostics[0].primary.start > 0);
    }
}
