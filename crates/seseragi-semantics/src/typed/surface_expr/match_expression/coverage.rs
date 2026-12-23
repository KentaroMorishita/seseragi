use std::cmp::Ordering;

use crate::typed::pure_issues::MissingPattern;
use crate::typed::semantic_types::{SemanticTypeKey, SemanticValueType};
use crate::{SymbolId, SymbolKind, SymbolNamespace, TypedType};

use super::super::pattern::{CoveragePattern, LiteralPattern};
use super::super::{primitive_type_is, PureExpressionContext};

// Bound source complexity, not the cardinality of a type's value domain.
const MAX_STEPS: usize = 100_000;
const MAX_DEPTH: usize = 256;
// A longer list is cut, since nobody reads or fills in that many arms at once.
const MAX_MISSING: usize = 32;

#[derive(Clone, Debug, Eq, PartialEq)]
enum Constructor {
    Literal(LiteralPattern),
    Adt(SymbolId),
    Tuple,
    Record(Vec<(String, bool)>),
    /// A struct has named fields, all of them required.
    Struct(SymbolId, Vec<String>),
    Empty(bool),
    Cons(bool),
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Pattern {
    Any,
    Never,
    Constructor(Constructor, Vec<Pattern>),
}

struct Signature {
    constructor: Constructor,
    fields: Vec<SemanticValueType>,
}

pub(super) struct CoverageResult {
    pub(super) unreachable: Vec<usize>,
    /// In declaration order. Never empty when the match is not exhaustive.
    pub(super) missing: Vec<MissingPattern>,
    /// More patterns are missing than `missing` lists.
    pub(super) more_missing: bool,
    pub(super) limited: bool,
}

pub(super) fn analyze_coverage(
    value: &SemanticValueType,
    context: &PureExpressionContext<'_>,
    arms: &[(CoveragePattern, bool)],
) -> CoverageResult {
    let mut matrix = Vec::new();
    let mut unreachable = Vec::new();
    let mut steps = MAX_STEPS;
    for (index, (pattern, guarded)) in arms.iter().enumerate() {
        let Ok(pattern) = normalize(pattern, value, context, 0) else {
            return CoverageResult {
                unreachable,
                missing: Vec::new(),
                more_missing: false,
                limited: true,
            };
        };
        match useful(
            &matrix,
            &[pattern.clone()],
            std::slice::from_ref(value),
            context,
            &mut steps,
            0,
        ) {
            Ok(None) => unreachable.push(index),
            Ok(Some(_)) => {
                if !guarded {
                    matrix.push(vec![pattern]);
                }
            }
            Err(()) => {
                return CoverageResult {
                    unreachable,
                    missing: Vec::new(),
                    more_missing: false,
                    limited: true,
                }
            }
        }
    }
    match missing_patterns(matrix, value, context, &mut steps) {
        Ok((missing, more_missing)) => CoverageResult {
            unreachable,
            missing: missing
                .iter()
                .map(|pattern| missing_pattern(pattern, context))
                .collect(),
            more_missing,
            limited: false,
        },
        Err(()) => CoverageResult {
            unreachable,
            missing: Vec::new(),
            more_missing: false,
            limited: true,
        },
    }
}

/// The patterns that together make the match exhaustive, and whether there
/// are more. Each one found counts as an arm for the next search.
fn missing_patterns(
    mut matrix: Vec<Vec<Pattern>>,
    value: &SemanticValueType,
    context: &PureExpressionContext<'_>,
    steps: &mut usize,
) -> Result<(Vec<Pattern>, bool), ()> {
    let mut missing = Vec::new();
    let mut more = false;
    loop {
        let found = useful(
            &matrix,
            &[Pattern::Any],
            std::slice::from_ref(value),
            context,
            steps,
            0,
        );
        let mut witness = match found {
            Ok(Some(mut witness)) => witness.remove(0),
            Ok(None) => break,
            Err(()) if missing.is_empty() => return Err(()),
            Err(()) => {
                more = true;
                break;
            }
        };
        if missing.len() == MAX_MISSING {
            more = true;
            break;
        }
        // Without an arm for any constructor, the first of them stands for all.
        if witness == Pattern::Any {
            let heads = signatures(value, context);
            if let Some(head) = heads.first().filter(|head| {
                !matches!(
                    head.constructor,
                    Constructor::Tuple | Constructor::Record(_) | Constructor::Struct(..)
                )
            }) {
                witness = Pattern::Constructor(
                    head.constructor.clone(),
                    vec![Pattern::Any; head.fields.len()],
                );
            }
        }
        matrix.push(vec![witness.clone()]);
        missing.push(witness);
    }
    missing.sort_by(|left, right| declaration_order(left, right, value, context));
    Ok((missing, more))
}

/// Orders patterns by the declaration of their constructors, from the outside
/// in and from left to right.
fn declaration_order(
    left: &Pattern,
    right: &Pattern,
    value: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> Ordering {
    let (Pattern::Constructor(left, left_fields), Pattern::Constructor(right, right_fields)) =
        (left, right)
    else {
        return Ordering::Equal;
    };
    let heads = signatures(value, context);
    let position = |constructor: &Constructor| {
        heads
            .iter()
            .position(|head| head.constructor == *constructor)
    };
    let (left, right) = (position(left), position(right));
    if left != right {
        return left.cmp(&right);
    }
    let Some(head) = left.map(|index| &heads[index]) else {
        return Ordering::Equal;
    };
    left_fields
        .iter()
        .zip(right_fields)
        .zip(&head.fields)
        .map(|((left, right), field)| declaration_order(left, right, field, context))
        .find(|order| order.is_ne())
        .unwrap_or(Ordering::Equal)
}

// Constructor specialization consumes finite source-pattern structure. Recursive
// type payloads are inspected only when a pattern demands them; no recursive type
// or Cartesian product is eagerly enumerated.
fn useful(
    matrix: &[Vec<Pattern>],
    candidate: &[Pattern],
    types: &[SemanticValueType],
    context: &PureExpressionContext<'_>,
    steps: &mut usize,
    depth: usize,
) -> Result<Option<Vec<Pattern>>, ()> {
    if candidate.iter().any(contains_never) {
        return Ok(None);
    }
    if matrix
        .iter()
        .any(|row| row.iter().all(|pattern| *pattern == Pattern::Any))
    {
        return Ok(None);
    }
    if matrix.is_empty() {
        return Ok(Some(candidate.to_vec()));
    }
    if candidate.is_empty() {
        return Ok(Some(Vec::new()));
    }
    if depth >= MAX_DEPTH || *steps == 0 {
        return Err(());
    }
    *steps -= 1;
    let signatures = signatures(&types[0], context);
    if let Pattern::Constructor(constructor, fields) = &candidate[0] {
        let field_types = signatures
            .iter()
            .find(|signature| signature.constructor == *constructor)
            .map(|signature| signature.fields.clone())
            .unwrap_or_default();
        let mut specialized_candidate = fields.clone();
        specialized_candidate.extend_from_slice(&candidate[1..]);
        let mut specialized_types = field_types;
        specialized_types.extend_from_slice(&types[1..]);
        let specialized = specialize(matrix, constructor, fields.len());
        return useful(
            &specialized,
            &specialized_candidate,
            &specialized_types,
            context,
            steps,
            depth + 1,
        )
        .map(|witness| {
            witness.map(|mut witness| {
                let tail = witness.split_off(fields.len());
                let mut result = vec![Pattern::Constructor(constructor.clone(), witness)];
                result.extend(tail);
                result
            })
        });
    }
    let complete = !signatures.is_empty() && signatures.iter().all(|signature| {
        matrix.iter().any(|row| matches!(&row[0], Pattern::Constructor(constructor, _) if *constructor == signature.constructor))
    });
    if complete {
        for signature in signatures {
            let arity = signature.fields.len();
            let specialized = specialize(matrix, &signature.constructor, signature.fields.len());
            let mut specialized_candidate = vec![Pattern::Any; signature.fields.len()];
            specialized_candidate.extend_from_slice(&candidate[1..]);
            let mut specialized_types = signature.fields;
            specialized_types.extend_from_slice(&types[1..]);
            if let Some(mut witness) = useful(
                &specialized,
                &specialized_candidate,
                &specialized_types,
                context,
                steps,
                depth + 1,
            )? {
                let tail = witness.split_off(arity);
                let mut result = vec![Pattern::Constructor(signature.constructor, witness)];
                result.extend(tail);
                return Ok(Some(result));
            }
        }
        Ok(None)
    } else {
        let default = matrix
            .iter()
            .filter(|row| row[0] == Pattern::Any)
            .map(|row| row[1..].to_vec())
            .collect::<Vec<_>>();
        let witness = useful(
            &default,
            &candidate[1..],
            &types[1..],
            context,
            steps,
            depth + 1,
        )?;
        Ok(witness.map(|mut tail| {
            let missing = signatures.iter().find(|signature| {
                !matrix.iter().any(|row| matches!(&row[0], Pattern::Constructor(constructor, _) if *constructor == signature.constructor))
            });
            let first = missing.map_or(Pattern::Any, |signature| {
                Pattern::Constructor(signature.constructor.clone(), vec![Pattern::Any; signature.fields.len()])
            });
            tail.insert(0, first);
            tail
        }))
    }
}

fn contains_never(pattern: &Pattern) -> bool {
    match pattern {
        Pattern::Never => true,
        Pattern::Constructor(_, fields) => fields.iter().any(contains_never),
        Pattern::Any => false,
    }
}

fn specialize(
    matrix: &[Vec<Pattern>],
    constructor: &Constructor,
    arity: usize,
) -> Vec<Vec<Pattern>> {
    matrix
        .iter()
        .filter_map(|row| {
            let mut fields = match &row[0] {
                Pattern::Any => vec![Pattern::Any; arity],
                Pattern::Constructor(found, fields) if found == constructor => fields.clone(),
                _ => return None,
            };
            fields.extend_from_slice(&row[1..]);
            Some(fields)
        })
        .collect()
}

fn signatures(value: &SemanticValueType, context: &PureExpressionContext<'_>) -> Vec<Signature> {
    if let Some((owner, arguments)) = context.semantic_types().closed_adt(&value.key) {
        return context
            .semantic_types()
            .adt(owner)
            .map(|adt| {
                adt.variants
                    .iter()
                    .map(|variant| Signature {
                        constructor: Constructor::Adt(variant.constructor),
                        fields: variant
                            .payload
                            .iter()
                            .map(|payload| {
                                context
                                    .semantic_types()
                                    .instantiate_payload(owner, arguments, payload)
                            })
                            .collect(),
                    })
                    .collect()
            })
            .unwrap_or_default();
    }
    match &value.key {
        SemanticTypeKey::NamedGeneric { name, arguments }
            if (name == "Array" || name == "List") && arguments.len() == 1 =>
        {
            let is_list = name == "List";
            return vec![
                Signature {
                    constructor: Constructor::Empty(is_list),
                    fields: Vec::new(),
                },
                Signature {
                    constructor: Constructor::Cons(is_list),
                    fields: vec![arguments[0].clone(), value.clone()],
                },
            ];
        }
        SemanticTypeKey::Struct { owner, arguments } => {
            let fields = context
                .semantic_types()
                .instantiate_struct_fields(*owner, arguments)
                .unwrap_or_default();
            return vec![Signature {
                constructor: Constructor::Struct(
                    *owner,
                    fields.iter().map(|field| field.name.clone()).collect(),
                ),
                fields: fields.into_iter().map(|field| field.type_ref).collect(),
            }];
        }
        _ => {}
    }
    match &value.type_ref {
        TypedType::Tuple { elements } if matches!(&value.key, SemanticTypeKey::Tuple(keys) if keys.len() != elements.len()) => {
            Vec::new()
        }
        TypedType::Tuple { elements } => vec![Signature {
            constructor: Constructor::Tuple,
            fields: elements
                .iter()
                .enumerate()
                .map(|(index, field)| {
                    let mut field = context.semantic_value_from_typed_type(field);
                    if let SemanticTypeKey::Tuple(keys) = &value.key {
                        if let Some(key) = keys.get(index) {
                            field.key = key.clone();
                        }
                    }
                    field
                })
                .collect(),
        }],
        TypedType::Record { fields, .. } => vec![Signature {
            constructor: Constructor::Record(
                fields
                    .iter()
                    .map(|field| (field.name.clone(), field.optional))
                    .collect(),
            ),
            fields: fields
                .iter()
                .map(|field| {
                    let value = match &value.key {
                        SemanticTypeKey::Record(values) => values.get(&field.name).cloned(),
                        _ => None,
                    }
                    .unwrap_or_else(|| context.semantic_value_from_typed_type(&field.type_ref));
                    if field.optional {
                        super::super::fallback::maybe_type(value, context)
                    } else {
                        value
                    }
                })
                .collect(),
        }],
        _ if primitive_type_is(&value.type_ref, &value.key, "Bool") => [false, true]
            .into_iter()
            .map(|value| Signature {
                constructor: Constructor::Literal(LiteralPattern::Boolean(value)),
                fields: Vec::new(),
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn normalize(
    pattern: &CoveragePattern,
    value: &SemanticValueType,
    context: &PureExpressionContext<'_>,
    depth: usize,
) -> Result<Pattern, ()> {
    if depth >= MAX_DEPTH {
        return Err(());
    }
    if matches!(pattern, CoveragePattern::Any) {
        return Ok(Pattern::Any);
    }
    let heads = signatures(value, context);
    let (constructor, fields) = match pattern {
        CoveragePattern::Any => return Ok(Pattern::Any),
        CoveragePattern::Never => return Ok(Pattern::Never),
        CoveragePattern::Invalid => return Err(()),
        CoveragePattern::Literal(literal) => {
            return Ok(Pattern::Constructor(
                Constructor::Literal(literal.clone()),
                Vec::new(),
            ))
        }
        CoveragePattern::Constructor {
            constructor,
            argument,
            ..
        } => (
            Constructor::Adt(*constructor),
            argument
                .iter()
                .map(|argument| argument.as_ref().clone())
                .collect::<Vec<_>>(),
        ),
        CoveragePattern::Tuple(fields) => (Constructor::Tuple, fields.clone()),
        CoveragePattern::Record(fields) => {
            let Some(head) = heads.first() else {
                return Err(());
            };
            let names = match &head.constructor {
                Constructor::Record(names) => names.iter().map(|(name, _)| name).collect(),
                Constructor::Struct(_, names) => names.iter().collect::<Vec<_>>(),
                _ => return Err(()),
            };
            (
                head.constructor.clone(),
                names
                    .iter()
                    .map(|name| {
                        fields
                            .iter()
                            .find(|(field, _)| field == *name)
                            .map_or(CoveragePattern::Any, |(_, pattern)| pattern.clone())
                    })
                    .collect(),
            )
        }
        CoveragePattern::Array { elements, has_rest }
        | CoveragePattern::List { elements, has_rest } => {
            // A flat surface Vec becomes a recursive Cons tree. Bound the
            // resulting tree *before* allocation/clone/drop, not only when
            // usefulness later traverses it. Nested element depth includes
            // its position along that prefix.
            if depth.saturating_add(elements.len()) >= MAX_DEPTH {
                return Err(());
            }
            let is_list = matches!(pattern, CoveragePattern::List { .. });
            let Some(head) = heads
                .iter()
                .find(|head| head.constructor == Constructor::Cons(is_list))
            else {
                return Err(());
            };
            let mut tail = if *has_rest {
                Pattern::Any
            } else {
                Pattern::Constructor(Constructor::Empty(is_list), Vec::new())
            };
            for (index, element) in elements.iter().enumerate().rev() {
                tail = Pattern::Constructor(
                    Constructor::Cons(is_list),
                    vec![
                        normalize(element, &head.fields[0], context, depth + index + 1)?,
                        tail,
                    ],
                );
            }
            return Ok(tail);
        }
    };
    let Some(head) = heads.iter().find(|head| head.constructor == constructor) else {
        return Err(());
    };
    if head.fields.len() != fields.len() {
        return Err(());
    }
    Ok(Pattern::Constructor(
        constructor,
        fields
            .iter()
            .zip(&head.fields)
            .map(|(pattern, field)| normalize(pattern, field, context, depth + 1))
            .collect::<Result<Vec<_>, _>>()?,
    ))
}

fn missing_pattern(pattern: &Pattern, context: &PureExpressionContext<'_>) -> MissingPattern {
    let mut in_scope = true;
    let text = render(pattern, context, &mut in_scope);
    let subject = match pattern {
        // `Blue _` is handled as `Blue`.
        Pattern::Constructor(Constructor::Adt(_), fields)
            if fields.iter().all(|field| *field == Pattern::Any) =>
        {
            text.trim_end_matches(" _").to_owned()
        }
        _ => text.clone(),
    };
    MissingPattern {
        text,
        subject,
        in_scope,
    }
}

/// The name that refers to a constructor or a struct in this module, such as
/// `Red` or `colors.Red`. A type can be in scope without its constructors.
fn name_in_scope(
    symbol: SymbolId,
    namespace: SymbolNamespace,
    context: &PureExpressionContext<'_>,
) -> Option<String> {
    let resolved = context.resolved();
    let imports = || {
        resolved
            .imports
            .iter()
            .filter(|import| import.symbol == symbol)
    };
    if let Some(import) = imports().find(|import| import.in_scope) {
        return Some(import.local_name.clone());
    }
    if imports().next().is_some() {
        // `import * as colors` brings a member into scope when it is used.
        return imports().find_map(|import| {
            let members = format!("{}::*", import.module);
            resolved
                .symbols
                .iter()
                .find(|symbol| {
                    symbol.kind == SymbolKind::ModuleImport
                        && symbol.canonical.as_ref() == Some(&members)
                })
                .map(|symbol| format!("{}.{}", symbol.spelling, import.export.name))
        });
    }
    let spelling = spelling(symbol, context)?;
    // A name declared here can hide one of the prelude.
    let hidden = resolved.symbols.iter().any(|other| {
        other.namespace == namespace
            && !matches!(
                other.kind,
                SymbolKind::PatternBinding | SymbolKind::TypeParameter
            )
            && other.spelling == spelling
            && other.id != symbol
    });
    (!hidden).then_some(spelling)
}

fn spelling(symbol: SymbolId, context: &PureExpressionContext<'_>) -> Option<String> {
    context
        .resolved()
        .symbols
        .iter()
        .find(|candidate| candidate.id == symbol)
        .map(|symbol| symbol.spelling.clone())
}

/// `in_scope` becomes `false` when a constructor has no name in this module.
fn render(pattern: &Pattern, context: &PureExpressionContext<'_>, in_scope: &mut bool) -> String {
    let Pattern::Constructor(constructor, fields) = pattern else {
        return "_".to_owned();
    };
    let values = fields
        .iter()
        .map(|field| render(field, context, in_scope))
        .collect::<Vec<_>>();
    let mut name = |symbol: SymbolId, namespace: SymbolNamespace| {
        let name = name_in_scope(symbol, namespace, context);
        *in_scope &= name.is_some();
        name.or_else(|| spelling(symbol, context))
            .unwrap_or_else(|| "_".to_owned())
    };
    match constructor {
        Constructor::Literal(literal) => match literal {
            LiteralPattern::Integer(value) => value.clone(),
            LiteralPattern::String(value) => format!("{value:?}"),
            LiteralPattern::Char(value) => format!(
                "'{}'",
                value
                    .chars()
                    .flat_map(char::escape_default)
                    .collect::<String>()
            ),
            LiteralPattern::Boolean(value) => if *value { "True" } else { "False" }.to_owned(),
        },
        Constructor::Adt(symbol) => {
            let name = name(*symbol, SymbolNamespace::Value);
            if values.is_empty() {
                name
            } else {
                let values = fields
                    .iter()
                    .zip(values)
                    .map(|(field, value)| match field {
                        // `Just { .. }` reads as a struct named `Just`.
                        Pattern::Constructor(Constructor::Record(_), _) => format!("({value})"),
                        _ => value,
                    })
                    .collect::<Vec<_>>();
                format!("{name} {}", values.join(" "))
            }
        }
        Constructor::Tuple => format!("({})", values.join(", ")),
        Constructor::Struct(owner, names) => format!(
            "{} {{ {} }}",
            name(*owner, SymbolNamespace::Type),
            names
                .iter()
                .zip(values)
                .map(|(name, value)| format!("{name}: {value}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Constructor::Record(names) => format!(
            "{{ {} }}",
            names
                .iter()
                .zip(values)
                .map(|((name, optional), value)| format!(
                    "{name}{}: {value}",
                    if *optional { "?" } else { "" }
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Constructor::Empty(is_list) | Constructor::Cons(is_list) => {
            let mut elements = Vec::new();
            let mut tail = pattern;
            while let Pattern::Constructor(Constructor::Cons(_), fields) = tail {
                elements.push(render(&fields[0], context, in_scope));
                tail = &fields[1];
            }
            if *tail == Pattern::Any {
                elements.push("..._".to_owned());
            }
            format!(
                "{}[{}]",
                if *is_list { "`" } else { "" },
                elements.join(", ")
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::typed::TypedResolution;

    #[test]
    fn exhausted_work_budget_is_unknown_and_never_a_coverage_proof() {
        let resolved = crate::resolve_module("budget.ssrg", "");
        let resolution = TypedResolution::new(&resolved);
        let context = PureExpressionContext::new(&[], &resolution);
        let boolean = SemanticValueType {
            type_ref: TypedType::Named {
                name: "Bool".to_owned(),
                arguments: Vec::new(),
            },
            key: SemanticTypeKey::Other,
        };
        let matrix = vec![vec![Pattern::Constructor(
            Constructor::Literal(LiteralPattern::Boolean(true)),
            Vec::new(),
        )]];
        assert!(useful(
            &matrix,
            &[Pattern::Any],
            std::slice::from_ref(&boolean),
            &context,
            &mut 0,
            0
        )
        .is_err());
        // A direct wildcard row is already a proof; it does not need further
        // analysis even when all of the available work has been consumed.
        assert_eq!(
            useful(
                &[vec![Pattern::Any]],
                &[Pattern::Any],
                &[boolean],
                &context,
                &mut 0,
                0
            ),
            Ok(None)
        );
    }
    #[test]
    fn inconsistent_tuple_key_arity_is_rejected_without_indexing_past_the_key() {
        let resolved = crate::resolve_module("tuple-key.ssrg", "");
        let resolution = TypedResolution::new(&resolved);
        let context = PureExpressionContext::new(&[], &resolution);
        let value = SemanticValueType {
            type_ref: TypedType::Tuple {
                elements: vec![TypedType::Named {
                    name: "Bool".to_owned(),
                    arguments: Vec::new(),
                }],
            },
            key: SemanticTypeKey::Tuple(Vec::new()),
        };
        assert!(normalize(
            &CoveragePattern::Tuple(vec![CoveragePattern::Any]),
            &value,
            &context,
            0
        )
        .is_err());
    }
}
