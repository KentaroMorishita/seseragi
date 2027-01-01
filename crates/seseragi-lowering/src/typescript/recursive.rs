//! A narrow checked contract for ordinary recursive functions returning Effects.
//! This does not infer a return type from the body or recognize a rendered TS name.
use std::collections::{BTreeMap, BTreeSet};

use crate::core_analysis::core_term_dependencies;
use crate::{CoreFunction, CoreModule, CoreType};

use super::types::TypeScriptTypeContext;
use super::TypeScriptType;

pub(super) fn cyclic_symbols(module: &CoreModule) -> BTreeSet<String> {
    let bodies = module
        .functions
        .iter()
        .map(|function| (&function.symbol, &function.body))
        .chain(
            module
                .bindings
                .iter()
                .map(|binding| (&binding.symbol, &binding.value)),
        )
        .collect::<BTreeMap<_, _>>();
    let edges = bodies
        .iter()
        .map(|(symbol, body)| {
            let references = core_term_dependencies(body)
                .map(|free| {
                    free.names
                        .into_iter()
                        .filter(|name| bodies.contains_key(name))
                        .collect()
                })
                .unwrap_or_default();
            ((*symbol).clone(), references)
        })
        .collect();
    cyclic_members(&edges)
}

pub(super) fn providerless_effect_types(module: &CoreModule) -> BTreeMap<String, CoreType> {
    // Canonical top-level identities also include saved values between functions.
    // Local binders and imported modules cannot create an edge by spelling.
    let cyclic = cyclic_symbols(module);
    module
        .functions
        .iter()
        .filter_map(|function| {
            cyclic
                .contains(&function.symbol)
                .then(|| providerless_effect_type(module, function))
                .flatten()
                .map(|ty| (function.symbol.clone(), ty))
        })
        .collect()
}

// Iterative strongly connected components keep compiler stack and graph work
// bounded by the source symbol/edge graph, rather than searching from every fn.
fn cyclic_members(edges: &BTreeMap<String, BTreeSet<String>>) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut order = Vec::new();
    for root in edges.keys() {
        let mut stack = vec![(root.clone(), false)];
        while let Some((symbol, expanded)) = stack.pop() {
            if expanded {
                order.push(symbol);
            } else if seen.insert(symbol.clone()) {
                stack.push((symbol.clone(), true));
                stack.extend(
                    edges[&symbol]
                        .iter()
                        .rev()
                        .map(|next| (next.clone(), false)),
                );
            }
        }
    }
    let mut reverse = edges
        .keys()
        .map(|name| (name.clone(), BTreeSet::new()))
        .collect::<BTreeMap<_, _>>();
    for (symbol, references) in edges {
        for next in references {
            // providerless_effect_types keeps only references that are keys.
            reverse
                .get_mut(next)
                .expect("only known top-level edges")
                .insert(symbol.clone());
        }
    }
    seen.clear();
    let mut cyclic = BTreeSet::new();
    for root in order.into_iter().rev() {
        if seen.contains(&root) {
            continue;
        }
        let mut component = Vec::new();
        let mut stack = vec![root];
        while let Some(symbol) = stack.pop() {
            if seen.insert(symbol.clone()) {
                stack.extend(reverse[&symbol].iter().cloned());
                component.push(symbol);
            }
        }
        if component.len() > 1 || edges[&component[0]].contains(&component[0]) {
            cyclic.extend(component);
        }
    }
    cyclic
}

fn providerless_effect_type(module: &CoreModule, function: &CoreFunction) -> Option<CoreType> {
    if function.parameters.is_empty()
        || function
            .type_parameters
            .iter()
            .any(seseragi_syntax::TypeParameter::is_constructor)
        || !function.constraints.is_empty()
    {
        return None;
    }
    let type_params = function
        .type_parameters
        .iter()
        .map(|parameter| parameter.name.as_str())
        .collect::<BTreeSet<_>>();
    let checked = closed_type(module, function.value_type.as_ref()?, &type_params)?;
    let mut result = &checked;
    for parameter in &function.parameters {
        let CoreType::Function {
            parameter: expected,
            result: next,
        } = result
        else {
            return None;
        };
        let actual = closed_type(module, &parameter.type_ref, &type_params)?;
        if expected.as_ref() != &actual
            || !matches!(parameter.kind.as_str(), "named" | "implicit")
            || (parameter.kind == "implicit" && !canonical_is(&actual, "std/prelude::Unit"))
        {
            return None;
        }
        result = next;
    }
    // Source arity remains declaration metadata; returned callable stages are
    // inspected only to establish the eventual closed Effect result.
    while let CoreType::Function { result: next, .. } = result {
        result = next;
    }
    (canonical_is(result, "std/prelude::Effect")
        || canonical_is(result, "std/prelude::List")
        || canonical_is(result, "std/prelude::Array")
        || canonical_is(result, "std/prelude::Maybe")
        || matches!(result, CoreType::Record { closed: true, .. })
        || matches!(
            result,
            CoreType::ExternalNamed { canonical, .. }
                if module.structs.iter().any(|item| item.symbol == *canonical)
                    || module.adts.iter().any(|item| item.symbol == *canonical)
        ))
    .then_some(checked)
}

fn canonical_is(ty: &CoreType, owner: &str) -> bool {
    matches!(ty, CoreType::ExternalNamed { canonical, .. } if canonical == owner)
}

fn owner(module: &CoreModule, name: &str) -> Option<String> {
    if name.contains("::") {
        return Some(name.to_owned());
    }
    if let Some(structure) = module.structs.iter().find(|item| item.name == name) {
        return Some(structure.symbol.clone());
    }
    if let Some(adt) = module.adts.iter().find(|item| item.name == name) {
        return Some(adt.symbol.clone());
    }
    if module.aliases.iter().any(|local| local.name == name) {
        return None;
    }
    let mut bindings = module
        .external_type_bindings
        .iter()
        .filter(|binding| binding.spelling == name);
    if let Some(first) = bindings.next() {
        let canonical = &first.canonical;
        if let Some(spelling) = canonical.strip_prefix("std/prelude::") {
            if let Some(arity) = seseragi_semantics::prelude_type_constructor_arity(spelling) {
                if first.arity.is_some_and(|actual| actual != arity)
                    || bindings.any(|binding| {
                        binding.canonical != *canonical
                            || binding.arity.is_some_and(|actual| actual != arity)
                    })
                {
                    return None;
                }
                return Some(canonical.clone());
            }
            if crate::runtime_types::runtime_type_import(canonical).is_some()
                && bindings.all(|binding| binding.canonical == *canonical)
            {
                return Some(canonical.clone());
            }
            return None;
        }
        if crate::runtime_types::runtime_type_import(canonical).is_some()
            && bindings.all(|binding| binding.canonical == *canonical)
        {
            return Some(canonical.clone());
        }
        return None;
    }
    // Bare checked names resolve through the lexical module before the
    // language Prelude. Use its declared kind, after excluding local/imported
    // owners, rather than accepting a same-spelling nominal or scoped binder.
    let canonical = format!("std/prelude::{name}");
    if seseragi_semantics::prelude_type_constructor_arity(name).is_some()
        || crate::runtime_types::runtime_type_import(&canonical).is_some()
    {
        Some(canonical)
    } else {
        None
    }
}

fn closed_type(
    module: &CoreModule,
    ty: &CoreType,
    type_params: &BTreeSet<&str>,
) -> Option<CoreType> {
    match ty {
        CoreType::Function { parameter, result } => Some(CoreType::Function {
            parameter: Box::new(closed_type(module, parameter, type_params)?),
            result: Box::new(closed_type(module, result, type_params)?),
        }),
        CoreType::Tuple { elements } => Some(CoreType::Tuple {
            elements: elements
                .iter()
                .map(|element| closed_type(module, element, type_params))
                .collect::<Option<_>>()?,
        }),
        CoreType::Record {
            closed: true,
            fields,
        } => Some(CoreType::Record {
            closed: true,
            fields: fields
                .iter()
                .map(|field| {
                    Some(crate::CoreRecordField {
                        name: field.name.clone(),
                        optional: field.optional,
                        type_ref: closed_type(module, &field.type_ref, type_params)?,
                    })
                })
                .collect::<Option<_>>()?,
        }),
        CoreType::Named { name, arguments }
            if arguments.is_empty() && type_params.contains(name.as_str()) =>
        {
            Some(CoreType::Named {
                name: name.clone(),
                arguments: Vec::new(),
            })
        }
        CoreType::Named { name, arguments } => {
            named_type(module, owner(module, name)?, arguments, type_params)
        }
        CoreType::ExternalNamed {
            canonical,
            arguments,
            ..
        } => named_type(module, canonical.clone(), arguments, type_params),
        _ => None,
    }
}

fn named_type(
    module: &CoreModule,
    canonical: String,
    arguments: &[CoreType],
    type_params: &BTreeSet<&str>,
) -> Option<CoreType> {
    let Some(name) = canonical.strip_prefix("std/prelude::") else {
        if let Some(structure) = module.structs.iter().find(|item| item.symbol == canonical) {
            if structure.type_parameters.len() != arguments.len()
                || structure
                    .type_parameters
                    .iter()
                    .any(seseragi_syntax::TypeParameter::is_constructor)
            {
                return None;
            }
            let arguments = arguments
                .iter()
                .map(|argument| closed_type(module, argument, type_params))
                .collect::<Option<_>>()?;
            return Some(CoreType::ExternalNamed {
                name: structure.name.clone(),
                canonical,
                arguments,
            });
        }
        if let Some(adt) = module.adts.iter().find(|item| item.symbol == canonical) {
            if adt.type_parameters.len() != arguments.len()
                || adt
                    .type_parameters
                    .iter()
                    .any(seseragi_syntax::TypeParameter::is_constructor)
            {
                return None;
            }
            let arguments = arguments
                .iter()
                .map(|argument| closed_type(module, argument, type_params))
                .collect::<Option<_>>()?;
            return Some(CoreType::ExternalNamed {
                name: adt.name.clone(),
                canonical,
                arguments,
            });
        }
        if crate::runtime_types::runtime_type_import(&canonical).is_none() {
            return None;
        }
        let arguments = arguments
            .iter()
            .map(|argument| closed_type(module, argument, type_params))
            .collect::<Option<_>>()?;
        let name = canonical.rsplit("::").next().unwrap_or(&canonical);
        return Some(CoreType::ExternalNamed {
            name: name.to_owned(),
            canonical,
            arguments,
        });
    };
    if let Some(arity) = seseragi_semantics::prelude_type_constructor_arity(name) {
        if module.external_type_bindings.iter().any(|binding| {
            binding.canonical == canonical && binding.arity.is_some_and(|actual| actual != arity)
        }) {
            return None;
        }
    } else if crate::runtime_types::runtime_type_import(&canonical).is_none() {
        return None;
    }
    let arguments = match (name, arguments) {
        ("Unit" | "Never" | "Bool" | "Int" | "Float" | "Char" | "String", []) => Vec::new(),
        ("Maybe" | "List" | "Array", [_]) | ("Either", [_, _]) => arguments
            .iter()
            .map(|argument| closed_type(module, argument, type_params))
            .collect::<Option<_>>()?,
        ("Effect", [requirements @ CoreType::Record { closed: true, .. }, failure, success]) => {
            vec![
                closed_type(module, requirements, type_params)?,
                closed_type(module, failure, type_params)?,
                closed_type(module, success, type_params)?,
            ]
        }
        _ if !matches!(
            name,
            "Unit"
                | "Never"
                | "Bool"
                | "Int"
                | "Float"
                | "Char"
                | "String"
                | "Maybe"
                | "List"
                | "Array"
                | "Either"
                | "Effect"
        ) && crate::runtime_types::runtime_type_import(&canonical).is_some()
            && seseragi_semantics::prelude_type_constructor_arity(name)
                .is_none_or(|arity| arguments.len() == arity as usize) =>
        {
            arguments
                .iter()
                .map(|argument| closed_type(module, argument, type_params))
                .collect::<Option<_>>()?
        }
        _ => return None,
    };
    Some(CoreType::ExternalNamed {
        name: name.to_owned(),
        canonical,
        arguments,
    })
}

/// Only the canonical closed tree returned above reaches this renderer. Its
/// Effect import name comes from the same runtime import plan as the annotation.
#[cfg(test)]
pub(super) fn annotation(
    checked: &CoreType,
    names: &TypeScriptTypeContext,
) -> Option<TypeScriptType> {
    annotation_with_structs(checked, names, &BTreeMap::new())
}

pub(super) fn annotation_with_structs(
    checked: &CoreType,
    names: &TypeScriptTypeContext,
    structs: &BTreeMap<String, String>,
) -> Option<TypeScriptType> {
    Some(match checked {
        CoreType::Function { parameter, result } => TypeScriptType::Function {
            parameter: Box::new(annotation_with_structs(parameter, names, structs)?),
            result: Box::new(annotation_with_structs(result, names, structs)?),
        },
        CoreType::Tuple { elements } => TypeScriptType::Tuple {
            elements: elements
                .iter()
                .map(|element| annotation_with_structs(element, names, structs))
                .collect::<Option<_>>()?,
        },
        CoreType::Record {
            closed: true,
            fields,
        } => TypeScriptType::Record {
            fields: fields
                .iter()
                .map(|field| {
                    Some(super::TypeScriptRecordTypeField {
                        name: field.name.clone(),
                        optional: field.optional,
                        type_ref: annotation_with_structs(&field.type_ref, names, structs)?,
                    })
                })
                .collect::<Option<_>>()?,
        },
        CoreType::Named { name, arguments } if arguments.is_empty() => TypeScriptType::Reference {
            name: name.clone(),
            arguments: Vec::new(),
        },
        CoreType::ExternalNamed {
            canonical,
            arguments,
            ..
        } => match (canonical.as_str(), arguments.as_slice()) {
            ("std/prelude::Unit", []) => TypeScriptType::Undefined,
            ("std/prelude::Never", []) => TypeScriptType::Never,
            ("std/prelude::Bool", []) => TypeScriptType::Boolean,
            ("std/prelude::Int" | "std/prelude::Float", []) => TypeScriptType::Number,
            ("std/prelude::Char" | "std/prelude::String", []) => TypeScriptType::String,
            ("std/prelude::Maybe", [value]) => TypeScriptType::Maybe {
                element: Box::new(annotation_with_structs(value, names, structs)?),
            },
            ("std/prelude::List", [value]) => TypeScriptType::List {
                element: Box::new(annotation_with_structs(value, names, structs)?),
            },
            ("std/prelude::Array", [value]) => TypeScriptType::Array {
                element: Box::new(annotation_with_structs(value, names, structs)?),
            },
            ("std/prelude::Either", [error, value]) => TypeScriptType::Either {
                error: Box::new(annotation_with_structs(error, names, structs)?),
                value: Box::new(annotation_with_structs(value, names, structs)?),
            },
            ("std/prelude::Effect", [requirements, error, value]) => TypeScriptType::Reference {
                name: names.get("std/prelude::Effect")?.clone(),
                arguments: vec![
                    annotation_with_structs(requirements, names, structs)?,
                    annotation_with_structs(error, names, structs)?,
                    annotation_with_structs(value, names, structs)?,
                ],
            },
            (canonical, arguments) if structs.contains_key(canonical) => {
                TypeScriptType::Reference {
                    name: structs.get(canonical)?.clone(),
                    arguments: arguments
                        .iter()
                        .map(|argument| annotation_with_structs(argument, names, structs))
                        .collect::<Option<_>>()?,
                }
            }
            (canonical, arguments)
                if crate::runtime_types::runtime_type_import(canonical).is_some() =>
            {
                TypeScriptType::Reference {
                    name: names.get(canonical)?.clone(),
                    arguments: arguments
                        .iter()
                        .map(|argument| annotation_with_structs(argument, names, structs))
                        .collect::<Option<_>>()?,
                }
            }
            _ => return None,
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
