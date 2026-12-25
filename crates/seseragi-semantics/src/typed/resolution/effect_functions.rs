use super::*;

/// `mapError` and `fromEither` are the functions of `std/effect`, which the
/// Prelude also names. An Effect body types a direct call by itself; every
/// other use takes the declared signature from here.
fn callable(
    symbol: &str,
    type_parameters: &[&str],
    parameters: Vec<TypedType>,
    failure: &str,
) -> TopLevelPureFunction {
    let type_parameters = type_parameters
        .iter()
        .map(|name| seseragi_syntax::TypeParameter::value(*name))
        .collect::<Vec<_>>();
    let result = effect(failure);
    TopLevelPureFunction {
        symbol: symbol.to_owned(),
        trait_identity: None,
        trait_method: None,
        constraints: vec![],
        constraint_identities: vec![],
        semantic_parameters: parameters
            .iter()
            .map(|parameter| standard_scheme_value(parameter, &type_parameters).key)
            .collect(),
        semantic_result: standard_scheme_value(&result, &type_parameters).key,
        type_parameters,
        parameters,
        result,
    }
}

fn effect(failure: &str) -> TypedType {
    named_type_with(
        "Effect",
        vec![named_type("R"), named_type(failure), named_type("A")],
    )
}

pub(super) fn map_error_callable() -> TopLevelPureFunction {
    callable(
        "std/effect::mapError",
        &["R", "E", "F", "A"],
        vec![
            TypedType::Function {
                parameter: Box::new(named_type("E")),
                result: Box::new(named_type("F")),
            },
            effect("E"),
        ],
        "F",
    )
}

pub(super) fn from_either_callable() -> TopLevelPureFunction {
    callable(
        "std/effect::fromEither",
        &["R", "E", "A"],
        vec![named_type_with(
            "Either",
            vec![named_type("E"), named_type("A")],
        )],
        "E",
    )
}
