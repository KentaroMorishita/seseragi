use crate::typed::effect_analysis::contracts::type_ref_span;
use crate::typed::explained::ExplainedTypes;
use crate::typed::pure_issues::{
    binding_value_rule, record_expected_source, record_pattern_source, BindingConflict, MatchIssue,
    PatternConflict, PureCallIssue, TypeSource,
};
use crate::typed::semantic_types::{
    semantic_values_are_compatible, SemanticTypeKey, SemanticValueType,
};
use crate::typed::type_ref::{application_argument_type_from_expr, typed_type_contains_hole};
use crate::{SymbolId, TypedPattern, TypedType};
use seseragi_syntax::{SurfaceExpr, SurfacePattern, TypeRef};
use std::collections::BTreeMap;

use super::instantiation::explain_value;
use super::{PureExpressionContext, SurfaceExpressionAnalysis};

mod literal;
mod record;
mod struct_pattern;
mod unfixed;

pub(super) use literal::LiteralPattern;
use literal::{type_boolean_pattern, type_integer_pattern, type_string_pattern};
use record::type_record_pattern;
use struct_pattern::type_struct_pattern;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum CoveragePattern {
    Any,
    Never,
    Literal(LiteralPattern),
    Constructor {
        constructor: SymbolId,
        argument: Option<Box<CoveragePattern>>,
        only_variant: bool,
    },
    Tuple(Vec<CoveragePattern>),
    Array {
        elements: Vec<CoveragePattern>,
        has_rest: bool,
    },
    List {
        elements: Vec<CoveragePattern>,
        has_rest: bool,
    },
    Record(Vec<(String, CoveragePattern)>),
    Invalid,
}

pub(crate) struct PatternAnalysis {
    pub(crate) typed: TypedPattern,
    pub(super) coverage: CoveragePattern,
    pub(crate) locals: BTreeMap<SymbolId, SemanticValueType>,
    pub(crate) issues: Vec<MatchIssue>,
    pub(super) invalid: bool,
}

pub(crate) struct PatternBindingAnalysis {
    pub(crate) inferred_callable: Option<(SymbolId, crate::typed::functions::TopLevelPureFunction)>,
    pub(crate) expression: SurfaceExpressionAnalysis,
    pub(crate) pattern: PatternAnalysis,
    pub(crate) mismatch: Option<PureCallIssue>,
    /// The schemes of the names a destructuring `let` binds, one for each
    /// name whose type keeps a generalized parameter, and the parameters of
    /// the whole value they are drawn from.
    pub(crate) component_callables: Vec<(SymbolId, crate::typed::functions::TopLevelPureFunction)>,
    pub(crate) component_type_parameters: Vec<seseragi_syntax::TypeParameter>,
}

pub(crate) fn type_pattern_binding(
    pattern: &SurfacePattern,
    annotation: Option<&TypeRef>,
    value: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
    reader: super::Reader,
    mut analyze: impl FnMut(&SurfaceExpr, &PureExpressionContext<'_>) -> SurfaceExpressionAnalysis,
) -> PatternBindingAnalysis {
    let expected = annotation.map(|type_ref| context.semantic_value_from_type_ref(type_ref));
    let mut ungrouped = value;
    while let SurfaceExpr::Grouped { value, .. } = ungrouped {
        ungrouped = value;
    }
    // Most blocks, matches and literals fix their type on their own. Typing
    // them once here keeps nested ones from doubling the work at each level.
    // One with an open part is typed again with its scheme, so the open values
    // inside it are kept.
    let may_be_open = annotation.is_none() && super::let_inference::may_give_open_value(ungrouped);
    let shared = may_be_open.then(|| context.with_expected(None).with_shared_analyses());
    let context = shared.as_ref().unwrap_or(context);
    let mut type_value = |value_context: &PureExpressionContext<'_>| {
        let known = value_context.retyped.as_ref().filter(|_| may_be_open);
        if let Some(known) = known.filter(|known| known.holds(reader, value.span(), value_context))
        {
            return known.analysis(reader, value.span(), value_context);
        }
        if matches!(
            ungrouped,
            SurfaceExpr::Name { .. } | SurfaceExpr::Member { .. }
        ) {
            super::analyze_resolved_expression(value, value_context)
        } else {
            // In a `do` block `analyze` types the value as an action would be,
            // and does not drop the fields that only the annotation shows.
            let mut analysis = analyze(value, value_context);
            super::hidden_fields::drop_hidden_fields(&mut analysis, value_context.expected());
            analysis
        }
    };
    let record = |value_context: &PureExpressionContext<'_>,
                  analysis: &SurfaceExpressionAnalysis| {
        if let Some(known) = &value_context.retyped {
            if !known.holds(reader, value.span(), value_context) {
                known.record(reader, value.span(), value_context, analysis);
            }
        }
    };
    let first = may_be_open.then(|| type_value(context));
    // A value with a problem keeps its first result, so each problem is
    // reported once.
    let is_closed = first.as_ref().is_some_and(|first| {
        first.has_issues()
            || super::open_branch::open_names(&super::open_branch::checked_value(first), context)
                .is_empty()
    });
    let mut inferred = (annotation.is_none() && !is_closed)
        .then(|| context.infer_let(value))
        .flatten();
    let mut expression_context = if expected.is_some() {
        context.with_expected(expected.clone())
    } else {
        context.with_inferred_let(value, inferred.clone())
    };
    let mut expression = match first {
        Some(first) if inferred.is_none() => first,
        Some(first) => {
            record(context, &first);
            let expression = type_value(&expression_context);
            if expression.has_issues() || expression.semantic_type == SemanticTypeKey::Invalid {
                inferred = None;
                expression_context = context.with_expected(None);
                first
            } else {
                record(&expression_context, &expression);
                expression
            }
        }
        None => type_value(&expression_context),
    };
    let source = annotation.map_or(TypeSource::Value(value.span()), |annotation| {
        TypeSource::Annotation(type_ref_span(annotation))
    });
    record_expected_source(&mut expression, value, source.clone());
    let actual = SemanticValueType {
        type_ref: application_argument_type_from_expr(&expression.value),
        key: expression.semantic_type.clone(),
    };
    let mismatch = expected.as_ref().and_then(|expected| {
        // An alias used without its type arguments is a type function, not a
        // value type. Its arity error is reported where the alias is written.
        (!typed_type_contains_hole(&expected.type_ref)
            && !matches!(expected.type_ref, TypedType::TypeFunction { .. })
            && !typed_type_contains_hole(&actual.type_ref)
            && !semantic_values_are_compatible(expected, &actual))
        .then(|| PureCallIssue::LocalBindingTypeMismatch {
            conflict: annotation
                .filter(|_| !expression.has_issues())
                .map(|annotation| {
                    let mut explained = ExplainedTypes::new(expected, &actual);
                    explain_value(&mut explained, ungrouped, &actual, &expression_context);
                    Box::new(BindingConflict {
                        annotation: type_ref_span(annotation),
                        value: ungrouped.span(),
                        rule: binding_value_rule(ungrouped),
                        explained,
                    })
                }),
            binding: pattern.span(),
            expected: expected.type_ref.clone(),
            actual: actual.type_ref.clone(),
        })
    });
    // Keep the initializer's generalized binder boundary while hydrating its
    // checked value. The outer context would normalize the anonymous Unit
    // stage before a same-spelled quantified parameter is introduced.
    let input = expected.unwrap_or_else(|| expression_context.hydrate_semantic_value(actual));
    let surface_pattern = pattern;
    let mut pattern = type_pattern(pattern, &input, &expression_context);
    record_pattern_source(&mut pattern.issues, surface_pattern.span(), source);
    let inferred = inferred.filter(|_| expression.pure_call_issue.is_none());
    let mut component_callables = Vec::new();
    let mut component_type_parameters = Vec::new();
    let inferred_callable = match (&inferred, surface_pattern) {
        (Some(inferred), SurfacePattern::Name { .. }) if pattern.locals.len() == 1 => {
            pattern.locals.keys().next().and_then(|symbol| {
                let name = context.resolution.symbol(*symbol)?.spelling.clone();
                Some((*symbol, inferred.callable(name, context)))
            })
        }
        (Some(inferred), _) => {
            // `let (p, _) = (Nothing, 1)` gives `p` the scheme of its own
            // part of the value, as `let p = Nothing` would.
            for (symbol, local) in &pattern.locals {
                let Some(component) = inferred.component(&local.type_ref) else {
                    continue;
                };
                let Some(name) = context
                    .resolution
                    .symbol(*symbol)
                    .map(|symbol| symbol.spelling.clone())
                else {
                    continue;
                };
                component_callables.push((*symbol, component.callable(name, context)));
            }
            if !component_callables.is_empty() {
                component_type_parameters = inferred.parameters.clone();
            }
            None
        }
        (None, _) => None,
    };
    PatternBindingAnalysis {
        inferred_callable,
        expression,
        pattern,
        mismatch,
        component_callables,
        component_type_parameters,
    }
}

impl PatternAnalysis {
    pub(crate) fn is_irrefutable(&self) -> bool {
        !self.invalid && coverage_is_irrefutable(&self.coverage)
    }

    pub(crate) fn is_refutable(&self) -> bool {
        !self.invalid && !coverage_is_irrefutable(&self.coverage)
    }
}

fn coverage_is_irrefutable(pattern: &CoveragePattern) -> bool {
    match pattern {
        CoveragePattern::Any => true,
        CoveragePattern::Tuple(elements) => elements.iter().all(coverage_is_irrefutable),
        CoveragePattern::Array { elements, has_rest }
        | CoveragePattern::List { elements, has_rest } => *has_rest && elements.is_empty(),
        CoveragePattern::Record(fields) => fields
            .iter()
            .all(|(_, pattern)| coverage_is_irrefutable(pattern)),
        CoveragePattern::Constructor {
            argument,
            only_variant,
            ..
        } => *only_variant && argument.as_deref().is_none_or(coverage_is_irrefutable),
        CoveragePattern::Literal(_) | CoveragePattern::Never | CoveragePattern::Invalid => false,
    }
}

pub(crate) fn type_pattern(
    pattern: &SurfacePattern,
    expected: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> PatternAnalysis {
    if expected.key == SemanticTypeKey::Invalid {
        let mut analysis = suppressed_invalid(pattern_span(pattern));
        if expected.type_ref == TypedType::Hole {
            analysis.typed = unfixed::typed_pattern(pattern, context);
        }
        return analysis;
    }
    match pattern {
        SurfacePattern::Integer { raw, span } => type_integer_pattern(raw, *span, expected),
        SurfacePattern::Char { raw, span } => literal::type_char_pattern(raw, *span, expected),
        SurfacePattern::String { raw, span } => type_string_pattern(raw, *span, expected),
        SurfacePattern::Boolean { value, span } => type_boolean_pattern(*value, *span, expected),
        SurfacePattern::Unit { span } => literal::type_unit_pattern(*span, expected),
        SurfacePattern::Wildcard { span } => PatternAnalysis {
            typed: TypedPattern::Wildcard {
                type_ref: expected.type_ref.clone(),
                origin: *span,
            },
            coverage: CoveragePattern::Any,
            locals: BTreeMap::new(),
            issues: Vec::new(),
            invalid: false,
        },
        SurfacePattern::Name {
            name,
            name_span,
            span,
        } => {
            let Some(symbol) = context.binding_symbol(*name_span) else {
                if context.binding_resolution_failed(*name_span) {
                    return suppressed_invalid(*span);
                }
                return invalid(*span, "pattern binding has no resolved symbol");
            };
            let mut locals = BTreeMap::new();
            locals.insert(symbol, expected.clone());
            PatternAnalysis {
                typed: TypedPattern::Binding {
                    symbol,
                    name: name.clone(),
                    type_ref: expected.type_ref.clone(),
                    origin: *span,
                },
                coverage: CoveragePattern::Any,
                locals,
                issues: Vec::new(),
                invalid: false,
            }
        }
        SurfacePattern::Constructor {
            name,
            name_span,
            argument,
            span,
        } => match argument.as_deref() {
            // `alias.Profile { ... }` resolved to a struct type of the aliased
            // module (see the resolver); it is a struct pattern.
            Some(SurfacePattern::Record { fields, .. })
                if name.contains('.') && context.type_target(*name_span).is_some() =>
            {
                type_struct_pattern(name, *name_span, fields, *span, expected, context)
            }
            argument => type_constructor_pattern(*name_span, argument, *span, expected, context),
        },
        SurfacePattern::Tuple { elements, span } => {
            type_tuple_pattern(elements, *span, expected, context)
        }
        SurfacePattern::Array {
            elements,
            rest,
            span,
        } => type_collection_pattern(
            CollectionPatternKind::Array,
            elements,
            rest.as_deref(),
            *span,
            expected,
            context,
        ),
        SurfacePattern::List {
            elements,
            rest,
            span,
        } => type_collection_pattern(
            CollectionPatternKind::List,
            elements,
            rest.as_deref(),
            *span,
            expected,
            context,
        ),
        SurfacePattern::Record { fields, span } => {
            type_record_pattern(fields, *span, expected, context)
        }
        SurfacePattern::Struct {
            name,
            name_span,
            fields,
            span,
        } => type_struct_pattern(name, *name_span, fields, *span, expected, context),
        SurfacePattern::Error { span } => PatternAnalysis {
            typed: TypedPattern::Invalid { origin: *span },
            coverage: CoveragePattern::Invalid,
            locals: BTreeMap::new(),
            issues: Vec::new(),
            invalid: true,
        },
    }
}

#[derive(Clone, Copy)]
enum CollectionPatternKind {
    Array,
    List,
}

impl CollectionPatternKind {
    fn name(self) -> &'static str {
        match self {
            Self::Array => "Array",
            Self::List => "List",
        }
    }
}

fn type_collection_pattern(
    kind: CollectionPatternKind,
    elements: &[SurfacePattern],
    rest: Option<&SurfacePattern>,
    span: seseragi_syntax::ByteSpan,
    expected: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> PatternAnalysis {
    let expected_element = match &expected.key {
        SemanticTypeKey::NamedGeneric { name, arguments }
            if name == kind.name() && arguments.len() == 1 =>
        {
            arguments[0].clone()
        }
        _ => {
            return mismatch(
                span,
                format!(
                    "{} pattern requires a {} scrutinee",
                    kind.name(),
                    kind.name()
                ),
                &unknown_parts(TypedType::Named {
                    name: kind.name().to_owned(),
                    arguments: vec![TypedType::Hole],
                }),
                expected,
            );
        }
    };
    let mut children = elements
        .iter()
        .map(|pattern| type_pattern(pattern, &expected_element, context))
        .collect::<Vec<_>>();
    let rest_index = rest.map(|pattern| {
        children.push(type_pattern(pattern, expected, context));
        children.len() - 1
    });
    let mut locals = BTreeMap::new();
    let mut issues = Vec::new();
    let invalid = children.iter().any(|child| child.invalid);
    for child in &children {
        locals.extend(child.locals.clone());
        issues.extend(child.issues.clone());
    }
    let typed_elements = children[..elements.len()]
        .iter()
        .map(|child| child.typed.clone())
        .collect::<Vec<_>>();
    let typed_rest = rest_index.map(|index| Box::new(children[index].typed.clone()));
    let coverage_elements = children[..elements.len()]
        .iter()
        .map(|child| child.coverage.clone())
        .collect::<Vec<_>>();
    let has_rest = rest.is_some();
    let typed = match kind {
        CollectionPatternKind::Array => TypedPattern::Array {
            elements: typed_elements,
            rest: typed_rest,
            type_ref: expected.type_ref.clone(),
            origin: span,
        },
        CollectionPatternKind::List => TypedPattern::List {
            elements: typed_elements,
            rest: typed_rest,
            type_ref: expected.type_ref.clone(),
            origin: span,
        },
    };
    let coverage = match kind {
        CollectionPatternKind::Array => CoveragePattern::Array {
            elements: coverage_elements,
            has_rest,
        },
        CollectionPatternKind::List => CoveragePattern::List {
            elements: coverage_elements,
            has_rest,
        },
    };
    PatternAnalysis {
        typed,
        coverage,
        locals,
        issues,
        invalid,
    }
}

fn type_constructor_pattern(
    name_span: seseragi_syntax::ByteSpan,
    argument: Option<&SurfacePattern>,
    span: seseragi_syntax::ByteSpan,
    expected: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> PatternAnalysis {
    let Some(target) = context.target(name_span) else {
        return PatternAnalysis {
            typed: TypedPattern::Invalid { origin: span },
            coverage: CoveragePattern::Invalid,
            locals: BTreeMap::new(),
            issues: Vec::new(),
            invalid: true,
        };
    };
    let Some((owner, variant)) = context.semantic_types().constructor(target) else {
        return invalid(span, "constructor does not belong to a closed local ADT");
    };
    let foreign_constructor = || {
        let message = format!(
            "constructor {} does not belong to the matched type",
            variant.spelling
        );
        match context.semantic_types().constructed_type(owner) {
            Some(constructed) => mismatch(span, message, &constructed, expected),
            None => invalid(span, message),
        }
    };
    let Some((expected_owner, arguments)) = context.semantic_types().closed_adt(&expected.key)
    else {
        return foreign_constructor();
    };
    if expected_owner != owner {
        return foreign_constructor();
    }
    let only_variant = context
        .semantic_types()
        .adt(owner)
        .is_some_and(|adt| adt.variants.len() == 1);
    let canonical = variant.canonical.clone();
    let payload = variant.payload.as_ref().map(|payload| {
        context
            .semantic_types()
            .instantiate_payload(owner, arguments, payload)
    });
    match (payload, argument) {
        (None, None) => PatternAnalysis {
            typed: TypedPattern::Constructor {
                symbol: canonical,
                argument: None,
                type_ref: expected.type_ref.clone(),
                origin: span,
            },
            coverage: CoveragePattern::Constructor {
                constructor: target,
                argument: None,
                only_variant,
            },
            locals: BTreeMap::new(),
            issues: Vec::new(),
            invalid: false,
        },
        (Some(payload), Some(argument)) => {
            let nested = type_pattern(argument, &payload, context);
            PatternAnalysis {
                typed: TypedPattern::Constructor {
                    symbol: canonical,
                    argument: Some(Box::new(nested.typed)),
                    type_ref: expected.type_ref.clone(),
                    origin: span,
                },
                coverage: CoveragePattern::Constructor {
                    constructor: target,
                    argument: Some(Box::new(nested.coverage)),
                    only_variant,
                },
                locals: nested.locals,
                issues: nested.issues,
                invalid: nested.invalid,
            }
        }
        (None, Some(_)) => invalid(span, "nullary constructor pattern cannot have an argument"),
        (Some(_), None) => invalid(span, "payload constructor pattern requires an argument"),
    }
}

fn type_tuple_pattern(
    elements: &[SurfacePattern],
    span: seseragi_syntax::ByteSpan,
    expected: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> PatternAnalysis {
    let (TypedType::Tuple { elements: types }, SemanticTypeKey::Tuple(keys)) =
        (&expected.type_ref, &expected.key)
    else {
        return mismatch(
            span,
            "tuple pattern requires a tuple scrutinee",
            &unknown_tuple(elements.len()),
            expected,
        );
    };
    if elements.len() != types.len() || elements.len() != keys.len() {
        return mismatch(
            span,
            format!(
                "tuple pattern has {} elements, matched tuple has {}",
                elements.len(),
                types.len()
            ),
            &unknown_tuple(elements.len()),
            expected,
        );
    }
    let children = elements
        .iter()
        .zip(types)
        .zip(keys)
        .map(|((pattern, type_ref), key)| {
            type_pattern(
                pattern,
                &SemanticValueType {
                    type_ref: type_ref.clone(),
                    key: key.clone(),
                },
                context,
            )
        })
        .collect::<Vec<_>>();
    let mut locals = BTreeMap::new();
    let mut issues = Vec::new();
    let invalid = children.iter().any(|child| child.invalid);
    for child in &children {
        locals.extend(child.locals.clone());
        issues.extend(child.issues.clone());
    }
    PatternAnalysis {
        typed: TypedPattern::Tuple {
            elements: children.iter().map(|child| child.typed.clone()).collect(),
            type_ref: expected.type_ref.clone(),
            origin: span,
        },
        coverage: CoveragePattern::Tuple(
            children.into_iter().map(|child| child.coverage).collect(),
        ),
        locals,
        issues,
        invalid,
    }
}

pub(super) fn invalid(
    span: seseragi_syntax::ByteSpan,
    message: impl Into<String>,
) -> PatternAnalysis {
    PatternAnalysis {
        typed: TypedPattern::Invalid { origin: span },
        coverage: CoveragePattern::Invalid,
        locals: BTreeMap::new(),
        issues: vec![MatchIssue::PatternMismatch {
            pattern: span,
            message: message.into(),
            conflict: None,
        }],
        invalid: true,
    }
}

/// A pattern whose own type differs from the type of the value it is given.
pub(super) fn mismatch(
    span: seseragi_syntax::ByteSpan,
    message: impl Into<String>,
    pattern: &SemanticValueType,
    expected: &SemanticValueType,
) -> PatternAnalysis {
    PatternAnalysis {
        issues: vec![MatchIssue::PatternMismatch {
            pattern: span,
            message: message.into(),
            conflict: Some(PatternConflict::new(pattern, expected)),
        }],
        ..invalid(span, "")
    }
}

/// The type of a pattern that fixes only the outer shape of its value.
pub(super) fn unknown_parts(type_ref: TypedType) -> SemanticValueType {
    SemanticValueType {
        type_ref,
        key: SemanticTypeKey::Other,
    }
}

fn unknown_tuple(length: usize) -> SemanticValueType {
    unknown_parts(TypedType::Tuple {
        elements: vec![TypedType::Hole; length],
    })
}

fn suppressed_invalid(span: seseragi_syntax::ByteSpan) -> PatternAnalysis {
    PatternAnalysis {
        typed: TypedPattern::Invalid { origin: span },
        coverage: CoveragePattern::Invalid,
        locals: BTreeMap::new(),
        issues: Vec::new(),
        invalid: true,
    }
}

fn pattern_span(pattern: &SurfacePattern) -> seseragi_syntax::ByteSpan {
    match pattern {
        SurfacePattern::Integer { span, .. }
        | SurfacePattern::String { span, .. }
        | SurfacePattern::Char { span, .. }
        | SurfacePattern::Boolean { span, .. }
        | SurfacePattern::Unit { span }
        | SurfacePattern::Wildcard { span }
        | SurfacePattern::Name { span, .. }
        | SurfacePattern::Constructor { span, .. }
        | SurfacePattern::Tuple { span, .. }
        | SurfacePattern::Array { span, .. }
        | SurfacePattern::List { span, .. }
        | SurfacePattern::Record { span, .. }
        | SurfacePattern::Struct { span, .. }
        | SurfacePattern::Error { span } => *span,
    }
}
