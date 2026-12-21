use crate::TypedType;
use seseragi_syntax::ByteSpan;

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
        actual: TypedType,
    },
    UnaryOperandType {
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
        conflict: Option<seseragi_syntax::LocalLiteralConflict>,
        binding: ByteSpan,
        expected: TypedType,
        actual: TypedType,
    },
    RefutableBindingPattern {
        pattern: ByteSpan,
        surface: &'static str,
    },
    LocalFunctionBodyTypeMismatch {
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
