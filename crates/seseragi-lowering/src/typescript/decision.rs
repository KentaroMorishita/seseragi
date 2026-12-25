use crate::typescript::types::TypeScriptTypeContext;
use crate::{
    CoreDecisionBinding, CoreDecisionBranch, CoreDecisionProjection, CoreDecisionTest, CoreExpr,
    CorePattern, CoreType,
};
use std::collections::BTreeMap;

use super::expr::lower_core_expr_to_typescript;
use super::names::{local_name, safe_identifier};
use super::types::type_ref_from_core_type;
use super::{
    TypeScriptDecisionBinding, TypeScriptDecisionBranch, TypeScriptDecisionProjection,
    TypeScriptDecisionTest, TypeScriptExpr,
};
use crate::failure::Lowered;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct TypeScriptPatternDecision {
    pub(super) private_representation: bool,
    pub(super) scrutinee_type: super::TypeScriptType,
    pub(super) tests: Vec<TypeScriptDecisionTest>,
    pub(super) bindings: Vec<TypeScriptDecisionBinding>,
}

pub(super) fn lower_core_pattern_decision(
    pattern: CorePattern,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptPatternDecision> {
    let origin = core_pattern_origin(&pattern).clone();
    let imported_types = &imported_types.with_origin(&origin);
    let erased_types = imported_types.erasing_unbound_names();
    (|| {
        let scrutinee_type = type_ref_from_core_type(
            &core_pattern_type(&pattern),
            &erased_types.with_private_representation(),
        )?;
        let private_representation =
            scrutinee_type != type_ref_from_core_type(&core_pattern_type(&pattern), &erased_types)?;
        let mut tests = Vec::new();
        let mut bindings = Vec::new();
        lower_pattern(
            pattern,
            &mut Vec::new(),
            &mut tests,
            &mut bindings,
            &erased_types,
        )?;
        Ok(TypeScriptPatternDecision {
            private_representation,
            scrutinee_type,
            tests,
            bindings,
        })
    })()
    .map_err(|error: crate::LoweringInternalError| error.at(&origin))
}

pub(super) fn lower_core_decision(
    scrutinee: CoreExpr,
    scrutinee_type: CoreType,
    branches: Vec<CoreDecisionBranch>,
    type_ref: CoreType,
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptExpr> {
    let erases_newtype = branches.iter().flat_map(|branch| &branch.tests).any(|test| matches!(test, CoreDecisionTest::Constructor { constructor, .. } if imported_types.is_erased_newtype(constructor)));
    let erased_types = imported_types.erasing_unbound_names();
    let public_type = type_ref_from_core_type(&scrutinee_type, &erased_types)?;
    let private_type =
        type_ref_from_core_type(&scrutinee_type, &erased_types.with_private_representation())?;
    let scrutinee = lower_core_expr_to_typescript(scrutinee, imported_values, imported_types)?;
    let scrutinee = if public_type != private_type {
        super::types::assert_private_representation(scrutinee, private_type.clone())
    } else {
        scrutinee
    };
    let (scrutinee, private_type) = if has_unfixed_part(&scrutinee_type) {
        let read = unfixed_as_never(&scrutinee_type, private_type);
        let value = TypeScriptExpr::CheckedResult {
            value: Box::new(scrutinee),
            type_ref: read.clone(),
        };
        (value, read)
    } else {
        (scrutinee, private_type)
    };
    let mut branches = branches
        .into_iter()
        .map(|mut branch| {
            let unfixed_bindings = stop_at_unfixed_parts(&scrutinee_type, &mut branch);
            let plan = crate::core_list_prefix_plan(
                &scrutinee_type,
                &branch,
                imported_types.bound_type_names(),
            );
            let mut lowered = lower_branch(branch, imported_values, imported_types)?;
            lowered.list_prefix = plan;
            for index in unfixed_bindings {
                lowered.bindings[index].type_ref = super::TypeScriptType::Never;
            }
            Ok(lowered)
        })
        .collect::<Lowered<Vec<_>>>()?;
    if erases_newtype && branches.len() == 1 {
        let branch = &mut branches[0];
        if let TypeScriptExpr::Identifier { name } = &scrutinee {
            if branch.tests.is_empty()
                && branch.guard.is_none()
                && branch
                    .bindings
                    .iter()
                    .all(|binding| binding.path.is_empty())
                && !contains_scope(&branch.value)
            {
                let renames = branch
                    .bindings
                    .iter()
                    .map(|binding| (binding.name.clone(), name.clone()))
                    .collect();
                substitute_bindings(&mut branch.value, &renames);
                return Ok(TypeScriptExpr::CheckedResult {
                    value: Box::new(branch.value.clone()),
                    type_ref: type_ref_from_core_type(&type_ref, &erased_types)?,
                });
            }
        }
    }
    Ok(TypeScriptExpr::Decision {
        scrutinee: Box::new(scrutinee),
        scrutinee_type: private_type,
        branches,
        type_ref: type_ref_from_core_type(&type_ref, &erased_types)?,
    })
}

/// Whether nothing fixes the type of the scrutinee, as for `y` after
/// `y <- Nothing`, or of a part such as the second one of `(1, y)`. No value
/// arrives there, so strict TypeScript reads that part as `never`.
fn has_unfixed_part(type_ref: &CoreType) -> bool {
    match type_ref {
        CoreType::Hole => true,
        CoreType::Tuple { elements } => elements.iter().any(has_unfixed_part),
        CoreType::Record { fields, .. } => {
            fields.iter().any(|field| has_unfixed_part(&field.type_ref))
        }
        _ => false,
    }
}

fn unfixed_as_never(type_ref: &CoreType, lowered: super::TypeScriptType) -> super::TypeScriptType {
    match (type_ref, lowered) {
        (CoreType::Hole, _) => super::TypeScriptType::Never,
        (CoreType::Tuple { elements: types }, super::TypeScriptType::Tuple { elements }) => {
            super::TypeScriptType::Tuple {
                elements: types
                    .iter()
                    .zip(elements)
                    .map(|(type_ref, element)| unfixed_as_never(type_ref, element))
                    .collect(),
            }
        }
        (CoreType::Record { fields: types, .. }, super::TypeScriptType::Record { fields }) => {
            super::TypeScriptType::Record {
                fields: fields
                    .into_iter()
                    .map(|mut field| {
                        if let Some(known) = types.iter().find(|known| known.name == field.name) {
                            field.type_ref = unfixed_as_never(&known.type_ref, field.type_ref);
                        }
                        field
                    })
                    .collect(),
            }
        }
        (_, lowered) => lowered,
    }
}

/// How much of `path` reaches a part whose type nothing fixes.
fn unfixed_prefix(type_ref: &CoreType, path: &[CoreDecisionProjection]) -> Option<usize> {
    let mut current = type_ref;
    for (length, projection) in path.iter().enumerate() {
        current = match (current, projection) {
            (CoreType::Hole, _) => return Some(length),
            (CoreType::Tuple { elements }, CoreDecisionProjection::TupleElement { index }) => {
                elements.get(*index)?
            }
            (
                CoreType::Record { fields, .. },
                CoreDecisionProjection::RecordField { name }
                | CoreDecisionProjection::OptionalRecordField { name },
            ) => &fields.iter().find(|field| field.name == *name)?.type_ref,
            _ => return None,
        };
    }
    (*current == CoreType::Hole).then_some(path.len())
}

/// Nothing can be read out of `never`. A test there never passes, and a name
/// bound there takes the `never` itself. Returns the indexes of those names.
fn stop_at_unfixed_parts(scrutinee_type: &CoreType, branch: &mut CoreDecisionBranch) -> Vec<usize> {
    for test in &mut branch.tests {
        let (CoreDecisionTest::Integer { path, origin, .. }
        | CoreDecisionTest::String { path, origin, .. }
        | CoreDecisionTest::Boolean { path, origin, .. }
        | CoreDecisionTest::Constructor { path, origin, .. }
        | CoreDecisionTest::ArrayLength { path, origin, .. }
        | CoreDecisionTest::ListLength { path, origin, .. }) = test
        else {
            continue;
        };
        if unfixed_prefix(scrutinee_type, path).is_some() {
            *test = CoreDecisionTest::Invalid {
                origin: origin.clone(),
            };
        }
    }
    let mut unfixed = Vec::new();
    for (index, binding) in branch.bindings.iter_mut().enumerate() {
        if let Some(length) = unfixed_prefix(scrutinee_type, &binding.path) {
            binding.path.truncate(length);
            unfixed.push(index);
        }
    }
    unfixed
}

// Called only for scope-free expressions after the scrutinee is an immutable
// identifier. Runtime references are a separate namespace and never substituted.
fn substitute_bindings(expr: &mut TypeScriptExpr, renames: &BTreeMap<String, String>) {
    match expr {
        TypeScriptExpr::Identifier { name } => {
            if let Some(replacement) = renames.get(name) {
                *name = replacement.clone();
            }
        }
        TypeScriptExpr::Call {
            callee, arguments, ..
        }
        | TypeScriptExpr::TypeApplicationCall {
            callee, arguments, ..
        } => {
            if let Some(replacement) = renames.get(callee) {
                *callee = replacement.clone();
            }
            for argument in arguments {
                substitute_bindings(argument, renames);
            }
        }
        TypeScriptExpr::RuntimeCall { arguments, .. }
        | TypeScriptExpr::ForeignTaskCall { arguments, .. }
        | TypeScriptExpr::Tuple {
            elements: arguments,
        }
        | TypeScriptExpr::Array {
            elements: arguments,
            ..
        } => {
            for argument in arguments {
                substitute_bindings(argument, renames);
            }
        }
        TypeScriptExpr::FieldAccess {
            receiver: value, ..
        }
        | TypeScriptExpr::OptionalFieldAccess {
            receiver: value, ..
        }
        | TypeScriptExpr::CheckedResult { value, .. }
        | TypeScriptExpr::Await { value }
        | TypeScriptExpr::Unary { operand: value, .. } => substitute_bindings(value, renames),
        TypeScriptExpr::Binary { left, right, .. } => {
            substitute_bindings(left, renames);
            substitute_bindings(right, renames);
        }
        TypeScriptExpr::Conditional {
            condition,
            then_branch,
            else_branch,
        } => {
            substitute_bindings(condition, renames);
            substitute_bindings(then_branch, renames);
            substitute_bindings(else_branch, renames);
        }
        TypeScriptExpr::DictionaryCall {
            dictionary,
            arguments,
            ..
        } => {
            substitute_bindings(dictionary, renames);
            for argument in arguments {
                substitute_bindings(argument, renames);
            }
        }
        TypeScriptExpr::Record { items, .. } => {
            for item in items {
                match item {
                    super::TypeScriptRecordValueItem::Field { value, .. }
                    | super::TypeScriptRecordValueItem::Spread { value, .. } => {
                        substitute_bindings(value, renames)
                    }
                }
            }
        }
        TypeScriptExpr::Lambda { .. }
        | TypeScriptExpr::Sequence { .. }
        | TypeScriptExpr::MonadDo { .. }
        | TypeScriptExpr::Decision { .. } => unreachable!("scope-free substitution"),
        TypeScriptExpr::Undefined
        | TypeScriptExpr::EmptyDictionary
        | TypeScriptExpr::Bigint { .. }
        | TypeScriptExpr::Number { .. }
        | TypeScriptExpr::String { .. }
        | TypeScriptExpr::Boolean { .. }
        | TypeScriptExpr::RuntimeReference { .. }
        | TypeScriptExpr::CurriedRuntimeReference { .. } => {}
    }
}

fn lower_branch(
    mut branch: CoreDecisionBranch,
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptDecisionBranch> {
    let erased_paths = branch
        .tests
        .iter()
        .filter_map(|test| match test {
            CoreDecisionTest::Constructor {
                path, constructor, ..
            } if imported_types.is_erased_newtype(constructor) => Some(path.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    fn erase_projection(
        path: &mut Vec<CoreDecisionProjection>,
        erased: &[Vec<CoreDecisionProjection>],
    ) {
        let original = path.clone();
        *path = original
            .iter()
            .enumerate()
            .filter(|(index, projection)| {
                !matches!(projection, CoreDecisionProjection::AdtPayload)
                    || !erased
                        .iter()
                        .any(|prefix| prefix.as_slice() == &original[..*index])
            })
            .map(|(_, projection)| projection.clone())
            .collect();
    }
    branch.tests.retain(|test| !matches!(test, CoreDecisionTest::Constructor { constructor, .. } if imported_types.is_erased_newtype(constructor)));
    for test in &mut branch.tests {
        match test {
            CoreDecisionTest::Integer { path, .. }
            | CoreDecisionTest::String { path, .. }
            | CoreDecisionTest::Boolean { path, .. }
            | CoreDecisionTest::Constructor { path, .. }
            | CoreDecisionTest::ArrayLength { path, .. }
            | CoreDecisionTest::ListLength { path, .. } => erase_projection(path, &erased_paths),
            CoreDecisionTest::Invalid { .. } => {}
        }
    }
    for binding in &mut branch.bindings {
        erase_projection(&mut binding.path, &erased_paths);
    }
    Ok(TypeScriptDecisionBranch {
        list_prefix: None,
        tests: branch.tests.into_iter().map(lower_test).collect(),
        bindings: branch
            .bindings
            .into_iter()
            .map(|binding| lower_binding(binding, imported_types))
            .collect::<Lowered<Vec<_>>>()?,
        guard: branch
            .guard
            .map(|guard| lower_core_expr_to_typescript(guard, imported_values, imported_types))
            .transpose()?,
        value: lower_core_expr_to_typescript(branch.value, imported_values, imported_types)?,
    })
}

fn lower_binding(
    binding: CoreDecisionBinding,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptDecisionBinding> {
    Ok(TypeScriptDecisionBinding {
        name: safe_identifier(&binding.name),
        type_ref: type_ref_from_core_type(
            &binding.type_ref,
            &imported_types.erasing_unbound_names(),
        )
        .map_err(|error| error.at(&binding.origin))?,
        path: binding.path.into_iter().map(lower_projection).collect(),
    })
}

fn lower_test(test: CoreDecisionTest) -> TypeScriptDecisionTest {
    match test {
        CoreDecisionTest::Integer { path, value, .. } => TypeScriptDecisionTest::NumberEquals {
            path: path.into_iter().map(lower_projection).collect(),
            value,
        },
        CoreDecisionTest::String { path, value, .. } => TypeScriptDecisionTest::StringEquals {
            path: path.into_iter().map(lower_projection).collect(),
            value,
        },
        CoreDecisionTest::Boolean { path, value, .. } => TypeScriptDecisionTest::BooleanEquals {
            path: path.into_iter().map(lower_projection).collect(),
            value,
        },
        CoreDecisionTest::Constructor {
            path, constructor, ..
        } => TypeScriptDecisionTest::TagEquals {
            path: path.into_iter().map(lower_projection).collect(),
            tag: local_name(&constructor),
        },
        CoreDecisionTest::ArrayLength {
            path,
            length,
            minimum,
            ..
        } => TypeScriptDecisionTest::ArrayLength {
            path: path.into_iter().map(lower_projection).collect(),
            length,
            minimum,
        },
        CoreDecisionTest::ListLength {
            path,
            length,
            minimum,
            ..
        } => TypeScriptDecisionTest::ListLength {
            path: path.into_iter().map(lower_projection).collect(),
            length,
            minimum,
        },
        CoreDecisionTest::Invalid { .. } => TypeScriptDecisionTest::Invalid,
    }
}

fn lower_projection(projection: CoreDecisionProjection) -> TypeScriptDecisionProjection {
    match projection {
        CoreDecisionProjection::TupleElement { index } => {
            TypeScriptDecisionProjection::TupleElement { index }
        }
        CoreDecisionProjection::ArrayElement { index } => {
            TypeScriptDecisionProjection::ArrayElement { index }
        }
        CoreDecisionProjection::ArrayRest { start } => {
            TypeScriptDecisionProjection::ArrayRest { start }
        }
        CoreDecisionProjection::ListElement { index } => {
            TypeScriptDecisionProjection::ListElement { index }
        }
        CoreDecisionProjection::ListRest { start } => {
            TypeScriptDecisionProjection::ListRest { start }
        }
        CoreDecisionProjection::RecordField { name } => {
            TypeScriptDecisionProjection::RecordField { name }
        }
        CoreDecisionProjection::OptionalRecordField { name } => {
            TypeScriptDecisionProjection::OptionalRecordField { name }
        }
        CoreDecisionProjection::AdtPayload => TypeScriptDecisionProjection::AdtPayload,
    }
}

fn core_pattern_origin(pattern: &CorePattern) -> &crate::SourceSpan {
    match pattern {
        CorePattern::Integer { origin, .. }
        | CorePattern::String { origin, .. }
        | CorePattern::Char { origin, .. }
        | CorePattern::Boolean { origin, .. }
        | CorePattern::Binding { origin, .. }
        | CorePattern::Wildcard { origin, .. }
        | CorePattern::Constructor { origin, .. }
        | CorePattern::Tuple { origin, .. }
        | CorePattern::Array { origin, .. }
        | CorePattern::List { origin, .. }
        | CorePattern::Record { origin, .. }
        | CorePattern::Invalid { origin } => origin,
    }
}

fn core_pattern_type(pattern: &CorePattern) -> CoreType {
    match pattern {
        CorePattern::Integer { type_ref, .. }
        | CorePattern::String { type_ref, .. }
        | CorePattern::Char { type_ref, .. }
        | CorePattern::Boolean { type_ref, .. }
        | CorePattern::Binding { type_ref, .. }
        | CorePattern::Wildcard { type_ref, .. }
        | CorePattern::Constructor { type_ref, .. }
        | CorePattern::Tuple { type_ref, .. }
        | CorePattern::Array { type_ref, .. }
        | CorePattern::List { type_ref, .. }
        | CorePattern::Record { type_ref, .. } => type_ref.clone(),
        CorePattern::Invalid { .. } => CoreType::Hole,
    }
}

fn lower_pattern(
    pattern: CorePattern,
    path: &mut Vec<TypeScriptDecisionProjection>,
    tests: &mut Vec<TypeScriptDecisionTest>,
    bindings: &mut Vec<TypeScriptDecisionBinding>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<()> {
    match pattern {
        CorePattern::Integer { value, .. } => tests.push(TypeScriptDecisionTest::NumberEquals {
            path: path.clone(),
            value,
        }),
        CorePattern::String { value, .. } | CorePattern::Char { value, .. } => {
            tests.push(TypeScriptDecisionTest::StringEquals {
                path: path.clone(),
                value,
            })
        }
        CorePattern::Boolean { value, .. } => {
            tests.push(TypeScriptDecisionTest::BooleanEquals {
                path: path.clone(),
                value,
            });
        }
        CorePattern::Binding {
            name,
            type_ref,
            origin,
            ..
        } => bindings.push(TypeScriptDecisionBinding {
            name: safe_identifier(&name),
            type_ref: type_ref_from_core_type(&type_ref, imported_types)
                .map_err(|error| error.at(&origin))?,
            path: path.clone(),
        }),
        CorePattern::Wildcard { .. } => {}
        CorePattern::Constructor {
            symbol, argument, ..
        } => {
            if imported_types.is_erased_newtype(&symbol) {
                if let Some(argument) = argument {
                    lower_pattern(*argument, path, tests, bindings, imported_types)?;
                }
                return Ok(());
            }
            tests.push(TypeScriptDecisionTest::TagEquals {
                path: path.clone(),
                tag: local_name(&symbol),
            });
            if let Some(argument) = argument {
                path.push(TypeScriptDecisionProjection::AdtPayload);
                lower_pattern(*argument, path, tests, bindings, imported_types)?;
                path.pop();
            }
        }
        CorePattern::Tuple { elements, .. } => {
            for (index, element) in elements.into_iter().enumerate() {
                path.push(TypeScriptDecisionProjection::TupleElement { index });
                lower_pattern(element, path, tests, bindings, imported_types)?;
                path.pop();
            }
        }
        CorePattern::Array { elements, rest, .. } => {
            let length = elements.len();
            tests.push(TypeScriptDecisionTest::ArrayLength {
                path: path.clone(),
                length,
                minimum: rest.is_some(),
            });
            for (index, element) in elements.into_iter().enumerate() {
                path.push(TypeScriptDecisionProjection::ArrayElement { index });
                lower_pattern(element, path, tests, bindings, imported_types)?;
                path.pop();
            }
            if let Some(rest) = rest {
                path.push(TypeScriptDecisionProjection::ArrayRest { start: length });
                lower_pattern(*rest, path, tests, bindings, imported_types)?;
                path.pop();
            }
        }
        CorePattern::List { elements, rest, .. } => {
            let length = elements.len();
            tests.push(TypeScriptDecisionTest::ListLength {
                path: path.clone(),
                length,
                minimum: rest.is_some(),
            });
            for (index, element) in elements.into_iter().enumerate() {
                path.push(TypeScriptDecisionProjection::ListElement { index });
                lower_pattern(element, path, tests, bindings, imported_types)?;
                path.pop();
            }
            if let Some(rest) = rest {
                path.push(TypeScriptDecisionProjection::ListRest { start: length });
                lower_pattern(*rest, path, tests, bindings, imported_types)?;
                path.pop();
            }
        }
        CorePattern::Record { fields, .. } => {
            for field in fields {
                path.push(if field.optional {
                    TypeScriptDecisionProjection::OptionalRecordField { name: field.name }
                } else {
                    TypeScriptDecisionProjection::RecordField { name: field.name }
                });
                lower_pattern(field.pattern, path, tests, bindings, imported_types)?;
                path.pop();
            }
        }
        CorePattern::Invalid { .. } => tests.push(TypeScriptDecisionTest::Invalid),
    }
    Ok(())
}

// Substitution is restricted to scope-free expressions so a nested binder can
// never capture the scrutinee name or shadow a pattern binding.
fn contains_scope(expr: &TypeScriptExpr) -> bool {
    match expr {
        TypeScriptExpr::Lambda { .. }
        | TypeScriptExpr::Sequence { .. }
        | TypeScriptExpr::MonadDo { .. }
        | TypeScriptExpr::Decision { .. } => true,
        TypeScriptExpr::Tuple { elements } | TypeScriptExpr::Array { elements, .. } => {
            elements.iter().any(contains_scope)
        }
        TypeScriptExpr::FieldAccess { receiver, .. }
        | TypeScriptExpr::OptionalFieldAccess { receiver, .. } => contains_scope(receiver),
        TypeScriptExpr::Record { items, .. } => items.iter().any(|item| match item {
            super::TypeScriptRecordValueItem::Field { value, .. }
            | super::TypeScriptRecordValueItem::Spread { value, .. } => contains_scope(value),
        }),
        TypeScriptExpr::Binary { left, right, .. } => contains_scope(left) || contains_scope(right),
        TypeScriptExpr::Unary { operand, .. } => contains_scope(operand),
        TypeScriptExpr::Conditional {
            condition,
            then_branch,
            else_branch,
        } => {
            contains_scope(condition) || contains_scope(then_branch) || contains_scope(else_branch)
        }
        TypeScriptExpr::Call { arguments, .. }
        | TypeScriptExpr::TypeApplicationCall { arguments, .. }
        | TypeScriptExpr::ForeignTaskCall { arguments, .. }
        | TypeScriptExpr::RuntimeCall { arguments, .. } => arguments.iter().any(contains_scope),
        TypeScriptExpr::DictionaryCall {
            dictionary,
            arguments,
            ..
        } => contains_scope(dictionary) || arguments.iter().any(contains_scope),
        TypeScriptExpr::CheckedResult { value, .. } | TypeScriptExpr::Await { value } => {
            contains_scope(value)
        }
        TypeScriptExpr::Undefined
        | TypeScriptExpr::EmptyDictionary
        | TypeScriptExpr::Bigint { .. }
        | TypeScriptExpr::Number { .. }
        | TypeScriptExpr::String { .. }
        | TypeScriptExpr::Boolean { .. }
        | TypeScriptExpr::Identifier { .. }
        | TypeScriptExpr::RuntimeReference { .. }
        | TypeScriptExpr::CurriedRuntimeReference { .. } => false,
    }
}
