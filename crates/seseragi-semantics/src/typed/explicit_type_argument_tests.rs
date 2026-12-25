use super::type_module;
use crate::{semantic_diagnostics, TypedDecl, TypedExpr, TypedType};

#[test]
fn applies_explicit_call_site_type_arguments() {
    let typed = type_module(
        "artifact/explicit-call-type-arguments/main.ssrg",
        "fn identity<A> value: A -> A = value\n\
         pub let answer: Int = identity<Int> 42\n",
    );

    let TypedDecl::Let { value, .. } = &typed.declarations[1] else {
        panic!("expected typed let declaration");
    };
    assert!(matches!(
        value,
        TypedExpr::Call {
            callee,
            type_ref: TypedType::Named { name, arguments },
            ..
        } if callee.ends_with("::identity") && name == "Int" && arguments.is_empty()
    ));
}

#[test]
fn reports_explicit_call_site_type_argument_arity() {
    let diagnostics = semantic_diagnostics(
        "artifact/explicit-call-type-argument-arity/main.ssrg",
        "fn identity<A> value: A -> A = value\n\
         let answer = identity<Int, String> 42\n",
    );

    assert_eq!(diagnostics.diagnostics.len(), 1);
    assert_eq!(diagnostics.diagnostics[0].code, "SES-T0101");
    assert_eq!(
        diagnostics.diagnostics[0].message_key,
        "call.type-argument-arity-mismatch"
    );
}

#[test]
fn diagnoses_an_uninferred_generic_result_at_the_call() {
    let source = "fn empty<A> marker: Unit -> Array<A> = []\n\
                  let inferred = empty ()\n\
                  let annotated: Array<Int> = empty ()\n\
                  let explicit = empty<Int> ()\n";
    let diagnostics = semantic_diagnostics("artifact/generic-call-inference/main.ssrg", source);

    assert_eq!(diagnostics.diagnostics.len(), 1, "{diagnostics:?}");
    let diagnostic = &diagnostics.diagnostics[0];
    assert_eq!(diagnostic.code, "SES-T0101");
    assert_eq!(diagnostic.message_key, "call.type-arguments-unresolved");
    assert_eq!(
        &source[diagnostic.primary.start as usize..diagnostic.primary.end as usize],
        "empty ()"
    );
}

#[test]
fn defaults_open_effect_services_and_failure_to_their_widening_minimum() {
    let typed = type_module(
        "artifact/generic-call-widening-default/main.ssrg",
        "fn ready<R, E> value: Int -> Effect<R, E, Int> = pure value\n\
         pub let answer = ready 1\n",
    );

    let TypedDecl::Let { value, .. } = &typed.declarations[1] else {
        panic!("expected typed let declaration");
    };
    let TypedExpr::Call { type_ref, .. } = value else {
        panic!("expected a call, got {value:?}");
    };
    let TypedType::Named { name, arguments } = type_ref else {
        panic!("expected an Effect, got {type_ref:?}");
    };
    assert_eq!(name, "Effect");
    assert_eq!(
        arguments[0],
        TypedType::Record {
            fields: Vec::new(),
            closed: true,
        }
    );
    assert!(
        matches!(&arguments[1], TypedType::Named { name, arguments } if name == "Never" && arguments.is_empty()),
        "{type_ref:?}"
    );
}

#[test]
fn defaults_through_tuples_but_not_other_constructors() {
    let source = "fn paired<E> marker: Unit -> (Effect<{}, E, Int>, Int) = (pure 1, 2)\n\
                  fn boxed<E> marker: Unit -> Maybe<Effect<{}, E, Int>> = Nothing\n\
                  let pair = paired ()\n\
                  let box = boxed ()\n";
    let diagnostics =
        semantic_diagnostics("artifact/generic-call-nested-default/main.ssrg", source);

    assert_eq!(diagnostics.diagnostics.len(), 1, "{diagnostics:?}");
    let diagnostic = &diagnostics.diagnostics[0];
    assert_eq!(diagnostic.message_key, "call.type-arguments-unresolved");
    assert_eq!(
        &source[diagnostic.primary.start as usize..diagnostic.primary.end as usize],
        "boxed ()"
    );
}

#[test]
fn a_let_bound_accessor_keeps_its_nominal_field_type() {
    let source = "struct Box {\n  value: Int\n}\n\
                  let get = \\box: Box -> box.value\n\
                  let answer: Int = get (Box { value: 1 })\n";
    let diagnostics = semantic_diagnostics("artifact/let-nominal-accessor/main.ssrg", source);

    assert!(diagnostics.diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn keeps_a_parameter_ambiguous_when_one_occurrence_does_not_widen() {
    let source = "fn mixed<E> value: Int -> Effect<{}, E, Maybe<E>> = pure Nothing\n\
                  let ambiguous = mixed 1\n\
                  let explicit = mixed<String> 1\n";
    let diagnostics = semantic_diagnostics("artifact/generic-call-mixed-default/main.ssrg", source);

    assert_eq!(diagnostics.diagnostics.len(), 1, "{diagnostics:?}");
    let diagnostic = &diagnostics.diagnostics[0];
    assert_eq!(diagnostic.message_key, "call.type-arguments-unresolved");
    assert_eq!(
        &source[diagnostic.primary.start as usize..diagnostic.primary.end as usize],
        "mixed 1"
    );
}

#[test]
fn an_instance_for_a_type_that_nothing_fixes_points_at_the_value() {
    for (call, value) in [
        ("show (Right 1)", "(Right 1)"),
        ("show Nothing", "Nothing"),
        ("Nothing == Nothing", "Nothing"),
        ("Just (Right 1) == Nothing", "Just (Right 1)"),
        ("Empty == Empty", "Empty"),
        ("`${Nothing}`", "Nothing"),
    ] {
        let source = format!(
            "type Box<A> deriving Eq, Show, Debug = | Empty | Full A\nlet result = {call}\n"
        );
        let diagnostics = semantic_diagnostics("artifact/open-instance/main.ssrg", &source);
        let [diagnostic] = diagnostics.diagnostics.as_slice() else {
            panic!("{call}: {:?}", diagnostics.diagnostics);
        };
        assert_eq!(
            diagnostic.message_key, "call.type-arguments-unresolved",
            "{call}"
        );
        let span = &diagnostic.primary;
        assert_eq!(&source[span.start..span.end], value, "{call}");
    }
}

#[test]
fn an_instance_that_no_type_would_give_is_still_missing() {
    let source = "let result = Just (\\x: Int -> x) == Nothing\n";
    let diagnostics = semantic_diagnostics("artifact/open-instance/main.ssrg", source);
    assert_eq!(diagnostics.diagnostics.len(), 1);
    assert_eq!(diagnostics.diagnostics[0].code, "SES-T0201");
}

#[test]
fn a_type_that_the_called_function_makes_stays_ambiguous() {
    let source = "fn make<A> u: Unit -> Maybe<A> = Nothing\n\
                  fn isNone<A> m: Maybe<A> -> Bool = True\n\
                  let made = isNone (make ())\n\
                  let given = isNone Nothing\n";
    let diagnostics = semantic_diagnostics("artifact/open-made/main.ssrg", source);
    assert_eq!(diagnostics.diagnostics.len(), 1);
    assert_eq!(
        diagnostics.diagnostics[0].message_key,
        "call.type-arguments-unresolved"
    );
}
