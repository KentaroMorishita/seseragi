use crate::{ResolvedImport, ResolvedModule, SymbolKind, TypedType};
use seseragi_syntax::InterfaceType;
use std::collections::BTreeMap;

use super::{
    SemanticAdt, SemanticStruct, SemanticStructField, SemanticTypeCatalog, SemanticTypeKey,
    SemanticValueType, SemanticVariant,
};
use crate::typed::type_ref::typed_type_from_interface_type;

pub(super) fn is_closed_adt_import(resolved: &ResolvedModule, import: &ResolvedImport) -> bool {
    import.export.namespace == "type"
        && (matches!(
            import.export.declaration_kind.as_deref(),
            Some("type" | "newtype")
        ) || (import.export.declaration_kind.as_deref() == Some("opaque-type")
            && resolved.imports.iter().any(|candidate| {
                candidate.export.constructor_of.as_ref() == Some(&import.export.symbol)
            })))
}

/// Imports are listed as the module wrote them. A standard module has no source
/// positions, so the order of its interface decides.
fn in_declaration_order(constructors: &mut [&ResolvedImport], specifier: &str) {
    constructors.sort_by_key(|import| import.export.declaration.start);
    let positions_differ = constructors
        .windows(2)
        .all(|pair| pair[0].export.declaration.start != pair[1].export.declaration.start);
    if positions_differ {
        return;
    }
    if let Some(target) = seseragi_project::standard_module_target(specifier) {
        constructors.sort_by_key(|import| {
            target.interface().exports.iter().position(|export| {
                export.namespace == "value" && export.symbol == import.export.symbol
            })
        });
    }
}

impl SemanticTypeCatalog {
    pub(super) fn collect_imported_adts(&mut self, resolved: &ResolvedModule) {
        for owner_import in resolved
            .imports
            .iter()
            .filter(|import| is_closed_adt_import(resolved, import))
        {
            let owner = owner_import.symbol;
            let owner_canonical = &owner_import.export.symbol;
            let type_parameters = owner_import
                .export
                .scheme
                .type_parameters
                .iter()
                .filter_map(|parameter| {
                    let canonical = format!("{owner_canonical}::{}", parameter.name);
                    resolved.symbols.iter().find(|symbol| {
                        symbol.kind == SymbolKind::TypeParameter
                            && symbol.canonical.as_deref() == Some(canonical.as_str())
                    })
                })
                .collect::<Vec<_>>();
            if type_parameters.len() != owner_import.export.scheme.type_parameters.len() {
                continue;
            }
            let parameter_ids = type_parameters
                .iter()
                .map(|parameter| (parameter.spelling.clone(), parameter.id))
                .collect::<BTreeMap<_, _>>();
            let mut constructors = resolved
                .imports
                .iter()
                .filter(|import| import.export.constructor_of.as_ref() == Some(owner_canonical))
                .collect::<Vec<_>>();
            in_declaration_order(&mut constructors, &owner_import.specifier);
            let variants = constructors
                .into_iter()
                .filter_map(|import| {
                    let payload = constructor_payload(&import.export.scheme.type_ref)?;
                    self.constructors.insert(import.symbol, owner);
                    Some(SemanticVariant {
                        constructor: import.symbol,
                        canonical: import.export.symbol.clone(),
                        spelling: import.local_name.clone(),
                        payload: payload.map(|type_ref| {
                            self.imported_member_type(resolved, type_ref, &parameter_ids)
                        }),
                    })
                })
                .collect();
            self.adts.insert(
                owner,
                SemanticAdt {
                    name: owner_import.local_name.clone(),
                    // Imported constructors must carry the checked owner into
                    // inferred result types as well as semantic keys. A namespace
                    // can select a constructor without putting its type name in
                    // lexical scope; preserving only the name loses its provider
                    // inside generic arguments and saved callbacks.
                    external_canonical: Some(owner_canonical.clone()),
                    type_parameters: type_parameters
                        .iter()
                        .map(|parameter| parameter.id)
                        .collect(),
                    type_parameter_names: type_parameters
                        .iter()
                        .map(|parameter| parameter.spelling.clone())
                        .collect(),
                    variants,
                },
            );
        }
    }

    pub(super) fn collect_imported_structs(&mut self, resolved: &ResolvedModule) {
        for owner_import in resolved.imports.iter().filter(|import| {
            import.export.namespace == "type"
                && matches!(
                    import.export.declaration_kind.as_deref(),
                    Some("struct" | "opaque-struct")
                )
        }) {
            let fields = match owner_import.export.representation.as_ref() {
                Some(InterfaceType::Record { fields, .. }) => fields.as_slice(),
                None if owner_import.export.declaration_kind.as_deref()
                    == Some("opaque-struct") =>
                {
                    &[]
                }
                _ => continue,
            };
            let owner = owner_import.symbol;
            let owner_canonical = &owner_import.export.symbol;
            let type_parameters = owner_import
                .export
                .scheme
                .type_parameters
                .iter()
                .filter_map(|parameter| {
                    let canonical = format!("{owner_canonical}::{}", parameter.name);
                    resolved.symbols.iter().find(|symbol| {
                        symbol.kind == SymbolKind::TypeParameter
                            && symbol.canonical.as_deref() == Some(canonical.as_str())
                    })
                })
                .collect::<Vec<_>>();
            if type_parameters.len() != owner_import.export.scheme.type_parameters.len() {
                continue;
            }
            let parameter_ids = type_parameters
                .iter()
                .map(|parameter| (parameter.spelling.clone(), parameter.id))
                .collect::<BTreeMap<_, _>>();
            let fields = fields
                .iter()
                .filter_map(|field| {
                    let type_ref = typed_type_from_interface_type(field.type_ref.clone())?;
                    Some(SemanticStructField {
                        name: field.name.clone(),
                        type_ref: self.imported_member_type(resolved, type_ref, &parameter_ids),
                    })
                })
                .collect::<Vec<_>>();
            self.structs.insert(
                owner,
                SemanticStruct {
                    name: owner_import.local_name.clone(),
                    type_parameters: type_parameters
                        .iter()
                        .map(|parameter| parameter.id)
                        .collect(),
                    type_parameter_names: type_parameters
                        .iter()
                        .map(|parameter| parameter.spelling.clone())
                        .collect(),
                    fields,
                    construction_allowed: owner_import.export.declaration_kind.as_deref()
                        == Some("struct"),
                },
            );
        }
    }

    /// The type of a field or payload of an imported type. A primitive name in
    /// it means the builtin type, whatever the parameters of this module are
    /// called.
    fn imported_member_type(
        &self,
        resolved: &ResolvedModule,
        type_ref: TypedType,
        parameters: &BTreeMap<String, crate::SymbolId>,
    ) -> SemanticValueType {
        let mut value = self.value_with_type_parameters(resolved, type_ref, parameters);
        crate::typed::surface_expr::own_primitives(
            &mut value.type_ref,
            &mut value.key,
            &self.primitive_named_parameters,
        );
        value
    }

    pub(crate) fn value_with_type_parameters(
        &self,
        resolved: &ResolvedModule,
        type_ref: TypedType,
        parameters: &BTreeMap<String, crate::SymbolId>,
    ) -> SemanticValueType {
        let key = match &type_ref {
            TypedType::Named { name, arguments } if arguments.is_empty() => parameters
                .get(name)
                .copied()
                .map(SemanticTypeKey::TypeParameter)
                .unwrap_or_else(|| self.key_from_typed_type(resolved, &type_ref)),
            TypedType::Named { name, arguments } if parameters.contains_key(name) => {
                SemanticTypeKey::Application {
                    constructor: Box::new(SemanticValueType {
                        type_ref: TypedType::Named {
                            name: name.clone(),
                            arguments: vec![],
                        },
                        key: SemanticTypeKey::TypeParameter(parameters[name]),
                    }),
                    arguments: arguments
                        .iter()
                        .cloned()
                        .map(|argument| {
                            self.value_with_type_parameters(resolved, argument, parameters)
                        })
                        .collect(),
                }
            }
            TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } => {
                let arguments = arguments
                    .iter()
                    .cloned()
                    .map(|argument| self.value_with_type_parameters(resolved, argument, parameters))
                    .collect::<Vec<_>>();
                match self.key_from_typed_type(resolved, &type_ref) {
                    SemanticTypeKey::Adt { owner, .. } => SemanticTypeKey::Adt { owner, arguments },
                    SemanticTypeKey::Struct { owner, .. } => {
                        SemanticTypeKey::Struct { owner, arguments }
                    }
                    SemanticTypeKey::ExternalNominal { canonical, .. } => {
                        SemanticTypeKey::ExternalNominal {
                            canonical,
                            arguments,
                        }
                    }
                    SemanticTypeKey::NamedGeneric { name, .. } => {
                        SemanticTypeKey::NamedGeneric { name, arguments }
                    }
                    _ => SemanticTypeKey::Other,
                }
            }
            TypedType::Tuple { elements } => SemanticTypeKey::Tuple(
                elements
                    .iter()
                    .cloned()
                    .map(|element| {
                        self.value_with_type_parameters(resolved, element, parameters)
                            .key
                    })
                    .collect(),
            ),
            TypedType::Record { fields, .. } => SemanticTypeKey::Record(
                fields
                    .iter()
                    .map(|field| {
                        (
                            field.name.clone(),
                            self.value_with_type_parameters(
                                resolved,
                                field.type_ref.clone(),
                                parameters,
                            ),
                        )
                    })
                    .collect(),
            ),
            TypedType::Function { parameter, result } => SemanticTypeKey::Function {
                parameter: Box::new(self.value_with_type_parameters(
                    resolved,
                    (**parameter).clone(),
                    parameters,
                )),
                result: Box::new(self.value_with_type_parameters(
                    resolved,
                    (**result).clone(),
                    parameters,
                )),
            },
            _ => SemanticTypeKey::Other,
        };
        SemanticValueType { type_ref, key }
    }
}

fn constructor_payload(type_ref: &InterfaceType) -> Option<Option<TypedType>> {
    match type_ref {
        InterfaceType::Function { parameter, .. } => {
            Some(Some(typed_type_from_interface_type((**parameter).clone())?))
        }
        InterfaceType::Named { .. } | InterfaceType::ExternalNamed { .. } => Some(None),
        _ => None,
    }
}
