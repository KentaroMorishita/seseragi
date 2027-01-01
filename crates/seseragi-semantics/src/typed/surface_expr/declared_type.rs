//! What the declaration of a generic function fixes about its arguments.
//!
//! In `fn gen<A> r: { o: O, a: A }`, every call gives `r.o` the type `O`. Only
//! the type of `r.a` depends on the arguments. A declared type is the type of
//! the parameter with holes in place of what the type parameters decide.

use std::cell::RefCell;
use std::collections::BTreeMap;

use super::open_branch::fill_children;
use crate::typed::functions::{substitute_type_parameters, TopLevelPureFunction};
use crate::typed::semantic_types::{SemanticTypeKey, SemanticValueType};
use crate::typed::typed_type_contains_hole;
use crate::TypedType;

/// The declared type of the argument at `index`. What `result`, the declared
/// type of the whole call, decides about the type parameters is filled in: for
/// `{ o: O }` in `Just { o: { y: 1 } }`.
pub(super) fn argument(
    signature: &TopLevelPureFunction,
    index: usize,
    result: Option<&TypedType>,
) -> Option<TypedType> {
    let parameter = signature.parameters.get(index)?;
    if matches!(parameter, TypedType::Function { .. } | TypedType::Hole) {
        return None;
    }
    let mut fixed = signature
        .type_parameters
        .iter()
        .map(|parameter| (parameter.name.clone(), TypedType::Hole))
        .collect::<BTreeMap<_, _>>();
    if let Some(result) = result {
        fill(&signature.result, result, &mut fixed);
    }
    Some(substitute_type_parameters(parameter, &fixed))
}

pub(super) fn field<'a>(declared: Option<&'a TypedType>, name: &str) -> Option<&'a TypedType> {
    let Some(TypedType::Record { fields, .. }) = declared else {
        return None;
    };
    fields
        .iter()
        .find(|field| field.name == name)
        .map(|field| &field.type_ref)
}

/// Gives the fields of the solved type of a literal the types that are
/// declared for them. `known` holds the checked form of the declared types.
pub(super) fn with_declared_fields(
    solved: SemanticValueType,
    known: &SemanticValueType,
    declared: &TypedType,
) -> SemanticValueType {
    match declared {
        TypedType::Record { .. } => with_record_fields(solved, known, declared),
        TypedType::Tuple { elements: children }
        | TypedType::Named {
            arguments: children,
            ..
        }
        | TypedType::ExternalNamed {
            arguments: children,
            ..
        } => {
            // The children come in the order of the declared type.
            let children = RefCell::new(children.iter());
            fill_children(
                &solved,
                known,
                &|solved, known| match children.borrow_mut().next() {
                    Some(declared) => with_declared_fields(solved.clone(), known, declared),
                    None => solved.clone(),
                },
            )
            .unwrap_or(solved)
        }
        _ => solved,
    }
}

fn with_record_fields(
    solved: SemanticValueType,
    known: &SemanticValueType,
    declared: &TypedType,
) -> SemanticValueType {
    let (
        TypedType::Record { closed, mut fields },
        SemanticTypeKey::Record(mut values),
        SemanticTypeKey::Record(known),
    ) = (solved.type_ref.clone(), solved.key.clone(), &known.key)
    else {
        return solved;
    };
    for item in &mut fields {
        let (Some(declared), Some(value), Some(known)) = (
            field(Some(declared), &item.name),
            values.get_mut(&item.name),
            known.get(&item.name),
        ) else {
            continue;
        };
        *value = if typed_type_contains_hole(declared) {
            with_declared_fields(value.clone(), known, declared)
        } else {
            known.clone()
        };
        item.type_ref = value.type_ref.clone();
    }
    SemanticValueType {
        type_ref: TypedType::Record { closed, fields },
        key: SemanticTypeKey::Record(values),
    }
}

/// Reads off `actual` what the type parameters in `template` stand for.
fn fill(template: &TypedType, actual: &TypedType, fixed: &mut BTreeMap<String, TypedType>) {
    match (template, actual) {
        (
            TypedType::Named {
                name,
                arguments: template,
                ..
            },
            _,
        ) if template.is_empty() && fixed.contains_key(name) => {
            fixed.insert(name.clone(), actual.clone());
        }
        (
            TypedType::Named {
                name,
                arguments: template,
                ..
            },
            TypedType::Named {
                name: actual_name,
                arguments: actual,
                ..
            },
        ) if name == actual_name && template.len() == actual.len() => {
            for (template, actual) in template.iter().zip(actual) {
                fill(template, actual, fixed);
            }
        }
        (
            TypedType::ExternalNamed {
                canonical,
                arguments: template,
                ..
            },
            TypedType::ExternalNamed {
                canonical: actual_canonical,
                arguments: actual,
                ..
            },
        ) if canonical == actual_canonical && template.len() == actual.len() => {
            for (template, actual) in template.iter().zip(actual) {
                fill(template, actual, fixed);
            }
        }
        (TypedType::Tuple { elements: template }, TypedType::Tuple { elements: actual })
            if template.len() == actual.len() =>
        {
            for (template, actual) in template.iter().zip(actual) {
                fill(template, actual, fixed);
            }
        }
        _ => {}
    }
}
