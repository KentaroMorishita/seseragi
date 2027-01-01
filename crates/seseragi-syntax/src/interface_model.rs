use crate::surface::{ByteSpan, TypeParameter, Visibility};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleInterface {
    pub schema: u32,
    pub module: String,
    pub source: String,
    pub dependencies: Vec<InterfaceDependency>,
    pub exports: Vec<InterfaceExport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub namespace_deprecations: Vec<InterfaceNamespaceDeprecation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operator_deprecations: Vec<InterfaceOperatorDeprecation>,
    pub operators: Vec<InterfaceOperator>,
    /// A module passes on the instances of every module before it, so they are
    /// shared instead of copied.
    pub instances: Vec<Arc<InterfaceInstance>>,
}

/// Namespace authoring metadata is separate from value/type exports. Member
/// identities are fixed by the declaration producer, not reconstructed from
/// consumer-side display names.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InterfaceNamespaceDeprecation {
    pub symbol: String,
    pub name: String,
    pub declaration: ByteSpan,
    pub name_span: ByteSpan,
    pub deprecation: crate::Deprecation,
    pub members: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publication: Option<ByteSpan>,
}

/// Authoring metadata for a source implementation, indexed by the final
/// dictionary identity and canonical method contract. It does not modify the
/// instance/evidence representation or the global trait method's metadata.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InterfaceOperatorDeprecation {
    pub instance: String,
    pub provider_module: String,
    pub trait_identity: String,
    pub method: String,
    pub spelling: String,
    pub declaration: ByteSpan,
    pub name_span: ByteSpan,
    pub deprecation: crate::Deprecation,
}

impl InterfaceOperatorDeprecation {
    pub fn symbol(&self) -> String {
        format!(
            "{}::implementation({})::{}",
            self.provider_module, self.instance, self.method
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InterfaceDependency {
    pub specifier: String,
    pub module: String,
    pub origin: ByteSpan,
    pub imports: Vec<InterfaceImport>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InterfaceImport {
    pub namespace: String,
    pub name: String,
    pub symbol: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_name: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InterfaceExport {
    pub symbol: String,
    pub namespace: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deprecation: Option<crate::Deprecation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub constructor_of: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_arity: Option<usize>,
    pub visibility: Visibility,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub declaration_kind: Option<String>,
    pub declaration: ByteSpan,
    pub scheme: InterfaceScheme,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub methods: Vec<InterfaceMethod>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub representation: Option<InterfaceType>,
    /// The indexes of the type parameters that the declaration uses as the
    /// environment of an `Effect` or a `Stream`. Other modules cannot work them
    /// out from an opaque type. Shallow syntax interfaces leave this empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub environment_parameters: Vec<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InterfaceMethod {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deprecation: Option<crate::Deprecation>,
    pub scheme: InterfaceScheme,
    pub origin: ByteSpan,
    /// The same as `InterfaceExport::environment_parameters`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub environment_parameters: Vec<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InterfaceScheme {
    pub type_parameters: Vec<TypeParameter>,
    pub constraints: Vec<InterfaceConstraint>,
    #[serde(rename = "type")]
    pub type_ref: InterfaceType,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InterfaceConstraint {
    pub name: String,
    /// Canonical trait identity is attached by the final typed interface.
    /// Shallow syntax interfaces leave it absent because name resolution has
    /// not run yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trait_identity: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arguments: Vec<InterfaceType>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum InterfaceType {
    TypeFunction {
        parameter_kinds: Vec<u32>,
        body: Box<InterfaceType>,
    },
    TypeFunctionParameter {
        depth: u32,
        index: u32,
    },
    Named {
        name: String,
        arguments: Vec<InterfaceType>,
    },
    /// A nominal type occurrence whose owner was fixed by a final typed
    /// interface. Shallow syntax interfaces never synthesize this variant.
    ExternalNamed {
        name: String,
        canonical: String,
        provider_module: String,
        provider_export: String,
        arguments: Vec<InterfaceType>,
    },
    Hole,
    TypeConstructor {
        name: String,
        arity: u32,
    },
    Function {
        parameter: Box<InterfaceType>,
        result: Box<InterfaceType>,
    },
    Apply {
        constructor: String,
        arguments: Vec<InterfaceType>,
    },
    Record {
        closed: bool,
        fields: Vec<InterfaceRecordField>,
    },
    Tuple {
        elements: Vec<InterfaceType>,
    },
    RequirementMerge {
        operands: Vec<InterfaceType>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InterfaceRecordField {
    pub name: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub optional: bool,
    #[serde(rename = "type")]
    pub type_ref: InterfaceType,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InterfaceOperator {
    pub symbol: String,
    pub spelling: String,
    pub fixity: String,
    pub precedence: u32,
    pub origin: ByteSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InterfaceInstance {
    /// A canonical semantic identity is available after typing has selected
    /// concrete evidence. Shallow syntax interfaces intentionally leave this
    /// absent because they cannot resolve every type in an instance head.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    /// Structured provenance is present on final typed interfaces. Keeping it
    /// separate from `identity` avoids parsing canonical identities or type
    /// spellings while transporting transitive evidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_module: Option<String>,
    /// Canonical identity of the trait declaration. This is separate from the
    /// source spelling so two modules may export same-named traits without
    /// collapsing their instance sets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trait_identity: Option<String>,
    /// Ordered canonical identities of the instance head arguments. Keeping
    /// this structural avoids parsing the display-oriented `identity` string
    /// when an imported dictionary is selected.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub argument_identities: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_identity: Option<String>,
    #[serde(rename = "trait")]
    pub trait_name: String,
    pub type_parameters: Vec<TypeParameter>,
    pub head: InterfaceType,
    pub constraints: Vec<InterfaceConstraint>,
    pub origin: ByteSpan,
}

fn is_false(value: &bool) -> bool {
    !*value
}
