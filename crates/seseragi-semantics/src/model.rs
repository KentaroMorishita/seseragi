use serde::{Deserialize, Serialize};
use seseragi_syntax::{
    ByteSpan, ForeignCallKind, ForeignCallMode, InterfaceDependency, InterfaceExport,
    InterfaceInstance, InterfaceOperator, Visibility,
};

mod resolved;
mod typed_interface;

pub use resolved::*;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedModule {
    pub schema: u32,
    pub stage: String,
    pub source: String,
    pub module: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub foreign_modules: Vec<TypedForeignModule>,
    /// External nominal types referenced by this module and needed by later
    /// target-specific import selection. This is a module import set, not an
    /// occurrence-level replacement for resolved type symbols.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_type_bindings: Vec<ExternalTypeBinding>,
    /// The types that only a field or a method of an imported type mentions.
    /// This module can read such a value without a name for its type, so they
    /// are kept apart from the names above, which a spelling can refer to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub member_type_bindings: Vec<ExternalTypeBinding>,
    /// The methods of the types that this module receives from its imports
    /// without importing the module that declares them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub member_methods: Vec<TypedModuleImport>,
    /// Source-module dependency edges whose identities were fixed by project
    /// linking. Edges remain present even when they contain no runtime value
    /// binding, while individual imports retain canonical symbol identity.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub module_dependencies: Vec<TypedModuleDependency>,
    /// Trait instances selected by semantic analysis. Later stages consume
    /// this evidence instead of rediscovering instances from ADT shape.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instances: Vec<TypedInstance>,
    /// Checked declarations are the signature authority for an abstract
    /// primary dictionary. A call-site contract alone cannot prove membership.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trait_methods: Vec<TypedTraitMethodDeclaration>,
    /// The direct parents of each source trait that declares any. A child
    /// dictionary carries its parents' members, so a later stage can accept
    /// a parent constraint from a child dictionary only along these edges.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trait_supertraits: Vec<TypedTraitSupertraits>,
    pub declarations: Vec<TypedDecl>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedTraitSupertraits {
    pub trait_identity: String,
    pub trait_parameters: Vec<seseragi_syntax::TypeParameter>,
    /// Each parent's arguments are written over `trait_parameters`.
    pub supertraits: Vec<TypedConstraint>,
    pub supertrait_identities: Vec<String>,
    pub origin: ByteSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedTraitMethodDeclaration {
    pub trait_identity: String,
    pub method: String,
    pub trait_parameters: Vec<seseragi_syntax::TypeParameter>,
    pub signature: TypedCallSignature,
    pub constraints: Vec<TypedConstraint>,
    pub constraint_identities: Vec<Option<String>>,
    pub origin: ByteSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedForeignModule {
    pub visibility: Visibility,
    pub language: String,
    pub specifier: String,
    pub pure_load: bool,
    pub members: Vec<TypedForeignMember>,
    pub origin: ByteSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypedForeignMember {
    Function {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_parameters: Vec<seseragi_syntax::TypeParameter>,
        mode: ForeignCallMode,
        call_kind: ForeignCallKind,
        symbol: String,
        name: String,
        host_name: String,
        parameters: Vec<TypedParameter>,
        #[serde(default, skip_serializing_if = "is_false")]
        rest_parameter: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        callback_lifetimes: Vec<seseragi_syntax::ForeignCallbackLifetime>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        release: Option<seseragi_syntax::ForeignRelease>,
        return_type: TypedType,
        origin: ByteSpan,
    },
    Value {
        symbol: String,
        name: String,
        host_name: String,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    OpaqueType {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_parameters: Vec<seseragi_syntax::TypeParameter>,
        symbol: String,
        name: String,
        origin: ByteSpan,
    },
    Namespace {
        symbol: String,
        name: String,
        host_name: String,
        members: Vec<TypedForeignMember>,
        origin: ByteSpan,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalTypeBinding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arity: Option<u32>,
    pub spelling: String,
    pub canonical: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<ExternalTypeProvider>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalTypeProvider {
    pub module: String,
    pub export: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalTraitBinding {
    pub spelling: String,
    pub canonical: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedModuleDependency {
    pub specifier: String,
    pub module: String,
    pub origin: ByteSpan,
    pub imports: Vec<TypedModuleImport>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedModuleImport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reexported_as: Option<String>,
    pub namespace: String,
    pub imported: String,
    pub local: String,
    pub canonical: String,
    /// Proven by the linked original generic foreign declaration; ordinary
    /// imports do not carry this target annotation evidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foreign_scalar_result: Option<ForeignScalarResultCodec>,
    pub origin: ByteSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForeignScalarResultCodec {
    pub parameter_count: usize,
    pub type_parameter_index: usize,
    pub type_parameter_count: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedModulePatternBinding {
    pub symbol: String,
    pub name: String,
    #[serde(rename = "type")]
    pub type_ref: TypedType,
    pub origin: ByteSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedModuleInterface {
    pub schema: u32,
    pub stage: String,
    pub module: String,
    pub source: String,
    pub dependencies: Vec<InterfaceDependency>,
    pub exports: Vec<InterfaceExport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub namespace_deprecations: Vec<seseragi_syntax::InterfaceNamespaceDeprecation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operator_deprecations: Vec<seseragi_syntax::InterfaceOperatorDeprecation>,
    pub operators: Vec<InterfaceOperator>,
    pub instances: Vec<std::sync::Arc<InterfaceInstance>>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypedDecl {
    Alias {
        symbol: String,
        name: String,
        visibility: Visibility,
        type_parameters: Vec<seseragi_syntax::TypeParameter>,
        target: TypedType,
        origin: ByteSpan,
    },
    Adt {
        symbol: String,
        name: String,
        visibility: Visibility,
        opaque: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        newtype: bool,
        type_parameters: Vec<seseragi_syntax::TypeParameter>,
        variants: Vec<TypedAdtVariant>,
        origin: ByteSpan,
    },
    Struct {
        symbol: String,
        name: String,
        visibility: Visibility,
        opaque: bool,
        type_parameters: Vec<seseragi_syntax::TypeParameter>,
        fields: Vec<TypedStructField>,
        origin: ByteSpan,
    },
    Let {
        bindings: Vec<TypedModulePatternBinding>,
        pattern: TypedPattern,
        visibility: Visibility,
        origin: ByteSpan,
        scheme: TypedScheme,
        value: TypedExpr,
    },
    Fn {
        symbol: String,
        visibility: Visibility,
        origin: ByteSpan,
        scheme: TypedScheme,
        parameters: Vec<TypedParameter>,
        body: TypedExpr,
    },
    EffectFn {
        symbol: String,
        visibility: Visibility,
        origin: ByteSpan,
        #[serde(default, skip_serializing_if = "is_false")]
        inferred_contract: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_parameters: Vec<seseragi_syntax::TypeParameter>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        constraints: Vec<TypedConstraint>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        constraint_identities: Vec<Option<String>>,
        parameters: Vec<TypedParameter>,
        effect: TypedEffect,
        body: TypedExpr,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedStructField {
    pub name: String,
    #[serde(rename = "type")]
    pub type_ref: TypedType,
    pub origin: ByteSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedAdtVariant {
    pub symbol: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<TypedType>,
    pub scheme: TypedScheme,
    pub origin: ByteSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedScheme {
    pub type_parameters: Vec<seseragi_syntax::TypeParameter>,
    pub constraints: Vec<TypedConstraint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraint_identities: Vec<Option<String>>,
    #[serde(rename = "type")]
    pub type_ref: TypedType,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedConstraint {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arguments: Vec<TypedType>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedCallEvidence {
    pub constraint: TypedConstraint,
    /// Canonical trait selected while resolution and dictionary scope are
    /// available. A target must not reconstruct it from the constraint label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trait_identity: Option<String>,
    pub evidence: TypedInstanceEvidence,
}

/// Declared callable scheme retained when target inference loses a checked
/// instantiation, including ordinary phantom type parameters. The call's own type remains the
/// instantiated, checked result; this scheme does not select new evidence.
/// A checked dictionary-only alias has no source parameters and retains its
/// complete instantiated method value in `result`, including returned arrows.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedCallSignature {
    pub type_parameters: Vec<seseragi_syntax::TypeParameter>,
    pub parameters: Vec<TypedType>,
    pub result: TypedType,
    /// Checked value types of supplied arguments, including whole cold Effects.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub argument_types: Vec<TypedType>,
    /// Checked actual type arguments, in this declaration's binder order.
    /// Empty when no complete source instantiation has been proved.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instantiated_type_arguments: Vec<TypedType>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedTraitDispatch {
    pub trait_identity: String,
    pub method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method_contract: Option<TypedTraitMethodContract>,
    /// The method's source parameters with the instantiation the checker
    /// proved, when the method has type parameters of its own. Empty when it
    /// has none, or when the instantiation is incomplete.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checked_parameters: Vec<TypedType>,
}

/// Instantiated source parameters and evidence for a method with its own
/// constraints. The primary trait comes first; instance factory constraints
/// remain inside that primary evidence rather than becoming method arguments.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedTraitMethodContract {
    pub parameters: Vec<TypedType>,
    pub constraints: Vec<TypedConstraint>,
    pub constraint_identities: Vec<Option<String>>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedInstance {
    pub identity: String,
    pub trait_identity: String,
    #[serde(rename = "trait")]
    pub trait_name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub type_parameters: Vec<seseragi_syntax::TypeParameter>,
    /// Ordered arguments of the trait application in the instance head.
    /// Keeping all arguments prevents multi-parameter traits from collapsing
    /// into the first nominal type used by current runtime dictionaries.
    pub arguments: Vec<TypedType>,
    /// Ordered canonical identities of `arguments`. These are retained for
    /// module interface transport and imported instance selection; consumers
    /// never recover them by parsing `identity`.
    pub argument_identities: Vec<String>,
    /// Canonical primary nominal type used by specialized runtime consumers.
    /// General multi-parameter instances are identified by `identity` and
    /// `arguments` and do not have to invent a single primary type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_identity: Option<String>,
    pub constraints: Vec<TypedConstraint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraint_identities: Vec<Option<String>>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub supertrait_count: usize,
    pub origin: ByteSpan,
    pub implementation: TypedInstanceImplementation,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypedInstanceImplementation {
    DerivedShow {
        adt_symbol: String,
        payload_evidence: Vec<TypedShowPayloadEvidence>,
    },
    DerivedJson {
        adt_symbol: String,
        payload_evidence: Vec<TypedShowPayloadEvidence>,
        transparent_newtype: bool,
    },
    DerivedStructural {
        adt_symbol: String,
        payload_evidence: Vec<TypedShowPayloadEvidence>,
        transparent_newtype: bool,
    },
    UserDefined {
        methods: Vec<TypedInstanceMethod>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedInstanceMethod {
    pub name: String,
    pub scheme: TypedScheme,
    pub parameters: Vec<TypedParameter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_type: Option<TypedType>,
    pub body: TypedExpr,
    pub origin: ByteSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedShowPayloadEvidence {
    pub variant_symbol: String,
    pub type_identity: String,
    pub evidence: TypedInstanceEvidence,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypedInstanceEvidence {
    Local {
        identity: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_arguments: Vec<TypedType>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        evidence_arguments: Vec<TypedCallEvidence>,
    },
    Imported {
        identity: String,
        provider_module: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_arguments: Vec<TypedType>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        evidence_arguments: Vec<TypedCallEvidence>,
    },
    Standard {
        identity: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_arguments: Vec<TypedType>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        evidence_arguments: Vec<TypedCallEvidence>,
    },
    Parameter {
        index: usize,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypedType {
    /// A checked transparent constructor that cannot be represented by a
    /// nominal prefix/section. Binders are scoped indices, never source names.
    /// This is a compile-time type function, not a source function or value.
    TypeFunction {
        parameter_kinds: Vec<u32>,
        body: Box<TypedType>,
    },
    TypeFunctionParameter {
        depth: u32,
        index: u32,
    },
    Named {
        name: String,
        arguments: Vec<TypedType>,
    },
    ExternalNamed {
        name: String,
        canonical: String,
        arguments: Vec<TypedType>,
    },
    Hole,
    Record {
        closed: bool,
        fields: Vec<TypedRecordField>,
    },
    Tuple {
        elements: Vec<TypedType>,
    },
    Function {
        parameter: Box<TypedType>,
        result: Box<TypedType>,
    },
    RequirementMerge {
        operands: Vec<TypedType>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedRecordField {
    pub name: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub optional: bool,
    #[serde(rename = "type")]
    pub type_ref: TypedType,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypedRecordValueItem {
    Field {
        name: String,
        value: TypedExpr,
        origin: ByteSpan,
    },
    Spread {
        value: TypedExpr,
        origin: ByteSpan,
    },
}

impl TypedRecordValueItem {
    pub fn value(&self) -> &TypedExpr {
        match self {
            Self::Field { value, .. } | Self::Spread { value, .. } => value,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypedParameter {
    ImplicitUnit {
        #[serde(rename = "type")]
        type_ref: TypedType,
    },
    Named {
        name: String,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedEffect {
    pub environment: TypedType,
    pub failure: TypedType,
    pub success: TypedType,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypedExpr {
    Unit {
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Integer {
        value: String,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Float {
        value: String,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Char {
        value: String,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    String {
        value: String,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Template {
        parts: Vec<TypedTemplatePart>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Boolean {
        value: bool,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Variable {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        callable_signature: Option<TypedCallSignature>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        evidence: Vec<TypedCallEvidence>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    FieldAccess {
        receiver: Box<TypedExpr>,
        field: String,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    OptionalFieldAccess {
        receiver: Box<TypedExpr>,
        field: String,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Call {
        callee: String,
        arguments: Vec<TypedExpr>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        callee_signature: Option<TypedCallSignature>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        evidence: Vec<TypedCallEvidence>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        deferred_evidence_parameters: Vec<TypedType>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        deferred_evidence_type_constructor_parameters: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        evidence_argument_index: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trait_dispatch: Option<TypedTraitDispatch>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Lambda {
        parameter: TypedParameter,
        body: Box<TypedExpr>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Tuple {
        elements: Vec<TypedExpr>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Array {
        elements: Vec<TypedExpr>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    List {
        elements: Vec<TypedExpr>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Record {
        items: Vec<TypedRecordValueItem>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    ArrayComprehension {
        element: Box<TypedExpr>,
        clauses: Vec<TypedComprehensionClause>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    ListComprehension {
        element: Box<TypedExpr>,
        clauses: Vec<TypedComprehensionClause>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Binary {
        operator: String,
        left: Box<TypedExpr>,
        right: Box<TypedExpr>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        evidence: Vec<TypedCallEvidence>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Unary {
        operator: String,
        operand: Box<TypedExpr>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    If {
        condition: Box<TypedExpr>,
        then_branch: Box<TypedExpr>,
        else_branch: Box<TypedExpr>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Match {
        scrutinee: Box<TypedExpr>,
        arms: Vec<TypedMatchArm>,
        #[serde(default, skip_serializing_if = "is_false")]
        exhaustive: bool,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    EffectCall {
        operation: String,
        effect: TypedEffect,
        arguments: Vec<TypedExpr>,
        origin: ByteSpan,
    },
    EffectInvoke {
        callee: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        callee_signature: Option<TypedCallSignature>,
        effect: TypedEffect,
        arguments: Vec<TypedExpr>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        evidence: Vec<TypedCallEvidence>,
        origin: ByteSpan,
    },
    Block {
        statements: Vec<TypedBlockStatement>,
        result: Box<TypedExpr>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    DoBlock {
        statements: Vec<TypedDoStatement>,
        result: Box<TypedExpr>,
        origin: ByteSpan,
    },
    MonadDo {
        statements: Vec<TypedMonadDoStatement>,
        result: Box<TypedExpr>,
        evidence: TypedCallEvidence,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
}

impl TypedExpr {
    /// The type that the expression carries. An Effect keeps its three parts
    /// in their own places instead.
    pub(crate) fn value_type_mut(&mut self) -> Option<&mut TypedType> {
        match self {
            Self::Unit { type_ref, .. }
            | Self::Integer { type_ref, .. }
            | Self::Float { type_ref, .. }
            | Self::Char { type_ref, .. }
            | Self::String { type_ref, .. }
            | Self::Template { type_ref, .. }
            | Self::Boolean { type_ref, .. }
            | Self::Variable { type_ref, .. }
            | Self::FieldAccess { type_ref, .. }
            | Self::OptionalFieldAccess { type_ref, .. }
            | Self::Call { type_ref, .. }
            | Self::Lambda { type_ref, .. }
            | Self::Tuple { type_ref, .. }
            | Self::Array { type_ref, .. }
            | Self::List { type_ref, .. }
            | Self::Record { type_ref, .. }
            | Self::ArrayComprehension { type_ref, .. }
            | Self::ListComprehension { type_ref, .. }
            | Self::Binary { type_ref, .. }
            | Self::Unary { type_ref, .. }
            | Self::If { type_ref, .. }
            | Self::Match { type_ref, .. }
            | Self::Block { type_ref, .. }
            | Self::MonadDo { type_ref, .. } => Some(type_ref),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypedTemplatePart {
    Text {
        value: String,
        origin: ByteSpan,
    },
    Interpolation {
        value: Box<TypedExpr>,
        #[serde(skip_serializing_if = "Option::is_none")]
        evidence: Option<TypedCallEvidence>,
        trait_identity: String,
        origin: ByteSpan,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypedComprehensionClause {
    Generator {
        pattern: TypedPattern,
        source: TypedExpr,
        evidence: TypedCallEvidence,
        origin: ByteSpan,
    },
    Guard {
        condition: TypedExpr,
        origin: ByteSpan,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedMatchArm {
    pub pattern: TypedPattern,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guard: Option<TypedExpr>,
    pub body: TypedExpr,
    pub origin: ByteSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypedPattern {
    Integer {
        value: String,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Char {
        value: String,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    String {
        value: String,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Boolean {
        value: bool,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Wildcard {
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Binding {
        symbol: SymbolId,
        name: String,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Constructor {
        symbol: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        argument: Option<Box<TypedPattern>>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Tuple {
        elements: Vec<TypedPattern>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Array {
        elements: Vec<TypedPattern>,
        #[serde(skip_serializing_if = "Option::is_none")]
        rest: Option<Box<TypedPattern>>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    List {
        elements: Vec<TypedPattern>,
        #[serde(skip_serializing_if = "Option::is_none")]
        rest: Option<Box<TypedPattern>>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Record {
        fields: Vec<TypedRecordPatternField>,
        #[serde(rename = "type")]
        type_ref: TypedType,
        origin: ByteSpan,
    },
    Invalid {
        origin: ByteSpan,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedRecordPatternField {
    pub name: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub optional: bool,
    pub pattern: TypedPattern,
    pub origin: ByteSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypedBlockStatement {
    Let {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        constraints: Vec<TypedConstraint>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        constraint_identities: Vec<Option<String>>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_parameters: Vec<seseragi_syntax::TypeParameter>,
        pattern: TypedPattern,
        value: TypedExpr,
        origin: ByteSpan,
    },
    Function {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rec_group: Option<ByteSpan>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        return_type: Option<TypedType>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effect: Option<TypedEffect>,
        name: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_parameters: Vec<seseragi_syntax::TypeParameter>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        constraints: Vec<TypedConstraint>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        constraint_identities: Vec<Option<String>>,
        parameters: Vec<TypedParameter>,
        body: TypedExpr,
        origin: ByteSpan,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypedDoStatement {
    Effect {
        value: TypedExpr,
    },
    PureLet {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        constraints: Vec<TypedConstraint>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        constraint_identities: Vec<Option<String>>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_parameters: Vec<seseragi_syntax::TypeParameter>,
        pattern: TypedPattern,
        value: TypedExpr,
        origin: ByteSpan,
    },
    Bind {
        pattern: TypedPattern,
        value: TypedExpr,
        origin: ByteSpan,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypedMonadDoStatement {
    Expression {
        value: TypedExpr,
    },
    PureLet {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_parameters: Vec<seseragi_syntax::TypeParameter>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        constraints: Vec<TypedConstraint>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        constraint_identities: Vec<Option<String>>,
        pattern: TypedPattern,
        value: TypedExpr,
        origin: ByteSpan,
    },
    Bind {
        pattern: TypedPattern,
        value: TypedExpr,
        origin: ByteSpan,
    },
}

pub(crate) fn unit_type() -> TypedType {
    TypedType::Named {
        name: "Unit".to_owned(),
        arguments: Vec::new(),
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}
