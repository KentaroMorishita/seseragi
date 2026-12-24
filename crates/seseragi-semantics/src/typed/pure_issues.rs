use super::explained::ExplainedTypes;
use super::semantic_types::SemanticValueType;
use super::service_conflict::ServiceConflict;
use crate::TypedType;
use seseragi_syntax::{ByteSpan, SurfaceExpr, SurfaceRecordItem};

/// What required the expected type of an argument or operand.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ExpectedBy {
    /// The parameter of the called function.
    Callee(ByteSpan),
    /// The operator itself, as `&&` requires `Bool`.
    Operator(ByteSpan),
    /// The other operand, as `==` requires both to have one type.
    Operand(ByteSpan),
    /// The element of the other operand, as `Just 1 ?? value` requires `Int`.
    OperandElement(ByteSpan),
    /// A container of the other operand, as `1 : values` requires `List<Int>`.
    OperandContainer(ByteSpan),
}

impl PureCallIssue {
    /// An operand whose type does not fit. Expressions are typed recursively,
    /// so this stays out of their frames: inlined, its temporaries would cost
    /// stack at every level of a nested expression.
    #[inline(never)]
    pub(crate) fn operand(
        argument: ByteSpan,
        index: usize,
        expected_by: ExpectedBy,
        expected: &SemanticValueType,
        actual: &SemanticValueType,
    ) -> Self {
        Self::ArgumentType {
            argument,
            index,
            expected: expected.type_ref.clone(),
            expected_by,
            actual: actual.type_ref.clone(),
            explained: ExplainedTypes::new(expected, actual),
        }
    }

    #[inline(never)]
    pub(crate) fn lambda_body(
        body: ByteSpan,
        expected: &SemanticValueType,
        actual: &SemanticValueType,
    ) -> Self {
        Self::LambdaBodyTypeMismatch {
            body,
            expected: expected.type_ref.clone(),
            expected_by: None,
            actual: actual.type_ref.clone(),
            explained: ExplainedTypes::new(expected, actual),
        }
    }

    #[inline(never)]
    pub(crate) fn lambda_parameter(
        parameter: ByteSpan,
        annotation: ByteSpan,
        expected: &SemanticValueType,
        actual: &SemanticValueType,
    ) -> Self {
        Self::LambdaParameterTypeMismatch {
            parameter,
            annotation,
            expected: expected.type_ref.clone(),
            expected_by: None,
            actual: actual.type_ref.clone(),
            explained: ExplainedTypes::new(expected, actual),
        }
    }

    /// An operand of an operator that requires `Bool`.
    #[inline(never)]
    pub(crate) fn bool_operand(
        argument: ByteSpan,
        index: usize,
        operator: ByteSpan,
        actual: &SemanticValueType,
        resolution: &super::TypedResolution<'_>,
    ) -> Self {
        let expected = resolution.owned_primitive_value(TypedType::Named {
            name: "Bool".to_owned(),
            arguments: Vec::new(),
        });
        Self::operand(
            argument,
            index,
            ExpectedBy::Operator(operator),
            &expected,
            actual,
        )
    }
}

/// The annotation of a local binding and the value that does not fit it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BindingConflict {
    pub(crate) annotation: ByteSpan,
    pub(crate) value: ByteSpan,
    pub(crate) rule: &'static str,
    pub(crate) explained: ExplainedTypes,
}

/// What gave a lambda body or a pattern its expected type. The construct
/// around it knows this, so it is recorded after the mismatch is found.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum TypeSource {
    Annotation(ByteSpan),
    Parameter {
        callee: ByteSpan,
        index: usize,
    },
    Scrutinee(ByteSpan),
    Value(ByteSpan),
    /// The first element of a collection, which the others must match.
    FirstElement(ByteSpan),
    /// The declaration of a field of the struct that `structure` names.
    Field {
        structure: ByteSpan,
        name: String,
    },
}

impl TypeSource {
    pub(crate) fn rule(&self) -> (String, ByteSpan) {
        match self {
            Self::Annotation(span) => ("annotation".to_owned(), *span),
            Self::Parameter { callee, index } => (format!("parameter {}", index + 1), *callee),
            Self::Scrutinee(span) => ("scrutinee".to_owned(), *span),
            Self::Value(span) => ("value".to_owned(), *span),
            Self::FirstElement(span) => ("element 1".to_owned(), *span),
            Self::Field { structure, name } => (format!("field {name}"), *structure),
        }
    }
}

/// The rule name of a bound value.
pub(crate) fn binding_value_rule(value: &SurfaceExpr) -> &'static str {
    match value {
        SurfaceExpr::Grouped { value, .. } => binding_value_rule(value),
        SurfaceExpr::Integer { .. }
        | SurfaceExpr::Float { .. }
        | SurfaceExpr::Char { .. }
        | SurfaceExpr::String { .. }
        | SurfaceExpr::Boolean { .. }
        | SurfaceExpr::Unit { .. } => "literal",
        _ => "value",
    }
}

/// The type a pattern matches and the type of the value it is given.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PatternConflict {
    pub(crate) explained: ExplainedTypes,
    pub(crate) source: Option<TypeSource>,
    /// Whether the pattern is inside the one that `source` is matched with.
    pub(crate) nested: bool,
}

impl PatternConflict {
    pub(crate) fn new(pattern: &SemanticValueType, expected: &SemanticValueType) -> Box<Self> {
        Box::new(Self {
            explained: ExplainedTypes::new(expected, pattern),
            source: None,
            nested: false,
        })
    }
}

/// Records what gave `pattern` its type in the issues that it has.
pub(crate) fn record_pattern_source(
    issues: &mut [MatchIssue],
    pattern: ByteSpan,
    source: TypeSource,
) {
    for issue in issues {
        if let MatchIssue::PatternMismatch {
            pattern: mismatched,
            conflict: Some(conflict),
            ..
        } = issue
        {
            if conflict.source.is_none() {
                conflict.source = Some(source.clone());
                conflict.nested = *mismatched != pattern;
            }
        }
    }
}

/// What required the expected type of a lambda body or a [`SavedConflict`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ConflictSource {
    Rule(String, ByteSpan),
    /// The part that `path` names of the type that `source` gives, such as
    /// ` element` or ` item 1`; all of it when `path` is empty.
    Part {
        source: TypeSource,
        path: String,
    },
}

impl ConflictSource {
    /// The index of the parameter of `callee` that gave the type.
    pub(crate) fn parameter_of(&mut self, callee: ByteSpan) -> Option<&mut usize> {
        match self {
            Self::Part {
                source: TypeSource::Parameter { callee: by, index },
                ..
            } if *by == callee => Some(index),
            _ => None,
        }
    }

    pub(crate) fn rule(&self) -> (String, ByteSpan) {
        match self {
            Self::Rule(rule, span) => (rule.clone(), *span),
            Self::Part { source, path } => {
                let (rule, span) = source.rule();
                (rule + path, span)
            }
        }
    }
}

/// The two sides of a mismatch, each with the rule that required its type.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SavedConflict {
    /// Absent until the construct around the expression records it.
    pub(crate) expected: Option<ConflictSource>,
    pub(crate) actual: (&'static str, ByteSpan),
    pub(crate) explained: ExplainedTypes,
}

impl SavedConflict {
    #[inline(never)]
    pub(crate) fn new(
        (rule, span): (impl Into<String>, ByteSpan),
        actual: (&'static str, ByteSpan),
        expected_type: &SemanticValueType,
        actual_type: &SemanticValueType,
    ) -> Box<Self> {
        Box::new(Self {
            expected: Some(ConflictSource::Rule(rule.into(), span)),
            actual,
            explained: ExplainedTypes::new(expected_type, actual_type),
        })
    }

    /// An element whose type the construct around the collection requires.
    #[inline(never)]
    pub(crate) fn element(
        element: ByteSpan,
        expected_type: &SemanticValueType,
        actual_type: &SemanticValueType,
    ) -> Box<Self> {
        Box::new(Self {
            expected: None,
            actual: ("element", element),
            explained: ExplainedTypes::new(expected_type, actual_type),
        })
    }

    /// A condition or guard, whose position requires `Bool`.
    #[inline(never)]
    pub(crate) fn bool_position(
        rule: &'static str,
        position: ByteSpan,
        condition: ByteSpan,
        actual: &TypedType,
        resolution: &super::TypedResolution<'_>,
    ) -> Box<Self> {
        Self::primitive(
            "Bool",
            (rule, position),
            ("condition", condition),
            actual,
            resolution,
        )
    }

    /// A value where only the type that `primitive` names is allowed.
    #[inline(never)]
    pub(crate) fn primitive(
        primitive: &str,
        position: (&'static str, ByteSpan),
        value: (&'static str, ByteSpan),
        actual: &TypedType,
        resolution: &super::TypedResolution<'_>,
    ) -> Box<Self> {
        let expected = resolution.owned_primitive_value(TypedType::Named {
            name: primitive.to_owned(),
            arguments: Vec::new(),
        });
        let actual = resolution.semantic_value_from_typed_type(actual);
        Self::new(position, value, &expected, &actual)
    }
}

/// Records what gave `value` its expected type, for a mismatch in the body of
/// a lambda or in an element of a collection that `value` evaluates to.
#[inline(never)]
pub(crate) fn record_expected_source(
    analysis: &mut super::surface_expr::SurfaceExpressionAnalysis,
    value: &SurfaceExpr,
    source: TypeSource,
) {
    let lambda = match &mut analysis.pure_call_issue {
        Some(PureCallIssue::LambdaBodyTypeMismatch {
            body, expected_by, ..
        }) => Some((*body, expected_by, false)),
        Some(PureCallIssue::LambdaParameterTypeMismatch {
            parameter,
            expected_by,
            ..
        }) => Some((*parameter, expected_by, true)),
        _ => None,
    };
    if let Some((span, expected_by @ None, in_parameter)) = lambda {
        let mismatched = |result: &SurfaceExpr| match result {
            SurfaceExpr::Lambda { parameter, .. } if in_parameter => parameter.name_span == span,
            SurfaceExpr::Lambda { body, .. } => body.span() == span,
            _ => false,
        };
        let by = if any_result(value, &mismatched) {
            Some(ConflictSource::Part {
                source: source.clone(),
                path: String::new(),
            })
        } else {
            part_source(value, &source, &|part| any_result(part, &mismatched))
        };
        *expected_by = by.map(Box::new);
    }
    if let Some(ArrayIssue::ElementTypeMismatch {
        element,
        conflict: Some(conflict),
        ..
    }) = &mut analysis.array_issue
    {
        if conflict.expected.is_none() {
            conflict.expected = part_source(value, &source, &|found| found.span() == *element);
        }
    }
}

/// What gave the part of `value` that `matches` its expected type, when
/// `source` gives that of `value`.
fn part_source(
    value: &SurfaceExpr,
    source: &TypeSource,
    matches: &impl Fn(&SurfaceExpr) -> bool,
) -> Option<ConflictSource> {
    let (path, first) = containing_parts(value, matches)?;
    if !matches!(source, TypeSource::Value(_)) {
        return Some(ConflictSource::Part {
            source: source.clone(),
            path,
        });
    }
    // Nothing around the value gives its type, so the elements themselves do.
    // The first one fits, or it would be the one that matches.
    first
        .filter(|first| !matches(first))
        .map(|first| ConflictSource::Rule("element 1".to_owned(), first.span()))
}

/// The way from the result of `value` to its part that `matches`, and the first
/// element when the part is an element of a collection.
fn containing_parts<'a>(
    value: &'a SurfaceExpr,
    matches: &impl Fn(&SurfaceExpr) -> bool,
) -> Option<(String, Option<&'a SurfaceExpr>)> {
    let containing = std::cell::Cell::new(None);
    any_result(value, &|result| {
        let part = |step: String, part: &'a SurfaceExpr, first| {
            if matches(part) {
                return Some((step, first));
            }
            containing_parts(part, matches).map(|(path, first)| (step + &path, first))
        };
        let found = match result {
            SurfaceExpr::Array { elements, .. } | SurfaceExpr::List { elements, .. } => elements
                .iter()
                .find_map(|element| part(" element".to_owned(), element, elements.first())),
            SurfaceExpr::ArrayComprehension { element, .. }
            | SurfaceExpr::ListComprehension { element, .. } => {
                part(" element".to_owned(), element, Some(&**element))
            }
            SurfaceExpr::Tuple { elements, .. } => elements
                .iter()
                .enumerate()
                .find_map(|(index, item)| part(format!(" item {}", index + 1), item, None)),
            SurfaceExpr::Record { items, .. } => items.iter().find_map(|item| match item {
                SurfaceRecordItem::Field { name, value, .. } => {
                    part(format!(" field {name}"), value, None)
                }
                SurfaceRecordItem::Spread { .. } => None,
            }),
            _ => None,
        };
        let matched = found.is_some();
        containing.set(found);
        matched
    });
    containing.into_inner()
}

/// Whether `matches` holds for an expression that gives the result of `value`,
/// or of a function that `value` evaluates to.
fn any_result<'a>(value: &'a SurfaceExpr, matches: &impl Fn(&'a SurfaceExpr) -> bool) -> bool {
    matches(value)
        || match value {
            SurfaceExpr::Lambda { body, .. } => any_result(body, matches),
            SurfaceExpr::Grouped { value, .. } => any_result(value, matches),
            SurfaceExpr::Block { result, .. } => any_result(result, matches),
            SurfaceExpr::If {
                then_branch,
                else_branch,
                ..
            } => any_result(then_branch, matches) || any_result(else_branch, matches),
            SurfaceExpr::Match { arms, .. } => {
                arms.iter().any(|arm| any_result(&arm.body, matches))
            }
            _ => false,
        }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum PureCallIssue {
    PolymorphicRecursion {
        callee: ByteSpan,
    },
    LocalEffect {
        issue: Box<super::effect_analysis::EffectFunctionIssue>,
        function: ByteSpan,
    },
    InvalidExpression {
        expression: ByteSpan,
    },
    Arity {
        callee: ByteSpan,
        expected: usize,
        actual: usize,
    },
    TypeArgumentArity {
        callee: ByteSpan,
        expected: usize,
        actual: usize,
    },
    ArgumentType {
        argument: ByteSpan,
        index: usize,
        expected: TypedType,
        expected_by: ExpectedBy,
        actual: TypedType,
        explained: ExplainedTypes,
    },
    UnaryOperandType {
        operator_span: ByteSpan,
        operand: ByteSpan,
        operator: String,
        expected: Vec<TypedType>,
        actual: TypedType,
    },
    MissingInstance {
        callee: ByteSpan,
        constraint: crate::TypedConstraint,
        /// The constraints that a `where` in scope already meets.
        scoped: Vec<crate::typed::ScopedCallEvidence>,
        /// Whether `constraint` still has a type parameter of the callee that
        /// no argument fixed. Its name can match a parameter in scope.
        unfixed_arguments: bool,
    },
    TraitMethodAmbiguous {
        callee: ByteSpan,
    },
    TraitMethodNoMatch {
        callee: ByteSpan,
    },
    LambdaParameterTypeUnresolved {
        parameter: ByteSpan,
        /// Whether the context expected a type, which may come from a value
        /// that has an error itself.
        expected: bool,
    },
    ForeignGenericCodecRequired {
        callee: ByteSpan,
    },
    CallableTypeUnresolved {
        callee: ByteSpan,
    },
    AmbiguousTypeArguments {
        call: ByteSpan,
    },
    LambdaParameterTypeMismatch {
        parameter: ByteSpan,
        annotation: ByteSpan,
        expected: TypedType,
        expected_by: Option<Box<ConflictSource>>,
        actual: TypedType,
        explained: ExplainedTypes,
    },
    LambdaBodyTypeMismatch {
        body: ByteSpan,
        expected: TypedType,
        expected_by: Option<Box<ConflictSource>>,
        actual: TypedType,
        explained: ExplainedTypes,
    },
    LocalBindingTypeMismatch {
        conflict: Option<Box<BindingConflict>>,
        binding: ByteSpan,
        expected: TypedType,
        actual: TypedType,
    },
    RefutableBindingPattern {
        pattern: ByteSpan,
        surface: &'static str,
    },
    LocalFunctionBodyTypeMismatch {
        annotation: ByteSpan,
        explained: ExplainedTypes,
        body: ByteSpan,
        expected: TypedType,
        actual: TypedType,
    },
    EffectfulForBodyNotEffect {
        body: ByteSpan,
        actual: TypedType,
    },
    EffectfulForBodyNotUnit {
        body: ByteSpan,
        actual: TypedType,
    },
    EffectfulForRefutablePattern {
        pattern: ByteSpan,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum MonadDoIssue {
    ResultTypeNotMonadic {
        expression: ByteSpan,
        actual: TypedType,
    },
    ConstructorMismatch {
        expression: ByteSpan,
        expected: TypedType,
        actual: TypedType,
    },
    RefutableBindPattern {
        pattern: ByteSpan,
    },
    MissingFinalExpression {
        do_block: ByteSpan,
    },
    /// Boxed, since every analysis of an expression holds an issue: a larger
    /// one costs stack at every level of a nested expression.
    ServiceTypeConflict(Box<ServiceConflict>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ArrayIssue {
    InvalidIndexReceiver {
        receiver: ByteSpan,
        actual: TypedType,
    },
    InvalidIndexType {
        index: ByteSpan,
        actual: TypedType,
        conflict: Box<SavedConflict>,
    },
    EmptyWithoutExpectedType {
        collection: &'static str,
        literal: ByteSpan,
    },
    ElementTypeMismatch {
        collection: &'static str,
        element: ByteSpan,
        index: usize,
        expected: TypedType,
        actual: TypedType,
        conflict: Option<Box<SavedConflict>>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum RecordIssue {
    ConstructionOnNonStruct {
        structure: ByteSpan,
        name: String,
        /// How to build a value of the type.
        hint: String,
    },
    DuplicateField {
        field: ByteSpan,
        name: String,
    },
    MissingField {
        field: ByteSpan,
        name: String,
        suggestion: Option<String>,
    },
    AccessOnNonRecord {
        receiver: ByteSpan,
        actual: TypedType,
    },
    SpreadOnNonRecord {
        spread: ByteSpan,
        actual: TypedType,
    },
    /// A spread that may or may not replace a field with one of another type.
    SpreadOptionalField {
        spread: ByteSpan,
        name: String,
        earlier: TypedType,
        actual: TypedType,
    },
    UnknownStructField {
        field: ByteSpan,
        name: String,
        structure: String,
        suggestion: Option<String>,
    },
    UnknownTypeMethod {
        method: ByteSpan,
        name: String,
        owner: String,
    },
    MissingStructField {
        structure: ByteSpan,
        name: String,
    },
    StructRepresentationPrivate {
        structure: ByteSpan,
        name: String,
    },
    StructTypeArgumentArity {
        structure: ByteSpan,
        name: String,
        expected: usize,
        actual: usize,
    },
    StructTypeArgumentsUnresolved {
        structure: ByteSpan,
        name: String,
    },
    StructFieldType {
        field: ByteSpan,
        name: String,
        expected: TypedType,
        actual: TypedType,
        conflict: Option<Box<SavedConflict>>,
    },
    StructSpreadType {
        spread: ByteSpan,
        expected: TypedType,
        actual: TypedType,
        conflict: Option<Box<SavedConflict>>,
    },
    StructSpreadPosition {
        spread: ByteSpan,
    },
    MultipleStructSpreads {
        spread: ByteSpan,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RangeIssue {
    pub(crate) position: &'static str,
    pub(crate) actual: TypedType,
    /// Its actual side is the endpoint. The analysis of every expression has
    /// room for this issue, so the types stay in the box.
    pub(crate) conflict: Box<SavedConflict>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ConditionalIssue {
    ConditionNotBool {
        condition: ByteSpan,
        actual: TypedType,
        conflict: Option<Box<SavedConflict>>,
    },
    BranchTypeMismatch {
        then_branch: ByteSpan,
        else_branch: ByteSpan,
        then_type: TypedType,
        else_type: TypedType,
        conflict: Option<Box<SavedConflict>>,
    },
}

/// A pattern that a match lacks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct MissingPattern {
    pub(crate) text: String,
    /// What the placeholder of a new arm says it handles.
    pub(crate) subject: String,
    /// Whether `text` can be written in this module as it is.
    pub(crate) in_scope: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum MatchIssue {
    CoverageLimit {
        expression: ByteSpan,
    },
    PatternMismatch {
        pattern: ByteSpan,
        message: String,
        /// Absent when the pattern is wrong whatever the value's type is.
        conflict: Option<Box<PatternConflict>>,
    },
    GuardNotBool {
        guard: ByteSpan,
        actual: TypedType,
        conflict: Option<Box<SavedConflict>>,
    },
    BranchTypeMismatch {
        expected_branch: ByteSpan,
        actual_branch: ByteSpan,
        expected: TypedType,
        actual: TypedType,
        conflict: Option<Box<SavedConflict>>,
    },
    NonExhaustive {
        expression: ByteSpan,
        missing: Vec<MissingPattern>,
        /// More patterns are missing than `missing` lists.
        more_missing: bool,
    },
    Unreachable {
        arm: ByteSpan,
    },
}
