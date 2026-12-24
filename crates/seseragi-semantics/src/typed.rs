use crate::{
    SymbolId, TypedConstraint, TypedDecl, TypedExpr, TypedModule, TypedModulePatternBinding,
    TypedPattern, TypedScheme, TypedType,
};
use seseragi_syntax::{parse_module_interface, ModuleInterface};
use seseragi_syntax::{SurfaceForeignMember, SurfaceForeignModule};

mod adt;
#[cfg(test)]
mod adt_tests;
mod analysis;
mod call_evidence;
mod effect;
mod effect_analysis;
mod effect_body;
#[cfg(test)]
mod effect_from_either_tests;
mod explained;
#[cfg(test)]
mod explicit_type_argument_tests;
mod function_body;
pub(crate) mod functions;
pub(crate) mod instances;
mod interface;
#[cfg(test)]
mod let_inference_tests;
#[cfg(test)]
mod match_tests;
#[cfg(test)]
mod pattern_binding_tests;
#[cfg(test)]
mod prelude_tests;
mod pure_issues;
mod resolution;
mod semantic_types;
pub(crate) mod service_conflict;
mod surface;
mod surface_expr;
#[cfg(test)]
mod top_level_constraint_tests;
#[cfg(test)]
mod tuple_tests;
mod type_functions;
mod type_ref;

pub(crate) use analysis::{analyze_pure_function, PureFunctionAnalysis};
pub(crate) use call_evidence::{
    direct_supertrait_constraints, inherited_call_evidence, rejected_instances,
    scoped_call_evidence, scoped_call_evidence_from, scoped_resolved_call_evidence,
    select_function_call_evidence, InstanceOrigin, RejectedInstance, Rejection, ScopedCallEvidence,
};
pub(crate) use effect_analysis::contracts::type_ref_span;
pub(crate) use effect_analysis::{analyze_effect_function, EffectFunctionIssue};
pub(crate) use explained::Instantiation;
pub(crate) use explained::{is_identified_variable, ExplainedTypes};
pub(crate) use function_body::FunctionBodyIssue;
use interface::typed_interface_from_modules;
pub(crate) use pure_issues::{
    binding_value_rule, record_expected_source, record_pattern_source, ArrayIssue,
    ConditionalIssue, ExpectedBy, MatchIssue, MissingPattern, MonadDoIssue, PatternConflict,
    PureCallIssue, RangeIssue, RecordIssue, SavedConflict, TypeSource,
};
pub(crate) use resolution::{standard_reference_callables, TypedResolution};
pub(crate) use semantic_types::constructors::declared_parameter_name;
pub(crate) use semantic_types::semantic_values_are_compatible;
use surface::typed_decls_from_surface;
pub(crate) use surface_expr::instantiation::explain_value;
pub(crate) use surface_expr::pattern::type_pattern;
pub(crate) use surface_expr::{analyze_resolved_expression, PureExpressionContext};
use type_ref::typed_type_from_interface_type;
pub(crate) use type_ref::{
    application_argument_type_from_expr, effect_value_type, inferred_type_from_expr,
    typed_type_contains_hole, typed_type_from_type_ref, written_arguments,
};

/// The type of the value that a typed expression gives. An action, such as
/// `println "a"` or a `do` block of `Effect`, gives an `Effect`.
pub fn expression_value_type(expression: &TypedExpr) -> TypedType {
    application_argument_type_from_expr(expression)
}

pub fn type_module_interface(interface: ModuleInterface) -> TypedModule {
    let declarations = interface
        .exports
        .into_iter()
        .filter(|export| export.namespace == "value")
        .filter(|export| export.declaration_kind.as_deref() != Some("constructor"))
        .filter_map(|export| {
            let type_ref = typed_type_from_interface_type(export.scheme.type_ref)?;
            let name = export
                .symbol
                .rsplit_once("::")
                .map_or(export.symbol.as_str(), |(_, name)| name)
                .to_owned();
            Some(TypedDecl::Let {
                bindings: vec![TypedModulePatternBinding {
                    symbol: export.symbol,
                    name: name.clone(),
                    type_ref: type_ref.clone(),
                    origin: export.declaration,
                }],
                pattern: TypedPattern::Binding {
                    symbol: SymbolId(u32::MAX),
                    name,
                    type_ref: type_ref.clone(),
                    origin: export.declaration,
                },
                visibility: export.visibility,
                origin: export.declaration,
                scheme: TypedScheme {
                    type_parameters: export.scheme.type_parameters,
                    constraint_identities: export
                        .scheme
                        .constraints
                        .iter()
                        .map(|constraint| constraint.trait_identity.clone())
                        .collect(),
                    constraints: export
                        .scheme
                        .constraints
                        .into_iter()
                        .map(|constraint| TypedConstraint {
                            name: constraint.name,
                            arguments: constraint
                                .arguments
                                .into_iter()
                                .map(|argument| {
                                    typed_type_from_interface_type(argument)
                                        .unwrap_or(TypedType::Hole)
                                })
                                .collect(),
                        })
                        .collect(),
                    type_ref,
                },
                value: TypedExpr::Integer {
                    value: "0".to_owned(),
                    type_ref: TypedType::Named {
                        name: "Int".to_owned(),
                        arguments: Vec::new(),
                    },
                    origin: export.declaration,
                },
            })
        })
        .collect();

    TypedModule {
        schema: interface.schema,
        stage: "typed-hir".to_owned(),
        source: interface.source,
        module: interface.module,
        foreign_modules: Vec::new(),
        external_type_bindings: Vec::new(),
        member_type_bindings: Vec::new(),
        member_methods: Vec::new(),
        module_dependencies: Vec::new(),
        instances: Vec::new(),
        trait_methods: Vec::new(),
        trait_supertraits: Vec::new(),
        declarations,
    }
}

pub fn type_module(source_name: impl Into<String>, source: &str) -> TypedModule {
    let source_name = source_name.into();
    let resolved = crate::resolve_module(source_name, source);
    typed_module_from_resolved(resolved)
}

pub(crate) fn typed_module_from_resolved(resolved: crate::ResolvedModule) -> TypedModule {
    typed_module_with_bindings(resolved, false).0
}

fn typed_module_with_bindings(
    resolved: crate::ResolvedModule,
    retain_receivers: bool,
) -> (TypedModule, Vec<crate::AnalysisNominalBinding>) {
    let mut resolution = TypedResolution::new(&resolved);
    if retain_receivers {
        // Initial callable/let inference can be speculative. Only the final
        // declaration pass records editor facts from its lexical environment.
        resolution.enable_binding_facts();
    }
    let foreign_modules = typed_foreign_modules(&resolved.foreign_modules, &resolution);
    let declarations = resolved
        .declarations
        .clone()
        .into_iter()
        .flat_map(|declaration| typed_decls_from_surface(declaration, &resolution))
        .collect();
    let external_type_bindings = resolution.external_type_bindings();
    let member_type_bindings = resolution.member_type_bindings(&external_type_bindings);
    let member_methods = resolution.member_methods();
    let module_dependencies = resolution.module_dependencies();
    let instances = instances::analyze_instances(&resolved, &resolution).instances;
    let trait_methods = resolution.trait_method_declarations();
    let trait_supertraits = resolution.trait_supertrait_declarations();
    let nominal_bindings = resolution.nominal_bindings();
    drop(resolution);

    let typed = TypedModule {
        schema: 1,
        stage: "typed-hir".to_owned(),
        source: resolved.source,
        module: resolved.module,
        foreign_modules,
        external_type_bindings,
        member_type_bindings,
        member_methods,
        module_dependencies,
        instances,
        trait_methods,
        trait_supertraits,
        declarations,
    };
    (typed, nominal_bindings)
}

fn typed_foreign_modules(
    modules: &[SurfaceForeignModule],
    resolution: &TypedResolution<'_>,
) -> Vec<crate::TypedForeignModule> {
    let pure_load_specifiers = modules
        .iter()
        .filter(|module| module.members.iter().any(foreign_member_requires_pure_load))
        .map(|module| foreign_specifier_identity(&module.specifier))
        .collect::<std::collections::BTreeSet<_>>();
    modules
        .iter()
        .map(|module| crate::TypedForeignModule {
            visibility: module.visibility,
            language: module.language.clone(),
            specifier: module.specifier.clone(),
            pure_load: pure_load_specifiers
                .contains(&foreign_specifier_identity(&module.specifier)),
            members: module
                .members
                .iter()
                .map(|member| typed_foreign_member(member, resolution))
                .collect(),
            origin: module.span,
        })
        .collect()
}

fn foreign_specifier_identity(specifier: &str) -> String {
    if !specifier.starts_with('.') {
        return specifier.to_owned();
    }
    let mut components = Vec::new();
    for component in specifier.split('/') {
        match component {
            "" | "." => {}
            ".." if components.last().is_some_and(|value| *value != "..") => {
                components.pop();
            }
            value => components.push(value),
        }
    }
    format!("./{}", components.join("/"))
}

fn foreign_member_requires_pure_load(member: &SurfaceForeignMember) -> bool {
    match member {
        SurfaceForeignMember::Function { mode, .. } => {
            *mode == seseragi_syntax::ForeignCallMode::Pure
        }
        SurfaceForeignMember::Value { .. } => true,
        SurfaceForeignMember::OpaqueType { .. } => false,
        SurfaceForeignMember::Namespace { members, .. } => {
            members.iter().any(foreign_member_requires_pure_load)
        }
    }
}

fn typed_foreign_member(
    member: &SurfaceForeignMember,
    resolution: &TypedResolution<'_>,
) -> crate::TypedForeignMember {
    match member {
        SurfaceForeignMember::Function {
            type_parameters,
            mode,
            call_kind,
            name,
            name_span,
            host_name,
            parameters,
            rest_parameter,
            callback_lifetimes,
            release,
            return_type,
            span,
        } => crate::TypedForeignMember::Function {
            type_parameters: type_parameters.clone(),
            mode: *mode,
            call_kind: *call_kind,
            symbol: resolution
                .declaration_symbol(*name_span, crate::SymbolKind::Function)
                .and_then(|symbol| symbol.canonical.clone())
                .unwrap_or_else(|| name.clone()),
            name: name.clone(),
            host_name: host_name.clone(),
            parameters: functions::typed_parameters_from_surface(parameters, resolution),
            rest_parameter: *rest_parameter,
            callback_lifetimes: callback_lifetimes.clone(),
            release: release.clone(),
            return_type: resolution
                .semantic_value_from_type_ref(return_type)
                .type_ref,
            origin: *span,
        },
        SurfaceForeignMember::OpaqueType {
            type_parameters,
            name,
            name_span,
            span,
        } => crate::TypedForeignMember::OpaqueType {
            type_parameters: type_parameters.clone(),
            symbol: resolution
                .declaration_symbol(*name_span, crate::SymbolKind::Type)
                .and_then(|symbol| symbol.canonical.clone())
                .unwrap_or_else(|| name.clone()),
            name: name.clone(),
            origin: *span,
        },
        SurfaceForeignMember::Value {
            name,
            name_span,
            host_name,
            type_ref,
            span,
        } => crate::TypedForeignMember::Value {
            symbol: resolution
                .declaration_symbol(*name_span, crate::SymbolKind::PatternBinding)
                .and_then(|symbol| symbol.canonical.clone())
                .unwrap_or_else(|| name.clone()),
            name: name.clone(),
            host_name: host_name.clone(),
            type_ref: resolution.semantic_value_from_type_ref(type_ref).type_ref,
            origin: *span,
        },
        SurfaceForeignMember::Namespace {
            name,
            name_span,
            host_name,
            members,
            span,
        } => crate::TypedForeignMember::Namespace {
            symbol: resolution
                .declaration_symbol(*name_span, crate::SymbolKind::PatternBinding)
                .and_then(|symbol| symbol.canonical.clone())
                .unwrap_or_else(|| name.clone()),
            name: name.clone(),
            host_name: host_name.clone(),
            members: members
                .iter()
                .map(|member| typed_foreign_member(member, resolution))
                .collect(),
            origin: *span,
        },
    }
}

fn type_module_with_interface(
    source: &str,
    shallow: ModuleInterface,
) -> (TypedModule, crate::TypedModuleInterface) {
    let resolved = crate::resolve::resolve_module_from_interface(shallow.clone(), source);
    type_resolved_module_with_public_interface(shallow, resolved)
}

pub(crate) fn type_resolved_module_with_public_interface(
    shallow: ModuleInterface,
    resolved: crate::ResolvedModule,
) -> (TypedModule, crate::TypedModuleInterface) {
    let (typed, interface, _) = type_resolved_module_with_source_facts(shallow, resolved, false);
    (typed, interface)
}

pub(crate) fn type_resolved_module_with_analysis(
    shallow: ModuleInterface,
    resolved: crate::ResolvedModule,
) -> (
    TypedModule,
    crate::TypedModuleInterface,
    Vec<crate::AnalysisNominalBinding>,
) {
    type_resolved_module_with_source_facts(shallow, resolved, true)
}

fn type_resolved_module_with_source_facts(
    shallow: ModuleInterface,
    resolved: crate::ResolvedModule,
    retain_receivers: bool,
) -> (
    TypedModule,
    crate::TypedModuleInterface,
    Vec<crate::AnalysisNominalBinding>,
) {
    let dependency_instances = resolved.dependency_instances.clone();
    let deprecations = resolved.deprecations.clone();
    let mut operator_notices = resolved.operator_deprecations.clone();
    let operator_sources = crate::deprecated_operators::sources(&resolved);
    let environments = crate::diagnostics::EnvironmentParameters::collect(&resolved);
    let (typed, nominal_bindings) = typed_module_with_bindings(resolved, retain_receivers);
    operator_notices.extend(crate::deprecated_operators::local(operator_sources, &typed));
    let mut typed_interface =
        typed_interface_from_modules(shallow, &typed, &dependency_instances, &deprecations);
    environments.describe(&typed.module, &mut typed_interface.exports);
    typed_interface.operator_deprecations = crate::deprecated_operators::merge(operator_notices)
        .into_iter()
        .filter(|notice| {
            typed_interface.instances.iter().any(|instance| {
                instance.identity.as_deref() == Some(notice.instance.as_str())
                    && instance.provider_module.as_deref() == Some(notice.provider_module.as_str())
                    && instance.trait_identity.as_deref() == Some(notice.trait_identity.as_str())
            })
        })
        .collect();
    (typed, typed_interface, nominal_bindings)
}

pub fn type_module_public_interface(
    source_name: impl Into<String>,
    source: &str,
) -> crate::TypedModuleInterface {
    let source_name = source_name.into();
    let shallow = parse_module_interface(source_name.clone(), source);
    let diagnostics = crate::diagnostics::semantic_diagnostics(source_name.clone(), source);
    if !diagnostics.diagnostics.is_empty() {
        return crate::TypedModuleInterface {
            schema: shallow.schema,
            stage: "typed-interface".to_owned(),
            module: shallow.module,
            source: shallow.source,
            dependencies: shallow.dependencies,
            exports: Vec::new(),
            namespace_deprecations: Vec::new(),
            operator_deprecations: Vec::new(),
            operators: Vec::new(),
            instances: Vec::new(),
        };
    }
    let (_, typed_interface) = type_module_with_interface(source, shallow);
    typed_interface
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{unit_type, TypedDoStatement, TypedEffect, TypedParameter, TypedRecordField};
    use seseragi_syntax::ByteSpan;
    use seseragi_syntax::InterfaceType;
    use seseragi_syntax::Visibility;

    fn named_type(name: &str) -> TypedType {
        TypedType::Named {
            name: name.to_owned(),
            arguments: Vec::new(),
        }
    }

    #[test]
    fn expands_user_aliases_and_task_in_typed_hir() {
        let typed = type_module(
            "artifact/type-aliases/main.ssrg",
            "alias UserId = Int\n\
             alias Pair<A> = { left: A, right: A }\n\
             pub alias Work<A> = Task<A>\n\
             pub fn userId value: UserId -> UserId = value\n\
             pub fn pair value: Int -> Pair<Int> = { left: value, right: value }\n\
             pub fn work value: Work<Int> -> Task<Int> = value\n\
             effect fn compact = succeed 1\n",
        );

        let aliases = typed
            .declarations
            .iter()
            .filter(|declaration| matches!(declaration, TypedDecl::Alias { .. }))
            .count();
        assert_eq!(aliases, 3);
        let work = typed
            .declarations
            .iter()
            .find_map(|declaration| match declaration {
                TypedDecl::Fn { symbol, scheme, .. } if symbol.ends_with("::work") => {
                    Some(&scheme.type_ref)
                }
                _ => None,
            })
            .expect("work function exists");
        assert!(matches!(
            work,
            TypedType::Named { name, arguments }
                if name == "Effect"
                    && arguments.len() == 3
                    && matches!(&arguments[0], TypedType::Record { fields, .. } if fields.is_empty())
                    && matches!(&arguments[1], TypedType::Named { name, .. } if name == "Never")
                    && matches!(&arguments[2], TypedType::Named { name, .. } if name == "Int")
        ));
        let compact = typed
            .declarations
            .iter()
            .find_map(|declaration| match declaration {
                TypedDecl::EffectFn { symbol, effect, .. } if symbol.ends_with("::compact") => {
                    Some(effect)
                }
                _ => None,
            })
            .expect("compact effect function exists");
        assert!(matches!(
            &compact.environment,
            TypedType::Record { closed: true, fields } if fields.is_empty()
        ));
        assert!(matches!(
            &compact.failure,
            TypedType::Named { name, arguments } if name == "Never" && arguments.is_empty()
        ));
        assert_eq!(compact.success, work_arguments(work)[2]);
    }

    #[test]
    fn expands_higher_kinded_alias_parameters_and_partial_constructors() {
        let typed = type_module(
            "artifact/higher-kinded-alias/main.ssrg",
            "alias StateT<S, M<_>, A> = S -> M<(A, S)>\n\
             alias OptionalState<S, A> = StateT<S, Maybe, A>\n\
             alias EitherState<E, S, A> = StateT<S, Either<E, _>, A>\n\
             type Box<A> = | Boxed A\n\
             alias BoxState<S, A> = StateT<S, Box, A>\n",
        );

        let state = typed
            .declarations
            .iter()
            .find_map(|declaration| match declaration {
                TypedDecl::Alias {
                    name,
                    type_parameters,
                    ..
                } if name == "StateT" => Some(type_parameters),
                _ => None,
            })
            .expect("StateT alias exists");
        assert_eq!(
            state,
            &vec![
                seseragi_syntax::TypeParameter::value("S"),
                seseragi_syntax::TypeParameter::constructor("M", 1),
                seseragi_syntax::TypeParameter::value("A"),
            ]
        );

        assert_state_alias(&typed, "OptionalState", "Maybe", &[]);
        assert_state_alias(&typed, "EitherState", "Either", &["E"]);
        assert_state_alias(&typed, "BoxState", "Box", &[]);
    }

    #[test]
    fn preserves_higher_kinded_aliases_in_the_typed_interface() {
        let interface = type_module_public_interface(
            "artifact/higher-kinded-alias-interface/main.ssrg",
            "pub alias StateT<S, M<_>, A> = S -> M<(A, S)>\n",
        );
        let state = interface
            .exports
            .iter()
            .find(|export| export.name == "StateT")
            .expect("StateT export");

        assert_eq!(
            state.scheme.type_parameters,
            vec![
                seseragi_syntax::TypeParameter::value("S"),
                seseragi_syntax::TypeParameter::constructor("M", 1),
                seseragi_syntax::TypeParameter::value("A"),
            ]
        );
        assert!(
            matches!(state.representation.as_ref(), Some(InterfaceType::Function {
            parameter,
            result,
        }) if matches!(parameter.as_ref(), InterfaceType::Named { name, arguments }
            if name == "S" && arguments.is_empty())
            && matches!(result.as_ref(), InterfaceType::Named { name, arguments }
                if name == "M" && arguments.len() == 1))
        );
    }

    fn assert_state_alias(
        typed: &TypedModule,
        alias_name: &str,
        constructor: &str,
        fixed_arguments: &[&str],
    ) {
        let target = typed
            .declarations
            .iter()
            .find_map(|declaration| match declaration {
                TypedDecl::Alias { name, target, .. } if name == alias_name => Some(target),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{alias_name} alias exists"));
        let TypedType::Function { parameter, result } = target else {
            panic!("expected state function alias, received {target:?}");
        };
        assert!(
            matches!(parameter.as_ref(), TypedType::Named { name, arguments }
            if name == "S" && arguments.is_empty())
        );
        let TypedType::Named { name, arguments } = result.as_ref() else {
            panic!("expected applied state constructor, received {result:?}");
        };
        assert_eq!(name, constructor);
        assert_eq!(arguments.len(), fixed_arguments.len() + 1);
        for (actual, expected) in arguments.iter().zip(fixed_arguments) {
            assert!(matches!(actual, TypedType::Named { name, arguments }
                if name == expected && arguments.is_empty()));
        }
        assert!(
            matches!(arguments.last(), Some(TypedType::Tuple { elements })
            if matches!(elements.as_slice(), [
                TypedType::Named { name: first, arguments: first_arguments },
                TypedType::Named { name: second, arguments: second_arguments },
            ] if first == "A" && first_arguments.is_empty()
                && second == "S" && second_arguments.is_empty()))
        );
    }

    fn work_arguments(type_ref: &TypedType) -> &[TypedType] {
        match type_ref {
            TypedType::Named { name, arguments } if name == "Effect" => arguments,
            _ => panic!("expected canonical Effect type, received {type_ref:?}"),
        }
    }

    #[test]
    fn types_generic_inherent_method_calls_as_static_function_calls() {
        let typed = type_module(
            "artifact/inherent-method/main.ssrg",
            "struct Box<A> { value: A }\n\
             impl<A> Box<A> {\n\
               fn get self: Box<A> -> A = self.value\n\
               fn map<B> self: Box<A> -> f: (A -> B) -> Box<B> =\n\
                 Box { value: f self.value }\n\
             }\n\
             let answer: Box<Int> = Box { value: 21 }\n\
             let doubled: Box<Int> = answer.map (\\value -> value + value)\n\
             pub let result: Int = doubled.get\n",
        );

        assert_eq!(typed.declarations.len(), 6);
        let TypedDecl::Let { value, .. } = &typed.declarations[4] else {
            panic!("expected doubled binding");
        };
        assert!(
            matches!(
                value,
                TypedExpr::Call { callee, arguments, type_ref, .. }
                    if callee.ends_with("::Box::map")
                        && arguments.len() == 2
                        && matches!(type_ref, TypedType::Named { name, arguments } if name == "Box" && matches!(arguments.as_slice(), [TypedType::Named { name, .. }] if name == "Int"))
            ),
            "{value:#?}"
        );
        let TypedDecl::Let { value, .. } = &typed.declarations[5] else {
            panic!("expected result binding");
        };
        assert!(
            matches!(
                value,
                TypedExpr::Call { callee, arguments, type_ref, .. }
                    if callee.ends_with("::Box::get")
                        && arguments.len() == 1
                        && matches!(type_ref, TypedType::Named { name, .. } if name == "Int")
            ),
            "{value:#?}"
        );
    }

    #[test]
    fn types_template_interpolation_with_selected_show_evidence() {
        let typed = type_module(
            "artifact/template-show/main.ssrg",
            "pub type Badge deriving Show = | Active\n\
             pub fn label name: String -> badge: Badge -> String = `Hello ${name}: ${badge}`\n",
        );

        let TypedDecl::Fn { body, .. } = &typed.declarations[1] else {
            panic!("expected function declaration");
        };
        let TypedExpr::Template { parts, .. } = body else {
            panic!("expected typed template");
        };
        assert!(matches!(
            &parts[1],
            crate::TypedTemplatePart::Interpolation {
                evidence: Some(crate::TypedCallEvidence {
                    evidence: crate::TypedInstanceEvidence::Standard { identity, .. },
                    ..
                }),
                ..
            } if identity == "Show<std/prelude::String>"
        ));
        assert!(
            matches!(
                &parts[3],
                crate::TypedTemplatePart::Interpolation {
                    evidence: Some(crate::TypedCallEvidence {
                        evidence: crate::TypedInstanceEvidence::Local { identity, .. },
                        ..
                    }),
                    ..
                } if identity == "Show<artifact/template-show::Badge>"
            ),
            "unexpected derived Show evidence: {:?}",
            &parts[3]
        );
    }

    #[test]
    fn desugars_print_value_through_show_evidence_and_console_print() {
        let typed = type_module(
            "artifact/print-value/main.ssrg",
            "pub effect fn main = printValue (-2)\n",
        );

        let TypedDecl::EffectFn { body, .. } = &typed.declarations[0] else {
            panic!("expected effect function declaration");
        };
        let TypedExpr::EffectCall {
            operation,
            arguments,
            ..
        } = body
        else {
            panic!("expected printValue to become a standard effect call");
        };
        assert_eq!(operation, "std/prelude::print");
        let [TypedExpr::Template { parts, .. }] = arguments.as_slice() else {
            panic!("expected printValue to render through a template");
        };
        assert!(matches!(
            parts.as_slice(),
            [crate::TypedTemplatePart::Interpolation {
                evidence: Some(crate::TypedCallEvidence {
                    evidence: crate::TypedInstanceEvidence::Standard { identity, .. },
                    ..
                }),
                ..
            }] if identity == "Show<std/prelude::Int>"
        ));
    }

    #[test]
    fn types_basic_public_let() {
        let typed = type_module("artifact/basic/main.ssrg", "pub let answer: Int = 42\n");

        assert_eq!(typed.schema, 1);
        assert_eq!(typed.stage, "typed-hir");
        assert_eq!(typed.module, "artifact/basic");
        assert_eq!(typed.source, "main.ssrg");
        assert_eq!(
            typed.declarations,
            vec![TypedDecl::Let {
                bindings: vec![TypedModulePatternBinding {
                    symbol: "artifact/basic::answer".to_owned(),
                    name: "answer".to_owned(),
                    type_ref: named_type("Int"),
                    origin: ByteSpan { start: 8, end: 14 },
                }],
                pattern: TypedPattern::Binding {
                    symbol: SymbolId(0),
                    name: "answer".to_owned(),
                    type_ref: named_type("Int"),
                    origin: ByteSpan { start: 8, end: 14 },
                },
                visibility: Visibility::Public,
                origin: ByteSpan { start: 0, end: 24 },
                scheme: TypedScheme {
                    type_parameters: Vec::new(),
                    constraints: Vec::new(),
                    constraint_identities: Vec::new(),
                    type_ref: TypedType::Named {
                        name: "Int".to_owned(),
                        arguments: Vec::new(),
                    },
                },
                value: TypedExpr::Integer {
                    value: "42".to_owned(),
                    type_ref: TypedType::Named {
                        name: "Int".to_owned(),
                        arguments: Vec::new(),
                    },
                    origin: ByteSpan { start: 22, end: 24 },
                },
            }]
        );
    }

    #[test]
    fn types_private_and_public_lets() {
        let typed = type_module(
            "artifact/multiple-lets/main.ssrg",
            "let first = 1\npub let second: Int = 2\n",
        );

        assert_eq!(
            typed.declarations,
            vec![
                TypedDecl::Let {
                    bindings: vec![TypedModulePatternBinding {
                        symbol: "artifact/multiple-lets::first".to_owned(),
                        name: "first".to_owned(),
                        type_ref: named_type("Int"),
                        origin: ByteSpan { start: 4, end: 9 },
                    }],
                    pattern: TypedPattern::Binding {
                        symbol: SymbolId(0),
                        name: "first".to_owned(),
                        type_ref: named_type("Int"),
                        origin: ByteSpan { start: 4, end: 9 },
                    },
                    visibility: Visibility::Private,
                    origin: ByteSpan { start: 0, end: 13 },
                    scheme: TypedScheme {
                        type_parameters: Vec::new(),
                        constraints: Vec::new(),
                        constraint_identities: Vec::new(),
                        type_ref: TypedType::Named {
                            name: "Int".to_owned(),
                            arguments: Vec::new(),
                        },
                    },
                    value: TypedExpr::Integer {
                        value: "1".to_owned(),
                        type_ref: TypedType::Named {
                            name: "Int".to_owned(),
                            arguments: Vec::new(),
                        },
                        origin: ByteSpan { start: 12, end: 13 },
                    },
                },
                TypedDecl::Let {
                    bindings: vec![TypedModulePatternBinding {
                        symbol: "artifact/multiple-lets::second".to_owned(),
                        name: "second".to_owned(),
                        type_ref: named_type("Int"),
                        origin: ByteSpan { start: 22, end: 28 },
                    }],
                    pattern: TypedPattern::Binding {
                        symbol: SymbolId(1),
                        name: "second".to_owned(),
                        type_ref: named_type("Int"),
                        origin: ByteSpan { start: 22, end: 28 },
                    },
                    visibility: Visibility::Public,
                    origin: ByteSpan { start: 14, end: 37 },
                    scheme: TypedScheme {
                        type_parameters: Vec::new(),
                        constraints: Vec::new(),
                        constraint_identities: Vec::new(),
                        type_ref: TypedType::Named {
                            name: "Int".to_owned(),
                            arguments: Vec::new(),
                        },
                    },
                    value: TypedExpr::Integer {
                        value: "2".to_owned(),
                        type_ref: TypedType::Named {
                            name: "Int".to_owned(),
                            arguments: Vec::new(),
                        },
                        origin: ByteSpan { start: 36, end: 37 },
                    },
                },
            ]
        );
    }

    #[test]
    fn types_range_comprehension_with_iterable_evidence_and_guard() {
        let typed = type_module(
            "artifact/range-comprehension/main.ssrg",
            "pub fn evenSquares limit: Int -> Array<Int> = [n * n | n <- 1..=limit, n % 2 == 0]\n",
        );

        let TypedDecl::Fn { body, .. } = &typed.declarations[0] else {
            panic!("expected function declaration");
        };
        let TypedExpr::ArrayComprehension {
            element,
            clauses,
            type_ref,
            ..
        } = body
        else {
            panic!("expected typed array comprehension: {body:#?}");
        };
        assert!(matches!(element.as_ref(), TypedExpr::Binary { operator, .. } if operator == "*"));
        assert_eq!(
            type_ref,
            &TypedType::Named {
                name: "Array".to_owned(),
                arguments: vec![TypedType::Named {
                    name: "Int".to_owned(),
                    arguments: Vec::new(),
                }],
            }
        );
        assert!(matches!(
            &clauses[0],
            crate::TypedComprehensionClause::Generator {
                pattern: crate::TypedPattern::Binding { name, .. },
                evidence: crate::TypedCallEvidence {
                    evidence: crate::TypedInstanceEvidence::Standard { identity, .. },
                    ..
                },
                ..
            } if name == "n" && identity == "std/range::Iterable"
        ));
        assert!(matches!(
            &clauses[1],
            crate::TypedComprehensionClause::Guard {
                condition: TypedExpr::Binary { operator, .. },
                ..
            } if operator == "=="
        ));
    }

    #[test]
    fn types_list_comprehension_with_standard_iterable_evidence() {
        let typed = type_module(
            "artifact/list-comprehension/main.ssrg",
            "pub fn squares values: List<Int> -> List<Int> = `[value * value | value <- values, value % 2 == 1]\n",
        );

        let TypedDecl::Fn { body, .. } = &typed.declarations[0] else {
            panic!("expected function declaration");
        };
        let TypedExpr::ListComprehension {
            clauses, type_ref, ..
        } = body
        else {
            panic!("expected typed list comprehension: {body:#?}");
        };
        assert_eq!(
            type_ref,
            &TypedType::Named {
                name: "List".to_owned(),
                arguments: vec![TypedType::Named {
                    name: "Int".to_owned(),
                    arguments: Vec::new(),
                }],
            }
        );
        assert!(matches!(
            &clauses[0],
            crate::TypedComprehensionClause::Generator {
                evidence: crate::TypedCallEvidence {
                    evidence: crate::TypedInstanceEvidence::Standard { identity, .. },
                    ..
                },
                ..
            } if identity == "std/list::Iterable"
        ));
    }

    #[test]
    fn infers_user_iterable_element_type_and_selects_local_evidence() {
        let typed = type_module(
            "artifact/user-iterable/main.ssrg",
            "type Bucket = | Bucket Int\n\
             fn advance limit: Int -> current: Int -> Maybe<(Int, Int)> =\n\
               if current <= limit then Just (current, current + 1) else Nothing\n\
             instance Iterable<Bucket, Int> {\n\
               fn iterate values: Bucket -> Iterator<Int> =\n\
                 match values { Bucket limit -> unfold (advance limit) 1 }\n\
             }\n\
             pub fn values bucket: Bucket -> Array<Int> = [value | value <- bucket]\n",
        );

        let body = typed.declarations.iter().find_map(|declaration| {
            let TypedDecl::Fn { symbol, body, .. } = declaration else {
                return None;
            };
            symbol.ends_with("::values").then_some(body)
        });
        let Some(TypedExpr::ArrayComprehension { clauses, .. }) = body else {
            panic!("expected user Iterable comprehension: {body:#?}");
        };
        assert!(matches!(
            &clauses[0],
            crate::TypedComprehensionClause::Generator {
                pattern: crate::TypedPattern::Binding { type_ref, .. },
                evidence: crate::TypedCallEvidence {
                    evidence: crate::TypedInstanceEvidence::Local { identity, .. },
                    ..
                },
                ..
            } if type_ref == &TypedType::Named {
                name: "Int".to_owned(),
                arguments: Vec::new(),
            } && identity.contains("::Iterable<")
        ));
    }

    #[test]
    fn infers_comprehension_element_from_scoped_iterable_evidence() {
        let typed = type_module(
            "artifact/generic-iterable/main.ssrg",
            "pub fn collect<C, A> values: C -> Array<A>\n\
             where Iterable<C, A> =\n\
               [value | value <- values]\n",
        );

        let TypedDecl::Fn { body, .. } = &typed.declarations[0] else {
            panic!("expected generic collect function");
        };
        let TypedExpr::ArrayComprehension { clauses, .. } = body else {
            panic!("expected generic Iterable comprehension: {body:#?}");
        };
        assert!(matches!(
            &clauses[0],
            crate::TypedComprehensionClause::Generator {
                pattern: crate::TypedPattern::Binding { type_ref, .. },
                evidence: crate::TypedCallEvidence {
                    evidence: crate::TypedInstanceEvidence::Parameter { index: 0 },
                    ..
                },
                ..
            } if type_ref == &TypedType::Named {
                name: "A".to_owned(),
                arguments: Vec::new(),
            }
        ));
    }

    #[test]
    fn types_effect_main() {
        let typed = type_module(
            "artifact/effect-main/main.ssrg",
            "pub effect fn main -> Unit\nwith Console\nfails ConsoleError =\n  println \"hello\"\n",
        );

        assert_eq!(
            typed.declarations,
            vec![TypedDecl::EffectFn {
                symbol: "artifact/effect-main::main".to_owned(),
                visibility: Visibility::Public,
                origin: ByteSpan { start: 0, end: 78 },
                inferred_contract: false,
                type_parameters: Vec::new(),
                constraints: Vec::new(),
                constraint_identities: Vec::new(),
                parameters: vec![TypedParameter::ImplicitUnit {
                    type_ref: resolution::canonical_unit_value_type().type_ref,
                }],
                effect: TypedEffect {
                    environment: TypedType::Record {
                        closed: true,
                        fields: vec![TypedRecordField {
                            name: "console".to_owned(),
                            optional: false,
                            type_ref: TypedType::ExternalNamed {
                                name: "Console".to_owned(),
                                canonical: "std/prelude::Console".to_owned(),
                                arguments: Vec::new(),
                            },
                        }],
                    },
                    failure: TypedType::ExternalNamed {
                        name: "ConsoleError".to_owned(),
                        canonical: "std/prelude::ConsoleError".to_owned(),
                        arguments: Vec::new()
                    },
                    success: unit_type(),
                },
                body: TypedExpr::EffectCall {
                    operation: "std/prelude::println".to_owned(),
                    effect: TypedEffect {
                        environment: TypedType::Record {
                            closed: true,
                            fields: vec![TypedRecordField {
                                name: "console".to_owned(),
                                optional: false,
                                type_ref: TypedType::ExternalNamed {
                                    name: "Console".to_owned(),
                                    canonical: "std/prelude::Console".to_owned(),
                                    arguments: Vec::new()
                                }
                            }]
                        },
                        failure: TypedType::ExternalNamed {
                            name: "ConsoleError".to_owned(),
                            canonical: "std/prelude::ConsoleError".to_owned(),
                            arguments: Vec::new()
                        },
                        success: unit_type()
                    },
                    arguments: vec![TypedExpr::String {
                        value: "hello".to_owned(),
                        type_ref: TypedType::Named {
                            name: "String".to_owned(),
                            arguments: Vec::new(),
                        },
                        origin: ByteSpan { start: 71, end: 78 },
                    }],
                    origin: ByteSpan { start: 63, end: 78 },
                },
            }]
        );
    }

    #[test]
    fn types_compact_effect_fn_infers_println_contract() {
        let typed = type_module(
            "artifact/effect-compact-greet/main.ssrg",
            "effect fn greet name: String =\n  println \"hello\"\n",
        );

        assert_eq!(
            typed.declarations,
            vec![TypedDecl::EffectFn {
                symbol: "artifact/effect-compact-greet::greet".to_owned(),
                visibility: Visibility::Private,
                origin: ByteSpan { start: 0, end: 48 },
                inferred_contract: true,
                type_parameters: Vec::new(),
                constraints: Vec::new(),
                constraint_identities: Vec::new(),
                parameters: vec![TypedParameter::Named {
                    name: "name".to_owned(),
                    type_ref: TypedType::Named {
                        name: "String".to_owned(),
                        arguments: Vec::new(),
                    },
                    origin: ByteSpan { start: 16, end: 20 },
                }],
                effect: TypedEffect {
                    environment: TypedType::Record {
                        closed: true,
                        fields: vec![TypedRecordField {
                            name: "console".to_owned(),
                            optional: false,
                            type_ref: TypedType::ExternalNamed {
                                name: "Console".to_owned(),
                                canonical: "std/prelude::Console".to_owned(),
                                arguments: Vec::new()
                            },
                        }],
                    },
                    failure: TypedType::ExternalNamed {
                        name: "ConsoleError".to_owned(),
                        canonical: "std/prelude::ConsoleError".to_owned(),
                        arguments: Vec::new()
                    },
                    success: unit_type(),
                },
                body: TypedExpr::EffectCall {
                    operation: "std/prelude::println".to_owned(),
                    effect: TypedEffect {
                        environment: TypedType::Record {
                            closed: true,
                            fields: vec![TypedRecordField {
                                name: "console".to_owned(),
                                optional: false,
                                type_ref: TypedType::ExternalNamed {
                                    name: "Console".to_owned(),
                                    canonical: "std/prelude::Console".to_owned(),
                                    arguments: Vec::new()
                                }
                            }]
                        },
                        failure: TypedType::ExternalNamed {
                            name: "ConsoleError".to_owned(),
                            canonical: "std/prelude::ConsoleError".to_owned(),
                            arguments: Vec::new()
                        },
                        success: unit_type()
                    },
                    arguments: vec![TypedExpr::String {
                        value: "hello".to_owned(),
                        type_ref: TypedType::Named {
                            name: "String".to_owned(),
                            arguments: Vec::new(),
                        },
                        origin: ByteSpan { start: 41, end: 48 },
                    }],
                    origin: ByteSpan { start: 33, end: 48 },
                },
            }]
        );
    }

    #[test]
    fn propagates_same_module_compact_effect_callee_contracts() {
        let typed = type_module(
            "artifact/compact-effect-callee/main.ssrg",
            r#"effect fn hello value: String =
  println value

effect fn keep<A> value: A =
  succeed value

pub effect fn main =
  do {
    hello "normal"
    hello $ "dollar"
    value <- keep 41
    hello (show value)
  }
"#,
        );

        let main = typed
            .declarations
            .iter()
            .find_map(|declaration| match declaration {
                TypedDecl::EffectFn {
                    symbol,
                    effect,
                    body,
                    ..
                } if symbol.ends_with("::main") => Some((effect, body)),
                _ => None,
            })
            .expect("main effect function exists");
        assert!(matches!(
            main.0,
            TypedEffect {
                environment: TypedType::Record { fields, .. },
                failure: TypedType::ExternalNamed { canonical: failure, .. },
                success: TypedType::Named { name: success, .. },
            } if matches!(fields.as_slice(), [TypedRecordField { name, type_ref: TypedType::ExternalNamed { canonical: service, .. }, .. }]
                if name == "console" && service == "std/prelude::Console")
                && failure == "std/prelude::ConsoleError"
                && success == "Unit"
        ));

        let TypedExpr::DoBlock {
            statements, result, ..
        } = main.1
        else {
            panic!("expected compact caller do block: {:#?}", main.1);
        };
        assert!(matches!(
            statements.as_slice(),
            [
                TypedDoStatement::Effect { value: TypedExpr::Call { callee: first, .. } },
                TypedDoStatement::Effect { value: TypedExpr::Call { callee: second, .. } },
                TypedDoStatement::Bind { value: TypedExpr::Call { callee: generic, type_ref: TypedType::Named { name, arguments }, .. }, .. },
            ] if first.ends_with("::hello")
                && second.ends_with("::hello")
                && generic.ends_with("::keep")
                && name == "Effect"
                && matches!(arguments.as_slice(), [_, _, TypedType::Named { name, .. }] if name == "Int")
        ));
        assert!(matches!(
            result.as_ref(),
            TypedExpr::Call { callee, .. } if callee.ends_with("::hello")
        ));
    }

    #[test]
    fn types_compact_read_line_with_stdin_and_maybe_string_contract() {
        let typed = type_module(
            "artifact/effect-compact-read-line/main.ssrg",
            "pub effect fn nextLine = readLine ()\n",
        );

        let TypedDecl::EffectFn { effect, body, .. } = &typed.declarations[0] else {
            panic!("expected effect function declaration");
        };
        assert_eq!(
            effect.environment,
            TypedType::Record {
                closed: true,
                fields: vec![TypedRecordField {
                    name: "stdin".to_owned(),
                    optional: false,
                    type_ref: TypedType::ExternalNamed {
                        name: "Stdin".to_owned(),
                        canonical: "std/prelude::Stdin".to_owned(),
                        arguments: Vec::new(),
                    },
                }],
            }
        );
        assert_eq!(
            effect.failure,
            TypedType::ExternalNamed {
                name: "StdinError".to_owned(),
                canonical: "std/prelude::StdinError".to_owned(),
                arguments: Vec::new(),
            }
        );
        assert_eq!(
            effect.success,
            TypedType::Named {
                name: "Maybe".to_owned(),
                arguments: vec![TypedType::Named {
                    name: "String".to_owned(),
                    arguments: Vec::new(),
                }],
            }
        );
        assert!(matches!(
            body,
            TypedExpr::EffectCall { operation, arguments, .. }
                if operation == "std/prelude::readLine" && arguments.is_empty()
        ));
    }

    #[test]
    fn typed_interface_exports_compact_effect_fn_contract() {
        let interface = type_module_public_interface(
            "artifact/effect-compact-public/main.ssrg",
            "pub effect fn greet name: String =\n  println \"hello\"\n",
        );

        let export = &interface.exports[0];
        assert_eq!(interface.stage, "typed-interface");
        assert_eq!(export.symbol, "artifact/effect-compact-public::greet");
        assert_eq!(export.declaration_kind, Some("effect-function".to_owned()));
        assert_eq!(
            export.scheme.type_ref,
            InterfaceType::Function {
                parameter: Box::new(InterfaceType::ExternalNamed {
                    name: "String".to_owned(),
                    canonical: "std/prelude::String".to_owned(),
                    provider_module: "std/prelude".to_owned(),
                    provider_export: "String".to_owned(),
                    arguments: Vec::new()
                }),
                result: Box::new(InterfaceType::Named {
                    name: "Effect".to_owned(),
                    arguments: vec![
                        InterfaceType::Record {
                            closed: true,
                            fields: vec![seseragi_syntax::InterfaceRecordField {
                                name: "console".to_owned(),
                                optional: false,
                                type_ref: InterfaceType::ExternalNamed {
                                    name: "Console".to_owned(),
                                    canonical: "std/prelude::Console".to_owned(),
                                    provider_module: "std/console".to_owned(),
                                    provider_export: "Console".to_owned(),
                                    arguments: Vec::new()
                                },
                            }],
                        },
                        InterfaceType::ExternalNamed {
                            name: "ConsoleError".to_owned(),
                            canonical: "std/prelude::ConsoleError".to_owned(),
                            provider_module: "std/console".to_owned(),
                            provider_export: "ConsoleError".to_owned(),
                            arguments: Vec::new()
                        },
                        InterfaceType::Named {
                            name: "Unit".to_owned(),
                            arguments: Vec::new(),
                        },
                    ],
                }),
            }
        );
    }

    #[test]
    fn typed_interface_omits_exports_when_semantic_diagnostics_exist() {
        let interface = type_module_public_interface(
            "artifact/effect-compact-not-effect/main.ssrg",
            "pub effect fn greet name: String = name\n",
        );

        assert!(interface.exports.is_empty());
        assert!(interface.operators.is_empty());
        assert!(interface.instances.is_empty());
    }

    #[test]
    fn compact_do_block_infers_println_statement_contract() {
        let typed = type_module(
            "artifact/effect-compact-do/main.ssrg",
            "effect fn greet =\n  do { println \"hello\" }\n",
        );

        let TypedDecl::EffectFn { effect, body, .. } = &typed.declarations[0] else {
            panic!("expected effect function declaration");
        };
        assert_eq!(
            effect.environment,
            TypedType::Record {
                closed: true,
                fields: vec![TypedRecordField {
                    name: "console".to_owned(),
                    optional: false,
                    type_ref: TypedType::ExternalNamed {
                        name: "Console".to_owned(),
                        canonical: "std/prelude::Console".to_owned(),
                        arguments: Vec::new()
                    },
                }],
            }
        );
        assert_eq!(
            effect.failure,
            TypedType::ExternalNamed {
                name: "ConsoleError".to_owned(),
                canonical: "std/prelude::ConsoleError".to_owned(),
                arguments: Vec::new()
            }
        );
        let TypedExpr::DoBlock {
            statements, result, ..
        } = body
        else {
            panic!("expected do block body");
        };
        assert!(statements.is_empty());
        assert!(matches!(
            result.as_ref(),
            TypedExpr::EffectCall { operation, .. } if operation == "std/prelude::println"
        ));
    }

    #[test]
    fn compact_do_block_keeps_multiple_println_statements() {
        let typed = type_module(
            "artifact/effect-compact-do-multiple/main.ssrg",
            "effect fn greet =\n  do {\n    println \"one\"\n    println \"two\"\n  }\n",
        );

        let TypedDecl::EffectFn { effect, body, .. } = &typed.declarations[0] else {
            panic!("expected effect function declaration");
        };
        assert_eq!(
            effect.environment,
            TypedType::Record {
                closed: true,
                fields: vec![TypedRecordField {
                    name: "console".to_owned(),
                    optional: false,
                    type_ref: TypedType::ExternalNamed {
                        name: "Console".to_owned(),
                        canonical: "std/prelude::Console".to_owned(),
                        arguments: Vec::new()
                    },
                }],
            }
        );
        assert_eq!(
            effect.failure,
            TypedType::ExternalNamed {
                name: "ConsoleError".to_owned(),
                canonical: "std/prelude::ConsoleError".to_owned(),
                arguments: Vec::new()
            }
        );
        let TypedExpr::DoBlock {
            statements, result, ..
        } = body
        else {
            panic!("expected do block body");
        };
        assert_eq!(statements.len(), 1);
        assert!(matches!(
            result.as_ref(),
            TypedExpr::EffectCall { operation, .. } if operation == "std/prelude::println"
        ));
    }

    #[test]
    fn types_effect_arguments_from_resolved_parameters() {
        let typed = type_module(
            "artifact/effect-parameter/main.ssrg",
            "effect fn greet name: String = println name\n",
        );

        let TypedDecl::EffectFn { body, .. } = &typed.declarations[0] else {
            panic!("expected effect function declaration");
        };
        assert!(matches!(
            body,
            TypedExpr::EffectCall {
                operation,
                arguments,
                ..
            } if operation == "std/prelude::println"
                && matches!(arguments.as_slice(), [TypedExpr::Variable { name, type_ref, .. }]
                    if name == "name" && type_ref == &TypedType::Named {
                        name: "String".to_owned(),
                        arguments: Vec::new(),
                    })
        ));
    }

    #[test]
    fn resolves_do_bindings_in_later_effect_arguments() {
        let typed = type_module(
            "artifact/effect-resolved-bind/main.ssrg",
            "effect fn copy =\n  do {\n    line <- readLine ()\n    succeed line\n  }\n",
        );

        let TypedDecl::EffectFn { body, .. } = &typed.declarations[0] else {
            panic!("expected effect function declaration");
        };
        let TypedExpr::DoBlock {
            statements, result, ..
        } = body
        else {
            panic!("expected do block");
        };
        assert!(matches!(
            statements.as_slice(),
            [TypedDoStatement::Bind {
                pattern: TypedPattern::Binding {
                    name,
                    type_ref: TypedType::Named { name: type_name, arguments },
                    ..
                },
                ..
            }] if name == "line" && type_name == "Maybe"
                && matches!(arguments.as_slice(), [TypedType::Named { name, arguments }]
                    if name == "String" && arguments.is_empty())
        ));
        assert!(matches!(
            result.as_ref(),
            TypedExpr::EffectCall {
                operation,
                arguments,
                ..
            } if operation == "std/effect::succeed"
                && matches!(arguments.as_slice(), [TypedExpr::Variable { name, type_ref, .. }]
                    if name == "line" && matches!(type_ref,
                        TypedType::Named { name, arguments }
                            if name == "Maybe" && arguments.len() == 1))
        ));
    }

    #[test]
    fn types_grouped_effect_expression_from_surface_ast() {
        let typed = type_module(
            "artifact/effect-grouped/main.ssrg",
            "effect fn greet = (println \"hello\")\n",
        );

        let TypedDecl::EffectFn { effect, body, .. } = &typed.declarations[0] else {
            panic!("expected effect function declaration");
        };
        assert!(matches!(
            body,
            TypedExpr::EffectCall { operation, .. }
                if operation == "std/prelude::println"
        ));
        assert!(matches!(
            &effect.environment,
            TypedType::Record { fields, .. }
                if matches!(fields.as_slice(), [TypedRecordField { name, .. }]
                    if name == "console")
        ));
    }

    #[test]
    fn types_pure_let_and_resolves_it_in_final_effect() {
        let typed = type_module(
            "artifact/effect-do-pure-let/main.ssrg",
            "effect fn greet =\n  do {\n    let message = \"hello\"\n    println message\n  }\n",
        );

        let TypedDecl::EffectFn { body, .. } = &typed.declarations[0] else {
            panic!("expected effect function declaration");
        };
        let TypedExpr::DoBlock {
            statements, result, ..
        } = body
        else {
            panic!("expected do block");
        };
        assert!(matches!(
            statements.as_slice(),
            [TypedDoStatement::PureLet {
                pattern: TypedPattern::Binding {
                    name,
                    type_ref: TypedType::Named { name: type_name, arguments },
                    ..
                },
                value: TypedExpr::String { value, .. },
                ..
            }] if name == "message" && type_name == "String" && arguments.is_empty()
                && value == "hello"
        ));
        assert!(matches!(
            result.as_ref(),
            TypedExpr::EffectCall { arguments, .. }
                if matches!(arguments.as_slice(), [TypedExpr::Variable { name, type_ref, .. }]
                    if name == "message" && matches!(type_ref,
                        TypedType::Named { name, arguments }
                            if name == "String" && arguments.is_empty()))
        ));
    }

    #[test]
    fn types_do_bind_statement_separately_from_effect_statement() {
        let typed = type_module(
            "artifact/effect-do-bind/main.ssrg",
            "effect fn record =\n  do {\n    ignored <- print \"hello\"\n    println \"done\"\n  }\n",
        );

        let TypedDecl::EffectFn { body, .. } = &typed.declarations[0] else {
            panic!("expected effect function declaration");
        };
        let TypedExpr::DoBlock {
            statements, result, ..
        } = body
        else {
            panic!("expected do block body");
        };
        assert_eq!(statements.len(), 1);
        assert!(matches!(
            &statements[0],
            crate::TypedDoStatement::Bind {
                pattern: TypedPattern::Binding {
                    name,
                    type_ref: TypedType::Named { name: type_name, arguments },
                    ..
                },
                value: TypedExpr::EffectCall { operation, .. },
                ..
            } if name == "ignored" && type_name == "Unit" && arguments.is_empty() && operation == "std/prelude::print"
        ));
        assert!(matches!(
            result.as_ref(),
            TypedExpr::EffectCall { operation, .. } if operation == "std/prelude::println"
        ));
    }

    #[test]
    fn types_succeed_as_final_do_result() {
        let typed = type_module(
            "artifact/effect-do/main.ssrg",
            "pub effect fn main -> Unit =\n  do { succeed () }\n",
        );

        let TypedDecl::EffectFn { effect, body, .. } = &typed.declarations[0] else {
            panic!("expected effect function");
        };
        assert_eq!(
            effect.environment,
            TypedType::Record {
                closed: true,
                fields: Vec::new()
            }
        );
        assert_eq!(
            effect.failure,
            TypedType::Named {
                name: "Never".to_owned(),
                arguments: Vec::new()
            }
        );
        let TypedExpr::DoBlock {
            statements, result, ..
        } = body
        else {
            panic!("expected do block");
        };
        assert!(statements.is_empty());
        assert!(matches!(
            result.as_ref(),
            TypedExpr::EffectCall { operation, .. } if operation == "std/effect::succeed"
        ));
    }

    #[test]
    fn infers_succeed_success_from_its_argument() {
        let typed = type_module(
            "artifact/effect-succeed-value/main.ssrg",
            "pub effect fn ready = succeed \"ready\"\n",
        );

        let TypedDecl::EffectFn { effect, body, .. } = &typed.declarations[0] else {
            panic!("expected effect function");
        };
        let string_type = TypedType::Named {
            name: "String".to_owned(),
            arguments: Vec::new(),
        };
        assert_eq!(effect.success, string_type);
        assert!(matches!(
            body,
            TypedExpr::EffectCall {
                operation,
                effect: call_effect,
                arguments,
                ..
            } if operation == "std/effect::succeed"
                && call_effect.success == string_type
                && matches!(arguments.as_slice(), [TypedExpr::String { value, .. }]
                    if value == "ready")
        ));
    }

    #[test]
    fn infers_fail_failure_from_an_adt_value() {
        let typed = type_module(
            "artifact/effect-fail-adt/main.ssrg",
            "pub type AppError = | Invalid\npub effect fn reject = fail Invalid\n",
        );

        let TypedDecl::EffectFn { effect, body, .. } = &typed.declarations[1] else {
            panic!("expected effect function");
        };
        let app_error = TypedType::Named {
            name: "AppError".to_owned(),
            arguments: Vec::new(),
        };
        let never = TypedType::Named {
            name: "Never".to_owned(),
            arguments: Vec::new(),
        };
        assert_eq!(effect.failure, app_error);
        assert_eq!(effect.success, never);
        assert!(matches!(
            body,
            TypedExpr::EffectCall {
                operation,
                effect: call_effect,
                arguments,
                ..
            } if operation == "std/effect::fail"
                && call_effect.failure == app_error
                && call_effect.success == never
                && matches!(arguments.as_slice(), [TypedExpr::Variable { name, .. }]
                    if name == "artifact/effect-fail-adt::Invalid")
        ));
    }

    #[test]
    fn maps_an_adt_failure_with_a_constructor_function() {
        let typed = type_module(
            "artifact/effect-map-error-adt/main.ssrg",
            "pub type HandInputError = | UnknownHand String\npub type AppError = | InvalidHand HandInputError\npub effect fn rejectUnknownHand input: String = mapError InvalidHand (fail (UnknownHand input))\n",
        );

        let TypedDecl::EffectFn { effect, body, .. } = &typed.declarations[2] else {
            panic!("expected effect function");
        };
        assert_eq!(
            effect.failure,
            TypedType::Named {
                name: "AppError".to_owned(),
                arguments: Vec::new(),
            }
        );
        assert_eq!(
            effect.success,
            TypedType::Named {
                name: "Never".to_owned(),
                arguments: Vec::new(),
            }
        );
        assert!(matches!(
            body,
            TypedExpr::EffectCall {
                operation,
                effect: mapped,
                arguments,
                ..
            } if operation == "std/effect::mapError"
                && matches!(&mapped.failure, TypedType::Named { name, .. }
                    if name == "AppError")
                && matches!(arguments.as_slice(), [
                    TypedExpr::Variable { name: mapper, .. },
                    TypedExpr::EffectCall { operation: source, effect: source_effect, .. }
                ] if mapper == "artifact/effect-map-error-adt::InvalidHand"
                    && source == "std/effect::fail"
                    && matches!(&source_effect.failure, TypedType::Named { name, .. }
                        if name == "HandInputError"))
        ));
    }

    #[test]
    fn preserves_function_type_constructor_arity_in_the_typed_interface() {
        let interface = type_module_public_interface(
            "artifact/imported-hkt/main.ssrg",
            "pub trait Functor<F<_>> { fn map<A, B> f: (A -> B) -> value: F<A> -> F<B> }\n\
             pub fn transform<F<_>, A, B> f: (A -> B) -> value: F<A> -> F<B>\n\
             where Functor<F> = map f value\n",
        );
        let transform = interface
            .exports
            .iter()
            .find(|export| export.name == "transform")
            .expect("expected transform export");

        assert_eq!(
            transform.scheme.type_parameters,
            vec![
                seseragi_syntax::TypeParameter::constructor("F", 1),
                seseragi_syntax::TypeParameter::value("A"),
                seseragi_syntax::TypeParameter::value("B"),
            ]
        );
    }

    #[test]
    fn type_module_interface_ignores_type_operator_and_constructor_exports() {
        let interface = seseragi_syntax::parse_module_interface(
            "artifact/rich/main.ssrg",
            include_str!("../../../examples/spec/artifacts/interface-schema-1/rich/main.ssrg"),
        );
        let typed = type_module_interface(interface);

        assert!(typed.declarations.is_empty());
    }

    #[test]
    fn types_unknown_function_identifier_as_hole_variable() {
        let typed = type_module(
            "artifact/unknown-fn-body/main.ssrg",
            "pub fn useMissing value: Int -> Int = missing\n",
        );

        let TypedDecl::Fn { body, .. } = &typed.declarations[0] else {
            panic!("expected function declaration");
        };
        assert_eq!(
            body,
            &TypedExpr::Variable {
                callable_signature: None,
                name: "missing".to_owned(),
                evidence: Vec::new(),
                type_ref: TypedType::Hole,
                origin: ByteSpan { start: 38, end: 45 },
            }
        );
    }

    #[test]
    fn types_pure_function_reference_to_top_level_binding() {
        let typed = type_module(
            "artifact/top-level-binding/main.ssrg",
            "pub let answer: Int = 42\npub fn answerValue unit: Unit -> Int = answer\n",
        );

        let TypedDecl::Fn { body, .. } = &typed.declarations[1] else {
            panic!("expected function declaration");
        };
        assert!(matches!(
            body,
            TypedExpr::Variable {
                name,
                type_ref: TypedType::Named { name: type_name, arguments },
                ..
            } if name == "answer" && type_name == "Int" && arguments.is_empty()
        ));
    }

    #[test]
    fn types_saturated_multi_parameter_top_level_pure_call() {
        let typed = type_module(
            "artifact/pure-calls/main.ssrg",
            "pub fn add x: Int -> y: Int -> Int = x + y\npub fn total unit: Unit -> Int = add 1 2\n",
        );

        let TypedDecl::Fn { body, .. } = &typed.declarations[1] else {
            panic!("expected function declaration");
        };
        let TypedExpr::Call {
            callee,
            arguments,
            type_ref,
            ..
        } = body
        else {
            panic!("expected saturated direct call");
        };

        assert_eq!(callee, "artifact/pure-calls::add");
        assert_eq!(type_ref, &int_type());
        assert!(matches!(
            arguments.as_slice(),
            [
                TypedExpr::Integer { value: first, .. },
                TypedExpr::Integer { value: second, .. }
            ] if first == "1" && second == "2"
        ));
    }

    #[test]
    fn records_selected_add_evidence_on_binary_expression() {
        let typed = type_module(
            "artifact/add-evidence/main.ssrg",
            "pub fn add left: Int -> right: Int -> Int = left + right\n",
        );

        let TypedDecl::Fn { body, .. } = &typed.declarations[0] else {
            panic!("expected function declaration");
        };
        assert!(matches!(
            body,
            TypedExpr::Binary { operator, evidence, .. }
                if operator == "+"
                    && matches!(evidence.as_slice(), [crate::TypedCallEvidence {
                        constraint: TypedConstraint { name, arguments },
                        trait_identity: Some(trait_identity),
                        evidence: crate::TypedInstanceEvidence::Standard { identity, .. },
                    }] if trait_identity == "std/prelude::Add" && name == "Add"
                        && arguments == &vec![int_type(), int_type(), int_type()]
                        && identity == "std/int::Add")
        ));
    }

    #[test]
    fn records_selected_string_add_evidence_on_binary_expression() {
        let typed = type_module(
            "artifact/string-add-evidence/main.ssrg",
            "pub fn greet name: String -> String = \"Hello, \" + name\n",
        );

        let TypedDecl::Fn { body, .. } = &typed.declarations[0] else {
            panic!("expected function declaration");
        };
        let string = string_type();
        assert!(matches!(
            body,
            TypedExpr::Binary { operator, evidence, type_ref, .. }
                if operator == "+"
                    && type_ref == &string
                    && matches!(evidence.as_slice(), [crate::TypedCallEvidence {
                        constraint: TypedConstraint { name, arguments },
                        trait_identity: Some(trait_identity),
                        evidence: crate::TypedInstanceEvidence::Standard { identity, .. },
                    }] if trait_identity == "std/prelude::Add" && name == "Add"
                        && arguments == &vec![string.clone(), string.clone(), string.clone()]
                        && identity == "std/string::Add")
        ));
    }

    #[test]
    fn selects_a_local_user_add_dictionary_for_binary_expression() {
        let typed = type_module(
            "artifact/user-add-evidence/main.ssrg",
            "pub type Score = | Score Int\n\
             instance Add<Score, Score, Score> {\n\
               fn add left: Score -> right: Score -> Score = left\n\
             }\n\
             pub fn combine left: Score -> right: Score -> Score = left + right\n",
        );

        let TypedDecl::Fn { body, .. } = &typed.declarations[1] else {
            panic!("expected function declaration");
        };
        assert!(matches!(
            body,
            TypedExpr::Binary { operator, evidence, type_ref, .. }
                if operator == "+"
                    && matches!(type_ref, TypedType::Named { name, arguments } if name == "Score" && arguments.is_empty())
                    && matches!(evidence.as_slice(), [crate::TypedCallEvidence {
                        constraint: TypedConstraint { name, arguments },
                        trait_identity: Some(trait_identity),
                        evidence: crate::TypedInstanceEvidence::Local { identity, .. },
                    }] if trait_identity == "std/prelude::Add" && name == "Add"
                        && arguments.len() == 3
                        && identity.starts_with("std/prelude::Add<"))
        ));
    }

    #[test]
    fn records_selected_string_eq_evidence_on_binary_expression() {
        let typed = type_module(
            "artifact/string-eq-evidence/main.ssrg",
            "pub fn isReady value: String -> Bool = value == \"ready\"\n",
        );

        let TypedDecl::Fn { body, .. } = &typed.declarations[0] else {
            panic!("expected function declaration");
        };
        assert!(matches!(
            body,
            TypedExpr::Binary { operator, evidence, type_ref, .. }
                if operator == "=="
                    && matches!(type_ref, TypedType::Named { name, arguments } if name == "Bool" && arguments.is_empty())
                    && matches!(evidence.as_slice(), [crate::TypedCallEvidence {
                        constraint: TypedConstraint { name, arguments },
                        trait_identity: Some(trait_identity),
                        evidence: crate::TypedInstanceEvidence::Standard { identity, .. },
                    }] if trait_identity == "std/prelude::Eq" && name == "Eq"
                        && arguments == &vec![string_type()]
                        && identity == "std/string::Eq")
        ));
    }

    #[test]
    fn types_parameter_forwarded_to_top_level_pure_call() {
        let typed = type_module(
            "artifact/pure-call-parameter/main.ssrg",
            "pub fn identity value: Int -> Int = value\npub fn use value: Int -> Int = identity value\n",
        );

        let TypedDecl::Fn { body, .. } = &typed.declarations[1] else {
            panic!("expected function declaration");
        };
        let TypedExpr::Call {
            callee,
            arguments,
            type_ref,
            ..
        } = body
        else {
            panic!("expected saturated direct call");
        };

        assert_eq!(callee, "artifact/pure-call-parameter::identity");
        assert_eq!(type_ref, &int_type());
        assert!(matches!(
            arguments.as_slice(),
            [TypedExpr::Variable { name, type_ref, .. }]
                if name == "value" && type_ref == &int_type()
        ));
    }

    #[test]
    fn instantiates_a_local_generic_function_independently_per_call() {
        let typed = type_module(
            "artifact/generic-pure-calls/main.ssrg",
            "pub fn identity<A> value: A -> A = value\npub fn keepInt value: Int -> Int = identity value\npub fn keepString value: String -> String = identity value\n",
        );

        let [TypedDecl::Fn { .. }, TypedDecl::Fn { body: int_body, .. }, TypedDecl::Fn {
            body: string_body, ..
        }] = typed.declarations.as_slice()
        else {
            panic!("expected generic identity and two typed callers");
        };
        assert!(matches!(
            int_body,
            TypedExpr::Call { type_ref, .. } if type_ref == &int_type()
        ));
        assert!(matches!(
            string_body,
            TypedExpr::Call {
                type_ref: TypedType::Named { name, arguments },
                ..
            } if name == "String" && arguments.is_empty()
        ));
    }

    #[test]
    fn types_partial_top_level_application_as_remaining_function() {
        let typed = type_module(
            "artifact/partial-call/main.ssrg",
            "pub fn add left: Int -> right: Int -> Int = left + right\npub fn addTo value: Int -> (Int -> Int) = add value\n",
        );

        let TypedDecl::Fn { body, .. } = &typed.declarations[1] else {
            panic!("expected function declaration");
        };
        let TypedExpr::Call {
            callee,
            arguments,
            type_ref,
            ..
        } = body
        else {
            panic!("expected partial direct call");
        };

        assert_eq!(callee, "artifact/partial-call::add");
        assert_eq!(arguments.len(), 1);
        assert_eq!(
            type_ref,
            &TypedType::Function {
                parameter: Box::new(int_type()),
                result: Box::new(int_type()),
            }
        );
    }

    #[test]
    fn types_nested_surface_expression_as_a_call_argument() {
        let typed = type_module(
            "artifact/pure-expression-argument/main.ssrg",
            "pub fn identity value: Int -> Int = value\npub fn use unit: Unit -> Int = identity (if True then 1 else 2)\n",
        );

        let TypedDecl::Fn { body, .. } = &typed.declarations[1] else {
            panic!("expected function declaration");
        };
        let TypedExpr::Call {
            arguments,
            type_ref,
            ..
        } = body
        else {
            panic!("expected direct call");
        };
        assert_eq!(type_ref, &int_type());
        assert!(matches!(
            arguments.as_slice(),
            [TypedExpr::If {
                type_ref: TypedType::Named { name, arguments },
                ..
            }] if name == "Int" && arguments.is_empty()
        ));
    }

    #[test]
    fn types_float_literals_and_preserves_negative_zero() {
        let typed = type_module(
            "artifact/float-literal/main.ssrg",
            "pub let values: Array<Float> = [1.0, 6.022e23, -0.0]\n",
        );
        let TypedDecl::Let {
            value: TypedExpr::Array { elements, .. },
            ..
        } = &typed.declarations[0]
        else {
            panic!("expected typed Float array");
        };

        assert!(matches!(
            elements.as_slice(),
            [
                TypedExpr::Float { value: first, .. },
                TypedExpr::Float { value: exponent, .. },
                TypedExpr::Unary {
                    operator,
                    operand,
                    type_ref: TypedType::Named { name, arguments },
                    ..
                }
            ] if first == "1.0"
                && exponent == "6.022e23"
                && operator == "-"
                && matches!(operand.as_ref(), TypedExpr::Float { value, .. } if value == "0.0")
                && name == "Float"
                && arguments.is_empty()
        ));
    }

    #[test]
    fn types_unannotated_and_direct_unary_expressions_without_recovery_holes() {
        let typed = type_module(
            "artifact/unary-expressions/main.ssrg",
            "let negative = -2\nlet negativeZero = -0.0\nlet inverted = !True\n",
        );

        let [TypedDecl::Let {
            scheme: negative_scheme,
            value: negative,
            ..
        }, TypedDecl::Let {
            scheme: negative_zero_scheme,
            value: negative_zero,
            ..
        }, TypedDecl::Let {
            scheme: inverted_scheme,
            value: inverted,
            ..
        }] = typed.declarations.as_slice()
        else {
            panic!("expected three typed unary bindings");
        };

        assert_eq!(negative_scheme.type_ref, int_type());
        assert!(matches!(
            negative,
            TypedExpr::Unary {
                operator,
                operand,
                type_ref,
                ..
            } if operator == "-"
                && type_ref == &int_type()
                && matches!(operand.as_ref(), TypedExpr::Integer { value, .. } if value == "2")
        ));
        assert_eq!(
            negative_zero_scheme.type_ref,
            TypedType::Named {
                name: "Float".to_owned(),
                arguments: Vec::new(),
            }
        );
        assert!(matches!(
            negative_zero,
            TypedExpr::Unary {
                operator,
                operand,
                type_ref: TypedType::Named { name, arguments },
                ..
            } if operator == "-"
                && name == "Float"
                && arguments.is_empty()
                && matches!(operand.as_ref(), TypedExpr::Float { value, .. } if value == "0.0")
        ));
        assert_eq!(
            inverted_scheme.type_ref,
            TypedType::Named {
                name: "Bool".to_owned(),
                arguments: Vec::new(),
            }
        );
        assert!(matches!(
            inverted,
            TypedExpr::Unary {
                operator,
                operand,
                type_ref: TypedType::Named { name, arguments },
                ..
            } if operator == "!"
                && name == "Bool"
                && arguments.is_empty()
                && matches!(operand.as_ref(), TypedExpr::Boolean { value: true, .. })
        ));
    }

    #[test]
    fn exports_an_annotated_binding_from_an_inferred_top_level_call() {
        let interface = type_module_public_interface(
            "artifact/top-level-call-inference/main.ssrg",
            "fn wrap<A> value: A -> Maybe<A> = Just value\n\
             let inferred = wrap 42\n\
             pub let wrapped: Maybe<Int> = inferred\n",
        );
        let wrapped = interface
            .exports
            .iter()
            .find(|export| export.name == "wrapped")
            .expect("wrapped export");

        assert_eq!(
            wrapped.scheme.type_ref,
            InterfaceType::Named {
                name: "Maybe".to_owned(),
                arguments: vec![InterfaceType::Named {
                    name: "Int".to_owned(),
                    arguments: Vec::new(),
                }],
            }
        );
    }

    #[test]
    fn promotes_every_same_specifier_foreign_block_to_pure_load() {
        assert_eq!(
            foreign_specifier_identity("./nested/../host.mjs"),
            foreign_specifier_identity("./host.mjs")
        );
        let source = concat!(
            "foreign \"typescript\" from \"./host.mjs\" {\n  task fn later -> Int\n}\n",
            "foreign \"typescript\" from \"./nested/../host.mjs\" {\n  pure value version: String\n}\n",
        );
        let typed = type_module("artifact/foreign-load-mode/main.ssrg", source);

        assert_eq!(typed.foreign_modules.len(), 2);
        assert!(
            typed.foreign_modules.iter().all(|module| module.pure_load),
            "{:?}",
            typed.foreign_modules
        );
    }

    fn int_type() -> TypedType {
        TypedType::Named {
            name: "Int".to_owned(),
            arguments: Vec::new(),
        }
    }

    fn string_type() -> TypedType {
        TypedType::Named {
            name: "String".to_owned(),
            arguments: Vec::new(),
        }
    }
}
