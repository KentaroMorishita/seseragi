use super::semantic_types::{SemanticTypeKey, SemanticValueType};
use super::TypedResolution;
use crate::{
    SymbolNamespace, TypedCallEvidence, TypedConstraint, TypedInstanceEvidence, TypedType,
};
use seseragi_syntax::{SurfaceConstraint, SurfaceDecl};
use std::collections::{BTreeMap, BTreeSet};

mod imported;
mod local;
mod search;

pub(crate) use search::{rejected_instances, InstanceOrigin, RejectedInstance, Rejection};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ScopedCallEvidence {
    trait_identity: String,
    constraint: TypedConstraint,
    index: usize,
    // Preserve the declaration's binder identities before a nested body can
    // shadow their spelling. Synthetic let/derived frames are not certified
    // as already-available source parameters by this metadata.
    source_arguments: Option<Vec<SemanticValueType>>,
}

impl ScopedCallEvidence {
    pub(super) fn deferred_parameter_matches(
        &self,
        index: usize,
        trait_identity: &str,
        constraint: &TypedConstraint,
    ) -> bool {
        self.source_arguments.is_none()
            && self.index == index
            && self.trait_identity == trait_identity
            && self.constraint == *constraint
    }

    pub(crate) fn index(&self) -> usize {
        self.index
    }

    pub(super) fn available_parameter_matches(
        &self,
        index: usize,
        trait_identity: &str,
        arguments: &[SemanticValueType],
    ) -> bool {
        self.index == index
            && self.trait_identity == trait_identity
            && self.source_arguments.as_ref().is_some_and(|declared| {
                declared.len() == arguments.len()
                    && declared
                        .iter()
                        .zip(arguments)
                        .all(|(a, b)| same_source_type_identity(&a.key, &b.key))
            })
    }
}

fn same_source_type_identity(left: &SemanticTypeKey, right: &SemanticTypeKey) -> bool {
    let arguments_match = |left: &[SemanticValueType], right: &[SemanticValueType]| {
        left.len() == right.len()
            && left
                .iter()
                .zip(right)
                .all(|(a, b)| same_source_type_identity(&a.key, &b.key))
    };
    match (left, right) {
        (SemanticTypeKey::TypeParameter(a), SemanticTypeKey::TypeParameter(b)) => a == b,
        (
            SemanticTypeKey::Adt {
                owner: a,
                arguments: aa,
            },
            SemanticTypeKey::Adt {
                owner: b,
                arguments: ba,
            },
        )
        | (
            SemanticTypeKey::Struct {
                owner: a,
                arguments: aa,
            },
            SemanticTypeKey::Struct {
                owner: b,
                arguments: ba,
            },
        ) => a == b && arguments_match(aa, ba),
        (
            SemanticTypeKey::ExternalNominal {
                canonical: a,
                arguments: aa,
            },
            SemanticTypeKey::ExternalNominal {
                canonical: b,
                arguments: ba,
            },
        ) => a == b && arguments_match(aa, ba),
        (
            SemanticTypeKey::NamedGeneric {
                name: a,
                arguments: aa,
            },
            SemanticTypeKey::NamedGeneric {
                name: b,
                arguments: ba,
            },
        ) => {
            a == b && crate::prelude::type_constructor_arity(a).is_some() && arguments_match(aa, ba)
        }
        (
            SemanticTypeKey::Application {
                constructor: a,
                arguments: aa,
            },
            SemanticTypeKey::Application {
                constructor: b,
                arguments: ba,
            },
        ) => same_source_type_identity(&a.key, &b.key) && arguments_match(aa, ba),
        (SemanticTypeKey::Tuple(a), SemanticTypeKey::Tuple(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|(a, b)| same_source_type_identity(a, b))
        }
        // Record keys omit row closedness. They cannot certify exact source
        // constraint identity, including when nested in another type.
        _ => false,
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ResolvedCallConstraint {
    pub(crate) trait_identity: String,
    pub(crate) constraint: TypedConstraint,
}

pub(crate) fn scoped_call_evidence(
    constraints: &[SurfaceConstraint],
    resolution: &TypedResolution<'_>,
) -> Vec<ScopedCallEvidence> {
    scoped_call_evidence_from(constraints, resolution, 0)
}

pub(crate) fn scoped_call_evidence_from(
    constraints: &[SurfaceConstraint],
    resolution: &TypedResolution<'_>,
    start_index: usize,
) -> Vec<ScopedCallEvidence> {
    constraints
        .iter()
        .enumerate()
        .filter_map(|(index, constraint)| {
            let target = resolution.target(constraint.name_span, SymbolNamespace::Trait)?;
            let trait_identity = resolution.symbol(target)?.canonical.clone()?;
            let typed = TypedConstraint {
                name: constraint.name.clone(),
                arguments: constraint
                    .arguments
                    .iter()
                    .map(|argument| {
                        super::type_ref::typed_type_from_type_ref(resolution.resolved(), argument)
                    })
                    .collect(),
            };
            let mut evidence = vec![ScopedCallEvidence {
                trait_identity,
                constraint: typed.clone(),
                index: start_index + index,
                source_arguments: Some(
                    constraint
                        .arguments
                        .iter()
                        .map(|argument| resolution.semantic_value_from_type_ref(argument))
                        .collect(),
                ),
            }];
            evidence.extend(
                expanded_supertrait_constraints(constraint.name_span, &typed.arguments, resolution)
                    .into_iter()
                    .map(|supertrait| ScopedCallEvidence {
                        trait_identity: supertrait.trait_identity,
                        constraint: supertrait.constraint,
                        index: start_index + index,
                        source_arguments: None,
                    }),
            );
            Some(evidence)
        })
        .flatten()
        .collect()
}

/// The enclosing declaration's evidence that a local function's own `where`
/// would otherwise hide.
///
/// A local function with its own constraints receives its own dictionaries,
/// numbered from 0, so the enclosing dictionaries are not visible by index.
/// Each enclosing constraint the local function does not restate becomes an
/// extra constraint of the local function, numbered after its own. Callers
/// in the enclosing body then pass the enclosing dictionary, as if the
/// constraint had been written in the local `where`.
///
/// Returns the renumbered evidence, supertrait expansions included, and the
/// added constraints in parameter order.
pub(crate) fn inherited_call_evidence(
    enclosing: &[ScopedCallEvidence],
    own: &[ScopedCallEvidence],
    own_count: usize,
) -> (Vec<ScopedCallEvidence>, Vec<(TypedConstraint, String)>) {
    let mut seen = BTreeSet::new();
    let mut kept = Vec::<usize>::new();
    let mut added = Vec::new();
    // `scoped_call_evidence_from` lists a constraint before its supertrait
    // expansions, so the first entry of an index is the declared constraint.
    for evidence in enclosing {
        if !seen.insert(evidence.index) {
            continue;
        }
        let restated = own.iter().any(|own| {
            own.trait_identity == evidence.trait_identity && own.constraint == evidence.constraint
        });
        if restated {
            continue;
        }
        kept.push(evidence.index);
        // The enclosing dictionary parameter was declared with aliases
        // expanded, so the added constraint must name the same types.
        let constraint = TypedConstraint {
            name: evidence.constraint.name.clone(),
            arguments: evidence.source_arguments.as_ref().map_or_else(
                || evidence.constraint.arguments.clone(),
                |arguments| {
                    arguments
                        .iter()
                        .map(|argument| argument.type_ref.clone())
                        .collect()
                },
            ),
        };
        added.push((constraint, evidence.trait_identity.clone()));
    }
    let renumbered = enclosing
        .iter()
        .filter_map(|evidence| {
            let position = kept.iter().position(|index| *index == evidence.index)?;
            Some(ScopedCallEvidence {
                index: own_count + position,
                ..evidence.clone()
            })
        })
        .collect();
    (renumbered, added)
}

pub(crate) fn scoped_resolved_call_evidence(
    constraints: &[ResolvedCallConstraint],
    resolution: &TypedResolution<'_>,
    start_index: usize,
) -> Vec<ScopedCallEvidence> {
    constraints
        .iter()
        .enumerate()
        .flat_map(|(index, constraint)| {
            let mut evidence = vec![ScopedCallEvidence {
                trait_identity: constraint.trait_identity.clone(),
                constraint: constraint.constraint.clone(),
                index: start_index + index,
                source_arguments: None,
            }];
            if let Some(origin) = trait_origin(resolution, &constraint.trait_identity) {
                evidence.extend(
                    expanded_supertrait_constraints(
                        origin,
                        &constraint.constraint.arguments,
                        resolution,
                    )
                    .into_iter()
                    .map(|supertrait| ScopedCallEvidence {
                        trait_identity: supertrait.trait_identity,
                        constraint: supertrait.constraint,
                        index: start_index + index,
                        source_arguments: None,
                    }),
                );
            }
            evidence
        })
        .collect()
}

pub(crate) fn direct_supertrait_constraints(
    trait_origin: seseragi_syntax::ByteSpan,
    arguments: &[TypedType],
    resolution: &TypedResolution<'_>,
) -> Vec<ResolvedCallConstraint> {
    direct_supertrait_constraints_inner(trait_origin, arguments, resolution).unwrap_or_default()
}

fn expanded_supertrait_constraints(
    origin: seseragi_syntax::ByteSpan,
    arguments: &[TypedType],
    resolution: &TypedResolution<'_>,
) -> Vec<ResolvedCallConstraint> {
    fn visit(
        direct: Vec<ResolvedCallConstraint>,
        resolution: &TypedResolution<'_>,
        visited: &mut BTreeSet<String>,
        output: &mut Vec<ResolvedCallConstraint>,
    ) {
        for supertrait in direct {
            if !visited.insert(supertrait.trait_identity.clone()) {
                continue;
            }
            let nested = direct_supertrait_constraints_for_identity(
                &supertrait.trait_identity,
                &supertrait.constraint.arguments,
                resolution,
            );
            visit(nested, resolution, visited, output);
            output.push(supertrait);
        }
    }

    let mut output = Vec::new();
    visit(
        direct_supertrait_constraints(origin, arguments, resolution),
        resolution,
        &mut BTreeSet::new(),
        &mut output,
    );
    output
}

fn direct_supertrait_constraints_inner(
    trait_origin: seseragi_syntax::ByteSpan,
    arguments: &[TypedType],
    resolution: &TypedResolution<'_>,
) -> Option<Vec<ResolvedCallConstraint>> {
    let symbol = resolution
        .target(trait_origin, SymbolNamespace::Trait)
        .and_then(|target| resolution.symbol(target))
        .or_else(|| {
            resolution.resolved().symbols.iter().find(|symbol| {
                symbol.namespace == SymbolNamespace::Trait && symbol.origin == trait_origin
            })
        })?;
    if let Some(identity) = symbol.canonical.as_deref() {
        if crate::prelude::trait_by_canonical(identity).is_some() {
            return Some(direct_supertrait_constraints_for_identity(
                identity, arguments, resolution,
            ));
        }
    }
    let Some((parameters, constraints)) =
        resolution.resolved().declarations.iter().find_map(|decl| {
            let SurfaceDecl::Trait {
                name_span,
                type_parameters,
                constraints,
                ..
            } = decl
            else {
                return None;
            };
            (*name_span == symbol.origin).then_some((type_parameters, constraints))
        })
    else {
        return imported_supertrait_constraints(symbol.id, arguments, resolution);
    };
    if parameters.len() != arguments.len() {
        return None;
    }
    let substitutions = parameters
        .iter()
        .zip(arguments)
        .map(|(parameter, argument)| (parameter.name.clone(), argument.clone()))
        .collect::<BTreeMap<_, _>>();
    Some(
        constraints
            .iter()
            .filter_map(|constraint| {
                let target = resolution.target(constraint.name_span, SymbolNamespace::Trait)?;
                let trait_identity = resolution.symbol(target)?.canonical.clone()?;
                Some(ResolvedCallConstraint {
                    trait_identity,
                    constraint: TypedConstraint {
                        name: constraint.name.clone(),
                        arguments: constraint
                            .arguments
                            .iter()
                            .map(|argument| {
                                super::type_ref::typed_type_from_type_ref(
                                    resolution.resolved(),
                                    argument,
                                )
                            })
                            .map(|argument| {
                                super::functions::substitute_type_parameters(
                                    &argument,
                                    &substitutions,
                                )
                            })
                            .collect(),
                    },
                })
            })
            .collect(),
    )
}

/// The parents of an imported trait, read from the `where` clause its
/// provider published in the module interface.
fn imported_supertrait_constraints(
    symbol: crate::SymbolId,
    arguments: &[TypedType],
    resolution: &TypedResolution<'_>,
) -> Option<Vec<ResolvedCallConstraint>> {
    let import = resolution.resolved().imports.iter().find(|import| {
        import.symbol == symbol
            && import.export.namespace == "trait"
            && import.export.declaration_kind.as_deref() == Some("trait")
    })?;
    let scheme = &import.export.scheme;
    if scheme.type_parameters.len() != arguments.len() {
        return None;
    }
    let substitutions = scheme
        .type_parameters
        .iter()
        .zip(arguments)
        .map(|(parameter, argument)| (parameter.name.clone(), argument.clone()))
        .collect::<BTreeMap<_, _>>();
    scheme
        .constraints
        .iter()
        .map(|constraint| {
            let trait_identity = constraint
                .trait_identity
                .clone()
                .or_else(|| {
                    import
                        .contract_trait_bindings
                        .iter()
                        .flatten()
                        .find(|binding| binding.spelling == constraint.name)
                        .map(|binding| binding.canonical.clone())
                })
                .or_else(|| {
                    crate::prelude::trait_by_name(&constraint.name)
                        .map(|declaration| declaration.canonical.to_owned())
                })?;
            Some(ResolvedCallConstraint {
                trait_identity,
                constraint: TypedConstraint {
                    name: constraint.name.clone(),
                    arguments: constraint
                        .arguments
                        .iter()
                        .cloned()
                        .map(super::type_ref::typed_type_from_interface_type)
                        .map(|argument| {
                            argument.map(|argument| {
                                super::functions::substitute_type_parameters(
                                    &argument,
                                    &substitutions,
                                )
                            })
                        })
                        .collect::<Option<Vec<_>>>()?,
                },
            })
        })
        .collect()
}

fn direct_supertrait_constraints_for_identity(
    trait_identity: &str,
    arguments: &[TypedType],
    resolution: &TypedResolution<'_>,
) -> Vec<ResolvedCallConstraint> {
    if let Some(trait_spec) = crate::prelude::trait_by_canonical(trait_identity) {
        let Some(supertrait_name) = trait_spec.supertrait else {
            return Vec::new();
        };
        let Some(supertrait) = crate::prelude::trait_by_name(supertrait_name) else {
            return Vec::new();
        };
        if arguments.len() != trait_spec.type_parameters.len()
            || arguments.len() != supertrait.type_parameters.len()
        {
            return Vec::new();
        }
        return vec![ResolvedCallConstraint {
            trait_identity: supertrait.canonical.to_owned(),
            constraint: TypedConstraint {
                name: supertrait.name.to_owned(),
                arguments: arguments.to_vec(),
            },
        }];
    }
    trait_origin(resolution, trait_identity)
        .and_then(|origin| direct_supertrait_constraints_inner(origin, arguments, resolution))
        .unwrap_or_default()
}

fn trait_origin(
    resolution: &TypedResolution<'_>,
    trait_identity: &str,
) -> Option<seseragi_syntax::ByteSpan> {
    resolution.resolved().symbols.iter().find_map(|symbol| {
        (symbol.namespace == SymbolNamespace::Trait
            && symbol.canonical.as_deref() == Some(trait_identity))
        .then_some(symbol.origin)
    })
}

/// Selects evidence for constraints attached to a saturated function call.
///
/// This is deliberately a small registry boundary. The first implemented
/// standard instances are registered here; local and imported instance
/// search can extend this module without teaching expression typing about
/// compiler-private standard names.
pub(crate) fn select_call_evidence(
    constraints: &[TypedConstraint],
) -> Result<Vec<TypedCallEvidence>, TypedConstraint> {
    constraints
        .iter()
        .cloned()
        .map(|constraint| {
            let evidence =
                select_standard_instance(None, &constraint).ok_or_else(|| constraint.clone())?;
            Ok(TypedCallEvidence {
                trait_identity: crate::prelude::trait_by_name(&constraint.name)
                    .map(|declaration| declaration.canonical.to_owned()),
                constraint,
                evidence,
            })
        })
        .collect()
}

pub(crate) fn select_function_call_evidence(
    constraints: &[TypedConstraint],
    trait_identities: &[Option<String>],
    resolution: &TypedResolution<'_>,
    scoped: &[ScopedCallEvidence],
) -> Result<Vec<TypedCallEvidence>, TypedConstraint> {
    let selected = constraints
        .iter()
        .cloned()
        .enumerate()
        .map(|(index, constraint)| {
            let trait_identity = trait_identities.get(index).and_then(Option::as_deref);
            let evidence = match trait_identity {
                Some(trait_identity) => {
                    select_resolved_evidence(&constraint, trait_identity, resolution, scoped)
                }
                // Standard operations such as `reduce` do not resolve through
                // a source trait method, but their constraint can still be
                // satisfied by evidence supplied by a generic caller or by a
                // user instance. Contextual selection already includes the
                // standard ABI fallback and rejects shadowed nominal heads.
                // Retrying without scope would bypass that rejection.
                None => {
                    let trait_identity = format!("std/prelude::{}", constraint.name);
                    select_resolved_evidence(&constraint, &trait_identity, resolution, scoped)
                }
            }
            .ok_or_else(|| {
                let resolved_trait_identity = trait_identity
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("std/prelude::{}", constraint.name));
                missing_standard_requirement(
                    &constraint,
                    &resolved_trait_identity,
                    resolution,
                    scoped,
                )
                .unwrap_or_else(|| constraint.clone())
            })?;
            Ok(TypedCallEvidence {
                trait_identity: Some(
                    trait_identity
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("std/prelude::{}", constraint.name)),
                ),
                constraint,
                evidence,
            })
        })
        .collect::<Vec<Result<TypedCallEvidence, TypedConstraint>>>();
    // A trait that nothing declares is reported where the constraint names
    // it, so another constraint that fails is the one to report here.
    let is_declared = |index: usize, constraint: &TypedConstraint| {
        trait_identities.get(index).is_some_and(Option::is_some)
            || crate::prelude::trait_by_name(&constraint.name).is_some()
    };
    let mut first_missing = None;
    for (index, result) in selected.iter().enumerate() {
        if let Err(missing) = result {
            if is_declared(index, &constraints[index]) {
                return Err(missing.clone());
            }
            first_missing.get_or_insert_with(|| missing.clone());
        }
    }
    match first_missing {
        Some(missing) => Err(missing),
        None => selected.into_iter().collect(),
    }
}

fn missing_standard_requirement(
    constraint: &TypedConstraint,
    trait_identity: &str,
    resolution: &TypedResolution<'_>,
    scoped: &[ScopedCallEvidence],
) -> Option<TypedConstraint> {
    if trait_identity != format!("std/prelude::{}", constraint.name) {
        return None;
    }
    let [type_ref] = constraint.arguments.as_slice() else {
        return None;
    };
    if crate::prelude::structural_standard_instance_identity(trait_identity, type_ref).is_some() {
        return structural_standard_requirements(&constraint.name, type_ref)?
            .into_iter()
            .find_map(|required| {
                let required_trait_identity = format!("std/prelude::{}", required.name);
                select_resolved_evidence(&required, &required_trait_identity, resolution, scoped)
                    .is_none()
                    .then(|| {
                        missing_standard_requirement(
                            &required,
                            &required_trait_identity,
                            resolution,
                            scoped,
                        )
                        .unwrap_or(required)
                    })
            });
    }
    let standard_type_ref =
        if crate::prelude::standard_instance(&constraint.name, type_ref).is_some() {
            type_ref.clone()
        } else {
            contextual_standard_type_ref(type_ref, resolution)
        };
    let instance = crate::prelude::standard_instance(&constraint.name, &standard_type_ref)?;
    if standard_type_is_shadowed(instance, type_ref, resolution) {
        return None;
    }
    let requirements = crate::prelude::standard_instance_constraints(instance, &standard_type_ref)?;
    requirements.into_iter().find_map(|required| {
        let required_trait_identity = format!("std/prelude::{}", required.name);
        select_resolved_evidence(&required, &required_trait_identity, resolution, scoped)
            .is_none()
            .then(|| {
                missing_standard_requirement(
                    &required,
                    &required_trait_identity,
                    resolution,
                    scoped,
                )
                .unwrap_or(required)
            })
    })
}

fn select_resolved_evidence(
    constraint: &TypedConstraint,
    trait_identity: &str,
    resolution: &TypedResolution<'_>,
    scoped: &[ScopedCallEvidence],
) -> Option<TypedInstanceEvidence> {
    select_resolved_evidence_with_stack(
        constraint,
        trait_identity,
        resolution,
        scoped,
        &mut Vec::new(),
    )
}

pub(crate) fn select_derived_instance_evidence(
    constraint: &TypedConstraint,
    trait_identity: &str,
    requirements: &[TypedConstraint],
    resolution: &TypedResolution<'_>,
) -> Option<TypedInstanceEvidence> {
    // A derived requirement names the declaration's own type parameters. When
    // one is spelled like a builtin (`type C<Int>`), its display name must not
    // be read again as that builtin: a payload `Int` reached through an alias
    // is the builtin and needs its own dictionary (#1812).
    let source_arguments = |arguments: &[TypedType]| {
        (!resolution.primitive_named_parameters().is_empty()).then(|| {
            arguments
                .iter()
                .map(|argument| evidence_value(argument, resolution))
                .collect::<Vec<_>>()
        })
    };
    let scoped = requirements
        .iter()
        .cloned()
        .enumerate()
        .flat_map(|(index, constraint)| {
            let trait_identity = format!("std/prelude::{}", constraint.name);
            let inherited = direct_supertrait_constraints_for_identity(
                &trait_identity,
                &constraint.arguments,
                resolution,
            )
            .into_iter()
            .map(|required| ScopedCallEvidence {
                trait_identity: required.trait_identity,
                source_arguments: source_arguments(&required.constraint.arguments),
                constraint: required.constraint,
                index,
            })
            .collect::<Vec<_>>();
            std::iter::once(ScopedCallEvidence {
                trait_identity,
                source_arguments: source_arguments(&constraint.arguments),
                constraint,
                index,
            })
            .chain(inherited)
        })
        .collect::<Vec<_>>();
    select_resolved_evidence(constraint, trait_identity, resolution, &scoped)
}

pub(super) fn select_resolved_evidence_with_stack(
    constraint: &TypedConstraint,
    trait_identity: &str,
    resolution: &TypedResolution<'_>,
    scoped: &[ScopedCallEvidence],
    stack: &mut Vec<(String, Vec<TypedType>)>,
) -> Option<TypedInstanceEvidence> {
    let key = (trait_identity.to_owned(), constraint.arguments.clone());
    if stack.contains(&key) {
        return None;
    }
    stack.push(key);
    let selected =
        select_resolved_evidence_inner(constraint, trait_identity, resolution, scoped, stack);
    stack.pop();
    selected
}

fn select_resolved_evidence_inner(
    constraint: &TypedConstraint,
    trait_identity: &str,
    resolution: &TypedResolution<'_>,
    scoped: &[ScopedCallEvidence],
    stack: &mut Vec<(String, Vec<TypedType>)>,
) -> Option<TypedInstanceEvidence> {
    if let Some(parameter) = scoped.iter().find(|available| {
        available.trait_identity == trait_identity
            && available.constraint.arguments.len() == constraint.arguments.len()
            && available
                .constraint
                .arguments
                .iter()
                .zip(&constraint.arguments)
                .enumerate()
                .all(|(index, (argument, required))| {
                    // An unchanged scoped constraint still denotes its
                    // declaration, including an erased caller type parameter.
                    if argument == required {
                        return true;
                    }
                    // Source constraints already carry their declaration's
                    // binder/owner identity. Looking their spelling up again
                    // can turn a parameter named Bool into Prelude Bool and
                    // capture a dictionary selected for a literal result.
                    let declared = available
                        .source_arguments
                        .as_ref()
                        .and_then(|arguments| arguments.get(index));
                    let recovered;
                    let argument = if let Some(declared) = declared {
                        declared
                    } else {
                        recovered = resolution.semantic_value_from_typed_type(argument);
                        &recovered
                    };
                    super::semantic_types::semantic_values_are_compatible_without_never(
                        argument,
                        &resolution.semantic_value_from_typed_type(required),
                    ) || !resolution.primitive_named_parameters().is_empty()
                        && super::semantic_types::semantic_values_are_compatible_without_never(
                            &evidence_value(&argument.type_ref, resolution),
                            &evidence_value(required, resolution),
                        )
                })
    }) {
        return Some(TypedInstanceEvidence::Parameter {
            index: parameter.index,
        });
    }
    local::select_local_instance_in_context(trait_identity, constraint, resolution, scoped, stack)
        .or_else(|| {
            imported::select_imported_instance_in_context(
                trait_identity,
                constraint,
                resolution,
                scoped,
                stack,
            )
        })
        .or_else(|| {
            select_contextual_standard_instance(
                trait_identity,
                constraint,
                resolution,
                scoped,
                stack,
            )
        })
}

fn select_contextual_standard_instance(
    trait_identity: &str,
    constraint: &TypedConstraint,
    resolution: &TypedResolution<'_>,
    scoped: &[ScopedCallEvidence],
    stack: &mut Vec<(String, Vec<TypedType>)>,
) -> Option<TypedInstanceEvidence> {
    if trait_identity != format!("std/prelude::{}", constraint.name) {
        return select_standard_instance(Some(trait_identity), constraint);
    }
    let [type_ref] = constraint.arguments.as_slice() else {
        return (!confuses_type_parameter(constraint, resolution))
            .then(|| select_standard_instance(Some(trait_identity), constraint))
            .flatten();
    };
    // Primitive heads also occur in the special (non-generic) registry. A
    // lexical nominal with that display name must not reach either registry.
    if matches!(type_ref, TypedType::Named {name, arguments} if arguments.is_empty() && matches!(name.as_str(), "Unit" | "Bool" | "Int" | "Float" | "Char" | "String"))
        && (primitive_display_parameter_is_shadowed(type_ref, resolution)
            || !matches!(
                resolution.semantic_value_from_typed_type(type_ref).key,
                super::semantic_types::SemanticTypeKey::Other
            ))
    {
        return None;
    }
    if let Some(identity) =
        crate::prelude::structural_standard_instance_identity(trait_identity, type_ref)
    {
        let evidence_arguments = structural_standard_requirements(&constraint.name, type_ref)?
            .into_iter()
            .map(|required| {
                let required_trait_identity = format!("std/prelude::{}", required.name);
                let evidence = select_resolved_evidence_with_stack(
                    &required,
                    &required_trait_identity,
                    resolution,
                    scoped,
                    stack,
                )?;
                Some(TypedCallEvidence {
                    trait_identity: Some(required_trait_identity),
                    constraint: required,
                    evidence,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        return Some(TypedInstanceEvidence::Standard {
            identity: identity.to_owned(),
            type_arguments: vec![type_ref.clone()],
            evidence_arguments,
        });
    }
    let standard_type_ref =
        if crate::prelude::standard_instance(&constraint.name, type_ref).is_some() {
            type_ref.clone()
        } else {
            contextual_standard_type_ref(type_ref, resolution)
        };
    let Some(instance) = crate::prelude::standard_instance(&constraint.name, &standard_type_ref)
    else {
        return select_standard_instance(Some(trait_identity), constraint);
    };
    if standard_type_is_shadowed(instance, type_ref, resolution) {
        return None;
    }
    let requirements = crate::prelude::standard_instance_constraints(instance, &standard_type_ref)?;
    if requirements.is_empty() {
        return Some(standard_evidence(instance.identity.to_owned()));
    }
    let evidence_arguments = requirements
        .into_iter()
        .map(|required| {
            let required_trait_identity = format!("std/prelude::{}", required.name);
            let evidence = select_resolved_evidence_with_stack(
                &required,
                &required_trait_identity,
                resolution,
                scoped,
                stack,
            )?;
            Some(TypedCallEvidence {
                trait_identity: Some(required_trait_identity),
                constraint: required,
                evidence,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(TypedInstanceEvidence::Standard {
        identity: instance.identity.to_owned(),
        type_arguments: standard_instance_type_arguments(instance, &standard_type_ref)?,
        evidence_arguments,
    })
}

fn contextual_standard_type_ref(
    type_ref: &TypedType,
    resolution: &TypedResolution<'_>,
) -> TypedType {
    if let Some(primitive) = canonical_primitive_type_ref(type_ref) {
        return primitive;
    }
    if let Some(collection) = canonical_collection_type_ref(type_ref) {
        return collection;
    }
    let (name, arguments) = match type_ref {
        TypedType::Named { name, arguments }
        | TypedType::ExternalNamed {
            name, arguments, ..
        } => (name.clone(), arguments.clone()),
        _ => return type_ref.clone(),
    };
    let semantic = resolution.semantic_value_from_typed_type(type_ref);
    let canonical = match semantic.key {
        super::semantic_types::SemanticTypeKey::Adt { owner, .. }
        | super::semantic_types::SemanticTypeKey::Struct { owner, .. } => resolution
            .symbol(owner)
            .and_then(|symbol| symbol.canonical.clone()),
        super::semantic_types::SemanticTypeKey::ExternalNominal { canonical, .. } => {
            Some(canonical)
        }
        _ => None,
    }
    .or_else(|| {
        resolution
            .resolved()
            .imports
            .iter()
            .find(|import| {
                import.in_scope
                    && import.export.namespace == "type"
                    && import.local_name == name
                    && !super::semantic_types::carries_its_owner(
                        resolution.resolved(),
                        &name,
                        &import.export.symbol,
                    )
            })
            .map(|import| import.export.symbol.clone())
    });
    canonical
        .map(|canonical| TypedType::ExternalNamed {
            name,
            canonical,
            arguments,
        })
        .unwrap_or_else(|| type_ref.clone())
}

pub(super) fn select_standard_instance(
    trait_identity: Option<&str>,
    constraint: &TypedConstraint,
) -> Option<TypedInstanceEvidence> {
    let canonical_constraint;
    let constraint = if constraint
        .arguments
        .iter()
        .any(|argument| canonical_abi_type_ref(argument).is_some())
    {
        canonical_constraint = TypedConstraint {
            name: constraint.name.clone(),
            arguments: constraint
                .arguments
                .iter()
                .map(|argument| {
                    canonical_abi_type_ref(argument).unwrap_or_else(|| argument.clone())
                })
                .collect(),
        };
        &canonical_constraint
    } else {
        constraint
    };
    let lookup_constraint = TypedConstraint {
        name: constraint.name.clone(),
        arguments: constraint
            .arguments
            .iter()
            .map(canonicalize_abi_type_ref)
            .collect(),
    };
    if let Some(identity) =
        crate::standard::standard_module_instance(trait_identity, &lookup_constraint)
    {
        return Some(standard_evidence(identity.to_owned()));
    }
    if let Some(evidence) = select_structural_standard_instance(trait_identity, constraint) {
        return Some(evidence);
    }
    if trait_identity
        .is_some_and(|identity| identity != format!("std/prelude::{}", constraint.name))
    {
        return None;
    }
    let identity = standard_instance_identity(&lookup_constraint)?;
    if let Some(instance) = crate::prelude::standard_instance_by_identity(&identity) {
        let [type_ref] = constraint.arguments.as_slice() else {
            return None;
        };
        let requirements = crate::prelude::standard_instance_constraints(instance, type_ref)?;
        if !requirements.is_empty() {
            let evidence_arguments = requirements
                .into_iter()
                .map(|required| {
                    let required_trait_identity = format!("std/prelude::{}", required.name);
                    let evidence =
                        select_standard_instance(Some(&required_trait_identity), &required)?;
                    Some(TypedCallEvidence {
                        trait_identity: Some(required_trait_identity),
                        constraint: required,
                        evidence,
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            return Some(TypedInstanceEvidence::Standard {
                identity,
                type_arguments: standard_instance_type_arguments(instance, type_ref)?,
                evidence_arguments,
            });
        }
    }
    // A dedicated operator ABI is an optimization of the same standard
    // instance, not a separate semantic instance. Every registered special
    // instance can therefore cross a generic boundary as first-class
    // evidence; lowering materializes its canonical runtime dictionary when
    // the call actually needs one.
    (crate::prelude::special_standard_instance(&lookup_constraint).is_some()
        || crate::prelude::standard_instance_by_identity(&identity).is_some())
    .then(|| standard_evidence(identity))
}

// Canonical primitive evidence was selected from an inferred semantic value,
// not from a lexical name. Normalize only for the standard registry's ABI head;
// local/imported matching continues to see the exact canonical identity.
fn canonical_primitive_type_ref(type_ref: &TypedType) -> Option<TypedType> {
    let TypedType::ExternalNamed {
        name,
        canonical,
        arguments,
    } = type_ref
    else {
        return None;
    };
    (arguments.is_empty()
        && matches!(
            name.as_str(),
            "Unit" | "Bool" | "Int" | "Float" | "Char" | "String"
        )
        && canonical == &format!("std/prelude::{name}"))
        .then(|| TypedType::Named {
            name: name.clone(),
            arguments: Vec::new(),
        })
}

fn canonical_collection_type_ref(type_ref: &TypedType) -> Option<TypedType> {
    let TypedType::ExternalNamed {
        canonical,
        arguments,
        ..
    } = type_ref
    else {
        return None;
    };
    let name = match (canonical.as_str(), arguments.len()) {
        ("std/prelude::Array", 1) => "Array",
        ("std/prelude::List", 1) => "List",
        _ => return None,
    };
    Some(TypedType::Named {
        name: name.into(),
        arguments: arguments.clone(),
    })
}

fn canonical_abi_type_ref(type_ref: &TypedType) -> Option<TypedType> {
    canonical_primitive_type_ref(type_ref).or_else(|| canonical_collection_type_ref(type_ref))
}

fn canonicalize_abi_type_ref(type_ref: &TypedType) -> TypedType {
    if let Some(canonical) = canonical_abi_type_ref(type_ref) {
        return match canonical {
            TypedType::Named { name, arguments } => TypedType::Named {
                name,
                arguments: arguments.iter().map(canonicalize_abi_type_ref).collect(),
            },
            other => other,
        };
    }
    match type_ref {
        TypedType::Named { name, arguments } => TypedType::Named {
            name: name.clone(),
            arguments: arguments.iter().map(canonicalize_abi_type_ref).collect(),
        },
        TypedType::ExternalNamed {
            name,
            canonical,
            arguments,
        } => TypedType::ExternalNamed {
            name: name.clone(),
            canonical: canonical.clone(),
            arguments: arguments.iter().map(canonicalize_abi_type_ref).collect(),
        },
        TypedType::Tuple { elements } => TypedType::Tuple {
            elements: elements.iter().map(canonicalize_abi_type_ref).collect(),
        },
        TypedType::Record { closed, fields } => TypedType::Record {
            closed: *closed,
            fields: fields
                .iter()
                .map(|field| crate::TypedRecordField {
                    name: field.name.clone(),
                    optional: field.optional,
                    type_ref: canonicalize_abi_type_ref(&field.type_ref),
                })
                .collect(),
        },
        TypedType::Function { parameter, result } => TypedType::Function {
            parameter: Box::new(canonicalize_abi_type_ref(parameter)),
            result: Box::new(canonicalize_abi_type_ref(result)),
        },
        _ => type_ref.clone(),
    }
}

/// The checked type of an evidence argument. Evidence keeps the owner of a
/// builtin type whose name a type parameter reuses, so the name alone means
/// the type parameter.
fn evidence_value(type_ref: &TypedType, resolution: &TypedResolution<'_>) -> SemanticValueType {
    if resolution.primitive_named_parameters().is_empty()
        || matches!(type_ref, TypedType::TypeFunction { .. })
    {
        return resolution.semantic_value_from_typed_type(type_ref);
    }
    resolution.semantic_types().value_with_type_parameters(
        resolution.resolved(),
        type_ref.clone(),
        resolution.primitive_named_parameters(),
    )
}

/// Retain canonical scalar/collection evidence where a lexical relookup would
/// change its already inferred identity. Ordinary programs keep their existing
/// typed evidence shape. The caller must supply identity-encoded evidence types,
/// never infer a primitive from a bare display name here.
pub(crate) fn preserve_evidence_identity(
    type_ref: &TypedType,
    resolution: &TypedResolution<'_>,
) -> TypedType {
    if let Some(collection) = canonical_collection_type_ref(type_ref) {
        let TypedType::Named {
            name: collection_name,
            arguments: collection_args,
        } = &collection
        else {
            unreachable!()
        };
        let ordinary = !resolution.type_parameter_reuses_spelling(collection_name);
        let arguments = collection_args
            .iter()
            .map(|ty| preserve_evidence_identity(ty, resolution))
            .collect();
        return if ordinary {
            TypedType::Named {
                name: collection_name.clone(),
                arguments,
            }
        } else {
            let TypedType::ExternalNamed {
                name, canonical, ..
            } = type_ref
            else {
                unreachable!()
            };
            TypedType::ExternalNamed {
                name: name.clone(),
                canonical: canonical.clone(),
                arguments,
            }
        };
    }
    if let Some(primitive) = canonical_primitive_type_ref(type_ref) {
        let shadowed = matches!(&primitive, TypedType::Named { name, .. }
            if resolution.type_parameter_reuses_spelling(name));
        return if shadowed {
            type_ref.clone()
        } else {
            primitive
        };
    }
    match type_ref {
        TypedType::Named { name, arguments } => TypedType::Named {
            name: name.clone(),
            arguments: arguments
                .iter()
                .map(|argument| preserve_evidence_identity(argument, resolution))
                .collect(),
        },
        TypedType::ExternalNamed {
            name,
            canonical,
            arguments,
        } => TypedType::ExternalNamed {
            name: name.clone(),
            canonical: canonical.clone(),
            arguments: arguments
                .iter()
                .map(|argument| preserve_evidence_identity(argument, resolution))
                .collect(),
        },
        TypedType::Tuple { elements } => TypedType::Tuple {
            elements: elements
                .iter()
                .map(|element| preserve_evidence_identity(element, resolution))
                .collect(),
        },
        TypedType::Record { closed, fields } => TypedType::Record {
            closed: *closed,
            fields: fields
                .iter()
                .map(|field| crate::TypedRecordField {
                    name: field.name.clone(),
                    optional: field.optional,
                    type_ref: preserve_evidence_identity(&field.type_ref, resolution),
                })
                .collect(),
        },
        TypedType::Function { parameter, result } => TypedType::Function {
            parameter: Box::new(preserve_evidence_identity(parameter, resolution)),
            result: Box::new(preserve_evidence_identity(result, resolution)),
        },
        _ => type_ref.clone(),
    }
}

fn select_structural_standard_instance(
    trait_identity: Option<&str>,
    constraint: &TypedConstraint,
) -> Option<TypedInstanceEvidence> {
    let trait_identity = trait_identity
        .map(str::to_owned)
        .unwrap_or_else(|| format!("std/prelude::{}", constraint.name));
    let [type_ref] = constraint.arguments.as_slice() else {
        return None;
    };
    let identity =
        crate::prelude::structural_standard_instance_identity(&trait_identity, type_ref)?;
    let evidence_arguments = structural_standard_requirements(&constraint.name, type_ref)?
        .into_iter()
        .map(|required| {
            let required_trait_identity = format!("std/prelude::{}", required.name);
            let evidence = select_standard_instance(Some(&required_trait_identity), &required)?;
            Some(TypedCallEvidence {
                trait_identity: Some(required_trait_identity),
                constraint: required,
                evidence,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(TypedInstanceEvidence::Standard {
        identity: identity.to_owned(),
        type_arguments: vec![type_ref.clone()],
        evidence_arguments,
    })
}

fn structural_standard_requirements(
    trait_name: &str,
    type_ref: &TypedType,
) -> Option<Vec<TypedConstraint>> {
    if !matches!(
        trait_name,
        "Eq" | "Ord" | "Hash" | "Show" | "Debug" | "JsonEncode" | "JsonDecode"
    ) {
        return None;
    }
    let types = match type_ref {
        TypedType::Tuple { elements } => elements.clone(),
        TypedType::Record {
            closed: true,
            fields,
        } => {
            let mut fields = fields.iter().collect::<Vec<_>>();
            fields.sort_by(|left, right| left.name.cmp(&right.name));
            fields
                .into_iter()
                .map(|field| field.type_ref.clone())
                .collect()
        }
        _ => return None,
    };
    Some(
        types
            .into_iter()
            .map(|type_ref| TypedConstraint {
                name: trait_name.to_owned(),
                arguments: vec![type_ref],
            })
            .collect(),
    )
}

fn standard_evidence(identity: String) -> TypedInstanceEvidence {
    TypedInstanceEvidence::Standard {
        identity,
        type_arguments: Vec::new(),
        evidence_arguments: Vec::new(),
    }
}

fn standard_instance_type_arguments(
    instance: &crate::prelude::PreludeStandardInstance,
    type_ref: &TypedType,
) -> Option<Vec<TypedType>> {
    Some(
        crate::prelude::standard_instance_arguments(instance, type_ref)?
            .iter()
            .filter(|argument| !matches!(argument, TypedType::Hole))
            .cloned()
            .collect(),
    )
}

fn standard_type_is_shadowed(
    instance: &crate::prelude::PreludeStandardInstance,
    type_ref: &TypedType,
    resolution: &TypedResolution<'_>,
) -> bool {
    if primitive_display_parameter_is_shadowed(type_ref, resolution) {
        return true;
    }
    let owner = match resolution.semantic_value_from_typed_type(type_ref).key {
        super::semantic_types::SemanticTypeKey::Adt { owner, .. }
        | super::semantic_types::SemanticTypeKey::Struct { owner, .. } => owner,
        _ => return false,
    };
    let expected = instance
        .type_canonical
        .map(str::to_owned)
        .unwrap_or_else(|| format!("std/prelude::{}", instance.type_name));
    resolution
        .symbol(owner)
        .and_then(|symbol| symbol.canonical.as_deref())
        != Some(expected.as_str())
}

/// Whether a standard instance for `constraint` would take a type parameter for
/// the builtin type that it is named after. The registry compares names alone.
fn confuses_type_parameter(constraint: &TypedConstraint, resolution: &TypedResolution<'_>) -> bool {
    if resolution.primitive_named_parameters().is_empty() {
        return false;
    }
    let [collection, element] = constraint.arguments.as_slice() else {
        return constraint
            .arguments
            .iter()
            .any(|argument| primitive_display_parameter_is_shadowed(argument, resolution));
    };
    crate::prelude::special_collection_constraint(&constraint.name, collection).is_some_and(
        |known| {
            // A range names its element itself.
            let takes_element = matches!(
                collection,
                TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. }
                    if !arguments.is_empty()
            );
            let known = if takes_element {
                known.arguments[1].clone()
            } else {
                resolution.owned_primitive(known.arguments[1].clone())
            };
            !super::semantic_types::semantic_values_have_same_identity(
                &evidence_value(&known, resolution),
                &evidence_value(element, resolution),
            )
        },
    )
}

fn primitive_display_parameter_is_shadowed(
    type_ref: &TypedType,
    resolution: &TypedResolution<'_>,
) -> bool {
    matches!(type_ref, TypedType::Named {name, arguments} if arguments.is_empty() && matches!(name.as_str(), "Unit" | "Bool" | "Int" | "Float" | "Char" | "String") && resolution.resolved().symbols.iter().any(|symbol| symbol.kind == crate::SymbolKind::TypeParameter && symbol.spelling == *name))
}

fn standard_instance_identity(constraint: &TypedConstraint) -> Option<String> {
    if let [type_ref] = constraint.arguments.as_slice() {
        if let Some(instance) = crate::prelude::standard_instance(&constraint.name, type_ref) {
            return Some(instance.identity.to_owned());
        }
    }
    crate::prelude::special_standard_instance(constraint)
        .map(|instance| instance.identity.to_owned())
}

pub(crate) fn select_iterable_evidence(
    collection: TypedType,
    trait_identity: Option<&str>,
    resolution: &TypedResolution<'_>,
    scoped: &[ScopedCallEvidence],
) -> Result<(TypedType, TypedCallEvidence), TypedConstraint> {
    select_collection_evidence("Iterable", collection, trait_identity, resolution, scoped)
}

pub(crate) fn select_collection_evidence(
    trait_name: &str,
    collection: TypedType,
    trait_identity: Option<&str>,
    resolution: &TypedResolution<'_>,
    scoped: &[ScopedCallEvidence],
) -> Result<(TypedType, TypedCallEvidence), TypedConstraint> {
    let missing = || TypedConstraint {
        name: trait_name.to_owned(),
        arguments: vec![collection.clone(), TypedType::Hole],
    };
    if let Some(trait_identity) = trait_identity {
        let scoped_matches = scoped
            .iter()
            .filter(|available| {
                available.trait_identity == trait_identity
                    && matches!(available.constraint.arguments.as_slice(), [available, _]
                    if super::semantic_types::semantic_values_are_compatible_without_never(
                        &resolution.semantic_value_from_typed_type(available),
                        &resolution.semantic_value_from_typed_type(&collection),
                    ))
            })
            .take(2)
            .collect::<Vec<_>>();
        if let [available] = scoped_matches.as_slice() {
            let element = available.constraint.arguments[1].clone();
            return Ok((
                element,
                TypedCallEvidence {
                    trait_identity: Some(available.trait_identity.clone()),
                    constraint: available.constraint.clone(),
                    evidence: TypedInstanceEvidence::Parameter {
                        index: available.index,
                    },
                },
            ));
        }
        if let Some((element, evidence)) = local::infer_local_functional_instance(
            trait_identity,
            trait_name,
            &collection,
            resolution,
            scoped,
        ) {
            return Ok((
                element.clone(),
                TypedCallEvidence {
                    trait_identity: Some(trait_identity.to_owned()),
                    constraint: TypedConstraint {
                        name: trait_name.to_owned(),
                        arguments: vec![collection, element],
                    },
                    evidence,
                },
            ));
        }
        if let Some((element, evidence)) = imported::infer_imported_functional_instance(
            trait_identity,
            trait_name,
            &collection,
            resolution,
            scoped,
        ) {
            return Ok((
                element.clone(),
                TypedCallEvidence {
                    trait_identity: Some(trait_identity.to_owned()),
                    constraint: TypedConstraint {
                        name: trait_name.to_owned(),
                        arguments: vec![collection, element],
                    },
                    evidence,
                },
            ));
        }
    }
    let constraint = crate::prelude::special_collection_constraint(trait_name, &collection)
        .ok_or_else(missing)?;
    let element = constraint.arguments[1].clone();
    select_call_evidence(std::slice::from_ref(&constraint))
        .map(|mut evidence| (element, evidence.remove(0)))
        .map_err(|_| constraint)
}

pub(crate) fn select_binary_operator_evidence(
    trait_name: &str,
    left: TypedType,
    right: TypedType,
    trait_identity: Option<&str>,
    resolution: &TypedResolution<'_>,
    scoped: &[ScopedCallEvidence],
) -> Result<(TypedType, TypedCallEvidence), TypedConstraint> {
    let missing = || TypedConstraint {
        name: trait_name.to_owned(),
        arguments: vec![left.clone(), right.clone(), TypedType::Hole],
    };
    if let Some(trait_identity) = trait_identity {
        let scoped_matches = scoped
            .iter()
            .filter(|available| {
                available.trait_identity == trait_identity
                    && matches!(available.constraint.arguments.as_slice(), [available_left, available_right, _]
                        if super::semantic_types::semantic_values_are_compatible_without_never(
                            &evidence_value(available_left, resolution),
                            &evidence_value(&left, resolution),
                        ) && super::semantic_types::semantic_values_are_compatible_without_never(
                            &evidence_value(available_right, resolution),
                            &evidence_value(&right, resolution),
                        ))
            })
            .take(2)
            .collect::<Vec<_>>();
        if let [available] = scoped_matches.as_slice() {
            let output = available.constraint.arguments[2].clone();
            return Ok((
                output,
                TypedCallEvidence {
                    trait_identity: Some(available.trait_identity.clone()),
                    constraint: available.constraint.clone(),
                    evidence: TypedInstanceEvidence::Parameter {
                        index: available.index,
                    },
                },
            ));
        }
        if let Some((output, evidence)) = local::infer_local_binary_instance(
            trait_identity,
            trait_name,
            &left,
            &right,
            resolution,
            scoped,
        ) {
            return Ok((
                output.clone(),
                TypedCallEvidence {
                    trait_identity: Some(trait_identity.to_owned()),
                    constraint: TypedConstraint {
                        name: trait_name.to_owned(),
                        arguments: vec![left, right, output],
                    },
                    evidence,
                },
            ));
        }
        if let Some((output, evidence)) = imported::infer_imported_binary_instance(
            trait_identity,
            trait_name,
            &left,
            &right,
            resolution,
            scoped,
        ) {
            return Ok((
                output.clone(),
                TypedCallEvidence {
                    trait_identity: Some(trait_identity.to_owned()),
                    constraint: TypedConstraint {
                        name: trait_name.to_owned(),
                        arguments: vec![left, right, output],
                    },
                    evidence,
                },
            ));
        }
    }
    for value in [&left, &right] {
        if matches!(value, TypedType::Named {name, arguments} if arguments.is_empty() && matches!(name.as_str(), "Unit" | "Bool" | "Int" | "Float" | "Char" | "String"))
            && (primitive_display_parameter_is_shadowed(value, resolution)
                || resolution.semantic_value_from_typed_type(value).key
                    != super::semantic_types::SemanticTypeKey::Other)
        {
            return Err(missing());
        }
    }
    let output = standard_binary_output(trait_name, &left, &right)
        .map(|output| resolution.owned_primitive(output))
        .ok_or_else(missing)?;
    let constraint = TypedConstraint {
        name: trait_name.to_owned(),
        arguments: vec![left, right, output.clone()],
    };
    select_call_evidence(std::slice::from_ref(&constraint))
        .map(|mut evidence| (output, evidence.remove(0)))
        .map_err(|_| constraint)
}

/// Selects a concrete binary operator head from the known parts of an
/// expected curried function type. Holes are wildcards produced by generic
/// application inference; ambiguity is rejected instead of guessing a type.
pub(crate) fn select_binary_operator_reference_evidence(
    trait_name: &str,
    left: TypedType,
    right: TypedType,
    output: TypedType,
    trait_identity: Option<&str>,
    resolution: &TypedResolution<'_>,
    scoped: &[ScopedCallEvidence],
) -> Result<([TypedType; 3], TypedCallEvidence), TypedConstraint> {
    let requested = [left, right, output];
    let expected = requested
        .each_ref()
        .map(|type_ref| (!matches!(type_ref, TypedType::Hole)).then_some(type_ref));
    let missing = || TypedConstraint {
        name: trait_name.to_owned(),
        arguments: requested.to_vec(),
    };
    if let Some(trait_identity) = trait_identity {
        let scoped_matches = scoped
            .iter()
            .filter(|available| {
                available.trait_identity == trait_identity
                    && matches!(available.constraint.arguments.as_slice(), [left, right, output]
                    if partial_binary_head_matches(
                        &[left.clone(), right.clone(), output.clone()],
                        &expected,
                        resolution,
                    ))
            })
            .take(2)
            .collect::<Vec<_>>();
        if let [available] = scoped_matches.as_slice() {
            let head: [TypedType; 3] = available
                .constraint
                .arguments
                .clone()
                .try_into()
                .expect("binary operator constraint must have three arguments");
            return Ok((
                contextual_binary_head(&head, &expected),
                TypedCallEvidence {
                    trait_identity: Some(available.trait_identity.clone()),
                    constraint: available.constraint.clone(),
                    evidence: TypedInstanceEvidence::Parameter {
                        index: available.index,
                    },
                },
            ));
        }
        if let Some((head, evidence)) = local::infer_local_binary_instance_from_partial(
            trait_identity,
            trait_name,
            &expected,
            resolution,
            scoped,
        ) {
            return Ok((
                contextual_binary_head(&head, &expected),
                TypedCallEvidence {
                    trait_identity: Some(trait_identity.to_owned()),
                    constraint: TypedConstraint {
                        name: trait_name.to_owned(),
                        arguments: head.to_vec(),
                    },
                    evidence,
                },
            ));
        }
        if let Some((head, evidence)) = imported::infer_imported_binary_instance_from_partial(
            trait_identity,
            trait_name,
            &expected,
            resolution,
            scoped,
        ) {
            return Ok((
                contextual_binary_head(&head, &expected),
                TypedCallEvidence {
                    trait_identity: Some(trait_identity.to_owned()),
                    constraint: TypedConstraint {
                        name: trait_name.to_owned(),
                        arguments: head.to_vec(),
                    },
                    evidence,
                },
            ));
        }
    }
    let matches = standard_binary_heads(trait_name)
        .into_iter()
        .map(|head| head.map(|type_ref| resolution.owned_primitive(type_ref)))
        .filter(|head| partial_binary_head_matches(head, &expected, resolution))
        .take(2)
        .collect::<Vec<_>>();
    let [head] = matches.as_slice() else {
        return Err(missing());
    };
    let constraint = TypedConstraint {
        name: trait_name.to_owned(),
        arguments: head.to_vec(),
    };
    let evidence = select_call_evidence(std::slice::from_ref(&constraint))
        .map_err(|_| constraint.clone())?
        .remove(0);
    Ok((contextual_binary_head(head, &expected), evidence))
}

fn contextual_binary_head(
    candidate: &[TypedType; 3],
    expected: &[Option<&TypedType>; 3],
) -> [TypedType; 3] {
    std::array::from_fn(|index| {
        expected[index]
            .cloned()
            .unwrap_or_else(|| candidate[index].clone())
    })
}

fn partial_binary_head_matches(
    candidate: &[TypedType],
    expected: &[Option<&TypedType>; 3],
    resolution: &TypedResolution<'_>,
) -> bool {
    candidate.iter().zip(expected).all(|(candidate, expected)| {
        expected.is_none_or(|expected| {
            super::semantic_types::semantic_values_are_compatible_without_never(
                &evidence_value(expected, resolution),
                &evidence_value(candidate, resolution),
            )
        })
    })
}

fn standard_binary_heads(trait_name: &str) -> Vec<[TypedType; 3]> {
    crate::prelude::special_homogeneous_instance_heads(trait_name)
}

fn contains_declared_type_parameter(
    type_ref: &TypedType,
    parameters: &[seseragi_syntax::TypeParameter],
) -> bool {
    match type_ref {
        TypedType::TypeFunction { body, .. } => contains_declared_type_parameter(body, parameters),
        TypedType::TypeFunctionParameter { .. } => false,
        TypedType::Named { name, arguments } => {
            parameters.iter().any(|parameter| parameter.name == *name)
                || arguments
                    .iter()
                    .any(|argument| contains_declared_type_parameter(argument, parameters))
        }
        TypedType::ExternalNamed { arguments, .. } => arguments
            .iter()
            .any(|argument| contains_declared_type_parameter(argument, parameters)),
        TypedType::Record { fields, .. } => fields
            .iter()
            .any(|field| contains_declared_type_parameter(&field.type_ref, parameters)),
        TypedType::Tuple { elements } => elements
            .iter()
            .any(|element| contains_declared_type_parameter(element, parameters)),
        TypedType::Function { parameter, result } => {
            contains_declared_type_parameter(parameter, parameters)
                || contains_declared_type_parameter(result, parameters)
        }
        TypedType::RequirementMerge { operands } => operands
            .iter()
            .any(|operand| contains_declared_type_parameter(operand, parameters)),
        TypedType::Hole => false,
    }
}

pub(crate) fn standard_binary_output(
    trait_name: &str,
    left: &TypedType,
    right: &TypedType,
) -> Option<TypedType> {
    let left = canonical_primitive_type_ref(left).unwrap_or_else(|| left.clone());
    let right = canonical_primitive_type_ref(right).unwrap_or_else(|| right.clone());
    standard_binary_heads(trait_name)
        .into_iter()
        .find(|[candidate_left, candidate_right, _]| {
            let same = |candidate: &TypedType, actual: &TypedType| {
                candidate == actual || matches!((candidate, actual),
                    (TypedType::ExternalNamed { canonical: candidate, arguments: candidate_arguments, .. },
                     TypedType::ExternalNamed { canonical: actual, arguments: actual_arguments, .. })
                    if candidate == actual && candidate_arguments == actual_arguments)
            };
            same(candidate_left, &left) && same(candidate_right, &right)
        })
        .map(|[_, _, output]| output)
}

#[cfg(test)]
fn select_equality_evidence(
    operator: &str,
    left: TypedType,
    right: TypedType,
) -> Vec<TypedCallEvidence> {
    if !matches!(operator, "==" | "!=") || left != right {
        return Vec::new();
    }
    select_call_evidence(&[TypedConstraint {
        name: "Eq".to_owned(),
        arguments: vec![left],
    }])
    .unwrap_or_default()
}

pub(crate) fn select_binary_same_type_evidence(
    trait_name: &str,
    left: TypedType,
    right: TypedType,
    trait_identity: Option<&str>,
    resolution: &TypedResolution<'_>,
    scoped: &[ScopedCallEvidence],
) -> Result<TypedCallEvidence, TypedConstraint> {
    let missing = || TypedConstraint {
        name: trait_name.to_owned(),
        arguments: vec![left.clone()],
    };
    if matches!(left, TypedType::Hole)
        || (left != right
            && !super::semantic_types::semantic_values_have_same_identity(
                &resolution.semantic_value_from_typed_type(&left),
                &resolution.semantic_value_from_typed_type(&right),
            ))
    {
        return Err(missing());
    }
    let constraint = missing();
    let fallback_identity = format!("std/prelude::{trait_name}");
    let evidence = select_resolved_evidence(
        &constraint,
        trait_identity.unwrap_or(&fallback_identity),
        resolution,
        scoped,
    )
    .ok_or_else(|| constraint.clone())?;
    Ok(TypedCallEvidence {
        trait_identity: Some(trait_identity.unwrap_or(&fallback_identity).to_owned()),
        constraint,
        evidence,
    })
}

/// Selects an Eq or Ord head from the known operand parts of an expected curried
/// function type. A scoped generic constraint can supply the missing operand
/// type when higher-order application has not inferred later arguments yet.
pub(crate) fn select_same_type_operator_reference_evidence(
    trait_name: &str,
    left: TypedType,
    right: TypedType,
    trait_identity: Option<&str>,
    resolution: &TypedResolution<'_>,
    scoped: &[ScopedCallEvidence],
) -> Result<(TypedType, TypedCallEvidence), TypedConstraint> {
    let expected =
        [&left, &right].map(|type_ref| (!matches!(type_ref, TypedType::Hole)).then_some(type_ref));
    let missing_type = expected
        .iter()
        .find_map(|type_ref| (*type_ref).cloned())
        .unwrap_or(TypedType::Hole);
    let missing = || TypedConstraint {
        name: trait_name.to_owned(),
        arguments: vec![missing_type.clone()],
    };

    if let Some(trait_identity) = trait_identity {
        let scoped_matches = scoped
            .iter()
            .filter(|available| {
                available.trait_identity == trait_identity
                    && matches!(available.constraint.arguments.as_slice(), [value]
                    if expected.iter().all(|expected| expected.is_none_or(|expected| {
                        super::semantic_types::semantic_values_are_compatible_without_never(
                            &resolution.semantic_value_from_typed_type(value),
                            &resolution.semantic_value_from_typed_type(expected),
                        )
                    })))
            })
            .take(2)
            .collect::<Vec<_>>();
        if let [available] = scoped_matches.as_slice() {
            let [value] = available.constraint.arguments.as_slice() else {
                unreachable!("scoped same-type match must have one argument");
            };
            return Ok((
                value.clone(),
                TypedCallEvidence {
                    trait_identity: Some(available.trait_identity.clone()),
                    constraint: available.constraint.clone(),
                    evidence: TypedInstanceEvidence::Parameter {
                        index: available.index,
                    },
                },
            ));
        }
    }

    let value = expected
        .iter()
        .find_map(|type_ref| (*type_ref).cloned())
        .ok_or_else(missing)?;
    if !expected.iter().all(|expected| {
        expected.is_none_or(|expected| {
            super::semantic_types::semantic_values_are_compatible_without_never(
                &resolution.semantic_value_from_typed_type(&value),
                &resolution.semantic_value_from_typed_type(expected),
            )
        })
    }) {
        return Err(missing());
    }
    let evidence = select_binary_same_type_evidence(
        trait_name,
        value.clone(),
        value.clone(),
        trait_identity,
        resolution,
        scoped,
    )?;
    Ok((value, evidence))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> TypedType {
        TypedType::Named {
            name: name.to_owned(),
            arguments: Vec::new(),
        }
    }

    fn applied(name: &str, arguments: Vec<TypedType>) -> TypedType {
        TypedType::Named {
            name: name.to_owned(),
            arguments,
        }
    }

    #[test]
    fn selects_the_standard_array_reducible_instance() {
        let int = named("Int");
        let evidence = select_call_evidence(&[TypedConstraint {
            name: "Reducible".to_owned(),
            arguments: vec![
                TypedType::Named {
                    name: "Array".to_owned(),
                    arguments: vec![int.clone()],
                },
                int,
            ],
        }])
        .expect("standard array instance");

        assert!(matches!(
            evidence.as_slice(),
            [TypedCallEvidence {
                evidence: TypedInstanceEvidence::Standard { identity, .. },
                ..
            }] if identity == "std/array::Reducible"
        ));
    }

    #[test]
    fn selects_the_standard_int_range_reducible_instance() {
        let int = named("Int");
        let evidence = select_call_evidence(&[TypedConstraint {
            name: "Reducible".to_owned(),
            arguments: vec![
                TypedType::Named {
                    name: "Range".to_owned(),
                    arguments: vec![int.clone()],
                },
                int,
            ],
        }])
        .expect("standard range instance");

        assert!(matches!(
            evidence.as_slice(),
            [TypedCallEvidence {
                evidence: TypedInstanceEvidence::Standard { identity, .. },
                ..
            }] if identity == "std/range::Reducible"
        ));
    }

    #[test]
    fn selects_standard_iterable_instances_by_collection_type() {
        let int = named("Int");
        for (collection, expected) in [
            (
                TypedType::Named {
                    name: "Array".to_owned(),
                    arguments: vec![int.clone()],
                },
                "std/array::Iterable",
            ),
            (
                TypedType::Named {
                    name: "Range".to_owned(),
                    arguments: vec![int.clone()],
                },
                "std/range::Iterable",
            ),
            (
                TypedType::Named {
                    name: "List".to_owned(),
                    arguments: vec![int.clone()],
                },
                "std/list::Iterable",
            ),
        ] {
            let evidence = select_call_evidence(&[TypedConstraint {
                name: "Iterable".to_owned(),
                arguments: vec![collection, int.clone()],
            }])
            .expect("standard Iterable evidence")
            .remove(0);
            assert!(matches!(
                evidence.evidence,
                TypedInstanceEvidence::Standard { identity, .. } if identity == expected
            ));
        }
    }

    #[test]
    fn does_not_invent_evidence_for_an_unsupported_collection() {
        let int = named("Int");
        assert!(select_call_evidence(&[TypedConstraint {
            name: "Reducible".to_owned(),
            arguments: vec![named("Int"), int],
        }])
        .is_err());
    }

    #[test]
    fn selects_standard_int_add_evidence() {
        let evidence = select_call_evidence(&[TypedConstraint {
            name: "Add".to_owned(),
            arguments: vec![named("Int"), named("Int"), named("Int")],
        }])
        .expect("standard Int Add evidence");
        assert!(matches!(
            evidence.as_slice(),
            [TypedCallEvidence {
                constraint: TypedConstraint { name, arguments },
                trait_identity: Some(trait_identity),
                evidence: TypedInstanceEvidence::Standard { identity, .. },
            }] if trait_identity == "std/prelude::Add" && name == "Add" && arguments.len() == 3 && identity == "std/int::Add"
        ));
    }

    #[test]
    fn selects_every_registered_special_instance_as_generic_evidence() {
        let constraints = crate::prelude::special_standard_instance_constraints();
        assert_eq!(
            constraints.len(),
            crate::prelude::SPECIAL_STANDARD_INSTANCES.len()
        );

        for (constraint, registered) in constraints
            .into_iter()
            .zip(crate::prelude::SPECIAL_STANDARD_INSTANCES)
        {
            let evidence = select_call_evidence(std::slice::from_ref(&constraint))
                .unwrap_or_else(|missing| panic!("missing {missing:?}"));
            assert!(matches!(
                evidence.as_slice(),
                [TypedCallEvidence {
                    evidence: TypedInstanceEvidence::Standard { identity, .. },
                    ..
                }] if identity == registered.identity
            ));
        }
    }

    #[test]
    fn selects_every_registered_dictionary_instance_as_generic_evidence() {
        let resolved = crate::resolve_module("tests/standard-instances.ssrg", "");
        let resolution = TypedResolution::new(&resolved);

        for (constraint, registered_identity) in
            crate::prelude::registered_standard_instance_constraints()
        {
            let evidence = select_call_evidence(std::slice::from_ref(&constraint))
                .map(|mut evidence| evidence.remove(0).evidence)
                .unwrap_or_else(|_| {
                    let [type_ref] = constraint.arguments.as_slice() else {
                        panic!("dictionary instance must have one head: {constraint:?}");
                    };
                    let instance =
                        crate::prelude::standard_instance_by_identity(registered_identity)
                            .unwrap_or_else(|| {
                                panic!("missing registration {registered_identity}")
                            });
                    let requirements =
                        crate::prelude::standard_instance_constraints(instance, type_ref)
                            .unwrap_or_else(|| {
                                panic!("invalid instance head for {registered_identity}")
                            });
                    assert!(
                        !requirements.is_empty(),
                        "unconditional instance {registered_identity} must be directly selectable"
                    );
                    let scoped = requirements
                        .into_iter()
                        .enumerate()
                        .map(|(index, requirement)| ScopedCallEvidence {
                            trait_identity: format!("std/prelude::{}", requirement.name),
                            constraint: requirement,
                            index,
                            source_arguments: None,
                        })
                        .collect::<Vec<_>>();
                    select_resolved_evidence(
                        &constraint,
                        &format!("std/prelude::{}", constraint.name),
                        &resolution,
                        &scoped,
                    )
                    .unwrap_or_else(|| panic!("missing conditional evidence for {constraint:?}"))
                });
            assert!(matches!(
                evidence,
                TypedInstanceEvidence::Standard { identity, .. }
                    if identity == registered_identity
            ));
        }
    }

    #[test]
    fn selects_all_standard_float_arithmetic_evidence() {
        for (trait_name, identity) in [
            ("Add", "std/float::Add"),
            ("Sub", "std/float::Sub"),
            ("Mul", "std/float::Mul"),
            ("Div", "std/float::Div"),
            ("Rem", "std/float::Rem"),
            ("Pow", "std/float::Pow"),
        ] {
            let evidence = select_call_evidence(&[TypedConstraint {
                name: trait_name.to_owned(),
                arguments: vec![named("Float"), named("Float"), named("Float")],
            }])
            .expect("standard Float arithmetic evidence");
            assert!(matches!(
                evidence.as_slice(),
                [TypedCallEvidence {
                    constraint: TypedConstraint { name, arguments },
                    trait_identity: Some(trait_identity),
                    evidence: TypedInstanceEvidence::Standard { identity: selected, .. },
                }] if trait_identity == &format!("std/prelude::{trait_name}") && name == trait_name && arguments.len() == 3 && selected == identity
            ));
        }
    }

    #[test]
    fn selects_standard_string_add_evidence() {
        let evidence = select_call_evidence(&[TypedConstraint {
            name: "Add".to_owned(),
            arguments: vec![named("String"), named("String"), named("String")],
        }])
        .expect("standard String Add evidence");
        assert!(matches!(
            evidence.as_slice(),
            [TypedCallEvidence {
                constraint: TypedConstraint { name, arguments },
                trait_identity: Some(trait_identity),
                evidence: TypedInstanceEvidence::Standard { identity, .. },
            }] if trait_identity == "std/prelude::Add" && name == "Add" && arguments.len() == 3 && identity == "std/string::Add"
        ));
    }

    #[test]
    fn selects_materializable_standard_show_evidence() {
        for (name, identity) in [
            ("Int", "Show<std/prelude::Int>"),
            ("Float", "Show<std/prelude::Float>"),
            ("String", "Show<std/prelude::String>"),
            ("Bool", "Show<std/prelude::Bool>"),
            ("Unit", "Show<std/prelude::Unit>"),
            ("Char", "Show<std/prelude::Char>"),
            ("Never", "Show<std/prelude::Never>"),
        ] {
            let evidence = select_call_evidence(&[TypedConstraint {
                name: "Show".to_owned(),
                arguments: vec![named(name)],
            }])
            .expect("standard Show evidence");
            assert!(matches!(
                evidence.as_slice(),
                [TypedCallEvidence {
                    evidence: TypedInstanceEvidence::Standard { identity: selected, .. },
                    ..
                }] if selected == identity
            ));
        }
    }

    #[test]
    fn selects_materializable_standard_debug_evidence() {
        for (name, identity) in [
            ("Int", "Debug<std/prelude::Int>"),
            ("Float", "Debug<std/prelude::Float>"),
            ("String", "Debug<std/prelude::String>"),
            ("Bool", "Debug<std/prelude::Bool>"),
            ("Unit", "Debug<std/prelude::Unit>"),
            ("Char", "Debug<std/prelude::Char>"),
            ("Never", "Debug<std/prelude::Never>"),
        ] {
            let evidence = select_call_evidence(&[TypedConstraint {
                name: "Debug".to_owned(),
                arguments: vec![named(name)],
            }])
            .expect("standard Debug evidence");
            assert!(matches!(
                evidence.as_slice(),
                [TypedCallEvidence {
                    evidence: TypedInstanceEvidence::Standard { identity: selected, .. },
                    ..
                }] if selected == identity
            ));
        }
    }

    #[test]
    fn recursively_composes_standard_collection_show_evidence() {
        let value = applied("Array", vec![applied("Maybe", vec![named("String")])]);
        let evidence = select_call_evidence(&[TypedConstraint {
            name: "Show".to_owned(),
            arguments: vec![value],
        }])
        .expect("nested standard Show evidence")
        .remove(0);

        let TypedInstanceEvidence::Standard {
            identity,
            type_arguments,
            evidence_arguments,
        } = evidence.evidence
        else {
            panic!("expected a standard Array Show factory");
        };
        assert_eq!(identity, "std/array::Show");
        assert_eq!(
            type_arguments,
            vec![applied("Maybe", vec![named("String")])]
        );
        let [maybe] = evidence_arguments.as_slice() else {
            panic!("Array Show must receive one element dictionary");
        };
        assert!(matches!(
            &maybe.evidence,
            TypedInstanceEvidence::Standard {
                identity,
                evidence_arguments,
                ..
            } if identity == "std/maybe::Show"
                && matches!(
                    evidence_arguments.as_slice(),
                    [TypedCallEvidence {
                        evidence: TypedInstanceEvidence::Standard { identity, .. },
                        ..
                    }] if identity == "Show<std/prelude::String>"
                )
        ));
    }

    #[test]
    fn preserves_either_debug_evidence_in_error_then_value_order() {
        let evidence = select_call_evidence(&[TypedConstraint {
            name: "Debug".to_owned(),
            arguments: vec![applied("Either", vec![named("String"), named("Bool")])],
        }])
        .expect("Either Debug evidence")
        .remove(0);

        let TypedInstanceEvidence::Standard {
            identity,
            evidence_arguments,
            ..
        } = evidence.evidence
        else {
            panic!("expected a standard Either Debug factory");
        };
        assert_eq!(identity, "std/either::Debug");
        assert!(matches!(
            evidence_arguments.as_slice(),
            [
                TypedCallEvidence {
                    evidence: TypedInstanceEvidence::Standard {
                        identity: error,
                        ..
                    },
                    ..
                },
                TypedCallEvidence {
                    evidence: TypedInstanceEvidence::Standard {
                        identity: value,
                        ..
                    },
                    ..
                }
            ] if error == "Debug<std/prelude::String>"
                && value == "Debug<std/prelude::Bool>"
        ));
    }

    #[test]
    fn composes_range_display_from_the_bound_dictionary() {
        for (trait_name, range_identity, bound_identity) in [
            ("Show", "std/range::Show", "Show<std/prelude::Int>"),
            ("Debug", "std/range::Debug", "Debug<std/prelude::Int>"),
        ] {
            let evidence = select_call_evidence(&[TypedConstraint {
                name: trait_name.to_owned(),
                arguments: vec![applied("Range", vec![named("Int")])],
            }])
            .expect("Range display evidence")
            .remove(0);

            assert!(matches!(
                evidence.evidence,
                TypedInstanceEvidence::Standard {
                    identity,
                    evidence_arguments,
                    ..
                } if identity == range_identity
                    && matches!(
                        evidence_arguments.as_slice(),
                        [TypedCallEvidence {
                            evidence: TypedInstanceEvidence::Standard { identity, .. },
                            ..
                        }] if identity == bound_identity
                    )
            ));
        }
    }

    #[test]
    fn composes_tuple_and_closed_record_display_evidence_in_structural_order() {
        let tuple = TypedType::Tuple {
            elements: vec![named("String"), applied("Array", vec![named("Int")])],
        };
        let tuple_evidence = select_call_evidence(&[TypedConstraint {
            name: "Debug".to_owned(),
            arguments: vec![tuple.clone()],
        }])
        .expect("tuple Debug evidence")
        .remove(0);
        assert!(matches!(
            tuple_evidence.evidence,
            TypedInstanceEvidence::Standard {
                identity,
                type_arguments,
                evidence_arguments,
            } if identity == "std/tuple::Debug"
                && type_arguments == vec![tuple]
                && matches!(
                    evidence_arguments.as_slice(),
                    [
                        TypedCallEvidence {
                            evidence: TypedInstanceEvidence::Standard {
                                identity: first,
                                ..
                            },
                            ..
                        },
                        TypedCallEvidence {
                            evidence: TypedInstanceEvidence::Standard {
                                identity: second,
                                ..
                            },
                            ..
                        }
                    ] if first == "Debug<std/prelude::String>"
                        && second == "std/array::Debug"
                )
        ));

        let record = TypedType::Record {
            closed: true,
            fields: vec![
                crate::TypedRecordField {
                    name: "zeta".to_owned(),
                    optional: true,
                    type_ref: named("String"),
                },
                crate::TypedRecordField {
                    name: "alpha".to_owned(),
                    optional: false,
                    type_ref: named("Int"),
                },
            ],
        };
        let record_evidence = select_call_evidence(&[TypedConstraint {
            name: "Show".to_owned(),
            arguments: vec![record],
        }])
        .expect("record Show evidence")
        .remove(0);
        assert!(matches!(
            record_evidence.evidence,
            TypedInstanceEvidence::Standard {
                identity,
                evidence_arguments,
                ..
            } if identity == "std/record::Show"
                && matches!(
                    evidence_arguments.as_slice(),
                    [
                        TypedCallEvidence {
                            evidence: TypedInstanceEvidence::Standard {
                                identity: alpha,
                                ..
                            },
                            ..
                        },
                        TypedCallEvidence {
                            evidence: TypedInstanceEvidence::Standard {
                                identity: zeta,
                                ..
                            },
                            ..
                        }
                    ] if alpha == "Show<std/prelude::Int>"
                        && zeta == "Show<std/prelude::String>"
                )
        ));
    }

    #[test]
    fn does_not_invent_structural_display_for_open_records() {
        let result = select_call_evidence(&[TypedConstraint {
            name: "Show".to_owned(),
            arguments: vec![TypedType::Record {
                closed: false,
                fields: vec![crate::TypedRecordField {
                    name: "known".to_owned(),
                    optional: false,
                    type_ref: named("String"),
                }],
            }],
        }]);

        assert!(result.is_err());
    }

    #[test]
    fn composes_int_and_never_collection_display_evidence() {
        let debug = select_call_evidence(&[TypedConstraint {
            name: "Debug".to_owned(),
            arguments: vec![applied("Array", vec![applied("Maybe", vec![named("Int")])])],
        }])
        .expect("Debug<Int> must close nested collection evidence");
        assert!(matches!(
            debug.as_slice(),
            [TypedCallEvidence {
                evidence: TypedInstanceEvidence::Standard { identity, .. },
                ..
            }] if identity == "std/array::Debug"
        ));

        let show = select_call_evidence(&[TypedConstraint {
            name: "Show".to_owned(),
            arguments: vec![applied("Either", vec![named("Never"), named("String")])],
        }])
        .expect("Show<Never> must close an unreachable Either branch");
        assert!(matches!(
            show.as_slice(),
            [TypedCallEvidence {
                evidence: TypedInstanceEvidence::Standard { identity, .. },
                ..
            }] if identity == "std/either::Show"
        ));
    }

    #[test]
    fn selects_standard_equality_evidence_for_primitive_types() {
        for (name, identity) in [
            ("Int", "std/int::Eq"),
            ("Bool", "std/bool::Eq"),
            ("String", "std/string::Eq"),
        ] {
            let evidence = select_equality_evidence("==", named(name), named(name));
            assert!(matches!(
                evidence.as_slice(),
                [TypedCallEvidence {
                    constraint: TypedConstraint { name, arguments },
                    trait_identity: Some(trait_identity),
                    evidence: TypedInstanceEvidence::Standard { identity: selected, .. },
                }] if trait_identity == "std/prelude::Eq" && name == "Eq" && arguments.len() == 1 && selected == identity
            ));
        }
    }

    #[test]
    fn does_not_select_equality_evidence_for_mixed_types() {
        assert!(select_equality_evidence("==", named("Int"), named("String")).is_empty());
    }
}

#[cfg(test)]
mod available_source_frame_tests {
    use super::*;
    use crate::SymbolId;

    fn parameter(id: u32) -> SemanticValueType {
        SemanticValueType {
            type_ref: TypedType::Named {
                name: "A".into(),
                arguments: vec![],
            },
            key: SemanticTypeKey::TypeParameter(SymbolId(id)),
        }
    }

    #[test]
    fn deferred_frame_requires_its_fresh_scheme_constraint_and_index() {
        let constraint = TypedConstraint {
            name: "Eq".into(),
            arguments: vec![TypedType::Named {
                name: "Let42T0".into(),
                arguments: vec![],
            }],
        };
        let mut frame = ScopedCallEvidence {
            trait_identity: "std/prelude::Eq".into(),
            constraint: constraint.clone(),
            index: 0,
            source_arguments: None,
        };
        assert!(frame.deferred_parameter_matches(0, "std/prelude::Eq", &constraint));
        assert!(!frame.deferred_parameter_matches(1, "std/prelude::Eq", &constraint));
        assert!(!frame.deferred_parameter_matches(0, "other::Eq", &constraint));
        let mut outer = constraint.clone();
        outer.arguments[0] = parameter(1).type_ref;
        assert!(!frame.deferred_parameter_matches(0, "std/prelude::Eq", &outer));
        frame.source_arguments = Some(vec![parameter(1)]);
        assert!(!frame.deferred_parameter_matches(0, "std/prelude::Eq", &constraint));
    }

    #[test]
    fn available_frame_requires_the_declared_binder_owner_index_and_trait() {
        let declared = parameter(1);
        let frame = ScopedCallEvidence {
            trait_identity: "std/prelude::Eq".into(),
            constraint: TypedConstraint {
                name: "Eq".into(),
                arguments: vec![declared.type_ref.clone()],
            },
            index: 1,
            source_arguments: Some(vec![declared.clone()]),
        };
        assert!(frame.available_parameter_matches(1, "std/prelude::Eq", &[declared.clone()]));
        assert!(!frame.available_parameter_matches(0, "std/prelude::Eq", &[declared.clone()]));
        assert!(!frame.available_parameter_matches(1, "other::Eq", &[declared.clone()]));
        assert!(!frame.available_parameter_matches(1, "std/prelude::Eq", &[parameter(2)]));
        assert!(!frame.available_parameter_matches(1, "std/prelude::Eq", &[]));
        let mut inferred = frame.clone();
        inferred.source_arguments = None;
        assert!(!inferred.available_parameter_matches(1, "std/prelude::Eq", &[declared.clone()]));
        // A record key omits row closedness, so equal keys alone cannot
        // certify that two source constraint arguments have the same type.
        for key in [
            SemanticTypeKey::Other,
            SemanticTypeKey::Invalid,
            SemanticTypeKey::SchemeParameter("A".into()),
            SemanticTypeKey::Record(BTreeMap::new()),
        ] {
            assert!(!same_source_type_identity(&key, &key));
        }
        let closed_record = SemanticValueType {
            type_ref: TypedType::Record {
                closed: true,
                fields: vec![],
            },
            key: SemanticTypeKey::Record(BTreeMap::new()),
        };
        let open_record = SemanticValueType {
            type_ref: TypedType::Record {
                closed: false,
                fields: vec![],
            },
            key: closed_record.key.clone(),
        };
        let mut record_frame = frame.clone();
        record_frame.source_arguments = Some(vec![closed_record.clone()]);
        record_frame.constraint.arguments = vec![closed_record.type_ref.clone()];
        assert!(!record_frame.available_parameter_matches(1, "std/prelude::Eq", &[open_record]));
        let nested_record = SemanticTypeKey::Tuple(vec![closed_record.key]);
        assert!(!same_source_type_identity(&nested_record, &nested_record));
        let nominal = |owner| SemanticTypeKey::Adt {
            owner: SymbolId(owner),
            arguments: vec![declared.clone()],
        };
        assert!(same_source_type_identity(&nominal(3), &nominal(3)));
        assert!(!same_source_type_identity(&nominal(3), &nominal(4)));
        let applied = |id| SemanticTypeKey::Application {
            constructor: Box::new(parameter(id)),
            arguments: vec![declared.clone()],
        };
        assert!(same_source_type_identity(&applied(5), &applied(5)));
        assert!(!same_source_type_identity(&applied(5), &applied(6)));
    }
}
