use super::explained::ExplainedTypes;
use super::semantic_types::SemanticValueType;
use crate::TypedType;
use seseragi_syntax::{ByteSpan, SurfaceExpr};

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
    pub(crate) literal: bool,
    pub(crate) explained: ExplainedTypes,
}

/// What gave a lambda body or a pattern its expected type. The construct
/// around it knows this, so it is recorded after the mismatch is found.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TypeSource {
    Annotation(ByteSpan),
    Parameter { callee: ByteSpan, index: usize },
    Scrutinee(ByteSpan),
    Value(ByteSpan),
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
                conflict.source = Some(source);
                conflict.nested = *mismatched != pattern;
            }
        }
    }
}

/// Records what gave a lambda its type when `issue` is about the body of a
/// lambda that `value` evaluates to.
#[inline(never)]
pub(crate) fn record_lambda_source(
    issue: &mut Option<PureCallIssue>,
    value: &SurfaceExpr,
    source: TypeSource,
) {
    if let Some(PureCallIssue::LambdaBodyTypeMismatch {
        body,
        expected_by: expected_by @ None,
        ..
    }) = issue
    {
        if evaluates_to_lambda_with(value, *body) {
            *expected_by = Some(source);
        }
    }
}

fn evaluates_to_lambda_with(value: &SurfaceExpr, lambda_body: ByteSpan) -> bool {
    match value {
        SurfaceExpr::Lambda { body, .. } => {
            body.span() == lambda_body || evaluates_to_lambda_with(body, lambda_body)
        }
        SurfaceExpr::Grouped { value, .. } => evaluates_to_lambda_with(value, lambda_body),
        SurfaceExpr::Block { result, .. } => evaluates_to_lambda_with(result, lambda_body),
        SurfaceExpr::If {
            then_branch,
            else_branch,
            ..
        } => {
            evaluates_to_lambda_with(then_branch, lambda_body)
                || evaluates_to_lambda_with(else_branch, lambda_body)
        }
        SurfaceExpr::Match { arms, .. } => arms
            .iter()
            .any(|arm| evaluates_to_lambda_with(&arm.body, lambda_body)),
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
        expected: TypedType,
        actual: TypedType,
    },
    LambdaBodyTypeMismatch {
        body: ByteSpan,
        expected: TypedType,
        expected_by: Option<TypeSource>,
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
    },
    StructSpreadType {
        spread: ByteSpan,
        expected: TypedType,
        actual: TypedType,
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
    pub(crate) endpoint: ByteSpan,
    pub(crate) position: &'static str,
    pub(crate) actual: TypedType,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ConditionalIssue {
    ConditionNotBool {
        condition: ByteSpan,
        actual: TypedType,
    },
    BranchTypeMismatch {
        then_branch: ByteSpan,
        else_branch: ByteSpan,
        then_type: TypedType,
        else_type: TypedType,
    },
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
    },
    BranchTypeMismatch {
        expected_branch: ByteSpan,
        actual_branch: ByteSpan,
        expected: TypedType,
        actual: TypedType,
    },
    NonExhaustive {
        expression: ByteSpan,
        missing: Vec<String>,
    },
    Unreachable {
        arm: ByteSpan,
    },
}
