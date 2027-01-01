use std::collections::{BTreeMap, BTreeSet};

use crate::{SymbolId, TypedExpr, TypedRecordValueItem, TypedType};
use seseragi_syntax::{ByteSpan, SurfaceExpr, SurfaceRecordItem, TypeRef};

use super::open_branch::{
    fixed_by, has_open_position, is_open, is_open_field_value, is_open_position,
};
use super::{type_surface_expression, PureExpressionContext, SurfaceExpressionAnalysis};
use crate::typed::pure_issues::{record_expected_source, RecordIssue, SavedConflict, TypeSource};
use crate::typed::semantic_types::{
    instantiate_callable, semantic_values_are_compatible, SemanticTypeKey, SemanticValueType,
};
use crate::typed::type_ref::{inferred_type_from_expr, typed_type_contains_hole};

pub(super) fn type_struct(
    name: &str,
    name_span: ByteSpan,
    type_arguments: Option<&[TypeRef]>,
    items: &[SurfaceRecordItem],
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    let Some(source_owner) = context.type_target(name_span) else {
        return invalid_struct(name, items, span, context);
    };
    let (owner, alias_arguments) = if context.semantic_types().struct_type(source_owner).is_some() {
        (source_owner, None)
    } else {
        // Resolve a transparent alias before field checking. Never cast an
        // arbitrary record to an opaque, primitive or unproved source name.
        let target = context.semantic_value_from_type_ref(&TypeRef::Named {
            name: name.to_owned(),
            arguments: type_arguments.unwrap_or_default().to_vec(),
            span: name_span,
        });
        match target.key {
            SemanticTypeKey::Struct { owner, arguments }
                if context.semantic_types().struct_type(owner).is_some() =>
            {
                (owner, Some(arguments))
            }
            key => {
                let hint = match key {
                    SemanticTypeKey::Record(_) => "write `{ ... }` without the name".to_owned(),
                    SemanticTypeKey::Adt { owner, .. } => {
                        let variants = context
                            .semantic_types()
                            .adt(owner)
                            .map_or(&[][..], |adt| &adt.variants);
                        match variants {
                            [only] => format!("write `{} ({{ ... }})`", only.spelling),
                            _ => "write one of its constructors".to_owned(),
                        }
                    }
                    _ => "it has no fields to write".to_owned(),
                };
                return invalid_struct_with_issue(
                    name,
                    items,
                    span,
                    context,
                    RecordIssue::ConstructionOnNonStruct {
                        structure: name_span,
                        name: name.to_owned(),
                        hint,
                    },
                );
            }
        }
    };
    let struct_type = context
        .semantic_types()
        .struct_type(owner)
        .expect("checked struct owner");
    if !struct_type.construction_allowed {
        return invalid_struct_with_issue(
            name,
            items,
            span,
            context,
            RecordIssue::StructRepresentationPrivate {
                structure: name_span,
                name: struct_type.name.clone(),
            },
        );
    }

    let explicit_arguments = alias_arguments.or_else(|| {
        type_arguments.map(|arguments| {
            arguments
                .iter()
                .map(|argument| context.semantic_value_from_type_ref(argument))
                .collect::<Vec<_>>()
        })
    });
    let arity_issue = explicit_arguments.as_ref().and_then(|arguments| {
        (arguments.len() != struct_type.type_parameters.len()).then(|| {
            RecordIssue::StructTypeArgumentArity {
                structure: name_span,
                name: struct_type.name.clone(),
                expected: struct_type.type_parameters.len(),
                actual: arguments.len(),
            }
        })
    });

    let mut contextual_arguments = match explicit_arguments.as_ref() {
        Some(arguments) if arity_issue.is_none() => Some(arguments.clone()),
        Some(_) => None,
        None => match context.expected().map(|expected| &expected.key) {
            Some(SemanticTypeKey::Struct {
                owner: expected_owner,
                arguments,
            }) if *expected_owner == owner => Some(arguments.clone()),
            _ if struct_type.type_parameters.is_empty() => Some(Vec::new()),
            _ => None,
        },
    };
    let contextual_fields = contextual_arguments
        .as_ref()
        .and_then(|arguments| {
            context
                .semantic_types()
                .instantiate_struct_fields(owner, arguments)
        })
        .unwrap_or_else(|| {
            // While the type arguments are still to be inferred, a field whose
            // declared type uses none of them, such as `w: Maybe<Int>`, still
            // gives its value an expected type. `Nothing`, `Right 1` and `[]`
            // need it to fix their own type arguments.
            if explicit_arguments.is_some() {
                return Vec::new();
            }
            struct_type
                .fields
                .iter()
                .filter(|field| {
                    !mentions_type_parameter(
                        &field.type_ref,
                        &struct_type.type_parameters,
                        &struct_type.type_parameter_names,
                    )
                })
                .cloned()
                .collect()
        })
        .into_iter()
        .map(|field| (field.name, field.type_ref))
        .collect::<BTreeMap<_, _>>();

    let mut analyzed_items = Vec::with_capacity(items.len());
    for item in items {
        let expected = match item {
            SurfaceRecordItem::Field { name, .. } => contextual_fields.get(name).cloned(),
            SurfaceRecordItem::Spread { .. } => None,
        };
        let analysis = type_surface_expression(
            item.value(),
            &expected.map_or_else(
                || context.without_expected(),
                |expected| context.with_expected(Some(expected)),
            ),
        );
        analyzed_items.push((item, analysis));
    }

    // An expected argument left open, such as the hole that stands for a
    // field type with the wrong number of type arguments, is inferred from
    // the fields; the expected arguments that are known still hold.
    let open_arguments = explicit_arguments.is_none()
        && contextual_arguments.as_ref().is_some_and(|arguments| {
            arguments
                .iter()
                .any(|argument| typed_type_contains_hole(&argument.type_ref))
        });
    let known_arguments = if open_arguments {
        contextual_arguments.take()
    } else {
        None
    };
    let explicit = explicit_arguments.is_some();
    let arguments = explicit_arguments.unwrap_or_else(|| {
        contextual_arguments.unwrap_or_else(|| {
            let parameter_arguments = struct_type
                .type_parameters
                .iter()
                .zip(&struct_type.type_parameter_names)
                .map(|(parameter, name)| SemanticValueType {
                    type_ref: TypedType::Named {
                        name: name.clone(),
                        arguments: Vec::new(),
                    },
                    key: SemanticTypeKey::TypeParameter(*parameter),
                })
                .collect::<Vec<_>>();
            let result_template = SemanticValueType {
                type_ref: TypedType::Named {
                    name: struct_type.name.clone(),
                    arguments: parameter_arguments
                        .iter()
                        .map(|argument| argument.type_ref.clone())
                        .collect(),
                },
                key: SemanticTypeKey::Struct {
                    owner,
                    arguments: parameter_arguments,
                },
            };
            let mut templates = Vec::new();
            let mut actuals = Vec::new();
            let mut open_values = Vec::new();
            let mut spread_type = None;
            let mut open_spread = Vec::new();
            for (item, analysis) in &analyzed_items {
                let actual = SemanticValueType {
                    type_ref: inferred_type_from_expr(&analysis.value),
                    key: analysis.semantic_type.clone(),
                };
                match item {
                    SurfaceRecordItem::Field { name, .. } => {
                        if let Some(field) =
                            struct_type.fields.iter().find(|field| field.name == *name)
                        {
                            templates.push(field.type_ref.clone());
                            actuals.push(actual);
                            open_values.push(is_open_field_value(analysis, context));
                        }
                    }
                    SurfaceRecordItem::Spread { .. }
                        if matches!(
                            &actual.key,
                            SemanticTypeKey::Struct {
                                owner: actual_owner,
                                ..
                            } if *actual_owner == owner
                        ) =>
                    {
                        // A spread with an open part is one more open value:
                        // `v: Just 1` fixes what `...Cell { v: Nothing }`
                        // leaves open.
                        match actual.key {
                            SemanticTypeKey::Struct { arguments, .. }
                                if is_open(analysis, context) =>
                            {
                                open_spread = arguments;
                            }
                            _ => {
                                spread_type.get_or_insert(actual);
                            }
                        }
                    }
                    SurfaceRecordItem::Spread { .. } => {}
                }
            }
            let infer = |keep: &dyn Fn(usize) -> bool| {
                let (templates, actuals): (Vec<_>, Vec<_>) = templates
                    .iter()
                    .zip(&actuals)
                    .enumerate()
                    .filter(|(index, _)| keep(*index))
                    .map(|(_, (template, actual))| (template.clone(), actual.clone()))
                    .unzip();
                let inferred = instantiate_callable(
                    &templates,
                    spread_type.as_ref(),
                    &actuals,
                    &result_template,
                );
                match inferred.result.key {
                    SemanticTypeKey::Struct { arguments, .. } => arguments,
                    _ => Vec::new(),
                }
            };
            let all = infer(&|_| true);
            // A value whose own type is still open, such as `Nothing` with its
            // `Maybe<A>`, says little of the struct's arguments, and its `A`
            // would stand for the struct's own `A`. Each argument comes from
            // the field that says the most of it: a value that is not open,
            // then an open value that gives more than an open parameter, as
            // `y: Nothing` gives `Maybe<A>` where `x: Left 1` gives only the
            // open `B` of `x: Either<A, B>`. The open values are typed again
            // below with what the arguments decide.
            let inferred = if open_values.contains(&true) || !open_spread.is_empty() {
                let from_fields = open_values
                    .iter()
                    .enumerate()
                    .map(|(field, open)| (*open, infer(&|index| index == field)))
                    .chain([(true, open_spread)])
                    .collect::<Vec<_>>();
                all.into_iter()
                    .enumerate()
                    .map(|(index, all)| {
                        let mut candidates = from_fields
                            .iter()
                            .filter_map(|(open, arguments)| {
                                let argument = arguments.get(index)?;
                                let known = argument.key != SemanticTypeKey::Invalid
                                    && !is_unresolved_argument(
                                        argument,
                                        &struct_type.type_parameters,
                                    );
                                let rank = match (open, is_open_position(argument, context)) {
                                    (false, _) => 0,
                                    (true, false) => 1,
                                    (true, true) => 2,
                                };
                                known.then_some((rank, argument))
                            })
                            .collect::<Vec<_>>();
                        // Open values fix different parts of one argument:
                        // `p: Nothing` and `q: Just Nothing` give `Maybe<A>`
                        // and `Maybe<Maybe<A>>`. Each part takes the first type
                        // that fixes it.
                        candidates.sort_by_key(|(rank, _)| *rank);
                        let mut candidates = candidates.into_iter().map(|(_, argument)| argument);
                        candidates.next().map_or(all, |first| {
                            candidates.fold(first.clone(), |argument, other| {
                                fixed_by(&argument, other, context)
                            })
                        })
                    })
                    .collect()
            } else {
                all
            };
            match known_arguments {
                Some(known) if known.len() == inferred.len() => known
                    .into_iter()
                    .zip(inferred)
                    .map(|(known, inferred)| {
                        if typed_type_contains_hole(&known.type_ref) {
                            inferred
                        } else {
                            known
                        }
                    })
                    .collect(),
                Some(known) => known,
                None => inferred,
            }
        })
    });
    let has_unresolved_arguments = arguments
        .iter()
        .any(|argument| is_unresolved_argument(argument, &struct_type.type_parameters));
    let expected_type = context.resolution.nominal_type_ref(
        owner,
        &struct_type.name,
        arguments
            .iter()
            .map(|argument| argument.type_ref.clone())
            .collect(),
    );
    let fields = arity_issue
        .is_none()
        .then(|| {
            context
                .semantic_types()
                .instantiate_struct_fields(owner, &arguments)
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let fields = fields
        .into_iter()
        .map(|field| (field.name, field.type_ref))
        .collect::<BTreeMap<_, _>>();

    // A value that was open while the arguments were inferred now has the
    // field type that they decide: `Nothing` in `b: Maybe<A>` becomes a
    // `Maybe<Int>` once `a: 1` fixes `A`. A value that does not have that
    // type keeps its first result, and the field check reports it.
    //
    // Arguments with an open part, such as the `Maybe<A>` that `a: Nothing`
    // gives, still decide the other fields: `b: Nothing` becomes a
    // `Maybe<Maybe<A>>`. Then only a value without a problem is typed again.
    // A nested struct with a wrong field would otherwise be typed twice at
    // every level, and the work would double per level. An `[]` holds nothing
    // to type again, and its only problem is the missing element type.
    if !has_unresolved_arguments {
        let open_arguments = arguments
            .iter()
            .any(|argument| has_open_position(argument, context));
        for (item, analysis) in &mut analyzed_items {
            let SurfaceRecordItem::Field { name, value, .. } = item else {
                if is_open(analysis, context) && !analysis.has_issues() {
                    let whole = SemanticValueType {
                        type_ref: expected_type.clone(),
                        key: SemanticTypeKey::Struct {
                            owner,
                            arguments: arguments.clone(),
                        },
                    };
                    let retyped =
                        type_surface_expression(item.value(), &context.with_expected(Some(whole)));
                    if !retyped.has_issues() && retyped.semantic_type != SemanticTypeKey::Invalid {
                        *analysis = retyped;
                    }
                }
                continue;
            };
            let Some(expected) = fields.get(name) else {
                continue;
            };
            if typed_type_contains_hole(&expected.type_ref)
                || !is_open(analysis, context)
                || open_arguments && analysis.has_issues() && !is_empty_collection(value)
            {
                continue;
            }
            let actual = SemanticValueType {
                type_ref: inferred_type_from_expr(&analysis.value),
                key: analysis.semantic_type.clone(),
            };
            if !analysis.has_issues() && semantic_values_are_compatible(expected, &actual) {
                continue;
            }
            let retyped =
                type_surface_expression(value, &context.with_expected(Some(expected.clone())));
            if !retyped.has_issues() && retyped.semantic_type != SemanticTypeKey::Invalid {
                *analysis = retyped;
            }
        }
    }

    let mut seen = BTreeSet::new();
    let mut typed_items = Vec::with_capacity(items.len());
    let mut children = Vec::with_capacity(items.len());
    let mut issue = arity_issue;
    let mut spread_count = 0;
    let name_span_of_struct = name_span;

    for (index, (item, mut analysis)) in analyzed_items.into_iter().enumerate() {
        match item {
            SurfaceRecordItem::Field {
                name,
                name_span,
                value,
                span,
            } => {
                if !seen.insert(name.clone()) {
                    issue.get_or_insert(RecordIssue::DuplicateField {
                        field: *name_span,
                        name: name.clone(),
                    });
                }
                let expected = fields.get(name).cloned();
                record_expected_source(
                    &mut analysis,
                    value,
                    TypeSource::Field {
                        structure: name_span_of_struct,
                        name: name.clone(),
                    },
                );
                if expected.is_none() {
                    issue.get_or_insert(RecordIssue::UnknownStructField {
                        field: *name_span,
                        name: name.clone(),
                        structure: struct_type.name.clone(),
                        suggestion: super::record::closest_field_name(
                            name,
                            fields.keys().map(String::as_str),
                        ),
                    });
                }
                if let Some(expected) = expected {
                    // Another field may fix the type after this value is typed.
                    let declared = struct_type.fields.iter().find(|field| field.name == *name);
                    super::hidden_fields::take_fixed_type(
                        &mut analysis,
                        &expected,
                        declared.map(|field| &field.type_ref.type_ref),
                    );
                    let actual = SemanticValueType {
                        type_ref: inferred_type_from_expr(&analysis.value),
                        key: analysis.semantic_type.clone(),
                    };
                    if !semantic_values_are_compatible(&expected, &actual) {
                        issue.get_or_insert(RecordIssue::StructFieldType {
                            field: value.span(),
                            name: name.clone(),
                            conflict: Some(SavedConflict::new(
                                (format!("field {name}"), name_span_of_struct),
                                ("value", value.span()),
                                &expected,
                                &actual,
                            )),
                            expected: expected.type_ref,
                            actual: actual.type_ref,
                        });
                    }
                }
                typed_items.push(TypedRecordValueItem::Field {
                    name: name.clone(),
                    value: analysis.value.clone(),
                    origin: *span,
                });
                children.push(analysis);
            }
            SurfaceRecordItem::Spread { value: _, span } => {
                spread_count += 1;
                if index != 0 {
                    issue.get_or_insert(RecordIssue::StructSpreadPosition { spread: *span });
                }
                if spread_count > 1 {
                    issue.get_or_insert(RecordIssue::MultipleStructSpreads { spread: *span });
                }
                let actual = SemanticValueType {
                    type_ref: inferred_type_from_expr(&analysis.value),
                    key: analysis.semantic_type.clone(),
                };
                let expected = SemanticValueType {
                    type_ref: expected_type.clone(),
                    key: SemanticTypeKey::Struct {
                        owner,
                        arguments: arguments.clone(),
                    },
                };
                if !semantic_values_are_compatible(&expected, &actual) {
                    issue.get_or_insert(RecordIssue::StructSpreadType {
                        spread: *span,
                        conflict: Some(SavedConflict::new(
                            ("struct", name_span_of_struct),
                            ("spread", *span),
                            &expected,
                            &actual,
                        )),
                        expected: expected.type_ref,
                        actual: actual.type_ref,
                    });
                }
                typed_items.push(TypedRecordValueItem::Spread {
                    value: analysis.value.clone(),
                    origin: *span,
                });
                children.push(analysis);
            }
        }
    }

    if !struct_type.type_parameters.is_empty() {
        super::instantiation::explain_struct_field(
            &mut issue,
            (owner, struct_type),
            &arguments,
            explicit,
            (items, &children),
            context,
        );
    }
    if spread_count == 0 {
        for field in fields.keys() {
            if !seen.contains(field) {
                issue.get_or_insert(RecordIssue::MissingStructField {
                    structure: name_span,
                    name: field.clone(),
                });
                break;
            }
        }
    }
    if issue.is_none() && has_unresolved_arguments {
        issue = Some(RecordIssue::StructTypeArgumentsUnresolved {
            structure: name_span,
            name: struct_type.name.clone(),
        });
    }

    let semantic_type = if issue.is_some() {
        SemanticTypeKey::Invalid
    } else {
        SemanticTypeKey::Struct { owner, arguments }
    };
    // A name written through a namespace (`fs.FileMetadata`) is not a type
    // name in scope. Carry the imported identity, as an annotation does, so
    // that later stages do not look the qualified spelling up.
    let record_type = match expected_type {
        TypedType::Named { name, arguments } if name.contains('.') && owner == source_owner => {
            match context.resolution.imported_type_canonical(owner) {
                Some(canonical) => TypedType::ExternalNamed {
                    name,
                    canonical,
                    arguments,
                },
                None => TypedType::Named { name, arguments },
            }
        }
        other => other,
    };
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        TypedExpr::Record {
            items: typed_items,
            type_ref: record_type,
            origin: span,
        },
        semantic_type,
    );
    result.record_issue = issue;
    for child in children {
        result.merge_issues_from(child);
    }
    result
}

fn invalid_struct(
    name: &str,
    items: &[SurfaceRecordItem],
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    invalid_struct_inner(name, items, span, context, None)
}

fn invalid_struct_with_issue(
    name: &str,
    items: &[SurfaceRecordItem],
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
    issue: RecordIssue,
) -> SurfaceExpressionAnalysis {
    invalid_struct_inner(name, items, span, context, Some(issue))
}

fn invalid_struct_inner(
    name: &str,
    items: &[SurfaceRecordItem],
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
    issue: Option<RecordIssue>,
) -> SurfaceExpressionAnalysis {
    let mut typed_items = Vec::with_capacity(items.len());
    let mut children = Vec::with_capacity(items.len());
    for item in items {
        let analysis = type_surface_expression(item.value(), &context.without_expected());
        typed_items.push(match item {
            SurfaceRecordItem::Field { name, span, .. } => TypedRecordValueItem::Field {
                name: name.clone(),
                value: analysis.value.clone(),
                origin: *span,
            },
            SurfaceRecordItem::Spread { span, .. } => TypedRecordValueItem::Spread {
                value: analysis.value.clone(),
                origin: *span,
            },
        });
        children.push(analysis);
    }
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        TypedExpr::Record {
            items: typed_items,
            type_ref: TypedType::Named {
                name: name.to_owned(),
                arguments: Vec::new(),
            },
            origin: span,
        },
        SemanticTypeKey::Invalid,
    );
    result.record_issue = issue;
    for child in children {
        result.merge_issues_from(child);
    }
    result
}

/// Whether an inferred argument is still unknown, or is still the struct's
/// own parameter.
fn is_unresolved_argument(argument: &SemanticValueType, parameters: &[SymbolId]) -> bool {
    typed_type_contains_hole(&argument.type_ref)
        || matches!(
            &argument.key,
            SemanticTypeKey::TypeParameter(parameter) if parameters.contains(parameter)
        )
}

/// Whether `value` uses one of the struct's own type parameters, by identity
/// or, where the key was not resolved, by name.
fn mentions_type_parameter(
    value: &SemanticValueType,
    parameters: &[SymbolId],
    names: &[String],
) -> bool {
    key_mentions_type_parameter(&value.key, parameters)
        || type_ref_mentions_name(&value.type_ref, names)
}

fn key_mentions_type_parameter(key: &SemanticTypeKey, parameters: &[SymbolId]) -> bool {
    let any = |values: &[SemanticValueType]| {
        values
            .iter()
            .any(|value| key_mentions_type_parameter(&value.key, parameters))
    };
    match key {
        SemanticTypeKey::TypeParameter(parameter) => parameters.contains(parameter),
        SemanticTypeKey::TypeFunction { body, .. } => {
            key_mentions_type_parameter(&body.key, parameters)
        }
        SemanticTypeKey::Application {
            constructor,
            arguments,
        } => key_mentions_type_parameter(&constructor.key, parameters) || any(arguments),
        SemanticTypeKey::Adt { arguments, .. }
        | SemanticTypeKey::Struct { arguments, .. }
        | SemanticTypeKey::ExternalNominal { arguments, .. }
        | SemanticTypeKey::NamedGeneric { arguments, .. }
        | SemanticTypeKey::RequirementMerge(arguments) => any(arguments),
        SemanticTypeKey::Tuple(keys) => keys
            .iter()
            .any(|key| key_mentions_type_parameter(key, parameters)),
        SemanticTypeKey::Record(fields) => fields
            .values()
            .any(|field| key_mentions_type_parameter(&field.key, parameters)),
        SemanticTypeKey::Function { parameter, result } => {
            key_mentions_type_parameter(&parameter.key, parameters)
                || key_mentions_type_parameter(&result.key, parameters)
        }
        // A primitive such as `Int` has no structured key; its spelling is
        // checked by name. An invalid key says nothing, so do not use it.
        SemanticTypeKey::Other | SemanticTypeKey::SchemeParameter(_) => false,
        SemanticTypeKey::Invalid => true,
    }
}

fn type_ref_mentions_name(type_ref: &TypedType, names: &[String]) -> bool {
    match type_ref {
        TypedType::Named { name, arguments } => {
            names.contains(name)
                || arguments
                    .iter()
                    .any(|argument| type_ref_mentions_name(argument, names))
        }
        TypedType::ExternalNamed { arguments, .. } => arguments
            .iter()
            .any(|argument| type_ref_mentions_name(argument, names)),
        TypedType::Record { fields, .. } => fields
            .iter()
            .any(|field| type_ref_mentions_name(&field.type_ref, names)),
        TypedType::Tuple { elements } => elements
            .iter()
            .any(|element| type_ref_mentions_name(element, names)),
        TypedType::Function { parameter, result } => {
            type_ref_mentions_name(parameter, names) || type_ref_mentions_name(result, names)
        }
        TypedType::TypeFunction { body, .. } => type_ref_mentions_name(body, names),
        TypedType::RequirementMerge { operands } => operands
            .iter()
            .any(|operand| type_ref_mentions_name(operand, names)),
        TypedType::TypeFunctionParameter { .. } => false,
        TypedType::Hole => true,
    }
}

/// Whether an expression is a literal `[]` or `` `[] ``.
fn is_empty_collection(expression: &SurfaceExpr) -> bool {
    match expression {
        SurfaceExpr::Grouped { value, .. } => is_empty_collection(value),
        SurfaceExpr::Array { elements, .. } | SurfaceExpr::List { elements, .. } => {
            elements.is_empty()
        }
        _ => false,
    }
}
