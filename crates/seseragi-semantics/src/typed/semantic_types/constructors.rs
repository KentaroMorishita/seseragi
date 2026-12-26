use crate::{ResolvedModule, ResolvedSymbol, SymbolId, SymbolKind, SymbolNamespace, TypedType};
use std::collections::{BTreeMap, BTreeSet};

use super::substitution::substitute_type_parameters;
use super::{
    SemanticConstructorSignature, SemanticStructField, SemanticTypeCatalog, SemanticTypeKey,
    SemanticValueType, SemanticVariant,
};

/// The name that the open type parameter `name` takes where a function or an
/// instance declares a type parameter of the same name.
pub(crate) fn open_parameter_name(name: &str, number: usize) -> String {
    format!("Open{number}{name}")
}

/// Whether `symbol` is a type that the module declares or imports.
pub(crate) fn is_module_type(symbol: &ResolvedSymbol) -> bool {
    symbol.namespace == SymbolNamespace::Type
        && !matches!(symbol.kind, SymbolKind::TypeParameter | SymbolKind::Prelude)
}

/// The declared name behind one that `open_parameter_name` made up.
pub(crate) fn declared_parameter_name(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("Open")?;
    let declared = rest.trim_start_matches(|digit: char| digit.is_ascii_digit());
    (declared.len() < rest.len() && !declared.is_empty()).then_some(declared)
}

impl SemanticTypeCatalog {
    /// Gives the type parameters of `adts` and `structs` other names than the
    /// type parameters in scope of the module's functions and instances, and
    /// than the types of the module.
    ///
    /// The type of a value such as `Nothing` keeps the parameters that nothing
    /// has fixed yet. Such a type is also read by its names, so the `A` of
    /// `Maybe<A>` would mean the `A` of the function around the value, or a
    /// type that the module calls `A`.
    pub(super) fn separate_parameter_names(&mut self, resolved: &ResolvedModule) {
        let scoped: BTreeSet<_> = resolved
            .symbols
            .iter()
            .filter(|symbol| {
                is_module_type(symbol)
                    || symbol.kind == SymbolKind::TypeParameter
                        && symbol.canonical.is_none()
                        && !self.declared_parameters.contains(&symbol.id)
            })
            .map(|symbol| symbol.spelling.as_str())
            .collect();
        if scoped.is_empty() {
            return;
        }
        // An imported type has no symbols for its own type parameters.
        let used: BTreeSet<_> = resolved
            .symbols
            .iter()
            .map(|symbol| &symbol.spelling)
            .chain(self.adts.values().flat_map(|adt| &adt.type_parameter_names))
            .chain(
                self.structs
                    .values()
                    .flat_map(|structure| &structure.type_parameter_names),
            )
            .cloned()
            .collect();
        let rename = |parameters: &[SymbolId], names: &mut Vec<String>| {
            let mut renamed = BTreeMap::new();
            for (parameter, name) in parameters.iter().zip(names) {
                if !scoped.contains(name.as_str()) {
                    continue;
                }
                let separate = (1..)
                    .map(|number| open_parameter_name(name, number))
                    .find(|name| !used.contains(name))
                    .expect("an unused name");
                *name = separate.clone();
                renamed.insert(
                    *parameter,
                    SemanticValueType {
                        type_ref: TypedType::Named {
                            name: separate,
                            arguments: Vec::new(),
                        },
                        key: SemanticTypeKey::TypeParameter(*parameter),
                    },
                );
            }
            renamed
        };
        for adt in self.adts.values_mut() {
            let renamed = rename(&adt.type_parameters, &mut adt.type_parameter_names);
            for payload in adt
                .variants
                .iter_mut()
                .filter_map(|variant| variant.payload.as_mut())
            {
                *payload = substitute_type_parameters(payload, &renamed);
            }
        }
        for structure in self.structs.values_mut() {
            let renamed = rename(
                &structure.type_parameters,
                &mut structure.type_parameter_names,
            );
            for field in &mut structure.fields {
                field.type_ref = substitute_type_parameters(&field.type_ref, &renamed);
            }
        }
    }

    pub(crate) fn constructor(
        &self,
        constructor: SymbolId,
    ) -> Option<(SymbolId, &SemanticVariant)> {
        let owner = self.constructors.get(&constructor).copied()?;
        let variant = self
            .adts
            .get(&owner)?
            .variants
            .iter()
            .find(|variant| variant.constructor == constructor)?;
        Some((owner, variant))
    }

    pub(crate) fn constructor_signatures(
        &self,
    ) -> impl Iterator<Item = (SymbolId, SemanticConstructorSignature)> + '_ {
        self.constructors.keys().filter_map(|constructor| {
            self.constructor_signature(*constructor)
                .map(|signature| (*constructor, signature))
        })
    }

    pub(crate) fn instantiate_payload(
        &self,
        owner: SymbolId,
        arguments: &[SemanticValueType],
        payload: &SemanticValueType,
    ) -> SemanticValueType {
        let substitutions = self
            .adts
            .get(&owner)
            .into_iter()
            .flat_map(|adt| adt.type_parameters.iter())
            .copied()
            .zip(arguments.iter().cloned())
            .collect::<BTreeMap<_, _>>();
        substitute_type_parameters(payload, &substitutions)
    }

    pub(crate) fn instantiate_struct_fields(
        &self,
        owner: SymbolId,
        arguments: &[SemanticValueType],
    ) -> Option<Vec<SemanticStructField>> {
        let struct_type = self.structs.get(&owner)?;
        let substitutions = struct_type
            .type_parameters
            .iter()
            .copied()
            .zip(arguments.iter().cloned())
            .collect::<BTreeMap<_, _>>();
        Some(
            struct_type
                .fields
                .iter()
                .map(|field| SemanticStructField {
                    name: field.name.clone(),
                    type_ref: substitute_type_parameters(&field.type_ref, &substitutions),
                })
                .collect(),
        )
    }

    fn constructor_signature(&self, constructor: SymbolId) -> Option<SemanticConstructorSignature> {
        let (owner, variant) = self.constructor(constructor)?;
        let adt = self.adts.get(&owner)?;
        Some(SemanticConstructorSignature {
            symbol: variant.canonical.clone(),
            type_parameters: adt.type_parameter_names.clone(),
            parameters: variant.payload.clone().into_iter().collect(),
            result: self.polymorphic_adt_value(owner)?,
        })
    }

    /// The type that a constructor of `owner` gives, with its own parameters.
    pub(crate) fn constructed_type(&self, owner: SymbolId) -> Option<SemanticValueType> {
        self.polymorphic_adt_value(owner)
    }

    fn polymorphic_adt_value(&self, owner: SymbolId) -> Option<SemanticValueType> {
        let adt = self.adts.get(&owner)?;
        let arguments = adt
            .type_parameters
            .iter()
            .zip(&adt.type_parameter_names)
            .map(|(parameter, name)| SemanticValueType {
                type_ref: TypedType::Named {
                    name: name.clone(),
                    arguments: Vec::new(),
                },
                key: SemanticTypeKey::TypeParameter(*parameter),
            })
            .collect::<Vec<_>>();
        let type_arguments = arguments
            .iter()
            .map(|argument| argument.type_ref.clone())
            .collect();
        // Imported opaque ADT annotations retain canonical identity. Constructors
        // must retain it too, including inside a curried callback's result type.
        let type_ref = match &adt.external_canonical {
            Some(canonical) => TypedType::ExternalNamed {
                name: adt.name.clone(),
                canonical: canonical.clone(),
                arguments: type_arguments,
            },
            None => TypedType::Named {
                name: adt.name.clone(),
                arguments: type_arguments,
            },
        };
        Some(SemanticValueType {
            type_ref,
            key: SemanticTypeKey::Adt { owner, arguments },
        })
    }
}
