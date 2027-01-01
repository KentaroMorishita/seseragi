use crate::{
    SymbolId, SymbolKind, SymbolNamespace, TypedConstraint, TypedExpr, TypedParameter,
    TypedTemplatePart, TypedType,
};
use seseragi_syntax::{
    decode_string_literal, standard_operator, standard_trait_operator, ByteSpan, StandardOperator,
    StandardOperatorKind, SurfaceExpr, SurfaceTemplatePart,
};
use std::collections::BTreeMap;

use super::functions::TopLevelPureFunction;
use super::pure_issues::{
    ArrayIssue, ConditionalIssue, MatchIssue, MonadDoIssue, PureCallIssue, RangeIssue, RecordIssue,
};
use super::semantic_types::{SemanticTypeCatalog, SemanticTypeKey, SemanticValueType};
use super::TypedResolution;

pub(crate) mod application;
mod array;
mod binary;
pub(crate) mod block;
mod comprehension;
pub(crate) mod conditional;
mod cons;
mod declared_type;
pub(crate) mod do_binding;
pub(crate) mod effectful_for;
mod expected;
mod fallback;
mod hidden_fields;
pub(super) mod instantiation;
pub(crate) mod lambda;
pub(crate) mod let_inference;
pub(crate) mod match_expression;
pub(crate) mod monad_do;
mod open_branch;
pub(crate) use open_branch::missing_instance_of;
pub(super) mod pattern;
mod record;
mod recursion;
mod retyped;
mod scope;
pub(crate) use retyped::Reader;
mod signal;
mod struct_value;
mod tuple;

pub(crate) struct PureExpressionContext<'a> {
    inferred_callables: scope::ScopedCallables,
    recursive_groups: Vec<recursion::RecursiveContext>,
    lexical_type_parameters: BTreeMap<String, SymbolId>,
    parameters: scope::ScopedMap<SemanticValueType>,
    evidence_parameters: Vec<super::call_evidence::ScopedCallEvidence>,
    deferred_let_evidence: bool,
    generalized_value_origin: Option<ByteSpan>,
    deferred_method_value: bool,
    resolution: &'a TypedResolution<'a>,
    expected: Option<SemanticValueType>,
    /// Whether later arguments of a generic call may still change `expected`.
    expected_may_change: bool,
    /// The type that the declaration of a parameter gives, with holes for what
    /// its type parameters leave open. No other argument changes the rest.
    declared: Option<std::rc::Rc<crate::TypedType>>,
    /// Shared by the expressions inside one comparison or `do` block.
    retyped: Option<retyped::RetypedExpressions>,
}

impl<'a> PureExpressionContext<'a> {
    pub(crate) fn new(parameters: &[TypedParameter], resolution: &'a TypedResolution<'a>) -> Self {
        let parameters = resolution.parameter_types(parameters);
        resolution.record_receiver_bindings(&parameters);
        let mut names = scope::ScopedMap::default();
        names.extend(parameters);
        Self {
            inferred_callables: Default::default(),
            recursive_groups: Vec::new(),
            lexical_type_parameters: BTreeMap::new(),
            parameters: names,
            evidence_parameters: Vec::new(),
            deferred_let_evidence: false,
            generalized_value_origin: None,
            deferred_method_value: false,
            resolution,
            expected: None,
            expected_may_change: false,
            declared: None,
            retyped: None,
        }
    }

    pub(crate) fn with_expected(&self, expected: Option<SemanticValueType>) -> Self {
        Self {
            parameters: self.parameters.clone(),
            inferred_callables: self.inferred_callables.clone(),
            recursive_groups: self.recursive_groups.clone(),
            lexical_type_parameters: self.lexical_type_parameters.clone(),
            evidence_parameters: self.evidence_parameters.clone(),
            deferred_let_evidence: self.deferred_let_evidence,
            generalized_value_origin: self.generalized_value_origin,
            deferred_method_value: self.deferred_method_value,
            resolution: self.resolution,
            expected,
            expected_may_change: false,
            declared: None,
            retyped: self.retyped.clone(),
        }
    }

    /// For the branches of an expression, which share its expected type.
    pub(super) fn with_branch_expected(&self, expected: Option<SemanticValueType>) -> Self {
        Self {
            expected_may_change: self.expected_may_change,
            declared: self.declared.clone(),
            ..self.with_expected(expected)
        }
    }

    /// For the result of a block that `block` types.
    pub(super) fn with_result_expected(&self, block: &Self) -> Self {
        Self {
            expected_may_change: block.expected_may_change,
            declared: block.declared.clone(),
            ..self.with_expected(block.expected().cloned())
        }
    }

    /// For an argument whose parameter type another argument may still change.
    pub(super) fn with_open_expected(&self, expected: Option<SemanticValueType>) -> Self {
        Self {
            expected_may_change: true,
            ..self.with_expected(expected)
        }
    }

    pub(super) fn with_declared(mut self, declared: Option<crate::TypedType>) -> Self {
        self.declared = declared.map(std::rc::Rc::new);
        self
    }

    /// Lets the expressions typed in this context share their analyses.
    pub(super) fn with_shared_analyses(mut self) -> Self {
        self.retyped.get_or_insert_default();
        self
    }

    pub(super) fn without_expected(&self) -> Self {
        self.with_expected(None)
    }

    pub(super) fn with_lexical_scope(&self, span: ByteSpan) -> Self {
        let mut context = self.with_expected(self.expected.clone());
        context.lexical_type_parameters =
            super::semantic_types::lexical_type_parameters(self.resolution.resolved(), span);
        context
    }

    pub(super) fn available_method_parameter(
        &self,
        selected: &crate::TypedCallEvidence,
        trait_identity: &str,
    ) -> bool {
        let crate::TypedInstanceEvidence::Parameter { index } = selected.evidence else {
            return false;
        };
        if self.deferred_let_evidence {
            return self.deferred_method_value
                && self.evidence_parameters.iter().any(|parameter| {
                    parameter.deferred_parameter_matches(
                        index,
                        trait_identity,
                        &selected.constraint,
                    )
                });
        }
        let arguments = selected
            .constraint
            .arguments
            .iter()
            .map(|ty| self.semantic_value_from_typed_type(ty))
            .collect::<Vec<_>>();
        self.evidence_parameters.iter().any(|parameter| {
            parameter.available_parameter_matches(index, trait_identity, &arguments)
        })
    }

    pub(super) fn expected(&self) -> Option<&SemanticValueType> {
        self.expected.as_ref()
    }

    pub(super) fn target(&self, origin: ByteSpan) -> Option<SymbolId> {
        self.resolution.target(origin, SymbolNamespace::Value)
    }

    pub(super) fn type_target(&self, origin: ByteSpan) -> Option<SymbolId> {
        self.resolution.target(origin, SymbolNamespace::Type)
    }

    pub(super) fn callable_candidates(&self, origin: ByteSpan) -> Vec<TopLevelPureFunction> {
        self.resolution
            .candidates(origin, SymbolNamespace::Value)
            .iter()
            .filter_map(|candidate| self.callable(*candidate).cloned())
            .collect()
    }

    pub(super) fn operator_target(&self, origin: ByteSpan) -> Option<SymbolId> {
        self.resolution.target(origin, SymbolNamespace::Operator)
    }

    pub(super) fn unproved_trait_operator(&self, origin: ByteSpan) -> bool {
        let Some(operator) = self
            .operator_target(origin)
            .and_then(|target| self.resolution.symbol(target))
            .and_then(|symbol| standard_trait_operator(&symbol.spelling))
        else {
            return false;
        };
        self.trait_identity(operator.trait_name)
            .is_none_or(|identity| {
                !super::instances::has_trait_operator_contract(
                    self.resolution.resolved(),
                    &identity,
                    operator,
                )
            })
    }

    pub(super) fn trait_operator_method(
        &self,
        origin: ByteSpan,
    ) -> Option<(
        &'static seseragi_syntax::StandardTraitOperator,
        TopLevelPureFunction,
    )> {
        let operator = self
            .operator_target(origin)
            .and_then(|target| self.resolution.symbol(target))
            .and_then(|symbol| standard_trait_operator(&symbol.spelling))?;
        let identity = self.trait_identity(operator.trait_name)?;
        let callable = self
            .resolution
            .trait_method_callable(&identity, operator.method_name)?;
        Some((operator, callable.clone()))
    }

    pub(super) fn binding_symbol(&self, origin: ByteSpan) -> Option<SymbolId> {
        self.resolution
            .declaration_symbol(origin, SymbolKind::PatternBinding)
            .or_else(|| self.resolution.declaration_symbol(origin, SymbolKind::Let))
            .map(|symbol| symbol.id)
    }

    pub(super) fn binding_resolution_failed(&self, origin: ByteSpan) -> bool {
        self.resolution
            .resolved()
            .issues
            .iter()
            .any(|issue| issue.primary == origin)
    }

    pub(super) fn lambda_parameter_symbol(&self, origin: ByteSpan) -> Option<SymbolId> {
        self.resolution
            .declaration_symbol(origin, SymbolKind::Parameter)
            .map(|symbol| symbol.id)
    }

    pub(super) fn declaration_symbol(
        &self,
        origin: ByteSpan,
        kind: SymbolKind,
    ) -> Option<SymbolId> {
        self.resolution
            .declaration_symbol(origin, kind)
            .map(|symbol| symbol.id)
    }

    pub(super) fn parameter_locals(
        &self,
        parameters: &[TypedParameter],
    ) -> BTreeMap<SymbolId, SemanticValueType> {
        self.resolution.parameter_types(parameters)
    }

    pub(super) fn callable(&self, target: SymbolId) -> Option<&TopLevelPureFunction> {
        self.inferred_callables
            .get(&target)
            .or_else(|| self.resolution.callable(target))
    }

    pub(super) fn inherent_method(
        &self,
        receiver: &SemanticTypeKey,
        name: &str,
    ) -> Option<TopLevelPureFunction> {
        self.resolution.inherent_method(receiver, name).cloned()
    }

    pub(super) fn inherent_method_by_owner(
        &self,
        owner: SymbolId,
        name: &str,
    ) -> Option<TopLevelPureFunction> {
        self.resolution
            .inherent_method_by_owner(owner, name)
            .cloned()
    }

    pub(super) fn callable_value(&self, target: SymbolId) -> Option<TopLevelPureFunction> {
        if let Some(callable) = self.callable(target) {
            let mut callable = callable.clone();
            if let Some(local) = self.parameters.get(&target) {
                let mut result = local.clone();
                for _ in &callable.parameters {
                    if let Some((_, next)) = result.function_parts() {
                        result = next;
                    }
                }
                // Local callable values already carry checked owner and scheme
                // identities. Project their result through source arity before
                // hydration; resolving its display type again loses quantified
                // slots and can capture a same-named nominal declaration.
                let result = self.hydrate_semantic_value(result);
                callable.result = result.type_ref;
                callable.semantic_result = result.key;
            }
            if let Some(trait_name) = self
                .resolution
                .symbol(target)
                .filter(|symbol| symbol.namespace == SymbolNamespace::Operator)
                .and_then(|symbol| {
                    standard_trait_operator(&symbol.spelling)
                        .map(|operator| operator.trait_name)
                        .or_else(|| {
                            standard_operator(&symbol.spelling).map(|operator| operator.trait_name)
                        })
                })
            {
                let identity = self.trait_identity(trait_name);
                callable.trait_identity = identity.clone();
                if let Some(primary) = callable.constraint_identities.first_mut() {
                    *primary = identity;
                }
            }
            return Some(callable);
        }
        let value = self.parameters.get(&target).cloned().or_else(|| {
            self.resolution
                .top_level_value_type(target)
                .map(|type_ref| self.resolution.semantic_value_from_typed_type(type_ref))
        })?;
        let symbol = self.resolution.symbol(target)?;
        let mut type_ref = &value.type_ref;
        let mut parameters = Vec::new();
        while let TypedType::Function { parameter, result } = type_ref {
            parameters.push(parameter.as_ref().clone());
            type_ref = result;
        }
        if parameters.is_empty() {
            return None;
        }
        Some(TopLevelPureFunction {
            // A monomorphic imported function value is not in the callable
            // scheme table. Preserve its resolved identity here just as for
            // a bare imported value; spelling loses namespace/rename context.
            symbol: if symbol.kind == SymbolKind::Imported {
                symbol
                    .canonical
                    .clone()
                    .unwrap_or_else(|| symbol.spelling.clone())
            } else {
                symbol.spelling.clone()
            },
            trait_identity: None,
            trait_method: None,
            type_parameters: Vec::new(),
            constraints: Vec::new(),
            constraint_identities: Vec::new(),
            semantic_parameters: parameters
                .iter()
                .map(|parameter| self.semantic_value_from_typed_type(parameter).key)
                .collect(),
            parameters,
            result: type_ref.clone(),
            semantic_result: self.semantic_value_from_typed_type(type_ref).key,
        })
    }

    pub(super) fn resolved(&self) -> &crate::ResolvedModule {
        self.resolution.resolved()
    }

    pub(super) fn semantic_types(&self) -> &SemanticTypeCatalog {
        self.resolution.semantic_types()
    }

    pub(super) fn semantic_value_from_typed_type(&self, type_ref: &TypedType) -> SemanticValueType {
        if self.lexical_type_parameters.is_empty() {
            return self.resolution.semantic_value_from_typed_type(type_ref);
        }
        self.semantic_types().value_with_type_parameters(
            self.resolution.resolved(),
            type_ref.clone(),
            &self.lexical_type_parameters,
        )
    }

    pub(super) fn hydrate_semantic_value(&self, value: SemanticValueType) -> SemanticValueType {
        if let (TypedType::Function { .. }, SemanticTypeKey::Function { .. }) =
            (&value.type_ref, &value.key)
        {
            let (parameter, result) = value.function_parts().expect("matched function type");
            return SemanticValueType::function(
                self.hydrate_semantic_value(parameter),
                self.hydrate_semantic_value(result),
            );
        }
        // Where a type parameter reuses a primitive name, a builtin type has its
        // owner. A bare name is then the type parameter in scope.
        if let (TypedType::Named { name, arguments }, SemanticTypeKey::Other) =
            (&value.type_ref, &value.key)
        {
            if arguments.is_empty()
                && self.lexical_type_parameters.contains_key(name)
                && self
                    .resolution
                    .primitive_named_parameters()
                    .contains_key(name)
            {
                return self.semantic_value_from_typed_type(&value.type_ref);
            }
        }
        // Other + the intrinsic Unit type is a previously checked primitive,
        // not an unresolved source name. Make that identity explicit before
        // crossing a lexical binder with the same spelling.
        if self.lexical_type_parameters.contains_key("Unit")
            && intrinsic_type_is(&value.type_ref, &value.key, "Unit")
        {
            return super::resolution::canonical_unit_value_type();
        }
        // A method-local binder may require the explicit Prelude Unit owner
        // in its declaration. At a use outside that binder, project this
        // proven identity to the caller's checked intrinsic representation.
        // A nominal owner or lexical type parameter cannot prove this case.
        if !self.lexical_type_parameters.contains_key("Unit")
            // A generalized initializer has not introduced its own binder
            // frame yet. Keep the canonical owner through nested function
            // hydration so a quantified parameter named Unit cannot capture
            // the callable's separate anonymous source argument.
            && self.generalized_value_origin.is_none()
            && matches!(&value.type_ref,
                TypedType::ExternalNamed { canonical, arguments, .. }
                    if canonical == "std/prelude::Unit" && arguments.is_empty())
            && matches!(&value.key,
                SemanticTypeKey::ExternalNominal { canonical, arguments }
                    if canonical == "std/prelude::Unit" && arguments.is_empty())
        {
            return self.resolution.implicit_unit_value();
        }
        // A resolved primitive identity is already complete. Re-reading its
        // display name in this lexical scope can capture an unrelated nominal
        // declaration; annotated nominal values have their own non-Other key.
        if ["Unit", "Bool", "Int", "Float", "Char", "String"]
            .iter()
            .any(|name| intrinsic_type_is(&value.type_ref, &value.key, name))
        {
            return value;
        }
        let mut hydrated = self.semantic_value_from_typed_type(&value.type_ref);
        // Imported signatures and partially instantiated constructors can have
        // weak keys. Keep the existing owner-recovery rule, then reconcile
        // their children without recapturing proven primitive identities.
        let mut recovered_key = if hydrated.key != SemanticTypeKey::Other
            && (!matches!(hydrated.key, SemanticTypeKey::NamedGeneric { .. })
                || matches!(
                    value.key,
                    SemanticTypeKey::Other | SemanticTypeKey::NamedGeneric { .. }
                )) {
            hydrated.key.clone()
        } else {
            value.key.clone()
        };
        if let (
            SemanticTypeKey::NamedGeneric { name, .. },
            SemanticTypeKey::Adt { owner, .. } | SemanticTypeKey::Struct { owner, .. },
        ) = (&value.key, &hydrated.key)
        {
            let is_prelude_sum_owner =
                self.resolution
                    .resolved()
                    .symbol(*owner)
                    .is_some_and(|symbol| {
                        crate::prelude::SUM_TYPES.iter().any(|sum| {
                            sum.name == name && symbol.canonical.as_deref() == Some(sum.canonical)
                        })
                    });
            if crate::prelude::is_standalone_symbol(SymbolNamespace::Type, name)
                && crate::prelude::type_constructor_arity(name) != Some(0)
                && !is_prelude_sum_owner
            {
                // Builtin collection/constructor identities cannot be captured
                // by a local nominal declaration. Prelude sum keys may still
                // be upgraded to their verified canonical ADT owner.
                recovered_key = value.key.clone();
            }
        }
        let reconcile = |previous: &SemanticValueType, type_ref: &TypedType| {
            if previous.type_ref != *type_ref
                && matches!(
                    previous.key,
                    SemanticTypeKey::Other
                        | SemanticTypeKey::Invalid
                        | SemanticTypeKey::SchemeParameter(_)
                        | SemanticTypeKey::TypeParameter(_)
                )
            {
                self.semantic_value_from_typed_type(type_ref)
            } else {
                self.hydrate_semantic_value(SemanticValueType {
                    type_ref: type_ref.clone(),
                    key: previous.key.clone(),
                })
            }
        };
        let key = match (&value.type_ref, &value.key) {
            (TypedType::Tuple { elements }, SemanticTypeKey::Tuple(keys))
                if elements.len() == keys.len() =>
            {
                SemanticTypeKey::Tuple(
                    elements
                        .iter()
                        .zip(keys)
                        .map(|(type_ref, key)| {
                            self.hydrate_semantic_value(SemanticValueType {
                                type_ref: type_ref.clone(),
                                key: key.clone(),
                            })
                            .key
                        })
                        .collect(),
                )
            }
            (TypedType::Record { fields, .. }, SemanticTypeKey::Record(values)) => {
                SemanticTypeKey::Record(
                    fields
                        .iter()
                        .map(|field| {
                            let value = values
                                .get(&field.name)
                                .map(|previous| reconcile(previous, &field.type_ref))
                                .unwrap_or_else(|| {
                                    self.semantic_value_from_typed_type(&field.type_ref)
                                });
                            (field.name.clone(), value)
                        })
                        .collect(),
                )
            }
            (
                TypedType::Named {
                    arguments: types, ..
                }
                | TypedType::ExternalNamed {
                    arguments: types, ..
                },
                SemanticTypeKey::Adt { arguments, .. }
                | SemanticTypeKey::Struct { arguments, .. }
                | SemanticTypeKey::ExternalNominal { arguments, .. }
                | SemanticTypeKey::NamedGeneric { arguments, .. },
            ) if arguments.len() == types.len() => {
                let arguments = arguments
                    .iter()
                    .zip(types)
                    .map(|(value, type_ref)| reconcile(value, type_ref))
                    .collect::<Vec<_>>();
                let mut key = recovered_key;
                match &mut key {
                    SemanticTypeKey::Adt {
                        arguments: slots, ..
                    }
                    | SemanticTypeKey::Struct {
                        arguments: slots, ..
                    }
                    | SemanticTypeKey::ExternalNominal {
                        arguments: slots, ..
                    }
                    | SemanticTypeKey::NamedGeneric {
                        arguments: slots, ..
                    } => *slots = arguments,
                    _ => {}
                }
                key
            }
            _ => recovered_key,
        };
        hydrated = SemanticValueType {
            type_ref: value.type_ref,
            key,
        };
        hydrated
    }

    pub(super) fn hydrate_callable_parameter(
        &self,
        value: SemanticValueType,
        origin: ByteSpan,
    ) -> SemanticValueType {
        // A new quantified let initializer must retain the checked anonymous
        // source parameter independently of its own same-spelled binder.
        let canonical_unit = matches!(&value.type_ref,
            TypedType::ExternalNamed { canonical, arguments, .. }
                if canonical == "std/prelude::Unit" && arguments.is_empty())
            && matches!(&value.key,
                SemanticTypeKey::ExternalNominal { canonical, arguments }
                    if canonical == "std/prelude::Unit" && arguments.is_empty());
        if canonical_unit && self.generalized_value_origin == Some(origin) {
            value
        } else {
            self.hydrate_semantic_value(value)
        }
    }

    pub(super) fn semantic_value_from_type_ref(
        &self,
        type_ref: &seseragi_syntax::TypeRef,
    ) -> SemanticValueType {
        let value = self.resolution.semantic_value_from_type_ref(type_ref);
        // A checked closed alias can expand to intrinsic Unit. Preserve that
        // identity in annotations just as for literals and stored references;
        // do not re-resolve a nominal or a parameter through its display name.
        if intrinsic_type_is(&value.type_ref, &value.key, "Unit") {
            self.hydrate_semantic_value(value)
        } else {
            value
        }
    }

    pub(super) fn scoped_evidence(&self) -> Vec<super::call_evidence::ScopedCallEvidence> {
        self.evidence_parameters.clone()
    }

    pub(super) fn select_call_evidence(
        &self,
        constraints: &[crate::TypedConstraint],
        constraint_identities: &[Option<String>],
    ) -> Result<Vec<crate::TypedCallEvidence>, crate::TypedConstraint> {
        super::call_evidence::select_function_call_evidence(
            constraints,
            constraint_identities,
            self.resolution,
            &self.evidence_parameters,
        )
    }

    pub(super) fn select_trait_call_evidence(
        &self,
        constraints: &[crate::TypedConstraint],
        constraint_identities: &[Option<String>],
    ) -> Result<Vec<crate::TypedCallEvidence>, crate::TypedConstraint> {
        super::call_evidence::select_function_call_evidence(
            constraints,
            constraint_identities,
            self.resolution,
            &self.evidence_parameters,
        )
    }

    pub(super) fn select_iterable_evidence(
        &self,
        collection: TypedType,
    ) -> Result<(TypedType, crate::TypedCallEvidence), crate::TypedConstraint> {
        let trait_identity = self.trait_identity("Iterable");
        super::call_evidence::select_iterable_evidence(
            collection,
            trait_identity.as_deref(),
            self.resolution,
            &self.evidence_parameters,
        )
    }

    pub(super) fn infer_standard_collection_element(
        &self,
        trait_name: &str,
        collection: TypedType,
    ) -> Option<TypedType> {
        super::call_evidence::select_collection_evidence(
            trait_name,
            collection,
            Some(&format!("std/prelude::{trait_name}")),
            self.resolution,
            &self.evidence_parameters,
        )
        .ok()
        .map(|(element, _)| element)
    }

    pub(super) fn prelude_never(&self) -> TypedType {
        self.resolution.prelude_never()
    }

    pub(super) fn evidence_type(&self, value: &SemanticValueType) -> TypedType {
        super::call_evidence::preserve_evidence_identity(
            &super::functions::evidence_type(value),
            self.resolution,
        )
    }

    pub(super) fn select_show_evidence(
        &self,
        value: SemanticValueType,
    ) -> Result<(String, crate::TypedCallEvidence), TypedConstraint> {
        let constraint = TypedConstraint {
            name: "Show".to_owned(),
            arguments: vec![self.evidence_type(&value)],
        };
        let trait_identity = self
            .trait_identity("Show")
            .unwrap_or_else(|| "std/prelude::Show".to_owned());
        let selected = super::call_evidence::select_function_call_evidence(
            std::slice::from_ref(&constraint),
            &[Some(trait_identity.clone())],
            self.resolution,
            &self.evidence_parameters,
        )?
        .into_iter()
        .next()
        .ok_or(constraint)?;
        Ok((trait_identity, selected))
    }

    pub(super) fn select_binary_operator_evidence(
        &self,
        trait_name: &str,
        left: TypedType,
        right: TypedType,
    ) -> Result<(SemanticValueType, crate::TypedCallEvidence), TypedConstraint> {
        let trait_identity = self.trait_identity(trait_name);
        let (type_ref, evidence) = super::call_evidence::select_binary_operator_evidence(
            trait_name,
            left,
            right,
            trait_identity.as_deref(),
            self.resolution,
            &self.evidence_parameters,
        )?;
        // Standard operations prove their primitive output identity. Keep that
        // proof alongside the type for both expression checking and inference;
        // resolving the display name again could select a local nominal.
        // Local/imported/scoped dictionaries retain their own output owner.
        let key = if matches!(
            evidence.evidence,
            crate::TypedInstanceEvidence::Standard { .. }
        ) && matches!(&type_ref, TypedType::Named { name, arguments }
                if arguments.is_empty()
                    && matches!(name.as_str(), "Unit" | "Bool" | "Int" | "Float" | "Char" | "String"))
        {
            SemanticTypeKey::Other
        } else {
            self.semantic_value_from_typed_type(&type_ref).key
        };
        Ok((SemanticValueType { type_ref, key }, evidence))
    }

    pub(super) fn select_binary_same_type_evidence(
        &self,
        trait_name: &str,
        left: TypedType,
        right: TypedType,
    ) -> Result<crate::TypedCallEvidence, TypedConstraint> {
        let trait_identity = self.trait_identity(trait_name);
        super::call_evidence::select_binary_same_type_evidence(
            trait_name,
            left,
            right,
            trait_identity.as_deref(),
            self.resolution,
            &self.evidence_parameters,
        )
    }

    pub(super) fn select_same_type_operator_reference_evidence(
        &self,
        trait_name: &str,
        left: TypedType,
        right: TypedType,
    ) -> Result<(TypedType, crate::TypedCallEvidence), TypedConstraint> {
        let trait_identity = self.trait_identity(trait_name);
        super::call_evidence::select_same_type_operator_reference_evidence(
            trait_name,
            left,
            right,
            trait_identity.as_deref(),
            self.resolution,
            &self.evidence_parameters,
        )
    }

    pub(super) fn select_binary_operator_reference_evidence(
        &self,
        trait_name: &str,
        left: TypedType,
        right: TypedType,
        output: TypedType,
    ) -> Result<([TypedType; 3], crate::TypedCallEvidence), TypedConstraint> {
        let trait_identity = self.trait_identity(trait_name);
        super::call_evidence::select_binary_operator_reference_evidence(
            trait_name,
            left,
            right,
            output,
            trait_identity.as_deref(),
            self.resolution,
            &self.evidence_parameters,
        )
    }

    pub(super) fn trait_identity(&self, name: &str) -> Option<String> {
        let mut identities = self
            .resolution
            .resolved()
            .symbols_spelled(name)
            .filter(|symbol| symbol.namespace == SymbolNamespace::Trait)
            .filter_map(|symbol| symbol.canonical.clone());
        let Some(identity) = identities.next() else {
            return crate::prelude::is_standalone_symbol(SymbolNamespace::Trait, name)
                .then(|| format!("std/prelude::{name}"));
        };
        identities
            .all(|candidate| candidate == identity)
            .then_some(identity)
    }

    pub(crate) fn infer_let(&self, value: &SurfaceExpr) -> Option<let_inference::InferredLambda> {
        let_inference::infer(value, self)
    }

    pub(crate) fn with_let_expectation(&self, value: &SurfaceExpr) -> Self {
        if self.expected.is_some() {
            return self.with_expected(self.expected.clone());
        }
        self.with_inferred_let(value, self.infer_let(value))
    }

    /// The context for the value of a `let` whose scheme is `inferred`.
    pub(crate) fn with_inferred_let(
        &self,
        value: &SurfaceExpr,
        inferred: Option<let_inference::InferredLambda>,
    ) -> Self {
        let Some(inferred) = inferred else {
            return self.with_expected(None);
        };
        let mut context = self.with_expected(Some(inferred.semantic_value(&inferred.value, self)));
        if !inferred.parameters.is_empty() {
            let mut initializer = value;
            while let SurfaceExpr::Grouped { value, .. } = initializer {
                initializer = value;
            }
            context.generalized_value_origin = Some(initializer.span());
        }
        if inferred.constraints.is_empty() {
            return context;
        }
        let method_value_factory = inferred.is_method_value_factory();
        let constraints = inferred
            .constraints
            .into_iter()
            .zip(inferred.identities)
            .map(
                |(constraint, identity)| super::call_evidence::ResolvedCallConstraint {
                    trait_identity: identity
                        .unwrap_or_else(|| format!("std/prelude::{}", constraint.name)),
                    constraint,
                },
            )
            .collect::<Vec<_>>();
        let mut context = context.with_evidence_parameters(
            super::call_evidence::scoped_resolved_call_evidence(&constraints, self.resolution, 0),
        );
        context.deferred_let_evidence = true;
        context.deferred_method_value = method_value_factory;
        context
    }

    pub(super) fn with_locals(&self, locals: BTreeMap<SymbolId, SemanticValueType>) -> Self {
        let mut scope = self.scoped_locals();
        scope.extend(locals);
        self.with_scope(&mut scope, &self.inferred_callables)
    }

    /// The names of this context, to which a block adds its own.
    pub(super) fn scoped_locals(&self) -> scope::ScopedLocals {
        scope::ScopedLocals::new(self.parameters.clone())
    }

    pub(super) fn scoped_callables(&self) -> scope::ScopedCallables {
        self.inferred_callables.clone()
    }

    /// This context with the names of `locals` and `callables`, which began as
    /// `scoped_locals` and `scoped_callables`.
    pub(super) fn with_scope(
        &self,
        locals: &mut scope::ScopedLocals,
        callables: &scope::ScopedCallables,
    ) -> Self {
        let added = locals.take_pending();
        self.resolution.record_receiver_bindings(&added);
        locals.add(added);
        Self {
            parameters: locals.names().clone(),
            inferred_callables: callables.clone(),
            recursive_groups: self.recursive_groups.clone(),
            lexical_type_parameters: self.lexical_type_parameters.clone(),
            evidence_parameters: self.evidence_parameters.clone(),
            deferred_let_evidence: self.deferred_let_evidence,
            generalized_value_origin: self.generalized_value_origin,
            deferred_method_value: self.deferred_method_value,
            resolution: self.resolution,
            expected: self.expected.clone(),
            expected_may_change: self.expected_may_change,
            declared: self.declared.clone(),
            retyped: self.retyped.clone(),
        }
    }

    pub(crate) fn with_evidence_parameters(
        mut self,
        evidence_parameters: Vec<super::call_evidence::ScopedCallEvidence>,
    ) -> Self {
        self.evidence_parameters = evidence_parameters;
        // The evidence in scope is part of an analysis.
        self.retyped = None;
        self.deferred_let_evidence = false;
        self.deferred_method_value = false;
        self
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SurfaceExpressionAnalysis {
    pub(crate) value: TypedExpr,
    // The boxed issues keep this value small: typing a nested expression holds
    // several of them on the stack at every level.
    pub(crate) conditional_issue: Option<Box<ConditionalIssue>>,
    pub(crate) array_issue: Option<ArrayIssue>,
    pub(crate) record_issue: Option<RecordIssue>,
    pub(crate) range_issue: Option<Box<RangeIssue>>,
    pub(crate) pure_call_issue: Option<PureCallIssue>,
    /// A template shows a value whose type nothing fixes. The type may be
    /// unknown because of an error elsewhere, so this never takes the place of
    /// a `pure_call_issue`; `analyze_resolved_expression` reports it when the
    /// whole expression has none.
    unfixed_show_issue: Option<Box<PureCallIssue>>,
    /// Whether an Effect body already collected problems of this expression.
    pub(super) reported_issues: bool,
    // Computed callees must retain their argument error through enclosing
    // calls without changing the existing priority of ordinary call issues.
    pub(super) prioritize_computed_argument_issue: bool,
    pub(crate) monad_do_issue: Option<MonadDoIssue>,
    pub(crate) match_issues: Vec<MatchIssue>,
    pub(crate) semantic_type: SemanticTypeKey,
}

impl SurfaceExpressionAnalysis {
    pub(super) fn valid(value: TypedExpr) -> Self {
        Self {
            value,
            conditional_issue: None,
            array_issue: None,
            record_issue: None,
            range_issue: None,
            pure_call_issue: None,
            unfixed_show_issue: None,
            reported_issues: false,
            prioritize_computed_argument_issue: false,
            monad_do_issue: None,
            match_issues: Vec::new(),
            semantic_type: SemanticTypeKey::Other,
        }
    }

    pub(crate) fn valid_with_semantic_type(
        value: TypedExpr,
        semantic_type: SemanticTypeKey,
    ) -> Self {
        Self {
            value,
            conditional_issue: None,
            array_issue: None,
            record_issue: None,
            range_issue: None,
            pure_call_issue: None,
            unfixed_show_issue: None,
            reported_issues: false,
            prioritize_computed_argument_issue: false,
            monad_do_issue: None,
            match_issues: Vec::new(),
            semantic_type,
        }
    }

    pub(super) fn has_issues(&self) -> bool {
        self.conditional_issue.is_some()
            || self.array_issue.is_some()
            || self.record_issue.is_some()
            || self.range_issue.is_some()
            || self.pure_call_issue.is_some()
            || self.unfixed_show_issue.is_some()
            || self.reported_issues
            || self.monad_do_issue.is_some()
            || !self.match_issues.is_empty()
    }

    pub(super) fn merge_issues_from(&mut self, child: Self) {
        self.conditional_issue = self.conditional_issue.take().or(child.conditional_issue);
        self.array_issue = self.array_issue.take().or(child.array_issue);
        self.record_issue = self.record_issue.take().or(child.record_issue);
        self.range_issue = self.range_issue.take().or(child.range_issue);
        if self.pure_call_issue.is_none() {
            self.pure_call_issue = child.pure_call_issue;
            self.prioritize_computed_argument_issue = child.prioritize_computed_argument_issue;
        }
        self.unfixed_show_issue = self.unfixed_show_issue.take().or(child.unfixed_show_issue);
        self.monad_do_issue = self.monad_do_issue.take().or(child.monad_do_issue);
        self.match_issues.extend(child.match_issues);
    }
}

pub(crate) fn analyze_resolved_expression(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    let scoped_context = context.with_lexical_scope(expression.span());
    let mut analysis = type_surface_expression(expression, &scoped_context);
    let unfixed_show_issue = analysis.unfixed_show_issue.take();
    ensure_recovery_hole_issue(&mut analysis);
    analysis.pure_call_issue = analysis
        .pure_call_issue
        .or(unfixed_show_issue.map(|issue| *issue));
    analysis
}

pub(crate) fn ensure_recovery_hole_issue(analysis: &mut SurfaceExpressionAnalysis) {
    if !analysis.has_issues() {
        if let Some(expression) = recovery_hole_origin(&analysis.value) {
            analysis.pure_call_issue = Some(PureCallIssue::InvalidExpression { expression });
            analysis.semantic_type = SemanticTypeKey::Invalid;
        }
    }
}

pub(super) fn type_surface_expression(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    if hidden_fields::may_show_new_field(context.expected()) {
        return type_with_shown_fields(expression, context);
    }
    if context.resolution.primitive_named_parameters().is_empty() {
        return type_surface_expression_inner(expression, context);
    }
    type_owned_expression(expression, context)
}

/// Kept out of `type_surface_expression`, as `type_owned_expression` is.
#[inline(never)]
fn type_with_shown_fields(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    if context.expected_may_change {
        if hidden_fields::keeps_own_type(expression) {
            // The call drops them once it has fixed the parameter.
            return type_owned_expression(expression, context);
        }
        let mut closed = context.with_expected(context.expected().cloned());
        closed.declared = context.declared.clone();
        return type_with_shown_fields(expression, &closed);
    }
    let mut analysis = type_owned_expression(expression, context);
    hidden_fields::drop_hidden_fields(&mut analysis, context.expected());
    analysis
}

/// Kept out of `type_surface_expression`, whose frame repeats at every level
/// of a nested expression.
#[inline(never)]
fn type_owned_expression(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    let mut analysis = type_surface_expression_inner(expression, context);
    own_reused_primitives(&mut analysis, context);
    analysis
}

/// Settles what each bare primitive name in the type of an expression means when
/// a type parameter of the module reuses one. A builtin type gets its owner, as
/// the name alone means the type parameter to the later stages.
pub(super) fn own_reused_primitives(
    analysis: &mut SurfaceExpressionAnalysis,
    context: &PureExpressionContext<'_>,
) {
    let reused = context.resolution.primitive_named_parameters();
    if reused.is_empty() {
        return;
    }
    let builtin = names_builtin_types_itself(&analysis.value);
    let meaning = |name: &str| match context.lexical_type_parameters.get(name) {
        Some(parameter) if !builtin => Some(SemanticValueType {
            type_ref: named_type(name),
            key: SemanticTypeKey::TypeParameter(*parameter),
        }),
        _ => owned_builtin(name, reused),
    };
    if let Some(type_ref) = analysis.value.value_type_mut() {
        settle_names(type_ref, &mut analysis.semantic_type, &meaning);
    }
    if let (
        TypedExpr::EffectCall { effect, .. } | TypedExpr::EffectInvoke { effect, .. },
        SemanticTypeKey::NamedGeneric { arguments, .. },
    ) = (&mut analysis.value, &mut analysis.semantic_type)
    {
        if let [environment, failure, success] = arguments.as_mut_slice() {
            settle_argument(&mut effect.environment, environment, &meaning);
            settle_argument(&mut effect.failure, failure, &meaning);
            settle_argument(&mut effect.success, success, &meaning);
        }
    }
}

/// Whether the type of `value` comes from the compiler and not from the source.
/// Elsewhere a bare name without a key can be a type parameter whose key was
/// not carried along.
fn names_builtin_types_itself(value: &TypedExpr) -> bool {
    matches!(
        value,
        TypedExpr::Unit { .. }
            | TypedExpr::Integer { .. }
            | TypedExpr::Float { .. }
            | TypedExpr::Char { .. }
            | TypedExpr::String { .. }
            | TypedExpr::Template { .. }
            | TypedExpr::Boolean { .. }
            | TypedExpr::Unary { .. }
            | TypedExpr::Binary { .. }
            | TypedExpr::EffectCall { .. }
    )
}

/// The builtin type called `name`, if a type parameter of the module reuses it.
fn owned_builtin(name: &str, reused: &BTreeMap<String, SymbolId>) -> Option<SemanticValueType> {
    reused.contains_key(name).then(|| {
        let canonical = format!("std/prelude::{name}");
        SemanticValueType {
            type_ref: TypedType::ExternalNamed {
                name: name.to_owned(),
                canonical: canonical.clone(),
                arguments: Vec::new(),
            },
            key: SemanticTypeKey::ExternalNominal {
                canonical,
                arguments: Vec::new(),
            },
        }
    })
}

/// Gives each builtin primitive type in `type_ref` its owner when a type
/// parameter of the module reuses its name.
pub(super) fn own_primitives(
    type_ref: &mut TypedType,
    key: &mut SemanticTypeKey,
    reused: &BTreeMap<String, SymbolId>,
) {
    settle_names(type_ref, key, &|name| owned_builtin(name, reused));
}

/// Gives the bare names in `type_ref` that mean one of `parameters` its key.
pub(super) fn bind_type_parameters(
    type_ref: &mut TypedType,
    key: &mut SemanticTypeKey,
    parameters: &BTreeMap<String, SymbolId>,
) {
    settle_names(type_ref, key, &|name| {
        parameters.get(name).map(|parameter| SemanticValueType {
            type_ref: named_type(name),
            key: SemanticTypeKey::TypeParameter(*parameter),
        })
    });
}

/// Settles the names in a part of a type, which its key spells out once more.
fn settle_argument(
    type_ref: &mut TypedType,
    value: &mut SemanticValueType,
    meaning: &dyn Fn(&str) -> Option<SemanticValueType>,
) {
    let same = *type_ref == value.type_ref;
    settle_names(&mut value.type_ref, &mut value.key, meaning);
    if same {
        *type_ref = value.type_ref.clone();
    }
}

fn settle_names(
    type_ref: &mut TypedType,
    key: &mut SemanticTypeKey,
    meaning: &dyn Fn(&str) -> Option<SemanticValueType>,
) {
    match (type_ref, key) {
        (type_ref, key @ SemanticTypeKey::Other) => {
            let TypedType::Named { name, arguments } = &*type_ref else {
                return;
            };
            if let Some(value) = arguments.is_empty().then(|| meaning(name)).flatten() {
                *type_ref = value.type_ref;
                *key = value.key;
            }
        }
        (
            TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. },
            SemanticTypeKey::Adt {
                arguments: keys, ..
            }
            | SemanticTypeKey::Struct {
                arguments: keys, ..
            }
            | SemanticTypeKey::ExternalNominal {
                arguments: keys, ..
            }
            | SemanticTypeKey::NamedGeneric {
                arguments: keys, ..
            },
        ) if arguments.len() == keys.len() => {
            for (argument, key) in arguments.iter_mut().zip(keys) {
                settle_argument(argument, key, meaning);
            }
        }
        (TypedType::Tuple { elements }, SemanticTypeKey::Tuple(keys))
            if elements.len() == keys.len() =>
        {
            for (element, key) in elements.iter_mut().zip(keys) {
                settle_names(element, key, meaning);
            }
        }
        (TypedType::Record { fields, .. }, SemanticTypeKey::Record(keys)) => {
            for field in fields {
                if let Some(key) = keys.get_mut(&field.name) {
                    settle_argument(&mut field.type_ref, key, meaning);
                }
            }
        }
        (
            TypedType::Function { parameter, result },
            SemanticTypeKey::Function {
                parameter: parameter_key,
                result: result_key,
            },
        ) => {
            settle_argument(parameter, parameter_key, meaning);
            settle_argument(result, result_key, meaning);
        }
        _ => {}
    }
}

fn type_surface_expression_inner(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    if context.unproved_trait_operator(expression.span()) {
        return application::type_trait_operator_contract_error(expression.span(), context);
    }
    if let Some(arguments) = application::explicit_type_arguments(expression) {
        if let Some(signature) = context
            .target(expression.span())
            .or_else(|| context.operator_target(expression.span()))
            .and_then(|target| context.callable_value(target))
        {
            return application::type_explicit_callable_value(
                signature,
                arguments,
                expression.span(),
                context,
            );
        }
    }
    match expression {
        SurfaceExpr::Unit { span } => {
            // The literal itself proves Unit. Preserve a canonical anonymous
            // Unit parameter without treating a same-named nominal as Unit.
            let literal_unit = if context.lexical_type_parameters.contains_key("Unit") {
                super::resolution::canonical_unit_value_type().type_ref
            } else {
                context.resolution.implicit_unit_type()
            };
            if matches!(&literal_unit, TypedType::ExternalNamed { canonical, .. }
                if canonical == "std/prelude::Unit")
                || context.expected.as_ref().is_some_and(|expected| {
                    matches!(&expected.type_ref,
                    TypedType::ExternalNamed { canonical, arguments, .. }
                        if canonical == "std/prelude::Unit" && arguments.is_empty())
                        || matches!(&expected.key,
                        SemanticTypeKey::ExternalNominal { canonical, arguments }
                            if canonical == "std/prelude::Unit" && arguments.is_empty())
                })
            {
                SurfaceExpressionAnalysis::valid_with_semantic_type(
                    TypedExpr::Unit {
                        type_ref: super::resolution::canonical_unit_value_type().type_ref,
                        origin: *span,
                    },
                    super::resolution::canonical_unit_value_type().key,
                )
            } else {
                SurfaceExpressionAnalysis::valid(TypedExpr::Unit {
                    type_ref: named_type("Unit"),
                    origin: *span,
                })
            }
        }
        SurfaceExpr::Integer { raw, span } => {
            SurfaceExpressionAnalysis::valid(TypedExpr::Integer {
                value: seseragi_syntax::decode_integer_literal(raw)
                    .map_or_else(|_| raw.clone(), |value| value.to_string()),
                type_ref: named_type("Int"),
                origin: *span,
            })
        }
        SurfaceExpr::Float { raw, span } => SurfaceExpressionAnalysis::valid(TypedExpr::Float {
            value: raw.replace('_', ""),
            type_ref: named_type("Float"),
            origin: *span,
        }),
        SurfaceExpr::Char { raw, span } => SurfaceExpressionAnalysis::valid(TypedExpr::Char {
            value: seseragi_syntax::decode_char_literal(raw).unwrap_or_default(),
            type_ref: named_type("Char"),
            origin: *span,
        }),
        SurfaceExpr::String { raw, span } => SurfaceExpressionAnalysis::valid(TypedExpr::String {
            value: unquote_string(raw),
            type_ref: named_type("String"),
            origin: *span,
        }),
        SurfaceExpr::Template { parts, span } => type_template(parts, *span, context),
        SurfaceExpr::Boolean { value, span } => {
            SurfaceExpressionAnalysis::valid(TypedExpr::Boolean {
                value: *value,
                type_ref: named_type("Bool"),
                origin: *span,
            })
        }
        SurfaceExpr::Name { name, span, .. } => type_name(name, *span, context),
        SurfaceExpr::Index {
            receiver,
            index,
            span,
        } => array::type_index(receiver, index, *span, context),
        SurfaceExpr::Member {
            receiver,
            field,
            field_span,
            type_arguments,
            span,
        } => record::type_member(
            receiver,
            field,
            *field_span,
            type_arguments.as_deref(),
            *span,
            context,
        ),
        SurfaceExpr::Grouped { value, .. } => type_surface_expression(value, context),
        SurfaceExpr::Lambda {
            parameter,
            body,
            span,
        } => lambda::type_lambda(parameter, body, *span, context),
        SurfaceExpr::EffectfulFor {
            pattern,
            source,
            body,
            span,
        } => effectful_for::type_effectful_for(pattern, source, body, *span, context),
        SurfaceExpr::Application { .. } => application::type_application(expression, context),
        SurfaceExpr::Prefix {
            operator,
            operand,
            span,
            ..
        } if operator == "*" => signal::type_read(operand, *span, context),
        SurfaceExpr::Prefix {
            operator,
            operand,
            span,
            ..
        } if matches!(operator.as_str(), "-" | "!") => {
            type_unary(operator, operand, *span, context)
        }
        SurfaceExpr::Prefix { span, .. } => SurfaceExpressionAnalysis::valid_with_semantic_type(
            TypedExpr::Variable {
                callable_signature: None,
                name: String::new(),
                evidence: Vec::new(),
                type_ref: TypedType::Hole,
                origin: *span,
            },
            SemanticTypeKey::Invalid,
        ),
        SurfaceExpr::Assignment {
            target,
            value,
            operator_span,
            span,
        } => signal::type_assignment(target, value, *operator_span, *span, context),
        SurfaceExpr::Tuple { elements, span } => tuple::type_tuple(elements, *span, context),
        SurfaceExpr::Array { elements, span } => array::type_array(elements, *span, context),
        SurfaceExpr::List { elements, span } => array::type_list(elements, *span, context),
        SurfaceExpr::Record { items, span } => record::type_record(items, *span, context),
        SurfaceExpr::Struct {
            name,
            name_span,
            type_arguments,
            items,
            span,
        } => struct_value::type_struct(
            name,
            *name_span,
            type_arguments.as_deref(),
            items,
            *span,
            context,
        ),
        SurfaceExpr::ArrayComprehension {
            element,
            clauses,
            span,
        } => comprehension::type_array_comprehension(element, clauses, *span, context),
        SurfaceExpr::ListComprehension {
            element,
            clauses,
            span,
        } => comprehension::type_list_comprehension(element, clauses, *span, context),
        SurfaceExpr::Binary {
            operator,
            operator_span,
            left,
            right,
            span,
        } => binary::type_binary(operator, *operator_span, left, right, *span, context),
        SurfaceExpr::InfixChain { span, .. } => {
            // The resolver normalizes every valid chain. Retaining a typed
            // recovery hole here prevents malformed source from reaching a
            // backend as a raw JavaScript operator.
            SurfaceExpressionAnalysis::valid_with_semantic_type(
                TypedExpr::Variable {
                    callable_signature: None,
                    name: String::new(),
                    evidence: Vec::new(),
                    type_ref: TypedType::Hole,
                    origin: *span,
                },
                SemanticTypeKey::Invalid,
            )
        }
        SurfaceExpr::If {
            condition,
            then_branch,
            else_branch,
            span,
        } => conditional::type_if(condition, then_branch, else_branch, *span, context),
        SurfaceExpr::Match {
            scrutinee,
            arms,
            span,
        } => match_expression::type_match(scrutinee, arms, *span, context),
        SurfaceExpr::Block {
            items,
            result,
            span,
        } => block::type_block(items, result, *span, context),
        SurfaceExpr::Do {
            items,
            result,
            span,
        } => monad_do::type_monad_do(items, result.as_deref(), *span, context),
        SurfaceExpr::Error { span } => SurfaceExpressionAnalysis::valid_with_semantic_type(
            TypedExpr::Variable {
                callable_signature: None,
                name: String::new(),
                evidence: Vec::new(),
                type_ref: TypedType::Hole,
                origin: *span,
            },
            SemanticTypeKey::Invalid,
        ),
    }
}

fn recovery_hole_origin(expression: &TypedExpr) -> Option<ByteSpan> {
    match expression {
        TypedExpr::Variable { name, origin, .. } if name.is_empty() => Some(*origin),
        TypedExpr::Template { parts, .. } => parts.iter().find_map(|part| match part {
            TypedTemplatePart::Text { .. } => None,
            TypedTemplatePart::Interpolation { value, .. } => recovery_hole_origin(value),
        }),
        TypedExpr::FieldAccess { receiver, .. }
        | TypedExpr::OptionalFieldAccess { receiver, .. }
        | TypedExpr::Lambda { body: receiver, .. } => recovery_hole_origin(receiver),
        TypedExpr::Block {
            statements, result, ..
        } => statements
            .iter()
            .find_map(|statement| match statement {
                crate::TypedBlockStatement::Let { value, .. } => recovery_hole_origin(value),
                crate::TypedBlockStatement::Function { body, .. } => recovery_hole_origin(body),
            })
            .or_else(|| recovery_hole_origin(result)),
        TypedExpr::Call { arguments, .. }
        | TypedExpr::Tuple {
            elements: arguments,
            ..
        }
        | TypedExpr::Array {
            elements: arguments,
            ..
        }
        | TypedExpr::List {
            elements: arguments,
            ..
        }
        | TypedExpr::EffectCall { arguments, .. }
        | TypedExpr::EffectInvoke { arguments, .. } => {
            arguments.iter().find_map(recovery_hole_origin)
        }
        TypedExpr::Record { items, .. } => items
            .iter()
            .find_map(|item| recovery_hole_origin(item.value())),
        TypedExpr::ArrayComprehension {
            element, clauses, ..
        }
        | TypedExpr::ListComprehension {
            element, clauses, ..
        } => recovery_hole_origin(element).or_else(|| {
            clauses.iter().find_map(|clause| match clause {
                crate::TypedComprehensionClause::Generator { source, .. } => {
                    recovery_hole_origin(source)
                }
                crate::TypedComprehensionClause::Guard { condition, .. } => {
                    recovery_hole_origin(condition)
                }
            })
        }),
        TypedExpr::Binary { left, right, .. } => {
            recovery_hole_origin(left).or_else(|| recovery_hole_origin(right))
        }
        TypedExpr::Unary { operand, .. } => recovery_hole_origin(operand),
        TypedExpr::If {
            condition,
            then_branch,
            else_branch,
            ..
        } => recovery_hole_origin(condition)
            .or_else(|| recovery_hole_origin(then_branch))
            .or_else(|| recovery_hole_origin(else_branch)),
        TypedExpr::Match {
            scrutinee, arms, ..
        } => recovery_hole_origin(scrutinee).or_else(|| {
            arms.iter().find_map(|arm| {
                arm.guard
                    .as_ref()
                    .and_then(recovery_hole_origin)
                    .or_else(|| recovery_hole_origin(&arm.body))
            })
        }),
        TypedExpr::DoBlock {
            statements, result, ..
        } => statements
            .iter()
            .find_map(|statement| match statement {
                crate::TypedDoStatement::Effect { value }
                | crate::TypedDoStatement::PureLet { value, .. }
                | crate::TypedDoStatement::Bind { value, .. } => recovery_hole_origin(value),
            })
            .or_else(|| recovery_hole_origin(result)),
        TypedExpr::MonadDo {
            statements, result, ..
        } => statements
            .iter()
            .find_map(|statement| match statement {
                crate::TypedMonadDoStatement::Expression { value }
                | crate::TypedMonadDoStatement::PureLet { value, .. }
                | crate::TypedMonadDoStatement::Bind { value, .. } => recovery_hole_origin(value),
            })
            .or_else(|| recovery_hole_origin(result)),
        TypedExpr::Unit { .. }
        | TypedExpr::Integer { .. }
        | TypedExpr::Float { .. }
        | TypedExpr::String { .. }
        | TypedExpr::Char { .. }
        | TypedExpr::Boolean { .. }
        | TypedExpr::Variable { .. } => None,
    }
}

fn type_unary(
    operator: &str,
    operand: &SurfaceExpr,
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    let allowed = match operator {
        "-" => vec![named_type("Int"), named_type("Float")],
        "!" => vec![named_type("Bool")],
        _ => unreachable!("unsupported unary operator reached typed unary analysis"),
    };
    let expected_operand = match operator {
        "-" => context
            .expected()
            .filter(|expected| {
                primitive_type_is(&expected.type_ref, &expected.key, "Int")
                    || primitive_type_is(&expected.type_ref, &expected.key, "Float")
            })
            .cloned(),
        "!" => Some(context.resolution.owned_primitive_value(named_type("Bool"))),
        _ => None,
    };
    let operand_analysis =
        type_surface_expression(operand, &context.with_expected(expected_operand));
    let operand_type = super::type_ref::inferred_type_from_expr(&operand_analysis.value);
    let result_type = allowed
        .iter()
        .find(|candidate| match (operator, candidate) {
            ("!", TypedType::Named { name, arguments })
                if name == "Bool" && arguments.is_empty() =>
            {
                primitive_type_is(&operand_type, &operand_analysis.semantic_type, "Bool")
            }
            ("-", TypedType::Named { name, arguments })
                if (name == "Int" || name == "Float") && arguments.is_empty() =>
            {
                primitive_type_is(&operand_type, &operand_analysis.semantic_type, name)
            }
            _ => false,
        })
        .cloned()
        .unwrap_or(TypedType::Hole);
    let issue = (result_type == TypedType::Hole && operand_type != TypedType::Hole).then(|| {
        PureCallIssue::UnaryOperandType {
            operator_span: ByteSpan {
                start: span.start,
                end: span.start + operator.len(),
            },
            operand: operand.span(),
            operator: operator.to_owned(),
            expected: allowed,
            actual: operand_type,
        }
    });
    let semantic_type = if matches!(operator, "!" | "-") && result_type != TypedType::Hole {
        SemanticTypeKey::Other
    } else {
        context.semantic_value_from_typed_type(&result_type).key
    };
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        TypedExpr::Unary {
            operator: operator.to_owned(),
            operand: Box::new(operand_analysis.value.clone()),
            type_ref: result_type,
            origin: span,
        },
        semantic_type,
    );
    result.merge_issues_from(operand_analysis);
    result.pure_call_issue = result.pure_call_issue.or(issue);
    if result.pure_call_issue.is_some() {
        result.semantic_type = SemanticTypeKey::Invalid;
    }
    result
}

fn type_template(
    parts: &[SurfaceTemplatePart],
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    let mut typed_parts = Vec::with_capacity(parts.len());
    let mut children = Vec::new();
    let mut missing_instance = None;
    let mut unfixed_show_issue = None;
    for part in parts {
        match part {
            SurfaceTemplatePart::Text { value, span } => {
                typed_parts.push(TypedTemplatePart::Text {
                    value: value.clone(),
                    origin: *span,
                });
            }
            SurfaceTemplatePart::Interpolation { value, span } => {
                let mut analysis = type_surface_expression(value, &context.without_expected());
                ensure_recovery_hole_issue(&mut analysis);
                let type_ref = super::type_ref::inferred_type_from_expr(&analysis.value);
                let invalid = analysis.has_issues()
                    || analysis.semantic_type == SemanticTypeKey::Invalid
                    || super::type_ref::typed_type_contains_hole(&type_ref);
                let (trait_identity, evidence) = if invalid {
                    if let Some(constraint) = unfixed_show_constraint(value, &analysis, context) {
                        let shown = SemanticValueType {
                            type_ref: type_ref.clone(),
                            key: analysis.semantic_type.clone(),
                        };
                        unfixed_show_issue.get_or_insert_with(|| {
                            open_branch::missing_instance_of(
                                &[(value.span(), &shown)],
                                value.span(),
                                constraint,
                                context,
                            )
                        });
                    }
                    ("std/prelude::Show".to_owned(), None)
                } else {
                    let shown = SemanticValueType {
                        type_ref,
                        key: analysis.semantic_type.clone(),
                    };
                    match context.select_show_evidence(shown.clone()) {
                        Ok(selected) => (selected.0, Some(selected.1)),
                        Err(constraint) => {
                            missing_instance.get_or_insert_with(|| {
                                open_branch::missing_instance_of(
                                    &[(value.span(), &shown)],
                                    value.span(),
                                    constraint,
                                    context,
                                )
                            });
                            ("std/prelude::Show".to_owned(), None)
                        }
                    }
                };
                typed_parts.push(TypedTemplatePart::Interpolation {
                    value: Box::new(analysis.value.clone()),
                    evidence,
                    trait_identity,
                    origin: *span,
                });
                children.push(analysis);
            }
        }
    }
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        TypedExpr::Template {
            parts: typed_parts,
            type_ref: named_type("String"),
            origin: span,
        },
        SemanticTypeKey::Other,
    );
    for child in children {
        result.merge_issues_from(child);
    }
    result.pure_call_issue = result.pure_call_issue.or(missing_instance);
    result.unfixed_show_issue = result
        .unfixed_show_issue
        .or(unfixed_show_issue.map(Box::new));
    // A template is a `String` whatever it shows. Only a call error inside it
    // goes before a mismatch around it, as the one to fix first.
    if result.pure_call_issue.is_some() {
        result.semantic_type = SemanticTypeKey::Invalid;
    }
    result
}

/// `${y}` after `y <- Nothing` asks for a `Show` of a type that nothing fixes,
/// as `show y` does. A hole left by a name that does not resolve has its own
/// diagnostic.
fn unfixed_show_constraint(
    value: &SurfaceExpr,
    analysis: &SurfaceExpressionAnalysis,
    context: &PureExpressionContext<'_>,
) -> Option<TypedConstraint> {
    let mut ungrouped = value;
    while let SurfaceExpr::Grouped { value, .. } = ungrouped {
        ungrouped = value;
    }
    let unresolved =
        matches!(ungrouped, SurfaceExpr::Name { .. }) && context.target(ungrouped.span()).is_none();
    (!analysis.has_issues() && !unresolved).then(|| TypedConstraint {
        name: "Show".to_owned(),
        arguments: vec![super::type_ref::inferred_type_from_expr(&analysis.value)],
    })
}

/// Types a name. A value that nothing fixes the type of, such as `y` after
/// `y <- Nothing`, takes the type its position asks for.
fn type_name(
    name: &str,
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    let mut analysis = type_declared_name(name, span, context);
    if analysis.has_issues() || context.target(span).is_none() {
        return analysis;
    }
    if let TypedExpr::Variable { type_ref, .. } = &mut analysis.value {
        if let Some(expected) = context.expected().filter(|expected| {
            *type_ref == TypedType::Hole
                && !crate::typed::typed_type_contains_hole(&expected.type_ref)
        }) {
            *type_ref = expected.type_ref.clone();
            analysis.semantic_type = expected.key.clone();
        }
    }
    analysis
}

fn type_declared_name(
    name: &str,
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    if let Some(operator) = standard_operator(name) {
        return type_standard_operator_reference(operator, span, context);
    }
    if standard_trait_operator(name).is_some() {
        if let Some(signature) = context
            .operator_target(span)
            .and_then(|target| context.callable_value(target))
        {
            return application::type_callable_value(&signature, span, context);
        }
    }
    let Some(target) = context
        .target(span)
        .or_else(|| context.operator_target(span))
    else {
        return SurfaceExpressionAnalysis::valid_with_semantic_type(
            TypedExpr::Variable {
                callable_signature: None,
                name: name.to_owned(),
                evidence: Vec::new(),
                type_ref: TypedType::Hole,
                origin: span,
            },
            SemanticTypeKey::Invalid,
        );
    };
    if let Some(signature) = context.callable_value(target).filter(|signature| {
        !signature.type_parameters.is_empty() || !signature.constraints.is_empty()
    }) {
        return application::type_callable_value(&signature, span, context);
    }
    if let Some(value_type) = context.parameters.get(&target) {
        let value_type = if intrinsic_type_is(&value_type.type_ref, &value_type.key, "Unit") {
            context.hydrate_semantic_value(value_type.clone())
        } else {
            value_type.clone()
        };
        return SurfaceExpressionAnalysis::valid_with_semantic_type(
            TypedExpr::Variable {
                callable_signature: None,
                name: name.to_owned(),
                evidence: Vec::new(),
                type_ref: value_type.type_ref.clone(),
                origin: span,
            },
            value_type.key.clone(),
        );
    }
    if let Some(type_ref) = context.resolution.top_level_value_type(target) {
        let resolved_name = context
            .resolution
            .symbol(target)
            .map(|symbol| {
                if symbol.kind == SymbolKind::Imported {
                    symbol
                        .canonical
                        .clone()
                        .unwrap_or_else(|| symbol.spelling.clone())
                } else {
                    symbol.spelling.clone()
                }
            })
            .unwrap_or_else(|| name.to_owned());
        return SurfaceExpressionAnalysis::valid_with_semantic_type(
            TypedExpr::Variable {
                callable_signature: None,
                name: resolved_name,
                evidence: Vec::new(),
                type_ref: type_ref.clone(),
                origin: span,
            },
            context.resolution.semantic_value_key(target),
        );
    }
    if let Some(function) = context.callable(target) {
        return application::type_callable_value(function, span, context);
    }

    SurfaceExpressionAnalysis::valid_with_semantic_type(
        TypedExpr::Variable {
            callable_signature: None,
            name: name.to_owned(),
            evidence: Vec::new(),
            type_ref: TypedType::Hole,
            origin: span,
        },
        SemanticTypeKey::Invalid,
    )
}

fn type_standard_operator_reference(
    operator: &StandardOperator,
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    let valid = context.operator_target(span).is_some();
    let builtin = |name| context.resolution.owned_primitive(named_type(name));
    let (left, right, output) = context
        .expected()
        .and_then(|expected| curried_binary_parts(&expected.type_ref))
        .unwrap_or_else(|| match operator.kind {
            StandardOperatorKind::Arithmetic => (builtin("Int"), builtin("Int"), builtin("Int")),
            StandardOperatorKind::Equality | StandardOperatorKind::Comparison => {
                (builtin("Int"), builtin("Int"), builtin("Bool"))
            }
        });
    let mut missing_instance = None;
    let (type_ref, evidence) = if valid {
        match operator.kind {
            StandardOperatorKind::Arithmetic => {
                match context.select_binary_operator_reference_evidence(
                    operator.trait_name,
                    left,
                    right,
                    output,
                ) {
                    Ok(([left, right, output], evidence)) => (
                        curried_binary_type_with_parameters(left, right, output),
                        vec![evidence],
                    ),
                    Err(constraint) => {
                        missing_instance =
                            Some(super::pure_issues::PureCallIssue::MissingInstance {
                                scoped: context.scoped_evidence(),
                                callee: span,
                                constraint,
                                unfixed_arguments: false,
                            });
                        (TypedType::Hole, Vec::new())
                    }
                }
            }
            StandardOperatorKind::Equality | StandardOperatorKind::Comparison => {
                match context.select_same_type_operator_reference_evidence(
                    operator.trait_name,
                    left,
                    right,
                ) {
                    Ok((value, evidence)) => (
                        curried_binary_type_with_parameters(value.clone(), value, builtin("Bool")),
                        vec![evidence],
                    ),
                    Err(constraint) => {
                        missing_instance =
                            Some(super::pure_issues::PureCallIssue::MissingInstance {
                                scoped: context.scoped_evidence(),
                                callee: span,
                                constraint,
                                unfixed_arguments: false,
                            });
                        (TypedType::Hole, Vec::new())
                    }
                }
            }
        }
    } else {
        (TypedType::Hole, Vec::new())
    };
    // Only the whole initializer is expanded. A nested `(<) x` keeps running
    // `compare`'s first stage when it receives its first operand.
    let value = if context.deferred_let_evidence
        && context.generalized_value_origin == Some(span)
        && missing_instance.is_none()
    {
        generalized_operator_reference(operator, evidence, type_ref, span)
    } else {
        TypedExpr::Variable {
            callable_signature: None,
            name: operator.spelling.to_owned(),
            evidence,
            type_ref,
            origin: span,
        }
    };
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        value,
        if valid && missing_instance.is_none() {
            SemanticTypeKey::Other
        } else {
            SemanticTypeKey::Invalid
        },
    );
    result.pure_call_issue = missing_instance;
    result
}

/// A generalized `let lt = (<)` receives its dictionaries after its two
/// operands, as `\left right -> left < right` does. Expanding the reference to
/// that lambda keeps the definition and every call on one convention.
fn generalized_operator_reference(
    operator: &StandardOperator,
    evidence: Vec<crate::TypedCallEvidence>,
    type_ref: TypedType,
    span: ByteSpan,
) -> TypedExpr {
    let Some((left, right, output)) = curried_binary_parts(&type_ref) else {
        return TypedExpr::Variable {
            callable_signature: None,
            name: operator.spelling.to_owned(),
            evidence,
            type_ref,
            origin: span,
        };
    };
    let operand = |name: &str, type_ref: &TypedType| TypedExpr::Variable {
        callable_signature: None,
        name: name.to_owned(),
        evidence: Vec::new(),
        type_ref: type_ref.clone(),
        origin: span,
    };
    let left_name = "__ssrg$operator$left";
    let right_name = "__ssrg$operator$right";
    let body = TypedExpr::Binary {
        operator: operator.spelling.to_owned(),
        left: Box::new(operand(left_name, &left)),
        right: Box::new(operand(right_name, &right)),
        evidence,
        type_ref: output.clone(),
        origin: span,
    };
    let inner = TypedExpr::Lambda {
        parameter: crate::TypedParameter::Named {
            name: right_name.to_owned(),
            type_ref: right.clone(),
            origin: span,
        },
        body: Box::new(body),
        type_ref: TypedType::Function {
            parameter: Box::new(right),
            result: Box::new(output),
        },
        origin: span,
    };
    TypedExpr::Lambda {
        parameter: crate::TypedParameter::Named {
            name: left_name.to_owned(),
            type_ref: left,
            origin: span,
        },
        body: Box::new(inner),
        type_ref,
        origin: span,
    }
}

fn curried_binary_type_with_parameters(
    left: TypedType,
    right: TypedType,
    result: TypedType,
) -> TypedType {
    TypedType::Function {
        parameter: Box::new(left),
        result: Box::new(TypedType::Function {
            parameter: Box::new(right),
            result: Box::new(result),
        }),
    }
}

fn curried_binary_parts(type_ref: &TypedType) -> Option<(TypedType, TypedType, TypedType)> {
    let TypedType::Function {
        parameter: left,
        result,
    } = type_ref
    else {
        return None;
    };
    let TypedType::Function {
        parameter: right,
        result: output,
    } = result.as_ref()
    else {
        return None;
    };
    Some((
        left.as_ref().clone(),
        right.as_ref().clone(),
        output.as_ref().clone(),
    ))
}

pub(super) fn named_type(name: &str) -> TypedType {
    TypedType::Named {
        name: name.to_owned(),
        arguments: Vec::new(),
    }
}

/// Whether the value has the checked primitive type `expected` in its bare
/// form. A value that carries the Prelude owner is not in that form, and
/// hydration still has to project it to the current scope.
fn intrinsic_type_is(type_ref: &TypedType, key: &SemanticTypeKey, expected: &str) -> bool {
    *key == SemanticTypeKey::Other
        && matches!(type_ref, TypedType::Named { name, arguments } if name == expected && arguments.is_empty())
}

/// Whether the value has the primitive type `expected`, in its bare form or
/// with the Prelude owner.
pub(super) fn primitive_type_is(
    type_ref: &TypedType,
    key: &SemanticTypeKey,
    expected: &str,
) -> bool {
    intrinsic_type_is(type_ref, key, expected)
        || matches!(
            (type_ref, key),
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
            ) if canonical == owner
                && arguments.is_empty()
                && children.is_empty()
                && canonical.strip_prefix("std/prelude::") == Some(expected)
        )
}

fn unquote_string(raw: &str) -> String {
    decode_string_literal(raw).unwrap_or_else(|_| raw.to_owned())
}
