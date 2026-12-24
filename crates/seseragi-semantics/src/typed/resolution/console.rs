use super::*;

/// These declarations belong to Prelude, independently of a caller's local
/// type names and binders. Direct Effect syntax and saved callable values use
/// the same ordinary application checker and the same one source parameter.
pub(super) fn callable(canonical: &str) -> Option<TopLevelPureFunction> {
    if !matches!(canonical, "std/prelude::print" | "std/prelude::println") {
        return None;
    }
    let primitive = |name: &str| TypedType::ExternalNamed {
        name: name.to_owned(),
        canonical: format!("std/prelude::{name}"),
        arguments: vec![],
    };
    let parameter = primitive("String");
    let result = TypedType::Named {
        name: "Effect".into(),
        arguments: vec![
            TypedType::Record {
                closed: true,
                fields: vec![crate::TypedRecordField {
                    name: "console".into(),
                    optional: false,
                    type_ref: primitive("Console"),
                }],
            },
            primitive("ConsoleError"),
            named_type("Unit"),
        ],
    };
    Some(TopLevelPureFunction {
        symbol: canonical.to_owned(),
        trait_identity: None,
        trait_method: None,
        type_parameters: vec![],
        constraints: vec![],
        constraint_identities: vec![],
        semantic_parameters: vec![standard_scheme_value(&parameter, &[]).key],
        semantic_result: standard_scheme_value(&result, &[]).key,
        parameters: vec![parameter],
        result,
    })
}

/// `printValue` of `std/console`, which the Prelude also names.
pub(super) fn print_value_callable() -> TopLevelPureFunction {
    let print = callable("std/prelude::print").expect("standard Console declaration");
    let type_parameters = vec![seseragi_syntax::TypeParameter::value("A")];
    let parameter = named_type("A");
    TopLevelPureFunction {
        symbol: "std/console::printValue".to_owned(),
        constraints: vec![crate::TypedConstraint {
            name: "Show".to_owned(),
            arguments: vec![parameter.clone()],
        }],
        constraint_identities: vec![Some("std/prelude::Show".to_owned())],
        semantic_parameters: vec![standard_scheme_value(&parameter, &type_parameters).key],
        parameters: vec![parameter],
        type_parameters,
        ..print
    }
}
