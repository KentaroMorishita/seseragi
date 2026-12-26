use crate::{
    ExternalTypeBinding, ResolvedModule, SymbolId, SymbolKind, SymbolNamespace, TypedType,
};
use seseragi_syntax::{InterfaceType, SurfaceDecl, TypeRef};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
enum AliasTarget {
    Local(TypeRef),
    Imported {
        type_ref: InterfaceType,
        bindings: Vec<ExternalTypeBinding>,
    },
}

#[derive(Clone, Debug)]
struct AliasDefinition {
    parameter_symbols: Vec<SymbolId>,
    parameter_names: Vec<String>,
    parameter_arities: Vec<u32>,
    target: AliasTarget,
}

#[derive(Clone, Debug, Default)]
pub(super) struct AliasCatalog {
    definitions: BTreeMap<SymbolId, AliasDefinition>,
}

impl AliasCatalog {
    /// A reported type in an alias target becomes a hole, so a use of the alias
    /// does not report it again.
    pub(super) fn new(
        resolved: &ResolvedModule,
        arity_mismatches: &crate::diagnostics::TypeArityMismatches,
    ) -> Self {
        let mut definitions = BTreeMap::new();
        for declaration in &resolved.declarations {
            let SurfaceDecl::Alias {
                name_span,
                type_parameters,
                target,
                span,
                ..
            } = declaration
            else {
                continue;
            };
            let Some(owner) = resolved
                .symbols
                .iter()
                .find(|symbol| symbol.kind == SymbolKind::Type && symbol.origin == *name_span)
            else {
                continue;
            };
            let parameter_symbols = resolved
                .scopes
                .iter()
                .find(|scope| scope.kind == crate::ScopeKind::Declaration && scope.origin == *span)
                .map(|scope| {
                    resolved
                        .symbols
                        .iter()
                        .filter(|symbol| {
                            symbol.kind == SymbolKind::TypeParameter && symbol.scope == scope.id
                        })
                        .map(|symbol| symbol.id)
                        .take(type_parameters.len())
                        .collect()
                })
                .unwrap_or_default();
            definitions.insert(
                owner.id,
                AliasDefinition {
                    parameter_symbols,
                    parameter_names: type_parameters
                        .iter()
                        .map(|parameter| parameter.name.clone())
                        .collect(),
                    parameter_arities: type_parameters
                        .iter()
                        .map(|parameter| parameter.arity)
                        .collect(),
                    target: AliasTarget::Local(arity_mismatches.holed(target).into_owned()),
                },
            );
        }
        // A primitive name in an imported alias means the builtin type, whatever
        // the type parameters of this module are called.
        let builtins = super::primitive_named_parameters(resolved)
            .into_keys()
            .map(|spelling| ExternalTypeBinding {
                arity: Some(0),
                canonical: format!("std/prelude::{spelling}"),
                spelling,
                provider: None,
            })
            .collect::<Vec<_>>();
        for import in resolved.imports.iter().filter(|import| {
            import.export.namespace == "type"
                && import.export.declaration_kind.as_deref() == Some("alias")
        }) {
            let Some(type_ref) = import.export.representation.clone() else {
                continue;
            };
            definitions
                .entry(import.symbol)
                .or_insert_with(|| AliasDefinition {
                    parameter_symbols: Vec::new(),
                    parameter_names: import
                        .export
                        .scheme
                        .type_parameters
                        .iter()
                        .map(|parameter| parameter.name.clone())
                        .collect(),
                    parameter_arities: import
                        .export
                        .scheme
                        .type_parameters
                        .iter()
                        .map(|parameter| parameter.arity)
                        .collect(),
                    target: AliasTarget::Imported {
                        type_ref,
                        bindings: import
                            .scheme_type_bindings
                            .iter()
                            .flatten()
                            .chain(&builtins)
                            .cloned()
                            .collect(),
                    },
                });
        }
        Self { definitions }
    }

    pub(super) fn expands(&self, resolved: &ResolvedModule, type_ref: &TypeRef) -> bool {
        let TypeRef::Named { span, .. } = type_ref else {
            return false;
        };
        self.target(resolved, *span).is_some_and(|target| {
            let owner = canonical(resolved, target);
            self.definitions.contains_key(&target)
                || matches!(
                    owner.as_deref(),
                    Some("std/prelude::Task" | "std/prelude::Js.Nullable")
                )
                // Keep the semantic key paired with a primitive that expand
                // must qualify against another declaration's same-name binder.
                || (matches!(owner.as_deref(), Some("std/prelude::Unit" | "std/prelude::Bool" | "std/prelude::Int" | "std/prelude::Float" | "std/prelude::Char" | "std/prelude::String"))
                    && external_canonical(resolved, target, false).is_some())
        })
    }

    pub(super) fn expand(&self, resolved: &ResolvedModule, type_ref: &TypeRef) -> TypedType {
        self.expand_type_ref(resolved, type_ref, &BTreeMap::new(), &mut BTreeSet::new())
    }

    pub(super) fn application_template(
        &self,
        resolved: &ResolvedModule,
        type_ref: &TypeRef,
    ) -> Option<TypedType> {
        let TypeRef::Named {
            arguments, span, ..
        } = type_ref
        else {
            return None;
        };
        let owner = self.target(resolved, *span)?;
        let definition = self.definitions.get(&owner)?;
        if arguments.len() != definition.parameter_names.len()
            || arguments.is_empty()
            || definition.parameter_arities.iter().any(|arity| *arity != 0)
        {
            return None;
        }
        let arguments = (0..arguments.len())
            .map(|index| TypedType::TypeFunctionParameter {
                depth: 0,
                index: index as u32,
            })
            .collect();
        Some(TypedType::TypeFunction {
            parameter_kinds: definition.parameter_arities.clone(),
            body: Box::new(self.instantiate(
                resolved,
                owner,
                definition,
                arguments,
                None,
                &mut BTreeSet::new(),
            )),
        })
    }

    pub(super) fn expand_closed_owner(
        &self,
        resolved: &ResolvedModule,
        owner: SymbolId,
    ) -> Option<TypedType> {
        let definition = self.definitions.get(&owner)?;
        if !definition.parameter_names.is_empty() {
            return None;
        }
        Some(self.instantiate(
            resolved,
            owner,
            definition,
            Vec::new(),
            None,
            &mut BTreeSet::new(),
        ))
    }

    fn expand_type_ref(
        &self,
        resolved: &ResolvedModule,
        type_ref: &TypeRef,
        substitutions: &BTreeMap<SymbolId, TypedType>,
        stack: &mut BTreeSet<SymbolId>,
    ) -> TypedType {
        match type_ref {
            TypeRef::Named {
                name,
                arguments,
                span,
            } => {
                let target = self.target(resolved, *span);
                let arguments = arguments
                    .iter()
                    .map(|argument| self.expand_type_ref(resolved, argument, substitutions, stack))
                    .collect::<Vec<_>>();
                if let Some(substitution) = target.and_then(|target| substitutions.get(&target)) {
                    return apply_type_arguments(substitution, arguments);
                }
                match target
                    .and_then(|target| canonical(resolved, target))
                    .as_deref()
                {
                    Some("std/prelude::Task") => return task_type(arguments, resolved),
                    Some("std/prelude::Js.Nullable") if arguments.len() == 1 => {
                        return js_nullable_type(arguments);
                    }
                    _ => {}
                }
                if let Some(target) = target {
                    if let Some(definition) = self.definitions.get(&target) {
                        let omitted_suffix = (arguments.len() < definition.parameter_names.len())
                            .then(|| {
                                crate::typed::instances::alias_constructor_omitted_suffix(
                                    resolved, type_ref,
                                )
                            })
                            .flatten();
                        if (arguments.len() < definition.parameter_names.len()
                            || arguments
                                .iter()
                                .any(|argument| matches!(argument, TypedType::Hole)))
                            && omitted_suffix.is_none()
                        {
                            if let Some(constructor) =
                                crate::typed::instances::alias_constructor_type_function(
                                    resolved, type_ref,
                                )
                            {
                                return constructor;
                            }
                        }
                        return self.instantiate(
                            resolved,
                            target,
                            definition,
                            arguments,
                            omitted_suffix,
                            stack,
                        );
                    }
                }
                match target
                    .and_then(|target| external_canonical(resolved, target, !stack.is_empty()))
                {
                    Some(canonical) => TypedType::ExternalNamed {
                        name: name.clone(),
                        canonical,
                        arguments,
                    },
                    None => match target {
                        Some(owner) => super::nominal_type_ref(resolved, owner, name, arguments),
                        None => TypedType::Named {
                            name: name.clone(),
                            arguments,
                        },
                    },
                }
            }
            TypeRef::Hole { .. } => TypedType::Hole,
            TypeRef::Record { closed, fields, .. } => TypedType::Record {
                closed: *closed,
                fields: fields
                    .iter()
                    .map(|field| crate::TypedRecordField {
                        name: field.name.clone(),
                        optional: field.optional,
                        type_ref: self.expand_type_ref(
                            resolved,
                            &field.type_ref,
                            substitutions,
                            stack,
                        ),
                    })
                    .collect(),
            },
            TypeRef::Tuple { elements, .. } => TypedType::Tuple {
                elements: elements
                    .iter()
                    .map(|element| self.expand_type_ref(resolved, element, substitutions, stack))
                    .collect(),
            },
            TypeRef::Function {
                parameter, result, ..
            } => TypedType::Function {
                parameter: Box::new(self.expand_type_ref(
                    resolved,
                    parameter,
                    substitutions,
                    stack,
                )),
                result: Box::new(self.expand_type_ref(resolved, result, substitutions, stack)),
            },
            TypeRef::RequirementMerge { operands, .. } => {
                crate::typed::type_ref::normalize_requirement_merge(
                    operands
                        .iter()
                        .map(|operand| {
                            self.expand_type_ref(resolved, operand, substitutions, stack)
                        })
                        .collect(),
                )
            }
        }
    }

    fn instantiate(
        &self,
        resolved: &ResolvedModule,
        owner: SymbolId,
        definition: &AliasDefinition,
        mut arguments: Vec<TypedType>,
        omitted_suffix: Option<usize>,
        stack: &mut BTreeSet<SymbolId>,
    ) -> TypedType {
        let missing = definition
            .parameter_names
            .len()
            .saturating_sub(arguments.len());
        if arguments.len() > definition.parameter_names.len()
            || (missing > 0
                && (arguments
                    .iter()
                    .any(|argument| matches!(argument, TypedType::Hole))
                    || omitted_suffix.is_none()))
            || !stack.insert(owner)
        {
            return TypedType::Hole;
        }
        // The same exact-application proof as registration/contracts has
        // established each remaining slot's position, kind and multiplicity.
        // Preserve non-trailing section slots; remove only its proved suffix.
        arguments.resize(definition.parameter_names.len(), TypedType::Hole);
        let arguments = arguments
            .into_iter()
            .zip(&definition.parameter_arities)
            .map(|(argument, arity)| normalize_constructor_argument(argument, *arity))
            .collect::<Vec<_>>();
        let expanded = match &definition.target {
            AliasTarget::Local(target) => {
                let substitutions = definition
                    .parameter_symbols
                    .iter()
                    .copied()
                    .zip(arguments)
                    .collect::<BTreeMap<_, _>>();
                self.expand_type_ref(resolved, target, &substitutions, stack)
            }
            AliasTarget::Imported { type_ref, bindings } => {
                let substitutions = definition
                    .parameter_names
                    .iter()
                    .cloned()
                    .zip(arguments)
                    .collect::<BTreeMap<_, _>>();
                expand_interface_type(type_ref, &substitutions, bindings)
            }
        };
        stack.remove(&owner);
        if missing == 0 {
            return expanded;
        }
        match expanded {
            TypedType::Named {
                name,
                mut arguments,
            } => {
                if !remove_proven_suffix(&mut arguments, omitted_suffix.unwrap()) {
                    return TypedType::Hole;
                }
                TypedType::Named { name, arguments }
            }
            TypedType::ExternalNamed {
                name,
                canonical,
                mut arguments,
            } => {
                if !remove_proven_suffix(&mut arguments, omitted_suffix.unwrap()) {
                    return TypedType::Hole;
                }
                TypedType::ExternalNamed {
                    name,
                    canonical,
                    arguments,
                }
            }
            _ => TypedType::Hole,
        }
    }

    fn target(
        &self,
        resolved: &ResolvedModule,
        origin: seseragi_syntax::ByteSpan,
    ) -> Option<SymbolId> {
        resolved
            .references
            .iter()
            .find(|reference| {
                reference.namespace == SymbolNamespace::Type && reference.origin == origin
            })
            .and_then(|reference| reference.target)
    }
}

fn remove_proven_suffix(arguments: &mut Vec<TypedType>, missing: usize) -> bool {
    let Some(keep) = arguments.len().checked_sub(missing) else {
        return false;
    };
    if !arguments[keep..]
        .iter()
        .all(|argument| matches!(argument, TypedType::Hole))
    {
        return false;
    }
    arguments.truncate(keep);
    true
}

fn expand_interface_type(
    type_ref: &InterfaceType,
    substitutions: &BTreeMap<String, TypedType>,
    bindings: &[ExternalTypeBinding],
) -> TypedType {
    match type_ref {
        InterfaceType::TypeFunction {
            parameter_kinds,
            body,
        } => TypedType::TypeFunction {
            parameter_kinds: parameter_kinds.clone(),
            body: Box::new(expand_interface_type(body, substitutions, bindings)),
        },
        InterfaceType::TypeFunctionParameter { depth, index } => TypedType::TypeFunctionParameter {
            depth: *depth,
            index: *index,
        },
        InterfaceType::Named { name, arguments } => {
            let arguments = arguments
                .iter()
                .map(|argument| expand_interface_type(argument, substitutions, bindings))
                .collect::<Vec<_>>();
            if let Some(substitution) = substitutions.get(name) {
                return apply_type_arguments(substitution, arguments);
            }
            match bindings.iter().find(|binding| binding.spelling == *name) {
                Some(binding) => TypedType::ExternalNamed {
                    name: name.clone(),
                    canonical: binding.canonical.clone(),
                    arguments,
                },
                None if name == "Unit" && arguments.is_empty() => TypedType::ExternalNamed {
                    name: name.clone(),
                    canonical: "std/prelude::Unit".into(),
                    arguments,
                },
                None => TypedType::Named {
                    name: name.clone(),
                    arguments,
                },
            }
        }
        InterfaceType::ExternalNamed {
            name,
            canonical,
            arguments,
            ..
        } => TypedType::ExternalNamed {
            name: name.clone(),
            canonical: canonical.clone(),
            arguments: arguments
                .iter()
                .map(|argument| expand_interface_type(argument, substitutions, bindings))
                .collect(),
        },
        InterfaceType::Record { closed, fields } => TypedType::Record {
            closed: *closed,
            fields: fields
                .iter()
                .map(|field| crate::TypedRecordField {
                    name: field.name.clone(),
                    optional: field.optional,
                    type_ref: expand_interface_type(&field.type_ref, substitutions, bindings),
                })
                .collect(),
        },
        InterfaceType::Tuple { elements } => TypedType::Tuple {
            elements: elements
                .iter()
                .map(|element| expand_interface_type(element, substitutions, bindings))
                .collect(),
        },
        InterfaceType::Function { parameter, result } => TypedType::Function {
            parameter: Box::new(expand_interface_type(parameter, substitutions, bindings)),
            result: Box::new(expand_interface_type(result, substitutions, bindings)),
        },
        InterfaceType::RequirementMerge { operands } => {
            crate::typed::type_ref::normalize_requirement_merge(
                operands
                    .iter()
                    .map(|operand| expand_interface_type(operand, substitutions, bindings))
                    .collect(),
            )
        }
        InterfaceType::Apply {
            constructor,
            arguments,
        } => {
            let arguments = arguments
                .iter()
                .map(|argument| expand_interface_type(argument, substitutions, bindings))
                .collect::<Vec<_>>();
            match substitutions.get(constructor) {
                Some(substitution) => apply_type_arguments(substitution, arguments),
                None => TypedType::Named {
                    name: constructor.clone(),
                    arguments,
                },
            }
        }
        InterfaceType::TypeConstructor { name, .. } => substitutions
            .get(name)
            .cloned()
            .unwrap_or_else(|| TypedType::Named {
                name: name.clone(),
                arguments: Vec::new(),
            }),
        InterfaceType::Hole => TypedType::Hole,
    }
}

fn normalize_constructor_argument(argument: TypedType, expected_arity: u32) -> TypedType {
    if expected_arity == 0 {
        return argument;
    }
    match argument {
        TypedType::TypeFunction {
            ref parameter_kinds,
            ..
        } if parameter_kinds.len() == expected_arity as usize => argument,
        TypedType::Named { name, arguments } => TypedType::Named { name, arguments },
        TypedType::ExternalNamed {
            name,
            canonical,
            arguments,
        } => TypedType::ExternalNamed {
            name,
            canonical,
            arguments,
        },
        _ => TypedType::Hole,
    }
}

fn apply_type_arguments(substitution: &TypedType, arguments: Vec<TypedType>) -> TypedType {
    if matches!(substitution, TypedType::TypeFunction { .. }) {
        return crate::typed::type_functions::apply(substitution, arguments)
            .unwrap_or(TypedType::Hole);
    }
    match substitution {
        TypedType::Named {
            name,
            arguments: existing,
        } => TypedType::Named {
            name: name.clone(),
            arguments: fill_constructor_holes(existing, arguments),
        },
        TypedType::ExternalNamed {
            name,
            canonical,
            arguments: existing,
        } => TypedType::ExternalNamed {
            name: name.clone(),
            canonical: canonical.clone(),
            arguments: fill_constructor_holes(existing, arguments),
        },
        _ if arguments.is_empty() => substitution.clone(),
        _ => TypedType::Hole,
    }
}

pub(crate) fn fill_constructor_holes(
    existing: &[TypedType],
    arguments: Vec<TypedType>,
) -> Vec<TypedType> {
    let mut arguments = arguments.into_iter();
    let mut applied = existing
        .iter()
        .map(|existing| {
            if matches!(existing, TypedType::Hole) {
                arguments.next().unwrap_or(TypedType::Hole)
            } else {
                existing.clone()
            }
        })
        .collect::<Vec<_>>();
    applied.extend(arguments);
    applied
}

fn task_type(mut arguments: Vec<TypedType>, resolved: &ResolvedModule) -> TypedType {
    if arguments.len() != 1 {
        return TypedType::Hole;
    }
    TypedType::Named {
        name: "Effect".to_owned(),
        arguments: vec![
            TypedType::Record {
                closed: true,
                fields: Vec::new(),
            },
            crate::typed::resolution::prelude_never_type(resolved),
            arguments.remove(0),
        ],
    }
}

/// `Js.Nullable<A>` is `Js.UndefinedOr<Js.NullOr<A>>` (spec 7.5).
fn js_nullable_type(arguments: Vec<TypedType>) -> TypedType {
    TypedType::Named {
        name: "Js.UndefinedOr".to_owned(),
        arguments: vec![TypedType::Named {
            name: "Js.NullOr".to_owned(),
            arguments,
        }],
    }
}

fn canonical(resolved: &ResolvedModule, symbol: SymbolId) -> Option<String> {
    resolved
        .symbols
        .iter()
        .find(|candidate| candidate.id == symbol)
        .and_then(|candidate| candidate.canonical.clone())
}

pub(super) fn external_canonical(
    resolved: &ResolvedModule,
    symbol: SymbolId,
    alias_target: bool,
) -> Option<String> {
    let canonical = canonical(resolved, symbol)?;
    if let Some(prelude) = resolved
        .symbols
        .iter()
        .find(|candidate| candidate.id == symbol && candidate.kind == SymbolKind::Prelude)
    {
        if let Some(provider) = crate::prelude::provider_type_for_prelude(&canonical) {
            return Some(provider.canonical.into());
        }
        // This source reference selected the Prelude owner in its declaration
        // scope. Preserve it when another generic binder can reuse the name;
        // display-only application inference must not substitute that binder
        // into the alias's separate primitive result or field.
        if super::primitive_name_is_reused(resolved, prelude) {
            return Some(canonical);
        }
    }
    resolved
        .imports
        .iter()
        .any(|import| {
            (import.symbol == symbol || import.export.symbol == canonical)
                && (matches!(
                    import.export.declaration_kind.as_deref(),
                    Some("opaque-type" | "struct" | "opaque-struct")
                ) || (matches!(
                    import.export.declaration_kind.as_deref(),
                    Some("type" | "newtype")
                ) && (alias_target
                    // A local alias target is resolved in its declaration
                    // scope. Retain that selected imported owner before its
                    // TypeRef span is erased; a renamed display type cannot
                    // recover the owner later. Parameter substitution above
                    // still takes precedence over any imported spelling.
                    || super::carries_its_owner(
                    resolved,
                    &import.export.name,
                    &import.export.symbol,
                ) || super::carries_its_owner(
                    resolved,
                    &import.local_name,
                    &import.export.symbol,
                ))))
        })
        .then_some(canonical)
}
