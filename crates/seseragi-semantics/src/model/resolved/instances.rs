use serde::{Deserialize, Serialize};
use seseragi_syntax::{
    ByteSpan, InterfaceConstraint, InterfaceInstance, InterfaceType, TypeParameter,
};
use std::ops::Deref;
use std::sync::Arc;

/// Instance evidence that a dependency provides. It shares the instance with
/// the interface it came from, and with every module that receives it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(into = "Record", from = "Record")]
pub struct ResolvedDependencyInstance(Arc<InterfaceInstance>);

impl ResolvedDependencyInstance {
    /// `None` when the instance lacks one of its identities.
    pub(crate) fn new(instance: Arc<InterfaceInstance>) -> Option<Self> {
        (instance.identity.is_some()
            && instance.provider_module.is_some()
            && instance.trait_identity.is_some()
            && !instance.argument_identities.is_empty())
        .then_some(Self(instance))
    }

    pub fn identity(&self) -> &str {
        self.0.identity.as_deref().expect("checked when built")
    }

    pub fn provider_module(&self) -> &str {
        self.0
            .provider_module
            .as_deref()
            .expect("checked when built")
    }

    pub fn trait_identity(&self) -> &str {
        self.0
            .trait_identity
            .as_deref()
            .expect("checked when built")
    }

    pub(crate) fn shared(&self) -> &Arc<InterfaceInstance> {
        &self.0
    }
}

impl Deref for ResolvedDependencyInstance {
    type Target = InterfaceInstance;

    fn deref(&self) -> &InterfaceInstance {
        &self.0
    }
}

/// The form in artifacts, where every identity is present.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    identity: String,
    provider_module: String,
    trait_identity: String,
    #[serde(rename = "trait")]
    trait_name: String,
    argument_identities: Vec<String>,
    type_identity: Option<String>,
    type_parameters: Vec<TypeParameter>,
    head: InterfaceType,
    constraints: Vec<InterfaceConstraint>,
    origin: ByteSpan,
}

impl From<ResolvedDependencyInstance> for Record {
    fn from(instance: ResolvedDependencyInstance) -> Self {
        Self {
            identity: instance.identity().to_owned(),
            provider_module: instance.provider_module().to_owned(),
            trait_identity: instance.trait_identity().to_owned(),
            trait_name: instance.trait_name.clone(),
            argument_identities: instance.argument_identities.clone(),
            type_identity: instance.type_identity.clone(),
            type_parameters: instance.type_parameters.clone(),
            head: instance.head.clone(),
            constraints: instance.constraints.clone(),
            origin: instance.origin,
        }
    }
}

impl From<Record> for ResolvedDependencyInstance {
    fn from(record: Record) -> Self {
        Self(Arc::new(InterfaceInstance {
            identity: Some(record.identity),
            provider_module: Some(record.provider_module),
            trait_identity: Some(record.trait_identity),
            argument_identities: record.argument_identities,
            type_identity: record.type_identity,
            trait_name: record.trait_name,
            type_parameters: record.type_parameters,
            head: record.head,
            constraints: record.constraints,
            origin: record.origin,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_instance_is_shared_and_keeps_its_form_in_artifacts() {
        let artifact = json!({
            "identity": "std/prelude::Show<app::Id>",
            "providerModule": "app",
            "traitIdentity": "std/prelude::Show",
            "trait": "Show",
            "argumentIdentities": ["app::Id"],
            "typeIdentity": null,
            "typeParameters": [],
            "head": {
                "kind": "apply",
                "constructor": "Show",
                "arguments": [{ "kind": "named", "name": "Id", "arguments": [] }]
            },
            "constraints": [],
            "origin": { "start": 1, "end": 2 }
        });
        let instance: ResolvedDependencyInstance =
            serde_json::from_value(artifact.clone()).unwrap();
        assert_eq!(serde_json::to_value(&instance).unwrap(), artifact);

        let received = ResolvedDependencyInstance::new(Arc::clone(instance.shared())).unwrap();
        assert!(Arc::ptr_eq(received.shared(), instance.shared()));

        let mut unresolved = InterfaceInstance::clone(&instance);
        unresolved.provider_module = None;
        assert!(ResolvedDependencyInstance::new(Arc::new(unresolved)).is_none());
    }
}
