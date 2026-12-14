use crate::{ExternalTypeBinding, ResolvedModule, SymbolId, TypedRecordField, TypedType};
use seseragi_syntax::InterfaceType;
use std::collections::{BTreeMap, BTreeSet};

use super::super::semantic_types::{SemanticTypeKey, SemanticValueType};
use super::super::type_ref::typed_type_from_interface_type;

pub(super) struct ImportedTypeContext {
    // Keep the checked intrinsic owner where localizing to the unqualified Unit
    // spelling would reinterpret it as the caller's source nominal.
    canonical_unit: bool,
    // Likewise keep the Prelude Never owner when the caller has its own
    // type spelled Never.
    canonical_never: bool,
    names: BTreeMap<(String, String), String>,
    canonical_names: BTreeMap<String, String>,
    owners: BTreeMap<(String, String), SymbolId>,
    canonical_owners: BTreeMap<String, SymbolId>,
    prelude_owners: BTreeMap<(String, usize), SymbolId>,
    struct_owners: BTreeSet<SymbolId>,
    primitive_named_parameters: BTreeMap<String, SymbolId>,
}

impl ImportedTypeContext {
    pub(super) fn new(resolved: &ResolvedModule) -> Self {
        let names = resolved
            .imports
            .iter()
            .filter(|import| import.in_scope && import.export.namespace == "type")
            .map(|import| {
                (
                    (import.module.clone(), import.export.name.clone()),
                    import.local_name.clone(),
                )
            })
            .collect();
        let owners = resolved
            .imports
            .iter()
            .filter(|import| {
                import.export.namespace == "type"
                    && !crate::prelude::is_external_nominal_type(&import.export.symbol)
                    && matches!(
                        import.export.declaration_kind.as_deref(),
                        Some("type" | "opaque-type" | "newtype" | "struct" | "opaque-struct")
                    )
            })
            .map(|import| {
                (
                    (import.module.clone(), import.export.name.clone()),
                    import.symbol,
                )
            })
            .collect();
        let canonical_names = resolved
            .imports
            .iter()
            .filter(|import| import.export.namespace == "type")
            .map(|import| (import.export.symbol.clone(), import.local_name.clone()))
            .collect();
        let canonical_owners = resolved
            .imports
            .iter()
            .filter(|import| {
                import.export.namespace == "type"
                    && !crate::prelude::is_external_nominal_type(&import.export.symbol)
            })
            .map(|import| (import.export.symbol.clone(), import.symbol))
            .collect();
        // Public aliases can contain an implicit Prelude sum without an
        // explicit import binding. Keep its registered canonical owner so
        // inference through a callable alias can retain the selected child.
        let prelude_owners = crate::prelude::SUM_TYPES
            .iter()
            .filter_map(|contract| {
                let owner = resolved.symbols.iter().find(|symbol| {
                    symbol.kind == crate::SymbolKind::Type
                        && symbol.canonical.as_deref() == Some(contract.canonical)
                })?;
                Some((
                    (contract.name.to_owned(), contract.type_parameters.len()),
                    owner.id,
                ))
            })
            .collect();
        let struct_owners = resolved
            .imports
            .iter()
            .filter(|import| {
                import.export.namespace == "type"
                    && matches!(
                        import.export.declaration_kind.as_deref(),
                        Some("struct" | "opaque-struct")
                    )
            })
            .map(|import| import.symbol)
            .collect();
        Self {
            canonical_unit: matches!(
                super::implicit_unit_value_type(resolved).type_ref,
                TypedType::ExternalNamed { .. }
            ) || resolved.symbols.iter().any(|symbol| {
                matches!(
                    symbol.kind,
                    crate::SymbolKind::Type | crate::SymbolKind::TypeParameter
                ) && symbol.spelling == "Unit"
                    && symbol.canonical.as_deref() != Some("std/prelude::Unit")
            }),
            canonical_never: super::never_is_shadowed(resolved),
            names,
            canonical_names,
            owners,
            canonical_owners,
            prelude_owners,
            struct_owners,
            primitive_named_parameters: super::super::semantic_types::primitive_named_parameters(
                resolved,
            ),
        }
    }

    /// The type that `module` exports, as this module names it. A primitive name
    /// in it means the builtin type, whatever the parameters of this module are
    /// called.
    pub(super) fn semantic_value(
        &self,
        type_ref: InterfaceType,
        module: &str,
        type_parameters: &BTreeSet<String>,
        bindings: &[ExternalTypeBinding],
    ) -> Option<SemanticValueType> {
        let mut value = self.localized_value(type_ref, module, type_parameters, bindings)?;
        super::super::surface_expr::own_primitives(
            &mut value.type_ref,
            &mut value.key,
            &self.primitive_named_parameters,
        );
        Some(value)
    }

    fn localized_value(
        &self,
        type_ref: InterfaceType,
        module: &str,
        type_parameters: &BTreeSet<String>,
        bindings: &[ExternalTypeBinding],
    ) -> Option<SemanticValueType> {
        let key = self.semantic_key(&type_ref, module, type_parameters, bindings)?;
        let type_ref = typed_type_from_interface_type(type_ref)?;
        Some(SemanticValueType {
            type_ref: self.localize(type_ref, module, type_parameters, bindings),
            key,
        })
    }

    fn localize(
        &self,
        type_ref: TypedType,
        module: &str,
        type_parameters: &BTreeSet<String>,
        bindings: &[ExternalTypeBinding],
    ) -> TypedType {
        match type_ref {
            // A checked constructor body is closed over canonical owners and
            // scoped indices. Ordinary import localization must not turn its
            // intrinsic leaves back into consumer-local display names.
            TypedType::TypeFunction { .. } => type_ref,
            TypedType::TypeFunctionParameter { .. } => type_ref,
            TypedType::Named { name, arguments } => {
                let localized_name = if type_parameters.contains(&name) {
                    name.clone()
                } else {
                    self.names
                        .get(&(module.to_owned(), name.clone()))
                        .cloned()
                        .unwrap_or_else(|| name.clone())
                };
                let arguments = arguments
                    .into_iter()
                    .map(|argument| self.localize(argument, module, type_parameters, bindings))
                    .collect();
                // An explicitly quantified slot wins over the binding table.
                // That table can also contain anonymous Prelude Unit from a
                // different position in this same callable's contract.
                if type_parameters.contains(&name) {
                    return TypedType::Named { name, arguments };
                }
                match bindings.iter().find(|binding| binding.spelling == name) {
                    Some(binding)
                        if name == "Unit"
                            && binding.canonical == "std/prelude::Unit"
                            && arguments.is_empty()
                            && !self.canonical_unit =>
                    {
                        TypedType::Named { name, arguments }
                    }
                    Some(binding) => TypedType::ExternalNamed {
                        name: localized_name,
                        canonical: binding.canonical.clone(),
                        arguments,
                    },
                    // Implicit Prelude types need no import binding. Keep
                    // Unit's owner when explicit instantiation could otherwise
                    // resolve its spelling in the caller's nominal scope.
                    None if name == "Unit"
                        && arguments.is_empty()
                        && self.canonical_unit
                        && !self.owners.contains_key(&(module.to_owned(), name.clone())) =>
                    {
                        super::canonical_unit_value_type().type_ref
                    }
                    None if name == "Never"
                        && arguments.is_empty()
                        && self.canonical_never
                        && !self.owners.contains_key(&(module.to_owned(), name.clone())) =>
                    {
                        super::canonical_never_type()
                    }
                    None => TypedType::Named {
                        name: localized_name,
                        arguments,
                    },
                }
            }
            TypedType::ExternalNamed {
                name,
                canonical,
                arguments,
            } if (self.canonical_unit || type_parameters.contains("Unit"))
                && name == "Unit"
                && canonical == "std/prelude::Unit"
                && arguments.is_empty() =>
            {
                TypedType::ExternalNamed {
                    name,
                    canonical,
                    arguments,
                }
            }
            // The consumer spells the Prelude `Never` plainly unless its own
            // scope shadows that spelling.
            TypedType::ExternalNamed {
                name,
                canonical,
                arguments,
            } if name == "Never"
                && canonical == "std/prelude::Never"
                && arguments.is_empty()
                && !self.canonical_never
                && !type_parameters.contains("Never") =>
            {
                TypedType::Named { name, arguments }
            }
            TypedType::ExternalNamed {
                name,
                canonical,
                arguments,
            } if canonical == format!("std/prelude::{name}")
                && ((matches!(
                    name.as_str(),
                    "Unit" | "Bool" | "Int" | "Float" | "Char" | "String"
                ) && arguments.is_empty())
                    || (matches!(name.as_str(), "Array" | "List") && arguments.len() == 1)) =>
            {
                TypedType::Named {
                    name,
                    arguments: arguments
                        .into_iter()
                        .map(|argument| self.localize(argument, module, type_parameters, bindings))
                        .collect(),
                }
            }
            TypedType::ExternalNamed {
                name,
                canonical,
                arguments,
            } => TypedType::ExternalNamed {
                name: self
                    .canonical_names
                    .get(&canonical)
                    .cloned()
                    .unwrap_or(name),
                canonical,
                arguments: arguments
                    .into_iter()
                    .map(|argument| self.localize(argument, module, type_parameters, bindings))
                    .collect(),
            },
            TypedType::Record { closed, fields } => TypedType::Record {
                closed,
                fields: fields
                    .into_iter()
                    .map(|field| TypedRecordField {
                        name: field.name,
                        optional: field.optional,
                        type_ref: self.localize(field.type_ref, module, type_parameters, bindings),
                    })
                    .collect(),
            },
            TypedType::Tuple { elements } => TypedType::Tuple {
                elements: elements
                    .into_iter()
                    .map(|element| self.localize(element, module, type_parameters, bindings))
                    .collect(),
            },
            TypedType::Function { parameter, result } => TypedType::Function {
                parameter: Box::new(self.localize(*parameter, module, type_parameters, bindings)),
                result: Box::new(self.localize(*result, module, type_parameters, bindings)),
            },
            TypedType::RequirementMerge { operands } => {
                crate::typed::type_ref::normalize_requirement_merge(
                    operands
                        .into_iter()
                        .map(|operand| self.localize(operand, module, type_parameters, bindings))
                        .collect(),
                )
            }
            TypedType::Hole => TypedType::Hole,
        }
    }

    fn type_function_value(&self, type_ref: &InterfaceType) -> Option<SemanticValueType> {
        let type_value = crate::typed::type_ref::typed_type_from_interface_type(type_ref.clone())?;
        let key = match type_ref {
            InterfaceType::ExternalNamed {
                canonical,
                arguments,
                ..
            } => {
                let arguments = arguments
                    .iter()
                    .map(|argument| self.type_function_value(argument))
                    .collect::<Option<Vec<_>>>()?;
                match self.canonical_owners.get(canonical) {
                    Some(owner) => self.owner_key(*owner, arguments),
                    None => SemanticTypeKey::ExternalNominal {
                        canonical: canonical.clone(),
                        arguments,
                    },
                }
            }
            InterfaceType::TypeFunctionParameter { .. } => SemanticTypeKey::Other,
            InterfaceType::TypeFunction {
                parameter_kinds,
                body,
            } => SemanticTypeKey::TypeFunction {
                parameter_kinds: parameter_kinds.clone(),
                body: Box::new(self.type_function_value(body)?),
            },
            InterfaceType::Function { parameter, result } => SemanticTypeKey::Function {
                parameter: Box::new(self.type_function_value(parameter)?),
                result: Box::new(self.type_function_value(result)?),
            },
            InterfaceType::Tuple { elements } => SemanticTypeKey::Tuple(
                elements
                    .iter()
                    .map(|element| self.type_function_value(element).map(|value| value.key))
                    .collect::<Option<_>>()?,
            ),
            InterfaceType::Record { fields, .. } => SemanticTypeKey::Record(
                fields
                    .iter()
                    .map(|field| {
                        Some((
                            field.name.clone(),
                            self.type_function_value(&field.type_ref)?,
                        ))
                    })
                    .collect::<Option<_>>()?,
            ),
            // No free display-name binder or inference hole is accepted as a
            // captured constructor body at an imported semantic boundary.
            _ => return None,
        };
        Some(SemanticValueType {
            type_ref: type_value,
            key,
        })
    }

    fn semantic_key(
        &self,
        type_ref: &InterfaceType,
        module: &str,
        type_parameters: &BTreeSet<String>,
        bindings: &[ExternalTypeBinding],
    ) -> Option<SemanticTypeKey> {
        match type_ref {
            InterfaceType::TypeFunction {
                parameter_kinds,
                body,
            } => Some(SemanticTypeKey::TypeFunction {
                parameter_kinds: parameter_kinds.clone(),
                body: Box::new(self.type_function_value(body)?),
            }),
            InterfaceType::TypeFunctionParameter { .. } => Some(SemanticTypeKey::Other),
            InterfaceType::Named { name, arguments } => {
                if arguments.is_empty() && type_parameters.contains(name) {
                    return Some(SemanticTypeKey::SchemeParameter(name.clone()));
                }
                let arguments = arguments
                    .iter()
                    .cloned()
                    .map(|argument| {
                        self.localized_value(argument, module, type_parameters, bindings)
                    })
                    .collect::<Option<Vec<_>>>()?;
                if type_parameters.contains(name) {
                    return Some(SemanticTypeKey::Application {
                        constructor: Box::new(SemanticValueType {
                            type_ref: TypedType::Named {
                                name: name.clone(),
                                arguments: vec![],
                            },
                            key: SemanticTypeKey::SchemeParameter(name.clone()),
                        }),
                        arguments,
                    });
                }
                if let Some(binding) = bindings.iter().find(|binding| binding.spelling == *name) {
                    // An anonymous parameter can add this binding to a
                    // signature whose Effect success still uses the checked
                    // primitive encoding. Localize both encodings together;
                    // a nominal owner or quantified slot never takes this path.
                    if name == "Unit"
                        && binding.canonical == "std/prelude::Unit"
                        && arguments.is_empty()
                        && !self.canonical_unit
                    {
                        return Some(SemanticTypeKey::Other);
                    }
                    return Some(self.canonical_owners.get(&binding.canonical).map_or_else(
                        || SemanticTypeKey::ExternalNominal {
                            canonical: binding.canonical.clone(),
                            arguments: arguments.clone(),
                        },
                        |owner| self.owner_key(*owner, arguments.clone()),
                    ));
                }
                if let Some(owner) = self.owners.get(&(module.to_owned(), name.clone())) {
                    Some(self.owner_key(*owner, arguments))
                } else if let Some(owner) =
                    self.prelude_owners.get(&(name.clone(), arguments.len()))
                {
                    Some(self.owner_key(*owner, arguments))
                } else if name == "Unit" && arguments.is_empty() && self.canonical_unit {
                    Some(super::canonical_unit_value_type().key)
                } else if arguments.is_empty() {
                    Some(SemanticTypeKey::Other)
                } else {
                    Some(SemanticTypeKey::NamedGeneric {
                        name: name.clone(),
                        arguments,
                    })
                }
            }
            InterfaceType::ExternalNamed {
                name,
                canonical,
                arguments,
                ..
            } if (self.canonical_unit || type_parameters.contains("Unit"))
                && name == "Unit"
                && canonical == "std/prelude::Unit"
                && arguments.is_empty() =>
            {
                Some(SemanticTypeKey::ExternalNominal {
                    canonical: canonical.clone(),
                    arguments: Vec::new(),
                })
            }
            // A library that shadows `Never` exports the Prelude `Never` under
            // its canonical name. It is still the Prelude bottom failure, so it
            // keeps the key that failure widening and conflicts recognize.
            InterfaceType::ExternalNamed {
                name,
                canonical,
                arguments,
                ..
            } if name == "Never" && canonical == "std/prelude::Never" && arguments.is_empty() => {
                Some(SemanticTypeKey::Other)
            }
            InterfaceType::ExternalNamed {
                name,
                canonical,
                arguments,
                ..
            } if canonical == &format!("std/prelude::{name}")
                && ((matches!(
                    name.as_str(),
                    "Unit" | "Bool" | "Int" | "Float" | "Char" | "String"
                ) && arguments.is_empty())
                    || (matches!(name.as_str(), "Array" | "List") && arguments.len() == 1)) =>
            {
                let arguments = arguments
                    .iter()
                    .cloned()
                    .map(|argument| {
                        self.localized_value(argument, module, type_parameters, bindings)
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some(if arguments.is_empty() {
                    SemanticTypeKey::Other
                } else {
                    SemanticTypeKey::NamedGeneric {
                        name: name.clone(),
                        arguments,
                    }
                })
            }
            InterfaceType::ExternalNamed {
                canonical,
                arguments,
                ..
            } => {
                let arguments = arguments
                    .iter()
                    .cloned()
                    .map(|argument| {
                        self.localized_value(argument, module, type_parameters, bindings)
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some(match self.canonical_owners.get(canonical) {
                    Some(owner) => self.owner_key(*owner, arguments),
                    None => SemanticTypeKey::ExternalNominal {
                        canonical: canonical.clone(),
                        arguments,
                    },
                })
            }
            InterfaceType::Tuple { elements } => Some(SemanticTypeKey::Tuple(
                elements
                    .iter()
                    .map(|element| self.semantic_key(element, module, type_parameters, bindings))
                    .collect::<Option<Vec<_>>>()?,
            )),
            InterfaceType::Record { fields, .. } => Some(SemanticTypeKey::Record(
                fields
                    .iter()
                    .map(|field| {
                        Some((
                            field.name.clone(),
                            self.localized_value(
                                field.type_ref.clone(),
                                module,
                                type_parameters,
                                bindings,
                            )?,
                        ))
                    })
                    .collect::<Option<_>>()?,
            )),
            InterfaceType::Hole => Some(SemanticTypeKey::Invalid),
            InterfaceType::Function { parameter, result } => Some(SemanticTypeKey::Function {
                parameter: Box::new(self.localized_value(
                    (**parameter).clone(),
                    module,
                    type_parameters,
                    bindings,
                )?),
                result: Box::new(self.localized_value(
                    (**result).clone(),
                    module,
                    type_parameters,
                    bindings,
                )?),
            }),
            InterfaceType::TypeConstructor { .. }
            | InterfaceType::Apply { .. }
            | InterfaceType::RequirementMerge { .. } => Some(SemanticTypeKey::Other),
        }
    }

    fn owner_key(&self, owner: SymbolId, arguments: Vec<SemanticValueType>) -> SemanticTypeKey {
        if self.struct_owners.contains(&owner) {
            SemanticTypeKey::Struct { owner, arguments }
        } else {
            SemanticTypeKey::Adt { owner, arguments }
        }
    }
}

pub(super) fn flatten_function(type_ref: InterfaceType) -> (Vec<InterfaceType>, InterfaceType) {
    let mut parameters = Vec::new();
    let mut cursor = type_ref;
    loop {
        match cursor {
            InterfaceType::Function { parameter, result } => {
                parameters.push(*parameter);
                cursor = *result;
            }
            result => return (parameters, result),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn implicit_prelude_sum_aliases_keep_their_owner_and_respect_source_bindings() {
        for source in ["", "type Either<L, R> = | LocalEither L\n"] {
            let resolved = crate::resolve_module(
                "sum-import.ssrg",
                &format!("{source}let original = Right 42\n"),
            );
            let types = ImportedTypeContext::new(&resolved);
            let named = InterfaceType::Named {
                name: "Either".into(),
                arguments: ["String", "Int"]
                    .map(|name| InterfaceType::Named {
                        name: name.into(),
                        arguments: vec![],
                    })
                    .into(),
            };
            let selected = types
                .semantic_value(named.clone(), "fixture/model", &BTreeSet::new(), &[])
                .unwrap();
            let SemanticTypeKey::Adt { owner, arguments } = selected.key else {
                panic!("a closed Prelude alias retains its registered sum owner")
            };
            assert_eq!(arguments.len(), 2);
            assert_eq!(
                resolved
                    .symbols
                    .iter()
                    .find(|symbol| symbol.id == owner)
                    .unwrap()
                    .canonical
                    .as_deref(),
                Some("std/prelude::Either")
            );

            let binding = ExternalTypeBinding {
                arity: Some(2),
                spelling: "Either".into(),
                canonical: "fixture/model::Either".into(),
                provider: None,
            };
            let nominal = types
                .semantic_value(named.clone(), "fixture/model", &BTreeSet::new(), &[binding])
                .unwrap();
            assert!(
                matches!(nominal.key, SemanticTypeKey::ExternalNominal { canonical, .. } if canonical == "fixture/model::Either")
            );
            let quantified = types
                .semantic_value(
                    named,
                    "fixture/model",
                    &BTreeSet::from(["Either".into()]),
                    &[],
                )
                .unwrap();
            assert!(
                matches!(quantified.key, SemanticTypeKey::Application { constructor, .. } if matches!(constructor.key, SemanticTypeKey::SchemeParameter(ref name) if name == "Either"))
            );
        }
        let unresolved = crate::resolve_module("no-owner.ssrg", "");
        let value = ImportedTypeContext::new(&unresolved)
            .semantic_value(
                InterfaceType::Named {
                    name: "Either".into(),
                    arguments: vec![InterfaceType::Hole, InterfaceType::Hole],
                },
                "fixture/model",
                &BTreeSet::new(),
                &[],
            )
            .unwrap();
        assert!(matches!(value.key, SemanticTypeKey::NamedGeneric { .. }));
    }

    #[test]
    fn an_anonymous_unit_binding_does_not_change_a_primitive_return_or_a_scheme_slot() {
        let binding = ExternalTypeBinding {
            arity: Some(0),
            spelling: "Unit".to_owned(),
            canonical: "std/prelude::Unit".to_owned(),
            provider: None,
        };
        for source in ["", "type Unit = | LocalUnit\n"] {
            let resolved = crate::resolve_module("unit-import.ssrg", source);
            let types = ImportedTypeContext::new(&resolved);
            let named = InterfaceType::Named {
                name: "Unit".to_owned(),
                arguments: vec![],
            };
            let ordinary = types
                .semantic_value(
                    named.clone(),
                    "fixture/model",
                    &BTreeSet::new(),
                    std::slice::from_ref(&binding),
                )
                .unwrap();
            if source.is_empty() {
                assert_eq!(ordinary.key, SemanticTypeKey::Other);
                assert!(
                    matches!(&ordinary.type_ref, TypedType::Named { name, arguments } if name == "Unit" && arguments.is_empty())
                );
            } else {
                assert!(
                    matches!(&ordinary.key, SemanticTypeKey::ExternalNominal { canonical, arguments } if canonical == "std/prelude::Unit" && arguments.is_empty())
                );
            }
            let quantified = types
                .semantic_value(
                    named,
                    "fixture/model",
                    &BTreeSet::from(["Unit".to_owned()]),
                    std::slice::from_ref(&binding),
                )
                .unwrap();
            assert_eq!(
                quantified.key,
                SemanticTypeKey::SchemeParameter("Unit".to_owned())
            );
            assert!(
                matches!(&quantified.type_ref, TypedType::Named { name, arguments } if name == "Unit" && arguments.is_empty())
            );
        }
    }

    #[test]
    fn a_nominal_unit_binding_cannot_use_the_intrinsic_primitive_encoding() {
        let resolved = crate::resolve_module("unit-import.ssrg", "");
        let types = ImportedTypeContext::new(&resolved);
        let binding = ExternalTypeBinding {
            arity: Some(0),
            spelling: "Unit".to_owned(),
            canonical: "fixture/model::Unit".to_owned(),
            provider: None,
        };
        let value = types
            .semantic_value(
                InterfaceType::Named {
                    name: "Unit".to_owned(),
                    arguments: vec![],
                },
                "fixture/model",
                &BTreeSet::new(),
                &[binding],
            )
            .unwrap();
        assert!(
            matches!(value.type_ref, TypedType::ExternalNamed { canonical, .. } if canonical == "fixture/model::Unit")
        );
        assert!(
            matches!(value.key, SemanticTypeKey::ExternalNominal { canonical, .. } if canonical == "fixture/model::Unit")
        );
    }

    #[test]
    fn implicit_prelude_unit_keeps_its_owner_without_an_explicit_import_binding() {
        for source in ["type Unit = | FakeUnit\n", "struct Unit { value: Int }\n"] {
            let resolved = crate::resolve_module("unit-import.ssrg", source);
            let value = ImportedTypeContext::new(&resolved)
                .semantic_value(
                    InterfaceType::Named {
                        name: "Unit".into(),
                        arguments: vec![],
                    },
                    "std/queue",
                    &BTreeSet::new(),
                    &[],
                )
                .unwrap();
            assert_eq!(value, super::super::canonical_unit_value_type());
        }
    }
}
