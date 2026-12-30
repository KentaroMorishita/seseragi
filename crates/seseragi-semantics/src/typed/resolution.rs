use crate::{
    ExternalTypeBinding, ResolvedModule, ResolvedSymbol, SymbolId, SymbolKind, SymbolNamespace,
    TypedModuleDependency, TypedModuleImport, TypedParameter, TypedType,
};
use seseragi_syntax::{
    ByteSpan, SurfaceBlockItem, SurfaceComprehensionClause, SurfaceDecl, SurfaceDoItem,
    SurfaceExpr, SurfaceImplMember, SurfaceRequirement, SurfaceTemplatePart, TypeRef,
};
use std::collections::{BTreeMap, BTreeSet};

use super::functions::TopLevelPureFunction;
use super::semantic_types::{SemanticTypeCatalog, SemanticTypeKey, SemanticValueType};
use super::surface_expr::{analyze_resolved_expression, PureExpressionContext};
use super::type_ref::inferred_type_from_expr;
use super::type_ref::typed_type_contains_hole;

mod console;
mod effect_functions;
mod imported_effects;
mod imported_types;
mod imports;
mod inherent_methods;
mod module_dependencies;
mod scheme_names;
mod source_facts;
mod stdin;
mod type_bindings;

pub(crate) struct TypedResolution<'a> {
    resolved: &'a ResolvedModule,
    top_level_values: BTreeMap<SymbolId, TypedType>,
    callables: BTreeMap<SymbolId, TopLevelPureFunction>,
    /// The type parameters of the whole value of each top-level destructuring
    /// `let` whose names keep generalized parameters, by the start and end of
    /// the declaration.
    destructured_let_parameters: BTreeMap<(usize, usize), Vec<seseragi_syntax::TypeParameter>>,
    inherent_methods: inherent_methods::InherentMethodCatalog,
    imported_effects: BTreeMap<SymbolId, imported_effects::ImportedEffectFunction>,
    semantic_values: BTreeMap<SymbolId, SemanticTypeKey>,
    semantic_types: SemanticTypeCatalog,
    primitive_named_parameters: BTreeMap<String, SymbolId>,
    binding_facts: std::cell::RefCell<Option<source_facts::BindingFacts>>,
    prelude_never: TypedType,
    /// The method that each `value.method<A>` names, by the start and end of
    /// that expression, when the number of type arguments is right. Only typing
    /// the receiver finds it.
    /// By the derived trait; see `derived_parameter_needs`.
    derived_parameter_needs:
        std::cell::RefCell<BTreeMap<String, std::rc::Rc<super::instances::DerivedParameterNeeds>>>,
    instantiated_methods: std::cell::RefCell<BTreeMap<(usize, usize), String>>,
}

impl<'a> TypedResolution<'a> {
    pub(crate) fn implicit_unit_type(&self) -> TypedType {
        implicit_unit_value_type(self.resolved).type_ref
    }

    pub(super) fn implicit_unit_value(&self) -> SemanticValueType {
        implicit_unit_value_type(self.resolved)
    }

    /// The types with a wrong number or kind of type arguments, which
    /// `SES-T0601` or `SES-T0604` already reports.
    pub(crate) fn arity_mismatches(&self) -> &crate::diagnostics::TypeArityMismatches {
        self.semantic_types.arity_mismatches()
    }

    /// The Prelude `Never` in this module's encoding.
    pub(crate) fn prelude_never(&self) -> TypedType {
        self.prelude_never.clone()
    }

    pub(crate) fn new(resolved: &'a ResolvedModule) -> Self {
        let arity_mismatches = crate::diagnostics::TypeArityMismatches::collect(resolved);
        let semantic_types = SemanticTypeCatalog::new(resolved, arity_mismatches);
        let imported_values = imports::collect_imported_values(resolved);
        let mut semantic_values = collect_semantic_value_types(resolved, &semantic_types);
        semantic_values.extend(
            imported_values
                .iter()
                .map(|(symbol, value)| (*symbol, value.key.clone())),
        );
        let primitive_named_parameters =
            super::semantic_types::primitive_named_parameters(resolved);
        let mut resolution = Self {
            resolved,
            top_level_values: imported_values
                .into_iter()
                .map(|(symbol, value)| (symbol, value.type_ref))
                .collect(),
            callables: collect_callables(resolved, &semantic_types, &primitive_named_parameters),
            destructured_let_parameters: BTreeMap::new(),
            inherent_methods: inherent_methods::InherentMethodCatalog::new(
                resolved,
                &semantic_types,
            ),
            imported_effects: imported_effects::collect_imported_effects(resolved),
            semantic_values,
            semantic_types,
            primitive_named_parameters,
            binding_facts: std::cell::RefCell::new(None),
            prelude_never: prelude_never_type(resolved),
            derived_parameter_needs: std::cell::RefCell::default(),
            instantiated_methods: std::cell::RefCell::default(),
        };
        resolution.infer_compact_effect_callables();
        resolution.infer_top_level_pattern_bindings();
        resolution
    }

    /// Infers the Effect functions without a written type. One that calls
    /// another needs its type first, so a called function comes before its
    /// callers. The rounds after the first one are for the functions that no
    /// such order puts right.
    fn infer_compact_effect_callables(&mut self) {
        let order = effect_functions::inferred_effect_order(self.resolved);
        loop {
            let mut changed = false;
            for declaration in &order {
                if let Some((symbol, callable)) = self.compact_effect_callable(declaration) {
                    self.callables.insert(symbol, callable);
                    changed = true;
                }
            }
            if !changed {
                return;
            }
        }
    }

    fn compact_effect_callable(
        &self,
        declaration: &SurfaceDecl,
    ) -> Option<(SymbolId, TopLevelPureFunction)> {
        let SurfaceDecl::EffectFn {
            name_span,
            type_parameters,
            parameters,
            return_type: None,
            requirements,
            failure,
            inferred_contract: true,
            constraints,
            body: Some(body),
            ..
        } = declaration
        else {
            return None;
        };
        if !requirements.is_empty() || failure.is_some() || !constraints.is_empty() {
            return None;
        }
        let symbol = self
            .resolved
            .symbols_at(*name_span)
            .find(|symbol| symbol.kind == SymbolKind::EffectFunction)?;
        if self.callables.contains_key(&symbol.id) {
            return None;
        }

        let typed_parameters = super::functions::typed_parameters_from_surface(parameters, self);
        let analysis = super::effect_body::analyze_effect_body(
            body,
            &typed_parameters,
            self,
            Vec::new(),
            None,
        );
        if !analysis.conditional_issues.is_empty()
            || !analysis.call_issues.is_empty()
            || !analysis.monad_do_issues.is_empty()
            || !analysis.array_issues.is_empty()
            || !analysis.record_issues.is_empty()
            || !analysis.range_issues.is_empty()
            || !analysis.pattern_issues.is_empty()
        {
            return None;
        }
        let effect = crate::typed::effect::infer_compact_effect(&analysis.value);
        let result = crate::typed::type_ref::effect_value_type(&effect);
        if typed_type_contains_hole(&result) {
            return None;
        }
        let (parameters, semantic_parameters) =
            callable_parameter_types(parameters, self.resolved, &self.semantic_types);

        Some((
            symbol.id,
            TopLevelPureFunction {
                symbol: symbol.canonical.clone()?,
                trait_identity: None,
                trait_method: None,
                type_parameters: type_parameters.clone(),
                constraints: Vec::new(),
                constraint_identities: Vec::new(),
                parameters,
                semantic_parameters,
                result,
                semantic_result: analysis.semantic_type,
            },
        ))
    }

    fn infer_top_level_pattern_bindings(&mut self) {
        for _ in 0..self.resolved.declarations.len().max(1) {
            let mut changed = false;
            for declaration in &self.resolved.declarations {
                let SurfaceDecl::Let {
                    pattern,
                    type_ref,
                    body,
                    span,
                    ..
                } = declaration
                else {
                    continue;
                };
                let mut destructured = None;
                let input = if let Some(type_ref) = type_ref {
                    self.semantic_value_from_type_ref(type_ref)
                } else {
                    let Some(body) = body else {
                        continue;
                    };
                    let context = PureExpressionContext::new(&[], self);
                    let inferred = context.infer_let(body);
                    let analysis =
                        analyze_resolved_expression(body, &context.with_let_expectation(body));
                    let clean = analysis.pure_call_issue.is_none()
                        && analysis.array_issue.is_none()
                        && analysis.conditional_issue.is_none()
                        && analysis.record_issue.is_none()
                        && analysis.match_issues.is_empty();
                    if clean && !matches!(pattern, seseragi_syntax::SurfacePattern::Name { .. }) {
                        destructured = inferred.clone();
                    }
                    let inferred_callable = inferred.as_ref().and_then(|inferred| {
                        let seseragi_syntax::SurfacePattern::Name { name_span, .. } = pattern
                        else {
                            return None;
                        };
                        if !clean {
                            return None;
                        }
                        let symbol = self
                            .declaration_symbol(*name_span, SymbolKind::Let)
                            .or_else(|| {
                                self.declaration_symbol(*name_span, SymbolKind::PatternBinding)
                            })?
                            .id;
                        let declaration = self.symbol(symbol)?;
                        Some((
                            symbol,
                            inferred.callable(
                                declaration
                                    .canonical
                                    .clone()
                                    .unwrap_or_else(|| declaration.spelling.clone()),
                                &context,
                            ),
                        ))
                    });
                    if let Some((symbol, callable)) = inferred_callable {
                        if self.callables.get(&symbol) != Some(&callable) {
                            self.callables.insert(symbol, callable);
                            changed = true;
                        }
                    }
                    let type_ref = inferred_type_from_expr(&analysis.value);
                    if typed_type_contains_hole(&type_ref) {
                        continue;
                    }
                    if let crate::TypedExpr::Call { callee, .. } = &analysis.value {
                        let unresolved_parameters = self
                            .callables
                            .values()
                            .find(|callable| callable.symbol == *callee)
                            .map(|callable| callable.type_parameters.as_slice())
                            .unwrap_or_default();
                        if contains_type_parameter(&type_ref, unresolved_parameters) {
                            continue;
                        }
                    }
                    SemanticValueType {
                        type_ref,
                        key: analysis.semantic_type,
                    }
                };
                let context = PureExpressionContext::new(&[], self);
                let pattern = super::surface_expr::pattern::type_pattern(pattern, &input, &context);
                if pattern.locals.is_empty() {
                    continue;
                }
                // `let (p, _) = (Nothing, 1)` gives `p` the scheme of its own
                // part of the value, as `let p = Nothing` would.
                let components = destructured
                    .as_ref()
                    .map(|inferred| {
                        pattern
                            .locals
                            .iter()
                            .filter_map(|(symbol, local)| {
                                let component = inferred.component(&local.type_ref)?;
                                let declaration = self.symbol(*symbol)?;
                                let name = declaration
                                    .canonical
                                    .clone()
                                    .unwrap_or_else(|| declaration.spelling.clone());
                                Some((*symbol, component.callable(name, &context)))
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let parameters = destructured
                    .filter(|_| !components.is_empty())
                    .map(|inferred| inferred.parameters);
                for (symbol, callable) in components {
                    if self.callables.get(&symbol) != Some(&callable) {
                        self.callables.insert(symbol, callable);
                        changed = true;
                    }
                }
                if let Some(parameters) = parameters {
                    let key = (span.start, span.end);
                    if self.destructured_let_parameters.get(&key) != Some(&parameters) {
                        self.destructured_let_parameters.insert(key, parameters);
                        changed = true;
                    }
                }
                for (symbol, value) in pattern.locals {
                    if self.top_level_values.get(&symbol) != Some(&value.type_ref) {
                        self.top_level_values.insert(symbol, value.type_ref.clone());
                        changed = true;
                    }
                    if self.semantic_values.get(&symbol) != Some(&value.key) {
                        self.semantic_values.insert(symbol, value.key);
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }

    pub(crate) fn declaration_symbol(
        &self,
        origin: ByteSpan,
        kind: SymbolKind,
    ) -> Option<&ResolvedSymbol> {
        self.resolved
            .symbols_at(origin)
            .find(|symbol| symbol.kind == kind)
    }

    pub(crate) fn target(&self, origin: ByteSpan, namespace: SymbolNamespace) -> Option<SymbolId> {
        self.resolved
            .references_at(origin)
            .find(|reference| reference.namespace == namespace)
            .and_then(|reference| reference.target)
    }

    pub(crate) fn candidates(&self, origin: ByteSpan, namespace: SymbolNamespace) -> &[SymbolId] {
        self.resolved
            .references_at(origin)
            .find(|reference| reference.namespace == namespace)
            .map(|reference| reference.candidates.as_slice())
            .unwrap_or_default()
    }

    pub(crate) fn symbol(&self, id: SymbolId) -> Option<&ResolvedSymbol> {
        self.resolved.symbol(id)
    }

    pub(crate) fn top_level_value_type(&self, id: SymbolId) -> Option<&TypedType> {
        self.top_level_values.get(&id)
    }

    pub(crate) fn callable(&self, id: SymbolId) -> Option<&TopLevelPureFunction> {
        self.callables.get(&id)
    }

    /// The type parameters of the whole value a top-level destructuring
    /// `let` binds, when its names keep generalized parameters.
    pub(crate) fn destructured_let_parameters(
        &self,
        origin: ByteSpan,
    ) -> Option<&[seseragi_syntax::TypeParameter]> {
        self.destructured_let_parameters
            .get(&(origin.start, origin.end))
            .map(Vec::as_slice)
    }

    pub(crate) fn trait_method_callable(
        &self,
        identity: &str,
        method: &str,
    ) -> Option<&TopLevelPureFunction> {
        self.callables.iter().find_map(|(id, callable)| {
            (self
                .symbol(*id)
                .is_some_and(|symbol| symbol.kind == SymbolKind::TraitMethod)
                && callable.trait_identity.as_deref() == Some(identity)
                && callable.trait_method.as_deref() == Some(method))
            .then_some(callable)
        })
    }

    /// The direct parents of each source trait, written over its own type
    /// parameters. Traits without a `where` clause are omitted.
    pub(crate) fn trait_supertrait_declarations(&self) -> Vec<crate::TypedTraitSupertraits> {
        self.resolved
            .declarations
            .iter()
            .filter_map(|declaration| {
                let SurfaceDecl::Trait {
                    name_span,
                    type_parameters,
                    ..
                } = declaration
                else {
                    return None;
                };
                let identity = self
                    .resolved
                    .symbols_at(*name_span)
                    .find(|symbol| symbol.kind == SymbolKind::Trait)?
                    .canonical
                    .clone()?;
                let parameters = type_parameters
                    .iter()
                    .map(|parameter| TypedType::Named {
                        name: parameter.name.clone(),
                        arguments: Vec::new(),
                    })
                    .collect::<Vec<_>>();
                let supertraits =
                    super::direct_supertrait_constraints(*name_span, &parameters, self);
                (!supertraits.is_empty()).then(|| crate::TypedTraitSupertraits {
                    trait_identity: identity,
                    trait_parameters: type_parameters.clone(),
                    supertrait_identities: supertraits
                        .iter()
                        .map(|supertrait| supertrait.trait_identity.clone())
                        .collect(),
                    supertraits: supertraits
                        .into_iter()
                        .map(|supertrait| supertrait.constraint)
                        .collect(),
                    origin: *name_span,
                })
            })
            .collect()
    }

    pub(crate) fn trait_method_declarations(&self) -> Vec<crate::TypedTraitMethodDeclaration> {
        self.resolved
            .declarations
            .iter()
            .filter_map(|declaration| {
                let SurfaceDecl::Trait {
                    name_span,
                    type_parameters,
                    methods,
                    ..
                } = declaration
                else {
                    return None;
                };
                let identity = self
                    .resolved
                    .symbols_at(*name_span)
                    .find(|symbol| symbol.kind == SymbolKind::Trait)?
                    .canonical
                    .as_ref()?;
                Some(
                    methods
                        .iter()
                        .filter_map(|method| {
                            let callable = self.trait_method_callable(identity, &method.name)?;
                            Some(crate::TypedTraitMethodDeclaration {
                                trait_identity: identity.clone(),
                                method: method.name.clone(),
                                trait_parameters: type_parameters.clone(),
                                signature: crate::TypedCallSignature {
                                    type_parameters: method.type_parameters.clone(),
                                    parameters: if method.parameters.is_empty() {
                                        vec![TypedType::ExternalNamed {
                                            name: "Unit".to_owned(),
                                            canonical: "std/prelude::Unit".to_owned(),
                                            arguments: Vec::new(),
                                        }]
                                    } else {
                                        callable.parameters.clone()
                                    },
                                    result: callable.result.clone(),
                                    argument_types: Vec::new(),
                                    instantiated_type_arguments: Vec::new(),
                                },
                                constraints: callable.constraints[1..].to_vec(),
                                constraint_identities: callable.constraint_identities[1..].to_vec(),
                                origin: method.name_span,
                            })
                        })
                        .collect::<Vec<_>>(),
                )
            })
            .flatten()
            .collect()
    }

    /// A checked source declaration can return its method after introducing
    /// the primary and method-owned dictionaries, without source eta stages.
    pub(crate) fn declared_method_value_scheme(&self, signature: &TopLevelPureFunction) -> bool {
        let Some(identity) = &signature.trait_identity else {
            return false;
        };
        let Some(method) = &signature.trait_method else {
            return false;
        };
        // Materialized Prelude callables are not source declarations in this
        // module. Their individual ABI proofs remain the separate authority.
        let declared = self.resolved.declarations.iter().any(|declaration| {
            let SurfaceDecl::Trait {
                name_span,
                type_parameters,
                methods,
                ..
            } = declaration
            else {
                return false;
            };
            methods.iter().any(|m| {
                let parameters = type_parameters.iter().chain(&m.type_parameters);
                let mut names = BTreeSet::new();
                m.name == *method
                    && parameters.clone().all(|p| names.insert(&p.name))
                    && self
                        .trait_method_callable(identity, method)
                        .is_some_and(|callable| {
                            parameters
                                .map(|p| (&p.name, p.arity))
                                .eq(callable.type_parameters.iter().map(|p| (&p.name, p.arity)))
                        })
            }) && self.resolved.symbols_at(*name_span).any(|symbol| {
                symbol.kind == SymbolKind::Trait && symbol.canonical.as_ref() == Some(identity)
            })
        });
        if !declared {
            return false;
        }
        self.trait_method_callable(identity, method)
            .is_some_and(|declaration| {
                declaration.constraint_identities.first() == Some(&Some(identity.clone()))
                    && declaration
                        .constraint_identities
                        .iter()
                        .all(Option::is_some)
                    && declaration.constraint_identities == signature.constraint_identities
                    && declaration.constraints.len() == signature.constraints.len()
                    && !declaration.parameters.is_empty()
            })
    }

    pub(crate) fn declared_method_factory_trait(&self, identity: &str) -> bool {
        self.callables.values().any(|signature| {
            signature.trait_identity.as_deref() == Some(identity)
                && self.declared_method_value_scheme(signature)
        })
    }

    /// The instances that a call of a trait method or its operator uses.
    /// `parameters` are those of the function around the call.
    pub(crate) fn standard_trait_instances(
        &self,
        expression: &SurfaceExpr,
        parameters: &[seseragi_syntax::SurfaceParameter],
    ) -> Vec<String> {
        let parameters = super::functions::typed_parameters_from_surface(parameters, self);
        let context = PureExpressionContext::new(&parameters, self);
        let analysis = analyze_resolved_expression(expression, &context);
        let crate::TypedExpr::Call { evidence, .. } = analysis.value else {
            return Vec::new();
        };
        evidence
            .into_iter()
            .filter_map(|evidence| match evidence.evidence {
                crate::TypedInstanceEvidence::Standard { identity, .. } => Some(identity),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn local_trait_dispatch(
        &self,
        expression: &SurfaceExpr,
    ) -> Option<(String, String)> {
        let context = PureExpressionContext::new(&[], self);
        let analysis = analyze_resolved_expression(expression, &context);
        let crate::TypedExpr::Call {
            trait_dispatch: Some(dispatch),
            evidence,
            ..
        } = analysis.value
        else {
            return None;
        };
        evidence.into_iter().find_map(|evidence| {
            let crate::TypedInstanceEvidence::Local { identity, .. } = evidence.evidence else {
                return None;
            };
            Some((identity, dispatch.method.clone()))
        })
    }

    pub(crate) fn record_instantiated_method(&self, expression: ByteSpan, symbol: &str) {
        self.instantiated_methods
            .borrow_mut()
            .insert((expression.start, expression.end), symbol.to_owned());
    }

    pub(crate) fn instantiated_method(&self, expression: ByteSpan) -> Option<String> {
        self.instantiated_methods
            .borrow()
            .get(&(expression.start, expression.end))
            .cloned()
    }

    pub(crate) fn inherent_method(
        &self,
        receiver: &SemanticTypeKey,
        name: &str,
    ) -> Option<&TopLevelPureFunction> {
        self.inherent_methods.unique(receiver, name)
    }

    pub(crate) fn inherent_method_by_owner(
        &self,
        owner: SymbolId,
        name: &str,
    ) -> Option<&TopLevelPureFunction> {
        self.inherent_methods.unique_by_owner(owner, name)
    }

    pub(crate) fn inherent_method_symbol(&self, target: &TypeRef, name: &str) -> Option<String> {
        let key = self
            .semantic_types
            .key_from_type_ref_as_written(self.resolved, target);
        self.inherent_methods
            .unique(&key, name)
            .map(|method| method.symbol.clone())
    }

    pub(crate) fn local_nominal_owner(&self, target: &TypeRef) -> Option<SymbolId> {
        let owner = match self
            .semantic_types
            .key_from_type_ref_as_written(self.resolved, target)
        {
            SemanticTypeKey::Adt { owner, .. } | SemanticTypeKey::Struct { owner, .. } => owner,
            _ => return None,
        };
        // An imported or Prelude type also has an owner key, but another
        // module defines it.
        self.symbol(owner)
            .and_then(|symbol| {
                symbol
                    .canonical
                    .as_deref()?
                    .strip_prefix(&self.resolved.module)
            })
            .is_some_and(|name| name.starts_with("::"))
            .then_some(owner)
    }

    pub(crate) fn same_semantic_type(&self, left: &TypeRef, right: &TypeRef) -> bool {
        self.semantic_types
            .key_from_type_ref_as_written(self.resolved, left)
            == self
                .semantic_types
                .key_from_type_ref_as_written(self.resolved, right)
    }

    pub(crate) fn type_has_canonical_identity(&self, type_ref: &TypeRef, canonical: &str) -> bool {
        let TypeRef::Named { span, .. } = type_ref else {
            return false;
        };
        self.target(*span, SymbolNamespace::Type)
            .and_then(|target| self.symbol(target))
            .and_then(|symbol| symbol.canonical.as_deref())
            == Some(canonical)
    }

    pub(crate) fn imported_effect(
        &self,
        id: SymbolId,
    ) -> Option<&imported_effects::ImportedEffectFunction> {
        self.imported_effects.get(&id)
    }

    pub(crate) fn semantic_value_key(&self, id: SymbolId) -> SemanticTypeKey {
        self.semantic_values
            .get(&id)
            .cloned()
            .unwrap_or(SemanticTypeKey::Invalid)
    }

    pub(crate) fn semantic_types(&self) -> &SemanticTypeCatalog {
        &self.semantic_types
    }

    pub(crate) fn resolved(&self) -> &ResolvedModule {
        self.resolved
    }

    /// Whether `with` names a type that needs a field name and has none.
    pub(crate) fn requirement_lacks_field_name(&self, requirement: &SurfaceRequirement) -> bool {
        lacks_field_name(requirement, self.resolved, &self.semantic_types)
    }

    /// The parameters of each type that a derived `trait_name` needs, which
    /// `find` works out from the whole module once.
    pub(crate) fn derived_parameter_needs(
        &self,
        trait_name: &str,
        find: impl FnOnce() -> super::instances::DerivedParameterNeeds,
    ) -> std::rc::Rc<super::instances::DerivedParameterNeeds> {
        if let Some(needs) = self.derived_parameter_needs.borrow().get(trait_name) {
            return needs.clone();
        }
        let needs = std::rc::Rc::new(find());
        self.derived_parameter_needs
            .borrow_mut()
            .insert(trait_name.to_owned(), needs.clone());
        needs
    }

    pub(crate) fn external_type_bindings(&self) -> Vec<ExternalTypeBinding> {
        type_bindings::collect_external_type_bindings(self.resolved)
    }

    /// The types that the members of imported types mention and `external`
    /// leaves out.
    pub(crate) fn member_type_bindings(
        &self,
        external: &[ExternalTypeBinding],
    ) -> Vec<ExternalTypeBinding> {
        type_bindings::collect_member_type_bindings(self.resolved, external)
    }

    pub(crate) fn module_dependencies(&self) -> Vec<TypedModuleDependency> {
        module_dependencies::collect_module_dependencies(self.resolved)
    }

    /// The methods that no entry of `module_dependencies` provides.
    pub(crate) fn member_methods(&self) -> Vec<TypedModuleImport> {
        module_dependencies::collect_member_methods(self.resolved)
    }

    pub(crate) fn nominal_type_ref(
        &self,
        owner: SymbolId,
        name: &str,
        arguments: Vec<TypedType>,
    ) -> TypedType {
        super::semantic_types::nominal_type_ref(self.resolved, owner, name, arguments)
    }

    /// Whether a type parameter of this module reuses the spelling of the
    /// builtin type `name`. A nominal type that does so keeps its canonical
    /// owner instead, so it never captures the bare spelling.
    pub(crate) fn type_parameter_reuses_spelling(&self, name: &str) -> bool {
        self.resolved
            .symbols_spelled(&name)
            .any(|symbol| symbol.kind == SymbolKind::TypeParameter)
    }

    /// A type parameter for each builtin primitive type whose name one of this
    /// module reuses.
    pub(crate) fn primitive_named_parameters(&self) -> &BTreeMap<String, SymbolId> {
        &self.primitive_named_parameters
    }

    /// A builtin primitive type that the compiler names itself, with its owner
    /// when a type parameter of the module reuses the name.
    pub(crate) fn owned_primitive(&self, type_ref: TypedType) -> TypedType {
        self.owned_primitive_value(type_ref).type_ref
    }

    /// The same type as the one expected of an expression.
    pub(crate) fn owned_primitive_value(&self, type_ref: TypedType) -> SemanticValueType {
        let mut value = SemanticValueType {
            type_ref,
            key: SemanticTypeKey::Other,
        };
        super::surface_expr::own_primitives(
            &mut value.type_ref,
            &mut value.key,
            &self.primitive_named_parameters,
        );
        value
    }

    pub(crate) fn imported_type_canonical(&self, owner: SymbolId) -> Option<String> {
        super::semantic_types::imported_type_canonical(self.resolved, owner)
    }

    pub(crate) fn semantic_value_from_type_ref(&self, type_ref: &TypeRef) -> SemanticValueType {
        SemanticValueType {
            type_ref: semantic_typed_type_from_type_ref(
                type_ref,
                self.resolved,
                &self.semantic_types,
            ),
            key: self
                .semantic_types
                .key_from_type_ref(self.resolved, type_ref),
        }
    }

    pub(crate) fn explicit_requirement_field(
        &self,
        requirement: &SurfaceRequirement,
    ) -> crate::TypedRecordField {
        explicit_requirement_field(requirement, self.resolved, &self.semantic_types)
    }

    pub(crate) fn semantic_value_from_typed_type(&self, type_ref: &TypedType) -> SemanticValueType {
        SemanticValueType {
            type_ref: type_ref.clone(),
            key: self
                .semantic_types
                .key_from_typed_type(self.resolved, type_ref),
        }
    }

    pub(crate) fn semantic_value_from_imported_type(
        &self,
        type_ref: seseragi_syntax::InterfaceType,
        module: &str,
        type_parameters: &[seseragi_syntax::TypeParameter],
    ) -> Option<SemanticValueType> {
        let type_parameters = type_parameters
            .iter()
            .map(|parameter| parameter.name.clone())
            .collect::<BTreeSet<_>>();
        imported_types::ImportedTypeContext::new(self.resolved).semantic_value(
            type_ref,
            module,
            &type_parameters,
            &self.external_type_bindings(),
        )
    }

    pub(crate) fn parameter_types(
        &self,
        parameters: &[TypedParameter],
    ) -> BTreeMap<SymbolId, SemanticValueType> {
        parameters
            .iter()
            .filter_map(|parameter| {
                let (origin, type_ref) = match parameter {
                    TypedParameter::Named {
                        origin, type_ref, ..
                    } => (*origin, type_ref.clone()),
                    TypedParameter::ImplicitUnit { .. } => return None,
                };
                let symbol = self.declaration_symbol(origin, SymbolKind::Parameter)?;
                let key = self
                    .semantic_values
                    .get(&symbol.id)
                    .cloned()
                    .unwrap_or_else(|| {
                        self.semantic_types
                            .key_from_typed_type(self.resolved, &type_ref)
                    });
                Some((symbol.id, SemanticValueType { type_ref, key }))
            })
            .collect()
    }
}

fn contains_type_parameter(
    type_ref: &TypedType,
    parameters: &[seseragi_syntax::TypeParameter],
) -> bool {
    match type_ref {
        TypedType::TypeFunction { body, .. } => contains_type_parameter(body, parameters),
        TypedType::TypeFunctionParameter { .. } => false,
        TypedType::Named { name, arguments } => {
            parameters.iter().any(|parameter| parameter.name == *name)
                || arguments
                    .iter()
                    .any(|argument| contains_type_parameter(argument, parameters))
        }
        TypedType::ExternalNamed { arguments, .. } => arguments
            .iter()
            .any(|argument| contains_type_parameter(argument, parameters)),
        TypedType::Record { fields, .. } => fields
            .iter()
            .any(|field| contains_type_parameter(&field.type_ref, parameters)),
        TypedType::Tuple { elements } => elements
            .iter()
            .any(|element| contains_type_parameter(element, parameters)),
        TypedType::Function { parameter, result } => {
            contains_type_parameter(parameter, parameters)
                || contains_type_parameter(result, parameters)
        }
        TypedType::RequirementMerge { operands } => operands
            .iter()
            .any(|operand| contains_type_parameter(operand, parameters)),
        TypedType::Hole => true,
    }
}

fn collect_callables(
    resolved: &ResolvedModule,
    semantic_types: &SemanticTypeCatalog,
    reused: &BTreeMap<String, SymbolId>,
) -> BTreeMap<SymbolId, TopLevelPureFunction> {
    let mut callables = BTreeMap::new();
    for declaration in &resolved.declarations {
        match declaration {
            SurfaceDecl::Fn {
                name_span,
                type_parameters,
                parameters,
                return_type,
                constraints,
                ..
            } => {
                let Some(symbol) = resolved
                    .symbols_at(*name_span)
                    .find(|symbol| symbol.kind == SymbolKind::Function)
                else {
                    continue;
                };
                let (parameters, semantic_parameters) =
                    callable_parameter_types(parameters, resolved, semantic_types);
                let result =
                    semantic_typed_type_from_type_ref(return_type, resolved, semantic_types);
                let constraint_identities = constraints
                    .iter()
                    .map(|constraint| constraint_identity(resolved, constraint.name_span))
                    .collect();
                let Some(canonical) = symbol.canonical.clone() else {
                    continue;
                };
                callables.insert(
                    symbol.id,
                    TopLevelPureFunction {
                        symbol: canonical,
                        trait_identity: None,
                        trait_method: None,
                        type_parameters: type_parameters.clone(),
                        constraints: constraints
                            .iter()
                            .map(|constraint| crate::TypedConstraint {
                                name: constraint.name.clone(),
                                arguments: constraint
                                    .arguments
                                    .iter()
                                    .map(|argument| {
                                        semantic_typed_type_from_type_ref(
                                            argument,
                                            resolved,
                                            semantic_types,
                                        )
                                    })
                                    .collect(),
                            })
                            .collect(),
                        constraint_identities,
                        parameters,
                        semantic_parameters,
                        result,
                        semantic_result: semantic_types.key_from_type_ref(resolved, return_type),
                    },
                );
            }
            SurfaceDecl::EffectFn {
                name_span,
                type_parameters,
                parameters,
                return_type: Some(return_type),
                requirements,
                failure,
                inferred_contract: false,
                constraints,
                ..
            } => {
                let Some(symbol) = resolved
                    .symbols_at(*name_span)
                    .find(|symbol| symbol.kind == SymbolKind::EffectFunction)
                else {
                    continue;
                };
                let Some(canonical) = symbol.canonical.clone() else {
                    continue;
                };
                let (parameters, semantic_parameters) =
                    callable_parameter_types(parameters, resolved, semantic_types);
                callables.insert(
                    symbol.id,
                    TopLevelPureFunction {
                        symbol: canonical,
                        trait_identity: None,
                        trait_method: None,
                        type_parameters: type_parameters.clone(),
                        constraints: constraints
                            .iter()
                            .map(|constraint| crate::TypedConstraint {
                                name: constraint.name.clone(),
                                arguments: constraint
                                    .arguments
                                    .iter()
                                    .map(|argument| {
                                        semantic_typed_type_from_type_ref(
                                            argument,
                                            resolved,
                                            semantic_types,
                                        )
                                    })
                                    .collect(),
                            })
                            .collect(),
                        constraint_identities: constraints
                            .iter()
                            .map(|constraint| constraint_identity(resolved, constraint.name_span))
                            .collect(),
                        parameters,
                        semantic_parameters,
                        result: explicit_effect_value_type(
                            return_type,
                            requirements,
                            failure.as_ref(),
                            resolved,
                            semantic_types,
                        ),
                        semantic_result: SemanticTypeKey::Other,
                    },
                );
            }
            SurfaceDecl::Operator {
                spelling_span,
                type_parameters,
                parameters,
                return_type,
                constraints,
                ..
            } if !parameters.is_empty() => {
                let Some(symbol) = resolved
                    .symbols_at(*spelling_span)
                    .find(|symbol| symbol.kind == SymbolKind::Operator)
                else {
                    continue;
                };
                let Some(canonical) = symbol.canonical.clone() else {
                    continue;
                };
                callables.insert(
                    symbol.id,
                    TopLevelPureFunction {
                        symbol: canonical,
                        trait_identity: None,
                        trait_method: None,
                        type_parameters: type_parameters.clone(),
                        constraints: constraints
                            .iter()
                            .map(|constraint| crate::TypedConstraint {
                                name: constraint.name.clone(),
                                arguments: constraint
                                    .arguments
                                    .iter()
                                    .map(|argument| {
                                        semantic_typed_type_from_type_ref(
                                            argument,
                                            resolved,
                                            semantic_types,
                                        )
                                    })
                                    .collect(),
                            })
                            .collect(),
                        constraint_identities: constraints
                            .iter()
                            .map(|constraint| constraint_identity(resolved, constraint.name_span))
                            .collect(),
                        parameters: parameters
                            .iter()
                            .map(|parameter| {
                                semantic_typed_type_from_type_ref(
                                    &parameter.type_ref,
                                    resolved,
                                    semantic_types,
                                )
                            })
                            .collect(),
                        semantic_parameters: parameters
                            .iter()
                            .map(|parameter| {
                                semantic_types.key_from_type_ref(resolved, &parameter.type_ref)
                            })
                            .collect(),
                        result: semantic_typed_type_from_type_ref(
                            return_type,
                            resolved,
                            semantic_types,
                        ),
                        semantic_result: semantic_types.key_from_type_ref(resolved, return_type),
                    },
                );
            }
            _ => {}
        }
    }
    for declaration in &resolved.declarations {
        for body in declaration_bodies(declaration) {
            collect_local_callables(body, resolved, semantic_types, &mut callables);
        }
    }
    // Constructor payload/result keys already use the declaration's scoped
    // SymbolIds. Keep its parameter kinds too: reconstructing every binder as
    // a value parameter loses F<_> before the checked call signature reaches
    // Typed HIR/Core. Match the resolved owner, not a constructor spelling.
    let mut constructor_parameters = resolved
        .declarations
        .iter()
        .filter_map(|declaration| {
            let (name_span, parameters) = match declaration {
                SurfaceDecl::Type {
                    name_span,
                    type_parameters,
                    ..
                }
                | SurfaceDecl::Newtype {
                    name_span,
                    type_parameters,
                    ..
                } => (name_span, type_parameters),
                _ => return None,
            };
            let owner = resolved
                .symbols_at(*name_span)
                .find(|symbol| symbol.kind == SymbolKind::Type)?;
            Some((owner.id, parameters.clone()))
        })
        .collect::<BTreeMap<_, _>>();
    constructor_parameters.extend(
        resolved
            .imports
            .iter()
            .filter(|import| import.export.namespace == "type")
            .map(|import| (import.symbol, import.export.scheme.type_parameters.clone())),
    );
    for (constructor, signature) in semantic_types.constructor_signatures() {
        let declared = semantic_types
            .constructor(constructor)
            .and_then(|(owner, _)| constructor_parameters.get(&owner));
        // The signature can name a parameter apart from its declaration, which
        // still has the parameter's kind.
        let type_parameters = signature
            .type_parameters
            .into_iter()
            .enumerate()
            .map(|(index, name)| seseragi_syntax::TypeParameter {
                name,
                arity: declared
                    .and_then(|declared| declared.get(index))
                    .map_or(0, |parameter| parameter.arity),
            })
            .collect();
        callables.insert(
            constructor,
            TopLevelPureFunction {
                symbol: signature.symbol,
                trait_identity: None,
                trait_method: None,
                type_parameters,
                constraints: Vec::new(),
                constraint_identities: Vec::new(),
                parameters: signature
                    .parameters
                    .iter()
                    .map(|parameter| parameter.type_ref.clone())
                    .collect(),
                semantic_parameters: signature
                    .parameters
                    .into_iter()
                    .map(|parameter| parameter.key)
                    .collect(),
                result: signature.result.type_ref,
                semantic_result: signature.result.key,
            },
        );
    }
    collect_local_trait_methods(resolved, semantic_types, &mut callables);
    callables.extend(imports::collect_imported_callables(resolved));
    callables.extend(imports::collect_imported_trait_methods(resolved));
    for symbol in &resolved.symbols {
        if symbol.namespace == SymbolNamespace::Operator {
            if symbol.canonical.as_deref() == Some("std/prelude:::") {
                callables.insert(symbol.id, standard_cons_callable());
                continue;
            }
            if let Some(operator) =
                seseragi_syntax::standard_operator(&symbol.spelling).filter(|operator| {
                    operator.kind == seseragi_syntax::StandardOperatorKind::Comparison
                })
            {
                let method =
                    crate::prelude::trait_method(operator.trait_name, operator.method_name)
                        .expect("comparison method must exist in Prelude");
                let mut callable = standard_trait_method_callable(method);
                callable.symbol = operator.spelling.to_owned();
                callable.result = TypedType::Named {
                    name: "Bool".to_owned(),
                    arguments: Vec::new(),
                };
                callables.insert(symbol.id, callable);
                continue;
            }
            if let Some(operator) = seseragi_syntax::standard_trait_operator(&symbol.spelling) {
                callables.insert(symbol.id, standard_trait_operator_callable(operator));
                continue;
            }
        }
        if let Some(method) = symbol
            .canonical
            .as_deref()
            .and_then(crate::prelude::trait_method_by_canonical)
        {
            callables.insert(symbol.id, standard_trait_method_callable(method));
            continue;
        }
        match symbol.canonical.as_deref() {
            Some("std/prelude::readLine") => {
                callables.insert(symbol.id, stdin::read_line_callable());
            }
            Some(canonical @ ("std/prelude::print" | "std/prelude::println")) => {
                callables.insert(
                    symbol.id,
                    console::callable(canonical).expect("standard Console declaration"),
                );
            }
            Some(canonical @ ("std/prelude::succeed" | "std/prelude::fail")) => {
                callables.insert(symbol.id, standard_effect_constructor_callable(canonical));
            }
            Some("std/prelude::mapError" | "std/effect::mapError") => {
                callables.insert(symbol.id, effect_functions::map_error_callable());
            }
            Some("std/prelude::fromEither" | "std/effect::fromEither") => {
                callables.insert(symbol.id, effect_functions::from_either_callable());
            }
            Some("std/prelude::printValue") => {
                callables.insert(symbol.id, console::print_value_callable());
            }
            Some("std/prelude::reduce") => {
                callables.insert(symbol.id, standard_reduce_callable());
            }
            Some("std/prelude::join") => {
                callables.insert(symbol.id, standard_join_callable());
            }
            Some("std/prelude::sum") => {
                callables.insert(symbol.id, standard_sum_callable());
            }
            Some("std/prelude::product") => {
                callables.insert(symbol.id, standard_product_callable());
            }
            Some("std/prelude::combine") => {
                callables.insert(symbol.id, standard_combine_callable());
            }
            Some("std/prelude::any") => {
                callables.insert(symbol.id, standard_predicate_aggregate_callable("any"));
            }
            Some("std/prelude::all") => {
                callables.insert(symbol.id, standard_predicate_aggregate_callable("all"));
            }
            Some("std/prelude::forEach") => {
                callables.insert(symbol.id, standard_for_each_callable());
            }
            Some("std/prelude::unfold") => {
                callables.insert(symbol.id, standard_unfold_callable());
            }
            Some("std/prelude::todo") => {
                callables.insert(symbol.id, standard_todo_callable());
            }
            Some(
                canonical @ ("std/prelude::identity"
                | "std/prelude::const"
                | "std/prelude::compose"
                | "std/prelude::flip"),
            ) => {
                let name = canonical.trim_start_matches("std/prelude::");
                callables.insert(
                    symbol.id,
                    standard_combinator_callable(name).expect("standard combinator"),
                );
            }
            Some("std/prelude::next") => {
                callables.insert(symbol.id, standard_next_callable(resolved, semantic_types));
            }
            Some(canonical) if canonical.starts_with("std/prelude::Js.") => {
                if let Some(callable) =
                    standard_js_conversion_callable(canonical, resolved, semantic_types)
                {
                    callables.insert(symbol.id, callable);
                }
            }
            _ => {}
        }
    }
    if !reused.is_empty() {
        for symbol in &resolved.symbols {
            if let Some(callable) = callables.get_mut(&symbol.id) {
                own_scheme_primitives(callable, symbol.kind == SymbolKind::Prelude, reused);
            }
        }
    }
    scheme_names::keep_apart_from_module_types(resolved, &mut callables);
    // Preserve explicitly quantified callable schemes through simple aliases.
    // Captured monomorphic values are not generalized here.
    for _ in 0..resolved.symbols.len() {
        let before = callables.len();
        for declaration in &resolved.declarations {
            if let SurfaceDecl::Let {
                pattern,
                type_ref: None,
                body: Some(body),
                ..
            } = declaration
            {
                collect_callable_alias(pattern, body, resolved, &mut callables);
            }
            for body in declaration_bodies(declaration) {
                collect_local_callables(body, resolved, semantic_types, &mut callables);
            }
        }
        if callables.len() == before {
            break;
        }
    }
    callables
}

fn collect_callable_alias(
    pattern: &seseragi_syntax::SurfacePattern,
    mut value: &SurfaceExpr,
    resolved: &ResolvedModule,
    callables: &mut BTreeMap<SymbolId, TopLevelPureFunction>,
) {
    let seseragi_syntax::SurfacePattern::Name { name_span, .. } = pattern else {
        return;
    };
    while let SurfaceExpr::Grouped { value: inner, .. } = value {
        value = inner;
    }
    if !matches!(
        value,
        SurfaceExpr::Name {
            type_arguments: None,
            ..
        } | SurfaceExpr::Member { .. }
    ) {
        return;
    }
    let Some(target) = resolved
        .references_at(value.span())
        .find(|reference| {
            matches!(
                reference.namespace,
                SymbolNamespace::Value | SymbolNamespace::Operator
            )
        })
        .and_then(|reference| reference.target)
    else {
        return;
    };
    let Some(mut signature) = callables.get(&target).cloned() else {
        return;
    };
    // Constrained values already capture evidence through the existing value path.
    // Do not invent universally quantified dictionaries for such captures.
    if signature.type_parameters.is_empty() || !signature.constraints.is_empty() {
        return;
    }
    let Some(symbol) = resolved
        .symbols_at(*name_span)
        .find(|symbol| matches!(symbol.kind, SymbolKind::Let | SymbolKind::PatternBinding))
    else {
        return;
    };
    signature.symbol = symbol
        .canonical
        .clone()
        .unwrap_or_else(|| symbol.spelling.clone());
    callables.insert(symbol.id, signature);
}

fn declaration_bodies(declaration: &SurfaceDecl) -> Vec<&SurfaceExpr> {
    match declaration {
        SurfaceDecl::Let { body, .. }
        | SurfaceDecl::Fn { body, .. }
        | SurfaceDecl::EffectFn { body, .. }
        | SurfaceDecl::Operator { body, .. } => body.iter().collect(),
        SurfaceDecl::Instance { methods, .. } | SurfaceDecl::Trait { methods, .. } => methods
            .iter()
            .filter_map(|method| method.body.as_ref())
            .collect(),
        SurfaceDecl::Impl { members, .. } => members
            .iter()
            .filter_map(|member| match member {
                SurfaceImplMember::Method { method, .. } => method.body.as_ref(),
                SurfaceImplMember::Operator { body, .. } => body.as_ref(),
            })
            .collect(),
        SurfaceDecl::Newtype { .. }
        | SurfaceDecl::Alias { .. }
        | SurfaceDecl::Type { .. }
        | SurfaceDecl::Struct { .. } => Vec::new(),
    }
}

fn collect_local_callables(
    expression: &SurfaceExpr,
    resolved: &ResolvedModule,
    semantic_types: &SemanticTypeCatalog,
    callables: &mut BTreeMap<SymbolId, TopLevelPureFunction>,
) {
    match expression {
        SurfaceExpr::Block { items, result, .. } => {
            for item in items {
                match item {
                    SurfaceBlockItem::Let {
                        pattern,
                        type_ref,
                        value,
                        ..
                    } => {
                        if type_ref.is_none() {
                            collect_callable_alias(pattern, value, resolved, callables);
                        }
                        collect_local_callables(value, resolved, semantic_types, callables);
                    }
                    SurfaceBlockItem::Function {
                        name_span,
                        type_parameters,
                        parameters,
                        return_type,
                        constraints,
                        value,
                        ..
                    } => {
                        if let Some(symbol) = resolved
                            .symbols_at(*name_span)
                            .find(|symbol| symbol.kind == SymbolKind::Function)
                        {
                            let (parameters, semantic_parameters) =
                                callable_parameter_types(parameters, resolved, semantic_types);
                            callables.insert(
                                symbol.id,
                                TopLevelPureFunction {
                                    symbol: symbol.spelling.clone(),
                                    trait_identity: None,
                                    trait_method: None,
                                    type_parameters: type_parameters.clone(),
                                    constraints: constraints
                                        .iter()
                                        .map(|constraint| crate::TypedConstraint {
                                            name: constraint.name.clone(),
                                            arguments: constraint
                                                .arguments
                                                .iter()
                                                .map(|argument| {
                                                    semantic_typed_type_from_type_ref(
                                                        argument,
                                                        resolved,
                                                        semantic_types,
                                                    )
                                                })
                                                .collect(),
                                        })
                                        .collect(),
                                    constraint_identities: constraints
                                        .iter()
                                        .map(|constraint| {
                                            constraint_identity(resolved, constraint.name_span)
                                        })
                                        .collect(),
                                    parameters,
                                    semantic_parameters,
                                    result: semantic_typed_type_from_type_ref(
                                        return_type,
                                        resolved,
                                        semantic_types,
                                    ),
                                    semantic_result: semantic_types
                                        .key_from_type_ref(resolved, return_type),
                                },
                            );
                        }
                        collect_local_callables(value, resolved, semantic_types, callables);
                    }
                }
            }
            collect_local_callables(result, resolved, semantic_types, callables);
        }
        SurfaceExpr::Template { parts, .. } => {
            for part in parts {
                if let SurfaceTemplatePart::Interpolation { value, .. } = part {
                    collect_local_callables(value, resolved, semantic_types, callables);
                }
            }
        }
        SurfaceExpr::Member { receiver, .. }
        | SurfaceExpr::Prefix {
            operand: receiver, ..
        }
        | SurfaceExpr::Grouped {
            value: receiver, ..
        }
        | SurfaceExpr::Lambda { body: receiver, .. } => {
            collect_local_callables(receiver, resolved, semantic_types, callables);
        }
        SurfaceExpr::Application {
            function, argument, ..
        } => {
            collect_local_callables(function, resolved, semantic_types, callables);
            collect_local_callables(argument, resolved, semantic_types, callables);
        }
        SurfaceExpr::Index {
            receiver: target,
            index: value,
            ..
        }
        | SurfaceExpr::Assignment { target, value, .. }
        | SurfaceExpr::Binary {
            left: target,
            right: value,
            ..
        } => {
            collect_local_callables(target, resolved, semantic_types, callables);
            collect_local_callables(value, resolved, semantic_types, callables);
        }
        SurfaceExpr::EffectfulFor { source, body, .. } => {
            collect_local_callables(source, resolved, semantic_types, callables);
            collect_local_callables(body, resolved, semantic_types, callables);
        }
        SurfaceExpr::Tuple { elements, .. }
        | SurfaceExpr::Array { elements, .. }
        | SurfaceExpr::List { elements, .. } => {
            for element in elements {
                collect_local_callables(element, resolved, semantic_types, callables);
            }
        }
        SurfaceExpr::Record { items, .. } | SurfaceExpr::Struct { items, .. } => {
            for item in items {
                collect_local_callables(item.value(), resolved, semantic_types, callables);
            }
        }
        SurfaceExpr::ArrayComprehension {
            element, clauses, ..
        }
        | SurfaceExpr::ListComprehension {
            element, clauses, ..
        } => {
            collect_local_callables(element, resolved, semantic_types, callables);
            for clause in clauses {
                let value = match clause {
                    SurfaceComprehensionClause::Generator { source, .. } => source,
                    SurfaceComprehensionClause::Guard { condition, .. } => condition,
                };
                collect_local_callables(value, resolved, semantic_types, callables);
            }
        }
        SurfaceExpr::InfixChain { first, steps, .. } => {
            collect_local_callables(first, resolved, semantic_types, callables);
            for step in steps {
                collect_local_callables(&step.operand, resolved, semantic_types, callables);
            }
        }
        SurfaceExpr::If {
            condition,
            then_branch,
            else_branch,
            ..
        } => {
            collect_local_callables(condition, resolved, semantic_types, callables);
            collect_local_callables(then_branch, resolved, semantic_types, callables);
            collect_local_callables(else_branch, resolved, semantic_types, callables);
        }
        SurfaceExpr::Match {
            scrutinee, arms, ..
        } => {
            collect_local_callables(scrutinee, resolved, semantic_types, callables);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_local_callables(guard, resolved, semantic_types, callables);
                }
                collect_local_callables(&arm.body, resolved, semantic_types, callables);
            }
        }
        SurfaceExpr::Do { items, result, .. } => {
            for item in items {
                if let SurfaceDoItem::Let {
                    pattern,
                    type_ref: None,
                    value,
                    ..
                } = item
                {
                    collect_callable_alias(pattern, value, resolved, callables);
                }
                let value = match item {
                    SurfaceDoItem::Bind { value, .. }
                    | SurfaceDoItem::Let { value, .. }
                    | SurfaceDoItem::Expression { value, .. } => value,
                };
                collect_local_callables(value, resolved, semantic_types, callables);
            }
            if let Some(result) = result {
                collect_local_callables(result, resolved, semantic_types, callables);
            }
        }
        SurfaceExpr::Unit { .. }
        | SurfaceExpr::Integer { .. }
        | SurfaceExpr::Float { .. }
        | SurfaceExpr::String { .. }
        | SurfaceExpr::Char { .. }
        | SurfaceExpr::Boolean { .. }
        | SurfaceExpr::Name { .. }
        | SurfaceExpr::Error { .. } => {}
    }
}

fn callable_parameter_types(
    parameters: &[seseragi_syntax::SurfaceParameter],
    resolved: &ResolvedModule,
    semantic_types: &SemanticTypeCatalog,
) -> (Vec<TypedType>, Vec<SemanticTypeKey>) {
    if parameters.is_empty() {
        // Syntax omission fixes this owner before the callable's own binders
        // are introduced. A display-only Unit would be substituted by a same
        // named generic parameter when this signature is instantiated.
        let unit = canonical_unit_value_type();
        return (vec![unit.type_ref], vec![unit.key]);
    }
    (
        parameters
            .iter()
            .map(|parameter| {
                semantic_typed_type_from_type_ref(&parameter.type_ref, resolved, semantic_types)
            })
            .collect(),
        parameters
            .iter()
            .map(|parameter| semantic_types.key_from_type_ref(resolved, &parameter.type_ref))
            .collect(),
    )
}

/// Syntax omission proves the Prelude Unit identity. Retain its explicit
/// owner when a resolved source type or binder would reinterpret its spelling;
/// otherwise use the ordinary primitive representation also used by literals.
fn implicit_unit_value_type(resolved: &ResolvedModule) -> SemanticValueType {
    let imported_shadow = resolved.imports.iter().any(|import| {
        import.in_scope
            && import.local_name == "Unit"
            && import.export.namespace == "type"
            && import.export.symbol != "std/prelude::Unit"
            && !super::semantic_types::closed_alias_is_intrinsic_unit(resolved, import.symbol)
    });
    let local_shadow = resolved.symbols_spelled("Unit").any(|symbol| {
        matches!(symbol.kind, SymbolKind::Type | SymbolKind::TypeParameter)
            && symbol.canonical.as_deref() != Some("std/prelude::Unit")
            && !resolved
                .imports
                .iter()
                .any(|import| import.symbol == symbol.id)
            && !super::semantic_types::closed_alias_is_intrinsic_unit(resolved, symbol.id)
    });
    if imported_shadow || local_shadow {
        canonical_unit_value_type()
    } else {
        SemanticValueType {
            type_ref: named_type("Unit"),
            key: SemanticTypeKey::Other,
        }
    }
}

/// A module can declare or import its own type spelled `Never`. There the
/// bare spelling names that type, so the Prelude `Never` that standard
/// signatures and compiler defaults supply must keep its canonical owner.
pub(crate) fn never_is_shadowed(resolved: &ResolvedModule) -> bool {
    resolved.symbols_spelled("Never").any(|symbol| {
        matches!(symbol.kind, SymbolKind::Type | SymbolKind::TypeParameter)
            && symbol.canonical.as_deref() != Some("std/prelude::Never")
    }) || resolved.imports.iter().any(|import| {
        import.in_scope
            && import.local_name == "Never"
            && import.export.namespace == "type"
            && import.export.symbol != "std/prelude::Never"
    })
}

pub(crate) fn canonical_never_type() -> TypedType {
    TypedType::ExternalNamed {
        name: "Never".to_owned(),
        canonical: "std/prelude::Never".to_owned(),
        arguments: Vec::new(),
    }
}

/// The Prelude `Never` in the given module's own encoding.
pub(crate) fn prelude_never_type(resolved: &ResolvedModule) -> TypedType {
    if never_is_shadowed(resolved) {
        canonical_never_type()
    } else {
        named_type("Never")
    }
}

pub(super) fn canonical_unit_value_type() -> SemanticValueType {
    SemanticValueType {
        type_ref: TypedType::ExternalNamed {
            name: "Unit".to_owned(),
            canonical: "std/prelude::Unit".to_owned(),
            arguments: Vec::new(),
        },
        key: SemanticTypeKey::ExternalNominal {
            canonical: "std/prelude::Unit".to_owned(),
            arguments: Vec::new(),
        },
    }
}

fn explicit_effect_value_type(
    return_type: &TypeRef,
    requirements: &[SurfaceRequirement],
    failure: Option<&TypeRef>,
    resolved: &ResolvedModule,
    semantic_types: &SemanticTypeCatalog,
) -> TypedType {
    // A requirement without a field name is reported where it is written. A
    // caller is not asked for a field that the source never names.
    let fields = requirements
        .iter()
        .filter(|requirement| !lacks_field_name(requirement, resolved, semantic_types))
        .map(|requirement| explicit_requirement_field(requirement, resolved, semantic_types))
        .collect();
    TypedType::Named {
        name: "Effect".to_owned(),
        arguments: vec![
            TypedType::Record {
                closed: true,
                fields,
            },
            failure.map_or_else(
                || prelude_never_type(resolved),
                |failure| semantic_typed_type_from_type_ref(failure, resolved, semantic_types),
            ),
            semantic_typed_type_from_type_ref(return_type, resolved, semantic_types),
        ],
    }
}

fn explicit_requirement_field(
    requirement: &SurfaceRequirement,
    resolved: &ResolvedModule,
    semantic_types: &SemanticTypeCatalog,
) -> crate::TypedRecordField {
    let (name, type_ref) = match requirement {
        SurfaceRequirement::Field { name, type_ref, .. } => (
            name.clone(),
            semantic_typed_type_from_type_ref(type_ref, resolved, semantic_types),
        ),
        SurfaceRequirement::Shorthand { name, .. } => {
            let type_ref = requirement.type_ref();
            let typed = semantic_typed_type_from_type_ref(&type_ref, resolved, semantic_types);
            let service =
                standard_service_name(&semantic_types.key_from_type_ref(resolved, &type_ref));
            (
                // `with c.Clock` and an imported or aliased name of `Clock`
                // all require the field `clock`.
                lower_first(service.unwrap_or_else(|| unqualified(name))),
                implicit_service_type(resolved, requirement, typed),
            )
        }
    };
    crate::TypedRecordField {
        name,
        optional: false,
        type_ref,
    }
}

/// A standard service named in `with` without an import has no binding, so
/// its type comes from the module that declares it. A resolved parameter or
/// local type spelled like the service keeps the type it already has.
fn implicit_service_type(
    resolved: &ResolvedModule,
    requirement: &SurfaceRequirement,
    type_ref: TypedType,
) -> TypedType {
    match implicit_service(requirement, |span| {
        resolved
            .references_at(span)
            .find(|reference| reference.namespace == SymbolNamespace::Type)
            .and_then(|reference| reference.target)
    }) {
        Some((module, service)) => TypedType::ExternalNamed {
            name: service.to_owned(),
            canonical: format!("{module}::{service}"),
            arguments: Vec::new(),
        },
        None => type_ref,
    }
}

/// The module and the name of the standard service that `requirement` names
/// without an import. `target` finds the binding of a type name.
pub(crate) fn implicit_service(
    requirement: &SurfaceRequirement,
    target: impl Fn(ByteSpan) -> Option<SymbolId>,
) -> Option<(&'static str, &'static str)> {
    let SurfaceRequirement::Shorthand {
        name,
        arguments,
        span,
    } = requirement
    else {
        return None;
    };
    if !arguments.is_empty() || target(*span).is_some() {
        return None;
    }
    seseragi_project::standard_services().find(|(_, service)| service == name)
}

/// The standard service that `key` is, if it is one. Its name gives the
/// requirement field that `with` leaves out.
pub(crate) fn standard_service_name(key: &SemanticTypeKey) -> Option<&'static str> {
    let (module, name) = match key {
        SemanticTypeKey::ExternalNominal {
            canonical,
            arguments,
        } if arguments.is_empty() => canonical.split_once("::")?,
        // A name that the Prelude or `with` itself provides has no binding.
        SemanticTypeKey::NamedGeneric { name, arguments } if arguments.is_empty() => {
            ("std/prelude", name.as_str())
        }
        _ => return None,
    };
    seseragi_project::standard_services()
        .find(|(owner, service)| *service == name && (*owner == module || module == "std/prelude"))
        .map(|(_, service)| service)
}

/// Whether `with` names a type that has no field name of its own. Only a
/// standard service has one (spec 5.4). A name without a binding is an implicit
/// standard service, or is reported as unresolved.
fn lacks_field_name(
    requirement: &SurfaceRequirement,
    resolved: &ResolvedModule,
    semantic_types: &SemanticTypeCatalog,
) -> bool {
    let SurfaceRequirement::Shorthand { span, .. } = requirement else {
        return false;
    };
    let is_bound = resolved.references_at(*span).any(|reference| {
        reference.namespace == SymbolNamespace::Type && reference.target.is_some()
    });
    if !is_bound {
        return false;
    }
    let key = semantic_types.key_from_type_ref(resolved, &requirement.type_ref());
    !matches!(key, SemanticTypeKey::Invalid) && standard_service_name(&key).is_none()
}

fn unqualified(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(_, member)| member)
}

fn lower_first(value: &str) -> String {
    seseragi_syntax::unicode::lowercase_first(value)
}

fn semantic_typed_type_from_type_ref(
    type_ref: &TypeRef,
    resolved: &ResolvedModule,
    semantic_types: &SemanticTypeCatalog,
) -> TypedType {
    semantic_types.expand_type_ref(resolved, type_ref)
}

fn standard_trait_method_callable(
    method: &crate::prelude::PreludeTraitMethod,
) -> TopLevelPureFunction {
    let trait_spec = crate::prelude::trait_by_name(method.trait_name)
        .expect("Prelude trait method owner must exist");
    let signature = crate::prelude::trait_method_signature(method);
    let mut constraints = vec![crate::TypedConstraint {
        name: trait_spec.name.to_owned(),
        arguments: trait_spec
            .type_parameters
            .iter()
            .map(|parameter| TypedType::Named {
                name: parameter.name.to_owned(),
                arguments: Vec::new(),
            })
            .collect(),
    }];
    constraints.extend(signature.constraints.clone());
    let mut constraint_identities = vec![Some(trait_spec.canonical.to_owned())];
    constraint_identities.extend(signature.constraints.iter().map(|constraint| {
        crate::prelude::trait_by_name(&constraint.name)
            .map(|required| required.canonical.to_owned())
    }));
    TopLevelPureFunction {
        symbol: method.canonical.to_owned(),
        trait_identity: Some(trait_spec.canonical.to_owned()),
        trait_method: Some(method.name.to_owned()),
        semantic_parameters: signature
            .parameters
            .iter()
            .map(|parameter| standard_scheme_value(parameter, &signature.type_parameters).key)
            .collect(),
        semantic_result: standard_scheme_value(&signature.result, &signature.type_parameters).key,
        type_parameters: signature.type_parameters,
        constraints,
        constraint_identities,
        parameters: signature.parameters,
        result: signature.result,
    }
}

/// Gives the builtin primitive types in a signature their owner when a type
/// parameter of the module reuses the name. A Prelude signature names its own
/// parameters and the builtin types alike, so its keys are filled in first.
fn own_scheme_primitives(
    callable: &mut TopLevelPureFunction,
    prelude: bool,
    reused: &BTreeMap<String, SymbolId>,
) {
    if prelude {
        let key = |type_ref| standard_scheme_value(type_ref, &callable.type_parameters).key;
        callable.semantic_parameters = callable.parameters.iter().map(key).collect();
        callable.semantic_result = key(&callable.result);
    }
    let types = callable.parameters.iter_mut().chain([&mut callable.result]);
    let keys = callable
        .semantic_parameters
        .iter_mut()
        .chain([&mut callable.semantic_result]);
    for (type_ref, key) in types.zip(keys) {
        super::surface_expr::own_primitives(type_ref, key, reused);
    }
    for constraint in &mut callable.constraints {
        for type_ref in &mut constraint.arguments {
            let mut key = standard_scheme_value(type_ref, &callable.type_parameters).key;
            super::surface_expr::own_primitives(type_ref, &mut key, reused);
        }
    }
}

fn standard_scheme_value(
    type_ref: &TypedType,
    parameters: &[seseragi_syntax::TypeParameter],
) -> SemanticValueType {
    let child = |value: &TypedType| standard_scheme_value(value, parameters);
    let key = match type_ref {
        TypedType::Named { name, arguments }
            if parameters.iter().any(|parameter| parameter.name == *name) =>
        {
            if arguments.is_empty() {
                SemanticTypeKey::SchemeParameter(name.clone())
            } else {
                SemanticTypeKey::Application {
                    constructor: Box::new(SemanticValueType {
                        type_ref: named_type(name),
                        key: SemanticTypeKey::SchemeParameter(name.clone()),
                    }),
                    arguments: arguments.iter().map(child).collect(),
                }
            }
        }
        TypedType::Named { name, arguments } if !arguments.is_empty() => {
            SemanticTypeKey::NamedGeneric {
                name: name.clone(),
                arguments: arguments.iter().map(child).collect(),
            }
        }
        TypedType::ExternalNamed {
            canonical,
            arguments,
            ..
        } => SemanticTypeKey::ExternalNominal {
            canonical: canonical.clone(),
            arguments: arguments.iter().map(child).collect(),
        },
        TypedType::Function { parameter, result } => SemanticTypeKey::Function {
            parameter: Box::new(child(parameter)),
            result: Box::new(child(result)),
        },
        TypedType::Tuple { elements } => {
            SemanticTypeKey::Tuple(elements.iter().map(|value| child(value).key).collect())
        }
        TypedType::Record { fields, .. } => SemanticTypeKey::Record(
            fields
                .iter()
                .map(|field| (field.name.clone(), child(&field.type_ref)))
                .collect(),
        ),
        TypedType::Hole => SemanticTypeKey::Invalid,
        _ => SemanticTypeKey::Other,
    };
    SemanticValueType {
        type_ref: type_ref.clone(),
        key,
    }
}

fn standard_trait_operator_callable(
    operator: &seseragi_syntax::StandardTraitOperator,
) -> TopLevelPureFunction {
    let method = crate::prelude::trait_method(operator.trait_name, operator.method_name)
        .expect("standard trait operator method must exist in Prelude");
    let mut callable = standard_trait_method_callable(method);
    let method_parameters = std::mem::take(&mut callable.parameters);
    let method_semantic_parameters = std::mem::take(&mut callable.semantic_parameters);
    assert_eq!(
        method_parameters.len(),
        operator.method_operand_sources.len()
    );
    let mut source_parameters = [None, None];
    let mut source_semantic_parameters = [None, None];
    for (method_index, source_index) in operator.method_operand_sources.into_iter().enumerate() {
        source_parameters[source_index] = Some(method_parameters[method_index].clone());
        source_semantic_parameters[source_index] =
            Some(method_semantic_parameters[method_index].clone());
    }
    callable.symbol = operator.spelling.to_owned();
    callable.parameters = source_parameters
        .into_iter()
        .map(|parameter| parameter.expect("trait operator order must be a permutation"))
        .collect();
    callable.semantic_parameters = source_semantic_parameters
        .into_iter()
        .map(|parameter| parameter.expect("trait operator order must be a permutation"))
        .collect();
    callable
}

fn standard_cons_callable() -> TopLevelPureFunction {
    let element = named_type("A");
    let list = TypedType::Named {
        name: "List".to_owned(),
        arguments: vec![element.clone()],
    };
    let list_key = SemanticTypeKey::NamedGeneric {
        name: "List".to_owned(),
        arguments: vec![super::semantic_types::SemanticValueType {
            type_ref: element.clone(),
            key: SemanticTypeKey::SchemeParameter("A".to_owned()),
        }],
    };
    TopLevelPureFunction {
        symbol: "std/prelude:::".to_owned(),
        trait_identity: None,
        trait_method: None,
        type_parameters: vec![seseragi_syntax::TypeParameter::value("A")],
        constraints: vec![],
        constraint_identities: vec![],
        parameters: vec![element, list.clone()],
        semantic_parameters: vec![
            SemanticTypeKey::SchemeParameter("A".to_owned()),
            list_key.clone(),
        ],
        result: list,
        semantic_result: list_key,
    }
}

fn standard_reduce_callable() -> TopLevelPureFunction {
    let accumulator = TypedType::Named {
        name: "B".to_owned(),
        arguments: Vec::new(),
    };
    let element = TypedType::Named {
        name: "A".to_owned(),
        arguments: Vec::new(),
    };
    let collection = TypedType::Named {
        name: "C".to_owned(),
        arguments: Vec::new(),
    };
    TopLevelPureFunction {
        symbol: "std/prelude::reduce".to_owned(),
        trait_identity: None,
        trait_method: None,
        type_parameters: vec![
            seseragi_syntax::TypeParameter::value("C"),
            seseragi_syntax::TypeParameter::value("A"),
            seseragi_syntax::TypeParameter::value("B"),
        ],
        constraints: vec![crate::TypedConstraint {
            name: "Reducible".to_owned(),
            arguments: vec![collection.clone(), element.clone()],
        }],
        constraint_identities: vec![None],
        parameters: vec![
            accumulator.clone(),
            TypedType::Function {
                parameter: Box::new(accumulator.clone()),
                result: Box::new(TypedType::Function {
                    parameter: Box::new(element),
                    result: Box::new(accumulator.clone()),
                }),
            },
            collection,
        ],
        semantic_parameters: vec![SemanticTypeKey::Other; 3],
        result: accumulator,
        semantic_result: SemanticTypeKey::Other,
    }
}

fn standard_join_callable() -> TopLevelPureFunction {
    let collection = named_type("C");
    let string = named_type("String");
    TopLevelPureFunction {
        symbol: "std/prelude::join".to_owned(),
        trait_identity: None,
        trait_method: None,
        type_parameters: vec![seseragi_syntax::TypeParameter::value("C")],
        constraints: vec![crate::TypedConstraint {
            name: "Reducible".to_owned(),
            arguments: vec![collection.clone(), string.clone()],
        }],
        constraint_identities: vec![None],
        parameters: vec![string.clone(), collection],
        semantic_parameters: vec![SemanticTypeKey::Other; 2],
        result: string,
        semantic_result: SemanticTypeKey::Other,
    }
}

fn standard_sum_callable() -> TopLevelPureFunction {
    let collection = named_type("C");
    let element = named_type("A");
    TopLevelPureFunction {
        symbol: "std/prelude::sum".to_owned(),
        trait_identity: None,
        trait_method: None,
        type_parameters: vec![
            seseragi_syntax::TypeParameter::value("C"),
            seseragi_syntax::TypeParameter::value("A"),
        ],
        constraints: vec![
            crate::TypedConstraint {
                name: "Reducible".to_owned(),
                arguments: vec![collection.clone(), element.clone()],
            },
            crate::TypedConstraint {
                name: "Zero".to_owned(),
                arguments: vec![element.clone()],
            },
            crate::TypedConstraint {
                name: "Add".to_owned(),
                arguments: vec![element.clone(), element.clone(), element.clone()],
            },
        ],
        constraint_identities: vec![None; 3],
        parameters: vec![collection],
        semantic_parameters: vec![SemanticTypeKey::Other],
        result: element,
        semantic_result: SemanticTypeKey::Other,
    }
}

fn standard_product_callable() -> TopLevelPureFunction {
    let collection = named_type("C");
    let element = named_type("A");
    TopLevelPureFunction {
        symbol: "std/prelude::product".to_owned(),
        trait_identity: None,
        trait_method: None,
        type_parameters: vec![
            seseragi_syntax::TypeParameter::value("C"),
            seseragi_syntax::TypeParameter::value("A"),
        ],
        constraints: vec![
            crate::TypedConstraint {
                name: "Reducible".to_owned(),
                arguments: vec![collection.clone(), element.clone()],
            },
            crate::TypedConstraint {
                name: "One".to_owned(),
                arguments: vec![element.clone()],
            },
            crate::TypedConstraint {
                name: "Mul".to_owned(),
                arguments: vec![element.clone(), element.clone(), element.clone()],
            },
        ],
        constraint_identities: vec![None; 3],
        parameters: vec![collection],
        semantic_parameters: vec![SemanticTypeKey::Other],
        result: element,
        semantic_result: SemanticTypeKey::Other,
    }
}

fn standard_combine_callable() -> TopLevelPureFunction {
    let collection = named_type("C");
    let element = named_type("A");
    TopLevelPureFunction {
        symbol: "std/prelude::combine".to_owned(),
        trait_identity: None,
        trait_method: None,
        type_parameters: vec![
            seseragi_syntax::TypeParameter::value("C"),
            seseragi_syntax::TypeParameter::value("A"),
        ],
        constraints: vec![
            crate::TypedConstraint {
                name: "Reducible".to_owned(),
                arguments: vec![collection.clone(), element.clone()],
            },
            crate::TypedConstraint {
                name: "Monoid".to_owned(),
                arguments: vec![element.clone()],
            },
        ],
        constraint_identities: vec![None; 2],
        parameters: vec![collection],
        semantic_parameters: vec![SemanticTypeKey::Other],
        result: element,
        semantic_result: SemanticTypeKey::Other,
    }
}

fn standard_predicate_aggregate_callable(name: &str) -> TopLevelPureFunction {
    let collection = named_type("C");
    let element = named_type("A");
    let boolean = named_type("Bool");
    TopLevelPureFunction {
        symbol: format!("std/prelude::{name}"),
        trait_identity: None,
        trait_method: None,
        type_parameters: vec![
            seseragi_syntax::TypeParameter::value("C"),
            seseragi_syntax::TypeParameter::value("A"),
        ],
        constraints: vec![crate::TypedConstraint {
            name: "Iterable".to_owned(),
            arguments: vec![collection.clone(), element.clone()],
        }],
        constraint_identities: vec![None],
        parameters: vec![
            TypedType::Function {
                parameter: Box::new(element),
                result: Box::new(boolean.clone()),
            },
            collection,
        ],
        semantic_parameters: vec![SemanticTypeKey::Other; 2],
        result: boolean,
        semantic_result: SemanticTypeKey::Other,
    }
}

/// Spec 9.8: `succeed<R, E, A>: A -> Effect<R, E, A>` and
/// `fail<R, E, A>: E -> Effect<R, E, A>`. The expected type fixes `R` and the
/// unused side; without one, generic defaults make them `{}` and `Never`.
fn standard_effect_constructor_callable(canonical: &str) -> TopLevelPureFunction {
    let parameter = if canonical == "std/prelude::fail" {
        named_type("E")
    } else {
        named_type("A")
    };
    let result = named_type_with(
        "Effect",
        vec![named_type("R"), named_type("E"), named_type("A")],
    );
    TopLevelPureFunction {
        symbol: canonical.to_owned(),
        trait_identity: None,
        trait_method: None,
        type_parameters: vec![
            seseragi_syntax::TypeParameter::value("R"),
            seseragi_syntax::TypeParameter::value("E"),
            seseragi_syntax::TypeParameter::value("A"),
        ],
        constraints: Vec::new(),
        constraint_identities: Vec::new(),
        parameters: vec![parameter],
        semantic_parameters: vec![SemanticTypeKey::Other],
        result,
        semantic_result: SemanticTypeKey::Other,
    }
}

fn standard_for_each_callable() -> TopLevelPureFunction {
    let collection = named_type("C");
    let environment = named_type("R");
    let failure = named_type("E");
    let element = named_type("A");
    let effect = named_type_with("Effect", vec![environment, failure, named_type("Unit")]);
    TopLevelPureFunction {
        symbol: "std/prelude::forEach".to_owned(),
        trait_identity: None,
        trait_method: None,
        type_parameters: vec![
            seseragi_syntax::TypeParameter::value("C"),
            seseragi_syntax::TypeParameter::value("R"),
            seseragi_syntax::TypeParameter::value("E"),
            seseragi_syntax::TypeParameter::value("A"),
        ],
        constraints: vec![crate::TypedConstraint {
            name: "Iterable".to_owned(),
            arguments: vec![collection.clone(), element.clone()],
        }],
        constraint_identities: vec![None],
        parameters: vec![
            TypedType::Function {
                parameter: Box::new(element),
                result: Box::new(effect.clone()),
            },
            collection,
        ],
        semantic_parameters: vec![SemanticTypeKey::Other; 2],
        result: effect,
        semantic_result: SemanticTypeKey::Other,
    }
}

/// `todo : forall A. String -> A` (spec 9.1). It satisfies any expected type
/// so the rest of the module still type-checks; every reference is reported
/// as `SES-T0001`, so a module that uses it never builds.
fn standard_todo_callable() -> TopLevelPureFunction {
    let result = scheme_value("A");
    TopLevelPureFunction {
        symbol: "std/prelude::todo".to_owned(),
        trait_identity: None,
        trait_method: None,
        type_parameters: vec![seseragi_syntax::TypeParameter::value("A")],
        constraints: Vec::new(),
        constraint_identities: Vec::new(),
        parameters: vec![named_type("String")],
        semantic_parameters: vec![SemanticTypeKey::Other],
        semantic_result: result.key,
        result: result.type_ref,
    }
}

/// The function combinators of spec 9.1:
///
/// ```text
/// identity : forall A. A -> A
/// const    : forall A B. A -> B -> A
/// compose  : forall A B C. (B -> C) -> (A -> B) -> A -> C
/// flip     : forall A B C. (A -> B -> C) -> B -> A -> C
/// ```
///
/// Lowering expands each use into ordinary Core lets, calls and lambdas, so
/// no backend needs a runtime entry for them.
fn standard_combinator_callable(name: &str) -> Option<TopLevelPureFunction> {
    let function = |parameter: SemanticValueType, result: SemanticValueType| SemanticValueType {
        type_ref: TypedType::Function {
            parameter: Box::new(parameter.type_ref.clone()),
            result: Box::new(result.type_ref.clone()),
        },
        key: SemanticTypeKey::Function {
            parameter: Box::new(parameter),
            result: Box::new(result),
        },
    };
    let [a, b, c] = ["A", "B", "C"].map(scheme_value);
    let (type_parameters, parameters, result): (&[&str], Vec<SemanticValueType>, _) = match name {
        "identity" => (&["A"], vec![a.clone()], a),
        "const" => (&["A", "B"], vec![a.clone(), b], a),
        "compose" => (
            &["A", "B", "C"],
            vec![function(b.clone(), c.clone()), function(a.clone(), b), a],
            c,
        ),
        "flip" => (
            &["A", "B", "C"],
            vec![function(a.clone(), function(b.clone(), c.clone())), b, a],
            c,
        ),
        _ => return None,
    };
    Some(TopLevelPureFunction {
        symbol: format!("std/prelude::{name}"),
        trait_identity: None,
        trait_method: None,
        type_parameters: type_parameters
            .iter()
            .map(|name| seseragi_syntax::TypeParameter::value(*name))
            .collect(),
        constraints: Vec::new(),
        constraint_identities: Vec::new(),
        parameters: parameters
            .iter()
            .map(|parameter| parameter.type_ref.clone())
            .collect(),
        semantic_parameters: parameters
            .into_iter()
            .map(|parameter| parameter.key)
            .collect(),
        semantic_result: result.key,
        result: result.type_ref,
    })
}

fn standard_unfold_callable() -> TopLevelPureFunction {
    let state = named_type("S");
    let element = named_type("A");
    let maybe_step = named_type_with(
        "Maybe",
        vec![TypedType::Tuple {
            elements: vec![element.clone(), state.clone()],
        }],
    );
    let result = named_type_with("Iterator", vec![element.clone()]);
    let semantic_state = scheme_value("S");
    let semantic_element = scheme_value("A");
    let semantic_result = iterator_semantic(semantic_element);
    TopLevelPureFunction {
        symbol: "std/prelude::unfold".to_owned(),
        trait_identity: None,
        trait_method: None,
        type_parameters: vec![
            seseragi_syntax::TypeParameter::value("S"),
            seseragi_syntax::TypeParameter::value("A"),
        ],
        constraints: Vec::new(),
        constraint_identities: Vec::new(),
        parameters: vec![
            TypedType::Function {
                parameter: Box::new(state.clone()),
                result: Box::new(maybe_step),
            },
            state,
        ],
        semantic_parameters: vec![SemanticTypeKey::Other, semantic_state.key],
        semantic_result: semantic_result.key,
        result,
    }
}

fn standard_next_callable(
    resolved: &ResolvedModule,
    semantic_types: &SemanticTypeCatalog,
) -> TopLevelPureFunction {
    let mut callable = standard_next_reference_callable();
    let element = named_type("A");
    let iterator = named_type_with("Iterator", vec![element.clone()]);
    let semantic_element = scheme_value("A");
    let semantic_iterator = iterator_semantic(semantic_element.clone());
    let semantic_payload = SemanticValueType {
        type_ref: TypedType::Tuple {
            elements: vec![element.clone(), iterator.clone()],
        },
        key: SemanticTypeKey::Tuple(vec![
            semantic_element.key.clone(),
            semantic_iterator.key.clone(),
        ]),
    };
    let result = callable.result.clone();
    let semantic_result = prelude_adt_semantic(resolved, semantic_types, &result, semantic_payload);
    callable.semantic_parameters = vec![semantic_iterator.key];
    callable.semantic_result = semantic_result.key;
    callable
}

fn standard_next_reference_callable() -> TopLevelPureFunction {
    let element = named_type("A");
    let iterator = named_type_with("Iterator", vec![element.clone()]);
    TopLevelPureFunction {
        symbol: "std/prelude::next".to_owned(),
        trait_identity: None,
        trait_method: None,
        type_parameters: vec![seseragi_syntax::TypeParameter::value("A")],
        constraints: Vec::new(),
        constraint_identities: Vec::new(),
        parameters: vec![iterator.clone()],
        semantic_parameters: vec![SemanticTypeKey::Other],
        semantic_result: SemanticTypeKey::Other,
        result: named_type_with(
            "Maybe",
            vec![TypedType::Tuple {
                elements: vec![element, iterator],
            }],
        ),
    }
}

/// The conversions between a nullish boundary type and `Maybe` (spec 7.8).
fn standard_js_conversion_callable(
    canonical: &str,
    resolved: &ResolvedModule,
    semantic_types: &SemanticTypeCatalog,
) -> Option<TopLevelPureFunction> {
    let element = scheme_value("A");
    // The same key the boundary type gets when a foreign declaration spells
    // it, so a foreign value passes without conversion.
    let boundary = |name: &str, argument: SemanticValueType| SemanticValueType {
        type_ref: named_type_with(name, vec![argument.type_ref.clone()]),
        key: SemanticTypeKey::NamedGeneric {
            name: name.to_owned(),
            arguments: vec![argument],
        },
    };
    let maybe = prelude_adt_semantic(
        resolved,
        semantic_types,
        &named_type_with("Maybe", vec![element.type_ref.clone()]),
        element.clone(),
    );
    let null_or = boundary("Js.NullOr", element.clone());
    let (parameter, result) = match canonical {
        "std/prelude::Js.nullableToMaybe" => (boundary("Js.UndefinedOr", null_or), maybe),
        "std/prelude::Js.nullOrToMaybe" => (null_or, maybe),
        "std/prelude::Js.undefinedOrToMaybe" => (boundary("Js.UndefinedOr", element), maybe),
        "std/prelude::Js.maybeToNullOr" => (maybe, null_or),
        "std/prelude::Js.maybeToUndefinedOr" => (maybe, boundary("Js.UndefinedOr", element)),
        _ => return None,
    };
    Some(TopLevelPureFunction {
        symbol: canonical.to_owned(),
        trait_identity: None,
        trait_method: None,
        type_parameters: vec![seseragi_syntax::TypeParameter::value("A")],
        constraints: Vec::new(),
        constraint_identities: Vec::new(),
        parameters: vec![parameter.type_ref],
        semantic_parameters: vec![parameter.key],
        semantic_result: result.key,
        result: result.type_ref,
    })
}

pub(crate) fn standard_reference_callables() -> Vec<(&'static str, TopLevelPureFunction)> {
    let mut callables = crate::prelude::TRAIT_METHODS
        .iter()
        .map(|method| (method.name, standard_trait_method_callable(method)))
        .collect::<Vec<_>>();
    callables.extend(
        crate::prelude::PURE_FUNCTION_NAMES
            .iter()
            .filter_map(|name| {
                let callable = match *name {
                    "reduce" => standard_reduce_callable(),
                    "join" => standard_join_callable(),
                    "sum" => standard_sum_callable(),
                    "product" => standard_product_callable(),
                    "combine" => standard_combine_callable(),
                    "any" | "all" => standard_predicate_aggregate_callable(name),
                    "forEach" => standard_for_each_callable(),
                    "unfold" => standard_unfold_callable(),
                    "todo" => standard_todo_callable(),
                    "identity" | "const" | "compose" | "flip" => {
                        standard_combinator_callable(name)?
                    }
                    "next" => standard_next_reference_callable(),
                    _ => return None,
                };
                Some((*name, callable))
            }),
    );
    callables
}

fn named_type(name: &str) -> TypedType {
    named_type_with(name, Vec::new())
}

fn named_type_with(name: &str, arguments: Vec<TypedType>) -> TypedType {
    TypedType::Named {
        name: name.to_owned(),
        arguments,
    }
}

fn scheme_value(name: &str) -> SemanticValueType {
    SemanticValueType {
        type_ref: named_type(name),
        key: SemanticTypeKey::SchemeParameter(name.to_owned()),
    }
}

fn iterator_semantic(element: SemanticValueType) -> SemanticValueType {
    SemanticValueType {
        type_ref: named_type_with("Iterator", vec![element.type_ref.clone()]),
        key: SemanticTypeKey::ExternalNominal {
            canonical: "std/prelude::Iterator".to_owned(),
            arguments: vec![element],
        },
    }
}

fn prelude_adt_semantic(
    resolved: &ResolvedModule,
    semantic_types: &SemanticTypeCatalog,
    type_ref: &TypedType,
    argument: SemanticValueType,
) -> SemanticValueType {
    let SemanticTypeKey::Adt { owner, .. } = semantic_types.key_from_typed_type(resolved, type_ref)
    else {
        return SemanticValueType {
            type_ref: type_ref.clone(),
            key: SemanticTypeKey::Other,
        };
    };
    SemanticValueType {
        type_ref: type_ref.clone(),
        key: SemanticTypeKey::Adt {
            owner,
            arguments: vec![argument],
        },
    }
}

fn collect_local_trait_methods(
    resolved: &ResolvedModule,
    semantic_types: &SemanticTypeCatalog,
    callables: &mut BTreeMap<SymbolId, TopLevelPureFunction>,
) {
    for declaration in &resolved.declarations {
        let SurfaceDecl::Trait {
            name,
            name_span,
            type_parameters,
            methods,
            ..
        } = declaration
        else {
            continue;
        };
        let Some(trait_identity) = resolved.symbols.iter().find_map(|symbol| {
            (symbol.kind == SymbolKind::Trait && symbol.origin == *name_span)
                .then(|| symbol.canonical.clone())
                .flatten()
        }) else {
            continue;
        };
        for method in methods {
            let Some(symbol) = resolved
                .symbols_at(method.name_span)
                .find(|symbol| symbol.kind == SymbolKind::TraitMethod)
            else {
                continue;
            };
            let Some(canonical) = symbol.canonical.clone() else {
                continue;
            };
            let mut callable_type_parameters = type_parameters.clone();
            callable_type_parameters.extend(method.type_parameters.clone());
            let mut constraints = vec![crate::TypedConstraint {
                name: name.clone(),
                arguments: type_parameters
                    .iter()
                    .map(|parameter| TypedType::Named {
                        name: parameter.name.clone(),
                        arguments: Vec::new(),
                    })
                    .collect(),
            }];
            constraints.extend(method.constraints.iter().map(|constraint| {
                crate::TypedConstraint {
                    name: constraint.name.clone(),
                    arguments: constraint
                        .arguments
                        .iter()
                        .map(|argument| {
                            semantic_typed_type_from_type_ref(argument, resolved, semantic_types)
                        })
                        .collect(),
                }
            }));
            let mut constraint_identities = vec![Some(trait_identity.clone())];
            constraint_identities.extend(
                method
                    .constraints
                    .iter()
                    .map(|constraint| constraint_identity(resolved, constraint.name_span)),
            );
            // The omitted source parameter is one anonymous Prelude Unit.
            // Its owner belongs to the declaration, independently of the
            // method's binders or the scope that later instantiates it.
            // Re-resolving a Named Unit in a caller can capture its binder.
            let (parameters, semantic_parameters) = if method.parameters.is_empty() {
                let unit = canonical_unit_value_type();
                (vec![unit.type_ref], vec![unit.key])
            } else {
                (
                    method
                        .parameters
                        .iter()
                        .map(|parameter| {
                            semantic_typed_type_from_type_ref(
                                &parameter.type_ref,
                                resolved,
                                semantic_types,
                            )
                        })
                        .collect(),
                    method
                        .parameters
                        .iter()
                        .map(|parameter| {
                            semantic_types.key_from_type_ref(resolved, &parameter.type_ref)
                        })
                        .collect(),
                )
            };
            callables.insert(
                symbol.id,
                TopLevelPureFunction {
                    symbol: canonical,
                    trait_identity: Some(trait_identity.clone()),
                    trait_method: Some(method.name.clone()),
                    type_parameters: callable_type_parameters,
                    constraints,
                    constraint_identities,
                    parameters,
                    semantic_parameters,
                    result: semantic_typed_type_from_type_ref(
                        &method.return_type,
                        resolved,
                        semantic_types,
                    ),
                    semantic_result: semantic_types
                        .key_from_type_ref(resolved, &method.return_type),
                },
            );
        }
    }
}

fn constraint_identity(resolved: &ResolvedModule, origin: ByteSpan) -> Option<String> {
    let target = resolved
        .references_at(origin)
        .find(|reference| reference.namespace == SymbolNamespace::Trait)?
        .target?;
    resolved.symbol(target)?.canonical.clone()
}

fn collect_semantic_value_types(
    resolved: &ResolvedModule,
    semantic_types: &SemanticTypeCatalog,
) -> BTreeMap<SymbolId, SemanticTypeKey> {
    let mut values = BTreeMap::new();
    for declaration in &resolved.declarations {
        match declaration {
            SurfaceDecl::Let { .. } => {}
            SurfaceDecl::Fn {
                parameters,
                name_span,
                return_type,
                ..
            } => {
                for parameter in parameters {
                    if let Some(symbol) = resolved
                        .symbols_at(parameter.name_span)
                        .find(|symbol| symbol.kind == SymbolKind::Parameter)
                    {
                        values.insert(
                            symbol.id,
                            semantic_types.key_from_type_ref(resolved, &parameter.type_ref),
                        );
                    }
                }
                if let Some(symbol) = resolved
                    .symbols_at(*name_span)
                    .find(|symbol| symbol.kind == SymbolKind::Function)
                {
                    values.insert(
                        symbol.id,
                        semantic_types.key_from_type_ref(resolved, return_type),
                    );
                }
            }
            SurfaceDecl::EffectFn { parameters, .. } => {
                for parameter in parameters {
                    if let Some(symbol) = resolved
                        .symbols_at(parameter.name_span)
                        .find(|symbol| symbol.kind == SymbolKind::Parameter)
                    {
                        values.insert(
                            symbol.id,
                            semantic_types.key_from_type_ref(resolved, &parameter.type_ref),
                        );
                    }
                }
            }
            SurfaceDecl::Trait { methods, .. } | SurfaceDecl::Instance { methods, .. } => {
                for method in methods {
                    for parameter in &method.parameters {
                        if let Some(symbol) = resolved
                            .symbols_at(parameter.name_span)
                            .find(|symbol| symbol.kind == SymbolKind::Parameter)
                        {
                            values.insert(
                                symbol.id,
                                semantic_types.key_from_type_ref(resolved, &parameter.type_ref),
                            );
                        }
                    }
                }
            }
            SurfaceDecl::Impl { members, .. } => {
                for member in members {
                    let SurfaceImplMember::Method { method, .. } = member else {
                        continue;
                    };
                    for parameter in &method.parameters {
                        if let Some(symbol) = resolved
                            .symbols_at(parameter.name_span)
                            .find(|symbol| symbol.kind == SymbolKind::Parameter)
                        {
                            values.insert(
                                symbol.id,
                                semantic_types.key_from_type_ref(resolved, &parameter.type_ref),
                            );
                        }
                    }
                }
            }
            _ => {}
        }
    }
    for (constructor, signature) in semantic_types.constructor_signatures() {
        values.insert(constructor, signature.result.key);
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    fn let_symbol(resolved: &ResolvedModule, name: &str) -> SymbolId {
        resolved
            .symbols
            .iter()
            .find(|symbol| symbol.kind == SymbolKind::Let && symbol.spelling == name)
            .unwrap_or_else(|| panic!("missing let symbol {name}"))
            .id
    }

    #[test]
    fn includes_generic_constrained_and_higher_order_functions() {
        let resolved = crate::resolve_module(
            "artifact/functions/main.ssrg",
            "fn identity<A> value: A -> A = value\nfn constrained<A> value: A -> A\nwhere Eq<A> = value\nfn apply f: (Int -> Int) -> value: Int -> Int = f value\n",
        );

        let semantic_types = SemanticTypeCatalog::new(
            &resolved,
            crate::diagnostics::TypeArityMismatches::collect(&resolved),
        );
        let callables = collect_callables(&resolved, &semantic_types, &BTreeMap::new());
        assert_eq!(callables.len(), 3);
        assert!(callables
            .values()
            .any(|callable| callable.symbol == "artifact/functions::identity"
                && callable.type_parameters == ["A"]));
        assert!(callables
            .values()
            .any(|callable| callable.symbol == "artifact/functions::apply"
                && callable.parameters.len() == 2));
        assert!(callables.values().any(|callable| {
            callable.symbol == "artifact/functions::constrained"
                && matches!(callable.constraints.as_slice(), [constraint]
                    if constraint.name == "Eq")
        }));
    }

    #[test]
    fn infers_closed_generic_call_results_for_top_level_value_references() {
        let resolved = crate::resolve_module(
            "artifact/top-level-call-inference/main.ssrg",
            "fn wrap<A> value: A -> Maybe<A> = Just value\n\
             fn duplicate<A> first: A -> second: A -> (A, A) = (first, second)\n\
             let wrapped = wrap 42\n\
             let duplicated = duplicate 20 22\n",
        );
        let resolution = TypedResolution::new(&resolved);

        assert_eq!(
            resolution.top_level_value_type(let_symbol(&resolved, "wrapped")),
            Some(&TypedType::Named {
                name: "Maybe".to_owned(),
                arguments: vec![TypedType::Named {
                    name: "Int".to_owned(),
                    arguments: Vec::new(),
                }],
            })
        );
        assert_eq!(
            resolution.top_level_value_type(let_symbol(&resolved, "duplicated")),
            Some(&TypedType::Tuple {
                elements: vec![
                    TypedType::Named {
                        name: "Int".to_owned(),
                        arguments: Vec::new(),
                    },
                    TypedType::Named {
                        name: "Int".to_owned(),
                        arguments: Vec::new(),
                    },
                ],
            })
        );
    }

    #[test]
    fn does_not_publish_an_unresolved_generic_call_result_as_concrete() {
        let resolved = crate::resolve_module(
            "artifact/unresolved-top-level-call/main.ssrg",
            "fn unresolved<A> unit: Unit -> A = unit\nlet value = unresolved ()\n",
        );
        let resolution = TypedResolution::new(&resolved);

        assert_eq!(
            resolution.top_level_value_type(let_symbol(&resolved, "value")),
            None
        );
    }
}
