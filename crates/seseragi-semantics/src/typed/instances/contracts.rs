use crate::{ResolvedModule, SymbolKind, SymbolNamespace, TypedConstraint};
use seseragi_syntax::{
    ByteSpan, InterfaceType, SurfaceDecl, SurfaceMethod, TypeParameter, TypeRef,
};
use std::{borrow::Cow, collections::BTreeMap};

mod model;
mod types;

pub(crate) use model::InstanceContractIssue;
use model::{TraitContract, TraitMethodContract};
pub(super) use types::unrepresented_alias_head;
pub(crate) use types::{alias_constructor_omitted_suffix, alias_constructor_type_function};
pub(super) use types::{canonical_type_identity, has_unrepresented_parameters};
pub(crate) use types::{dependency_head, local_head, CoherenceHead, HeadRelation};

pub(crate) fn has_trait_operator_contract(
    resolved: &ResolvedModule,
    identity: &str,
    operator: &seseragi_syntax::StandardTraitOperator,
) -> bool {
    if let Some(standard) = crate::prelude::trait_by_canonical(identity) {
        return standard.name == operator.trait_name;
    }
    let local = resolved.symbols.iter().find(|symbol| {
        symbol.kind == SymbolKind::Trait && symbol.canonical.as_deref() == Some(identity)
    });
    if let Some(symbol) = local {
        for declaration in &resolved.declarations {
            if let SurfaceDecl::Trait {
                name_span,
                type_parameters,
                methods,
                span,
                ..
            } = declaration
            {
                if *name_span == symbol.origin {
                    return methods
                        .iter()
                        .find(|m| m.name == operator.method_name)
                        .is_some_and(|method| {
                            types::local_operator_method_matches(
                                resolved,
                                *span,
                                type_parameters,
                                method,
                                operator,
                            )
                        });
                }
            }
        }
    }
    resolved
        .imports
        .iter()
        .filter(|import| import.export.namespace == "trait" && import.export.symbol == identity)
        .any(|import| {
            import
                .export
                .methods
                .iter()
                .find(|method| method.name == operator.method_name)
                .is_some_and(|method| {
                    types::imported_operator_method_matches(
                        resolved,
                        &import.export.scheme.type_parameters,
                        method,
                        types::ImportedMethodContext {
                            trait_parameters: &import.export.scheme.type_parameters,
                            bindings: import.scheme_type_bindings.as_deref().unwrap_or(&[]),
                            trait_bindings: import
                                .contract_trait_bindings
                                .as_deref()
                                .unwrap_or(&[]),
                            trait_name: &import.export.name,
                            trait_canonical: identity,
                        },
                        operator,
                    )
                })
        })
}

pub(crate) fn analyze_instance_contracts(
    resolved: &ResolvedModule,
    resolution: &crate::typed::TypedResolution<'_>,
) -> Vec<InstanceContractIssue> {
    resolved
        .declarations
        .iter()
        .filter_map(|declaration| {
            let SurfaceDecl::Instance {
                type_parameters,
                trait_name,
                trait_name_span,
                arguments,
                constraints,
                methods,
                span,
                ..
            } = declaration
            else {
                return None;
            };
            with_trait_contract(resolved, *trait_name_span, |contract| {
                validate_instance(
                    resolved,
                    resolution,
                    type_parameters,
                    trait_name,
                    *trait_name_span,
                    arguments,
                    constraints,
                    methods,
                    *span,
                    contract,
                )
            })
        })
        .flatten()
        .collect()
}

/// For each `where` constraint that the trait declares on `method`, in the
/// trait's order, the position of the same constraint in the instance
/// method's own `where`. None when the method does not match its trait
/// method, which the contract check reports.
pub(crate) fn instance_method_constraint_order(
    resolved: &ResolvedModule,
    trait_name_span: ByteSpan,
    arguments: &[TypeRef],
    method: &SurfaceMethod,
) -> Option<Vec<usize>> {
    with_trait_contract(resolved, trait_name_span, |contract| match contract {
        TraitContract::Local {
            parameters,
            methods,
            span,
        } => {
            let expected = methods
                .iter()
                .find(|expected| expected.name == method.name)?;
            types::method_contracts(resolved, span, parameters, arguments, expected, method)
        }
        TraitContract::Imported {
            name,
            canonical,
            parameters,
            methods,
            bindings,
            trait_bindings,
            ..
        } => {
            let expected = methods
                .iter()
                .find(|expected| expected.name == method.name)?;
            types::imported_method_contracts(
                resolved,
                arguments,
                expected,
                method,
                types::ImportedMethodContext {
                    trait_parameters: parameters,
                    bindings,
                    trait_bindings,
                    trait_name: name,
                    trait_canonical: canonical,
                },
            )
        }
    })
    .flatten()?
    .constraint_order()
}

/// Calls `f` with the contract of the trait an instance names: a Prelude
/// trait, a trait of this module, or an imported trait.
fn with_trait_contract<R>(
    resolved: &ResolvedModule,
    trait_name_span: ByteSpan,
    f: impl FnOnce(TraitContract<'_>) -> R,
) -> Option<R> {
    let Some(trait_spec) = standard_trait_contract(resolved, trait_name_span) else {
        return Some(f(trait_contract(resolved, trait_name_span)?));
    };
    let parameters = trait_spec
        .type_parameters
        .iter()
        .map(|parameter| {
            if parameter.arity == 0 {
                TypeParameter::value(parameter.name)
            } else {
                TypeParameter::constructor(parameter.name, parameter.arity)
            }
        })
        .collect::<Vec<_>>();
    let methods = crate::prelude::TRAIT_METHODS
        .iter()
        .filter(|method| method.trait_name == trait_spec.name)
        .map(|method| crate::typed::interface::prelude_method_interface(method, trait_name_span))
        .collect::<Vec<_>>();
    Some(f(TraitContract::Imported {
        name: trait_spec.name,
        canonical: trait_spec.canonical,
        parameters: &parameters,
        methods: &methods,
        bindings: &[],
        trait_bindings: &[],
        import_span: trait_name_span,
    }))
}

fn standard_trait_contract(
    resolved: &ResolvedModule,
    trait_name_span: ByteSpan,
) -> Option<&'static crate::prelude::PreludeTrait> {
    let target = resolved
        .references
        .iter()
        .find(|reference| {
            reference.namespace == SymbolNamespace::Trait && reference.origin == trait_name_span
        })?
        .target?;
    let symbol = resolved.symbols.iter().find(|symbol| symbol.id == target)?;
    crate::prelude::trait_by_canonical(symbol.canonical.as_deref()?)
}

fn validate_instance(
    resolved: &ResolvedModule,
    resolution: &crate::typed::TypedResolution<'_>,
    instance_parameters: &[TypeParameter],
    trait_name: &str,
    trait_name_span: ByteSpan,
    arguments: &[seseragi_syntax::TypeRef],
    constraints: &[seseragi_syntax::SurfaceConstraint],
    methods: &[SurfaceMethod],
    instance_span: ByteSpan,
    contract: TraitContract<'_>,
) -> Vec<InstanceContractIssue> {
    let mut issues = Vec::new();
    let (parameters, contract_span) = match &contract {
        TraitContract::Local {
            parameters, span, ..
        } => (*parameters, *span),
        TraitContract::Imported {
            parameters,
            import_span,
            ..
        } => (*parameters, *import_span),
    };
    if arguments.len() != parameters.len() {
        issues.push(InstanceContractIssue::ArityMismatch {
            trait_name: trait_name.to_owned(),
            expected: parameters.len(),
            actual: arguments.len(),
            primary: instance_span,
            declaration: contract_span,
        });
        return issues;
    }
    let mismatches = resolution.arity_mismatches();
    for (parameter, argument) in parameters.iter().zip(arguments) {
        // The argument itself is already reported, as in the result type
        // `Maybe` of an `operator`.
        if matches!(*mismatches.holed(argument), TypeRef::Hole { .. }) {
            continue;
        }
        let Some(actual) = type_ref_arity(resolved, instance_parameters, argument) else {
            continue;
        };
        if actual != parameter.arity {
            issues.push(InstanceContractIssue::KindMismatch {
                parameter: parameter.name.clone(),
                expected: parameter.arity,
                actual,
                primary: type_ref_span(argument),
                declaration: contract_span,
            });
        }
    }

    let typed_arguments = arguments
        .iter()
        .map(|argument| crate::typed::typed_type_from_type_ref(resolved, argument))
        .collect::<Vec<_>>();
    // Search with aliases expanded, as instance heads are matched, and report
    // the head as it is written.
    let expanded_arguments = arguments
        .iter()
        .map(|argument| resolution.semantic_value_from_type_ref(argument).type_ref)
        .collect::<Vec<_>>();
    let scoped = crate::typed::scoped_call_evidence(constraints, resolution);
    let supertraits = |arguments: &[crate::TypedType]| {
        crate::typed::direct_supertrait_constraints(trait_name_span, arguments, resolution)
    };
    for (required, written) in supertraits(&expanded_arguments)
        .into_iter()
        .zip(supertraits(&typed_arguments))
    {
        let selected = crate::typed::select_function_call_evidence(
            std::slice::from_ref(&required.constraint),
            &[Some(required.trait_identity)],
            resolution,
            &scoped,
        );
        if selected.is_err() {
            issues.push(InstanceContractIssue::MissingSupertrait {
                supertrait: render_constraint(&written.constraint),
                primary: instance_span,
                declaration: contract_span,
            });
        }
    }

    let mut actual = BTreeMap::<&str, Vec<&SurfaceMethod>>::new();
    for method in methods {
        actual.entry(&method.name).or_default().push(method);
    }
    for duplicates in actual.values().filter(|methods| methods.len() > 1) {
        for method in duplicates.iter().skip(1) {
            issues.push(InstanceContractIssue::DuplicateMethod {
                method: method.name.clone(),
                primary: method.name_span,
                declaration: duplicates[0].name_span,
            });
        }
    }

    let instance_arguments = arguments
        .iter()
        .map(|argument| mismatches.holed(argument).into_owned())
        .collect::<Vec<_>>();
    let arguments_reported = arguments.iter().any(|argument| mismatches.within(argument));
    let expected_methods = match &contract {
        TraitContract::Local { methods, .. } => methods
            .iter()
            .map(TraitMethodContract::Local)
            .collect::<Vec<_>>(),
        TraitContract::Imported { methods, .. } => methods
            .iter()
            .map(TraitMethodContract::Imported)
            .collect::<Vec<_>>(),
    };
    let expected = expected_methods
        .iter()
        .map(|method| (method.name(), method))
        .collect::<BTreeMap<_, _>>();
    for expected_method in &expected_methods {
        let Some(implementation) = actual
            .get(expected_method.name())
            .and_then(|methods| methods.first())
        else {
            issues.push(InstanceContractIssue::MissingMethod {
                method: expected_method.name().to_owned(),
                primary: instance_span,
                contract: contract_method_span(expected_method, contract_span),
            });
            continue;
        };
        if implementation.body.is_none() {
            issues.push(InstanceContractIssue::MissingBody {
                method: expected_method.name().to_owned(),
                primary: implementation.span,
                contract: contract_method_span(expected_method, contract_span),
            });
        }
        let holed_implementation = without_reported_types(implementation, mismatches);
        let comparison = |expected_reported: bool| {
            if arguments_reported
                || expected_reported
                || matches!(holed_implementation, Cow::Owned(_))
            {
                types::Comparison::AroundHoles
            } else {
                types::Comparison::Exact
            }
        };
        let matches = match (&contract, expected_method) {
            (
                TraitContract::Local {
                    parameters, span, ..
                },
                TraitMethodContract::Local(expected),
            ) => {
                let expected = without_reported_types(expected, mismatches);
                types::method_contract_matches(
                    resolved,
                    *span,
                    parameters,
                    &instance_arguments,
                    &expected,
                    &holed_implementation,
                    comparison(matches!(expected, Cow::Owned(_))),
                )
            }
            (
                TraitContract::Imported {
                    name,
                    canonical,
                    parameters,
                    bindings,
                    trait_bindings,
                    ..
                },
                TraitMethodContract::Imported(expected),
            ) => types::imported_method_contract_matches(
                resolved,
                &instance_arguments,
                expected,
                &holed_implementation,
                types::ImportedMethodContext {
                    trait_parameters: parameters,
                    bindings,
                    trait_bindings,
                    trait_name: name,
                    trait_canonical: canonical,
                },
                comparison(false),
            ),
            _ => None,
        };
        if matches == Some(false) {
            issues.push(InstanceContractIssue::SignatureMismatch {
                method: expected_method.name().to_owned(),
                primary: implementation.span,
                contract: contract_method_span(expected_method, contract_span),
            });
        }
    }
    for implementation in methods {
        if !expected.contains_key(implementation.name.as_str()) {
            issues.push(InstanceContractIssue::UnexpectedMethod {
                method: implementation.name.clone(),
                primary: implementation.name_span,
                contract: contract_span,
            });
        }
    }
    issues
}

/// `method` with a hole for each type that `mismatches` reports. It is
/// borrowed when there is none.
fn without_reported_types<'a>(
    method: &'a SurfaceMethod,
    mismatches: &crate::diagnostics::TypeArityMismatches,
) -> Cow<'a, SurfaceMethod> {
    let types = method
        .parameters
        .iter()
        .map(|parameter| &parameter.type_ref)
        .chain([&method.return_type])
        .chain(
            method
                .constraints
                .iter()
                .flat_map(|constraint| &constraint.arguments),
        );
    if !types
        .into_iter()
        .any(|type_ref| mismatches.within(type_ref))
    {
        return Cow::Borrowed(method);
    }
    let mut method = method.clone();
    let types = method
        .parameters
        .iter_mut()
        .map(|parameter| &mut parameter.type_ref)
        .chain([&mut method.return_type])
        .chain(
            method
                .constraints
                .iter_mut()
                .flat_map(|constraint| &mut constraint.arguments),
        );
    for type_ref in types {
        *type_ref = mismatches.without_mismatches(type_ref);
    }
    Cow::Owned(method)
}

fn render_constraint(constraint: &TypedConstraint) -> String {
    crate::TypeDocument::Named {
        name: constraint.name.clone(),
        canonical: None,
        arguments: constraint
            .arguments
            .iter()
            .map(crate::TypeDocument::from_typed_type)
            .collect(),
    }
    .render(crate::TypeRenderOptions::default())
}

fn type_ref_arity(
    resolved: &ResolvedModule,
    instance_parameters: &[TypeParameter],
    type_ref: &TypeRef,
) -> Option<u32> {
    match type_ref {
        TypeRef::Named {
            name,
            arguments,
            span,
        } => {
            let declared = named_type_arity(resolved, instance_parameters, name, *span)?;
            let consumed = arguments
                .iter()
                .filter(|argument| !matches!(argument, TypeRef::Hole { .. }))
                .count() as u32;
            Some(declared.saturating_sub(consumed))
        }
        TypeRef::Hole { .. } => None,
        TypeRef::Record { .. }
        | TypeRef::Tuple { .. }
        | TypeRef::Function { .. }
        | TypeRef::RequirementMerge { .. } => Some(0),
    }
}

fn named_type_arity(
    resolved: &ResolvedModule,
    instance_parameters: &[TypeParameter],
    name: &str,
    origin: ByteSpan,
) -> Option<u32> {
    let target = resolved
        .references
        .iter()
        .find(|reference| {
            reference.namespace == SymbolNamespace::Type && reference.origin == origin
        })?
        .target?;
    let symbol = resolved.symbols.iter().find(|symbol| symbol.id == target)?;
    if symbol.kind == SymbolKind::TypeParameter {
        return instance_parameters
            .iter()
            .find(|parameter| parameter.name == name)
            .map(|parameter| parameter.arity);
    }
    if symbol
        .canonical
        .as_deref()
        .is_some_and(|canonical| canonical.starts_with("std/prelude::"))
    {
        return crate::prelude::type_constructor_arity(name);
    }
    if let Some(arity) = resolved.declarations.iter().find_map(|declaration| {
        let (name_span, parameters) = match declaration {
            SurfaceDecl::Newtype {
                name_span,
                type_parameters,
                ..
            }
            | SurfaceDecl::Alias {
                name_span,
                type_parameters,
                ..
            }
            | SurfaceDecl::Type {
                name_span,
                type_parameters,
                ..
            }
            | SurfaceDecl::Struct {
                name_span,
                type_parameters,
                ..
            } => (name_span, type_parameters),
            _ => return None,
        };
        (*name_span == symbol.origin).then_some(parameters.len() as u32)
    }) {
        return Some(arity);
    }
    resolved
        .imports
        .iter()
        .find(|import| import.symbol == target)
        .and_then(|import| match import.export.representation.as_ref() {
            Some(InterfaceType::TypeConstructor { arity, .. }) => Some(*arity),
            _ if import.export.namespace == "type" => {
                Some(import.export.scheme.type_parameters.len() as u32)
            }
            _ => None,
        })
}

fn type_ref_span(type_ref: &TypeRef) -> ByteSpan {
    match type_ref {
        TypeRef::Named { span, .. }
        | TypeRef::Hole { span }
        | TypeRef::Record { span, .. }
        | TypeRef::Tuple { span, .. }
        | TypeRef::Function { span, .. }
        | TypeRef::RequirementMerge { span, .. } => *span,
    }
}

fn trait_contract<'a>(
    resolved: &'a ResolvedModule,
    trait_name_span: ByteSpan,
) -> Option<TraitContract<'a>> {
    let target = resolved
        .references
        .iter()
        .find(|reference| {
            reference.namespace == SymbolNamespace::Trait && reference.origin == trait_name_span
        })?
        .target?;
    let symbol = resolved
        .symbols
        .iter()
        .find(|symbol| symbol.id == target && symbol.kind == SymbolKind::Trait)?;
    if let Some(contract) = resolved.declarations.iter().find_map(|declaration| {
        let SurfaceDecl::Trait {
            name_span,
            type_parameters,
            methods,
            span,
            ..
        } = declaration
        else {
            return None;
        };
        (*name_span == symbol.origin).then_some(TraitContract::Local {
            parameters: type_parameters,
            methods,
            span: *span,
        })
    }) {
        return Some(contract);
    }
    let imported = resolved.imports.iter().find(|import| {
        import.symbol == target
            && import.export.namespace == "trait"
            && import.export.declaration_kind.as_deref() == Some("trait")
    })?;
    Some(TraitContract::Imported {
        name: &imported.export.name,
        canonical: &imported.export.symbol,
        parameters: &imported.export.scheme.type_parameters,
        methods: &imported.export.methods,
        bindings: imported.scheme_type_bindings.as_deref().unwrap_or(&[]),
        trait_bindings: imported.contract_trait_bindings.as_deref().unwrap_or(&[]),
        import_span: imported.origin,
    })
}

fn contract_method_span(method: &TraitMethodContract<'_>, fallback: ByteSpan) -> ByteSpan {
    match method {
        TraitMethodContract::Local(method) => method.span,
        TraitMethodContract::Imported(_) => fallback,
    }
}
