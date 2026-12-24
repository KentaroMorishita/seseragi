//! Application reachability over resolved compiler IR, before emission/bundling.
//! Names here are compiler-planned local bindings; cross-module edges use the
//! canonical source-import plan, never filesystem or bundler guesses.
use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

type Node = (String, String);
type Names = BTreeSet<String>;
const MODULE_OUTPUT: &str = "$module-output";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplicationReachability {
    pub roots: Vec<RetainedDeclaration>,
    pub retained: Vec<RetainedDeclaration>,
    pub eliminated_modules: usize,
    pub eliminated_declarations: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetainedDeclaration {
    pub module: String,
    pub declaration: String,
    pub reason: String,
}

/// Public visibility is not an application root. Type/constructor groups remain
/// atomic so pruning never changes a nominal representation or its dictionaries.
pub fn retain_application(
    modules: &mut BTreeMap<String, TypeScriptModule>,
    roots: &[Node],
) -> ApplicationReachability {
    let mut edges: BTreeMap<Node, BTreeSet<Node>> = BTreeMap::new();
    let mut definitions = BTreeSet::new();
    let mut foreign_roots = Vec::new();
    for (id, module) in modules.iter() {
        let mut add = |name: &str, refs: Names| {
            let key = (id.clone(), name.to_owned());
            definitions.insert(key.clone());
            edges
                .entry(key)
                .or_default()
                .extend(refs.into_iter().map(|name| (id.clone(), name)));
        };
        for dictionary in &module.closed_display_dictionaries {
            add(&dictionary.name, expression(&dictionary.factory));
        }
        for TypeScriptBinding::Const {
            name,
            initializer,
            type_ref,
            ..
        } in &module.bindings
        {
            let mut refs = expression(initializer);
            types(type_ref, &mut refs);
            add(name, refs);
        }
        for TypeScriptFunction::ConstFunction {
            name,
            body,
            parameters,
            ..
        } in &module.functions
        {
            let mut refs = expression(body);
            parameters_refs(parameters, &mut refs);
            add(name, refs);
        }
        for alias in &module.aliases {
            let mut refs = Names::new();
            types(&alias.target, &mut refs);
            add(&alias.name, refs);
        }
        for constructor in module
            .higher_kinds
            .iter()
            .flat_map(|kinds| &kinds.constructors)
        {
            let mut refs = Names::new();
            types(&constructor.target, &mut refs);
            add(&constructor.name, refs);
        }
        for structure in &module.structs {
            let mut refs = Names::new();
            for field in structure
                .fields
                .iter()
                .chain(structure.private_fields.iter().flatten())
            {
                types(&field.type_ref, &mut refs);
            }
            add(&structure.name, refs);
        }
        for adt in &module.adts {
            let mut refs = Names::from([adt.name.clone()]);
            for variant in &adt.variants {
                refs.insert(variant.name.clone());
                if let Some(payload) = &variant.payload {
                    types(payload, &mut refs);
                }
            }
            add(&adt.name, refs.clone());
            for variant in &adt.variants {
                add(&variant.name, refs.clone());
            }
        }
        for instance in &module.instances {
            let mut refs = instance_refs(instance);
            // Dictionary emitters synthesize helpers in addition to expression
            // IR. Keep their candidate runtime imports until runtime retention.
            refs.extend(module.imports.iter().map(|import| import.local.clone()));
            add(&instance.dictionary_export, refs);
        }
        // Foreign load/initialization semantics are outside this first-party
        // pass. Preserve their module's value surface rather than invent purity.
        if !module.foreign_modules.is_empty() {
            foreign_roots.extend(
                definitions
                    .iter()
                    .filter(|(module, _)| module == id)
                    .cloned(),
            );
        }
        if !module.foreign_modules.is_empty() {
            let root = (id.clone(), "$foreign-load".to_owned());
            foreign_roots.push(root.clone());
            edges.entry(root).or_default().extend(
                module
                    .source_imports
                    .iter()
                    .flat_map(|import| import.bindings.iter().chain(&import.reexports))
                    .map(|binding| (id.clone(), binding.local.clone())),
            );
        }
        for import in &module.source_imports {
            for binding in import.bindings.iter().chain(&import.reexports) {
                edges
                    .entry((id.clone(), binding.local.clone()))
                    .or_default()
                    .insert((import.module.clone(), binding.imported.clone()));
            }
        }
    }
    // A live module initializes every top-level value, even when its name is
    // unused. Keep these bindings and their dependencies as a separate graph
    // from callable reachability; "pure" does not imply "cannot Defect".
    let mut initialization_modules = modules
        .iter()
        .filter(|(_, module)| {
            !module.bindings.is_empty()
                || module
                    .foreign_modules
                    .iter()
                    .any(|foreign| foreign.pure_load)
        })
        .map(|(id, _)| id.clone())
        .collect::<BTreeSet<_>>();
    loop {
        let before = initialization_modules.len();
        for (id, module) in modules.iter() {
            if module.source_imports.iter().any(|import| {
                import.runtime_edge && initialization_modules.contains(&import.module)
            }) {
                initialization_modules.insert(id.clone());
            }
        }
        if before == initialization_modules.len() {
            break;
        }
    }
    for (id, module) in modules.iter() {
        let output = (id.clone(), MODULE_OUTPUT.to_owned());
        for definition in definitions.iter().filter(|(owner, _)| owner == id) {
            edges
                .entry(definition.clone())
                .or_default()
                .insert(output.clone());
        }
        for TypeScriptBinding::Const { name, .. } in &module.bindings {
            edges
                .entry(output.clone())
                .or_default()
                .insert((id.clone(), name.clone()));
        }
        for import in &module.source_imports {
            let target = (import.module.clone(), MODULE_OUTPUT.to_owned());
            for binding in import.bindings.iter().chain(&import.reexports) {
                if binding.type_only {
                    edges
                        .entry((id.clone(), binding.local.clone()))
                        .or_default()
                        .insert(target.clone());
                }
            }
            if import.runtime_edge && initialization_modules.contains(&import.module) {
                edges.entry(output.clone()).or_default().insert(target);
            }
        }
    }
    let all_roots = roots
        .iter()
        .cloned()
        .chain(foreign_roots)
        .collect::<BTreeSet<_>>();
    let mut pending = all_roots.clone();
    let mut live = BTreeSet::new();
    while let Some(node) = pending.pop_first() {
        if !live.insert(node.clone()) {
            continue;
        }
        if let Some(dependencies) = edges.get(&node) {
            pending.extend(dependencies.iter().cloned());
        }
    }
    let before_modules = modules.len();
    let retained = definitions
        .intersection(&live)
        .map(|(module, declaration)| RetainedDeclaration {
            module: module.clone(),
            declaration: declaration.clone(),
            reason: if all_roots.contains(&(module.clone(), declaration.clone())) {
                "product-root"
            } else {
                "referenced-by-retained-declaration"
            }
            .to_owned(),
        })
        .collect::<Vec<_>>();
    modules.retain(|id, module| {
        let keep = |name: &str| live.contains(&(id.clone(), name.to_owned()));
        let module_live = live.iter().any(|(module, _)| module == id);
        if !module_live {
            return false;
        }
        if !module.foreign_modules.is_empty() {
            return true;
        }
        module
            .runtime_sources
            .retain(|origin| keep(&format!("$ssrg$source{}", origin.start)));
        module
            .bindings
            .retain(|TypeScriptBinding::Const { name, .. }| keep(name));
        module
            .functions
            .retain(|TypeScriptFunction::ConstFunction { name, .. }| keep(name));
        module
            .closed_display_dictionaries
            .retain(|dictionary| keep(&dictionary.name));
        module.aliases.retain(|alias| keep(&alias.name));
        module.structs.retain(|structure| keep(&structure.name));
        module.adts.retain(|adt| keep(&adt.name));
        if let Some(kinds) = &mut module.higher_kinds {
            kinds
                .constructors
                .retain(|constructor| keep(&constructor.name));
        }
        module
            .instances
            .retain(|instance| keep(&instance.dictionary_export));
        module.source_imports.retain_mut(|import| {
            import.bindings.retain(|binding| keep(&binding.local));
            import.reexports.retain(|binding| keep(&binding.local));
            !import.bindings.is_empty()
                || !import.reexports.is_empty()
                || (import.runtime_edge && initialization_modules.contains(&import.module))
        });
        module.imports.retain(|import| keep(&import.local));
        // Type-only runtime features do not imply executable runtime retention.
        let all_import_features = module
            .imports
            .iter()
            .map(|import| import.feature.clone())
            .chain(
                module
                    .type_imports
                    .iter()
                    .map(|import| import.feature.clone()),
            )
            .collect::<BTreeSet<_>>();
        module.runtime_requirements.retain(|feature| {
            all_import_features.contains(feature)
                || matches!(
                    feature.as_str(),
                    "core.unit" | "core.int" | "core.float64" | "core.string" | "core.bool"
                )
        });
        true
    });
    ApplicationReachability {
        roots: roots
            .iter()
            .map(|(module, declaration)| RetainedDeclaration {
                module: module.clone(),
                declaration: declaration.clone(),
                reason: "product-root".to_owned(),
            })
            .collect(),
        eliminated_declarations: definitions.len() - retained.len(),
        retained,
        eliminated_modules: before_modules - modules.len(),
    }
}

fn parameters_refs(parameters: &[TypeScriptParameter], refs: &mut Names) {
    for parameter in parameters {
        refs.remove(&parameter.name);
    }
    for parameter in parameters {
        // Parameter types are already rendered by the compiler. Tokenizing
        // identifiers only adds conservative type edges, never runtime roots.
        refs.extend(
            parameter
                .type_name
                .split(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '$'))
                .filter(|name| !name.is_empty())
                .map(str::to_owned),
        );
    }
}
fn types(value: &TypeScriptType, refs: &mut Names) {
    match value {
        TypeScriptType::KindConstructor { name, arguments } => {
            refs.insert(name.clone());
            for value in arguments.iter().flatten() {
                types(value, refs);
            }
        }
        TypeScriptType::KindApplication {
            constructor,
            arguments,
        } => {
            refs.insert(constructor.clone());
            for value in arguments {
                types(value, refs);
            }
        }
        TypeScriptType::Reference { name, arguments } => {
            refs.insert(name.clone());
            for value in arguments {
                types(value, refs);
            }
        }
        TypeScriptType::Maybe { element }
        | TypeScriptType::Array { element }
        | TypeScriptType::List { element } => types(element, refs),
        TypeScriptType::Either { error, value } => {
            types(error, refs);
            types(value, refs);
        }
        TypeScriptType::Tuple { elements } => {
            for value in elements {
                types(value, refs);
            }
        }
        TypeScriptType::Intersection { operands } => {
            for value in operands {
                types(value, refs);
            }
        }
        TypeScriptType::Record { fields } => {
            for field in fields {
                types(&field.type_ref, refs);
            }
        }
        TypeScriptType::Function { parameter, result } => {
            types(parameter, refs);
            types(result, refs);
        }
        TypeScriptType::KindArgument { .. }
        | TypeScriptType::Bigint
        | TypeScriptType::Number
        | TypeScriptType::Boolean
        | TypeScriptType::String
        | TypeScriptType::Undefined
        | TypeScriptType::Never
        | TypeScriptType::Ordering
        | TypeScriptType::Unknown
        | TypeScriptType::Range => {}
    }
}
pub(crate) fn expression(value: &TypeScriptExpr) -> Names {
    let mut refs = Names::new();
    match value {
        TypeScriptExpr::Identifier { name }
        | TypeScriptExpr::RuntimeReference { name }
        | TypeScriptExpr::CurriedRuntimeReference { name, .. } => {
            refs.insert(name.clone());
        }
        TypeScriptExpr::Tuple { elements } | TypeScriptExpr::Array { elements, .. } => {
            for value in elements {
                refs.extend(expression(value));
            }
            if let TypeScriptExpr::Array { element_type, .. } = value {
                types(element_type, &mut refs);
            }
        }
        TypeScriptExpr::FieldAccess { receiver, .. } => {
            refs.extend(expression(receiver));
        }
        TypeScriptExpr::OptionalFieldAccess {
            receiver,
            value_type,
            just_constructor,
            nothing_constructor,
            ..
        } => {
            refs.extend(expression(receiver));
            types(value_type, &mut refs);
            refs.insert(just_constructor.clone());
            refs.insert(nothing_constructor.clone());
        }
        TypeScriptExpr::Record {
            items,
            asserted_type,
        } => {
            for item in items {
                match item {
                    TypeScriptRecordValueItem::Field { value, .. } => {
                        refs.extend(expression(value))
                    }
                    TypeScriptRecordValueItem::Spread { value, visible } => {
                        refs.extend(expression(value));
                        if let Some(visible) = visible {
                            types(visible, &mut refs);
                        }
                    }
                }
            }
            if let Some(value) = asserted_type {
                types(value, &mut refs);
            }
        }
        TypeScriptExpr::Lambda { parameter, body } => {
            refs.extend(expression(body));
            refs.remove(parameter);
        }
        TypeScriptExpr::Binary { left, right, .. } => {
            refs.extend(expression(left));
            refs.extend(expression(right));
        }
        TypeScriptExpr::Unary { operand, .. } => refs.extend(expression(operand)),
        TypeScriptExpr::Conditional {
            condition,
            then_branch,
            else_branch,
        } => {
            refs.extend(expression(condition));
            refs.extend(expression(then_branch));
            refs.extend(expression(else_branch));
        }
        TypeScriptExpr::Decision {
            scrutinee,
            scrutinee_type,
            branches,
            type_ref,
        } => {
            refs.extend(expression(scrutinee));
            types(scrutinee_type, &mut refs);
            types(type_ref, &mut refs);
            for branch in branches {
                let mut branch_refs = expression(&branch.value);
                if let Some(guard) = &branch.guard {
                    branch_refs.extend(expression(guard));
                }
                for binding in &branch.bindings {
                    branch_refs.remove(&binding.name);
                    types(&binding.type_ref, &mut branch_refs);
                }
                refs.extend(branch_refs);
            }
        }
        TypeScriptExpr::Call {
            callee, arguments, ..
        }
        | TypeScriptExpr::ForeignTaskCall {
            callee, arguments, ..
        }
        | TypeScriptExpr::TypeApplicationCall {
            callee, arguments, ..
        }
        | TypeScriptExpr::RuntimeCall { callee, arguments } => {
            refs.insert(callee.clone());
            for value in arguments {
                refs.extend(expression(value));
            }
            if let TypeScriptExpr::Call {
                checked_callee_type: Some(value),
                ..
            } = value
            {
                types(value, &mut refs);
            }
            if let TypeScriptExpr::Call { type_arguments, .. }
            | TypeScriptExpr::TypeApplicationCall { type_arguments, .. } = value
            {
                for value in type_arguments {
                    types(value, &mut refs);
                }
            }
        }
        TypeScriptExpr::CheckedResult { value, type_ref } => {
            refs.extend(expression(value));
            types(type_ref, &mut refs);
        }
        TypeScriptExpr::DictionaryCall {
            dictionary,
            arguments,
            ..
        } => {
            refs.extend(expression(dictionary));
            for value in arguments {
                refs.extend(expression(value));
            }
        }
        TypeScriptExpr::Await { value } => refs.extend(expression(value)),
        TypeScriptExpr::Sequence { statements, result }
        | TypeScriptExpr::MonadDo {
            statements, result, ..
        } => {
            refs.extend(expression(result));
            // Resolve free names backwards: a let initializer may refer to an
            // outer binding with the same spelling as the newly bound local.
            for statement in statements.iter().rev() {
                match statement {
                    TypeScriptStatement::Effect { value } => {
                        refs.insert("_ssrg_effect_flatMap".to_owned());
                        refs.extend(expression(value));
                    }
                    TypeScriptStatement::PureLet {
                        name,
                        initializer,
                        type_ref,
                        ..
                    }
                    | TypeScriptStatement::Const {
                        name,
                        initializer,
                        type_ref,
                        ..
                    } => {
                        refs.remove(name);
                        if matches!(statement, TypeScriptStatement::Const { .. }) {
                            refs.insert("_ssrg_effect_flatMap".to_owned());
                        }
                        refs.extend(expression(initializer));
                        types(type_ref, &mut refs);
                    }
                    TypeScriptStatement::LocalFunction {
                        name,
                        parameters,
                        body,
                        return_type,
                        rec_group,
                        ..
                    } => {
                        refs.remove(name);
                        let mut body_refs = expression(body);
                        parameters_refs(parameters, &mut body_refs);
                        if let Some(group) = rec_group {
                            for member in statements {
                                if let TypeScriptStatement::LocalFunction {
                                    name,
                                    rec_group: Some(other),
                                    ..
                                } = member
                                {
                                    if group == other {
                                        body_refs.remove(name);
                                    }
                                }
                            }
                        }
                        refs.extend(body_refs);
                        if let Some(value) = return_type {
                            types(value, &mut refs);
                        }
                    }
                }
            }
            if let TypeScriptExpr::MonadDo { dictionary, .. } = value {
                refs.extend(expression(dictionary));
            }
        }
        TypeScriptExpr::Undefined
        | TypeScriptExpr::EmptyDictionary
        | TypeScriptExpr::Bigint { .. }
        | TypeScriptExpr::Number { .. }
        | TypeScriptExpr::String { .. }
        | TypeScriptExpr::Boolean { .. } => {}
    }
    refs
}
fn dictionary(value: &TypeScriptShowDictionaryReference, refs: &mut Names) {
    match value {
        TypeScriptShowDictionaryReference::Runtime { local, .. }
        | TypeScriptShowDictionaryReference::Imported { local, .. } => {
            refs.insert(local.clone());
        }
        TypeScriptShowDictionaryReference::Local {
            dictionary_export, ..
        } => {
            refs.insert(dictionary_export.clone());
        }
        TypeScriptShowDictionaryReference::Expression { expression: value } => {
            refs.extend(expression(value))
        }
    }
}
pub(crate) fn instance_refs(instance: &TypeScriptInstance) -> Names {
    let mut refs = Names::new();
    for argument in &instance.arguments {
        types(argument, &mut refs);
    }
    match &instance.implementation {
        TypeScriptInstanceImplementation::UserDefined { methods } => {
            for method in methods {
                let mut body = expression(&method.body);
                parameters_refs(&method.parameters, &mut body);
                refs.extend(body);
            }
        }
        TypeScriptInstanceImplementation::DerivedShow { adt_name, variants }
        | TypeScriptInstanceImplementation::DerivedJson {
            adt_name, variants, ..
        }
        | TypeScriptInstanceImplementation::DerivedStructural {
            adt_name, variants, ..
        } => {
            refs.insert(adt_name.clone());
            for variant in variants {
                if let Some(payload) = &variant.payload {
                    types(&payload.type_ref, &mut refs);
                    dictionary(&payload.dictionary, &mut refs);
                }
            }
        }
        TypeScriptInstanceImplementation::DerivedStructShow {
            struct_name,
            fields,
        }
        | TypeScriptInstanceImplementation::DerivedStructJson {
            struct_name,
            fields,
        }
        | TypeScriptInstanceImplementation::DerivedStructStructural {
            struct_name,
            fields,
        } => {
            refs.insert(struct_name.clone());
            for field in fields {
                types(&field.type_ref, &mut refs);
                dictionary(&field.dictionary, &mut refs);
            }
        }
    }
    refs
}

#[cfg(test)]
mod tests {
    use super::*;
    fn module(id: &str) -> TypeScriptModule {
        lower_core_module_to_typescript_ir(
            lower_typed_module(seseragi_semantics::type_module(
                id,
                "pub fn main value: Int -> Int = value\nfn unused value: Int -> Int = value\n",
            ))
            .expect("valid test lowering input"),
        )
        .expect("valid test lowering input")
    }
    #[test]
    fn retains_runtime_sources_only_for_surviving_declarations() {
        let source =
            "pub fn main value: Int -> Int = value + 1\nfn unused value: Int -> Int = value + 2\n";
        let module = lower_core_module_to_typescript_ir_with_options(
            lower_typed_module(seseragi_semantics::type_module("positions", source))
                .expect("valid test lowering input"),
            &TypeScriptOutputPlan::default(),
            &TypeScriptLoweringOptions {
                runtime_sources: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(module.runtime_sources.len(), 2);
        let retained_sources = module
            .runtime_sources
            .iter()
            .filter(|origin| origin.start < source.find("fn unused").unwrap())
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(retained_sources.len(), 1);
        let mut modules = BTreeMap::from([("positions".to_owned(), module)]);
        retain_application(&mut modules, &[("positions".into(), "main".into())]);
        assert_eq!(modules["positions"].runtime_sources, retained_sources);
    }
    #[test]
    fn lazy_display_factories_retain_their_imports_only_with_a_live_reader() {
        let source="pub fn main value: Int -> String = show (value, True)\nfn unused value: Int -> String = debug (value, True)";
        let module = lower_core_module_to_typescript_ir(
            lower_typed_module(seseragi_semantics::type_module("display/main.ssrg", source))
                .expect("valid test lowering input"),
        )
        .expect("valid test lowering input");
        assert_eq!(module.closed_display_dictionaries.len(), 2);
        let mut modules = BTreeMap::from([("display".to_owned(), module)]);
        retain_application(&mut modules, &[("display".into(), "main".into())]);
        let module = &modules["display"];
        assert_eq!(module.closed_display_dictionaries.len(), 1);
        assert!(module
            .imports
            .iter()
            .any(|import| import.feature == "core.tuple.show"));
        assert!(!module
            .imports
            .iter()
            .any(|import| import.feature == "core.tuple.debug"));

        let source="pub fn main value: Int -> Int = value\nfn unused value: Int -> String = show (value, True)";
        let module = lower_core_module_to_typescript_ir(
            lower_typed_module(seseragi_semantics::type_module("display/main.ssrg", source))
                .expect("valid test lowering input"),
        )
        .expect("valid test lowering input");
        assert_eq!(module.closed_display_dictionaries.len(), 1);
        let mut modules = BTreeMap::from([("display".to_owned(), module)]);
        retain_application(&mut modules, &[("display".into(), "main".into())]);
        assert!(modules["display"].closed_display_dictionaries.is_empty());
        assert!(!modules["display"]
            .imports
            .iter()
            .any(|import| import.feature == "core.tuple.show"));
    }
    #[test]
    fn visits_cyclic_symbol_edges_once_and_is_order_independent() {
        let mut modules = BTreeMap::new();
        for (id, dependency) in [("a", "b"), ("b", "a")] {
            let mut module = module(id);
            module.module = id.to_owned();
            let TypeScriptFunction::ConstFunction { body, origin, .. } = &mut module.functions[0];
            *body = TypeScriptExpr::Call {
                callee: "next".to_owned(),
                arguments: vec![],
                type_arguments: Vec::new(),
                checked_callee_type: None,
            };
            module.source_imports.push(TypeScriptSourceImport {
                module: dependency.to_owned(),
                specifier: format!("./{dependency}.js"),
                runtime_edge: true,
                bindings: vec![TypeScriptSourceImportBinding {
                    imported: "main".to_owned(),
                    local: "next".to_owned(),
                    source_local: "next".to_owned(),
                    canonical: format!("{dependency}::main"),
                    type_only: false,
                    origin: origin.clone(),
                }],
                reexports: vec![],
                origin: origin.clone(),
            });
            modules.insert(id.to_owned(), module);
        }
        let mut reversed = modules
            .iter()
            .rev()
            .map(|(id, value)| (id.clone(), value.clone()))
            .collect();
        let roots = vec![("a".to_owned(), "main".to_owned())];
        let report = retain_application(&mut modules, &roots);
        assert_eq!(report, retain_application(&mut reversed, &roots));
        assert_eq!(modules, reversed);
        assert_eq!(report.eliminated_declarations, 2);
        assert_eq!(report.retained.len(), 2);
        assert!(modules.values().all(|module| module.functions.len() == 1));
    }
    #[test]
    fn keeps_type_import_targets_after_their_declarations_are_pruned() {
        let mut main = module("main");
        main.module = "main".to_owned();
        let origin = match &mut main.functions[0] {
            TypeScriptFunction::ConstFunction {
                origin, parameters, ..
            } => {
                parameters[0].type_name = "Model".to_owned();
                origin.clone()
            }
        };
        main.source_imports.push(TypeScriptSourceImport {
            module: "types".to_owned(),
            specifier: "./types.js".to_owned(),
            runtime_edge: false,
            bindings: vec![TypeScriptSourceImportBinding {
                imported: "Model".to_owned(),
                local: "Model".to_owned(),
                source_local: "Model".to_owned(),
                canonical: "types::Model".to_owned(),
                type_only: true,
                origin: origin.clone(),
            }],
            reexports: vec![],
            origin,
        });
        let mut types = module("types");
        types.module = "types".to_owned();
        types.functions.clear();

        let mut modules = BTreeMap::from([("main".to_owned(), main), ("types".to_owned(), types)]);
        retain_application(&mut modules, &[("main".to_owned(), "main".to_owned())]);

        assert!(modules.contains_key("types"));
        assert_eq!(modules["main"].source_imports.len(), 1);
        assert!(modules["types"].functions.is_empty());
    }
    #[test]
    fn prunes_a_runtime_edge_when_its_named_value_binding_is_dead() {
        let mut main = module("main");
        main.module = "main".to_owned();
        let origin = match &main.functions[0] {
            TypeScriptFunction::ConstFunction { origin, .. } => origin.clone(),
        };
        main.source_imports.push(TypeScriptSourceImport {
            module: "unused".to_owned(),
            specifier: "./unused.js".to_owned(),
            runtime_edge: true,
            bindings: vec![TypeScriptSourceImportBinding {
                imported: "unused".to_owned(),
                local: "unused".to_owned(),
                source_local: "unused".to_owned(),
                canonical: "unused::unused".to_owned(),
                type_only: false,
                origin: origin.clone(),
            }],
            reexports: vec![],
            origin,
        });
        let mut unused = module("unused");
        unused.module = "unused".to_owned();

        let mut modules =
            BTreeMap::from([("main".to_owned(), main), ("unused".to_owned(), unused)]);
        retain_application(&mut modules, &[("main".to_owned(), "main".to_owned())]);

        assert!(!modules.contains_key("unused"));
        assert!(modules["main"].source_imports.is_empty());
    }
    #[test]
    fn module_initialization_keeps_unused_values_through_an_empty_facade() {
        let mut main = module("main");
        main.module = "main".into();
        let mut side = lower_core_module_to_typescript_ir(
            lower_typed_module(seseragi_semantics::type_module(
                "side",
                "let bad: Int = 9007199254740991 + 1\npub fn unused value: Int -> Int = value\n",
            ))
            .expect("valid test lowering input"),
        )
        .expect("valid test lowering input");
        side.module = "side".into();
        let mut unreachable = side.clone();
        unreachable.module = "unreachable".into();
        let mut facade = module("facade");
        facade.module = "facade".into();
        facade.functions.clear();
        let origin = SourceSpan {
            source: "main.ssrg".into(),
            start: 0,
            end: 1,
        };
        for (owner, target) in [(&mut main, "facade"), (&mut facade, "side")] {
            owner.source_imports.push(TypeScriptSourceImport {
                module: target.into(),
                specifier: format!("./{target}.js"),
                runtime_edge: true,
                bindings: vec![],
                reexports: vec![],
                origin: origin.clone(),
            });
        }
        let mut modules = BTreeMap::from([
            ("main".into(), main),
            ("facade".into(), facade),
            ("side".into(), side),
            ("unreachable".into(), unreachable),
        ]);
        retain_application(&mut modules, &[("main".into(), "main".into())]);
        assert!(!modules.contains_key("unreachable"));
        assert_eq!(modules["side"].bindings.len(), 1);
        assert!(modules["side"].functions.is_empty());
        assert_eq!(modules["main"].source_imports.len(), 1);
        assert_eq!(modules["facade"].source_imports.len(), 1);
    }
    #[test]
    fn a_live_entry_module_keeps_its_own_eager_initializers() {
        let mut main = lower_core_module_to_typescript_ir(
            lower_typed_module(seseragi_semantics::type_module(
                "main",
                "let bad: Int = 9007199254740991 + 1\npub fn main value: Int -> Int = value\n",
            ))
            .expect("valid test lowering input"),
        )
        .expect("valid test lowering input");
        main.module = "main".into();
        let mut modules = BTreeMap::from([("main".into(), main)]);
        retain_application(&mut modules, &[("main".into(), "main".into())]);
        assert_eq!(modules["main"].bindings.len(), 1);
    }
    #[test]
    fn local_initializer_keeps_an_outer_binding_with_the_same_spelling() {
        let value = TypeScriptExpr::Sequence {
            statements: vec![TypeScriptStatement::PureLet {
                type_parameters: vec![],
                name: "outer".to_owned(),
                initializer_in_outer_scope: true,
                type_ref: TypeScriptType::Bigint,
                initializer: TypeScriptExpr::Identifier {
                    name: "outer".to_owned(),
                },
                origin: SourceSpan {
                    source: "test".to_owned(),
                    start: 0,
                    end: 0,
                },
            }],
            result: Box::new(TypeScriptExpr::Identifier {
                name: "outer".to_owned(),
            }),
        };
        assert!(expression(&value).contains("outer"));
        assert!(!expression(&TypeScriptExpr::Lambda {
            parameter: "outer".to_owned(),
            body: Box::new(TypeScriptExpr::Identifier {
                name: "outer".to_owned()
            })
        })
        .contains("outer"));
    }
}
