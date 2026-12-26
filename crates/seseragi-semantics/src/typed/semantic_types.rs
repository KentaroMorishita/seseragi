use crate::{ResolvedModule, ScopeKind, SymbolId, SymbolKind, SymbolNamespace, TypedType};
pub(crate) use aliases::fill_constructor_holes;
use seseragi_syntax::{SurfaceDecl, TypeRef};
use std::collections::{BTreeMap, BTreeSet};

mod aliases;
pub(super) mod constructors;
mod imports;
mod prelude;
mod substitution;

pub(super) fn closed_alias_is_intrinsic_unit(resolved: &ResolvedModule, owner: SymbolId) -> bool {
    // Normalize the selected alias owner with its checked target bindings.
    // An unresolved, parameterized or nominal target cannot prove Unit.
    let reported = crate::diagnostics::TypeArityMismatches::default();
    match aliases::AliasCatalog::new(resolved, &reported).expand_closed_owner(resolved, owner) {
        Some(TypedType::Named { name, arguments }) => name == "Unit" && arguments.is_empty(),
        Some(TypedType::ExternalNamed {
            canonical,
            arguments,
            ..
        }) => canonical == "std/prelude::Unit" && arguments.is_empty(),
        _ => false,
    }
}

#[cfg(test)]
pub(crate) use substitution::instantiate_callable_indexed;
pub(crate) use substitution::{
    applied_argument, instantiate_callable, instantiate_callable_indexed_with_display_types,
    substitute_remaining_scheme_parameters,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum SemanticTypeKey {
    TypeFunction {
        parameter_kinds: Vec<u32>,
        body: Box<SemanticValueType>,
    },
    Adt {
        owner: SymbolId,
        arguments: Vec<SemanticValueType>,
    },
    Struct {
        owner: SymbolId,
        arguments: Vec<SemanticValueType>,
    },
    Application {
        constructor: Box<SemanticValueType>,
        arguments: Vec<SemanticValueType>,
    },
    TypeParameter(SymbolId),
    SchemeParameter(String),
    ExternalNominal {
        canonical: String,
        arguments: Vec<SemanticValueType>,
    },
    NamedGeneric {
        name: String,
        arguments: Vec<SemanticValueType>,
    },
    Tuple(Vec<SemanticTypeKey>),
    Record(BTreeMap<String, SemanticValueType>),
    Function {
        parameter: Box<SemanticValueType>,
        result: Box<SemanticValueType>,
    },
    RequirementMerge(Vec<SemanticValueType>),
    Other,
    Invalid,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SemanticValueType {
    pub(crate) type_ref: TypedType,
    pub(crate) key: SemanticTypeKey,
}

impl SemanticValueType {
    pub(crate) fn function_parts(&self) -> Option<(Self, Self)> {
        let TypedType::Function { parameter, result } = &self.type_ref else {
            return None;
        };
        let (parameter_key, result_key) = match &self.key {
            SemanticTypeKey::Function { parameter, result } => {
                (parameter.key.clone(), result.key.clone())
            }
            _ => (SemanticTypeKey::Other, SemanticTypeKey::Other),
        };
        Some((
            Self {
                type_ref: (**parameter).clone(),
                key: parameter_key,
            },
            Self {
                type_ref: (**result).clone(),
                key: result_key,
            },
        ))
    }

    pub(crate) fn function(parameter: Self, result: Self) -> Self {
        Self {
            type_ref: TypedType::Function {
                parameter: Box::new(parameter.type_ref.clone()),
                result: Box::new(result.type_ref.clone()),
            },
            key: SemanticTypeKey::Function {
                parameter: Box::new(parameter),
                result: Box::new(result),
            },
        }
    }
}

fn is_shadowing_builtin(name: &str, canonical: &str) -> bool {
    crate::prelude::type_constructor_arity(name).is_some()
        && canonical != format!("std/prelude::{name}")
        && !crate::prelude::SUM_TYPES
            .iter()
            .any(|sum| sum.name == name && sum.canonical == canonical)
}

/// Whether the declared or imported type `canonical` always carries its owner
/// where the module calls it `name`, because the bare name means something else:
/// a builtin type, or a type parameter of the module.
pub(super) fn carries_its_owner(resolved: &ResolvedModule, name: &str, canonical: &str) -> bool {
    is_shadowing_builtin(name, canonical)
        || resolved.symbols.iter().any(|symbol| {
            symbol.kind == SymbolKind::TypeParameter
                && symbol.canonical.is_none()
                && symbol.spelling == name
        })
}

/// Whether a typed `name` without a canonical owner can mean `symbol`.
///
/// It cannot when such a type carries its owner (see [`carries_its_owner`]). The
/// bare spelling is then the builtin type of a literal or a standard function,
/// or a type parameter, whatever the module declares under that name.
fn bare_name_means(resolved: &ResolvedModule, name: &str, symbol: &crate::ResolvedSymbol) -> bool {
    (symbol.spelling == name
        || resolved.imports.iter().any(|import| {
            import.in_scope && import.symbol == symbol.id && import.local_name == name
        }))
        && !symbol
            .canonical
            .as_deref()
            .is_some_and(|canonical| carries_its_owner(resolved, name, canonical))
}

/// The type that a typed `name` without a canonical owner means, among the types
/// that `is_registered` accepts.
///
/// A type that the module declares or imports under this name comes first. The
/// other types are there only because the type of an imported value mentions
/// them, so the module cannot write them as `name`. They have an owner only when
/// the module has no type of this name.
fn bare_name_owner(
    resolved: &ResolvedModule,
    name: &str,
    is_registered: impl Fn(SymbolId) -> bool,
) -> Option<SymbolId> {
    let unique = |symbols: Vec<&crate::ResolvedSymbol>| match symbols.as_slice() {
        [symbol] if is_registered(symbol.id) => Some(symbol.id),
        _ => None,
    };
    let named = resolved
        .symbols
        .iter()
        .filter(|symbol| symbol.kind == SymbolKind::Type && bare_name_means(resolved, name, symbol))
        .collect::<Vec<_>>();
    let written = named
        .iter()
        .copied()
        .filter(|symbol| is_written_as(resolved, name, symbol))
        .collect::<Vec<_>>();
    if !written.is_empty() {
        return unique(written);
    }
    unique(
        named
            .into_iter()
            .filter(|symbol| is_registered(symbol.id))
            .collect(),
    )
}

/// Whether the source of the module can write `symbol` as `name`.
fn is_written_as(resolved: &ResolvedModule, name: &str, symbol: &crate::ResolvedSymbol) -> bool {
    let mut imports = resolved
        .imports
        .iter()
        .filter(|import| import.symbol == symbol.id)
        .peekable();
    if imports.peek().is_none() {
        return symbol.spelling == name;
    }
    imports.any(|import| import.in_scope && import.local_name == name)
}

/// A type parameter for each builtin primitive type whose name one of the module
/// reuses.
pub(super) fn primitive_named_parameters(resolved: &ResolvedModule) -> BTreeMap<String, SymbolId> {
    resolved
        .symbols
        .iter()
        .filter(|symbol| {
            symbol.kind == SymbolKind::TypeParameter
                && matches!(
                    symbol.spelling.as_str(),
                    "Unit" | "Bool" | "Int" | "Float" | "Char" | "String"
                )
        })
        .map(|symbol| (symbol.spelling.clone(), symbol.id))
        .collect()
}

/// The type parameters in scope at `span`, the innermost for each name.
pub(super) fn lexical_type_parameters(
    resolved: &ResolvedModule,
    span: seseragi_syntax::ByteSpan,
) -> BTreeMap<String, SymbolId> {
    let mut scopes = resolved
        .scopes
        .iter()
        .filter(|scope| scope.origin.start <= span.start && span.end <= scope.origin.end)
        .collect::<Vec<_>>();
    scopes.sort_by_key(|scope| {
        (
            std::cmp::Reverse(scope.origin.end - scope.origin.start),
            scope.id,
        )
    });
    let mut parameters = BTreeMap::new();
    for scope in scopes {
        for symbol in resolved.symbols.iter().filter(|symbol| {
            symbol.scope == scope.id
                && symbol.kind == SymbolKind::TypeParameter
                && symbol.canonical.is_none()
        }) {
            parameters.insert(symbol.spelling.clone(), symbol.id);
        }
    }
    parameters
}

/// Whether `symbol` is a builtin primitive type whose name a type parameter of
/// the module reuses. A name that selected the builtin type then keeps its
/// owner, so the bare name always means the type parameter.
pub(super) fn primitive_name_is_reused(
    resolved: &ResolvedModule,
    symbol: &crate::ResolvedSymbol,
) -> bool {
    symbol.kind == SymbolKind::Prelude
        && matches!(
            symbol.canonical.as_deref(),
            Some(
                "std/prelude::Unit"
                    | "std/prelude::Bool"
                    | "std/prelude::Int"
                    | "std/prelude::Float"
                    | "std/prelude::Char"
                    | "std/prelude::String"
            )
        )
        && resolved.symbols.iter().any(|candidate| {
            candidate.kind == SymbolKind::TypeParameter && candidate.spelling == symbol.spelling
        })
}

/// Disambiguate an actual nominal declaration or checked import whose spelling
/// is a backend primitive. Type parameters, primitive values and ordinary names
/// are unchanged; the resolved owner proves identity at construction sites too.
/// The canonical identity of an imported struct or opaque type, as a type
/// annotation that names it carries.
pub(crate) fn imported_type_canonical(
    resolved: &ResolvedModule,
    owner: SymbolId,
) -> Option<String> {
    aliases::external_canonical(resolved, owner, false)
}

pub(crate) fn nominal_type_ref(
    resolved: &ResolvedModule,
    owner: SymbolId,
    name: &str,
    arguments: Vec<TypedType>,
) -> TypedType {
    fn foreign_owner(
        members: &[seseragi_syntax::SurfaceForeignMember],
        origin: seseragi_syntax::ByteSpan,
    ) -> bool {
        members.iter().any(|member| match member {
            seseragi_syntax::SurfaceForeignMember::OpaqueType { name_span, .. } => {
                *name_span == origin
            }
            seseragi_syntax::SurfaceForeignMember::Namespace { members, .. } => {
                foreign_owner(members, origin)
            }
            _ => false,
        })
    }
    let symbol = resolved.symbols.iter().find(|symbol| symbol.id == owner);
    let nominal = symbol.is_some_and(|symbol| {
        symbol.kind == SymbolKind::Type
            && symbol.spelling == name
            && (resolved.imports.iter().any(|import| {
                import.symbol == owner
                    && import.export.namespace == "type"
                    && import.export.symbol == symbol.canonical.as_deref().unwrap_or("")
                    && matches!(
                        import.export.declaration_kind.as_deref(),
                        Some("struct" | "opaque-struct" | "type" | "newtype" | "opaque-type")
                    )
            }) || resolved
                .foreign_modules
                .iter()
                .any(|foreign| foreign_owner(&foreign.members, symbol.origin))
                || resolved
                    .declarations
                    .iter()
                    .any(|declaration| match declaration {
                        seseragi_syntax::SurfaceDecl::Type { name_span, .. }
                        | seseragi_syntax::SurfaceDecl::Newtype { name_span, .. }
                        | seseragi_syntax::SurfaceDecl::Struct { name_span, .. } => {
                            *name_span == symbol.origin
                        }
                        _ => false,
                    }))
    });
    let selected_primitive =
        symbol.is_some_and(|symbol| primitive_name_is_reused(resolved, symbol));
    if nominal || selected_primitive {
        if let Some(canonical) = symbol.and_then(|symbol| symbol.canonical.clone()) {
            if selected_primitive || carries_its_owner(resolved, name, &canonical) {
                return TypedType::ExternalNamed {
                    name: name.into(),
                    canonical,
                    arguments,
                };
            }
        }
    }
    TypedType::Named {
        name: name.into(),
        arguments,
    }
}

pub(crate) fn is_standard_never_value(value: &SemanticValueType) -> bool {
    intrinsic_primitive_identity(value) == Some("std/prelude::Never")
}

pub(crate) fn semantic_values_are_compatible(
    expected: &SemanticValueType,
    actual: &SemanticValueType,
) -> bool {
    semantic_values_are_compatible_with_never(expected, actual, true)
}

pub(crate) fn semantic_values_are_compatible_without_never(
    expected: &SemanticValueType,
    actual: &SemanticValueType,
) -> bool {
    semantic_values_are_compatible_with_never(expected, actual, false)
}

fn semantic_values_are_compatible_with_never(
    expected: &SemanticValueType,
    actual: &SemanticValueType,
    allow_never: bool,
) -> bool {
    if matches!(expected.type_ref, TypedType::TypeFunction { .. })
        || matches!(actual.type_ref, TypedType::TypeFunction { .. })
    {
        return semantic_values_have_same_identity(expected, actual);
    }
    if allow_never && is_standard_never_value(actual) {
        return true;
    }
    if !matches!(
        (&expected.key, &actual.key),
        (
            SemanticTypeKey::ExternalNominal { .. },
            SemanticTypeKey::ExternalNominal { .. }
        )
    ) && crate::standard::standard_type_coercion(&expected.type_ref, &actual.type_ref)
    {
        return true;
    }
    if let Some(same) = intrinsic_primitive_relation(expected, actual) {
        return same;
    }
    if let (
        TypedType::Record {
            fields: expected_fields,
            ..
        },
        TypedType::Record {
            fields: actual_fields,
            ..
        },
    ) = (&expected.type_ref, &actual.type_ref)
    {
        return match (&expected.key, &actual.key) {
            (SemanticTypeKey::Record(expected), SemanticTypeKey::Record(actual)) => {
                // A field type that is a hole (a type `SES-T0601` already
                // reports) matches any field, as a hole type argument does.
                record_is_compatible_with(expected_fields, actual_fields, |field, _| {
                    expected
                        .get(&field.name)
                        .zip(actual.get(&field.name))
                        .is_some_and(|(expected, actual)| {
                            invariant_arguments_are_compatible(expected, actual)
                        })
                })
            }
            _ => record_is_compatible(expected_fields, actual_fields),
        };
    }
    match (&expected.key, &actual.key) {
        (SemanticTypeKey::Invalid, _) | (_, SemanticTypeKey::Invalid) => true,
        (SemanticTypeKey::TypeParameter(expected), SemanticTypeKey::TypeParameter(actual)) => {
            expected == actual
        }
        (SemanticTypeKey::SchemeParameter(expected), SemanticTypeKey::SchemeParameter(actual)) => {
            expected == actual
        }
        (
            SemanticTypeKey::Function {
                parameter: ep,
                result: er,
            },
            SemanticTypeKey::Function {
                parameter: ap,
                result: ar,
            },
        ) => {
            semantic_values_are_compatible_with_never(ep, ap, false)
                && semantic_values_are_compatible_with_never(er, ar, allow_never)
        }
        (
            SemanticTypeKey::Adt {
                owner: expected_owner,
                arguments: expected_arguments,
            },
            SemanticTypeKey::Adt {
                owner: actual_owner,
                arguments: actual_arguments,
            },
        ) => {
            expected_owner == actual_owner
                && expected_arguments.len() == actual_arguments.len()
                && expected_arguments
                    .iter()
                    .zip(actual_arguments)
                    .all(|(expected, actual)| invariant_arguments_are_compatible(expected, actual))
        }
        (SemanticTypeKey::Adt { .. }, SemanticTypeKey::ExternalNominal { .. })
        | (SemanticTypeKey::ExternalNominal { .. }, SemanticTypeKey::Adt { .. }) => {
            structural_types_are_compatible(&expected.type_ref, &actual.type_ref)
        }
        (SemanticTypeKey::Adt { .. }, _) | (_, SemanticTypeKey::Adt { .. }) => false,
        (
            SemanticTypeKey::Struct {
                owner: expected_owner,
                arguments: expected_arguments,
            },
            SemanticTypeKey::Struct {
                owner: actual_owner,
                arguments: actual_arguments,
            },
        ) => {
            expected_owner == actual_owner
                && expected_arguments.len() == actual_arguments.len()
                && expected_arguments
                    .iter()
                    .zip(actual_arguments)
                    .all(|(expected, actual)| invariant_arguments_are_compatible(expected, actual))
        }
        (SemanticTypeKey::Struct { .. }, SemanticTypeKey::ExternalNominal { .. })
        | (SemanticTypeKey::ExternalNominal { .. }, SemanticTypeKey::Struct { .. }) => {
            structural_types_are_compatible(&expected.type_ref, &actual.type_ref)
        }
        (SemanticTypeKey::Struct { .. }, _) | (_, SemanticTypeKey::Struct { .. }) => false,
        (
            SemanticTypeKey::ExternalNominal {
                canonical: expected_canonical,
                arguments: expected_arguments,
            },
            SemanticTypeKey::ExternalNominal {
                canonical: actual_canonical,
                arguments: actual_arguments,
            },
        ) => {
            (expected_canonical == actual_canonical
                || crate::standard::is_standard_type_coercion_canonical(
                    expected_canonical,
                    actual_canonical,
                ))
                && expected_arguments.len() == actual_arguments.len()
                && if expected_canonical == "std/stream::Stream" {
                    semantic_effect_arguments_are_compatible(expected_arguments, actual_arguments)
                } else {
                    expected_arguments
                        .iter()
                        .zip(actual_arguments)
                        .all(|(expected, actual)| {
                            invariant_arguments_are_compatible(expected, actual)
                        })
                }
        }
        (SemanticTypeKey::ExternalNominal { .. }, _)
        | (_, SemanticTypeKey::ExternalNominal { .. }) => false,
        (
            SemanticTypeKey::NamedGeneric {
                name: expected_name,
                arguments: expected_arguments,
            },
            SemanticTypeKey::NamedGeneric {
                name: actual_name,
                arguments: actual_arguments,
            },
        ) => {
            expected_name == actual_name
                && expected_arguments.len() == actual_arguments.len()
                && if expected_name == "Effect" {
                    semantic_effect_arguments_are_compatible(expected_arguments, actual_arguments)
                } else {
                    expected_arguments
                        .iter()
                        .zip(actual_arguments)
                        .all(|(expected, actual)| {
                            invariant_arguments_are_compatible(expected, actual)
                        })
                }
        }
        (SemanticTypeKey::Application { .. }, _) | (_, SemanticTypeKey::Application { .. }) => {
            semantic_values_have_same_identity(expected, actual)
        }
        (SemanticTypeKey::NamedGeneric { .. }, SemanticTypeKey::Other)
        | (SemanticTypeKey::Other, SemanticTypeKey::NamedGeneric { .. }) => {
            structural_types_are_compatible(&expected.type_ref, &actual.type_ref)
        }
        (SemanticTypeKey::NamedGeneric { .. }, _) | (_, SemanticTypeKey::NamedGeneric { .. }) => {
            false
        }
        (SemanticTypeKey::Tuple(expected_keys), SemanticTypeKey::Tuple(actual_keys)) => {
            let (
                TypedType::Tuple {
                    elements: expected_types,
                },
                TypedType::Tuple {
                    elements: actual_types,
                },
            ) = (&expected.type_ref, &actual.type_ref)
            else {
                return false;
            };
            expected_keys.len() == actual_keys.len()
                && expected_types.len() == actual_types.len()
                && expected_keys.len() == expected_types.len()
                && expected_keys
                    .iter()
                    .zip(actual_keys)
                    .zip(expected_types.iter().zip(actual_types))
                    .all(
                        |((expected_key, actual_key), (expected_type, actual_type))| {
                            semantic_values_are_compatible_with_never(
                                &SemanticValueType {
                                    type_ref: expected_type.clone(),
                                    key: expected_key.clone(),
                                },
                                &SemanticValueType {
                                    type_ref: actual_type.clone(),
                                    key: actual_key.clone(),
                                },
                                allow_never,
                            )
                        },
                    )
        }
        (SemanticTypeKey::Tuple(_), _) | (_, SemanticTypeKey::Tuple(_)) => false,
        _ => structural_types_are_compatible(&expected.type_ref, &actual.type_ref),
    }
}

// An unresolved constructor slot is not a concrete type conversion. Keep the
// existing error-recovery/partial-application behavior, but require exact
// identity for every resolved argument (including record fields).
fn invariant_arguments_are_compatible(
    expected: &SemanticValueType,
    actual: &SemanticValueType,
) -> bool {
    matches!(expected.key, SemanticTypeKey::Invalid)
        || matches!(actual.key, SemanticTypeKey::Invalid)
        || semantic_values_have_same_identity(expected, actual)
}

pub(crate) fn semantic_values_have_same_identity(
    expected: &SemanticValueType,
    actual: &SemanticValueType,
) -> bool {
    if let (
        SemanticTypeKey::TypeFunction {
            parameter_kinds: left,
            body: left_body,
        },
        SemanticTypeKey::TypeFunction {
            parameter_kinds: right,
            body: right_body,
        },
    ) = (&expected.key, &actual.key)
    {
        return left == right && semantic_values_have_same_identity(left_body, right_body);
    }
    if matches!(expected.key, SemanticTypeKey::TypeFunction { .. })
        || matches!(actual.key, SemanticTypeKey::TypeFunction { .. })
    {
        return false;
    }
    if let Some(same) = intrinsic_primitive_relation(expected, actual) {
        return same;
    }
    match (&expected.key, &actual.key) {
        (SemanticTypeKey::Invalid, _) | (_, SemanticTypeKey::Invalid) => false,
        (
            SemanticTypeKey::Function {
                parameter: ep,
                result: er,
            },
            SemanticTypeKey::Function {
                parameter: ap,
                result: ar,
            },
        ) => {
            semantic_values_have_same_identity(ep, ap) && semantic_values_have_same_identity(er, ar)
        }
        (SemanticTypeKey::Function { .. }, SemanticTypeKey::Other)
        | (SemanticTypeKey::Other, SemanticTypeKey::Function { .. }) => {
            structural_types_have_same_identity(&expected.type_ref, &actual.type_ref)
        }
        (
            SemanticTypeKey::Adt {
                owner: expected_owner,
                arguments: expected_arguments,
            },
            SemanticTypeKey::Adt {
                owner: actual_owner,
                arguments: actual_arguments,
            },
        )
        | (
            SemanticTypeKey::Struct {
                owner: expected_owner,
                arguments: expected_arguments,
            },
            SemanticTypeKey::Struct {
                owner: actual_owner,
                arguments: actual_arguments,
            },
        ) => {
            expected_owner == actual_owner
                && semantic_arguments_have_same_identity(expected_arguments, actual_arguments)
        }
        (SemanticTypeKey::Adt { .. }, SemanticTypeKey::ExternalNominal { .. })
        | (SemanticTypeKey::ExternalNominal { .. }, SemanticTypeKey::Adt { .. })
        | (SemanticTypeKey::Struct { .. }, SemanticTypeKey::ExternalNominal { .. })
        | (SemanticTypeKey::ExternalNominal { .. }, SemanticTypeKey::Struct { .. }) => {
            structural_types_have_same_identity(&expected.type_ref, &actual.type_ref)
        }
        (
            SemanticTypeKey::ExternalNominal {
                canonical: expected_canonical,
                arguments: expected_arguments,
            },
            SemanticTypeKey::ExternalNominal {
                canonical: actual_canonical,
                arguments: actual_arguments,
            },
        ) => {
            expected_canonical == actual_canonical
                && semantic_arguments_have_same_identity(expected_arguments, actual_arguments)
        }
        (
            SemanticTypeKey::NamedGeneric {
                name: expected_name,
                arguments: expected_arguments,
            },
            SemanticTypeKey::NamedGeneric {
                name: actual_name,
                arguments: actual_arguments,
            },
        ) => {
            expected_name == actual_name
                && semantic_arguments_have_same_identity(expected_arguments, actual_arguments)
        }
        (SemanticTypeKey::NamedGeneric { .. }, SemanticTypeKey::Other)
        | (SemanticTypeKey::Other, SemanticTypeKey::NamedGeneric { .. }) => {
            structural_types_have_same_identity(&expected.type_ref, &actual.type_ref)
        }
        (SemanticTypeKey::Record(expected_fields), SemanticTypeKey::Record(actual_fields)) => {
            let (
                TypedType::Record {
                    closed: expected_closed,
                    fields: expected_types,
                },
                TypedType::Record {
                    closed: actual_closed,
                    fields: actual_types,
                },
            ) = (&expected.type_ref, &actual.type_ref)
            else {
                return false;
            };
            // Identity stays invariant at every record depth. Compare shape
            // and presence exactly, then use each checked field identity;
            // a raw display-type precheck would erase canonical function leaves.
            expected_closed == actual_closed
                && expected_types.len() == actual_types.len()
                && expected_fields.len() == expected_types.len()
                && actual_fields.len() == actual_types.len()
                && expected_types.iter().all(|field| {
                    actual_types
                        .iter()
                        .find(|actual| actual.name == field.name)
                        .is_some_and(|actual| field.optional == actual.optional)
                        && expected_fields
                            .get(&field.name)
                            .zip(actual_fields.get(&field.name))
                            .is_some_and(|(expected, actual)| {
                                semantic_values_have_same_identity(expected, actual)
                            })
                })
        }
        (SemanticTypeKey::Record(_), _) | (_, SemanticTypeKey::Record(_)) => false,
        (SemanticTypeKey::Tuple(expected_keys), SemanticTypeKey::Tuple(actual_keys)) => {
            let (
                TypedType::Tuple {
                    elements: expected_types,
                },
                TypedType::Tuple {
                    elements: actual_types,
                },
            ) = (&expected.type_ref, &actual.type_ref)
            else {
                return false;
            };
            expected_keys.len() == actual_keys.len()
                && expected_types.len() == actual_types.len()
                && expected_keys.len() == expected_types.len()
                && expected_keys
                    .iter()
                    .zip(actual_keys)
                    .zip(expected_types.iter().zip(actual_types))
                    .all(
                        |((expected_key, actual_key), (expected_type, actual_type))| {
                            semantic_values_have_same_identity(
                                &SemanticValueType {
                                    type_ref: expected_type.clone(),
                                    key: expected_key.clone(),
                                },
                                &SemanticValueType {
                                    type_ref: actual_type.clone(),
                                    key: actual_key.clone(),
                                },
                            )
                        },
                    )
        }
        (
            SemanticTypeKey::Application {
                constructor: left,
                arguments: left_args,
            },
            SemanticTypeKey::Application {
                constructor: right,
                arguments: right_args,
            },
        ) => {
            semantic_values_have_same_identity(left, right)
                && semantic_arguments_have_same_identity(left_args, right_args)
        }
        (SemanticTypeKey::Application { .. }, SemanticTypeKey::NamedGeneric { .. })
        | (SemanticTypeKey::NamedGeneric { .. }, SemanticTypeKey::Application { .. })
        | (SemanticTypeKey::Application { .. }, SemanticTypeKey::Other)
        | (SemanticTypeKey::Other, SemanticTypeKey::Application { .. }) => {
            expected.type_ref == actual.type_ref
        }
        (SemanticTypeKey::RequirementMerge(left), SemanticTypeKey::RequirementMerge(right)) => {
            semantic_arguments_have_same_identity(left, right)
        }
        (SemanticTypeKey::RequirementMerge(_), SemanticTypeKey::Other)
        | (SemanticTypeKey::Other, SemanticTypeKey::RequirementMerge(_))
        | (SemanticTypeKey::Other, SemanticTypeKey::Other) => {
            structural_types_have_same_identity(&expected.type_ref, &actual.type_ref)
        }
        (SemanticTypeKey::TypeParameter(expected), SemanticTypeKey::TypeParameter(actual)) => {
            expected == actual
        }
        (SemanticTypeKey::SchemeParameter(expected), SemanticTypeKey::SchemeParameter(actual)) => {
            expected == actual
        }
        (SemanticTypeKey::TypeParameter(_), SemanticTypeKey::Other)
        | (SemanticTypeKey::Other, SemanticTypeKey::TypeParameter(_))
        | (SemanticTypeKey::SchemeParameter(_), SemanticTypeKey::Other)
        | (SemanticTypeKey::Other, SemanticTypeKey::SchemeParameter(_)) => {
            expected.type_ref == actual.type_ref
        }
        _ => false,
    }
}

/// Literal/standard primitive values already have a checked intrinsic identity
/// (`Other` with the primitive value encoding). Public schemes can retain its
/// explicit canonical owner instead. Compare those two encodings without
/// looking their spelling up again in a caller's nominal or binder scope.
pub(crate) fn intrinsic_primitive_identity(value: &SemanticValueType) -> Option<&'static str> {
    let canonical = match (&value.type_ref, &value.key) {
        (TypedType::Named { name, arguments }, SemanticTypeKey::Other) if arguments.is_empty() => {
            return match name.as_str() {
                "Unit" => Some("std/prelude::Unit"),
                "Never" => Some("std/prelude::Never"),
                "Bool" => Some("std/prelude::Bool"),
                "Int" => Some("std/prelude::Int"),
                "Float" => Some("std/prelude::Float"),
                "Char" => Some("std/prelude::Char"),
                "String" => Some("std/prelude::String"),
                _ => None,
            };
        }
        // Either half can carry the owner alone: a module with its own type
        // spelled Never keeps the Prelude Never under its canonical owner with
        // the intrinsic Other key, and a declaration can spell out a type
        // whose owner only its key retains.
        (
            TypedType::ExternalNamed {
                canonical,
                arguments,
                ..
            },
            SemanticTypeKey::Other,
        ) if arguments.is_empty() => canonical,
        (
            TypedType::Named { name, arguments },
            SemanticTypeKey::ExternalNominal {
                canonical,
                arguments: children,
            },
        ) if arguments.is_empty()
            && children.is_empty()
            && canonical.strip_prefix("std/prelude::") == Some(name) =>
        {
            canonical
        }
        (
            TypedType::ExternalNamed {
                canonical,
                arguments,
                ..
            },
            SemanticTypeKey::ExternalNominal {
                canonical: owner,
                arguments: children,
            },
        ) if canonical == owner && arguments.is_empty() && children.is_empty() => canonical,
        _ => return None,
    };
    match canonical.as_str() {
        "std/prelude::Unit" => Some("std/prelude::Unit"),
        "std/prelude::Never" => Some("std/prelude::Never"),
        "std/prelude::Bool" => Some("std/prelude::Bool"),
        "std/prelude::Int" => Some("std/prelude::Int"),
        "std/prelude::Float" => Some("std/prelude::Float"),
        "std/prelude::Char" => Some("std/prelude::Char"),
        "std/prelude::String" => Some("std/prelude::String"),
        _ => None,
    }
}

fn intrinsic_primitive_relation(
    expected: &SemanticValueType,
    actual: &SemanticValueType,
) -> Option<bool> {
    let binder = |value: &SemanticValueType| {
        matches!(
            value.key,
            SemanticTypeKey::TypeParameter(_) | SemanticTypeKey::SchemeParameter(_)
        )
    };
    match (
        intrinsic_primitive_identity(expected),
        intrinsic_primitive_identity(actual),
    ) {
        (Some(expected), Some(actual)) => Some(expected == actual),
        (Some(_), None) if binder(actual) => Some(false),
        (None, Some(_)) if binder(expected) => Some(false),
        // Unknown/recovery keys, nominal owners and compound types retain the
        // existing dedicated rules. Other alone never proves a primitive.
        _ => None,
    }
}

/// Whether one of two types spelled alike has a builtin type where the other
/// has a type parameter of the same name.
pub(crate) fn confuses_parameter_with_primitive(
    left: &SemanticValueType,
    right: &SemanticValueType,
) -> bool {
    let parameter = |value: &SemanticValueType| {
        matches!(
            value.key,
            SemanticTypeKey::TypeParameter(_) | SemanticTypeKey::SchemeParameter(_)
        )
    };
    // `Never` widens to every type, so it never stands in for a parameter.
    let primitive = |value: &SemanticValueType| {
        intrinsic_primitive_identity(value).is_some_and(|name| name != "std/prelude::Never")
    };
    if (primitive(left) && parameter(right)) || (parameter(left) && primitive(right)) {
        return true;
    }
    let any = |left: &[SemanticValueType], right: &[SemanticValueType]| {
        left.iter()
            .zip(right)
            .any(|(left, right)| confuses_parameter_with_primitive(left, right))
    };
    match (&left.key, &right.key) {
        (
            SemanticTypeKey::Adt { arguments: a, .. }
            | SemanticTypeKey::Struct { arguments: a, .. }
            | SemanticTypeKey::ExternalNominal { arguments: a, .. }
            | SemanticTypeKey::NamedGeneric { arguments: a, .. },
            SemanticTypeKey::Adt { arguments: b, .. }
            | SemanticTypeKey::Struct { arguments: b, .. }
            | SemanticTypeKey::ExternalNominal { arguments: b, .. }
            | SemanticTypeKey::NamedGeneric { arguments: b, .. },
        ) => any(a, b),
        (SemanticTypeKey::Record(a), SemanticTypeKey::Record(b)) => a.iter().any(|(name, left)| {
            b.get(name)
                .is_some_and(|right| confuses_parameter_with_primitive(left, right))
        }),
        (
            SemanticTypeKey::Function {
                parameter: ap,
                result: ar,
            },
            SemanticTypeKey::Function {
                parameter: bp,
                result: br,
            },
        ) => confuses_parameter_with_primitive(ap, bp) || confuses_parameter_with_primitive(ar, br),
        (SemanticTypeKey::Tuple(a), SemanticTypeKey::Tuple(b)) => {
            let (TypedType::Tuple { elements: at }, TypedType::Tuple { elements: bt }) =
                (&left.type_ref, &right.type_ref)
            else {
                return false;
            };
            let values = |types: &[TypedType], keys: &[SemanticTypeKey]| {
                types
                    .iter()
                    .cloned()
                    .zip(keys.iter().cloned())
                    .map(|(type_ref, key)| SemanticValueType { type_ref, key })
                    .collect::<Vec<_>>()
            };
            any(&values(at, a), &values(bt, b))
        }
        _ => false,
    }
}

fn semantic_arguments_have_same_identity(
    expected: &[SemanticValueType],
    actual: &[SemanticValueType],
) -> bool {
    expected.len() == actual.len()
        && expected
            .iter()
            .zip(actual)
            .all(|(expected, actual)| semantic_values_have_same_identity(expected, actual))
}

fn semantic_effect_arguments_are_compatible(
    expected: &[SemanticValueType],
    actual: &[SemanticValueType],
) -> bool {
    let (
        [expected_environment, expected_failure, expected_success],
        [actual_environment, actual_failure, actual_success],
    ) = (expected, actual)
    else {
        return expected.len() == actual.len()
            && expected.iter().zip(actual).all(|(expected, actual)| {
                semantic_values_are_compatible_without_never(expected, actual)
            });
    };
    // Effects that need fewer services can run in a host that supplies the
    // wider expected environment. Only Never can widen the failure type;
    // all other failure types and the success type remain invariant.
    environment_widens(actual_environment, expected_environment)
        && ((matches!(actual_failure.key, SemanticTypeKey::Other)
            && crate::typed::type_ref::is_prelude_never(&actual_failure.type_ref))
            || semantic_values_have_same_identity(expected_failure, actual_failure))
        && semantic_values_have_same_identity(expected_success, actual_success)
}

/// Spec 5.5: an Effect that needs the services of `needed` runs where
/// `supplied` provides each of them. `supplied` may be a restricted merge such
/// as `R & { clock: Clock }`, whose operands together supply the services.
fn environment_widens(needed: &SemanticValueType, supplied: &SemanticValueType) -> bool {
    if semantic_values_are_compatible_without_never(needed, supplied) {
        return true;
    }
    if matches!(&needed.type_ref, TypedType::Record { fields, .. } if fields.is_empty()) {
        return true;
    }
    let SemanticTypeKey::RequirementMerge(operands) = &supplied.key else {
        // A merge written in a signature may keep only its structural form.
        return matches!(supplied.type_ref, TypedType::RequirementMerge { .. })
            && structural_environment_widens(&needed.type_ref, &supplied.type_ref);
    };
    if let SemanticTypeKey::RequirementMerge(needed_operands) = &needed.key {
        return needed_operands
            .iter()
            .all(|operand| environment_widens(operand, supplied));
    }
    operands
        .iter()
        .any(|operand| environment_widens(needed, operand))
        || matches!(&needed.type_ref, TypedType::Record { fields, .. } if fields.iter().all(|field| {
            !field.optional
                && operands.iter().any(|operand| {
                    matches!(&operand.type_ref, TypedType::Record { fields: supplied, .. }
                        if supplied.iter().any(|candidate| {
                            candidate.name == field.name
                                && !candidate.optional
                                && structural_types_have_same_identity(
                                    &candidate.type_ref,
                                    &field.type_ref,
                                )
                        }))
                })
        }))
}

fn record_is_compatible(
    expected: &[crate::TypedRecordField],
    actual: &[crate::TypedRecordField],
) -> bool {
    record_is_compatible_with(expected, actual, |required, found| {
        structural_types_have_same_identity(&required.type_ref, &found.type_ref)
    })
}

fn record_is_compatible_with(
    expected: &[crate::TypedRecordField],
    actual: &[crate::TypedRecordField],
    same: impl Fn(&crate::TypedRecordField, &crate::TypedRecordField) -> bool,
) -> bool {
    expected.iter().all(|required| {
        let found = actual.iter().find(|field| field.name == required.name);
        if required.optional {
            return found.is_none_or(|field| same(required, field));
        }
        found.is_some_and(|field| !field.optional && same(required, field))
    })
}

fn structural_types_are_compatible(expected: &TypedType, actual: &TypedType) -> bool {
    match (expected, actual) {
        (
            TypedType::ExternalNamed {
                canonical: expected_canonical,
                arguments: expected_arguments,
                ..
            },
            TypedType::ExternalNamed {
                canonical: actual_canonical,
                arguments: actual_arguments,
                ..
            },
        ) => {
            expected_canonical == actual_canonical
                && if expected_canonical == "std/stream::Stream" {
                    structural_effect_arguments_are_compatible(expected_arguments, actual_arguments)
                } else {
                    type_arguments_have_same_identity(expected_arguments, actual_arguments)
                }
        }
        (
            TypedType::Named {
                name: expected_name,
                arguments: expected_arguments,
            },
            TypedType::Named {
                name: actual_name,
                arguments: actual_arguments,
            },
        ) => {
            expected_name == actual_name
                && if expected_name == "Effect" {
                    structural_effect_arguments_are_compatible(expected_arguments, actual_arguments)
                } else {
                    type_arguments_have_same_identity(expected_arguments, actual_arguments)
                }
        }
        (
            TypedType::Function {
                parameter: expected_parameter,
                result: expected_result,
            },
            TypedType::Function {
                parameter: actual_parameter,
                result: actual_result,
            },
        ) => {
            structural_types_are_compatible(expected_parameter, actual_parameter)
                && structural_types_are_compatible(expected_result, actual_result)
        }
        (
            TypedType::Record {
                fields: expected_fields,
                ..
            },
            TypedType::Record {
                fields: actual_fields,
                ..
            },
        ) => record_is_compatible(expected_fields, actual_fields),
        (
            TypedType::Tuple {
                elements: expected_elements,
            },
            TypedType::Tuple {
                elements: actual_elements,
            },
        ) => type_arguments_are_compatible(expected_elements, actual_elements),
        _ => expected == actual,
    }
}

fn type_arguments_are_compatible(expected: &[TypedType], actual: &[TypedType]) -> bool {
    expected.len() == actual.len()
        && expected
            .iter()
            .zip(actual)
            .all(|(expected, actual)| structural_types_are_compatible(expected, actual))
}

fn type_arguments_have_same_identity(expected: &[TypedType], actual: &[TypedType]) -> bool {
    expected.len() == actual.len()
        && expected
            .iter()
            .zip(actual)
            .all(|(expected, actual)| structural_types_have_same_identity(expected, actual))
}

fn structural_types_have_same_identity(expected: &TypedType, actual: &TypedType) -> bool {
    match (expected, actual) {
        (TypedType::Record { fields: left, .. }, TypedType::Record { fields: right, .. }) => {
            left.len() == right.len()
                && left.iter().all(|field| {
                    right
                        .iter()
                        .find(|other| other.name == field.name)
                        .is_some_and(|other| {
                            field.optional == other.optional
                                && structural_types_have_same_identity(
                                    &field.type_ref,
                                    &other.type_ref,
                                )
                        })
                })
        }
        (
            TypedType::Named {
                name: left,
                arguments: left_args,
            },
            TypedType::Named {
                name: right,
                arguments: right_args,
            },
        ) => left == right && type_arguments_have_same_identity(left_args, right_args),
        (
            TypedType::ExternalNamed {
                canonical: left,
                arguments: left_args,
                ..
            },
            TypedType::ExternalNamed {
                canonical: right,
                arguments: right_args,
                ..
            },
        ) => left == right && type_arguments_have_same_identity(left_args, right_args),
        (TypedType::Tuple { elements: left }, TypedType::Tuple { elements: right }) => {
            type_arguments_have_same_identity(left, right)
        }
        (
            TypedType::Function {
                parameter: left_parameter,
                result: left_result,
            },
            TypedType::Function {
                parameter: right_parameter,
                result: right_result,
            },
        ) => {
            structural_types_have_same_identity(left_parameter, right_parameter)
                && structural_types_have_same_identity(left_result, right_result)
        }
        _ => expected == actual,
    }
}

fn structural_effect_arguments_are_compatible(
    expected: &[TypedType],
    actual: &[TypedType],
) -> bool {
    let (
        [expected_environment, expected_failure, expected_success],
        [actual_environment, actual_failure, actual_success],
    ) = (expected, actual)
    else {
        return type_arguments_are_compatible(expected, actual);
    };
    structural_environment_widens(actual_environment, expected_environment)
        && (crate::typed::type_ref::is_prelude_never(actual_failure)
            || structural_types_have_same_identity(expected_failure, actual_failure))
        && structural_types_have_same_identity(expected_success, actual_success)
}

/// The structural form of [`environment_widens`].
fn structural_environment_widens(needed: &TypedType, supplied: &TypedType) -> bool {
    if structural_types_are_compatible(needed, supplied) {
        return true;
    }
    if matches!(needed, TypedType::Record { fields, .. } if fields.is_empty()) {
        return true;
    }
    let TypedType::RequirementMerge { operands } = supplied else {
        return false;
    };
    if let TypedType::RequirementMerge {
        operands: needed_operands,
    } = needed
    {
        return needed_operands
            .iter()
            .all(|operand| structural_environment_widens(operand, supplied));
    }
    operands
        .iter()
        .any(|operand| structural_environment_widens(needed, operand))
        || matches!(needed, TypedType::Record { fields, .. } if fields.iter().all(|field| {
            !field.optional
                && operands.iter().any(|operand| {
                    matches!(operand, TypedType::Record { fields: supplied, .. }
                        if supplied.iter().any(|candidate| {
                            candidate.name == field.name
                                && !candidate.optional
                                && structural_types_have_same_identity(
                                    &candidate.type_ref,
                                    &field.type_ref,
                                )
                        }))
                })
        }))
}

#[derive(Clone, Debug)]
pub(crate) struct SemanticAdt {
    pub(crate) name: String,
    pub(crate) external_canonical: Option<String>,
    pub(crate) type_parameters: Vec<SymbolId>,
    pub(crate) type_parameter_names: Vec<String>,
    pub(crate) variants: Vec<SemanticVariant>,
}

#[derive(Clone, Debug)]
pub(crate) struct SemanticVariant {
    pub(crate) constructor: SymbolId,
    pub(crate) canonical: String,
    pub(crate) spelling: String,
    pub(crate) payload: Option<SemanticValueType>,
}

#[derive(Clone, Debug)]
pub(crate) struct SemanticStruct {
    pub(crate) name: String,
    pub(crate) type_parameters: Vec<SymbolId>,
    pub(crate) type_parameter_names: Vec<String>,
    pub(crate) fields: Vec<SemanticStructField>,
    pub(crate) construction_allowed: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct SemanticStructField {
    pub(crate) name: String,
    pub(crate) type_ref: SemanticValueType,
}

#[derive(Clone, Debug)]
pub(crate) struct SemanticConstructorSignature {
    pub(crate) symbol: String,
    pub(crate) type_parameters: Vec<String>,
    pub(crate) parameters: Vec<SemanticValueType>,
    pub(crate) result: SemanticValueType,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SemanticTypeCatalog {
    adts: BTreeMap<SymbolId, SemanticAdt>,
    structs: BTreeMap<SymbolId, SemanticStruct>,
    /// The type parameters of all the `adts` and `structs`.
    declared_parameters: BTreeSet<SymbolId>,
    constructors: BTreeMap<SymbolId, SymbolId>,
    aliases: aliases::AliasCatalog,
    /// The types written with a wrong number or kind of type arguments.
    /// `SES-T0601` or `SES-T0604` already reports each one, so a value is
    /// never compared with them: they become holes, and the rest of the type
    /// still checks and infers.
    arity_mismatches: std::sync::Arc<crate::diagnostics::TypeArityMismatches>,
    /// A type parameter for each builtin primitive type whose name one of the
    /// module reuses.
    primitive_named_parameters: BTreeMap<String, SymbolId>,
}

impl SemanticTypeCatalog {
    pub(crate) fn new(
        resolved: &ResolvedModule,
        arity_mismatches: crate::diagnostics::TypeArityMismatches,
    ) -> Self {
        let declarations = resolved
            .declarations
            .iter()
            .filter_map(|declaration| {
                let (name_span, type_parameters, span) = match declaration {
                    SurfaceDecl::Type {
                        name_span,
                        type_parameters,
                        span,
                        ..
                    }
                    | SurfaceDecl::Newtype {
                        name_span,
                        type_parameters,
                        span,
                        ..
                    } => (name_span, type_parameters, span),
                    _ => return None,
                };
                let symbol = resolved.symbols.iter().find(|symbol| {
                    symbol.kind == SymbolKind::Type && symbol.origin == *name_span
                })?;
                let scope = resolved
                    .scopes
                    .iter()
                    .find(|scope| scope.kind == ScopeKind::Declaration && scope.origin == *span);
                let parameters = scope
                    .map(|scope| {
                        resolved
                            .symbols
                            .iter()
                            .filter(|candidate| {
                                candidate.kind == SymbolKind::TypeParameter
                                    && candidate.scope == scope.id
                            })
                            .map(|candidate| candidate.id)
                            .take(type_parameters.len())
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                Some((
                    (name_span.start, name_span.end),
                    (
                        symbol.id,
                        symbol.spelling.clone(),
                        parameters,
                        type_parameters.clone(),
                    ),
                ))
            })
            .collect::<BTreeMap<_, _>>();
        // Imported owner IDs must be known before local field/payload types
        // are keyed, so their nested arguments retain resolved parameter IDs.
        let owners = declarations
            .values()
            .map(|(owner, ..)| *owner)
            .chain(
                resolved
                    .imports
                    .iter()
                    .filter(|import| imports::is_closed_adt_import(resolved, import))
                    .map(|import| import.symbol),
            )
            .collect::<BTreeSet<_>>();
        let struct_declarations = resolved
            .declarations
            .iter()
            .filter_map(|declaration| {
                let SurfaceDecl::Struct {
                    name_span,
                    type_parameters,
                    fields,
                    span,
                    ..
                } = declaration
                else {
                    return None;
                };
                let symbol = resolved.symbols.iter().find(|symbol| {
                    symbol.kind == SymbolKind::Type && symbol.origin == *name_span
                })?;
                let scope = resolved
                    .scopes
                    .iter()
                    .find(|scope| scope.kind == ScopeKind::Declaration && scope.origin == *span);
                let parameters = scope
                    .map(|scope| {
                        resolved
                            .symbols
                            .iter()
                            .filter(|candidate| {
                                candidate.kind == SymbolKind::TypeParameter
                                    && candidate.scope == scope.id
                            })
                            .map(|candidate| candidate.id)
                            .take(type_parameters.len())
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                Some((
                    symbol.id,
                    symbol.spelling.clone(),
                    parameters,
                    type_parameters.clone(),
                    fields,
                ))
            })
            .collect::<Vec<_>>();
        let struct_owners = struct_declarations
            .iter()
            .map(|(owner, ..)| *owner)
            .chain(
                resolved
                    .imports
                    .iter()
                    .filter(|import| {
                        import.export.namespace == "type"
                            && import.export.declaration_kind.as_deref() == Some("struct")
                    })
                    .map(|import| import.symbol),
            )
            .collect::<BTreeSet<_>>();

        let mut catalog = Self {
            aliases: aliases::AliasCatalog::new(resolved, &arity_mismatches),
            arity_mismatches: std::sync::Arc::new(arity_mismatches),
            primitive_named_parameters: primitive_named_parameters(resolved),
            ..Self::default()
        };
        for (owner, name, parameters, parameter_names) in declarations.values() {
            catalog.adts.insert(
                *owner,
                SemanticAdt {
                    name: name.clone(),
                    external_canonical: match nominal_type_ref(resolved, *owner, name, Vec::new()) {
                        TypedType::ExternalNamed { canonical, .. } => Some(canonical),
                        _ => None,
                    },
                    type_parameters: parameters.clone(),
                    type_parameter_names: parameter_names
                        .iter()
                        .map(|parameter| parameter.name.clone())
                        .collect(),
                    variants: Vec::new(),
                },
            );
        }
        // Local fields and constructor payloads must use the same resolved sum
        // owners as later function annotations. Register only the verified
        // prelude contracts before caching their nested semantic keys.
        catalog.collect_prelude_sum_types(resolved);
        let owners = owners
            .into_iter()
            .chain(catalog.adts.keys().copied())
            .collect::<BTreeSet<_>>();
        for (owner, name, parameters, parameter_names, fields) in struct_declarations {
            let fields = fields
                .iter()
                .map(|field| {
                    let type_ref = catalog.arity_mismatches.holed(&field.type_ref);
                    SemanticStructField {
                        name: field.name.clone(),
                        type_ref: SemanticValueType {
                            type_ref: catalog.aliases.expand(resolved, &type_ref),
                            key: semantic_key_from_type_ref(
                                resolved,
                                &owners,
                                &struct_owners,
                                &catalog.aliases,
                                &type_ref,
                            ),
                        },
                    }
                })
                .collect();
            catalog.structs.insert(
                owner,
                SemanticStruct {
                    name,
                    type_parameters: parameters,
                    type_parameter_names: parameter_names
                        .iter()
                        .map(|parameter| parameter.name.clone())
                        .collect(),
                    fields,
                    construction_allowed: true,
                },
            );
        }
        for declaration in &resolved.declarations {
            let (name_span, variants) = match declaration {
                SurfaceDecl::Type {
                    name_span,
                    variants,
                    ..
                } => (
                    name_span,
                    variants
                        .iter()
                        .map(|variant| (variant.name_span, variant.payload.as_ref()))
                        .collect::<Vec<_>>(),
                ),
                SurfaceDecl::Newtype {
                    name_span,
                    representation,
                    ..
                } => (name_span, vec![(*name_span, Some(representation))]),
                _ => continue,
            };
            let Some((owner, ..)) = declarations.get(&(name_span.start, name_span.end)) else {
                continue;
            };
            let owner = *owner;
            let mut semantic_variants = Vec::new();
            for (variant_span, payload) in variants {
                let Some(symbol) = resolved.symbols.iter().find(|symbol| {
                    symbol.kind == SymbolKind::Constructor && symbol.origin == variant_span
                }) else {
                    continue;
                };
                let Some(canonical) = symbol.canonical.clone() else {
                    continue;
                };
                let payload = payload.map(|payload| {
                    let payload = catalog.arity_mismatches.holed(payload);
                    SemanticValueType {
                        type_ref: catalog.aliases.expand(resolved, &payload),
                        key: semantic_key_from_type_ref(
                            resolved,
                            &owners,
                            &struct_owners,
                            &catalog.aliases,
                            &payload,
                        ),
                    }
                });
                catalog.constructors.insert(symbol.id, owner);
                semantic_variants.push(SemanticVariant {
                    constructor: symbol.id,
                    canonical,
                    spelling: symbol.spelling.clone(),
                    payload,
                });
            }
            if let Some(adt) = catalog.adts.get_mut(&owner) {
                adt.variants = semantic_variants;
            }
        }
        // Register both imported owner families before fixing nested payload
        // keys. A constructor may carry an imported struct, and an imported
        // struct field may carry an imported ADT from the same dependency.
        catalog.collect_imported_structs(resolved);
        catalog.collect_imported_adts(resolved);
        catalog.collect_imported_structs(resolved);
        catalog.collect_imported_adts(resolved);
        catalog.declared_parameters = catalog
            .adts
            .values()
            .map(|adt| &adt.type_parameters)
            .chain(catalog.structs.values().map(|value| &value.type_parameters))
            .flatten()
            .copied()
            .collect();
        catalog.separate_parameter_names(resolved);
        catalog
    }

    pub(crate) fn key_from_type_ref(
        &self,
        resolved: &ResolvedModule,
        type_ref: &TypeRef,
    ) -> SemanticTypeKey {
        self.key_from_read_type_ref(resolved, &self.arity_mismatches.holed(type_ref))
    }

    /// The key of `type_ref` as written, without turning a type with a wrong
    /// number of type arguments into a hole. An inherent impl target names
    /// its owner this way even when it leaves its type arguments out.
    pub(crate) fn key_from_type_ref_as_written(
        &self,
        resolved: &ResolvedModule,
        type_ref: &TypeRef,
    ) -> SemanticTypeKey {
        self.key_from_read_type_ref(
            resolved,
            &crate::diagnostics::TypeArityMismatches::none_reported().holed(type_ref),
        )
    }

    fn key_from_read_type_ref(
        &self,
        resolved: &ResolvedModule,
        type_ref: &TypeRef,
    ) -> SemanticTypeKey {
        let owners = self.adts.keys().copied().collect::<BTreeSet<_>>();
        let struct_owners = self.structs.keys().copied().collect::<BTreeSet<_>>();
        let mut key =
            semantic_key_from_type_ref(resolved, &owners, &struct_owners, &self.aliases, type_ref);
        if !self.primitive_named_parameters.is_empty() {
            // An alias gives its arguments back without the binder they name.
            let parameters = lexical_type_parameters(
                resolved,
                super::effect_analysis::contracts::type_ref_span(type_ref),
            );
            super::surface_expr::bind_type_parameters(
                &mut self.aliases.expand(resolved, type_ref),
                &mut key,
                &parameters,
            );
        }
        key
    }

    pub(crate) fn expand_type_ref(
        &self,
        resolved: &ResolvedModule,
        type_ref: &TypeRef,
    ) -> TypedType {
        self.aliases
            .expand(resolved, &self.arity_mismatches.holed(type_ref))
    }

    pub(crate) fn arity_mismatches(&self) -> &crate::diagnostics::TypeArityMismatches {
        &self.arity_mismatches
    }

    pub(crate) fn key_from_typed_type(
        &self,
        resolved: &ResolvedModule,
        type_ref: &TypedType,
    ) -> SemanticTypeKey {
        match type_ref {
            TypedType::TypeFunction {
                parameter_kinds,
                body,
            } => SemanticTypeKey::TypeFunction {
                parameter_kinds: parameter_kinds.clone(),
                body: Box::new(self.type_function_body_value(resolved, body)),
            },
            TypedType::TypeFunctionParameter { .. } => SemanticTypeKey::Other,
            TypedType::Named { name, arguments } => {
                let owner = bare_name_owner(resolved, name, |owner| {
                    self.adts.contains_key(&owner) || self.structs.contains_key(&owner)
                });
                let arguments = arguments
                    .iter()
                    .map(|argument| SemanticValueType {
                        type_ref: argument.clone(),
                        key: self.key_from_typed_type(resolved, argument),
                    })
                    .collect::<Vec<_>>();
                match owner {
                    Some(owner) if self.adts.contains_key(&owner) => {
                        SemanticTypeKey::Adt { owner, arguments }
                    }
                    Some(owner) => SemanticTypeKey::Struct { owner, arguments },
                    None => named_generic_key(name, arguments),
                }
            }
            TypedType::ExternalNamed {
                canonical,
                arguments,
                ..
            } => {
                let arguments = arguments
                    .iter()
                    .map(|argument| SemanticValueType {
                        type_ref: argument.clone(),
                        key: self.key_from_typed_type(resolved, argument),
                    })
                    .collect::<Vec<_>>();
                match (canonical.as_str(), arguments.len()) {
                    ("std/prelude::Array", 1) => return named_generic_key("Array", arguments),
                    ("std/prelude::List", 1) => return named_generic_key("List", arguments),
                    ("std/prelude::Effect", 3) => return named_generic_key("Effect", arguments),
                    ("std/prelude::Never", 0) => return SemanticTypeKey::Other,
                    _ => {}
                }
                let mut owners = resolved
                    .symbols
                    .iter()
                    .filter(|symbol| {
                        symbol.kind == SymbolKind::Type
                            && symbol.canonical.as_deref() == Some(canonical.as_str())
                            && self.adts.contains_key(&symbol.id)
                    })
                    .map(|symbol| symbol.id);
                let owner = owners.next().filter(|_| owners.next().is_none());
                match owner {
                    Some(owner) => SemanticTypeKey::Adt { owner, arguments },
                    None => {
                        let mut owners = resolved
                            .symbols
                            .iter()
                            .filter(|symbol| {
                                symbol.kind == SymbolKind::Type
                                    && symbol.canonical.as_deref() == Some(canonical.as_str())
                                    && self.structs.contains_key(&symbol.id)
                            })
                            .map(|symbol| symbol.id);
                        let owner = owners.next().filter(|_| owners.next().is_none());
                        match owner {
                            Some(owner) => SemanticTypeKey::Struct { owner, arguments },
                            None => SemanticTypeKey::ExternalNominal {
                                canonical: canonical.clone(),
                                arguments,
                            },
                        }
                    }
                }
            }
            TypedType::Tuple { elements } => SemanticTypeKey::Tuple(
                elements
                    .iter()
                    .map(|element| self.key_from_typed_type(resolved, element))
                    .collect(),
            ),
            TypedType::Hole => SemanticTypeKey::Invalid,
            TypedType::Record { fields, .. } => SemanticTypeKey::Record(
                fields
                    .iter()
                    .map(|field| {
                        (
                            field.name.clone(),
                            SemanticValueType {
                                type_ref: field.type_ref.clone(),
                                key: self.key_from_typed_type(resolved, &field.type_ref),
                            },
                        )
                    })
                    .collect(),
            ),
            TypedType::Function { parameter, result } => SemanticTypeKey::Function {
                parameter: Box::new(SemanticValueType {
                    type_ref: (**parameter).clone(),
                    key: self.key_from_typed_type(resolved, parameter),
                }),
                result: Box::new(SemanticValueType {
                    type_ref: (**result).clone(),
                    key: self.key_from_typed_type(resolved, result),
                }),
            },
            TypedType::RequirementMerge { operands } => SemanticTypeKey::RequirementMerge(
                operands
                    .iter()
                    .map(|operand| SemanticValueType {
                        type_ref: operand.clone(),
                        key: self.key_from_typed_type(resolved, operand),
                    })
                    .collect(),
            ),
        }
    }

    fn type_function_body_value(
        &self,
        resolved: &ResolvedModule,
        type_ref: &TypedType,
    ) -> SemanticValueType {
        let mut key = match type_ref {
            TypedType::Function { parameter, result } => SemanticTypeKey::Function {
                parameter: Box::new(self.type_function_body_value(resolved, parameter)),
                result: Box::new(self.type_function_body_value(resolved, result)),
            },
            TypedType::RequirementMerge { operands } => SemanticTypeKey::RequirementMerge(
                operands
                    .iter()
                    .map(|operand| self.type_function_body_value(resolved, operand))
                    .collect(),
            ),
            _ => self.key_from_typed_type(resolved, type_ref),
        };
        match (&mut key, type_ref) {
            (
                SemanticTypeKey::Adt { arguments, .. }
                | SemanticTypeKey::Struct { arguments, .. }
                | SemanticTypeKey::ExternalNominal { arguments, .. }
                | SemanticTypeKey::NamedGeneric { arguments, .. },
                TypedType::Named {
                    arguments: types, ..
                }
                | TypedType::ExternalNamed {
                    arguments: types, ..
                },
            ) => {
                *arguments = types
                    .iter()
                    .map(|argument| self.type_function_body_value(resolved, argument))
                    .collect();
            }
            (SemanticTypeKey::Record(values), TypedType::Record { fields, .. }) => {
                *values = fields
                    .iter()
                    .map(|field| {
                        (
                            field.name.clone(),
                            self.type_function_body_value(resolved, &field.type_ref),
                        )
                    })
                    .collect();
            }
            (SemanticTypeKey::Tuple(keys), TypedType::Tuple { elements }) => {
                *keys = elements
                    .iter()
                    .map(|element| self.type_function_body_value(resolved, element).key)
                    .collect();
            }
            _ => {}
        }
        SemanticValueType {
            type_ref: type_ref.clone(),
            key,
        }
    }

    pub(crate) fn adt(&self, owner: SymbolId) -> Option<&SemanticAdt> {
        self.adts.get(&owner)
    }

    /// The closed ADT a value of this type belongs to, with its arguments.
    /// A type that names an imported ADT by its canonical identity, such as
    /// the Prelude's `StdinError` whose constructors `std/stdin` exports,
    /// belongs to the same ADT as those constructors.
    pub(crate) fn closed_adt<'key>(
        &self,
        key: &'key SemanticTypeKey,
    ) -> Option<(SymbolId, &'key [SemanticValueType])> {
        match key {
            SemanticTypeKey::Adt { owner, arguments } => Some((*owner, arguments.as_slice())),
            SemanticTypeKey::ExternalNominal {
                canonical,
                arguments,
            } => self
                .adts
                .iter()
                .find(|(_, adt)| adt.external_canonical.as_deref() == Some(canonical.as_str()))
                .map(|(owner, _)| (*owner, arguments.as_slice())),
            _ => None,
        }
    }

    pub(crate) fn struct_type(&self, owner: SymbolId) -> Option<&SemanticStruct> {
        self.structs.get(&owner)
    }

    /// Whether an ADT or a struct declares this type parameter.
    pub(crate) fn declares_parameter(&self, parameter: SymbolId) -> bool {
        self.declared_parameters.contains(&parameter)
    }
}

fn semantic_key_from_type_ref(
    resolved: &ResolvedModule,
    owners: &BTreeSet<SymbolId>,
    struct_owners: &BTreeSet<SymbolId>,
    aliases: &aliases::AliasCatalog,
    type_ref: &TypeRef,
) -> SemanticTypeKey {
    if aliases.expands(resolved, type_ref) {
        if let TypeRef::Named { arguments, .. } = type_ref {
            if let Some(constructor) = aliases.application_template(resolved, type_ref) {
                let key =
                    semantic_key_from_expanded_type(resolved, owners, struct_owners, &constructor);
                let arguments = arguments
                    .iter()
                    .map(|argument| SemanticValueType {
                        type_ref: aliases.expand(resolved, argument),
                        key: semantic_key_from_type_ref(
                            resolved,
                            owners,
                            struct_owners,
                            aliases,
                            argument,
                        ),
                    })
                    .collect::<Vec<_>>();
                // Apply the checked alias body before discarding source spans.
                // Its argument keys retain the caller's declaration binders.
                if let Some(value) = seseragi_syntax::type_functions::apply_type_function(
                    &SemanticValueType {
                        type_ref: constructor,
                        key,
                    },
                    &arguments,
                ) {
                    return value.key;
                }
            }
        }
        let expanded = aliases.expand(resolved, type_ref);
        return semantic_key_from_expanded_type(resolved, owners, struct_owners, &expanded);
    }
    match type_ref {
        TypeRef::Named {
            name,
            arguments,
            span,
        } => {
            let target = resolved
                .references
                .iter()
                .find(|reference| {
                    reference.namespace == SymbolNamespace::Type && reference.origin == *span
                })
                .and_then(|reference| reference.target);
            match target.and_then(|target| {
                resolved
                    .symbols
                    .iter()
                    .find(|symbol| symbol.id == target)
                    .map(|symbol| (target, symbol.kind, symbol.canonical.as_deref()))
            }) {
                Some((owner, SymbolKind::Type, _)) if owners.contains(&owner) => {
                    SemanticTypeKey::Adt {
                        owner,
                        arguments: arguments
                            .iter()
                            .map(|argument| SemanticValueType {
                                type_ref: aliases.expand(resolved, argument),
                                key: semantic_key_from_type_ref(
                                    resolved,
                                    owners,
                                    struct_owners,
                                    aliases,
                                    argument,
                                ),
                            })
                            .collect(),
                    }
                }
                Some((owner, SymbolKind::Type, _)) if struct_owners.contains(&owner) => {
                    SemanticTypeKey::Struct {
                        owner,
                        arguments: arguments
                            .iter()
                            .map(|argument| SemanticValueType {
                                type_ref: aliases.expand(resolved, argument),
                                key: semantic_key_from_type_ref(
                                    resolved,
                                    owners,
                                    struct_owners,
                                    aliases,
                                    argument,
                                ),
                            })
                            .collect(),
                    }
                }
                Some((_, SymbolKind::Prelude, Some(canonical)))
                    if crate::prelude::provider_type_for_prelude(canonical)
                        .is_some_and(|provider| provider.arity as usize == arguments.len()) =>
                {
                    let provider = crate::prelude::provider_type_for_prelude(canonical)
                        .expect("the resolved Prelude provider was checked above");
                    SemanticTypeKey::ExternalNominal {
                        canonical: provider.canonical.into(),
                        arguments: arguments
                            .iter()
                            .map(|argument| SemanticValueType {
                                type_ref: aliases.expand(resolved, argument),
                                key: semantic_key_from_type_ref(
                                    resolved,
                                    owners,
                                    struct_owners,
                                    aliases,
                                    argument,
                                ),
                            })
                            .collect(),
                    }
                }
                Some((target, SymbolKind::Type, Some(canonical)))
                    if crate::prelude::is_external_nominal_type(canonical)
                        || resolved.imports.iter().any(|import| {
                            import.symbol == target
                                && matches!(
                                    import.export.declaration_kind.as_deref(),
                                    Some("opaque-type" | "opaque-struct")
                                )
                        }) =>
                {
                    SemanticTypeKey::ExternalNominal {
                        canonical: canonical.to_owned(),
                        arguments: arguments
                            .iter()
                            .map(|argument| SemanticValueType {
                                type_ref: aliases.expand(resolved, argument),
                                key: semantic_key_from_type_ref(
                                    resolved,
                                    owners,
                                    struct_owners,
                                    aliases,
                                    argument,
                                ),
                            })
                            .collect(),
                    }
                }
                Some((parameter, SymbolKind::TypeParameter, _)) => {
                    if arguments.is_empty() {
                        SemanticTypeKey::TypeParameter(parameter)
                    } else {
                        SemanticTypeKey::Application {
                            constructor: Box::new(SemanticValueType {
                                type_ref: TypedType::Named {
                                    name: name.clone(),
                                    arguments: vec![],
                                },
                                key: SemanticTypeKey::TypeParameter(parameter),
                            }),
                            arguments: arguments
                                .iter()
                                .map(|argument| SemanticValueType {
                                    type_ref: aliases.expand(resolved, argument),
                                    key: semantic_key_from_type_ref(
                                        resolved,
                                        owners,
                                        struct_owners,
                                        aliases,
                                        argument,
                                    ),
                                })
                                .collect(),
                        }
                    }
                }
                _ => named_generic_key(
                    name,
                    arguments
                        .iter()
                        .map(|argument| SemanticValueType {
                            type_ref: aliases.expand(resolved, argument),
                            key: semantic_key_from_type_ref(
                                resolved,
                                owners,
                                struct_owners,
                                aliases,
                                argument,
                            ),
                        })
                        .collect(),
                ),
            }
        }
        TypeRef::Tuple { elements, .. } => SemanticTypeKey::Tuple(
            elements
                .iter()
                .map(|element| {
                    semantic_key_from_type_ref(resolved, owners, struct_owners, aliases, element)
                })
                .collect(),
        ),
        TypeRef::Hole { .. } => SemanticTypeKey::Invalid,
        TypeRef::Record { fields, .. } => SemanticTypeKey::Record(
            fields
                .iter()
                .map(|field| {
                    (
                        field.name.clone(),
                        SemanticValueType {
                            type_ref: aliases.expand(resolved, &field.type_ref),
                            key: semantic_key_from_type_ref(
                                resolved,
                                owners,
                                struct_owners,
                                aliases,
                                &field.type_ref,
                            ),
                        },
                    )
                })
                .collect(),
        ),
        TypeRef::Function {
            parameter, result, ..
        } => SemanticTypeKey::Function {
            parameter: Box::new(SemanticValueType {
                type_ref: aliases.expand(resolved, parameter),
                key: semantic_key_from_type_ref(
                    resolved,
                    owners,
                    struct_owners,
                    aliases,
                    parameter,
                ),
            }),
            result: Box::new(SemanticValueType {
                type_ref: aliases.expand(resolved, result),
                key: semantic_key_from_type_ref(resolved, owners, struct_owners, aliases, result),
            }),
        },
        TypeRef::RequirementMerge { .. } => SemanticTypeKey::Other,
    }
}

fn semantic_key_from_expanded_type(
    resolved: &ResolvedModule,
    owners: &BTreeSet<SymbolId>,
    struct_owners: &BTreeSet<SymbolId>,
    type_ref: &TypedType,
) -> SemanticTypeKey {
    match type_ref {
        TypedType::TypeFunction {
            parameter_kinds,
            body,
        } => SemanticTypeKey::TypeFunction {
            parameter_kinds: parameter_kinds.clone(),
            body: Box::new(SemanticValueType {
                type_ref: (**body).clone(),
                key: semantic_key_from_expanded_type(resolved, owners, struct_owners, body),
            }),
        },
        TypedType::TypeFunctionParameter { .. } => SemanticTypeKey::Other,
        TypedType::Named { name, arguments } => {
            // Expanded alias arguments no longer carry a TypeRef span. Use
            // the checked import's local name and symbol, just as typed values
            // do, so a qualified opaque element keeps its nominal owner.
            let owner = bare_name_owner(resolved, name, |owner| {
                owners.contains(&owner) || struct_owners.contains(&owner)
            });
            let arguments = arguments
                .iter()
                .map(|argument| SemanticValueType {
                    type_ref: argument.clone(),
                    key: semantic_key_from_expanded_type(resolved, owners, struct_owners, argument),
                })
                .collect::<Vec<_>>();
            match owner {
                Some(owner) if owners.contains(&owner) => SemanticTypeKey::Adt { owner, arguments },
                Some(owner) => SemanticTypeKey::Struct { owner, arguments },
                None => named_generic_key(name, arguments),
            }
        }
        TypedType::ExternalNamed {
            canonical,
            arguments,
            ..
        } => {
            let arguments = arguments
                .iter()
                .map(|argument| SemanticValueType {
                    type_ref: argument.clone(),
                    key: semantic_key_from_expanded_type(resolved, owners, struct_owners, argument),
                })
                .collect::<Vec<_>>();
            match (canonical.as_str(), arguments.len()) {
                ("std/prelude::Array", 1) => return named_generic_key("Array", arguments),
                ("std/prelude::List", 1) => return named_generic_key("List", arguments),
                _ => {}
            }
            // Alias expansion has already selected a canonical owner. Recover
            // only a registered closed family; an opaque representation with
            // no visible constructor remains an external nominal.
            let mut candidates = resolved.symbols.iter().filter(|symbol| {
                symbol.kind == SymbolKind::Type
                    && symbol.canonical.as_deref() == Some(canonical.as_str())
                    && (owners.contains(&symbol.id) || struct_owners.contains(&symbol.id))
            });
            let owner = candidates
                .next()
                .filter(|_| candidates.next().is_none())
                .map(|symbol| symbol.id);
            match owner {
                Some(owner) if owners.contains(&owner) => SemanticTypeKey::Adt { owner, arguments },
                Some(owner) => SemanticTypeKey::Struct { owner, arguments },
                None => SemanticTypeKey::ExternalNominal {
                    canonical: canonical.clone(),
                    arguments,
                },
            }
        }
        TypedType::Tuple { elements } => SemanticTypeKey::Tuple(
            elements
                .iter()
                .map(|element| {
                    semantic_key_from_expanded_type(resolved, owners, struct_owners, element)
                })
                .collect(),
        ),
        TypedType::Hole => SemanticTypeKey::Invalid,
        TypedType::Record { fields, .. } => SemanticTypeKey::Record(
            fields
                .iter()
                .map(|field| {
                    (
                        field.name.clone(),
                        SemanticValueType {
                            type_ref: field.type_ref.clone(),
                            key: semantic_key_from_expanded_type(
                                resolved,
                                owners,
                                struct_owners,
                                &field.type_ref,
                            ),
                        },
                    )
                })
                .collect(),
        ),
        TypedType::Function { parameter, result } => SemanticTypeKey::Function {
            parameter: Box::new(SemanticValueType {
                type_ref: (**parameter).clone(),
                key: semantic_key_from_expanded_type(resolved, owners, struct_owners, parameter),
            }),
            result: Box::new(SemanticValueType {
                type_ref: (**result).clone(),
                key: semantic_key_from_expanded_type(resolved, owners, struct_owners, result),
            }),
        },
        TypedType::RequirementMerge { .. } => SemanticTypeKey::Other,
    }
}

fn named_generic_key(name: &str, arguments: Vec<SemanticValueType>) -> SemanticTypeKey {
    // Prelude callables produce the unqualified spelling; public module aliases
    // carry an external name. Both refer to the same opaque iterator identity.
    if name == "Iterator" {
        return SemanticTypeKey::ExternalNominal {
            canonical: "std/prelude::Iterator".to_owned(),
            arguments,
        };
    }
    if arguments.is_empty() {
        SemanticTypeKey::Other
    } else {
        SemanticTypeKey::NamedGeneric {
            name: name.to_owned(),
            arguments,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_intrinsic_encodings_share_an_owner_but_never_a_scoped_binder() {
        for name in ["String", "Int", "Unit"] {
            let literal = SemanticValueType {
                type_ref: TypedType::Named {
                    name: name.into(),
                    arguments: vec![],
                },
                key: SemanticTypeKey::Other,
            };
            let canonical = SemanticValueType {
                type_ref: TypedType::ExternalNamed {
                    name: name.into(),
                    canonical: format!("std/prelude::{name}"),
                    arguments: vec![],
                },
                key: SemanticTypeKey::ExternalNominal {
                    canonical: format!("std/prelude::{name}"),
                    arguments: vec![],
                },
            };
            assert!(semantic_values_are_compatible(&canonical, &literal));
            assert!(semantic_values_have_same_identity(&literal, &canonical));
            for key in [
                SemanticTypeKey::TypeParameter(SymbolId(7)),
                SemanticTypeKey::SchemeParameter(name.into()),
            ] {
                let binder = SemanticValueType {
                    type_ref: literal.type_ref.clone(),
                    key,
                };
                for primitive in [&literal, &canonical] {
                    assert!(!semantic_values_are_compatible(primitive, &binder));
                    assert!(!semantic_values_are_compatible(&binder, primitive));
                    assert!(!semantic_values_have_same_identity(primitive, &binder));
                    assert!(!semantic_values_have_same_identity(&binder, primitive));
                }
                assert!(semantic_values_have_same_identity(&binder, &binder));
            }
            let mut other_owner = canonical.clone();
            other_owner.type_ref = TypedType::ExternalNamed {
                name: name.into(),
                canonical: format!("other::{name}"),
                arguments: vec![],
            };
            other_owner.key = SemanticTypeKey::ExternalNominal {
                canonical: format!("other::{name}"),
                arguments: vec![],
            };
            assert!(!semantic_values_are_compatible(&literal, &other_owner));
            assert!(!semantic_values_have_same_identity(
                &canonical,
                &other_owner
            ));
        }
    }

    #[test]
    fn intrinsic_identity_does_not_reinterpret_unknown_or_invalid_recovery() {
        let literal = SemanticValueType {
            type_ref: TypedType::Named {
                name: "String".into(),
                arguments: vec![],
            },
            key: SemanticTypeKey::Other,
        };
        let recovery = SemanticValueType {
            type_ref: TypedType::Hole,
            key: SemanticTypeKey::Invalid,
        };
        assert!(semantic_values_are_compatible(&literal, &recovery));
        assert!(!semantic_values_have_same_identity(&literal, &recovery));
        let unknown = SemanticValueType {
            type_ref: TypedType::Hole,
            key: SemanticTypeKey::Other,
        };
        assert_eq!(
            semantic_values_are_compatible(&literal, &unknown),
            structural_types_are_compatible(&literal.type_ref, &unknown.type_ref)
        );
    }

    #[test]
    fn function_arguments_retain_scoped_binders_and_nominal_owners() {
        let result = SemanticValueType {
            type_ref: TypedType::Named {
                name: "String".into(),
                arguments: vec![],
            },
            key: SemanticTypeKey::Other,
        };
        let binder = |id| {
            SemanticValueType::function(
                SemanticValueType {
                    type_ref: TypedType::Named {
                        name: "Unit".into(),
                        arguments: vec![],
                    },
                    key: SemanticTypeKey::TypeParameter(SymbolId(id)),
                },
                result.clone(),
            )
        };
        let nominal = |canonical: &str| {
            SemanticValueType::function(
                SemanticValueType {
                    type_ref: TypedType::ExternalNamed {
                        name: "Unit".into(),
                        canonical: canonical.into(),
                        arguments: vec![],
                    },
                    key: SemanticTypeKey::ExternalNominal {
                        canonical: canonical.into(),
                        arguments: vec![],
                    },
                },
                result.clone(),
            )
        };
        for (expected, actual, same) in [
            (binder(1), binder(1), true),
            (binder(1), binder(2), false),
            (binder(1), nominal("std/prelude::Unit"), false),
            (
                nominal("std/prelude::Unit"),
                nominal("fixture/model::Unit"),
                false,
            ),
        ] {
            assert_eq!(semantic_values_are_compatible(&expected, &actual), same);
            assert_eq!(semantic_values_have_same_identity(&expected, &actual), same);
        }
    }

    #[test]
    fn compares_external_nominals_by_canonical_identity_inside_named_generics() {
        let value = |action_name: &str, action_canonical: &str| SemanticValueType {
            type_ref: TypedType::Named {
                name: "Array".to_owned(),
                arguments: vec![TypedType::ExternalNamed {
                    name: "html.Html".to_owned(),
                    canonical: "std/web/html::Html".to_owned(),
                    arguments: vec![TypedType::ExternalNamed {
                        name: action_name.to_owned(),
                        canonical: action_canonical.to_owned(),
                        arguments: Vec::new(),
                    }],
                }],
            },
            key: SemanticTypeKey::Other,
        };
        let expected = value("model.Action", "fixture/model::Action");
        let same = value("Action", "fixture/model::Action");
        let distinct = value("Action", "fixture/other::Action");

        assert!(semantic_values_are_compatible(&expected, &same));
        assert!(semantic_values_have_same_identity(&expected, &same));
        assert!(!semantic_values_are_compatible(&expected, &distinct));
        assert!(!semantic_values_have_same_identity(&expected, &distinct));
    }

    #[test]
    fn accepts_a_hydrated_named_generic_against_the_same_unhydrated_type() {
        let unit = SemanticValueType {
            type_ref: TypedType::Named {
                name: "Unit".to_owned(),
                arguments: Vec::new(),
            },
            key: SemanticTypeKey::Other,
        };
        let effect = TypedType::Named {
            name: "Effect".to_owned(),
            arguments: vec![unit.type_ref.clone()],
        };
        let hydrated = SemanticValueType {
            type_ref: effect.clone(),
            key: SemanticTypeKey::NamedGeneric {
                name: "Effect".to_owned(),
                arguments: vec![unit],
            },
        };
        let unhydrated = SemanticValueType {
            type_ref: effect,
            key: SemanticTypeKey::Other,
        };

        assert!(semantic_values_are_compatible(&hydrated, &unhydrated));
        assert!(semantic_values_have_same_identity(&hydrated, &unhydrated));
    }

    #[test]
    fn widens_effect_requirements_but_keeps_results_invariant() {
        let empty = TypedType::Record {
            fields: Vec::new(),
            closed: true,
        };
        let environment = TypedType::Record {
            fields: vec![crate::TypedRecordField {
                name: "clock".to_owned(),
                type_ref: TypedType::Named {
                    name: "Clock".to_owned(),
                    arguments: Vec::new(),
                },
                optional: false,
            }],
            closed: true,
        };
        let effect = |requirement: TypedType, success: &str| TypedType::Named {
            name: "Effect".to_owned(),
            arguments: vec![
                requirement,
                TypedType::Named {
                    name: "Failure".to_owned(),
                    arguments: Vec::new(),
                },
                TypedType::Named {
                    name: success.to_owned(),
                    arguments: Vec::new(),
                },
            ],
        };

        assert!(structural_types_are_compatible(
            &effect(environment.clone(), "Unit"),
            &effect(empty.clone(), "Unit"),
        ));
        assert!(!structural_types_are_compatible(
            &effect(empty, "Unit"),
            &effect(environment.clone(), "Unit"),
        ));
        assert!(!structural_types_are_compatible(
            &effect(environment.clone(), "Unit"),
            &effect(environment, "String"),
        ));
    }
}
