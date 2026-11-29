use crate::failure::Lowered;
use crate::typescript::types::TypeScriptTypeContext;
use crate::{CoreForeignMember, CoreForeignModule, CoreModule, SourceSpan};
use serde::{Deserialize, Serialize};
use seseragi_syntax::{TypeParameter, Visibility};
use std::collections::BTreeMap;

mod adt;
mod closed_display;
mod decision;
mod dictionaries;
mod expr;
mod imports;
mod instances;
pub(crate) mod kinds;
mod module_imports;
mod names;
mod recursive;
mod runtime;
mod type_imports;
pub(crate) mod types;

use crate::LoweringInternalError;
use adt::lower_core_adt_to_typescript;
pub use closed_display::TypeScriptClosedDisplayDictionary;
use expr::{lower_core_expr_to_typescript, typescript_expr_contains_await};
use imports::freshen_runtime_imports;
pub(crate) use instances::evidence_parameter_name;
use instances::{
    dictionary_export_name, local_instance_expression_key, lower_core_instances_to_typescript,
};
pub use instances::{
    TypeScriptDerivedShowField, TypeScriptDerivedShowPayload, TypeScriptDerivedShowVariant,
    TypeScriptInstance, TypeScriptInstanceConstraint, TypeScriptInstanceImplementation,
    TypeScriptInstanceMethod, TypeScriptShowDictionaryReference,
};
use module_imports::lower_module_imports;
use names::{local_name, module_value_name};
use runtime::{
    collect_expr_runtime_imports, collect_expr_runtime_requirements,
    collect_type_runtime_requirement,
};
use type_imports::collect_module_type_imports;
use types::{lower_core_parameter_to_typescript, type_ref_from_core_expr};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptModule {
    pub schema: u32,
    pub stage: String,
    pub module: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runtime_sources: Vec<SourceSpan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub higher_kinds: Option<TypeScriptKinds>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub closed_display_dictionaries: Vec<TypeScriptClosedDisplayDictionary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub foreign_modules: Vec<TypeScriptForeignModule>,
    pub runtime_requirements: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub imports: Vec<TypeScriptImport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub type_imports: Vec<TypeScriptTypeImport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_imports: Vec<TypeScriptSourceImport>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub adts: Vec<TypeScriptAdt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<TypeScriptAlias>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub structs: Vec<TypeScriptStruct>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instances: Vec<TypeScriptInstance>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<TypeScriptBinding>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub functions: Vec<TypeScriptFunction>,
}

/// Type-only witnesses for checked source type constructors. They introduce no
/// runtime values, dictionary stages, or new source parameters.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptKinds {
    pub constructors: Vec<TypeScriptKindConstructor>,
    pub partials: Vec<Vec<bool>>,
    /// Source owners in the same order as `partials`. Older IR may omit them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partial_origins: Vec<Option<SourceSpan>>,
    pub application: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptKindConstructor {
    pub name: String,
    pub identity: String,
    pub exported: bool,
    pub parameters: Vec<TypeParameter>,
    pub target: TypeScriptType,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptForeignModule {
    pub exported: bool,
    pub specifier: String,
    pub pure_load: bool,
    pub types: Vec<TypeScriptForeignOpaqueType>,
    pub members: Vec<TypeScriptForeignMember>,
    pub values: Vec<TypeScriptForeignValue>,
    pub namespaces: Vec<TypeScriptForeignNamespace>,
    pub origin: SourceSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptForeignNamespace {
    pub name: String,
    pub host_name: String,
    pub types: Vec<TypeScriptForeignOpaqueType>,
    pub members: Vec<TypeScriptForeignMember>,
    pub values: Vec<TypeScriptForeignValue>,
    pub namespaces: Vec<TypeScriptForeignNamespace>,
    pub origin: SourceSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptForeignOpaqueType {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub type_parameters: Vec<TypeParameter>,
    pub name: String,
    pub brand: String,
    pub origin: SourceSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptForeignValue {
    pub name: String,
    pub field_name: String,
    pub host_name: String,
    #[serde(rename = "type")]
    pub type_ref: TypeScriptType,
    pub codec: String,
    pub origin: SourceSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptForeignMember {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub type_parameters: Vec<TypeParameter>,
    pub mode: seseragi_syntax::ForeignCallMode,
    pub call_kind: seseragi_syntax::ForeignCallKind,
    pub name: String,
    pub field_name: String,
    pub host_name: String,
    pub parameters: Vec<TypeScriptParameter>,
    pub parameter_codecs: Vec<String>,
    pub return_type: TypeScriptType,
    pub return_codec: String,
    pub origin: SourceSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptAlias {
    pub exported: bool,
    pub name: String,
    pub type_parameters: Vec<TypeParameter>,
    pub target: TypeScriptType,
    pub origin: SourceSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptStruct {
    pub exported: bool,
    pub name: String,
    pub brand: String,
    pub opaque: bool,
    pub type_parameters: Vec<TypeParameter>,
    pub fields: Vec<TypeScriptRecordTypeField>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_fields: Option<Vec<TypeScriptRecordTypeField>>,
    pub origin: SourceSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptAdt {
    #[serde(default, skip_serializing_if = "is_false")]
    pub erased_newtype: bool,
    pub exported: bool,
    pub name: String,
    pub type_parameters: Vec<TypeParameter>,
    pub variants: Vec<TypeScriptAdtVariant>,
    pub origin: SourceSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptAdtVariant {
    pub exported: bool,
    pub name: String,
    pub tag: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<TypeScriptType>,
    pub origin: SourceSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptImport {
    pub feature: String,
    pub local: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptTypeImport {
    pub feature: String,
    pub local: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptSourceImport {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reexports: Vec<TypeScriptSourceImportBinding>,
    pub module: String,
    pub specifier: String,
    /// Whether this group originated from a Seseragi source dependency edge
    /// whose module evaluation must be preserved even when every selected
    /// binding is type-only. Inferred nominal providers are type metadata only.
    #[serde(default = "default_runtime_edge", skip_serializing_if = "is_true")]
    pub runtime_edge: bool,
    pub bindings: Vec<TypeScriptSourceImportBinding>,
    pub origin: SourceSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptSourceImportBinding {
    pub imported: String,
    pub local: String,
    pub source_local: String,
    pub canonical: String,
    pub type_only: bool,
    pub origin: SourceSpan,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TypeScriptOutputPlan {
    module_specifiers: BTreeMap<String, String>,
    instance_exports: BTreeMap<(String, String), String>,
    initialization_requirements: BTreeMap<String, bool>,
    scalar_globals: crate::CoreScalarGlobals,
}

impl TypeScriptOutputPlan {
    pub fn new(
        module_specifiers: impl IntoIterator<Item = (String, String)>,
    ) -> TypeScriptOutputPlan {
        Self {
            module_specifiers: module_specifiers.into_iter().collect(),
            instance_exports: BTreeMap::new(),
            initialization_requirements: BTreeMap::new(),
            scalar_globals: crate::CoreScalarGlobals::default(),
        }
    }

    pub fn with_instance_exports(
        mut self,
        instance_exports: impl IntoIterator<Item = ((String, String), String)>,
    ) -> Self {
        self.instance_exports.extend(instance_exports);
        self
    }

    pub fn specifier_for(&self, module: &str) -> Option<&str> {
        self.module_specifiers.get(module).map(String::as_str)
    }

    /// Literal scalar binding facts from the checked source graph. The target
    /// keeps all declarations, initializer order and individual reads intact.
    pub fn with_scalar_globals(mut self, globals: crate::CoreScalarGlobals) -> Self {
        self.scalar_globals = globals;
        self
    }

    /// Compiler-owned summaries of checked source modules. Without a proof of
    /// inert initialization, retain the dependency's runtime edge.
    pub fn with_initialization_requirements(
        mut self,
        requirements: impl IntoIterator<Item = (String, bool)>,
    ) -> Self {
        self.initialization_requirements.extend(requirements);
        self
    }

    pub fn requires_initialization(&self, module: &str) -> bool {
        self.initialization_requirements
            .get(module)
            .copied()
            .unwrap_or(true)
    }

    pub fn instance_export_for(&self, module: &str, identity: &str) -> Option<&str> {
        self.instance_exports
            .get(&(module.to_owned(), identity.to_owned()))
            .map(String::as_str)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TypeScriptLoweringError {
    MissingOutputSpecifier {
        module: String,
        source_specifier: String,
    },
    MissingInstanceOutput {
        module: String,
        identity: String,
    },
    MissingInstanceOutputSpecifier {
        module: String,
        identity: String,
    },
    MissingExternalTypeBinding {
        canonical: String,
    },
    MissingSourceTypeProvider {
        canonical: String,
    },
    AmbiguousSourceTypeProvider {
        canonical: String,
    },
    MissingTypeOutputSpecifier {
        module: String,
        canonical: String,
    },
    ImportNameCollision {
        local: String,
    },
    /// Checked facts required by lowering were missing. This is a compiler
    /// defect, reported separately from source type errors.
    Internal(LoweringInternalError),
}

impl From<LoweringInternalError> for TypeScriptLoweringError {
    fn from(error: LoweringInternalError) -> Self {
        Self::Internal(error)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypeScriptBinding {
    Const {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_parameters: Vec<seseragi_syntax::TypeParameter>,
        exported: bool,
        name: String,
        #[serde(rename = "type")]
        type_ref: TypeScriptType,
        initializer: TypeScriptExpr,
        origin: SourceSpan,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypeScriptFunction {
    ConstFunction {
        exported: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        is_async: bool,
        /// Whether this function returns a cold Effect thunk.
        ///
        /// This is an emitter-only lowering flag. It is intentionally omitted
        /// from the serialized TypeScript IR so existing artifact schemas stay
        /// stable; deserialized artifacts conservatively default to `false`.
        #[serde(skip)]
        is_effect: bool,
        /// Certified on typed CoreIr, before scalar identity is erased.
        #[serde(default, skip_serializing_if = "is_false")]
        scalar_tail_loop: bool,
        name: String,
        /// A representable checked type that breaks recursive TS inference.
        /// Never reconstructed from display names or inferred from the body.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value_type: Option<TypeScriptType>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_parameters: Vec<TypeParameter>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        constraints: Vec<TypeScriptInstanceConstraint>,
        parameters: Vec<TypeScriptParameter>,
        body: TypeScriptExpr,
        origin: SourceSpan,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptParameter {
    pub name: String,
    #[serde(rename = "type")]
    pub type_name: String,
    pub implicit: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptRecordTypeField {
    pub name: String,
    pub optional: bool,
    #[serde(rename = "type")]
    pub type_ref: TypeScriptType,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypeScriptRecordValueItem {
    Field { name: String, value: TypeScriptExpr },
    Spread { value: TypeScriptExpr },
}

impl TypeScriptRecordValueItem {
    pub fn value(&self) -> &TypeScriptExpr {
        match self {
            Self::Field { value, .. } | Self::Spread { value } => value,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypeScriptType {
    Bigint,
    Number,
    Boolean,
    String,
    Undefined,
    Never,
    Ordering,
    Unknown,
    KindArgument {
        index: usize,
    },
    KindConstructor {
        name: String,
        arguments: Vec<Option<TypeScriptType>>,
    },
    KindApplication {
        constructor: String,
        arguments: Vec<TypeScriptType>,
    },
    Reference {
        name: String,
        arguments: Vec<TypeScriptType>,
    },
    Maybe {
        element: Box<TypeScriptType>,
    },
    Either {
        error: Box<TypeScriptType>,
        value: Box<TypeScriptType>,
    },
    Tuple {
        elements: Vec<TypeScriptType>,
    },
    Record {
        fields: Vec<TypeScriptRecordTypeField>,
    },
    Array {
        element: Box<TypeScriptType>,
    },
    List {
        element: Box<TypeScriptType>,
    },
    Range,
    Function {
        parameter: Box<TypeScriptType>,
        result: Box<TypeScriptType>,
    },
    Intersection {
        operands: Vec<TypeScriptType>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypeScriptExpr {
    Undefined,
    /// A selected methodless trait instance, without source-record field guards.
    EmptyDictionary,
    Bigint {
        value: String,
    },
    Number {
        value: String,
    },
    String {
        value: String,
    },
    Boolean {
        value: bool,
    },
    Identifier {
        name: String,
    },
    RuntimeReference {
        name: String,
    },
    CurriedRuntimeReference {
        name: String,
        arity: usize,
    },
    Tuple {
        elements: Vec<TypeScriptExpr>,
    },
    FieldAccess {
        receiver: Box<TypeScriptExpr>,
        field: String,
    },
    OptionalFieldAccess {
        receiver: Box<TypeScriptExpr>,
        field: String,
        value_type: TypeScriptType,
        just_constructor: String,
        nothing_constructor: String,
    },
    Record {
        items: Vec<TypeScriptRecordValueItem>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        asserted_type: Option<TypeScriptType>,
    },
    Array {
        elements: Vec<TypeScriptExpr>,
        element_type: TypeScriptType,
    },
    Lambda {
        parameter: String,
        body: Box<TypeScriptExpr>,
    },
    Binary {
        operator: String,
        left: Box<TypeScriptExpr>,
        right: Box<TypeScriptExpr>,
    },
    Unary {
        operator: String,
        operand: Box<TypeScriptExpr>,
    },
    Conditional {
        condition: Box<TypeScriptExpr>,
        then_branch: Box<TypeScriptExpr>,
        else_branch: Box<TypeScriptExpr>,
    },
    Decision {
        scrutinee: Box<TypeScriptExpr>,
        scrutinee_type: TypeScriptType,
        branches: Vec<TypeScriptDecisionBranch>,
        #[serde(rename = "type")]
        type_ref: TypeScriptType,
    },
    Call {
        callee: String,
        arguments: Vec<TypeScriptExpr>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_arguments: Vec<TypeScriptType>,
        /// Source-checked instantiation when host currying would infer too early.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        checked_callee_type: Option<TypeScriptType>,
    },
    ForeignTaskCall {
        callee: String,
        arguments: Vec<TypeScriptExpr>,
        function: String,
        module: String,
        origin: SourceSpan,
    },
    TypeApplicationCall {
        callee: String,
        type_arguments: Vec<TypeScriptType>,
        arguments: Vec<TypeScriptExpr>,
    },
    CheckedResult {
        value: Box<TypeScriptExpr>,
        #[serde(rename = "type")]
        type_ref: TypeScriptType,
    },
    DictionaryCall {
        dictionary: Box<TypeScriptExpr>,
        method: String,
        arguments: Vec<TypeScriptExpr>,
    },
    RuntimeCall {
        callee: String,
        arguments: Vec<TypeScriptExpr>,
    },
    Await {
        value: Box<TypeScriptExpr>,
    },
    Sequence {
        statements: Vec<TypeScriptStatement>,
        result: Box<TypeScriptExpr>,
    },
    MonadDo {
        dictionary: Box<TypeScriptExpr>,
        statements: Vec<TypeScriptStatement>,
        result: Box<TypeScriptExpr>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptDecisionBranch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_prefix: Option<crate::CoreListPrefixPlan>,
    pub tests: Vec<TypeScriptDecisionTest>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<TypeScriptDecisionBinding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guard: Option<TypeScriptExpr>,
    pub value: TypeScriptExpr,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptDecisionBinding {
    pub name: String,
    #[serde(rename = "type")]
    pub type_ref: TypeScriptType,
    pub path: Vec<TypeScriptDecisionProjection>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypeScriptDecisionTest {
    NumberEquals {
        path: Vec<TypeScriptDecisionProjection>,
        value: String,
    },
    StringEquals {
        path: Vec<TypeScriptDecisionProjection>,
        value: String,
    },
    BooleanEquals {
        path: Vec<TypeScriptDecisionProjection>,
        value: bool,
    },
    TagEquals {
        path: Vec<TypeScriptDecisionProjection>,
        tag: String,
    },
    ArrayLength {
        path: Vec<TypeScriptDecisionProjection>,
        length: usize,
        minimum: bool,
    },
    ListLength {
        path: Vec<TypeScriptDecisionProjection>,
        length: usize,
        minimum: bool,
    },
    Invalid,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypeScriptDecisionProjection {
    TupleElement { index: usize },
    ArrayElement { index: usize },
    ArrayRest { start: usize },
    ListElement { index: usize },
    ListRest { start: usize },
    RecordField { name: String },
    OptionalRecordField { name: String },
    AdtPayload,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypeScriptStatement {
    Effect {
        value: TypeScriptExpr,
    },
    PureLet {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_parameters: Vec<seseragi_syntax::TypeParameter>,
        name: String,
        #[serde(rename = "type")]
        type_ref: TypeScriptType,
        initializer: TypeScriptExpr,
        #[serde(default, skip_serializing_if = "is_false")]
        initializer_in_outer_scope: bool,
        origin: SourceSpan,
    },
    Const {
        name: String,
        #[serde(rename = "type")]
        type_ref: TypeScriptType,
        initializer: TypeScriptExpr,
        origin: SourceSpan,
    },
    LocalFunction {
        #[serde(default, skip_serializing_if = "is_false")]
        initializer_in_outer_scope: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rec_group: Option<SourceSpan>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        return_type: Option<TypeScriptType>,
        name: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_parameters: Vec<TypeParameter>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        constraints: Vec<TypeScriptInstanceConstraint>,
        parameters: Vec<TypeScriptParameter>,
        body: TypeScriptExpr,
        origin: SourceSpan,
    },
}

/// Lowers an import-free module, reporting missing compiler facts as errors.
pub fn lower_core_module_to_typescript_ir(
    module: CoreModule,
) -> Result<TypeScriptModule, TypeScriptLoweringError> {
    lower_core_module_to_typescript_ir_with_plan(module, &TypeScriptOutputPlan::default())
}

pub fn lower_core_module_to_typescript_ir_with_plan(
    module: CoreModule,
    plan: &TypeScriptOutputPlan,
) -> Result<TypeScriptModule, TypeScriptLoweringError> {
    lower_core_module_to_typescript_ir_with_options(
        module,
        plan,
        &TypeScriptLoweringOptions::default(),
    )
}

#[derive(Clone, Debug, Default)]
pub struct TypeScriptLoweringOptions {
    pub erased_newtype_constructors: std::collections::BTreeSet<String>,
    pub runtime_sources: bool,
}

pub fn lower_core_module_to_typescript_ir_with_options(
    module: CoreModule,
    plan: &TypeScriptOutputPlan,
    options: &TypeScriptLoweringOptions,
) -> Result<TypeScriptModule, TypeScriptLoweringError> {
    let recursive_effect_types = recursive::providerless_effect_types(&module);
    let scalar_globals = plan.scalar_globals.clone().with_module(&module);
    let mut module_imports = lower_module_imports(&module, plan)?;
    module_imports.type_names = module_imports
        .type_names
        .with_runtime_sources(options.runtime_sources)
        .with_erased_newtypes(options.erased_newtype_constructors.clone());
    let foreign_opaque_names = foreign_opaque_type_names(&module.foreign_modules);
    let mut runtime_requirements = Vec::new();
    let mut imports = Vec::new();
    let mut type_imports = Vec::new();
    collect_module_type_imports(
        &module,
        &recursive_effect_types,
        &mut runtime_requirements,
        &mut type_imports,
    );
    // Runtime annotation types may coexist with actual nominal types. Keep the
    // source alias and freshen only the runtime import selected for annotation.
    let mut used_type_names = module
        .structs
        .iter()
        .map(|item| item.name.clone())
        .chain(module.adts.iter().map(|item| item.name.clone()))
        .chain(
            module_imports
                .imports
                .iter()
                .flat_map(|item| item.bindings.iter().map(|binding| binding.local.clone())),
        )
        .collect::<std::collections::BTreeSet<_>>();
    used_type_names.extend(foreign_opaque_type_names(&module.foreign_modules));
    used_type_names.extend(module.aliases.iter().map(|alias| alias.name.clone()));
    for import in &mut type_imports {
        if let Some(runtime_type) =
            crate::runtime_types::runtime_type_import_for_feature(&import.feature)
        {
            if used_type_names.contains(&import.local) {
                let mut alias = format!("__ssrg${}", runtime_type.export_name);
                while used_type_names.contains(&alias) {
                    alias.push('_');
                }
                import.local = alias;
            }
            used_type_names.insert(import.local.clone());
            module_imports.type_names = module_imports
                .type_names
                .with_runtime_type_name(runtime_type.canonical.into(), import.local.clone());
        }
    }

    let foreign_modules = module
        .foreign_modules
        .iter()
        .map(|foreign| {
            Ok(TypeScriptForeignModule {
                exported: foreign.visibility == Visibility::Public,
                specifier: foreign.specifier.clone(),
                pure_load: foreign.pure_load,
                types: foreign
                    .members
                    .iter()
                    .filter_map(|member| lower_foreign_opaque_type(member, &module.module))
                    .collect(),
                members: lower_foreign_members(
                    &foreign.members,
                    &module.module,
                    &module_imports.type_names,
                    &foreign_opaque_names,
                )?,
                values: lower_foreign_values(
                    &foreign.members,
                    &module.module,
                    &module_imports.type_names,
                    &foreign_opaque_names,
                )?,
                namespaces: lower_foreign_namespaces(
                    &foreign.members,
                    &module.module,
                    &module_imports.type_names,
                    &foreign_opaque_names,
                    true,
                )?,
                origin: foreign.origin.clone(),
            })
        })
        .collect::<Lowered<Vec<_>>>()?;
    let adts = module
        .adts
        .iter()
        .cloned()
        .map(|adt| {
            lower_core_adt_to_typescript(adt, &module_imports.type_names, &mut runtime_requirements)
        })
        .collect::<Lowered<Vec<_>>>()?;
    let aliases = module
        .aliases
        .iter()
        .map(|alias| {
            let type_names = module_imports
                .type_names
                .with_parameters(&alias.type_parameters)
                .with_origin(&alias.origin)
                .with_higher_kinds();
            let type_constructor_parameters = alias
                .type_parameters
                .iter()
                .filter(|parameter| parameter.is_constructor())
                .map(|parameter| parameter.name.clone())
                .collect::<Vec<_>>();
            Ok(TypeScriptAlias {
                exported: alias.visibility == Visibility::Public,
                name: local_name(&alias.symbol),
                type_parameters: alias.type_parameters.clone(),
                target: types::type_ref_from_core_type_with_erasure(
                    &alias.target,
                    &type_names,
                    &type_constructor_parameters,
                )
                .map_err(|error| error.at(&alias.origin))?,
                origin: alias.origin.clone(),
            })
        })
        .collect::<Lowered<Vec<_>>>()?;
    let structs = module
        .structs
        .iter()
        .map(|structure| {
            (|| {
                Ok(TypeScriptStruct {
                    exported: structure.visibility == Visibility::Public,
                    name: local_name(&structure.symbol),
                    brand: format!("__ssrg$brand${}", local_name(&structure.symbol)),
                    opaque: structure.opaque,
                    private_fields: module_imports
                        .type_names
                        .has_private_representations()
                        .then(|| {
                            structure
                                .fields
                                .iter()
                                .map(|field| {
                                    Ok(TypeScriptRecordTypeField {
                                        name: field.name.clone(),
                                        optional: false,
                                        type_ref: types::type_ref_from_core_type(
                                            &field.type_ref,
                                            &module_imports
                                                .type_names
                                                .with_parameters(&structure.type_parameters)
                                                .with_origin(&field.origin)
                                                .with_higher_kinds()
                                                .with_private_representation(),
                                        )
                                        .map_err(|error| error.at(&field.origin))?,
                                    })
                                })
                                .collect::<Lowered<Vec<_>>>()
                        })
                        .transpose()?,
                    type_parameters: structure.type_parameters.clone(),
                    fields: structure
                        .fields
                        .iter()
                        .map(|field| {
                            Ok(TypeScriptRecordTypeField {
                                name: field.name.clone(),
                                optional: false,
                                type_ref: types::type_ref_from_core_type(
                                    &field.type_ref,
                                    &module_imports
                                        .type_names
                                        .with_parameters(&structure.type_parameters)
                                        .with_origin(&field.origin)
                                        .with_higher_kinds(),
                                )
                                .map_err(|error| error.at(&field.origin))?,
                            })
                        })
                        .collect::<Lowered<Vec<_>>>()?,
                    origin: structure.origin.clone(),
                })
            })()
            .map_err(|error: LoweringInternalError| error.at(&structure.origin))
        })
        .collect::<Lowered<Vec<_>>>()?;
    module_imports.type_names = module_imports.type_names.with_polymorphic_bindings(
        module
            .bindings
            .iter()
            .filter(|binding| !binding.type_parameters.is_empty())
            .flat_map(|binding| [binding.symbol.clone(), local_name(&binding.symbol)]),
    );
    let mut expression_value_names = module_imports.value_names.clone();
    collect_foreign_task_markers(
        &module.module,
        &module.foreign_modules,
        &mut expression_value_names,
    );
    expression_value_names.insert(
        "__ssrg$foreign$module".to_owned(),
        diagnostic_module_name(&module.module),
    );
    for function in &module.functions {
        expression_value_names.insert(
            function.symbol.clone(),
            module_value_name(&module.module, &function.symbol),
        );
    }
    for ((_, identity), local) in &module_imports.instance_names {
        expression_value_names.insert(local_instance_expression_key(identity), local.clone());
    }
    for (index, instance) in module.instances.iter().enumerate() {
        expression_value_names.insert(
            local_instance_expression_key(&instance.identity),
            dictionary_export_name(&instance.trait_name, index),
        );
    }
    let instances = lower_core_instances_to_typescript(
        &module.instances,
        &module.adts,
        &module.structs,
        &module_imports.instance_names,
        &expression_value_names,
        &module_imports.type_names,
        &mut runtime_requirements,
        &mut imports,
        &mut type_imports,
    )?;
    let bindings = module
        .bindings
        .into_iter()
        .map(|binding| {
            collect_expr_runtime_requirements(&binding.value, &mut runtime_requirements);
            collect_expr_runtime_imports(&binding.value, &mut imports);
            let mut binding_value_names = expression_value_names.clone();
            binding_value_names.insert(
                "__ssrg$foreign$function".to_owned(),
                local_name(&binding.symbol),
            );
            Ok(TypeScriptBinding::Const {
                type_parameters: binding.type_parameters.clone(),
                exported: binding.visibility == Visibility::Public,
                name: local_name(&binding.symbol),
                type_ref: type_ref_from_core_expr(
                    &binding.value,
                    &module_imports
                        .type_names
                        .with_parameters(&binding.type_parameters)
                        .with_origin(&binding.origin),
                )?,
                initializer: lower_core_expr_to_typescript(
                    binding.value,
                    &binding_value_names,
                    &module_imports
                        .type_names
                        .with_parameters(&binding.type_parameters)
                        .with_origin(&binding.origin),
                )?,
                origin: binding.origin,
            })
        })
        .collect::<Result<_, LoweringInternalError>>()?;
    let functions = module
        .functions
        .into_iter()
        .map(|function| {
            let origin = function.origin.clone();
            (|| {
                let scalar_tail_loop = crate::scalar_self_tail_loop_with_globals(
                    &function,
                    &module.module,
                    &scalar_globals,
                )
                .is_some();
                let scoped_types = module_imports
                    .type_names
                    .with_parameters(&function.type_parameters)
                    .with_origin(&function.origin);
                let scoped_types = if function
                    .type_parameters
                    .iter()
                    .any(TypeParameter::is_constructor)
                {
                    // A checked lexical constructor binder has the same witness in
                    // data annotations and its callable's input/result annotations.
                    // Unknown constructors and the separate dictionary ABI retain
                    // their existing erasure rules.
                    scoped_types.with_higher_kinds()
                } else {
                    scoped_types
                };
                let mut value_type = recursive_effect_types
                    .get(&function.symbol)
                    .and_then(|checked| recursive::annotation(checked, &scoped_types));
                if value_type.is_none() {
                    value_type = (!function.is_effect
                        && function.type_parameters.is_empty()
                        && function.constraints.is_empty()
                        && crate::core_free_variables(&function.body)
                            .is_some_and(|free| free.names.contains(&function.symbol)))
                    .then(|| function.value_type.as_ref())
                    .flatten()
                    .map(|ty| types::type_ref_from_core_type(ty, &scoped_types))
                    .transpose()?
                    .filter(recursive_value_annotation);
                }
                let type_constructor_parameters = function
                    .type_parameters
                    .iter()
                    .filter(|parameter| parameter.is_constructor())
                    .map(|parameter| parameter.name.clone())
                    .collect::<Vec<_>>();
                for parameter in &function.parameters {
                    collect_type_runtime_requirement(
                        &parameter.type_ref,
                        &mut runtime_requirements,
                    );
                }
                collect_expr_runtime_requirements(&function.body, &mut runtime_requirements);
                collect_expr_runtime_imports(&function.body, &mut imports);
                let mut function_value_names = expression_value_names.clone();
                function_value_names.insert(
                    "__ssrg$foreign$function".to_owned(),
                    module_value_name(&module.module, &function.symbol),
                );
                let body = lower_core_expr_to_typescript(
                    function.body,
                    &function_value_names,
                    &scoped_types,
                )?;
                let is_async = typescript_expr_contains_await(&body);
                Ok(TypeScriptFunction::ConstFunction {
                    exported: function.visibility == Visibility::Public,
                    is_async,
                    is_effect: function.is_effect,
                    scalar_tail_loop,
                    name: module_value_name(&module.module, &function.symbol),
                    value_type: if is_async { None } else { value_type },
                    type_parameters: function.type_parameters,
                    constraints: function
                        .constraints
                        .iter()
                        .map(|constraint| {
                            Ok(TypeScriptInstanceConstraint {
                                name: constraint.name.clone(),
                                trait_identity: constraint.trait_identity.clone(),
                                arguments: constraint
                                    .arguments
                                    .iter()
                                    .map(|argument| {
                                        types::type_ref_from_core_type(argument, &scoped_types)
                                    })
                                    .collect::<Lowered<Vec<_>>>()?,
                            })
                        })
                        .collect::<Lowered<Vec<_>>>()?,
                    parameters: function
                        .parameters
                        .into_iter()
                        .map(|parameter| {
                            lower_core_parameter_to_typescript(
                                parameter,
                                &scoped_types,
                                &type_constructor_parameters,
                            )
                        })
                        .collect::<Lowered<Vec<_>>>()?,
                    body,
                    origin: function.origin,
                })
            })()
            .map_err(|error: LoweringInternalError| error.at(&origin))
        })
        .collect::<Result<_, LoweringInternalError>>()?;

    let mut typescript = TypeScriptModule {
        schema: module.schema,
        stage: "typescript-ir".to_owned(),
        module: module.module,
        runtime_sources: module_imports.type_names.runtime_sources(),
        higher_kinds: module_imports.type_names.higher_kinds(),
        closed_display_dictionaries: module_imports.type_names.closed_display_dictionaries(),
        foreign_modules,
        runtime_requirements,
        imports,
        type_imports,
        source_imports: module_imports.imports,
        adts,
        aliases,
        structs,
        instances,
        bindings,
        functions,
    };
    fn codecs(members: &mut [TypeScriptForeignMember]) {
        for member in members {
            member
                .parameters
                .extend(member.type_parameters.iter().map(|p| TypeScriptParameter {
                    name: format!("__ssrg$foreign$codec${}", p.name),
                    type_name: "import(\"@seseragi/runtime/foreign\").ForeignCodec".into(),
                    implicit: true,
                }));
        }
    }
    fn namespace(value: &mut TypeScriptForeignNamespace) {
        codecs(&mut value.members);
        for value in &mut value.namespaces {
            namespace(value);
        }
    }
    for foreign in &mut typescript.foreign_modules {
        codecs(&mut foreign.members);
        for value in &mut foreign.namespaces {
            namespace(value);
        }
    }
    prune_self_tail_call_sources(&mut typescript);
    freshen_runtime_imports(&mut typescript);
    Ok(typescript)
}

fn prune_self_tail_call_sources(module: &mut TypeScriptModule) {
    if module.runtime_sources.is_empty() {
        return;
    }
    let mut changed = false;
    for function in &mut module.functions {
        match function {
            TypeScriptFunction::ConstFunction {
                is_effect,
                name,
                constraints,
                parameters,
                body,
                ..
            } => {
                if !*is_effect && !parameters.iter().any(|parameter| parameter.name == *name) {
                    let arity = parameters.len() + constraints.len();
                    changed |= strip_tail_call_sources(body, name, arity);
                }
                changed |= strip_local_function_tail_call_sources(body);
            }
        }
    }
    for binding in &mut module.bindings {
        match binding {
            TypeScriptBinding::Const { initializer, .. } => {
                changed |= strip_local_function_tail_call_sources(initializer);
            }
        }
    }
    for instance in &mut module.instances {
        if let TypeScriptInstanceImplementation::UserDefined { methods } =
            &mut instance.implementation
        {
            for method in methods {
                changed |= strip_local_function_tail_call_sources(&mut method.body);
            }
        }
    }
    if !changed {
        return;
    }
    let mut referenced = std::collections::BTreeSet::new();
    for dictionary in &module.closed_display_dictionaries {
        collect_referenced_sources(&dictionary.factory, &mut referenced);
    }
    for binding in &module.bindings {
        match binding {
            TypeScriptBinding::Const { initializer, .. } => {
                collect_referenced_sources(initializer, &mut referenced);
            }
        }
    }
    for function in &module.functions {
        match function {
            TypeScriptFunction::ConstFunction { body, .. } => {
                collect_referenced_sources(body, &mut referenced);
            }
        }
    }
    for instance in &module.instances {
        collect_instance_referenced_sources(&instance.implementation, &mut referenced);
    }
    module
        .runtime_sources
        .retain(|origin| referenced.contains(&format!("$ssrg$source{}", origin.start)));
}

fn strip_tail_call_sources(expr: &mut TypeScriptExpr, self_name: &str, arity: usize) -> bool {
    let is_direct_self_tail_source = matches!(
        expr,
        TypeScriptExpr::RuntimeCall { callee, arguments }
            if callee == "$ssrg$atSource"
                && matches!(
                    arguments.as_slice(),
                    [
                        _,
                        TypeScriptExpr::Lambda { parameter, body },
                        TypeScriptExpr::Boolean { value: false }
                    ] if parameter.is_empty()
                        && matches!(
                            body.as_ref(),
                            TypeScriptExpr::Call {
                                callee: call_callee,
                                arguments: call_args,
                                ..
                            } if call_callee == self_name && call_args.len() == arity
                        )
                )
    );
    if is_direct_self_tail_source {
        let taken = std::mem::replace(expr, TypeScriptExpr::Undefined);
        if let TypeScriptExpr::RuntimeCall { mut arguments, .. } = taken {
            if let TypeScriptExpr::Lambda { body, .. } = arguments.remove(1) {
                *expr = *body;
                return true;
            }
        }
        return false;
    }
    match expr {
        TypeScriptExpr::RuntimeCall { callee, arguments } if callee == "$ssrg$atSource" => {
            if let [_, TypeScriptExpr::Lambda { parameter, body }, TypeScriptExpr::Boolean { value: false }] =
                arguments.as_mut_slice()
            {
                if parameter.is_empty() {
                    return strip_tail_call_sources(body, self_name, arity);
                }
            }
            false
        }
        TypeScriptExpr::CheckedResult { value, .. } => {
            strip_tail_call_sources(value, self_name, arity)
        }
        TypeScriptExpr::Conditional {
            then_branch,
            else_branch,
            ..
        } => {
            let a = strip_tail_call_sources(then_branch, self_name, arity);
            let b = strip_tail_call_sources(else_branch, self_name, arity);
            a || b
        }
        TypeScriptExpr::Decision { branches, .. } => {
            let mut changed = false;
            for branch in branches {
                if !branch
                    .bindings
                    .iter()
                    .any(|binding| binding.name == self_name)
                {
                    changed |= strip_tail_call_sources(&mut branch.value, self_name, arity);
                }
            }
            changed
        }
        TypeScriptExpr::Sequence { statements, result } => {
            let binds_self = statements.iter().any(|statement| match statement {
                TypeScriptStatement::PureLet { name, .. }
                | TypeScriptStatement::Const { name, .. }
                | TypeScriptStatement::LocalFunction { name, .. } => name == self_name,
                TypeScriptStatement::Effect { .. } => false,
            });
            if binds_self {
                false
            } else {
                strip_tail_call_sources(result, self_name, arity)
            }
        }
        _ => false,
    }
}

fn strip_local_function_tail_call_sources(expr: &mut TypeScriptExpr) -> bool {
    let mut changed = false;
    match expr {
        TypeScriptExpr::Tuple { elements } | TypeScriptExpr::Array { elements, .. } => {
            for element in elements {
                changed |= strip_local_function_tail_call_sources(element);
            }
        }
        TypeScriptExpr::FieldAccess { receiver, .. }
        | TypeScriptExpr::OptionalFieldAccess { receiver, .. } => {
            changed |= strip_local_function_tail_call_sources(receiver);
        }
        TypeScriptExpr::Record { items, .. } => {
            for item in items {
                match item {
                    TypeScriptRecordValueItem::Field { value, .. }
                    | TypeScriptRecordValueItem::Spread { value } => {
                        changed |= strip_local_function_tail_call_sources(value);
                    }
                }
            }
        }
        TypeScriptExpr::Lambda { body, .. } => {
            changed |= strip_local_function_tail_call_sources(body);
        }
        TypeScriptExpr::Binary { left, right, .. } => {
            changed |= strip_local_function_tail_call_sources(left);
            changed |= strip_local_function_tail_call_sources(right);
        }
        TypeScriptExpr::Unary { operand, .. } => {
            changed |= strip_local_function_tail_call_sources(operand);
        }
        TypeScriptExpr::Conditional {
            condition,
            then_branch,
            else_branch,
        } => {
            changed |= strip_local_function_tail_call_sources(condition);
            changed |= strip_local_function_tail_call_sources(then_branch);
            changed |= strip_local_function_tail_call_sources(else_branch);
        }
        TypeScriptExpr::Decision {
            scrutinee,
            branches,
            ..
        } => {
            changed |= strip_local_function_tail_call_sources(scrutinee);
            for branch in branches {
                if let Some(guard) = &mut branch.guard {
                    changed |= strip_local_function_tail_call_sources(guard);
                }
                changed |= strip_local_function_tail_call_sources(&mut branch.value);
            }
        }
        TypeScriptExpr::Call { arguments, .. }
        | TypeScriptExpr::ForeignTaskCall { arguments, .. }
        | TypeScriptExpr::TypeApplicationCall { arguments, .. }
        | TypeScriptExpr::RuntimeCall { arguments, .. } => {
            for argument in arguments {
                changed |= strip_local_function_tail_call_sources(argument);
            }
        }
        TypeScriptExpr::CheckedResult { value, .. } | TypeScriptExpr::Await { value } => {
            changed |= strip_local_function_tail_call_sources(value);
        }
        TypeScriptExpr::DictionaryCall {
            dictionary,
            arguments,
            ..
        } => {
            changed |= strip_local_function_tail_call_sources(dictionary);
            for argument in arguments {
                changed |= strip_local_function_tail_call_sources(argument);
            }
        }
        TypeScriptExpr::Sequence { statements, result } => {
            for statement in statements {
                changed |= strip_statement_local_tail_call_sources(statement);
            }
            changed |= strip_local_function_tail_call_sources(result);
        }
        TypeScriptExpr::MonadDo {
            dictionary,
            statements,
            result,
        } => {
            changed |= strip_local_function_tail_call_sources(dictionary);
            for statement in statements {
                changed |= strip_statement_local_tail_call_sources(statement);
            }
            changed |= strip_local_function_tail_call_sources(result);
        }
        TypeScriptExpr::Undefined
        | TypeScriptExpr::EmptyDictionary
        | TypeScriptExpr::Bigint { .. }
        | TypeScriptExpr::Number { .. }
        | TypeScriptExpr::String { .. }
        | TypeScriptExpr::Boolean { .. }
        | TypeScriptExpr::Identifier { .. }
        | TypeScriptExpr::RuntimeReference { .. }
        | TypeScriptExpr::CurriedRuntimeReference { .. } => {}
    }
    changed
}

fn strip_statement_local_tail_call_sources(statement: &mut TypeScriptStatement) -> bool {
    match statement {
        TypeScriptStatement::Effect { value } => strip_local_function_tail_call_sources(value),
        TypeScriptStatement::PureLet { initializer, .. }
        | TypeScriptStatement::Const { initializer, .. } => {
            strip_local_function_tail_call_sources(initializer)
        }
        TypeScriptStatement::LocalFunction {
            name,
            constraints,
            parameters,
            body,
            ..
        } => {
            let mut changed = false;
            if !parameters.iter().any(|parameter| parameter.name == *name) {
                let arity = parameters.len() + constraints.len();
                changed |= strip_tail_call_sources(body, name, arity);
            }
            changed |= strip_local_function_tail_call_sources(body);
            changed
        }
    }
}

fn collect_referenced_sources(
    expr: &TypeScriptExpr,
    referenced: &mut std::collections::BTreeSet<String>,
) {
    match expr {
        TypeScriptExpr::Identifier { name } => {
            if name.starts_with("$ssrg$source") {
                referenced.insert(name.clone());
            }
        }
        TypeScriptExpr::Tuple { elements } | TypeScriptExpr::Array { elements, .. } => {
            for element in elements {
                collect_referenced_sources(element, referenced);
            }
        }
        TypeScriptExpr::FieldAccess { receiver, .. }
        | TypeScriptExpr::OptionalFieldAccess { receiver, .. } => {
            collect_referenced_sources(receiver, referenced);
        }
        TypeScriptExpr::Record { items, .. } => {
            for item in items {
                collect_referenced_sources(item.value(), referenced);
            }
        }
        TypeScriptExpr::Lambda { body, .. } => {
            collect_referenced_sources(body, referenced);
        }
        TypeScriptExpr::Binary { left, right, .. } => {
            collect_referenced_sources(left, referenced);
            collect_referenced_sources(right, referenced);
        }
        TypeScriptExpr::Unary { operand, .. } => {
            collect_referenced_sources(operand, referenced);
        }
        TypeScriptExpr::Conditional {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_referenced_sources(condition, referenced);
            collect_referenced_sources(then_branch, referenced);
            collect_referenced_sources(else_branch, referenced);
        }
        TypeScriptExpr::Decision {
            scrutinee,
            branches,
            ..
        } => {
            collect_referenced_sources(scrutinee, referenced);
            for branch in branches {
                if let Some(guard) = &branch.guard {
                    collect_referenced_sources(guard, referenced);
                }
                collect_referenced_sources(&branch.value, referenced);
            }
        }
        TypeScriptExpr::Call { arguments, .. }
        | TypeScriptExpr::ForeignTaskCall { arguments, .. }
        | TypeScriptExpr::TypeApplicationCall { arguments, .. }
        | TypeScriptExpr::RuntimeCall { arguments, .. } => {
            for argument in arguments {
                collect_referenced_sources(argument, referenced);
            }
        }
        TypeScriptExpr::CheckedResult { value, .. } | TypeScriptExpr::Await { value } => {
            collect_referenced_sources(value, referenced);
        }
        TypeScriptExpr::DictionaryCall {
            dictionary,
            arguments,
            ..
        } => {
            collect_referenced_sources(dictionary, referenced);
            for argument in arguments {
                collect_referenced_sources(argument, referenced);
            }
        }
        TypeScriptExpr::Sequence { statements, result } => {
            for statement in statements {
                collect_statement_referenced_sources(statement, referenced);
            }
            collect_referenced_sources(result, referenced);
        }
        TypeScriptExpr::MonadDo {
            dictionary,
            statements,
            result,
        } => {
            collect_referenced_sources(dictionary, referenced);
            for statement in statements {
                collect_statement_referenced_sources(statement, referenced);
            }
            collect_referenced_sources(result, referenced);
        }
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

fn collect_statement_referenced_sources(
    statement: &TypeScriptStatement,
    referenced: &mut std::collections::BTreeSet<String>,
) {
    match statement {
        TypeScriptStatement::Effect { value } => collect_referenced_sources(value, referenced),
        TypeScriptStatement::PureLet { initializer, .. }
        | TypeScriptStatement::Const { initializer, .. } => {
            collect_referenced_sources(initializer, referenced);
        }
        TypeScriptStatement::LocalFunction { body, .. } => {
            collect_referenced_sources(body, referenced);
        }
    }
}

fn collect_instance_referenced_sources(
    implementation: &TypeScriptInstanceImplementation,
    referenced: &mut std::collections::BTreeSet<String>,
) {
    match implementation {
        TypeScriptInstanceImplementation::DerivedShow { variants, .. }
        | TypeScriptInstanceImplementation::DerivedStructural { variants, .. }
        | TypeScriptInstanceImplementation::DerivedJson { variants, .. } => {
            for payload in variants
                .iter()
                .filter_map(|variant| variant.payload.as_ref())
            {
                if let TypeScriptShowDictionaryReference::Expression { expression } =
                    &payload.dictionary
                {
                    collect_referenced_sources(expression, referenced);
                }
            }
        }
        TypeScriptInstanceImplementation::DerivedStructShow { fields, .. }
        | TypeScriptInstanceImplementation::DerivedStructStructural { fields, .. }
        | TypeScriptInstanceImplementation::DerivedStructJson { fields, .. } => {
            for field in fields {
                if let TypeScriptShowDictionaryReference::Expression { expression } =
                    &field.dictionary
                {
                    collect_referenced_sources(expression, referenced);
                }
            }
        }
        TypeScriptInstanceImplementation::UserDefined { methods } => {
            for method in methods {
                collect_referenced_sources(&method.body, referenced);
            }
        }
    }
}

// Start with closed value codecs whose TS representation introduces no nominal
// type imports or dictionary stages. Other recursive schemes keep their existing
// lowering until those contracts are carried through type/import planning.
fn recursive_value_annotation(ty: &TypeScriptType) -> bool {
    match ty {
        TypeScriptType::Bigint
        | TypeScriptType::Number
        | TypeScriptType::Boolean
        | TypeScriptType::String
        | TypeScriptType::Undefined
        | TypeScriptType::Never => true,
        TypeScriptType::Function { parameter, result } => {
            recursive_value_annotation(parameter) && recursive_value_annotation(result)
        }
        TypeScriptType::Tuple { elements } => elements.iter().all(recursive_value_annotation),
        TypeScriptType::Maybe { element } => recursive_value_annotation(element),
        TypeScriptType::Either { error, value } => {
            recursive_value_annotation(error) && recursive_value_annotation(value)
        }
        _ => false,
    }
}

fn lower_foreign_members(
    members: &[CoreForeignMember],
    module: &str,
    type_names: &TypeScriptTypeContext,
    foreign_opaque_names: &std::collections::BTreeSet<String>,
) -> Lowered<Vec<TypeScriptForeignMember>> {
    members
        .iter()
        .filter_map(|member| {
            let CoreForeignMember::Function {
                type_parameters,
                mode,
                call_kind,
                symbol,
                name,
                host_name,
                parameters,
                return_type,
                origin,
                ..
            } = member
            else {
                return None;
            };
            let scoped_types = type_names
                .with_parameters(type_parameters)
                .with_origin(origin);
            Some(
                (|| {
                    Ok(TypeScriptForeignMember {
                        type_parameters: type_parameters.clone(),
                        mode: *mode,
                        call_kind: *call_kind,
                        name: module_value_name(module, symbol),
                        field_name: name.clone(),
                        host_name: host_name.clone(),
                        parameters: parameters
                            .iter()
                            .cloned()
                            .map(|parameter| {
                                lower_core_parameter_to_typescript(parameter, &scoped_types, &[])
                            })
                            .collect::<Lowered<Vec<_>>>()?,
                        parameter_codecs: parameters
                            .iter()
                            .map(|parameter| {
                                foreign_codec_with_parameters(
                                    &parameter.type_ref,
                                    foreign_opaque_names,
                                    type_parameters,
                                )
                            })
                            .collect(),
                        return_type: types::type_ref_from_core_type(return_type, &scoped_types)?,
                        return_codec: foreign_codec_with_parameters(
                            return_type,
                            foreign_opaque_names,
                            type_parameters,
                        ),
                        origin: origin.clone(),
                    })
                })()
                .map_err(|error: LoweringInternalError| error.at(origin)),
            )
        })
        .collect()
}

fn lower_foreign_values(
    members: &[CoreForeignMember],
    module: &str,
    type_names: &TypeScriptTypeContext,
    foreign_opaque_names: &std::collections::BTreeSet<String>,
) -> Lowered<Vec<TypeScriptForeignValue>> {
    members
        .iter()
        .filter_map(|member| {
            let CoreForeignMember::Value {
                symbol,
                name,
                host_name,
                type_ref,
                origin,
                ..
            } = member
            else {
                return None;
            };
            let codec = foreign_codec_from_core_type(type_ref, foreign_opaque_names);
            Some(
                types::type_ref_from_core_type(type_ref, type_names)
                    .map(|type_ref| TypeScriptForeignValue {
                        name: module_value_name(module, symbol),
                        field_name: name.clone(),
                        host_name: host_name.clone(),
                        type_ref,
                        codec,
                        origin: origin.clone(),
                    })
                    .map_err(|error| error.at(origin)),
            )
        })
        .collect()
}

fn lower_foreign_namespaces(
    members: &[CoreForeignMember],
    module: &str,
    type_names: &TypeScriptTypeContext,
    foreign_opaque_names: &std::collections::BTreeSet<String>,
    top_level: bool,
) -> Lowered<Vec<TypeScriptForeignNamespace>> {
    members
        .iter()
        .filter_map(|member| {
            let CoreForeignMember::Namespace {
                symbol,
                name,
                host_name,
                members,
                origin,
            } = member
            else {
                return None;
            };
            Some(
                (|| {
                    Ok(TypeScriptForeignNamespace {
                        name: if top_level {
                            module_value_name(module, symbol)
                        } else {
                            local_name(name)
                        },
                        host_name: host_name.clone(),
                        types: members
                            .iter()
                            .filter_map(|member| lower_foreign_opaque_type(member, module))
                            .collect(),
                        members: lower_foreign_members(
                            members,
                            module,
                            type_names,
                            foreign_opaque_names,
                        )?,
                        values: lower_foreign_values(
                            members,
                            module,
                            type_names,
                            foreign_opaque_names,
                        )?,
                        namespaces: lower_foreign_namespaces(
                            members,
                            module,
                            type_names,
                            foreign_opaque_names,
                            false,
                        )?,
                        origin: origin.clone(),
                    })
                })()
                .map_err(|error: LoweringInternalError| error.at(origin)),
            )
        })
        .collect()
}

fn foreign_codec_from_core_type(
    type_ref: &crate::CoreType,
    opaque: &std::collections::BTreeSet<String>,
) -> String {
    foreign_codec_with_parameters(type_ref, opaque, &[])
}
fn foreign_codec_with_parameters(
    type_ref: &crate::CoreType,
    foreign_opaque_names: &std::collections::BTreeSet<String>,
    type_parameters: &[TypeParameter],
) -> String {
    if let crate::CoreType::Named { name, arguments } = type_ref {
        if arguments.is_empty() && type_parameters.iter().any(|p| p.name == *name) {
            return format!("__ssrg$foreign$codec${name}");
        }
    }
    match type_ref {
        crate::CoreType::Named { name, .. } if foreign_opaque_names.contains(name) => {
            "\"opaque\"".into()
        }
        crate::CoreType::ExternalNamed { canonical, .. }
            if foreign_opaque_names.contains(canonical) =>
        {
            "\"opaque\"".into()
        }
        crate::CoreType::Named { name, arguments } if arguments.is_empty() => match name.as_str() {
            name if foreign_opaque_names.contains(name) => "\"opaque\"".to_owned(),
            "Unit" => "\"unit\"".to_owned(),
            "Bool" => "\"bool\"".to_owned(),
            "Char" => "\"char\"".to_owned(),
            "String" => "\"string\"".to_owned(),
            "Int" => "\"int\"".to_owned(),
            "Float" => "\"float\"".to_owned(),
            "BigInt" => "\"bigint\"".to_owned(),
            "Js.Unknown" => "\"js-unknown\"".to_owned(),
            "Js.Object" => "\"js-object\"".to_owned(),
            "Js.Number" => "\"js-number\"".to_owned(),
            "Js.String" => "\"js-string\"".to_owned(),
            "Js.Null" => "\"js-null\"".to_owned(),
            "Js.Undefined" => "\"js-undefined\"".to_owned(),
            _ => "\"unsupported\"".to_owned(),
        },
        crate::CoreType::Named { name, arguments } if name == "Array" && arguments.len() == 1 => {
            format!(
                "{{ array: {} }}",
                foreign_codec_with_parameters(&arguments[0], foreign_opaque_names, type_parameters)
            )
        }
        crate::CoreType::Named { name, arguments }
            if matches!(
                name.as_str(),
                "Js.NullOr" | "Js.Nullable" | "Js.UndefinedOr" | "Js.Promise" | "Js.MutableArray"
            ) && arguments.len() == 1 =>
        {
            let key = match name.as_str() {
                "Js.NullOr" => "nullOr",
                "Js.Nullable" => "nullable",
                "Js.UndefinedOr" => "undefinedOr",
                "Js.Promise" => "promise",
                "Js.MutableArray" => "mutableArray",
                // The enclosing guard accepts exactly the five unary host types.
                _ => unreachable!(),
            };
            format!(
                "{{ {key}: {} }}",
                foreign_codec_with_parameters(&arguments[0], foreign_opaque_names, type_parameters)
            )
        }
        crate::CoreType::Named { name, arguments }
            if name == "Js.Callback" && arguments.len() == 2 =>
        {
            "{ rawCallback: true }".to_owned()
        }
        crate::CoreType::ExternalNamed {
            name, canonical, ..
        } if name == "Bytes" || canonical == "std/bytes::Bytes" => "\"bytes\"".to_owned(),
        crate::CoreType::ExternalNamed {
            name, canonical, ..
        } if name == "BigInt" || canonical == "std/big-int::BigInt" => "\"bigint\"".to_owned(),
        crate::CoreType::ExternalNamed {
            canonical,
            arguments,
            ..
        } if canonical == "std/decimal::Decimal" && arguments.is_empty() => {
            "\"decimal\"".to_owned()
        }
        crate::CoreType::ExternalNamed {
            canonical,
            arguments,
            ..
        } if canonical == "std/prelude::Js.Unknown" && arguments.is_empty() => {
            "\"js-unknown\"".to_owned()
        }
        crate::CoreType::ExternalNamed {
            canonical,
            arguments,
            ..
        } if arguments.is_empty() => match canonical.as_str() {
            "std/prelude::Js.Object" => "\"js-object\"".to_owned(),
            "std/prelude::Js.Number" => "\"js-number\"".to_owned(),
            "std/prelude::Js.String" => "\"js-string\"".to_owned(),
            "std/prelude::Js.Null" => "\"js-null\"".to_owned(),
            "std/prelude::Js.Undefined" => "\"js-undefined\"".to_owned(),
            _ => "\"unsupported\"".to_owned(),
        },
        crate::CoreType::ExternalNamed {
            canonical,
            arguments,
            ..
        } if matches!(
            canonical.as_str(),
            "std/prelude::Js.NullOr"
                | "std/prelude::Js.Nullable"
                | "std/prelude::Js.UndefinedOr"
                | "std/prelude::Js.Promise"
                | "std/prelude::Js.MutableArray"
        ) && arguments.len() == 1 =>
        {
            let key = match canonical.as_str() {
                "std/prelude::Js.NullOr" => "nullOr",
                "std/prelude::Js.Nullable" => "nullable",
                "std/prelude::Js.UndefinedOr" => "undefinedOr",
                "std/prelude::Js.Promise" => "promise",
                "std/prelude::Js.MutableArray" => "mutableArray",
                // The enclosing guard accepts exactly the five unary host types.
                _ => unreachable!(),
            };
            format!(
                "{{ {key}: {} }}",
                foreign_codec_with_parameters(&arguments[0], foreign_opaque_names, type_parameters)
            )
        }
        crate::CoreType::ExternalNamed {
            canonical,
            arguments,
            ..
        } if canonical == "std/prelude::Js.Callback" && arguments.len() == 2 => {
            "{ rawCallback: true }".to_owned()
        }
        crate::CoreType::Function { .. } => {
            let (parameters, result) = foreign_callback_signature(type_ref);
            format!(
                "{{ callback: {{ parameters: [{}], result: {} }} }}",
                parameters
                    .iter()
                    .map(|parameter| {
                        foreign_codec_with_parameters(
                            parameter,
                            foreign_opaque_names,
                            type_parameters,
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
                foreign_codec_with_parameters(result, foreign_opaque_names, type_parameters)
            )
        }
        crate::CoreType::Tuple { elements } => format!(
            "{{ tuple: [{}] }}",
            elements
                .iter()
                .map(|element| foreign_codec_with_parameters(
                    element,
                    foreign_opaque_names,
                    type_parameters
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        crate::CoreType::Record { fields, .. } => format!(
            "{{ record: {{ {} }} }}",
            fields
                .iter()
                .map(|field| {
                    let codec = foreign_codec_with_parameters(
                        &field.type_ref,
                        foreign_opaque_names,
                        type_parameters,
                    );
                    let codec = if field.optional {
                        format!("{{ optional: {codec} }}")
                    } else {
                        codec
                    };
                    format!("{:?}: {codec}", field.name)
                })
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => "\"unsupported\"".to_owned(),
    }
}

fn foreign_opaque_type_names(
    modules: &[crate::CoreForeignModule],
) -> std::collections::BTreeSet<String> {
    fn collect(members: &[CoreForeignMember], names: &mut std::collections::BTreeSet<String>) {
        for member in members {
            match member {
                CoreForeignMember::OpaqueType { name, symbol, .. } => {
                    names.insert(name.clone());
                    names.insert(symbol.clone());
                }
                CoreForeignMember::Namespace { members, .. } => collect(members, names),
                CoreForeignMember::Function { .. } | CoreForeignMember::Value { .. } => {}
            }
        }
    }

    let mut names = std::collections::BTreeSet::new();
    for module in modules {
        collect(&module.members, &mut names);
    }
    names
}

fn collect_foreign_task_markers(
    module_name: &str,
    modules: &[CoreForeignModule],
    names: &mut BTreeMap<String, String>,
) {
    fn collect(
        module_name: &str,
        members: &[CoreForeignMember],
        names: &mut BTreeMap<String, String>,
    ) {
        for member in members {
            match member {
                CoreForeignMember::Function { mode, symbol, .. }
                    if *mode == seseragi_syntax::ForeignCallMode::Task =>
                {
                    names.insert(
                        format!(
                            "__ssrg$foreign$task:{}",
                            module_value_name(module_name, symbol)
                        ),
                        String::new(),
                    );
                }
                CoreForeignMember::Namespace { members, .. } => {
                    collect(module_name, members, names)
                }
                CoreForeignMember::Function { .. }
                | CoreForeignMember::Value { .. }
                | CoreForeignMember::OpaqueType { .. } => {}
            }
        }
    }

    for module in modules {
        collect(module_name, &module.members, names);
    }
}

fn diagnostic_module_name(module: &str) -> String {
    let (package, path) = module.split_once("::").unwrap_or((module, "main"));
    let package = package.split_once('@').map_or(package, |(name, _)| name);
    format!("{package}/{path}")
}

fn lower_foreign_opaque_type(
    member: &CoreForeignMember,
    module: &str,
) -> Option<TypeScriptForeignOpaqueType> {
    let CoreForeignMember::OpaqueType {
        type_parameters,
        symbol,
        name,
        origin,
    } = member
    else {
        return None;
    };
    let local = module_value_name(module, symbol);
    Some(TypeScriptForeignOpaqueType {
        type_parameters: type_parameters.clone(),
        brand: format!("__ssrg$foreign$brand${}", local_name(name)),
        name: local,
        origin: origin.clone(),
    })
}

fn foreign_callback_signature(
    type_ref: &crate::CoreType,
) -> (Vec<&crate::CoreType>, &crate::CoreType) {
    let mut parameters = Vec::new();
    let mut current = type_ref;
    while let crate::CoreType::Function { parameter, result } = current {
        parameters.push(parameter.as_ref());
        current = result.as_ref();
    }
    (parameters, current)
}

pub(super) fn push_unique(values: &mut Vec<String>, value: &str) {
    if !values.iter().any(|existing| existing == value) {
        values.push(value.to_owned());
    }
}

pub(super) fn push_import_unique(imports: &mut Vec<TypeScriptImport>, import: TypeScriptImport) {
    if !imports
        .iter()
        .any(|existing| existing.feature == import.feature && existing.local == import.local)
    {
        imports.push(import);
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

fn default_runtime_edge() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_decimal_foreign_codecs_by_canonical_type() {
        let foreign_opaque_names = std::collections::BTreeSet::from(["Decimal".to_owned()]);
        let local_opaque = crate::CoreType::Named {
            name: "Decimal".to_owned(),
            arguments: Vec::new(),
        };
        let unrelated_external = crate::CoreType::ExternalNamed {
            name: "Decimal".to_owned(),
            canonical: "app/money::Decimal".to_owned(),
            arguments: Vec::new(),
        };
        let aliased_standard = crate::CoreType::ExternalNamed {
            name: "Money".to_owned(),
            canonical: "std/decimal::Decimal".to_owned(),
            arguments: Vec::new(),
        };

        assert_eq!(
            foreign_codec_from_core_type(&local_opaque, &foreign_opaque_names),
            "\"opaque\""
        );
        assert_eq!(
            foreign_codec_from_core_type(&unrelated_external, &std::collections::BTreeSet::new()),
            "\"unsupported\""
        );
        assert_eq!(
            foreign_codec_from_core_type(&aliased_standard, &std::collections::BTreeSet::new()),
            "\"decimal\""
        );
    }
}
