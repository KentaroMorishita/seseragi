use super::*;

/// The Effect functions whose type comes from their body, the called ones
/// before their callers. Functions that call each other keep the order of the
/// source.
pub(super) fn inferred_effect_order(resolved: &ResolvedModule) -> Vec<&SurfaceDecl> {
    let declarations = resolved
        .declarations
        .iter()
        .filter_map(|declaration| {
            let SurfaceDecl::EffectFn {
                name_span,
                return_type: None,
                inferred_contract: true,
                body: Some(_),
                ..
            } = declaration
            else {
                return None;
            };
            let symbol = resolved
                .symbols_at(*name_span)
                .find(|symbol| symbol.kind == SymbolKind::EffectFunction)?;
            Some((symbol.id, declaration))
        })
        .collect::<Vec<_>>();
    let positions = declarations
        .iter()
        .enumerate()
        .map(|(at, (symbol, _))| (*symbol, at))
        .collect::<BTreeMap<_, _>>();
    let called = |at: usize| {
        let mut called = resolved
            .references_within(declarations[at].1.span())
            .filter_map(|reference| positions.get(&reference.target?).copied())
            .collect::<Vec<_>>();
        // The last one is taken first.
        called.reverse();
        called
    };
    let mut seen = vec![false; declarations.len()];
    let mut order = Vec::new();
    for first in 0..declarations.len() {
        if std::mem::replace(&mut seen[first], true) {
            continue;
        }
        let mut open = vec![(first, called(first))];
        while let Some((at, waiting)) = open.last_mut() {
            match waiting.pop() {
                Some(next) if !seen[next] => {
                    seen[next] = true;
                    open.push((next, called(next)));
                }
                Some(_) => {}
                None => {
                    order.push(declarations[*at].1);
                    open.pop();
                }
            }
        }
    }
    order
}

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
