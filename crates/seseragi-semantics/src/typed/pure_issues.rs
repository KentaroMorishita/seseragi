use super::explained::ExplainedTypes;
use super::semantic_types::SemanticValueType;
use crate::TypedType;
use seseragi_syntax::ByteSpan;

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

/// Where a local binding's annotation and its literal value are written.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LiteralConflict {
    pub(crate) annotation: ByteSpan,
    pub(crate) literal: ByteSpan,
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
        actual: TypedType,
    },
    LocalBindingTypeMismatch {
        conflict: Option<LiteralConflict>,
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
        missing: Vec<MissingPattern>,
        /// More patterns are missing than `missing` lists.
        more_missing: bool,
    },
    Unreachable {
        arm: ByteSpan,
    },
}
