use super::*;
use crate::surface::parse_surface_ast;

#[test]
fn preserves_explicit_effect_contract_clauses() {
    let module = parse_surface_ast(
        "main.ssrg",
        "pub effect fn run value: Int -> Unit\nwith console: Console, Logger\nfails AppError\nwhere Show<Int> =\n  succeed ()\n",
    );

    let SurfaceDecl::EffectFn {
        inferred_contract,
        return_type,
        requirements,
        failure,
        constraints,
        body,
        ..
    } = &module.declarations[0]
    else {
        panic!("expected effect function declaration");
    };
    assert!(!inferred_contract);
    assert!(matches!(
        return_type,
        Some(TypeRef::Named { name, .. }) if name == "Unit"
    ));
    assert!(matches!(
        &requirements[0],
        SurfaceRequirement::Field { name, type_ref: TypeRef::Named { name: type_name, .. }, .. }
            if name == "console" && type_name == "Console"
    ));
    assert!(matches!(
        &requirements[1],
        SurfaceRequirement::Shorthand { name, .. } if name == "Logger"
    ));
    assert!(matches!(
        failure,
        Some(TypeRef::Named { name, .. }) if name == "AppError"
    ));
    assert_eq!(constraints[0].name, "Show");
    assert!(matches!(
        constraints[0].arguments.as_slice(),
        [TypeRef::Named { name, .. }] if name == "Int"
    ));
    assert!(body.is_some());
}

#[test]
fn a_qualified_or_applied_requirement_is_one_requirement() {
    let source = "effect fn run -> Int with c.Clock, Maybe<Int>, Console = succeed 1\n";
    let module = parse_surface_ast("main.ssrg", source);
    let SurfaceDecl::EffectFn { requirements, .. } = &module.declarations[0] else {
        panic!("expected effect function declaration");
    };
    let written = requirements
        .iter()
        .map(|requirement| {
            let SurfaceRequirement::Shorthand {
                name, arguments, ..
            } = requirement
            else {
                panic!("expected a requirement without a field name");
            };
            let span = requirement.span();
            (
                name.as_str(),
                arguments.len(),
                &source[span.start..span.end],
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        written,
        [
            ("c.Clock", 0, "c.Clock"),
            ("Maybe", 1, "Maybe<Int>"),
            ("Console", 0, "Console"),
        ]
    );
}

#[test]
fn parses_curried_effect_function_parameters() {
    let module = parse_surface_ast(
        "main.ssrg",
        "effect fn update count: MutableSignal<Int> -> message: Msg -> Unit\nfails Never =\n  dispatch message count\n",
    );

    let SurfaceDecl::EffectFn {
        parameters,
        return_type,
        failure,
        ..
    } = &module.declarations[0]
    else {
        panic!("expected effect function declaration");
    };
    assert_eq!(
        parameters
            .iter()
            .map(|parameter| parameter.name.as_str())
            .collect::<Vec<_>>(),
        vec!["count", "message"]
    );
    assert!(matches!(
        return_type,
        Some(TypeRef::Named { name, .. }) if name == "Unit"
    ));
    assert!(matches!(
        failure,
        Some(TypeRef::Named { name, .. }) if name == "Never"
    ));
}
