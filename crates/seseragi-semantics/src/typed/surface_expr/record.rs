use std::collections::{BTreeMap, BTreeSet};

use crate::{TypedExpr, TypedRecordField, TypedRecordValueItem, TypedType};
use seseragi_syntax::{ByteSpan, SurfaceExpr, SurfaceRecordItem, TypeRef};

use super::open_branch::open_names;
use super::{type_name, type_surface_expression, PureExpressionContext, SurfaceExpressionAnalysis};
use crate::typed::pure_issues::RecordIssue;
use crate::typed::semantic_types::{
    is_standard_never_value, semantic_values_have_same_identity, SemanticTypeKey, SemanticValueType,
};
use crate::typed::type_ref::inferred_type_from_expr;
use crate::typed::typed_type_contains_hole;

pub(super) fn type_record(
    items: &[SurfaceRecordItem],
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    let expected = match context.expected().map(|value| &value.type_ref) {
        Some(TypedType::Record { fields, .. }) => fields
            .iter()
            .map(|field| (field.name.as_str(), field.type_ref.clone()))
            .collect::<BTreeMap<_, _>>(),
        _ => BTreeMap::new(),
    };
    let expected_field = |name: &str| {
        expected.get(name).map(|type_ref| {
            let mut expected = match context.expected().map(|value| &value.key) {
                Some(SemanticTypeKey::Record(fields)) => fields
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| context.semantic_value_from_typed_type(type_ref)),
                _ => context.semantic_value_from_typed_type(type_ref),
            };
            // Application inference may have withheld unresolved scheme slots
            // in the field type. Keep that exact field expectation while
            // reconciling its checked identities; the older key must not
            // restore an unselected binder.
            expected.type_ref = type_ref.clone();
            context.hydrate_semantic_value(expected)
        })
    };
    let mut seen = BTreeSet::new();
    let mut typed_items = Vec::with_capacity(items.len());
    let mut field_types = BTreeMap::new();
    let mut field_values = BTreeMap::new();
    let mut children = Vec::with_capacity(items.len());
    let mut issue = None;
    // Fields that an optional field of another type may or may not replace. A
    // later item that always writes the field settles its type.
    let mut unsettled = BTreeMap::new();

    for (index, item) in items.iter().enumerate() {
        match item {
            SurfaceRecordItem::Field {
                name,
                name_span,
                value,
                span,
            } => {
                if !seen.insert(name.as_str()) {
                    issue.get_or_insert(RecordIssue::DuplicateField {
                        field: *name_span,
                        name: name.clone(),
                    });
                }
                let field_expected = expected_field(name);
                let declared = super::declared_type::field(context.declared.as_deref(), name);
                let is_fixed = !context.expected_may_change
                    || declared.is_some_and(|declared| !typed_type_contains_hole(declared));
                let mut analysis = type_surface_expression(
                    value,
                    &context
                        .with_expected(field_expected.clone())
                        .with_declared(declared.cloned()),
                );
                // The type of a field is fixed, so a value that lacks only
                // optional fields takes it here: `{ o: { y: 1 } }` for `{ o: O }`.
                if let Some(expected) = field_expected.as_ref().filter(|expected| {
                    is_fixed
                        && !crate::typed::type_ref::typed_type_contains_hole(&expected.type_ref)
                }) {
                    super::hidden_fields::take_field_type(&mut analysis, expected);
                }
                unsettled.remove(name);
                let raw_value = SemanticValueType {
                    type_ref: inferred_type_from_expr(&analysis.value),
                    key: analysis.semantic_type.clone(),
                };
                let field_value = match field_expected {
                    Some(expected)
                        if is_standard_never_value(&raw_value)
                            && !crate::typed::type_ref::typed_type_contains_hole(
                                &expected.type_ref,
                            ) =>
                    {
                        expected
                    }
                    _ => raw_value,
                };
                typed_items.push(TypedRecordValueItem::Field {
                    name: name.clone(),
                    value: analysis.value.clone(),
                    origin: *span,
                });
                field_types.insert(
                    name.clone(),
                    TypedRecordField {
                        name: name.clone(),
                        optional: false,
                        type_ref: field_value.type_ref.clone(),
                    },
                );
                field_values.insert(name.clone(), field_value);
                children.push(analysis);
            }
            SurfaceRecordItem::Spread { value, span } => {
                // A spread of a generalized `let` value takes the expected
                // types of the fields it supplies: those no later item writes.
                let spread_context =
                    spread_expectation(&items[index + 1..], &expected, &expected_field)
                        .and_then(|expectations| {
                            let expectations = expectations
                                .iter()
                                .map(|(name, expected)| (*name, expected))
                                .collect::<Vec<_>>();
                            generalized_record_expectation(value, &expectations, context)
                        })
                        .map_or_else(
                            || context.without_expected(),
                            |expected| context.with_expected(Some(expected)),
                        );
                let analysis = type_surface_expression(value, &spread_context);
                let spread_type = inferred_type_from_expr(&analysis.value);
                match &spread_type {
                    TypedType::Record { fields, .. } => {
                        for field in fields {
                            let value = match &analysis.semantic_type {
                                SemanticTypeKey::Record(values) => values.get(&field.name).cloned(),
                                _ => None,
                            }
                            .unwrap_or_else(|| {
                                context.semantic_value_from_typed_type(&field.type_ref)
                            });
                            let mut merged = field.clone();
                            match (field.optional, field_types.get(&field.name)) {
                                // An absent field keeps the earlier one.
                                (
                                    true,
                                    Some(TypedRecordField {
                                        optional, type_ref, ..
                                    }),
                                ) => {
                                    merged.optional = *optional;
                                    let earlier = SemanticValueType {
                                        type_ref: type_ref.clone(),
                                        key: field_values.get(&field.name).map_or(
                                            SemanticTypeKey::Other,
                                            |value: &SemanticValueType| value.key.clone(),
                                        ),
                                    };
                                    if !semantic_values_have_same_identity(&earlier, &value)
                                        && !typed_type_contains_hole(&earlier.type_ref)
                                        && !typed_type_contains_hole(&value.type_ref)
                                    {
                                        unsettled.entry(field.name.clone()).or_insert_with(|| {
                                            RecordIssue::SpreadOptionalField {
                                                spread: *span,
                                                name: field.name.clone(),
                                                earlier: earlier.type_ref,
                                                actual: value.type_ref.clone(),
                                            }
                                        });
                                    }
                                }
                                (true, None) => {}
                                (false, _) => {
                                    unsettled.remove(&field.name);
                                }
                            }
                            field_types.insert(field.name.clone(), merged);
                            field_values.insert(field.name.clone(), value);
                        }
                    }
                    TypedType::Hole => {}
                    actual => {
                        issue.get_or_insert(RecordIssue::SpreadOnNonRecord {
                            spread: *span,
                            actual: actual.clone(),
                        });
                    }
                }
                typed_items.push(TypedRecordValueItem::Spread {
                    value: analysis.value.clone(),
                    origin: *span,
                });
                children.push(analysis);
            }
        }
    }
    if issue.is_none() {
        issue = unsettled.into_values().next();
    }
    let type_ref = TypedType::Record {
        closed: true,
        fields: field_types.into_values().collect(),
    };
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        TypedExpr::Record {
            items: typed_items,
            type_ref,
            origin: span,
        },
        if issue.is_some() {
            SemanticTypeKey::Invalid
        } else {
            SemanticTypeKey::Record(field_values)
        },
    );
    result.record_issue = issue;
    for child in children {
        result.merge_issues_from(child);
    }
    result
}

fn qualified_member_prefix(expression: &SurfaceExpr) -> String {
    match expression {
        SurfaceExpr::Name { name, .. } => name.clone(),
        SurfaceExpr::Member {
            receiver, field, ..
        } => {
            let prefix = qualified_member_prefix(receiver);
            if prefix.is_empty() {
                field.clone()
            } else {
                format!("{prefix}.{field}")
            }
        }
        _ => String::new(),
    }
}

pub(super) fn type_member(
    receiver: &SurfaceExpr,
    field: &str,
    field_span: ByteSpan,
    type_arguments: Option<&[TypeRef]>,
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    if context.target(span).is_some() {
        let receiver_name = qualified_member_prefix(receiver);
        return type_name(&format!("{receiver_name}.{field}"), span, context);
    }
    if let Some(owner) = context.type_target(receiver.span()) {
        if let Some(signature) = context.inherent_method_by_owner(owner, field) {
            if let Some(arguments) = type_arguments {
                if arguments.len() == signature.type_parameters.len() {
                    context
                        .resolution
                        .record_instantiated_method(span, &signature.symbol);
                }
                return super::application::type_explicit_callable_value(
                    signature, arguments, span, context,
                );
            }
            return super::application::type_callable_value(&signature, span, context);
        }
        let owner_name = context
            .resolution
            .symbol(owner)
            .map(|symbol| symbol.spelling.clone())
            .unwrap_or_else(|| qualified_member_prefix(receiver));
        let mut analysis = SurfaceExpressionAnalysis::valid_with_semantic_type(
            TypedExpr::Variable {
                callable_signature: None,
                name: format!("{owner_name}.{field}"),
                evidence: Vec::new(),
                type_ref: TypedType::Hole,
                origin: span,
            },
            SemanticTypeKey::Invalid,
        );
        analysis.record_issue = Some(RecordIssue::UnknownTypeMethod {
            method: field_span,
            name: field.to_owned(),
            owner: owner_name,
        });
        return analysis;
    }

    let receiver_context = context
        .expected()
        .and_then(|expected| {
            generalized_record_expectation(receiver, &[(field, expected)], context)
        })
        .map_or_else(
            || context.without_expected(),
            |expected| context.with_expected(Some(expected)),
        );
    let mut receiver_analysis = type_surface_expression(receiver, &receiver_context);
    if let Some(retyped) = struct_receiver_expectation(&receiver_analysis, field, context)
        .map(|expected| type_surface_expression(receiver, &context.with_expected(Some(expected))))
        .filter(|retyped| {
            !retyped.has_issues() && retyped.semantic_type != SemanticTypeKey::Invalid
        })
    {
        receiver_analysis = retyped;
    }
    let receiver_type = inferred_type_from_expr(&receiver_analysis.value);
    let (semantic_value, optional, issue) = match &receiver_analysis.semantic_type {
        SemanticTypeKey::Struct { owner, arguments } => {
            let fields = context
                .semantic_types()
                .instantiate_struct_fields(*owner, arguments)
                .unwrap_or_default();
            let found = fields.iter().find(|item| item.name == field);
            match found {
                Some(found) => (found.type_ref.clone(), false, None),
                None => {
                    if let Some(method) = super::application::type_inherent_method_member(
                        receiver,
                        field,
                        field_span,
                        type_arguments,
                        span,
                        context,
                    ) {
                        return method;
                    }
                    // Outside its defining module, an opaque struct's fields
                    // are part of its private representation (spec 6.4).
                    // Otherwise the struct has no such field, as construction
                    // reports it.
                    let structure = context.semantic_types().struct_type(*owner);
                    let suggestion =
                        || closest_field_name(field, fields.iter().map(|item| item.name.as_str()));
                    let issue = match structure {
                        Some(structure) if !structure.construction_allowed => {
                            RecordIssue::StructRepresentationPrivate {
                                structure: field_span,
                                name: structure.name.clone(),
                            }
                        }
                        Some(structure) => RecordIssue::UnknownStructField {
                            field: field_span,
                            name: field.to_owned(),
                            structure: structure.name.clone(),
                            suggestion: suggestion(),
                        },
                        None => RecordIssue::MissingField {
                            field: field_span,
                            name: field.to_owned(),
                            suggestion: suggestion(),
                        },
                    };
                    (
                        SemanticValueType {
                            type_ref: TypedType::Hole,
                            key: SemanticTypeKey::Invalid,
                        },
                        false,
                        Some(issue),
                    )
                }
            }
        }
        SemanticTypeKey::Adt { .. } => {
            if let Some(method) = super::application::type_inherent_method_member(
                receiver,
                field,
                field_span,
                type_arguments,
                span,
                context,
            ) {
                return method;
            }
            (
                SemanticValueType {
                    type_ref: TypedType::Hole,
                    key: SemanticTypeKey::Invalid,
                },
                false,
                Some(RecordIssue::AccessOnNonRecord {
                    receiver: receiver.span(),
                    actual: receiver_type.clone(),
                }),
            )
        }
        _ => match &receiver_type {
            TypedType::Record { fields, .. } => match fields.iter().find(|item| item.name == field)
            {
                Some(found) if found.optional => {
                    let type_ref = TypedType::Named {
                        name: "Maybe".to_owned(),
                        arguments: vec![found.type_ref.clone()],
                    };
                    let argument = match &receiver_analysis.semantic_type {
                        SemanticTypeKey::Record(values) => values.get(field).cloned(),
                        _ => None,
                    }
                    .unwrap_or_else(|| context.semantic_value_from_typed_type(&found.type_ref));
                    let mut value = context.semantic_value_from_typed_type(&type_ref);
                    match &mut value.key {
                        SemanticTypeKey::Adt { arguments, .. }
                        | SemanticTypeKey::NamedGeneric { arguments, .. }
                        | SemanticTypeKey::ExternalNominal { arguments, .. } => {
                            *arguments = vec![argument]
                        }
                        _ => {}
                    }
                    (value, true, None)
                }
                Some(found) => (
                    match &receiver_analysis.semantic_type {
                        SemanticTypeKey::Record(values) => values.get(field).cloned(),
                        _ => None,
                    }
                    .unwrap_or_else(|| context.semantic_value_from_typed_type(&found.type_ref)),
                    false,
                    None,
                ),
                None => (
                    SemanticValueType {
                        type_ref: TypedType::Hole,
                        key: SemanticTypeKey::Invalid,
                    },
                    false,
                    Some(RecordIssue::MissingField {
                        field: field_span,
                        name: field.to_owned(),
                        suggestion: closest_field_name(
                            field,
                            fields.iter().map(|item| item.name.as_str()),
                        ),
                    }),
                ),
            },
            TypedType::Hole => (
                SemanticValueType {
                    type_ref: TypedType::Hole,
                    key: SemanticTypeKey::Invalid,
                },
                false,
                None,
            ),
            actual => {
                // An imported `opaque type` has methods but no field.
                if let Some(method) = super::application::type_inherent_method_member(
                    receiver,
                    field,
                    field_span,
                    type_arguments,
                    span,
                    context,
                ) {
                    return method;
                }
                (
                    SemanticValueType {
                        type_ref: TypedType::Hole,
                        key: SemanticTypeKey::Invalid,
                    },
                    false,
                    Some(RecordIssue::AccessOnNonRecord {
                        receiver: receiver.span(),
                        actual: actual.clone(),
                    }),
                )
            }
        },
    };
    let type_ref = semantic_value.type_ref.clone();
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        if optional {
            TypedExpr::OptionalFieldAccess {
                receiver: Box::new(receiver_analysis.value.clone()),
                field: field.to_owned(),
                type_ref: type_ref.clone(),
                origin: span,
            }
        } else {
            TypedExpr::FieldAccess {
                receiver: Box::new(receiver_analysis.value.clone()),
                field: field.to_owned(),
                type_ref: type_ref.clone(),
                origin: span,
            }
        },
        if issue.is_some() {
            SemanticTypeKey::Invalid
        } else {
            semantic_value.key
        },
    );
    result.record_issue = issue;
    result.merge_issues_from(receiver_analysis);
    result
}

pub(super) fn closest_field_name<'a>(
    requested: &str,
    candidates: impl Iterator<Item = &'a str>,
) -> Option<String> {
    let maximum_distance = if requested.chars().count() <= 2 { 1 } else { 2 };
    candidates
        .map(|candidate| (edit_distance(requested, candidate), candidate))
        .filter(|(distance, _)| *distance <= maximum_distance)
        .min_by(|left, right| left.cmp(right))
        .map(|(_, candidate)| candidate.to_owned())
}

fn edit_distance(left: &str, right: &str) -> usize {
    let right = right.chars().collect::<Vec<_>>();
    let mut previous = (0..=right.len()).collect::<Vec<_>>();
    for (left_index, left_char) in left.chars().enumerate() {
        let mut current = Vec::with_capacity(right.len() + 1);
        current.push(left_index + 1);
        for (right_index, right_char) in right.iter().enumerate() {
            let substitution = previous[right_index] + usize::from(left_char != *right_char);
            current.push(
                (previous[right_index + 1] + 1)
                    .min(current[right_index] + 1)
                    .min(substitution),
            );
        }
        previous = current;
    }
    previous[right.len()]
}

#[cfg(test)]
mod tests {
    use super::closest_field_name;

    #[test]
    fn suggests_only_close_field_names() {
        let fields = ["name", "score", "displayName"];
        assert_eq!(
            closest_field_name("nmae", fields.into_iter()),
            Some("name".to_owned())
        );
        assert_eq!(closest_field_name("unrelated", fields.into_iter()), None);
    }
}

/// The type of a value whose record type comes from a generalized `let`, such
/// as `row` or `row.inner` after `let row = { inner: { first: Nothing } }`,
/// with the scheme parameters still open: the parameters and the type.
fn generalized_record_scheme(
    value: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
) -> Option<(Vec<seseragi_syntax::TypeParameter>, TypedType)> {
    match value {
        SurfaceExpr::Grouped { value, .. } => generalized_record_scheme(value, context),
        SurfaceExpr::Name {
            span,
            type_arguments: None,
            ..
        } => {
            let signature = context
                .target(*span)
                .and_then(|target| context.callable_value(target))?;
            (!signature.type_parameters.is_empty()
                && signature.constraints.is_empty()
                && signature.parameters.is_empty())
            .then_some((signature.type_parameters, signature.result))
        }
        SurfaceExpr::Member {
            receiver,
            field,
            span,
            type_arguments: None,
            ..
        } if context.target(*span).is_none() => {
            let (parameters, receiver) = generalized_record_scheme(receiver, context)?;
            let TypedType::Record { fields, .. } = receiver else {
                return None;
            };
            let found = fields
                .into_iter()
                .find(|item| item.name == *field && !item.optional)?;
            Some((parameters, found.type_ref))
        }
        _ => None,
    }
}

/// The type a value from a generalized `let` must take where some of its
/// fields are expected to have given types: `row` in `orZero row.first`
/// after `let row = { first: Nothing, second: 2 }`, or `row` in
/// `{ ...row, third: 3 }` when the new record has an expected type. Those
/// fields fix the scheme parameters they mention; the value is then typed
/// with the resulting record, as a use of the name as an argument would be.
fn generalized_record_expectation(
    value: &SurfaceExpr,
    expectations: &[(&str, &SemanticValueType)],
    context: &PureExpressionContext<'_>,
) -> Option<SemanticValueType> {
    let (parameters, record) = generalized_record_scheme(value, context)?;
    let TypedType::Record { fields, closed } = record else {
        return None;
    };
    // A spread need not supply every expected field.
    let expectations = expectations
        .iter()
        .filter(|(field, _)| {
            fields
                .iter()
                .any(|item| item.name == *field && !item.optional)
        })
        .collect::<Vec<_>>();
    let mut substitutions = BTreeMap::new();
    for (field, expected) in &expectations {
        let Some(read) = fields.iter().find(|item| item.name == *field) else {
            continue;
        };
        crate::typed::functions::infer_type_parameters(
            &read.type_ref,
            &expected.type_ref,
            &parameters,
            &mut substitutions,
        );
    }
    if substitutions.is_empty() {
        return None;
    }
    let expected_field = |name: &str| {
        expectations
            .iter()
            .find(|(field, _)| *field == name)
            .map(|(_, expected)| *expected)
    };
    let record = TypedType::Record {
        closed,
        fields: fields
            .iter()
            .map(|item| TypedRecordField {
                type_ref: expected_field(&item.name).map_or_else(
                    || {
                        crate::typed::functions::substitute_type_parameters(
                            &item.type_ref,
                            &substitutions,
                        )
                    },
                    |expected| expected.type_ref.clone(),
                ),
                ..item.clone()
            })
            .collect(),
    };
    let mut value = context.semantic_value_from_typed_type(&record);
    if let SemanticTypeKey::Record(values) = &mut value.key {
        for (field, expected) in expectations {
            values.insert((*field).to_owned(), (*expected).clone());
        }
    }
    Some(value)
}

/// The type a struct with an open part must take where its `field` has an
/// expected type: `Cell { v: Nothing }.v` as a `Maybe<Int>` reads a
/// `Cell<Int>`.
fn struct_receiver_expectation(
    receiver: &SurfaceExpressionAnalysis,
    field: &str,
    context: &PureExpressionContext<'_>,
) -> Option<SemanticValueType> {
    let expected = context.expected()?;
    let SemanticTypeKey::Struct { owner, arguments } = &receiver.semantic_type else {
        return None;
    };
    let read = context
        .semantic_types()
        .instantiate_struct_fields(*owner, arguments)?
        .into_iter()
        .find(|item| item.name == field)?
        .type_ref;
    let parameters = open_names(&read, context)
        .into_iter()
        .map(seseragi_syntax::TypeParameter::value)
        .collect::<Vec<_>>();
    if parameters.is_empty() {
        return None;
    }
    let mut substitutions = BTreeMap::new();
    crate::typed::functions::infer_type_parameters(
        &read.type_ref,
        &expected.type_ref,
        &parameters,
        &mut substitutions,
    );
    (!substitutions.is_empty()).then(|| {
        context.semantic_value_from_typed_type(
            &crate::typed::functions::substitute_type_parameters(
                &inferred_type_from_expr(&receiver.value),
                &substitutions,
            ),
        )
    })
}

/// The expected field types a spread supplies: the expected fields no later
/// item writes. Nothing when a later spread may supply the same fields.
fn spread_expectation<'a>(
    later: &[SurfaceRecordItem],
    expected: &BTreeMap<&'a str, TypedType>,
    expected_field: impl Fn(&str) -> Option<SemanticValueType>,
) -> Option<Vec<(&'a str, SemanticValueType)>> {
    let mut written = BTreeSet::new();
    for item in later {
        match item {
            SurfaceRecordItem::Field { name, .. } => {
                written.insert(name.as_str());
            }
            SurfaceRecordItem::Spread { .. } => return None,
        }
    }
    let expectations = expected
        .keys()
        .filter(|name| !written.contains(**name))
        .filter_map(|name| Some((*name, expected_field(name)?)))
        .collect::<Vec<_>>();
    (!expectations.is_empty()).then_some(expectations)
}
