//! Why each visible instance fails to meet a constraint (spec 12.14).
//! Selection found no instance; this only looks at its candidates again.

use std::collections::BTreeMap;

use seseragi_syntax::{ByteSpan, InterfaceType, SurfaceDecl, TypeParameter};

use super::super::functions::{infer_type_parameters, substitute_type_parameters};
use super::super::semantic_types::semantic_values_are_compatible_without_never;
use super::super::{explained::unidentified_parameter, TypedResolution};
use super::ScopedCallEvidence;
use crate::{SymbolKind, SymbolNamespace, TypedConstraint, TypedType};

/// An instance that a constraint does not select.
pub(crate) struct RejectedInstance {
    pub(crate) head: TypedConstraint,
    pub(crate) origin: InstanceOrigin,
    pub(crate) rejection: Rejection,
}

#[derive(Clone, Copy)]
pub(crate) enum InstanceOrigin {
    /// A `where` in scope.
    Where,
    /// The span is the declaration in this module.
    Module(ByteSpan),
    Imported,
    Standard,
}

pub(crate) enum Rejection {
    /// The first argument that differs, counted from 0.
    Argument {
        index: usize,
        expected: TypedType,
        actual: TypedType,
        /// Whether another argument fits.
        others_fit: bool,
    },
    /// The instance fits, but needs an instance that does not exist.
    Requirement(TypedConstraint),
}

struct Candidate {
    parameters: Vec<TypeParameter>,
    arguments: Vec<TypedType>,
    origin: InstanceOrigin,
}

/// An instance that a candidate needs, with the identity of its trait.
struct Requirement {
    trait_identity: String,
    constraint: TypedConstraint,
}

struct Search<'a> {
    constraint: &'a TypedConstraint,
    trait_identity: String,
    resolution: &'a TypedResolution<'a>,
    scoped: &'a [ScopedCallEvidence],
    rejected: Vec<RejectedInstance>,
}

/// The instances that `constraint` rejects, in the order of selection: this
/// module's, the imported ones, and the standard ones. `None` when the search
/// cannot tell which trait is meant, or finds an instance that fits.
pub(crate) fn rejected_instances(
    constraint: &TypedConstraint,
    scoped: &[ScopedCallEvidence],
    resolution: &TypedResolution<'_>,
) -> Option<Vec<RejectedInstance>> {
    let mut search = Search {
        constraint,
        trait_identity: trait_identity(&constraint.name, resolution)?,
        resolution,
        scoped,
        rejected: Vec::new(),
    };
    search.scoped_constraints()?;
    for declaration in &resolution.resolved().declarations {
        search.local(declaration)?;
        search.derived(declaration)?;
    }
    for instance in &resolution.resolved().dependency_instances {
        search.imported(instance)?;
    }
    search.standard()?;
    Some(search.rejected)
}

/// The one trait that `name` can mean. A constraint keeps only the name, and
/// a callee of another module can need a trait that this module does not name.
fn trait_identity(name: &str, resolution: &TypedResolution<'_>) -> Option<String> {
    let resolved = resolution.resolved();
    let short = name.rsplit('.').next().unwrap_or(name);
    let mut identities = resolved
        .symbols
        .iter()
        .filter(|symbol| symbol.kind == SymbolKind::Trait && symbol.spelling == short)
        .filter_map(|symbol| symbol.canonical.clone())
        .chain(
            resolved
                .imports
                .iter()
                .filter(|import| {
                    import.export.namespace == "trait"
                        && (import.local_name == name
                            || import.export.symbol.rsplit("::").next() == Some(short))
                })
                .map(|import| import.export.symbol.clone()),
        )
        .chain(
            resolved
                .dependency_instances
                .iter()
                .filter(|instance| instance.trait_name == short)
                .map(|instance| instance.trait_identity.clone()),
        )
        .chain(crate::prelude::trait_by_name(short).map(|declaration| declaration.canonical.into()))
        .collect::<Vec<String>>();
    identities.sort();
    identities.dedup();
    match identities.as_slice() {
        [identity] => Some(identity.clone()),
        _ => None,
    }
}

impl Search<'_> {
    fn scoped_constraints(&mut self) -> Option<()> {
        for available in self.scoped {
            if available.trait_identity == self.trait_identity {
                self.reject(
                    Candidate {
                        parameters: Vec::new(),
                        arguments: available.constraint.arguments.clone(),
                        origin: InstanceOrigin::Where,
                    },
                    |_| Some(Vec::new()),
                )?;
            }
        }
        Some(())
    }

    fn local(&mut self, declaration: &SurfaceDecl) -> Option<()> {
        let SurfaceDecl::Instance {
            type_parameters,
            trait_name_span,
            arguments,
            constraints,
            ..
        } = declaration
        else {
            return Some(());
        };
        let resolution = self.resolution;
        let identity = |span| {
            let target = resolution.target(span, SymbolNamespace::Trait)?;
            resolution.symbol(target)?.canonical.clone()
        };
        if identity(*trait_name_span).as_deref() != Some(self.trait_identity.as_str()) {
            return Some(());
        }
        let type_ref = |argument: &_| resolution.semantic_value_from_type_ref(argument).type_ref;
        let candidate = Candidate {
            parameters: type_parameters.clone(),
            arguments: arguments.iter().map(type_ref).collect(),
            origin: InstanceOrigin::Module(*trait_name_span),
        };
        let supertraits = super::direct_supertrait_constraints(
            *trait_name_span,
            &self.constraint.arguments,
            resolution,
        );
        self.reject(candidate, |substitutions| {
            supertraits
                .into_iter()
                .map(|required| {
                    Some(Requirement {
                        trait_identity: required.trait_identity,
                        constraint: required.constraint,
                    })
                })
                .chain(constraints.iter().map(|required| {
                    Some(Requirement {
                        trait_identity: identity(required.name_span)?,
                        constraint: TypedConstraint {
                            name: required.name.clone(),
                            arguments: required
                                .arguments
                                .iter()
                                .map(type_ref)
                                .map(|argument| {
                                    substitute_type_parameters(&argument, substitutions)
                                })
                                .collect(),
                        },
                    })
                }))
                .collect()
        })
    }

    fn derived(&mut self, declaration: &SurfaceDecl) -> Option<()> {
        let (SurfaceDecl::Type {
            name,
            name_span,
            type_parameters,
            deriving,
            ..
        }
        | SurfaceDecl::Newtype {
            name,
            name_span,
            type_parameters,
            deriving,
            ..
        }
        | SurfaceDecl::Struct {
            name,
            name_span,
            type_parameters,
            deriving,
            ..
        }) = declaration
        else {
            return Some(());
        };
        let trait_name = &self.constraint.name;
        if self.trait_identity != prelude_identity(trait_name)
            || !deriving.iter().any(|derived| derived == trait_name)
        {
            return Some(());
        }
        let resolution = self.resolution;
        let canonical = resolution
            .declaration_symbol(*name_span, SymbolKind::Type)?
            .canonical
            .clone()?;
        let candidate = Candidate {
            parameters: type_parameters.clone(),
            arguments: vec![TypedType::ExternalNamed {
                name: name.clone(),
                canonical,
                arguments: parameter_types(type_parameters),
            }],
            origin: InstanceOrigin::Module(*name_span),
        };
        let required = super::super::instances::derived_display_requirements(
            declaration,
            trait_name,
            resolution,
        );
        self.reject(candidate, |substitutions| {
            Some(prelude_requirements(required, substitutions))
        })
    }

    fn imported(&mut self, instance: &crate::ResolvedDependencyInstance) -> Option<()> {
        if !super::imported::same_canonical_trait(&instance.trait_identity, &self.trait_identity) {
            return Some(());
        }
        let InterfaceType::Apply { arguments, .. } = &instance.head else {
            return None;
        };
        let resolution = self.resolution;
        let type_refs = |arguments: &[InterfaceType]| {
            arguments
                .iter()
                .map(|argument| {
                    resolution
                        .semantic_value_from_imported_type(
                            argument.clone(),
                            &instance.provider_module,
                            &instance.type_parameters,
                        )
                        .map(|value| value.type_ref)
                })
                .collect::<Option<Vec<_>>>()
        };
        let candidate = Candidate {
            parameters: instance.type_parameters.clone(),
            arguments: type_refs(arguments)?,
            origin: InstanceOrigin::Imported,
        };
        self.reject(candidate, |substitutions| {
            instance
                .constraints
                .iter()
                .map(|required| {
                    Some(Requirement {
                        trait_identity: required
                            .trait_identity
                            .clone()
                            .unwrap_or_else(|| prelude_identity(&required.name)),
                        constraint: TypedConstraint {
                            name: required.name.clone(),
                            arguments: type_refs(&required.arguments)?
                                .iter()
                                .map(|argument| substitute_type_parameters(argument, substitutions))
                                .collect(),
                        },
                    })
                })
                .collect()
        })
    }

    fn standard(&mut self) -> Option<()> {
        for (head, _) in crate::standard::standard_module_instance_heads(
            Some(&self.trait_identity),
            &self.constraint.name,
        ) {
            self.reject(
                Candidate {
                    parameters: head.parameters,
                    arguments: head.arguments,
                    origin: InstanceOrigin::Standard,
                },
                |_| Some(Vec::new()),
            )?;
        }
        let name = self.constraint.name.as_str();
        if self.trait_identity != prelude_identity(name) {
            return Some(());
        }
        if let [type_ref] = self.constraint.arguments.as_slice() {
            if let Some(required) = super::structural_standard_requirements(name, type_ref) {
                let candidate = Candidate {
                    parameters: Vec::new(),
                    arguments: vec![type_ref.clone()],
                    origin: InstanceOrigin::Standard,
                };
                self.reject(candidate, |substitutions| {
                    Some(prelude_requirements(required, substitutions))
                })?;
            }
        }
        for instance in crate::prelude::standard_instance_templates(name) {
            self.reject(
                Candidate {
                    parameters: instance.parameters,
                    arguments: instance.arguments,
                    origin: InstanceOrigin::Standard,
                },
                |substitutions| Some(prelude_requirements(instance.constraints, substitutions)),
            )?;
        }
        Some(())
    }

    /// Notes why `candidate` does not fit. `None` when it does.
    fn reject(
        &mut self,
        candidate: Candidate,
        requirements: impl FnOnce(&BTreeMap<String, TypedType>) -> Option<Vec<Requirement>>,
    ) -> Option<()> {
        let constraint = self.constraint;
        if candidate.arguments.len() != constraint.arguments.len() {
            return None;
        }
        // The result of an operator does not select an instance.
        let selecting = crate::prelude::selecting_arguments(constraint);
        let pairs = candidate
            .arguments
            .iter()
            .zip(selecting)
            .map(|(template, actual)| super::local::align_partial_constructors(template, actual))
            .collect::<Vec<_>>();
        let mut substitutions = BTreeMap::new();
        for (template, actual) in &pairs {
            infer_type_parameters(template, actual, &candidate.parameters, &mut substitutions);
        }
        let fits = pairs
            .iter()
            .map(|(template, actual)| {
                semantic_values_are_compatible_without_never(
                    &super::evidence_value(
                        &substitute_type_parameters(template, &substitutions),
                        self.resolution,
                    ),
                    &super::evidence_value(actual, self.resolution),
                )
            })
            .collect::<Vec<_>>();
        let rejection = match fits.iter().position(|fits| !fits) {
            Some(index) => {
                // A parameter that the constraint did not fix must not read as
                // a parameter of this module with the same name.
                let mut shown = open_parameters(&candidate.parameters);
                shown.extend(substitutions);
                Rejection::Argument {
                    index,
                    expected: substitute_type_parameters(&candidate.arguments[index], &shown),
                    actual: selecting[index].clone(),
                    others_fit: fits.contains(&true),
                }
            }
            None => {
                let missing = requirements(&substitutions)?.into_iter().find(|required| {
                    super::select_resolved_evidence(
                        &required.constraint,
                        &required.trait_identity,
                        self.resolution,
                        self.scoped,
                    )
                    .is_none()
                })?;
                Rejection::Requirement(missing.constraint)
            }
        };
        let open = open_parameters(&candidate.parameters);
        self.rejected.push(RejectedInstance {
            head: TypedConstraint {
                name: constraint.name.clone(),
                arguments: candidate
                    .arguments
                    .iter()
                    .map(|argument| substitute_type_parameters(argument, &open))
                    .collect(),
            },
            origin: candidate.origin,
            rejection,
        });
        Some(())
    }
}

fn prelude_identity(trait_name: &str) -> String {
    format!("std/prelude::{trait_name}")
}

fn prelude_requirements(
    required: Vec<TypedConstraint>,
    substitutions: &BTreeMap<String, TypedType>,
) -> Vec<Requirement> {
    required
        .into_iter()
        .map(|required| Requirement {
            trait_identity: prelude_identity(&required.name),
            constraint: TypedConstraint {
                arguments: required
                    .arguments
                    .iter()
                    .map(|argument| substitute_type_parameters(argument, substitutions))
                    .collect(),
                name: required.name,
            },
        })
        .collect()
}

fn parameter_types(parameters: &[TypeParameter]) -> Vec<TypedType> {
    parameters
        .iter()
        .map(|parameter| TypedType::Named {
            name: parameter.name.clone(),
            arguments: Vec::new(),
        })
        .collect()
}

fn open_parameters(parameters: &[TypeParameter]) -> BTreeMap<String, TypedType> {
    parameters
        .iter()
        .map(|parameter| {
            (
                parameter.name.clone(),
                unidentified_parameter(&parameter.name),
            )
        })
        .collect()
}
