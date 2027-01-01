use crate::{
    effect_ops::{known_effect_operation_by_surface, KnownEffectOperation},
    unit_type, SymbolKind, SymbolNamespace, TypedDoStatement, TypedExpr, TypedParameter,
    TypedTemplatePart,
};
use seseragi_syntax::{ByteSpan, SurfaceDoItem, SurfaceExpr};
use std::collections::BTreeMap;

use super::effect_analysis::{expression_origin, is_effect_expression};
use super::pure_issues::{
    ArrayIssue, ConditionalIssue, MatchIssue, MonadDoIssue, PureCallIssue, RangeIssue, RecordIssue,
};
use super::semantic_types::{
    is_standard_never_value, semantic_values_are_compatible, semantic_values_have_same_identity,
    SemanticTypeKey, SemanticValueType,
};
use super::surface_expr::{
    analyze_resolved_expression, application, do_binding::DoBindings, ensure_recovery_hole_issue,
    let_inference::infer_closed_type, monad_do::first_action_is_in, named_type,
    PureExpressionContext, SurfaceExpressionAnalysis,
};
use super::type_ref::{
    application_argument_type_from_expr, effect_from_value_type, effect_success_type_from_expr,
    inferred_type_from_expr, is_prelude_never, typed_type_contains_hole,
};
use super::TypedResolution;

mod imported;
mod operation_contract;

use operation_contract::operation_effect;

pub(crate) struct EffectBodyAnalysis {
    pub(crate) value: TypedExpr,
    pub(crate) semantic_type: SemanticTypeKey,
    pub(crate) action_types: ActionTypes,
    pub(crate) conditional_issues: Vec<ConditionalIssue>,
    pub(crate) call_issues: Vec<PureCallIssue>,
    pub(crate) monad_do_issues: Vec<MonadDoIssue>,
    pub(crate) array_issues: Vec<ArrayIssue>,
    pub(crate) record_issues: Vec<RecordIssue>,
    pub(crate) range_issues: Vec<RangeIssue>,
    pub(crate) pattern_issues: Vec<MatchIssue>,
}

/// The checked type of each action of an Effect body, by the origin of its
/// typed expression.
///
/// A typed expression names a type by its spelling only. This keeps apart the
/// builtin `Int` and a type parameter named `Int`.
#[derive(Clone, Debug, Default)]
pub(crate) struct ActionTypes(BTreeMap<(usize, usize), SemanticTypeKey>);

impl ActionTypes {
    fn insert(&mut self, action: ByteSpan, key: SemanticTypeKey) {
        self.0.insert((action.start, action.end), key);
    }

    /// The service `name` of type `type_ref` that `action` needs.
    pub(crate) fn service(
        &self,
        action: ByteSpan,
        name: &str,
        type_ref: &crate::TypedType,
        resolution: &TypedResolution<'_>,
    ) -> SemanticValueType {
        let service = match self.arguments(action).map(|arguments| &arguments[0].key) {
            Some(SemanticTypeKey::Record(services)) => services.get(name),
            _ => None,
        };
        checked_or_named(service, type_ref, resolution)
    }

    /// The service `field` that `action` needs, or the type that the field
    /// names when no action is given.
    pub(crate) fn service_field(
        &self,
        action: Option<ByteSpan>,
        field: &crate::TypedRecordField,
        resolution: &TypedResolution<'_>,
    ) -> SemanticValueType {
        match action {
            Some(action) => self.service(action, &field.name, &field.type_ref, resolution),
            None => resolution.semantic_value_from_typed_type(&field.type_ref),
        }
    }

    /// The failure of `action`, whose typed expression names it `type_ref`.
    pub(crate) fn failure(
        &self,
        action: ByteSpan,
        type_ref: &crate::TypedType,
        resolution: &TypedResolution<'_>,
    ) -> SemanticValueType {
        checked_or_named(
            self.arguments(action).map(|arguments| &arguments[1]),
            type_ref,
            resolution,
        )
    }

    /// The failure that a do block of `actions` takes over from one of them.
    fn block_failure<'a>(
        &self,
        actions: impl Iterator<Item = &'a TypedExpr>,
        type_ref: &crate::TypedType,
    ) -> Option<&SemanticValueType> {
        actions
            .filter_map(|action| self.arguments(expression_origin(action)))
            .map(|arguments| &arguments[1])
            .find(|failure| {
                failure.type_ref == *type_ref && failure.key != SemanticTypeKey::Invalid
            })
    }

    fn arguments(&self, action: ByteSpan) -> Option<&[SemanticValueType]> {
        effect_arguments(self.0.get(&(action.start, action.end))?)
    }
}

/// The checked type of a part of an Effect. A part whose check left no type,
/// or another one than its typed expression has, is read by its name.
fn checked_or_named(
    checked: Option<&SemanticValueType>,
    type_ref: &crate::TypedType,
    resolution: &TypedResolution<'_>,
) -> SemanticValueType {
    checked
        .filter(|checked| checked.type_ref == *type_ref && checked.key != SemanticTypeKey::Invalid)
        .cloned()
        .unwrap_or_else(|| resolution.semantic_value_from_typed_type(type_ref))
}

#[derive(Default)]
pub(super) struct EffectBodyIssues {
    action_types: ActionTypes,
    /// The body's own do block, whose statements `effect_analysis` checks
    /// together with the contract of the function.
    own_block: Option<ByteSpan>,
    pub(super) conditionals: Vec<ConditionalIssue>,
    pub(super) calls: Vec<PureCallIssue>,
    pub(super) monad_dos: Vec<MonadDoIssue>,
    pub(super) arrays: Vec<ArrayIssue>,
    pub(super) records: Vec<RecordIssue>,
    pub(super) ranges: Vec<RangeIssue>,
    pub(super) patterns: Vec<MatchIssue>,
}

impl EffectBodyAnalysis {
    /// The success of the body, whose typed expression names it `type_ref`.
    pub(crate) fn success(
        &self,
        type_ref: &crate::TypedType,
        resolution: &TypedResolution<'_>,
    ) -> SemanticValueType {
        checked_or_named(
            effect_arguments(&self.semantic_type).map(|arguments| &arguments[2]),
            type_ref,
            resolution,
        )
    }
}

impl EffectBodyIssues {
    fn count(&self) -> usize {
        self.conditionals.len()
            + self.calls.len()
            + self.monad_dos.len()
            + self.arrays.len()
            + self.records.len()
            + self.ranges.len()
            + self.patterns.len()
    }

    fn of_block(own_block: Option<ByteSpan>) -> Self {
        Self {
            own_block,
            ..Self::default()
        }
    }

    fn extend(&mut self, other: Self) {
        self.action_types.0.extend(other.action_types.0);
        self.conditionals.extend(other.conditionals);
        self.calls.extend(other.calls);
        self.monad_dos.extend(other.monad_dos);
        self.arrays.extend(other.arrays);
        self.records.extend(other.records);
        self.ranges.extend(other.ranges);
        self.patterns.extend(other.patterns);
    }
}

/// The problems of expressions that may be typed more than once. Only one check
/// of each expression reports its problems: the second one, unless it finds more
/// than the first. `Invalid` then tells the caller that the expression does not
/// have the type it was checked against.
struct IssuesByExpression {
    own_block: Option<ByteSpan>,
    checks: BTreeMap<(usize, usize), EffectBodyIssues>,
}

impl IssuesByExpression {
    fn of_block(own_block: Option<ByteSpan>) -> Self {
        Self {
            own_block,
            checks: BTreeMap::new(),
        }
    }

    fn type_expression(
        &mut self,
        expression: &SurfaceExpr,
        context: &PureExpressionContext<'_>,
        resolution: &TypedResolution<'_>,
    ) -> SurfaceExpressionAnalysis {
        let mut found = EffectBodyIssues::of_block(self.own_block);
        let mut analysis =
            type_effect_expression_analysis(expression, context, resolution, &mut found);
        analysis.reported_issues = found.count() > 0;
        let place = (expression.span().start, expression.span().end);
        let first = self.checks.get(&place);
        if first.is_some_and(|first| found.count() > first.count()) {
            analysis.semantic_type = SemanticTypeKey::Invalid;
        }
        if analysis.semantic_type != SemanticTypeKey::Invalid || first.is_none() {
            // A kept result does not name the actions inside it again.
            if let Some(first) = self.checks.remove(&place) {
                for (origin, action) in first.action_types.0 {
                    found.action_types.0.entry(origin).or_insert(action);
                }
            }
            self.checks.insert(place, found);
        }
        analysis
    }

    fn report(self, issues: &mut EffectBodyIssues) {
        for found in self.checks.into_values() {
            issues.extend(found);
        }
    }
}

/// Types the body of an `effect fn`. `declared` is the Effect its contract
/// spells out, or `None` when the contract is inferred from the body.
pub(crate) fn analyze_effect_body(
    body: &SurfaceExpr,
    parameters: &[TypedParameter],
    resolution: &TypedResolution<'_>,
    evidence_parameters: Vec<super::call_evidence::ScopedCallEvidence>,
    declared: Option<SemanticValueType>,
) -> EffectBodyAnalysis {
    let context = PureExpressionContext::new(parameters, resolution)
        .with_evidence_parameters(evidence_parameters)
        .with_expected(declared);
    analyze_effect_body_in_context(body, &context, resolution)
}

pub(crate) fn analyze_effect_body_in_context(
    body: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
    resolution: &TypedResolution<'_>,
) -> EffectBodyAnalysis {
    let mut own_body = body;
    while let SurfaceExpr::Grouped { value, .. } = own_body {
        own_body = value;
    }
    // As in the body of a `fn`, the type parameters of the declaration are
    // types of their own, not types that are still to be decided.
    let context = &context.with_lexical_scope(body.span());
    let mut issues = EffectBodyIssues::of_block(Some(own_body.span()));
    let analysis = if matches!(own_body, SurfaceExpr::Do { .. }) {
        // The block types each of its actions at the contract.
        type_effect_expression_analysis(own_body, context, resolution, &mut issues)
    } else {
        type_declared_action(own_body, context, resolution, &mut issues)
    };
    let semantic_type = analysis.semantic_type;
    let mut final_analysis = SurfaceExpressionAnalysis::valid(analysis.value);
    if issues.count() == 0 {
        ensure_recovery_hole_issue(&mut final_analysis);
        issues.calls.extend(final_analysis.pure_call_issue);
    }
    EffectBodyAnalysis {
        value: final_analysis.value,
        semantic_type,
        action_types: issues.action_types,
        conditional_issues: issues.conditionals,
        call_issues: issues.calls,
        monad_do_issues: issues.monad_dos,
        array_issues: issues.arrays,
        record_issues: issues.records,
        range_issues: issues.ranges,
        pattern_issues: issues.patterns,
    }
}

/// Types an action of an `effect fn`, whose contract `context` expects.
///
/// An action whose own type fits the contract keeps that type, also when it
/// only widens to the contract (spec 5.6). Otherwise the contract fixes what
/// the action leaves open: the `succeed` in `flatMap (\n -> succeed n) source`
/// then fails with the declared type, as `source` does.
fn type_declared_action(
    action: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
    resolution: &TypedResolution<'_>,
    issues: &mut EffectBodyIssues,
) -> SurfaceExpressionAnalysis {
    let Some(contract) = context.expected() else {
        return type_effect_expression_analysis(action, context, resolution, issues);
    };
    let mut own_issues = EffectBodyIssues::of_block(issues.own_block);
    let own = type_effect_expression_analysis(
        action,
        &context.without_expected(),
        resolution,
        &mut own_issues,
    );
    if own_issues.count() == 0 && fits_contract(&own.value, &contract.type_ref, context) {
        issues.extend(own_issues);
        return own;
    }
    let mut declared_issues = EffectBodyIssues::of_block(issues.own_block);
    let declared =
        type_effect_expression_analysis(action, context, resolution, &mut declared_issues);
    // The caller compares the type of an action without errors with the
    // contract, and reports the difference.
    if declared_issues.count() > 0 && own_issues.count() == 0 {
        issues.extend(own_issues);
        return own;
    }
    issues.extend(declared_issues);
    declared
}

/// Whether an action fails and succeeds as its contract says. A record with
/// fewer fields does not fit: the action is then typed with the contract, which
/// gives the record its declared type. The caller compares the services.
fn fits_contract(
    action: &TypedExpr,
    contract: &crate::TypedType,
    context: &PureExpressionContext<'_>,
) -> bool {
    let actual = application_argument_type_from_expr(action);
    if typed_type_contains_hole(&actual) {
        return false;
    }
    let (Some(actual), Some(contract)) = (
        effect_from_value_type(&actual),
        effect_from_value_type(contract),
    ) else {
        return false;
    };
    let same = |contract: &crate::TypedType, actual: &crate::TypedType| {
        let actual = context.semantic_value_from_typed_type(actual);
        is_standard_never_value(&actual)
            || semantic_values_have_same_identity(
                &context.semantic_value_from_typed_type(contract),
                &actual,
            )
    };
    same(&contract.failure, &actual.failure)
        && (contract.success == crate::TypedType::Hole || same(&contract.success, &actual.success))
}

pub(crate) fn typed_effect_body(
    body: &SurfaceExpr,
    parameters: &[TypedParameter],
    resolution: &TypedResolution<'_>,
    evidence_parameters: Vec<super::call_evidence::ScopedCallEvidence>,
    declared: Option<SemanticValueType>,
) -> TypedExpr {
    analyze_effect_body(body, parameters, resolution, evidence_parameters, declared).value
}

fn type_effect_expression(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
    resolution: &TypedResolution<'_>,
    issues: &mut EffectBodyIssues,
) -> TypedExpr {
    type_effect_expression_analysis(expression, context, resolution, issues).value
}

fn type_effect_expression_analysis(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
    resolution: &TypedResolution<'_>,
    issues: &mut EffectBodyIssues,
) -> SurfaceExpressionAnalysis {
    let mut analysis = type_effect_expression_inner(expression, context, resolution, issues);
    super::surface_expr::own_reused_primitives(&mut analysis, context);
    issues.action_types.insert(
        expression_origin(&analysis.value),
        analysis.semantic_type.clone(),
    );
    analysis
}

fn type_effect_expression_inner(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
    resolution: &TypedResolution<'_>,
    issues: &mut EffectBodyIssues,
) -> SurfaceExpressionAnalysis {
    if let SurfaceExpr::Grouped { value, .. } = expression {
        return type_effect_expression_analysis(value, context, resolution, issues);
    }

    // In an Effect body, `pure x` with no other expected type is the Effect
    // that succeeds with x, as `effects.succeed x` is. So is `pure x` whose
    // expected Effect leaves the services or the failure open, as in the
    // callback of `forEach (\n -> do { println (show n); pure () }) xs`:
    // the do block joins that Effect with its other actions. The
    // `succeed` and `fail` of `std/effect` take the same defaults as the
    // Prelude ones: no services, and `Never` for the side they leave open.
    let constructor = if is_prelude_pure(expression, context, resolution) {
        Some(EffectConstructor::Succeed)
    } else {
        imported_effect_constructor(expression, resolution)
    };
    if let Some(constructor) = constructor {
        if let Some(effect) =
            open_effect_constructor(constructor, context.expected(), resolution.prelude_never())
        {
            let effect = context.semantic_value_from_typed_type(&effect);
            return type_effect_expression_analysis(
                expression,
                &context.with_expected(Some(effect)),
                resolution,
                issues,
            );
        }
    }

    if let SurfaceExpr::Lambda {
        parameter,
        body,
        span,
    } = expression
    {
        let analysis = super::surface_expr::lambda::type_lambda_with(
            parameter,
            body,
            *span,
            context,
            |body, body_context| {
                type_effect_expression_analysis(body, body_context, resolution, issues)
            },
        );
        return finish_effect_expression_analysis(analysis, issues);
    }

    if let SurfaceExpr::EffectfulFor {
        pattern,
        source,
        body,
        span,
    } = expression
    {
        let analysis = super::surface_expr::effectful_for::type_effectful_for_with(
            pattern,
            source,
            body,
            *span,
            context,
            |body, body_context| {
                type_effect_expression_analysis(body, body_context, resolution, issues)
            },
        );
        return finish_effect_expression_analysis(analysis, issues);
    }

    // A branch that leaves its type open is typed again at the type of another
    // branch, and so is a `let` value at its type scheme.
    let mut branch_issues = IssuesByExpression::of_block(issues.own_block);
    let mut type_branch = |body: &SurfaceExpr, branch_context: &PureExpressionContext<'_>| {
        branch_issues.type_expression(body, branch_context, resolution)
    };
    let branch_analysis = match expression {
        SurfaceExpr::Match {
            scrutinee,
            arms,
            span,
        } => Some(super::surface_expr::match_expression::type_match_with(
            scrutinee,
            arms,
            *span,
            context,
            &mut type_branch,
        )),
        SurfaceExpr::If {
            condition,
            then_branch,
            else_branch,
            span,
        } => Some(super::surface_expr::conditional::type_if_with(
            condition,
            then_branch,
            else_branch,
            *span,
            context,
            &mut type_branch,
        )),
        SurfaceExpr::Block {
            items,
            result,
            span,
        } => Some(super::surface_expr::block::type_block_with(
            items,
            result,
            *span,
            context,
            super::surface_expr::Reader::EffectLet,
            &mut type_branch,
        )),
        _ => None,
    };
    branch_issues.report(issues);
    if let Some(analysis) = branch_analysis {
        return finish_effect_expression_analysis(analysis, issues);
    }

    if let Some((operation, arguments, success_semantic)) =
        effect_application(expression, context, resolution, issues)
    {
        // Value-taking operations retain their checked source arguments,
        // including the intrinsic Unit value and its canonical result type.
        // Runtime call adaptation belongs to the target lowering boundary.
        let mut effect = operation_effect(operation, &arguments, &resolution.prelude_never());
        // `fail` succeeds with any type, so it is the argument of a function
        // that takes an Effect succeeding with `Int`.
        if operation.surface_name == "fail" {
            if let Some(success) = context
                .expected()
                .and_then(|expected| effect_from_value_type(&expected.type_ref))
                .map(|expected| expected.success)
                .filter(|success| !typed_type_contains_hole(success))
            {
                effect.success = success;
            }
        }
        let success_semantic = success_semantic.or_else(|| {
            (operation.success_type_arguments.is_empty()
                && matches!(
                    operation.success_type,
                    "Unit" | "Bool" | "Int" | "Float" | "Char" | "String"
                )
                && effect.success == named_type(operation.success_type))
            .then(|| SemanticValueType {
                type_ref: effect.success.clone(),
                key: SemanticTypeKey::Other,
            })
        });
        let value = TypedExpr::EffectCall {
            operation: operation.semantic_name.to_owned(),
            effect,
            arguments,
            origin: expression.span(),
        };
        let mut key = context
            .semantic_value_from_typed_type(&application_argument_type_from_expr(&value))
            .key;
        if let (Some(success), SemanticTypeKey::NamedGeneric { name, arguments }) =
            (success_semantic, &mut key)
        {
            if name == "Effect" && arguments.len() == 3 {
                arguments[2] = success;
            }
        }
        return SurfaceExpressionAnalysis::valid_with_semantic_type(value, key);
    }

    if let Some(analysis) =
        imported::type_imported_effect_application(expression, context, resolution, issues)
    {
        return finish_effect_expression_analysis(analysis, issues);
    }

    if let SurfaceExpr::Do {
        items,
        result,
        span,
    } = expression
    {
        let failed_call =
            match type_non_effect_do(expression, items, result.as_deref(), context, issues) {
                NonEffectDo::Typed(analysis) => return *analysis,
                NonEffectDo::FailedCall(issue) => Some(issue),
                NonEffectDo::No => None,
            };
        let reported = issues.count();
        let analysis = type_do_block(items, result.as_deref(), *span, context, resolution, issues);
        if let Some(issue) = failed_call {
            if issues.count() == reported {
                issues.calls.push(*issue);
            }
        } else if issues.own_block != Some(*span) {
            if let Some(issue) = nested_block_issue(
                &analysis.value,
                result.is_some(),
                context,
                resolution,
                &issues.action_types,
            ) {
                issues.monad_dos.push(issue);
            }
        }
        return analysis;
    }

    if matches!(expression, SurfaceExpr::Application { .. }) {
        let analysis = application::type_application_with(
            expression,
            context,
            |argument, argument_context| {
                type_effect_expression_analysis(argument, argument_context, resolution, issues)
            },
        );
        return finish_effect_expression_analysis(analysis, issues);
    }

    finish_effect_expression_analysis(analyze_resolved_expression(expression, context), issues)
}

enum NonEffectDo {
    No,
    Typed(Box<SurfaceExpressionAnalysis>),
    /// Every action is in the other monad, but an expression has an error.
    FailedCall(Box<PureCallIssue>),
}

/// Spec 4.13: a do block inside an Effect body runs in another monad when its
/// expected type, or else its first action or final expression, is a
/// non-Effect monad such as `Maybe<Int>`.
fn type_non_effect_do(
    expression: &SurfaceExpr,
    items: &[SurfaceDoItem],
    result: Option<&SurfaceExpr>,
    context: &PureExpressionContext<'_>,
    issues: &mut EffectBodyIssues,
) -> NonEffectDo {
    let origin = expression.span();
    let is_other_monad = |type_ref: &crate::TypedType| {
        super::type_ref::effect_from_value_type(type_ref).is_none()
            && matches!(
                type_ref,
                crate::TypedType::Named { arguments, .. }
                    | crate::TypedType::ExternalNamed { arguments, .. }
                    if !arguments.is_empty()
            )
    };
    let other_monad = match context.expected() {
        Some(expected) if expected.type_ref != crate::TypedType::Hole => {
            is_other_monad(&expected.type_ref)
        }
        // The body of the function is an Effect, whatever follows its `let`s.
        _ if issues.own_block == Some(origin)
            && !matches!(
                items.first(),
                Some(SurfaceDoItem::Bind { .. } | SurfaceDoItem::Expression { .. })
            ) =>
        {
            false
        }
        _ => first_action_is_in(items, result, origin, context, is_other_monad),
    };
    if !other_monad {
        return NonEffectDo::No;
    }
    // Keep the Effect body diagnostics for a block the other monad cannot
    // type either.
    let mut analysis = analyze_resolved_expression(expression, context);
    if analysis.monad_do_issue.is_some() {
        return NonEffectDo::No;
    }
    match analysis.pure_call_issue.take() {
        Some(issue) => NonEffectDo::FailedCall(Box::new(issue)),
        None => NonEffectDo::Typed(Box::new(finish_effect_expression_analysis(
            analysis, issues,
        ))),
    }
}

fn effect_application(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
    resolution: &TypedResolution<'_>,
    issues: &mut EffectBodyIssues,
) -> Option<(
    KnownEffectOperation,
    Vec<TypedExpr>,
    Option<SemanticValueType>,
)> {
    let (callee, argument_nodes) = flatten_application(expression);
    // Written type arguments instantiate the declared signature, as in a call
    // of any other function.
    let SurfaceExpr::Name {
        span,
        type_arguments: None,
        ..
    } = callee
    else {
        return None;
    };
    let target = resolution.target(*span, SymbolNamespace::Value)?;
    let symbol = resolution.symbol(target)?;
    if symbol.kind != SymbolKind::Prelude {
        return None;
    }
    let mut operation = known_effect_operation_by_surface(&symbol.spelling)?;
    // The name alone is a function value where a function is expected, as in
    // `forEach printValue values`.
    let expects_function = context
        .expected()
        .is_some_and(|expected| matches!(expected.type_ref, crate::TypedType::Function { .. }));
    if argument_nodes.is_empty() && (expects_function || operation.surface_name == "readLine") {
        return None;
    }
    if matches!(operation.surface_name, "print" | "println") {
        if argument_nodes.len() != 1 {
            return None;
        }
        let signature = context.callable(target)?.clone();
        let analysis = application::type_known_application(
            signature,
            *span,
            &argument_nodes,
            expression.span(),
            context,
            analyze_resolved_expression,
        );
        let value = finish_expression_analysis(analysis, issues);
        let TypedExpr::Call { arguments, .. } = value else {
            unreachable!("ordinary Console application retains its arguments")
        };
        return Some((operation, arguments, None));
    }
    if operation.surface_name == "mapError" && argument_nodes.len() != 2 {
        return None;
    }
    let mut print_value_semantic = None;
    let argument_span = argument_nodes
        .first()
        .map_or(*span, |argument| argument.span());
    let mut success_semantic = None;
    let mut arguments = if operation.surface_name == "printValue" && argument_nodes.len() == 1 {
        let analysis = analyze_resolved_expression(argument_nodes[0], &context.without_expected());
        print_value_semantic = Some(super::semantic_types::SemanticValueType {
            type_ref: inferred_type_from_expr(&analysis.value),
            key: analysis.semantic_type.clone(),
        });
        vec![finish_expression_analysis(analysis, issues)]
    } else if operation.surface_name == "succeed" && argument_nodes.len() == 1 {
        // The value takes the success type of the expected Effect, as the
        // lambda in `succeed (\a b -> a + b) <*> succeed 2 <*> succeed 3`.
        let analysis = analyze_resolved_expression(
            argument_nodes[0],
            &context.with_expected(constructor_argument(operation, context)),
        );
        success_semantic = Some(SemanticValueType {
            type_ref: inferred_type_from_expr(&analysis.value),
            key: analysis.semantic_type.clone(),
        });
        vec![finish_expression_analysis(analysis, issues)]
    } else if operation.surface_name == "fromEither" && argument_nodes.len() == 1 {
        let argument = argument_nodes[0];
        let expected = constructor_argument(operation, context);
        let mut analysis = analyze_resolved_expression(argument, &context.with_expected(expected));
        // `Right 1` can have any failure, so its Effect fails with nothing.
        if let Some(expected) = application::either_without_failure(&analysis, context) {
            let retyped =
                analyze_resolved_expression(argument, &context.with_expected(Some(expected)));
            if !retyped.has_issues() {
                analysis = retyped;
            }
        }
        vec![finish_expression_analysis(analysis, issues)]
    } else if operation.surface_name == "mapError" {
        // The source Effect fixes the failure the mapping function receives,
        // as in `readLine () |> mapError (\e -> StdinFailed e)`.
        // The expected Effect fails with what the mapping function returns,
        // so it is only a guess for a source that does not fix its own type.
        let source_type = infer_closed_type(argument_nodes[1], context);
        let source_context =
            context.with_expected(source_type.or_else(|| context.expected().cloned()));
        let source = type_effect_expression(argument_nodes[1], &source_context, resolution, issues);
        let mapping_context = operation_contract::expression_effect(&source)
            .filter(|effect| effect.failure != crate::TypedType::Hole)
            .map(|effect| {
                context.with_expected(Some(context.semantic_value_from_typed_type(
                    &crate::TypedType::Function {
                        parameter: Box::new(effect.failure),
                        result: Box::new(crate::TypedType::Hole),
                    },
                )))
            });
        vec![
            type_pure_expression(
                argument_nodes[0],
                mapping_context
                    .as_ref()
                    .unwrap_or(&context.without_expected()),
                issues,
            ),
            source,
        ]
    } else {
        let context = context.with_expected(
            (argument_nodes.len() == 1)
                .then(|| constructor_argument(operation, context))
                .flatten(),
        );
        argument_nodes
            .into_iter()
            .map(|argument| type_pure_expression(argument, &context, issues))
            .collect::<Vec<_>>()
    };
    if operation.surface_name == "printValue" {
        if let [value] = arguments.as_slice() {
            let value_semantic =
                print_value_semantic.expect("single printValue argument was analyzed");
            let (trait_identity, evidence) =
                match context.select_show_evidence(value_semantic.clone()) {
                    Ok((trait_identity, evidence)) => (trait_identity, Some(evidence)),
                    Err(constraint) => {
                        issues.calls.push(super::surface_expr::missing_instance_of(
                            &[(argument_span, &value_semantic)],
                            *span,
                            constraint,
                            context,
                        ));
                        ("std/prelude::Show".to_owned(), None)
                    }
                };
            arguments = vec![TypedExpr::Template {
                parts: vec![TypedTemplatePart::Interpolation {
                    value: Box::new(value.clone()),
                    evidence,
                    trait_identity,
                    origin: super::effect_analysis::expression_origin(value),
                }],
                type_ref: named_type("String"),
                origin: expression.span(),
            }];
            operation = known_effect_operation_by_surface("print")
                .expect("printValue desugaring requires the standard print operation");
        }
    }
    if operation.surface_name == "readLine"
        && matches!(arguments.as_slice(), [TypedExpr::Unit { .. }])
    {
        arguments.clear();
    }
    Some((operation, arguments, success_semantic))
}

/// The argument that makes `succeed`, `fail`, or `fromEither` build the
/// expected Effect, as far as that Effect is known.
fn constructor_argument(
    operation: KnownEffectOperation,
    context: &PureExpressionContext<'_>,
) -> Option<SemanticValueType> {
    let crate::TypedType::Named { name, arguments } = &context.expected()?.type_ref else {
        return None;
    };
    let [_, failure, success] = arguments.as_slice() else {
        return None;
    };
    if name != "Effect" {
        return None;
    }
    let known = |slot: &crate::TypedType| !typed_type_contains_hole(slot);
    // A failure of type `Never` has no value to expect here. The contract of
    // the function reports the failure that it does not declare.
    let fails = known(failure) && !is_prelude_never(failure);
    let argument = match operation.surface_name {
        "succeed" if *success != crate::TypedType::Hole => success.clone(),
        "fail" if fails => failure.clone(),
        "fromEither" if fails && known(success) => crate::TypedType::Named {
            name: "Either".to_owned(),
            arguments: vec![failure.clone(), success.clone()],
        },
        _ => return None,
    };
    Some(context.semantic_value_from_typed_type(&argument))
}

/// The type of every action of a do block that runs as an Effect. The caller
/// types the block again against the Effect they join, and reports its errors.
pub(super) fn do_action_types(
    items: &[SurfaceDoItem],
    result: Option<&SurfaceExpr>,
    origin: ByteSpan,
    context: &PureExpressionContext<'_>,
    resolution: &TypedResolution<'_>,
) -> Vec<crate::TypedType> {
    let mut issues = EffectBodyIssues::default();
    let block = type_do_block(items, result, origin, context, resolution, &mut issues);
    let TypedExpr::DoBlock {
        statements, result, ..
    } = block.value
    else {
        return Vec::new();
    };
    statements
        .iter()
        .filter_map(|statement| match statement {
            TypedDoStatement::Effect { value } | TypedDoStatement::Bind { value, .. } => {
                Some(value)
            }
            TypedDoStatement::PureLet { .. } => None,
        })
        .chain([result.as_ref()])
        .map(application_argument_type_from_expr)
        .collect()
}

fn type_do_block(
    items: &[SurfaceDoItem],
    result: Option<&SurfaceExpr>,
    origin: ByteSpan,
    base_context: &PureExpressionContext<'_>,
    resolution: &TypedResolution<'_>,
    issues: &mut EffectBodyIssues,
) -> SurfaceExpressionAnalysis {
    let scoped_context = base_context
        .with_lexical_scope(origin)
        .with_shared_analyses();
    let base_context = &scoped_context;
    let mut locals = base_context.scoped_locals();
    let mut inferred_callables = base_context.scoped_callables();
    let mut statements = Vec::new();
    let type_action = if issues.own_block == Some(origin) {
        type_declared_action
    } else {
        type_effect_expression_analysis
    };
    let bindings = DoBindings::new(items, result, base_context);

    for (index, item) in items.iter().enumerate() {
        let context = base_context.with_scope(&mut locals, &inferred_callables);
        match item {
            SurfaceDoItem::Expression { value, .. } => {
                // Only the final expression succeeds with the block's value.
                let context = context.with_expected(
                    context
                        .expected()
                        .and_then(|expected| with_open_success(&expected.type_ref))
                        .map(|expected| context.semantic_value_from_typed_type(&expected)),
                );
                statements.push(TypedDoStatement::Effect {
                    value: type_action(value, &context, resolution, issues).value,
                });
            }
            SurfaceDoItem::Bind {
                pattern,
                value,
                span,
            } => {
                let type_value = |expected| {
                    let mut issues = EffectBodyIssues::of_block(issues.own_block);
                    let context = context.with_expected(expected);
                    let analysis =
                        type_effect_expression_analysis(value, &context, resolution, &mut issues);
                    (analysis, issues)
                };
                let mut bound = bindings.bound_value(
                    index,
                    type_value(None),
                    |_, issues| issues.count() > 0,
                    |expected| type_value(Some(expected)),
                );
                if issues.own_block == Some(origin)
                    && bound.payload.is_none()
                    && bound.issues.count() == 0
                {
                    // Only the contract gives `{ y: 1 }` in a failure the type
                    // that the function declares.
                    let declared = declared_bind_type(&bound.analysis.value, &context)
                        .map(|expected| type_value(Some(expected)));
                    if let Some((analysis, issues)) = declared {
                        let fits = context.expected().is_some_and(|contract| {
                            with_open_success(&contract.type_ref).is_some_and(|contract| {
                                fits_contract(&analysis.value, &contract, &context)
                            })
                        });
                        if fits && issues.count() == 0 {
                            bound.analysis = analysis;
                            bound.issues = issues;
                        }
                    }
                }
                issues.extend(bound.issues);
                let analysis = bound.analysis;
                let success = bound
                    .payload
                    .or_else(|| effect_success_semantic(&analysis).cloned());
                let input = success.unwrap_or_else(|| {
                    resolution.semantic_value_from_typed_type(&effect_success_type_from_expr(
                        &analysis.value,
                    ))
                });
                let bound = value.span();
                let value = analysis.value;
                let mut pattern_analysis =
                    super::surface_expr::pattern::type_pattern(pattern, &input, &context);
                super::record_pattern_source(
                    &mut pattern_analysis.issues,
                    pattern.span(),
                    super::TypeSource::Value(bound),
                );
                if pattern_analysis.is_refutable() {
                    issues.calls.push(PureCallIssue::RefutableBindingPattern {
                        pattern: pattern.span(),
                        surface: "do bind",
                    });
                }
                locals.extend(pattern_analysis.locals.clone());
                issues.patterns.extend(pattern_analysis.issues);
                statements.push(TypedDoStatement::Bind {
                    pattern: pattern_analysis.typed,
                    value,
                    origin: *span,
                });
            }
            SurfaceDoItem::Let {
                pattern,
                type_ref,
                value,
                span,
            } => {
                let mut value_issues = IssuesByExpression::of_block(issues.own_block);
                let binding = super::surface_expr::pattern::type_pattern_binding(
                    pattern,
                    type_ref.as_ref(),
                    value,
                    &context,
                    super::surface_expr::Reader::EffectLet,
                    |value, value_context| {
                        value_issues.type_expression(value, value_context, resolution)
                    },
                );
                value_issues.report(issues);
                if let Some(issue) = binding.mismatch {
                    issues.calls.push(issue);
                }
                if let Some(issue) = binding.expression.conditional_issue.clone() {
                    issues.conditionals.push(*issue);
                }
                if let Some(issue) = binding.expression.pure_call_issue.clone() {
                    issues.calls.push(issue);
                }
                if let Some(issue) = binding.expression.monad_do_issue.clone() {
                    issues.monad_dos.push(issue);
                }
                if let Some(issue) = binding.expression.array_issue.clone() {
                    issues.arrays.push(issue);
                }
                if let Some(issue) = binding.expression.record_issue.clone() {
                    issues.records.push(issue);
                }
                if let Some(issue) = binding.expression.range_issue.clone() {
                    issues.ranges.push(*issue);
                }
                if binding.pattern.is_refutable() {
                    issues.calls.push(PureCallIssue::RefutableBindingPattern {
                        pattern: pattern.span(),
                        surface: "do let",
                    });
                }
                for (symbol, callable) in binding
                    .inferred_callable
                    .iter()
                    .chain(&binding.component_callables)
                {
                    inferred_callables.insert(*symbol, callable.clone());
                }
                locals.extend(binding.pattern.locals.clone());
                issues.patterns.extend(binding.pattern.issues);
                issues
                    .patterns
                    .extend(binding.expression.match_issues.clone());
                statements.push(TypedDoStatement::PureLet {
                    constraints: binding
                        .inferred_callable
                        .as_ref()
                        .map(|(_, callable)| callable.constraints.clone())
                        .unwrap_or_default(),
                    constraint_identities: binding
                        .inferred_callable
                        .as_ref()
                        .map(|(_, callable)| callable.constraint_identities.clone())
                        .unwrap_or_default(),
                    type_parameters: binding
                        .pattern
                        .locals
                        .keys()
                        .next()
                        .filter(|_| binding.pattern.locals.len() == 1)
                        .and_then(|symbol| {
                            inferred_callables
                                .get(symbol)
                                .or_else(|| context.callable(*symbol))
                        })
                        .map(|signature| signature.type_parameters.clone())
                        .filter(|_| binding.component_type_parameters.is_empty())
                        .unwrap_or_else(|| binding.component_type_parameters.clone()),
                    pattern: binding.pattern.typed,
                    value: binding.expression.value,
                    origin: *span,
                });
            }
        }
    }

    let context = base_context.with_scope(&mut locals, &inferred_callables);
    let result = result
        .map(|result| type_action(result, &context, resolution, issues))
        .unwrap_or_else(|| {
            SurfaceExpressionAnalysis::valid(TypedExpr::Unit {
                type_ref: unit_type(),
                origin: insertion_point(origin),
            })
        });
    let success = effect_success_semantic(&result)
        .cloned()
        .unwrap_or_else(|| SemanticValueType {
            type_ref: inferred_type_from_expr(&result.value),
            key: result.semantic_type.clone(),
        });
    let value = TypedExpr::DoBlock {
        statements,
        result: Box::new(result.value),
        origin,
    };
    let mut key = context
        .semantic_value_from_typed_type(&application_argument_type_from_expr(&value))
        .key;
    if let SemanticTypeKey::NamedGeneric { name, arguments } = &mut key {
        if name == "Effect" && arguments.len() == 3 {
            if let Some(failure) = issues
                .action_types
                .block_failure(block_actions(&value), &arguments[1].type_ref)
            {
                arguments[1] = failure.clone();
            }
            arguments[2] = success;
        }
    }
    SurfaceExpressionAnalysis::valid_with_semantic_type(value, key)
}

/// The actions of a do block, with its final expression last.
fn block_actions(block: &TypedExpr) -> impl Iterator<Item = &TypedExpr> {
    let (statements, result) = match block {
        TypedExpr::DoBlock {
            statements, result, ..
        } => (statements.as_slice(), Some(result.as_ref())),
        _ => (&[][..], None),
    };
    statements
        .iter()
        .filter_map(|statement| match statement {
            TypedDoStatement::Effect { value } | TypedDoStatement::Bind { value, .. } => {
                Some(value)
            }
            TypedDoStatement::PureLet { .. } => None,
        })
        .chain(result)
}

/// The first action of a do block inside an Effect body that is no Effect, or
/// that fails (spec 5.6) or needs a service (spec 5.4) with another type than
/// the actions before it.
fn nested_block_issue(
    block: &TypedExpr,
    has_result: bool,
    context: &PureExpressionContext<'_>,
    resolution: &TypedResolution<'_>,
    action_types: &ActionTypes,
) -> Option<MonadDoIssue> {
    let TypedExpr::DoBlock { origin, .. } = block else {
        return None;
    };
    if !has_result {
        return Some(MonadDoIssue::MissingFinalExpression { do_block: *origin });
    }
    let Some(action) = block_actions(block).find(|action| !is_effect_expression(action)) else {
        return mixed_failure_issue(block, context, action_types)
            .or_else(|| mixed_service_issue(block, resolution, action_types));
    };
    let actual = inferred_type_from_expr(action);
    // An action without a type has its own error.
    if actual == crate::TypedType::Hole {
        return None;
    }
    Some(MonadDoIssue::ConstructorMismatch {
        expression: expression_origin(action),
        expected: with_open_success(&application_argument_type_from_expr(block))?,
        actual,
    })
}

fn mixed_service_issue(
    block: &TypedExpr,
    resolution: &TypedResolution<'_>,
    action_types: &ActionTypes,
) -> Option<MonadDoIssue> {
    let environments = block_actions(block).filter_map(|action| {
        let effect = effect_from_value_type(&application_argument_type_from_expr(action))?;
        Some((expression_origin(action), effect.environment))
    });
    super::service_conflict::service_type_conflict(environments, |origin, service| {
        action_types.service_field(origin, service, resolution)
    })
    .map(MonadDoIssue::ServiceTypeConflict)
}

fn mixed_failure_issue(
    block: &TypedExpr,
    context: &PureExpressionContext<'_>,
    action_types: &ActionTypes,
) -> Option<MonadDoIssue> {
    let mut first = None;
    for action in block_actions(block) {
        let actual = application_argument_type_from_expr(action);
        let Some(failure) = effect_from_value_type(&actual).map(|effect| effect.failure) else {
            continue;
        };
        if is_prelude_never(&failure) || typed_type_contains_hole(&failure) {
            continue;
        }
        let failure = action_types
            .block_failure(std::iter::once(action), &failure)
            .cloned()
            .unwrap_or_else(|| context.semantic_value_from_typed_type(&failure));
        let Some((expected, expected_failure)) = &first else {
            first = Some((actual, failure));
            continue;
        };
        if !semantic_values_are_compatible(expected_failure, &failure) {
            return Some(MonadDoIssue::ConstructorMismatch {
                expression: expression_origin(action),
                expected: with_open_success(expected)?,
                actual,
            });
        }
    }
    None
}

/// The type at which the contract of the block types the value of a bind that
/// fails with another type. The value keeps the success type that it has.
fn declared_bind_type(
    action: &TypedExpr,
    context: &PureExpressionContext<'_>,
) -> Option<SemanticValueType> {
    let contract = &context.expected()?.type_ref;
    let actual = application_argument_type_from_expr(action);
    if typed_type_contains_hole(&actual)
        || fits_contract(action, &with_open_success(contract)?, context)
    {
        return None;
    }
    let success = effect_from_value_type(&actual)?.success;
    let declared = with_success(contract, success)?;
    Some(context.semantic_value_from_typed_type(&declared))
}

/// The expected type of an action whose value the block drops.
fn with_open_success(expected: &crate::TypedType) -> Option<crate::TypedType> {
    with_success(expected, crate::TypedType::Hole)
}

fn with_success(
    expected: &crate::TypedType,
    success: crate::TypedType,
) -> Option<crate::TypedType> {
    let mut open = expected.clone();
    match &mut open {
        crate::TypedType::Named { arguments, .. }
        | crate::TypedType::ExternalNamed { arguments, .. }
            if arguments.len() == 3 =>
        {
            arguments[2] = success;
            Some(open)
        }
        _ => None,
    }
}

pub(super) fn effect_success_semantic(
    analysis: &SurfaceExpressionAnalysis,
) -> Option<&SemanticValueType> {
    effect_arguments(&analysis.semantic_type)?.get(2)
}

/// The services, failure and success of an Effect type.
fn effect_arguments(key: &SemanticTypeKey) -> Option<&[SemanticValueType]> {
    match key {
        SemanticTypeKey::NamedGeneric { name, arguments }
            if name == "Effect" && arguments.len() == 3 =>
        {
            Some(arguments)
        }
        SemanticTypeKey::ExternalNominal {
            canonical,
            arguments,
        } if canonical == "std/prelude::Effect" && arguments.len() == 3 => Some(arguments),
        _ => None,
    }
}

fn type_pure_expression(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
    issues: &mut EffectBodyIssues,
) -> TypedExpr {
    finish_expression_analysis(analyze_resolved_expression(expression, context), issues)
}

fn finish_expression_analysis(
    analysis: SurfaceExpressionAnalysis,
    issues: &mut EffectBodyIssues,
) -> TypedExpr {
    if let Some(issue) = analysis.conditional_issue {
        issues.conditionals.push(*issue);
    }
    if let Some(issue) = analysis.array_issue {
        issues.arrays.push(issue);
    }
    if let Some(issue) = analysis.record_issue {
        issues.records.push(issue);
    }
    if let Some(issue) = analysis.range_issue {
        issues.ranges.push(*issue);
    }
    if let Some(issue) = analysis.pure_call_issue {
        issues.calls.push(issue);
    }
    if let Some(issue) = analysis.monad_do_issue {
        issues.monad_dos.push(issue);
    }
    issues.patterns.extend(analysis.match_issues);
    analysis.value
}

fn finish_effect_expression_analysis(
    analysis: SurfaceExpressionAnalysis,
    issues: &mut EffectBodyIssues,
) -> SurfaceExpressionAnalysis {
    // Effect analysis accumulates diagnostics externally, but callers still
    // need the inferred identity. Reconstructing it from a display type can
    // capture a same-name nominal declaration.
    let semantic_type = analysis.semantic_type.clone();
    let value = finish_expression_analysis(analysis, issues);
    SurfaceExpressionAnalysis::valid_with_semantic_type(value, semantic_type)
}

#[derive(Clone, Copy, PartialEq)]
enum EffectConstructor {
    Succeed,
    Fail,
}

/// `std/effect`'s `succeed x` or `fail e`, written plainly or through a
/// namespace import.
fn imported_effect_constructor(
    expression: &SurfaceExpr,
    resolution: &TypedResolution<'_>,
) -> Option<EffectConstructor> {
    let (callee, arguments) = flatten_application(expression);
    if arguments.len() != 1 {
        return None;
    }
    let target = resolution.target(callee.span(), SymbolNamespace::Value)?;
    match resolution.symbol(target)?.canonical.as_deref()? {
        "std/effect::succeed" => Some(EffectConstructor::Succeed),
        "std/effect::fail" => Some(EffectConstructor::Fail),
        _ => None,
    }
}

/// Whether `expression` is `fail error`, whose success type only its context
/// decides.
pub(super) fn is_effect_failure(
    expression: &SurfaceExpr,
    resolution: &TypedResolution<'_>,
) -> bool {
    let mut expression = expression;
    while let SurfaceExpr::Grouped { value, .. } = expression {
        expression = value;
    }
    let (callee, arguments) = flatten_application(expression);
    arguments.len() == 1
        && resolution
            .target(callee.span(), SymbolNamespace::Value)
            .and_then(|target| resolution.symbol(target)?.canonical.as_deref())
            .is_some_and(|canonical| matches!(canonical, "std/effect::fail" | "std/prelude::fail"))
}

// The Effect that `succeed` (or `pure`) or `fail` builds when the expected
// type is missing or leaves open the services or the side the constructor
// does not supply: no services, and `Never` for that side.
fn open_effect_constructor(
    constructor: EffectConstructor,
    expected: Option<&SemanticValueType>,
    prelude_never: crate::TypedType,
) -> Option<crate::TypedType> {
    let hole = crate::TypedType::Hole;
    let (services, failure, success) = match expected.map(|expected| &expected.type_ref) {
        None => (hole.clone(), hole.clone(), hole.clone()),
        Some(crate::TypedType::Named { name, arguments })
            if name == "Effect" && arguments.len() == 3 =>
        {
            (
                arguments[0].clone(),
                arguments[1].clone(),
                arguments[2].clone(),
            )
        }
        Some(_) => return None,
    };
    let unsupplied = match constructor {
        EffectConstructor::Succeed => &failure,
        EffectConstructor::Fail => &success,
    };
    if services != hole && *unsupplied != hole {
        return None;
    }
    let services = match services {
        crate::TypedType::Hole => crate::TypedType::Record {
            closed: true,
            fields: Vec::new(),
        },
        services => services,
    };
    let never = |slot: crate::TypedType| match slot {
        crate::TypedType::Hole => prelude_never.clone(),
        slot => slot,
    };
    let (failure, success) = match constructor {
        EffectConstructor::Succeed => (never(failure), success),
        EffectConstructor::Fail => (failure, never(success)),
    };
    Some(crate::TypedType::Named {
        name: "Effect".to_owned(),
        arguments: vec![services, failure, success],
    })
}

fn is_prelude_pure(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
    resolution: &TypedResolution<'_>,
) -> bool {
    let (callee, arguments) = flatten_application(expression);
    let SurfaceExpr::Name { span, .. } = callee else {
        return false;
    };
    arguments.len() == 1
        && resolution
            .target(*span, SymbolNamespace::Value)
            .and_then(|target| context.callable(target))
            .is_some_and(|callable| {
                callable.trait_identity.as_deref() == Some("std/prelude::Applicative")
                    && callable.trait_method.as_deref() == Some("pure")
            })
}

fn flatten_application(expression: &SurfaceExpr) -> (&SurfaceExpr, Vec<&SurfaceExpr>) {
    let mut callee = expression;
    let mut arguments = Vec::new();
    while let SurfaceExpr::Application {
        function, argument, ..
    } = callee
    {
        arguments.push(argument.as_ref());
        callee = function.as_ref();
    }
    arguments.reverse();
    (callee, arguments)
}

fn insertion_point(origin: ByteSpan) -> ByteSpan {
    let point = origin.end.saturating_sub(1);
    ByteSpan {
        start: point,
        end: point,
    }
}
