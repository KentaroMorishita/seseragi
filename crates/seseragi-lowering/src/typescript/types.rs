use crate::failure::{type_error, Lowered};
use crate::{CoreExpr, CoreParameter, CoreType};
use seseragi_syntax::TypeParameter;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use super::names::{local_name, safe_identifier};
use super::{TypeScriptParameter, TypeScriptType};
use crate::runtime_types::runtime_type_import_for_surface;

/// Import names and lexical type-constructor scope used only for TypeScript annotations.
#[derive(Clone, Debug, Default)]
pub(super) struct TypeScriptTypeContext {
    origin: Option<crate::SourceSpan>,
    // These mutexes protect append-only registries of complete derived values.
    // Guards never expose an in-progress value or run user code. A panic can
    // leave fewer entries, but every retained entry remains valid, so poisoning
    // does not prevent later lowering from reusing or completing the registries.
    runtime_sources: Arc<Mutex<BTreeMap<usize, super::TypeScriptRuntimeSource>>>,
    /// The source name of the function being lowered, for runtime failures.
    function: Option<String>,
    initialization_reads: Arc<super::initialization_reads::InitializationReads>,
    retain_runtime_sources: bool,
    imported_names: Arc<BTreeMap<String, String>>,
    polymorphic_bindings: Arc<BTreeSet<String>>,
    constructors: Arc<BTreeSet<String>>,
    constructor_kinds: Arc<BTreeMap<String, u32>>,
    project_higher_kinds: bool,
    constructor_position: bool,
    type_function_scopes: Vec<Vec<u32>>,
    kind_templates: Arc<BTreeMap<String, super::TypeScriptKindConstructor>>,
    kind_requirements: Arc<Mutex<super::kinds::Requirements>>,
    closed_display_dictionaries:
        Arc<Mutex<BTreeMap<String, super::TypeScriptClosedDisplayDictionary>>>,
    value_parameters: BTreeSet<String>,
    arities: Arc<BTreeMap<String, u32>>,
    private_struct_names: Arc<BTreeSet<String>>,
    private_representation: bool,
    erased_newtypes: Arc<BTreeSet<String>>,
    /// The constructors of the ADTs and newtypes that this module declares.
    local_constructors: Arc<BTreeSet<String>>,
    foreign_scalar_results: Arc<BTreeMap<String, (usize, usize, usize)>>,
    /// The type of a call, and of a `let` bound to one, can keep the name
    /// of a type parameter that the call leaves unfixed, such as the `A` of
    /// `maybeT.fromMaybe Nothing`. Such a name names no type here, so it is
    /// written as `unknown`.
    erases_unbound_names: bool,
    /// Other types this module declares by a bare name: the opaque types of
    /// its foreign blocks and its external type bindings.
    declared_type_names: Arc<BTreeSet<String>>,
}

impl From<BTreeMap<String, String>> for TypeScriptTypeContext {
    fn from(imported_names: BTreeMap<String, String>) -> Self {
        Self {
            origin: None,
            runtime_sources: Default::default(),
            function: None,
            initialization_reads: Default::default(),
            retain_runtime_sources: false,
            imported_names: Arc::new(imported_names),
            polymorphic_bindings: Default::default(),
            constructors: Default::default(),
            constructor_kinds: Default::default(),
            project_higher_kinds: false,
            constructor_position: false,
            type_function_scopes: Vec::new(),
            kind_templates: Default::default(),
            kind_requirements: Default::default(),
            closed_display_dictionaries: Default::default(),
            value_parameters: BTreeSet::new(),
            arities: Default::default(),
            private_struct_names: Default::default(),
            private_representation: false,
            erased_newtypes: Default::default(),
            local_constructors: Default::default(),
            foreign_scalar_results: Default::default(),
            erases_unbound_names: false,
            declared_type_names: Default::default(),
        }
    }
}

// Every scope shares these tables with the module, and copies one only when a
// type parameter really hides a name in it.
fn hide(names: &mut Arc<BTreeSet<String>>, name: &str) {
    if names.contains(name) {
        Arc::make_mut(names).remove(name);
    }
}

fn hide_entry<V: Clone>(entries: &mut Arc<BTreeMap<String, V>>, name: &str) {
    if entries.contains_key(name) {
        Arc::make_mut(entries).remove(name);
    }
}

impl TypeScriptTypeContext {
    pub(super) fn with_origin(&self, origin: &crate::SourceSpan) -> Self {
        let mut context = self.clone();
        context.origin = Some(origin.clone());
        context
    }

    /// Enters the function or top-level value that `symbol` names.
    pub(super) fn in_function(mut self, symbol: &str) -> Self {
        self.function = super::names::source_name(symbol);
        self
    }

    pub(super) fn function(&self) -> Option<String> {
        self.function.clone()
    }

    pub(super) fn with_initialization_reads(
        mut self,
        reads: super::initialization_reads::InitializationReads,
    ) -> Self {
        self.initialization_reads = Arc::new(reads);
        self
    }

    /// Whether the read of `name` at `origin` can come before the top-level
    /// value it names is initialized.
    pub(super) fn reads_before_initialization(
        &self,
        name: &str,
        origin: &crate::SourceSpan,
    ) -> bool {
        self.initialization_reads
            .contains(&(origin.start, name.to_owned()))
    }

    pub(super) fn with_runtime_sources(mut self, enabled: bool) -> Self {
        self.retain_runtime_sources = enabled;
        self
    }

    pub(super) fn retains_runtime_sources(&self) -> bool {
        self.retain_runtime_sources
    }

    pub(super) fn runtime_source(&self, origin: crate::SourceSpan) -> String {
        let name = format!("$ssrg$source{}", origin.start);
        self.runtime_sources
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(origin.start)
            .or_insert_with(|| super::TypeScriptRuntimeSource {
                source: origin.source,
                start: origin.start,
                end: origin.end,
                function: self.function.clone(),
            });
        name
    }

    pub(super) fn runtime_sources(&self) -> Vec<super::TypeScriptRuntimeSource> {
        self.runtime_sources
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect()
    }

    pub(super) fn with_polymorphic_bindings(
        &self,
        symbols: impl IntoIterator<Item = String>,
    ) -> Self {
        let mut scoped = self.clone();
        Arc::make_mut(&mut scoped.polymorphic_bindings).extend(symbols);
        scoped
    }

    pub(super) fn is_polymorphic_binding(&self, symbol: &str) -> bool {
        self.polymorphic_bindings.contains(symbol)
    }

    pub(super) fn closed_display_dictionary(
        &self,
        key: String,
        factory: super::TypeScriptExpr,
    ) -> String {
        let mut entries = self
            .closed_display_dictionaries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = entries.get(&key) {
            return entry.name.clone();
        }
        let name = format!("$ssrg$closedDisplay${}", entries.len());
        entries.insert(
            key,
            super::TypeScriptClosedDisplayDictionary {
                name: name.clone(),
                factory,
            },
        );
        name
    }

    pub(super) fn closed_display_dictionaries(
        &self,
    ) -> Vec<super::TypeScriptClosedDisplayDictionary> {
        self.closed_display_dictionaries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect()
    }

    fn project_type_function(&self, value: &CoreType) -> Lowered<Option<TypeScriptType>> {
        let CoreType::TypeFunction {
            parameter_kinds,
            body,
        } = value
        else {
            return Ok(None);
        };
        let Some(key) = value.type_function_key() else {
            return Ok(None);
        };
        let identity = format!("type-function:{key}");
        let mut body_context = self.clone();
        body_context
            .type_function_scopes
            .push(parameter_kinds.clone());
        body_context.project_higher_kinds = true;
        body_context.constructor_position = false;
        let target = type_ref_from_core_type_with_erasure(body, &body_context, &[])?;
        if !crate::emit::exact_alias_target(&target) {
            return Ok(None);
        }
        let mut requirements = self
            .kind_requirements
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let name = if let Some(existing) = requirements
            .constructors
            .values()
            .find(|constructor| constructor.identity == identity)
        {
            existing.name.clone()
        } else {
            // This is a private emitted identifier, not semantic identity.
            // Reuse is checked against the complete canonical body above.
            let mut index = requirements.constructors.len();
            let name = loop {
                let candidate = format!("$ssrg$typefn${index}");
                if !requirements.constructors.contains_key(&candidate) {
                    break candidate;
                }
                index += 1;
            };
            requirements.constructors.insert(
                name.clone(),
                super::TypeScriptKindConstructor {
                    name: name.clone(),
                    identity,
                    exported: false,
                    parameters: parameter_kinds
                        .iter()
                        .enumerate()
                        .map(|(index, arity)| TypeParameter {
                            name: format!("T{index}"),
                            arity: *arity,
                        })
                        .collect(),
                    target,
                },
            );
            name
        };
        Ok(Some(TypeScriptType::KindConstructor {
            name,
            arguments: vec![None; parameter_kinds.len()],
        }))
    }

    pub(super) fn with_higher_kinds(&self) -> Self {
        let mut scoped = self.clone();
        scoped.project_higher_kinds = true;
        scoped
    }

    pub(super) fn with_constructor_position(&self) -> Self {
        let mut context = self.clone();
        context.constructor_position = true;
        context
    }

    pub(super) fn higher_kinds(&self) -> Option<super::TypeScriptKinds> {
        self.kind_requirements
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .output()
    }

    fn project_constructor(
        &self,
        key: &str,
        arguments: &[CoreType],
    ) -> Lowered<Option<TypeScriptType>> {
        let template = self
            .kind_templates
            .get(key)
            .cloned()
            .or_else(|| super::kinds::intrinsic_constructor(key));
        let (name, arity) = if let Some(template) = template {
            let arity = template.parameters.len() as u32;
            if arguments.len() > arity as usize
                || (arguments.len() == arity as usize
                    && !arguments
                        .iter()
                        .any(|argument| matches!(argument, CoreType::Hole)))
            {
                return Ok(None);
            }
            let name = template.name.clone();
            self.kind_requirements
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .constructors
                .insert(name.clone(), template);
            (name, arity)
        } else {
            let Some(&arity) = self.arities.get(key) else {
                return Ok(None);
            };
            if arguments.len() > arity as usize
                || (arguments.len() == arity as usize
                    && !arguments
                        .iter()
                        .any(|argument| matches!(argument, CoreType::Hole)))
                || crate::runtime_types::runtime_type_import(key).is_some()
            {
                return Ok(None);
            }
            let Some(imported_name) = self.imported_names.get(key) else {
                return Ok(None);
            };
            let name = super::kinds::constructor_name(imported_name);
            (name, arity)
        };
        Ok(Some(self.constructor_prefix(name, arity, arguments)?))
    }

    fn constructor_prefix(
        &self,
        name: String,
        arity: u32,
        arguments: &[CoreType],
    ) -> Lowered<TypeScriptType> {
        let slots = (0..arity as usize)
            .map(|index| {
                arguments
                    .get(index)
                    .filter(|argument| !matches!(argument, CoreType::Hole))
                    .map(|argument| {
                        type_ref_from_core_type(argument, &self.with_constructor_position())
                    })
                    .transpose()
            })
            .collect::<Lowered<Vec<_>>>()?;
        let shape = slots.iter().map(Option::is_some).collect::<Vec<_>>();
        if shape.iter().any(|fixed| *fixed) {
            self.kind_requirements
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .partials
                .entry(shape)
                .or_insert_with(|| self.origin.clone());
        }
        Ok(TypeScriptType::KindConstructor {
            name,
            arguments: slots,
        })
    }

    pub(super) fn with_runtime_type_name(mut self, canonical: String, name: String) -> Self {
        Arc::make_mut(&mut self.imported_names).insert(canonical, name);
        self
    }

    pub(super) fn with_local_constructors(mut self, adts: &[crate::CoreAdt]) -> Self {
        self.local_constructors = Arc::new(
            adts.iter()
                .flat_map(|adt| &adt.variants)
                .map(|variant| variant.symbol.clone())
                .collect(),
        );
        self
    }

    /// Whether a call of `callee` only builds a value. It cannot fail, so
    /// nothing needs its source position.
    pub(super) fn only_builds_a_value(&self, callee: &str) -> bool {
        self.is_erased_newtype(callee)
            || self.local_constructors.contains(callee)
            || crate::sum_ops::runtime_sum_constructor(callee).is_some()
    }

    pub(super) fn with_erased_newtypes(mut self, constructors: BTreeSet<String>) -> Self {
        self.erased_newtypes = Arc::new(constructors);
        self
    }

    /// Only an actual foreign declaration can bind a result to a codec slot.
    /// Matching a result display name or an unrelated argument codec is insufficient.
    pub(super) fn foreign_scalar_result(
        &self,
        callee: &str,
        argument_count: usize,
        result_type: &CoreType,
        evidence: &[crate::CoreCallEvidence],
    ) -> Option<CoreType> {
        let &(arity, slot, codec_count) = self.foreign_scalar_results.get(callee)?;
        if argument_count != arity || evidence.len() != codec_count {
            return None;
        }
        let selected = evidence.get(slot)?;
        let crate::CoreInstanceEvidence::Standard {
            identity,
            type_arguments,
            evidence_arguments,
        } = &selected.evidence
        else {
            return None;
        };
        let [result @ CoreType::ExternalNamed {
            name,
            canonical,
            arguments,
        }] = type_arguments.as_slice()
        else {
            return None;
        };
        (identity == "@seseragi/foreign-codec"
            && selected.constraint.name == "ForeignCodec"
            && selected.constraint.arguments.as_slice() == type_arguments.as_slice()
            && evidence_arguments.is_empty()
            && arguments.is_empty()
            && matches!(name.as_str(), "Unit" | "Bool" | "Int" | "Float" | "Char" | "String")
            && canonical == &format!("std/prelude::{name}")
            && matches!(result_type, CoreType::Named {name: actual, arguments} if actual == name && arguments.is_empty()))
            .then(|| result.clone())
    }

    pub(super) fn is_erased_newtype(&self, constructor: &str) -> bool {
        self.erased_newtypes.contains(constructor)
    }

    pub(super) fn with_module(mut self, module: &crate::CoreModule) -> Self {
        Arc::make_mut(&mut self.declared_type_names)
            .extend(super::foreign_opaque_type_names(&module.foreign_modules));
        Arc::make_mut(&mut self.declared_type_names).extend(
            module
                .external_type_bindings
                .iter()
                .map(|binding| binding.spelling.clone()),
        );
        for (symbol, name, visibility, parameters) in module
            .adts
            .iter()
            .map(|item| {
                (
                    &item.symbol,
                    &item.name,
                    item.visibility,
                    &item.type_parameters,
                )
            })
            .chain(module.structs.iter().map(|item| {
                (
                    &item.symbol,
                    &item.name,
                    item.visibility,
                    &item.type_parameters,
                )
            }))
            .chain(
                module
                    .aliases
                    .iter()
                    .filter(|item| item.visibility == seseragi_syntax::Visibility::Public)
                    .map(|item| {
                        (
                            &item.symbol,
                            &item.name,
                            item.visibility,
                            &item.type_parameters,
                        )
                    }),
            )
        {
            if parameters.is_empty() {
                continue;
            }
            let template = super::kinds::nominal_constructor(
                &local_name(symbol),
                symbol,
                visibility == seseragi_syntax::Visibility::Public,
                parameters,
            );
            Arc::make_mut(&mut self.kind_templates).insert(symbol.clone(), template.clone());
            Arc::make_mut(&mut self.kind_templates).insert(name.clone(), template.clone());
            if template.exported {
                self.kind_requirements
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .constructors
                    .insert(template.name.clone(), template);
            }
        }
        fn opaque_constructors(
            members: &[crate::CoreForeignMember],
            module: &str,
            exported: bool,
            out: &mut Vec<super::TypeScriptKindConstructor>,
        ) {
            for member in members {
                match member {
                    crate::CoreForeignMember::OpaqueType {
                        symbol,
                        type_parameters,
                        ..
                    } if !type_parameters.is_empty() => {
                        out.push(super::kinds::nominal_constructor(
                            &super::names::module_value_name(module, symbol),
                            symbol,
                            exported,
                            type_parameters,
                        ))
                    }
                    crate::CoreForeignMember::Namespace { members, .. } => {
                        opaque_constructors(members, module, exported, out);
                    }
                    _ => {}
                }
            }
        }
        let mut opaque = Vec::new();
        for foreign in &module.foreign_modules {
            opaque_constructors(
                &foreign.members,
                &module.module,
                foreign.visibility == seseragi_syntax::Visibility::Public,
                &mut opaque,
            );
        }
        for template in opaque {
            Arc::make_mut(&mut self.kind_templates)
                .insert(template.identity.clone(), template.clone());
            if template.exported {
                self.kind_requirements
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .constructors
                    .insert(template.name.clone(), template);
            }
        }
        fn collect(
            members: &[crate::CoreForeignMember],
            results: &mut BTreeMap<String, (usize, usize, usize)>,
        ) {
            for member in members {
                match member {
                    crate::CoreForeignMember::Function {
                        symbol,
                        mode: seseragi_syntax::ForeignCallMode::Pure,
                        type_parameters,
                        parameters,
                        return_type: CoreType::Named { name, arguments },
                        ..
                    } if arguments.is_empty() => {
                        if let Some(index) = type_parameters
                            .iter()
                            .position(|parameter| parameter.name == *name && parameter.arity == 0)
                        {
                            results.insert(
                                symbol.clone(),
                                (parameters.len(), index, type_parameters.len()),
                            );
                        }
                    }
                    crate::CoreForeignMember::Namespace { members, .. } => {
                        collect(members, results)
                    }
                    _ => {}
                }
            }
        }
        for foreign in &module.foreign_modules {
            collect(
                &foreign.members,
                Arc::make_mut(&mut self.foreign_scalar_results),
            );
        }
        for import in module
            .module_dependencies
            .iter()
            .flat_map(|dependency| &dependency.imports)
        {
            if let Some(proof) = &import.foreign_scalar_result {
                if proof.parameter_count == 0
                    || proof.type_parameter_index >= proof.type_parameter_count
                {
                    Arc::make_mut(&mut self.foreign_scalar_results)
                        .insert(import.canonical.clone(), (0, 0, 0));
                } else {
                    let incoming = (
                        proof.parameter_count,
                        proof.type_parameter_index,
                        proof.type_parameter_count,
                    );
                    match self.foreign_scalar_results.get(&import.canonical) {
                        Some(previous) if *previous != incoming => {
                            Arc::make_mut(&mut self.foreign_scalar_results)
                                .insert(import.canonical.clone(), (0, 0, 0));
                        }
                        None => {
                            Arc::make_mut(&mut self.foreign_scalar_results)
                                .insert(import.canonical.clone(), incoming);
                        }
                        _ => {}
                    }
                }
            }
        }
        for (symbol, arity) in module
            .structs
            .iter()
            .map(|item| (&item.symbol, item.type_parameters.len()))
            .chain(
                module
                    .adts
                    .iter()
                    .map(|item| (&item.symbol, item.type_parameters.len())),
            )
        {
            Arc::make_mut(&mut self.arities).insert(symbol.clone(), arity as u32);
        }
        if module.structs.iter().any(|structure| structure.opaque) {
            Arc::make_mut(&mut self.private_struct_names).extend(
                module
                    .structs
                    .iter()
                    .map(|structure| structure.symbol.clone()),
            );
            Arc::make_mut(&mut self.private_struct_names).extend(
                module
                    .structs
                    .iter()
                    .map(|structure| structure.name.clone()),
            );
        }
        for binding in module
            .external_type_bindings
            .iter()
            .chain(&module.member_type_bindings)
        {
            if let Some(arity) = binding.arity {
                Arc::make_mut(&mut self.arities).insert(binding.canonical.clone(), arity);
            }
        }
        for (name, count) in module
            .adts
            .iter()
            .map(|item| (&item.name, item.type_parameters.len()))
            .chain(
                module
                    .structs
                    .iter()
                    .map(|item| (&item.name, item.type_parameters.len())),
            )
            .chain(
                module
                    .aliases
                    .iter()
                    .map(|item| (&item.name, item.type_parameters.len())),
            )
        {
            if seseragi_semantics::prelude_type_constructor_arity(name).is_none() {
                Arc::make_mut(&mut self.arities).insert(name.clone(), count as u32);
            }
        }
        self
    }

    pub(super) fn with_private_representation(&self) -> Self {
        let mut context = self.clone();
        context.private_representation = true;
        context
    }

    pub(super) fn has_private_representations(&self) -> bool {
        !self.private_struct_names.is_empty()
    }

    pub(super) fn get(&self, canonical: &str) -> Option<&String> {
        self.imported_names.get(canonical)
    }

    pub(super) fn bound_type_names(&self) -> impl Iterator<Item = &str> {
        self.value_parameters
            .iter()
            .chain(self.constructors.iter())
            .map(String::as_str)
    }

    pub(super) fn with_parameters(&self, parameters: &[TypeParameter]) -> Self {
        let mut scoped = self.clone();
        for parameter in parameters {
            hide(&mut scoped.private_struct_names, &parameter.name);
            hide(&mut scoped.constructors, &parameter.name);
            hide_entry(&mut scoped.constructor_kinds, &parameter.name);
            hide_entry(&mut scoped.kind_templates, &parameter.name);
            hide_entry(&mut scoped.arities, &parameter.name);
            scoped.value_parameters.remove(&parameter.name);
            if parameter.is_constructor() {
                Arc::make_mut(&mut scoped.constructors).insert(parameter.name.clone());
                Arc::make_mut(&mut scoped.constructor_kinds)
                    .insert(parameter.name.clone(), parameter.arity);
            } else {
                scoped.value_parameters.insert(parameter.name.clone());
            }
        }
        scoped
    }

    /// The context for the types of a generic call, and for the annotation
    /// of a `let` bound to one. A type parameter the call leaves unfixed
    /// keeps its declared name in the checked types (`MaybeT<Array, A>` for
    /// `maybeT.fromMaybe Nothing`), and that name means nothing there. The
    /// `let` annotation and the call write it the same way, so they agree.
    pub(super) fn erasing_unbound_names(&self) -> Self {
        let mut context = self.clone();
        context.erases_unbound_names = true;
        context
    }

    /// Whether a bare type name inside a generic call names nothing here:
    /// not a type parameter in scope, a type of this module, a Prelude type
    /// or a runtime type. A name that does keeps its meaning, even when it
    /// is spelled like the unfixed parameter.
    fn names_no_type(&self, name: &str, type_constructor_parameters: &[String]) -> bool {
        self.erases_unbound_names
            && seseragi_syntax::is_identifier_spelling(name)
            && !self.value_parameters.contains(name)
            && !self.constructors.contains(name)
            && !self.constructor_kinds.contains_key(name)
            && !type_constructor_parameters
                .iter()
                .any(|parameter| parameter == name)
            && !self.arities.contains_key(name)
            && !self.declared_type_names.contains(name)
            && !self.private_struct_names.contains(name)
            && !self.kind_templates.contains_key(name)
            && !self.imported_names.contains_key(name)
            && !self.imported_names.values().any(|local| local == name)
            && seseragi_semantics::prelude_type_constructor_arity(name).is_none()
            && runtime_type_import_for_surface(name).is_none()
    }
}

pub(super) fn type_ref_from_core_expr(
    expr: &CoreExpr,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptType> {
    let origin = crate::core_expr_origin(expr).clone();
    (|| {
        Ok(match expr {
            CoreExpr::Unit { .. } => TypeScriptType::Undefined,
            CoreExpr::Integer { .. } => TypeScriptType::Number,
            CoreExpr::Float64 { .. } => TypeScriptType::Number,
            CoreExpr::String { .. } | CoreExpr::Char { .. } => TypeScriptType::String,
            CoreExpr::Template { .. } => TypeScriptType::String,
            CoreExpr::Boolean { .. } => TypeScriptType::Boolean,
            CoreExpr::Variable { type_ref, .. }
            | CoreExpr::Call { type_ref, .. }
            | CoreExpr::Lambda { type_ref, .. }
            | CoreExpr::Tuple { type_ref, .. }
            | CoreExpr::FieldAccess { type_ref, .. }
            | CoreExpr::OptionalFieldAccess { type_ref, .. }
            | CoreExpr::Record { type_ref, .. }
            | CoreExpr::Array { type_ref, .. }
            | CoreExpr::List { type_ref, .. }
            | CoreExpr::ArrayComprehension { type_ref, .. }
            | CoreExpr::ListComprehension { type_ref, .. }
            | CoreExpr::Binary { type_ref, .. }
            | CoreExpr::Unary { type_ref, .. }
            | CoreExpr::If { type_ref, .. }
            | CoreExpr::Decision { type_ref, .. }
            | CoreExpr::MonadDo { type_ref, .. } => {
                type_ref_from_core_type(type_ref, imported_types)?
            }
            CoreExpr::EffectOperation { success, .. } | CoreExpr::EffectInvoke { success, .. } => {
                type_ref_from_core_type(success, imported_types)?
            }
            CoreExpr::Sequence { result, .. } => type_ref_from_core_expr(result, imported_types)?,
        })
    })()
    .map_err(|error: crate::LoweringInternalError| error.at(&origin))
}

pub(super) fn lower_core_parameter_to_typescript(
    parameter: CoreParameter,
    imported_types: &TypeScriptTypeContext,
    type_constructor_parameters: &[String],
) -> Lowered<TypeScriptParameter> {
    Ok(TypeScriptParameter {
        name: if parameter.kind == "implicit" {
            "_unit".to_owned()
        } else {
            safe_identifier(&parameter.id)
        },
        type_name: render_typescript_type(&type_ref_from_core_type_with_erasure(
            &parameter.type_ref,
            imported_types,
            type_constructor_parameters,
        )?),
        implicit: parameter.kind == "implicit",
    })
}

pub(super) fn type_ref_from_core_type(
    type_ref: &CoreType,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptType> {
    type_ref_from_core_type_with_erasure(type_ref, imported_types, &[])
}

/// Canonical intrinsics represented directly by TypeScript, without a source
/// type import. Keep owner, scalar spelling and kind checks shared with import
/// planning. Canonical Array identity also permits an imported display alias.
pub(super) fn canonical_inline_type_name(type_ref: &CoreType) -> Option<&str> {
    let CoreType::ExternalNamed {
        name,
        canonical,
        arguments,
    } = type_ref
    else {
        return None;
    };
    match (canonical.as_str(), arguments.len()) {
        ("std/prelude::Array", 1) => return Some("Array"),
        ("std/prelude::List", 1) => return Some("List"),
        ("std/prelude::Maybe", 1) => return Some("Maybe"),
        ("std/prelude::Either", 2) => return Some("Either"),
        _ => {}
    }
    if canonical.strip_prefix("std/prelude::") != Some(name.as_str()) {
        return None;
    }
    match (name.as_str(), arguments.len()) {
        ("Bool" | "Int" | "Float" | "Char" | "String" | "Unit" | "Never", 0) => Some(name),
        _ => None,
    }
}

/// Recover an instantiated callable only when its checked declaration applies
/// a constructor parameter that TypeScript erases. Ordinary generic calls and
/// unresolved holes do not supply this proof.
pub(super) fn instantiated_hkt_callee(
    signature: &crate::CoreCallSignature,
    arguments: &[TypeScriptType],
    result: &TypeScriptType,
) -> Option<TypeScriptType> {
    fn applied_constructor(ty: &CoreType, parameters: &[TypeParameter]) -> Option<bool> {
        let (applied, children): (bool, Vec<&CoreType>) = match ty {
            CoreType::TypeFunction { .. } | CoreType::TypeFunctionParameter { .. } => return None,
            CoreType::Named { name, arguments } => {
                let parameter = parameters.iter().find(|p| p.name == *name);
                if parameter
                    .is_some_and(|p| !arguments.is_empty() && p.arity as usize != arguments.len())
                {
                    return None;
                }
                (
                    parameter.is_some_and(|p| p.is_constructor() && !arguments.is_empty()),
                    arguments.iter().collect(),
                )
            }
            CoreType::ExternalNamed { arguments, .. } => (false, arguments.iter().collect()),
            CoreType::Function { parameter, result } => (false, vec![parameter, result]),
            CoreType::Tuple { elements } => (false, elements.iter().collect()),
            CoreType::Record { fields, .. } => {
                (false, fields.iter().map(|f| &f.type_ref).collect())
            }
            CoreType::RequirementMerge { operands } => (false, operands.iter().collect()),
            CoreType::Hole => return None,
        };
        children.into_iter().try_fold(applied, |found, ty| {
            Some(found | applied_constructor(ty, parameters)?)
        })
    }
    let binders = signature
        .type_parameters
        .iter()
        .map(|p| &p.name)
        .collect::<BTreeSet<_>>();
    if binders.len() != signature.type_parameters.len()
        || signature
            .parameters
            .iter()
            .chain(std::iter::once(&signature.result))
            .try_fold(false, |found, ty| {
                Some(found | applied_constructor(ty, &signature.type_parameters)?)
            })
            != Some(true)
    {
        return None;
    }
    // Use only instantiated call-site types here. A declaration can mention
    // private nominal types or different generic binders that are not in the
    // caller's annotation scope. No declaration name is imported or inferred.
    Some(
        arguments
            .iter()
            .rev()
            .fold(result.clone(), |result, parameter| {
                TypeScriptType::Function {
                    parameter: Box::new(parameter.clone()),
                    result: Box::new(result),
                }
            }),
    )
}

pub(super) fn type_ref_from_core_type_with_erasure(
    type_ref: &CoreType,
    imported_types: &TypeScriptTypeContext,
    type_constructor_parameters: &[String],
) -> Lowered<TypeScriptType> {
    let in_kind_position = imported_types.constructor_position;
    let value_context;
    let imported_types = if in_kind_position {
        value_context = {
            let mut context = imported_types.clone();
            context.constructor_position = false;
            context
        };
        &value_context
    } else {
        imported_types
    };
    match type_ref {
        CoreType::Named { name, arguments }
            if arguments.is_empty()
                && imported_types.names_no_type(name, type_constructor_parameters) =>
        {
            return Ok(TypeScriptType::Unknown);
        }
        CoreType::Named { name, arguments } => {
            if let Some(&arity) = imported_types.constructor_kinds.get(name) {
                if arguments.is_empty() {
                    return Ok(TypeScriptType::Reference {
                        name: name.clone(),
                        arguments: vec![],
                    });
                }
                if imported_types.project_higher_kinds || in_kind_position {
                    if arguments.len() < arity as usize
                        || (in_kind_position
                            && arguments.len() == arity as usize
                            && arguments
                                .iter()
                                .any(|argument| matches!(argument, CoreType::Hole)))
                    {
                        return imported_types.constructor_prefix(name.clone(), arity, arguments);
                    }
                    if imported_types.project_higher_kinds && arguments.len() == arity as usize {
                        imported_types
                            .kind_requirements
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .application = true;
                        return Ok(TypeScriptType::KindApplication {
                            constructor: name.clone(),
                            arguments: arguments
                                .iter()
                                .map(|arg| type_ref_from_core_type(arg, imported_types))
                                .collect::<Lowered<Vec<_>>>()?,
                        });
                    }
                }
                // The ordinary erased function/dictionary ABI remains separate
                // from exact data declarations. A name alone proves no kind.
                return Ok(TypeScriptType::Unknown);
            }
            if in_kind_position && !imported_types.value_parameters.contains(name) {
                if let Some(projected) = imported_types.project_constructor(name, arguments)? {
                    return Ok(projected);
                }
                if !imported_types.arities.contains_key(name) {
                    if let Some(projected) = imported_types
                        .project_constructor(&format!("std/prelude::{name}"), arguments)?
                    {
                        return Ok(projected);
                    }
                }
            }
        }
        CoreType::ExternalNamed {
            canonical,
            arguments,
            ..
        } if in_kind_position => {
            if let Some(projected) = imported_types.project_constructor(canonical, arguments)? {
                return Ok(projected);
            }
        }
        _ => {}
    }
    Ok(match type_ref {
        CoreType::TypeFunction { .. } => imported_types
            .project_type_function(type_ref)?
            .unwrap_or(TypeScriptType::Unknown),
        CoreType::TypeFunctionParameter { depth, index } => {
            if *depth == 0
                && imported_types
                    .type_function_scopes
                    .last()
                    .and_then(|scope| scope.get(*index as usize))
                    .is_some_and(|kind| *kind == 0)
            {
                TypeScriptType::KindArgument {
                    index: *index as usize,
                }
            } else {
                TypeScriptType::Unknown
            }
        }
        CoreType::Named { name, arguments }
            if arguments.is_empty() && imported_types.value_parameters.contains(name) =>
        {
            TypeScriptType::Reference {
                name: name.clone(),
                arguments: Vec::new(),
            }
        }
        // A source constructor is a kind, not a TypeScript value type. Erase
        // unsaturated heads in value positions using declaration metadata.
        // Selected dictionary type arguments use constructor positions.
        CoreType::Named { name, arguments }
            if imported_types
                .arities
                .get(name)
                .copied()
                .or_else(|| seseragi_semantics::prelude_type_constructor_arity(name))
                .is_some_and(|arity| arguments.len() < arity as usize) =>
        {
            TypeScriptType::Unknown
        }
        CoreType::ExternalNamed {
            canonical,
            arguments,
            ..
        } if imported_types
            .arities
            .get(canonical)
            .is_some_and(|arity| arguments.len() < *arity as usize) =>
        {
            TypeScriptType::Unknown
        }
        CoreType::Named { name, arguments }
            if !arguments.is_empty()
                && (imported_types.constructors.contains(name)
                    || type_constructor_parameters
                        .iter()
                        .any(|parameter| parameter == name)) =>
        {
            TypeScriptType::Unknown
        }
        CoreType::Named { name, arguments } if name == "Int" && arguments.is_empty() => {
            TypeScriptType::Number
        }
        CoreType::Named { name, arguments } if name == "Float" && arguments.is_empty() => {
            TypeScriptType::Number
        }
        CoreType::Named { name, arguments } if name == "String" && arguments.is_empty() => {
            TypeScriptType::String
        }
        CoreType::Named { name, arguments } if name == "Char" && arguments.is_empty() => {
            TypeScriptType::String
        }
        CoreType::Named { name, arguments } if name == "Bool" && arguments.is_empty() => {
            TypeScriptType::Boolean
        }
        CoreType::Named { name, arguments } if name == "Unit" && arguments.is_empty() => {
            TypeScriptType::Undefined
        }
        CoreType::Named { name, arguments } if name == "Never" && arguments.is_empty() => {
            TypeScriptType::Never
        }
        CoreType::Named { name, arguments } if name == "Ordering" && arguments.is_empty() => {
            TypeScriptType::Ordering
        }
        CoreType::Named { name, arguments } if name == "Maybe" && arguments.len() == 1 => {
            TypeScriptType::Maybe {
                element: Box::new(type_ref_from_core_type_with_erasure(
                    &arguments[0],
                    imported_types,
                    type_constructor_parameters,
                )?),
            }
        }
        CoreType::Named { name, arguments } if name == "Either" && arguments.len() == 2 => {
            TypeScriptType::Either {
                error: Box::new(type_ref_from_core_type_with_erasure(
                    &arguments[0],
                    imported_types,
                    type_constructor_parameters,
                )?),
                value: Box::new(type_ref_from_core_type_with_erasure(
                    &arguments[1],
                    imported_types,
                    type_constructor_parameters,
                )?),
            }
        }
        CoreType::Named { name, arguments } if name == "Array" && arguments.len() == 1 => {
            TypeScriptType::Array {
                element: Box::new(type_ref_from_core_type_with_erasure(
                    &arguments[0],
                    imported_types,
                    type_constructor_parameters,
                )?),
            }
        }
        CoreType::Named { name, arguments } if name == "List" && arguments.len() == 1 => {
            let element = type_ref_from_core_type_with_erasure(
                &arguments[0],
                imported_types,
                type_constructor_parameters,
            )?;
            match imported_types.imported_names.get("std/prelude::List") {
                Some(alias) if alias != "List" => TypeScriptType::Reference {
                    name: alias.clone(),
                    arguments: vec![element],
                },
                _ => TypeScriptType::List {
                    element: Box::new(element),
                },
            }
        }
        CoreType::Named { name, arguments }
            if name == "Range"
                && matches!(
                    arguments.as_slice(),
                    [CoreType::Named { name, arguments }] if name == "Int" && arguments.is_empty()
                ) =>
        {
            TypeScriptType::Range
        }
        CoreType::Named { name, arguments } if name == "Range" && arguments.len() == 1 => {
            let bound = type_ref_from_core_type_with_erasure(
                &arguments[0],
                imported_types,
                type_constructor_parameters,
            )?;
            TypeScriptType::Record {
                fields: vec![
                    super::TypeScriptRecordTypeField {
                        name: "start".to_owned(),
                        optional: false,
                        type_ref: bound.clone(),
                    },
                    super::TypeScriptRecordTypeField {
                        name: "end".to_owned(),
                        optional: false,
                        type_ref: bound,
                    },
                    super::TypeScriptRecordTypeField {
                        name: "inclusive".to_owned(),
                        optional: false,
                        type_ref: TypeScriptType::Boolean,
                    },
                ],
            }
        }
        CoreType::Named { name, arguments }
            if imported_types.private_representation
                && imported_types.private_struct_names.contains(name) =>
        {
            TypeScriptType::Reference {
                name: private_representation_name(&local_name(name)),
                arguments: arguments
                    .iter()
                    .map(|argument| {
                        type_ref_from_core_type_with_erasure(
                            argument,
                            &imported_types.with_constructor_position(),
                            type_constructor_parameters,
                        )
                    })
                    .collect::<Lowered<Vec<_>>>()?,
            }
        }
        CoreType::Named { name, arguments } => TypeScriptType::Reference {
            // A module's own type spelled Effect carries its canonical owner,
            // so the bare spelling is the Prelude type under its import alias.
            name: (name == "Effect" && arguments.len() == 3)
                .then(|| imported_types.get("std/prelude::Effect").cloned())
                .flatten()
                .or_else(|| {
                    runtime_type_import_for_surface(name)
                        .map(|type_import| safe_identifier(type_import.export_name))
                })
                .unwrap_or_else(|| local_name(name)),
            arguments: arguments
                .iter()
                .map(|argument| {
                    type_ref_from_core_type_with_erasure(
                        argument,
                        &imported_types.with_constructor_position(),
                        type_constructor_parameters,
                    )
                })
                .collect::<Lowered<Vec<_>>>()?,
        },
        CoreType::ExternalNamed {
            name,
            canonical,
            arguments,
        } if imported_types.private_representation
            && imported_types.private_struct_names.contains(canonical) =>
        {
            TypeScriptType::Reference {
                name: private_representation_name(&local_name(name)),
                arguments: arguments
                    .iter()
                    .map(|argument| {
                        type_ref_from_core_type_with_erasure(
                            argument,
                            &imported_types.with_constructor_position(),
                            type_constructor_parameters,
                        )
                    })
                    .collect::<Lowered<Vec<_>>>()?,
            }
        }
        // Instance selection can preserve primitive identity canonically when
        // its display name is shadowed. These builtins need no external import,
        // and must bypass lexical nominal/type-parameter name translation.
        CoreType::ExternalNamed {
            name, arguments, ..
        } if arguments.is_empty() && canonical_inline_type_name(type_ref).is_some() => {
            match name.as_str() {
                "Bool" => TypeScriptType::Boolean,
                "Int" | "Float" => TypeScriptType::Number,
                "Char" | "String" => TypeScriptType::String,
                "Unit" => TypeScriptType::Undefined,
                "Never" => TypeScriptType::Never,
                _ => {
                    return Err(type_error(
                        "canonical inline scalar must have a TypeScript representation",
                    ))
                }
            }
        }
        CoreType::ExternalNamed { arguments, .. }
            if canonical_inline_type_name(type_ref) == Some("Array") =>
        {
            TypeScriptType::Array {
                element: Box::new(type_ref_from_core_type_with_erasure(
                    &arguments[0],
                    imported_types,
                    type_constructor_parameters,
                )?),
            }
        }
        CoreType::ExternalNamed { arguments, .. }
            if canonical_inline_type_name(type_ref) == Some("List") =>
        {
            let element = type_ref_from_core_type_with_erasure(
                &arguments[0],
                imported_types,
                type_constructor_parameters,
            )?;
            match imported_types.imported_names.get("std/prelude::List") {
                Some(alias) if alias != "List" => TypeScriptType::Reference {
                    name: alias.clone(),
                    arguments: vec![element],
                },
                _ => TypeScriptType::List {
                    element: Box::new(element),
                },
            }
        }
        CoreType::ExternalNamed { arguments, .. }
            if canonical_inline_type_name(type_ref) == Some("Maybe") =>
        {
            TypeScriptType::Maybe {
                element: Box::new(type_ref_from_core_type_with_erasure(
                    &arguments[0],
                    imported_types,
                    type_constructor_parameters,
                )?),
            }
        }
        CoreType::ExternalNamed { arguments, .. }
            if canonical_inline_type_name(type_ref) == Some("Either") =>
        {
            TypeScriptType::Either {
                error: Box::new(type_ref_from_core_type_with_erasure(
                    &arguments[0],
                    imported_types,
                    type_constructor_parameters,
                )?),
                value: Box::new(type_ref_from_core_type_with_erasure(
                    &arguments[1],
                    imported_types,
                    type_constructor_parameters,
                )?),
            }
        }
        CoreType::ExternalNamed {
            canonical,
            arguments,
            ..
        } => TypeScriptType::Reference {
            name: imported_types.get(canonical).cloned().ok_or_else(|| {
                type_error("external type must have a validated module import binding")
            })?,
            arguments: arguments
                .iter()
                .map(|argument| {
                    type_ref_from_core_type_with_erasure(
                        argument,
                        &imported_types.with_constructor_position(),
                        type_constructor_parameters,
                    )
                })
                .collect::<Lowered<Vec<_>>>()?,
        },
        CoreType::Tuple { elements } => TypeScriptType::Tuple {
            elements: elements
                .iter()
                .map(|element| {
                    type_ref_from_core_type_with_erasure(
                        element,
                        imported_types,
                        type_constructor_parameters,
                    )
                })
                .collect::<Lowered<Vec<_>>>()?,
        },
        CoreType::Record { fields, .. } => TypeScriptType::Record {
            fields: fields
                .iter()
                .map(|field| {
                    Ok(super::TypeScriptRecordTypeField {
                        name: field.name.clone(),
                        optional: field.optional,
                        type_ref: type_ref_from_core_type_with_erasure(
                            &field.type_ref,
                            imported_types,
                            type_constructor_parameters,
                        )?,
                    })
                })
                .collect::<Lowered<Vec<_>>>()?,
        },
        CoreType::Function { parameter, result } => TypeScriptType::Function {
            parameter: Box::new(type_ref_from_core_type_with_erasure(
                parameter,
                imported_types,
                type_constructor_parameters,
            )?),
            result: Box::new(type_ref_from_core_type_with_erasure(
                result,
                imported_types,
                type_constructor_parameters,
            )?),
        },
        CoreType::RequirementMerge { operands } => TypeScriptType::Intersection {
            operands: operands
                .iter()
                .map(|operand| {
                    type_ref_from_core_type_with_erasure(
                        operand,
                        imported_types,
                        type_constructor_parameters,
                    )
                })
                .collect::<Lowered<Vec<_>>>()?,
        },
        CoreType::Hole => TypeScriptType::Unknown,
    })
}

pub(crate) fn render_typescript_type(type_ref: &TypeScriptType) -> String {
    render_type(type_ref, false)
}

/// A generic helper supplies checked witness slots to inline object bodies.
/// TypeScript's polymorphic `this` is not in scope inside those object types.
pub(crate) fn render_typescript_kind_body(type_ref: &TypeScriptType) -> String {
    render_type(type_ref, true)
}

fn render_type(type_ref: &TypeScriptType, kind_parameters: bool) -> String {
    let render = |value: &TypeScriptType| render_type(value, kind_parameters);
    match type_ref {
        TypeScriptType::Bigint => "bigint".to_owned(),
        TypeScriptType::Number => "number".to_owned(),
        TypeScriptType::Boolean => "boolean".to_owned(),
        TypeScriptType::String => "string".to_owned(),
        TypeScriptType::Undefined => "undefined".to_owned(),
        TypeScriptType::Never => "never".to_owned(),
        TypeScriptType::Ordering => {
            "{ readonly tag: \"Less\" } | { readonly tag: \"Equal\" } | { readonly tag: \"Greater\" }"
                .to_owned()
        }
        TypeScriptType::Unknown => "unknown".to_owned(),
        TypeScriptType::KindArgument { index } => if kind_parameters { format!("$ssrg$T{index}") } else { format!("this[\"args\"][{index}]") },
        TypeScriptType::KindConstructor { name, arguments } if arguments.iter().any(Option::is_some) => format!(
            "{}<{}>", super::kinds::partial_name(&arguments.iter().map(Option::is_some).collect::<Vec<_>>()),
            std::iter::once(name.clone()).chain(arguments.iter().flatten().map(render)).collect::<Vec<_>>().join(", ")
        ),
        TypeScriptType::KindConstructor { name, .. } => name.clone(),
        TypeScriptType::KindApplication { constructor, arguments } => format!(
            "$ssrg$Apply<{constructor}, readonly [{}]>",
            arguments.iter().map(render).collect::<Vec<_>>().join(", ")
        ),
        TypeScriptType::Reference { name, arguments } if arguments.is_empty() => name.clone(),
        TypeScriptType::Reference { name, arguments } => format!(
            "{name}<{}>",
            arguments
                .iter()
                .map(render)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        TypeScriptType::Maybe { element } => {
            format!(
                "{{ readonly tag: \"Nothing\" }} | {{ readonly tag: \"Just\"; readonly value: {} }}",
                render(element)
            )
        }
        TypeScriptType::Either { error, value } => {
            format!(
                "{{ readonly tag: \"Left\"; readonly value: {} }} | {{ readonly tag: \"Right\"; readonly value: {} }}",
                render(error),
                render(value)
            )
        }
        TypeScriptType::Tuple { elements } => format!(
            "readonly [{}]",
            elements
                .iter()
                .map(render)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        TypeScriptType::Record { fields } => format!(
            "{{ {}{} }}",
            fields
                .iter()
                .map(|field| format!(
                    "readonly {}{}: {}",
                    format!("{:?}", field.name),
                    if field.optional { "?" } else { "" },
                    render(&field.type_ref)
                ))
                .collect::<Vec<_>>()
                .join("; "),
            if !fields.is_empty() && fields.iter().all(|field| field.optional) {
                "; readonly [key: string]: unknown"
            } else {
                ""
            }
        ),
        TypeScriptType::Array { element } => {
            format!("ReadonlyArray<{}>", render(element))
        }
        TypeScriptType::List { element } => {
            format!("List<{}>", render(element))
        }
        TypeScriptType::Range => {
            "Readonly<{ start: number; end: number; inclusive: boolean }>".to_owned()
        }
        TypeScriptType::Function { parameter, result } => format!(
            "(argument: {}) => {}",
            render(parameter),
            render(result)
        ),
        TypeScriptType::Intersection { operands } => operands
            .iter()
            .map(render)
            .collect::<Vec<_>>()
            .join(" & "),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn foreign_scalar_result_uses_only_the_declared_codec_slot_and_exact_proof() {
        let context = super::TypeScriptTypeContext {
            foreign_scalar_results: std::sync::Arc::new(
                [("fixture::pick".to_owned(), (2, 1, 2))]
                    .into_iter()
                    .collect(),
            ),
            ..Default::default()
        };
        let scalar = |name: &str| crate::CoreType::ExternalNamed {
            name: name.into(),
            canonical: format!("std/prelude::{name}"),
            arguments: Vec::new(),
        };
        let evidence = |name: &str| crate::CoreCallEvidence {
            constraint: crate::CoreInstanceConstraint {
                name: "ForeignCodec".into(),
                trait_identity: None,
                arguments: vec![scalar(name)],
            },
            evidence: crate::CoreInstanceEvidence::Standard {
                identity: "@seseragi/foreign-codec".into(),
                type_arguments: vec![scalar(name)],
                evidence_arguments: Vec::new(),
            },
        };
        let selected = vec![evidence("String"), evidence("Bool")];
        let result = crate::CoreType::Named {
            name: "Bool".into(),
            arguments: Vec::new(),
        };
        assert_eq!(
            context.foreign_scalar_result("fixture::pick", 2, &result, &selected),
            Some(scalar("Bool"))
        );
        assert!(context
            .foreign_scalar_result("fixture::pick", 1, &result, &selected)
            .is_none());
        assert!(context
            .foreign_scalar_result("fixture::unknown", 2, &result, &selected)
            .is_none());
        assert!(context
            .foreign_scalar_result("fixture::pick", 2, &result, &selected[..1])
            .is_none());
        let wrong_result = crate::CoreType::Named {
            name: "String".into(),
            arguments: Vec::new(),
        };
        assert!(context
            .foreign_scalar_result("fixture::pick", 2, &wrong_result, &selected)
            .is_none());
        let mut forged = selected.clone();
        let crate::CoreInstanceEvidence::Standard { identity, .. } = &mut forged[1].evidence else {
            unreachable!()
        };
        *identity = "user::ForeignCodec".into();
        assert!(context
            .foreign_scalar_result("fixture::pick", 2, &result, &forged)
            .is_none());
        let mut mismatched = selected;
        mismatched[1].constraint.arguments = vec![scalar("String")];
        assert!(context
            .foreign_scalar_result("fixture::pick", 2, &result, &mismatched)
            .is_none());
    }

    use super::{
        instantiated_hkt_callee, lower_core_parameter_to_typescript, render_typescript_type,
        type_ref_from_core_type, CoreParameter, CoreType,
    };
    use crate::TypeScriptType;
    use seseragi_syntax::TypeParameter;

    #[test]
    fn poisoned_registries_retain_complete_entries_and_accept_new_ones() {
        use std::sync::Mutex;
        fn poison<T>(mutex: &Mutex<T>) {
            assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _guard = mutex.lock().expect("initially healthy registry");
                panic!("poison a complete registry");
            }))
            .is_err());
            assert!(mutex.is_poisoned());
        }
        let origin = crate::SourceSpan {
            source: "cache.ssrg".into(),
            start: 2,
            end: 5,
        };
        let context = super::TypeScriptTypeContext::default().with_origin(&origin);
        let source_name = context.runtime_source(origin.clone());
        let dictionary = crate::TypeScriptExpr::RuntimeReference {
            name: "display".into(),
        };
        let first = context.closed_display_dictionary("first".into(), dictionary.clone());
        let int = CoreType::Named {
            name: "Int".into(),
            arguments: vec![],
        };
        let partial = context
            .constructor_prefix("Pair".into(), 2, &[int.clone()])
            .unwrap();
        poison(&context.runtime_sources);
        poison(&context.closed_display_dictionaries);
        poison(&context.kind_requirements);
        assert_eq!(context.runtime_source(origin.clone()), source_name);
        assert_eq!(
            context.runtime_sources(),
            [crate::TypeScriptRuntimeSource {
                source: origin.source.clone(),
                start: origin.start,
                end: origin.end,
                function: None,
            }]
        );
        assert_eq!(
            context.closed_display_dictionary("first".into(), dictionary.clone()),
            first
        );
        let second = context.closed_display_dictionary("second".into(), dictionary);
        assert_ne!(first, second);
        assert_eq!(context.closed_display_dictionaries().len(), 2);
        assert_eq!(
            context
                .constructor_prefix("Pair".into(), 2, &[int])
                .unwrap(),
            partial
        );
        let kinds = context.higher_kinds().expect("partial witness retained");
        assert_eq!(kinds.partials.len(), 1);
        assert_eq!(kinds.partials[0], [true, false]);
        assert_eq!(kinds.partial_origins[0], Some(origin));
        let later = crate::SourceSpan {
            source: "cache.ssrg".into(),
            start: 10,
            end: 12,
        };
        context.runtime_source(later);
        assert_eq!(context.runtime_sources().len(), 2);
    }

    #[test]
    fn generic_call_types_write_unbound_names_as_unknown() {
        let named = |name: &str| CoreType::Named {
            name: name.into(),
            arguments: vec![],
        };
        let maybe = |element| CoreType::Named {
            name: "Maybe".into(),
            arguments: vec![element],
        };
        let mut context = super::TypeScriptTypeContext::default();
        std::sync::Arc::make_mut(&mut context.arities).insert("Tag".into(), 0);
        let call = context.erasing_unbound_names();
        let scoped = call.with_parameters(&[TypeParameter::value("B")]);
        let reference = |name: &str| TypeScriptType::Maybe {
            element: Box::new(TypeScriptType::Reference {
                name: name.into(),
                arguments: vec![],
            }),
        };
        let lowered = |ty: &CoreType, context| {
            type_ref_from_core_type(ty, context).expect("valid test lowering input")
        };
        // The `A` of `wrap Nothing` names nothing at the call site, nor
        // does a name with a combining mark that the lexer accepts.
        for name in ["A", "A\u{35C}"] {
            assert_eq!(
                lowered(&maybe(named(name)), &call),
                TypeScriptType::Maybe {
                    element: Box::new(TypeScriptType::Unknown),
                }
            );
        }
        // Outside a generic call the name is written as it is.
        assert_eq!(lowered(&maybe(named("A")), &context), reference("A"));
        // A type parameter in scope or a type of the module keeps its name.
        assert_eq!(lowered(&maybe(named("B")), &scoped), reference("B"));
        assert_eq!(lowered(&maybe(named("Tag")), &call), reference("Tag"));
        assert_eq!(
            lowered(&maybe(named("Int")), &call),
            TypeScriptType::Maybe {
                element: Box::new(TypeScriptType::Number),
            }
        );
    }

    #[test]
    fn canonical_array_evidence_bypasses_local_and_parameter_name_translation() {
        let element = CoreType::ExternalNamed {
            name: "Int".into(),
            canonical: "std/prelude::Int".into(),
            arguments: vec![],
        };
        let mut context = super::TypeScriptTypeContext::default();
        context.value_parameters.insert("Array".into());
        context.value_parameters.insert("Int".into());
        for spelling in ["Array", "Vector"] {
            let ty = CoreType::ExternalNamed {
                name: spelling.into(),
                canonical: "std/prelude::Array".into(),
                arguments: vec![element.clone()],
            };
            assert_eq!(
                type_ref_from_core_type(&ty, &context).expect("valid test lowering input"),
                TypeScriptType::Array {
                    element: Box::new(TypeScriptType::Number),
                }
            );
        }
        for (canonical, arguments) in [
            ("user::Array", vec![element.clone()]),
            ("std/prelude::Array", vec![]),
            ("std/prelude::Array", vec![element.clone(), element]),
        ] {
            let ty = CoreType::ExternalNamed {
                name: "Array".into(),
                canonical: canonical.into(),
                arguments,
            };
            let error = type_ref_from_core_type(&ty, &context).unwrap_err();
            assert_eq!(error.stage, crate::LoweringStage::Type);
            assert_eq!(
                error.kind,
                crate::LoweringInternalErrorKind::MissingTypeInformation
            );
        }
    }

    #[test]
    fn canonical_primitive_evidence_types_lower_without_external_imports() {
        for (name, expected) in [
            ("Bool", TypeScriptType::Boolean),
            ("Int", TypeScriptType::Number),
            ("Float", TypeScriptType::Number),
            ("Char", TypeScriptType::String),
            ("String", TypeScriptType::String),
            ("Unit", TypeScriptType::Undefined),
        ] {
            let ty = CoreType::ExternalNamed {
                name: name.into(),
                canonical: format!("std/prelude::{name}"),
                arguments: Vec::new(),
            };
            assert_eq!(
                type_ref_from_core_type(&ty, &Default::default())
                    .expect("valid test lowering input"),
                expected
            );
        }
    }

    #[test]
    fn external_evidence_types_cannot_claim_a_mismatched_or_parameterized_primitive() {
        for (name, canonical, arguments) in [
            ("Float", "malicious/prelude::Float", Vec::new()),
            ("Bool", "std/prelude::Float", Vec::new()),
            (
                "Float",
                "std/prelude::Float",
                vec![CoreType::Named {
                    name: "Int".into(),
                    arguments: Vec::new(),
                }],
            ),
            ("Unknown", "std/prelude::Unknown", Vec::new()),
        ] {
            let ty = CoreType::ExternalNamed {
                name: name.into(),
                canonical: canonical.into(),
                arguments,
            };
            let error = type_ref_from_core_type(&ty, &Default::default()).unwrap_err();
            assert_eq!(error.stage, crate::LoweringStage::Type, "{ty:?}");
            assert_eq!(
                error.kind,
                crate::LoweringInternalErrorKind::MissingTypeInformation,
                "{ty:?}"
            );
        }
    }

    #[test]
    fn renders_qualified_nominal_types_with_local_backend_names() {
        let type_ref = CoreType::Named {
            name: "artifact/domain::Hand".to_owned(),
            arguments: Vec::new(),
        };

        assert_eq!(
            render_typescript_type(
                &type_ref_from_core_type(&type_ref, &Default::default())
                    .expect("valid test lowering input")
            ),
            "Hand"
        );
    }

    #[test]
    fn renders_maybe_as_a_tagged_union() {
        let type_ref = CoreType::Named {
            name: "Maybe".to_owned(),
            arguments: vec![CoreType::Named {
                name: "String".to_owned(),
                arguments: Vec::new(),
            }],
        };

        assert_eq!(
            type_ref_from_core_type(&type_ref, &Default::default())
                .expect("valid test lowering input"),
            TypeScriptType::Maybe {
                element: Box::new(TypeScriptType::String),
            }
        );
        assert_eq!(
            render_typescript_type(
                &type_ref_from_core_type(&type_ref, &Default::default())
                    .expect("valid test lowering input")
            ),
            "{ readonly tag: \"Nothing\" } | { readonly tag: \"Just\"; readonly value: string }"
        );
    }

    #[test]
    fn renders_either_as_a_tagged_union() {
        let type_ref = CoreType::Named {
            name: "Either".to_owned(),
            arguments: vec![
                CoreType::Named {
                    name: "InputError".to_owned(),
                    arguments: Vec::new(),
                },
                CoreType::Named {
                    name: "String".to_owned(),
                    arguments: Vec::new(),
                },
            ],
        };

        assert_eq!(
            type_ref_from_core_type(&type_ref, &Default::default())
                .expect("valid test lowering input"),
            TypeScriptType::Either {
                error: Box::new(TypeScriptType::Reference {
                    name: "InputError".to_owned(),
                    arguments: Vec::new(),
                }),
                value: Box::new(TypeScriptType::String),
            }
        );
        assert_eq!(
            render_typescript_type(&type_ref_from_core_type(&type_ref, &Default::default()).expect("valid test lowering input")),
            "{ readonly tag: \"Left\"; readonly value: InputError } | { readonly tag: \"Right\"; readonly value: string }"
        );
    }

    #[test]
    fn renders_never_as_the_typescript_bottom_type() {
        let type_ref = CoreType::Named {
            name: "Never".to_owned(),
            arguments: Vec::new(),
        };

        assert_eq!(
            type_ref_from_core_type(&type_ref, &Default::default())
                .expect("valid test lowering input"),
            TypeScriptType::Never
        );
        assert_eq!(
            render_typescript_type(
                &type_ref_from_core_type(&type_ref, &Default::default())
                    .expect("valid test lowering input")
            ),
            "never"
        );
    }

    #[test]
    fn renders_float_as_the_typescript_number_type() {
        let type_ref = CoreType::Named {
            name: "Float".to_owned(),
            arguments: Vec::new(),
        };

        assert_eq!(
            type_ref_from_core_type(&type_ref, &Default::default())
                .expect("valid test lowering input"),
            TypeScriptType::Number
        );
        assert_eq!(
            render_typescript_type(
                &type_ref_from_core_type(&type_ref, &Default::default())
                    .expect("valid test lowering input")
            ),
            "number"
        );
    }

    #[test]
    fn erases_higher_kinded_parameter_applications_at_the_typescript_boundary() {
        let parameter = CoreParameter {
            id: "value".to_owned(),
            kind: "named".to_owned(),
            type_ref: CoreType::Named {
                name: "F".to_owned(),
                arguments: vec![CoreType::Named {
                    name: "A".to_owned(),
                    arguments: Vec::new(),
                }],
            },
        };

        let lowered =
            lower_core_parameter_to_typescript(parameter, &Default::default(), &["F".to_owned()])
                .expect("valid test lowering input");

        assert_eq!(lowered.type_name, "unknown");
    }

    #[test]
    fn instantiates_hkt_calls_from_checked_arguments_and_result_only() {
        let signature = crate::CoreCallSignature {
            argument_types: vec![],
            instantiated_type_arguments: Vec::new(),
            type_parameters: vec![
                TypeParameter::constructor("F", 1),
                TypeParameter::value("A"),
            ],
            parameters: vec![CoreType::Named {
                name: "F".into(),
                arguments: vec![CoreType::Named {
                    name: "A".into(),
                    arguments: vec![],
                }],
            }],
            result: CoreType::Named {
                name: "F".into(),
                arguments: vec![CoreType::Named {
                    name: "A".into(),
                    arguments: vec![],
                }],
            },
        };
        let checked = TypeScriptType::Reference {
            name: "Foreign".into(),
            arguments: vec![TypeScriptType::String, TypeScriptType::Number],
        };
        assert_eq!(
            instantiated_hkt_callee(&signature, std::slice::from_ref(&checked), &checked),
            Some(TypeScriptType::Function {
                parameter: Box::new(checked.clone()),
                result: Box::new(checked.clone())
            })
        );
        let partial = TypeScriptType::Function {
            parameter: Box::new(TypeScriptType::Boolean),
            result: Box::new(checked),
        };
        assert_eq!(
            instantiated_hkt_callee(&signature, &[], &partial),
            Some(partial)
        );
    }

    #[test]
    fn hkt_projection_does_not_infer_binders_from_names_holes_or_wrong_kinds() {
        let named = |name: &str, arguments| CoreType::Named {
            name: name.into(),
            arguments,
        };
        let base = crate::CoreCallSignature {
            argument_types: vec![],
            instantiated_type_arguments: Vec::new(),
            type_parameters: vec![
                TypeParameter::constructor("F", 1),
                TypeParameter::value("A"),
            ],
            parameters: vec![named("F", vec![named("A", vec![])])],
            result: named("A", vec![]),
        };
        let mut ordinary = base.clone();
        ordinary.type_parameters[0] = TypeParameter::value("F");
        let mut wrong_kind = base.clone();
        wrong_kind.type_parameters[0] = TypeParameter::constructor("F", 2);
        let mut duplicate = base.clone();
        duplicate.type_parameters.push(TypeParameter::value("F"));
        let mut hole = base.clone();
        hole.result = CoreType::Hole;
        let mut child_hole = base.clone();
        child_hole.parameters = vec![named("F", vec![CoreType::Hole])];
        let mut nominal = base.clone();
        nominal.parameters = vec![CoreType::ExternalNamed {
            name: "F".into(),
            canonical: "other/owner::F".into(),
            arguments: vec![named("A", vec![])],
        }];
        let mut phantom = base.clone();
        phantom.parameters = vec![named("A", vec![])];
        for signature in [
            ordinary, wrong_kind, duplicate, hole, child_hole, nominal, phantom,
        ] {
            assert_eq!(
                instantiated_hkt_callee(
                    &signature,
                    &[TypeScriptType::Number],
                    &TypeScriptType::Number
                ),
                None,
                "{signature:?}"
            );
        }
    }
}

pub(crate) fn private_representation_name(name: &str) -> String {
    format!("__ssrg$representation${name}")
}

pub(super) fn assert_private_representation(
    value: super::TypeScriptExpr,
    type_ref: TypeScriptType,
) -> super::TypeScriptExpr {
    super::TypeScriptExpr::CheckedResult {
        value: Box::new(super::TypeScriptExpr::CheckedResult {
            value: Box::new(value),
            type_ref: TypeScriptType::Unknown,
        }),
        type_ref,
    }
}
