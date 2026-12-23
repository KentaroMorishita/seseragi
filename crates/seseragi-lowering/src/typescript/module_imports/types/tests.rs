use seseragi_semantics::{ExternalTypeBinding, ExternalTypeProvider};
use seseragi_syntax::{ForeignCallKind, ForeignCallMode, Visibility};

use crate::{
    lower_core_module_to_typescript_ir_with_plan, CoreAdt, CoreExpr, CoreForeignMember,
    CoreForeignModule, CoreFunction, CoreModule, CoreModuleDependency, CoreParameter, CoreStruct,
    CoreStructField, CoreType, SourceSpan, TypeScriptLoweringError, TypeScriptOutputPlan,
};

use super::super::lower_module_imports;

fn origin() -> SourceSpan {
    SourceSpan {
        source: "main.ssrg".to_owned(),
        start: 0,
        end: 1,
    }
}

fn external(name: &str, canonical: &str) -> CoreType {
    CoreType::ExternalNamed {
        name: name.to_owned(),
        canonical: canonical.to_owned(),
        arguments: Vec::new(),
    }
}

fn binding(name: &str, canonical: &str, module: &str, export: &str) -> ExternalTypeBinding {
    ExternalTypeBinding {
        arity: None,
        spelling: name.to_owned(),
        canonical: canonical.to_owned(),
        provider: Some(ExternalTypeProvider {
            module: module.to_owned(),
            export: export.to_owned(),
        }),
    }
}

fn module(bindings: Vec<ExternalTypeBinding>, parameters: Vec<CoreType>) -> CoreModule {
    CoreModule {
        foreign_modules: Vec::new(),
        schema: 1,
        stage: "core-ir".to_owned(),
        module: "fixture/main".to_owned(),
        external_type_bindings: bindings,
        member_type_bindings: Vec::new(),
        member_methods: Vec::new(),
        module_dependencies: Vec::new(),
        adts: Vec::new(),
        aliases: Vec::new(),
        structs: Vec::new(),
        instances: Vec::new(),
        trait_methods: Vec::new(),
        trait_supertraits: Vec::new(),
        bindings: Vec::new(),
        functions: vec![CoreFunction {
            symbol: "fixture/main::keep".to_owned(),
            visibility: Visibility::Public,
            origin: origin(),
            is_effect: false,
            value_type: None,
            type_parameters: Vec::new(),
            constraints: Vec::new(),
            parameters: parameters
                .into_iter()
                .enumerate()
                .map(|(index, type_ref)| CoreParameter {
                    id: format!("value{index}"),
                    kind: "named".to_owned(),
                    type_ref,
                })
                .collect(),
            body: CoreExpr::Unit { origin: origin() },
        }],
    }
}

#[test]
fn groups_an_inferred_type_with_an_existing_direct_source_import() {
    let canonical = "fixture/domain::Hand";
    let mut module = module(
        vec![binding("Hand", canonical, "fixture/domain", "Hand")],
        vec![external("Hand", canonical)],
    );
    module.module_dependencies.push(CoreModuleDependency {
        specifier: "./domain".to_owned(),
        module: "fixture/domain".to_owned(),
        origin: origin(),
        imports: Vec::new(),
    });
    let plan = TypeScriptOutputPlan::new([("fixture/domain".to_owned(), "./domain.js".to_owned())]);

    let lowered = lower_module_imports(&module, &plan).unwrap();

    assert_eq!(lowered.imports.len(), 1);
    assert_eq!(lowered.imports[0].module, "fixture/domain");
    assert!(lowered.imports[0].runtime_edge);
    assert_eq!(lowered.imports[0].bindings.len(), 1);
    assert!(lowered.imports[0].bindings[0].type_only);
    assert_eq!(lowered.imports[0].bindings[0].imported, "Hand");
    assert!(serde_json::to_value(&lowered.imports[0])
        .unwrap()
        .get("runtimeEdge")
        .is_none());
    assert_eq!(
        lowered.type_names.get(canonical).map(String::as_str),
        Some("Hand")
    );
}

#[test]
fn merged_nominal_import_proves_a_type_when_facade_and_owner_both_provide_it() {
    let canonical = "fixture/domain::Label";
    let mut checked = module(
        vec![
            binding("Label", canonical, "fixture/domain", "Label"),
            binding("Tag", canonical, "fixture/facade", "Label"),
        ],
        vec![external("Label", canonical)],
    );
    checked.functions[0].body = CoreExpr::Variable {
        callable_signature: None,
        name: canonical.into(),
        evidence: Vec::new(),
        type_ref: external("Label", canonical),
        origin: origin(),
    };
    checked.module_dependencies.push(CoreModuleDependency {
        specifier: "./facade".into(),
        module: "fixture/facade".into(),
        origin: origin(),
        imports: ["type", "value"]
            .into_iter()
            .map(|namespace| crate::CoreModuleImport {
                namespace: namespace.into(),
                canonical: canonical.into(),
                imported: "Label".into(),
                local: "Tag".into(),
                reexported_as: None,
                foreign_scalar_result: None,
                origin: origin(),
            })
            .collect(),
    });
    let plan = TypeScriptOutputPlan::new([
        ("fixture/facade".into(), "./facade.js".into()),
        ("fixture/domain".into(), "./domain.js".into()),
    ]);
    let lowered = lower_module_imports(&checked, &plan).unwrap();
    assert_eq!(
        lowered.type_names.get(canonical).map(String::as_str),
        Some("Tag")
    );
    assert_eq!(lowered.imports.len(), 1);
    assert_eq!(lowered.imports[0].bindings.len(), 1);
    assert!(!lowered.imports[0].bindings[0].type_only);
    assert!(lowered.imports[0].runtime_edge);

    let mut inlined_constructor = checked.clone();
    inlined_constructor.functions[0].body = CoreExpr::Unit { origin: origin() };
    let inferred = lower_module_imports(&inlined_constructor, &plan).unwrap();
    assert_eq!(
        inferred.type_names.get(canonical).map(String::as_str),
        Some("Tag")
    );
    assert!(inferred.imports[0].bindings[0].type_only);

    for fault in 0..3 {
        let mut unproven = checked.clone();
        let ty = &mut unproven.module_dependencies[0].imports[0];
        match fault {
            0 => ty.canonical = "fixture/other::Label".into(),
            1 => ty.imported = "Different".into(),
            _ => ty.local = "Different".into(),
        }
        if fault == 0 {
            assert!(matches!(
                lower_module_imports(&unproven, &plan),
                Err(TypeScriptLoweringError::AmbiguousSourceTypeProvider { .. })
            ));
        } else {
            // A separately checked type export may still supply the type, but
            // it must receive its own binding rather than borrowing value Tag.
            let separate = lower_module_imports(&unproven, &plan).unwrap();
            assert_ne!(
                separate.type_names.get(canonical).map(String::as_str),
                Some("Tag")
            );
            assert_eq!(separate.imports[0].bindings.len(), 2);
        }
    }
}

#[test]
fn creates_a_type_only_import_for_a_transitive_provider_without_a_source_binding() {
    let canonical = "fixture/domain::Hand";
    let module = module(
        vec![binding("Hand", canonical, "fixture/domain", "Hand")],
        vec![external("Hand", canonical)],
    );
    let plan =
        TypeScriptOutputPlan::new([("fixture/domain".to_owned(), "../domain.js".to_owned())]);

    let lowered = lower_module_imports(&module, &plan).unwrap();

    assert_eq!(lowered.imports.len(), 1);
    assert_eq!(lowered.imports[0].specifier, "../domain.js");
    assert!(!lowered.imports[0].runtime_edge);
    assert_eq!(lowered.imports[0].bindings[0].canonical, canonical);
    assert_eq!(
        serde_json::to_value(&lowered.imports[0]).unwrap()["runtimeEdge"],
        false,
    );
}

#[test]
fn collects_an_external_type_used_only_by_a_struct_field() {
    let canonical = "fixture/domain::Signal";
    let mut module = module(
        vec![binding("Signal", canonical, "fixture/domain", "Signal")],
        Vec::new(),
    );
    module.structs.push(CoreStruct {
        symbol: "fixture/main::Context".to_owned(),
        name: "Context".to_owned(),
        visibility: Visibility::Public,
        opaque: false,
        type_parameters: Vec::new(),
        fields: vec![CoreStructField {
            name: "count".to_owned(),
            type_ref: external("Signal", canonical),
            origin: origin(),
        }],
        origin: origin(),
    });
    let plan = TypeScriptOutputPlan::new([("fixture/domain".to_owned(), "./domain.js".to_owned())]);

    let lowered = lower_module_imports(&module, &plan).unwrap();

    assert_eq!(lowered.imports.len(), 1);
    assert!(lowered.imports[0].bindings[0].type_only);
    assert_eq!(lowered.imports[0].bindings[0].canonical, canonical);
    assert_eq!(
        lowered.type_names.get(canonical).map(String::as_str),
        Some("Signal")
    );
}

#[test]
fn collects_external_types_used_only_in_foreign_declarations() {
    let names = ["Argument", "Result", "Value", "Nested"];
    let mut module = module(
        names
            .iter()
            .map(|name| {
                binding(
                    name,
                    &format!("fixture/domain::{name}"),
                    "fixture/domain",
                    name,
                )
            })
            .collect(),
        Vec::new(),
    );
    let foreign_type = |name| external(name, &format!("fixture/domain::{name}"));
    module.foreign_modules.push(CoreForeignModule {
        visibility: Visibility::Public,
        language: "typescript".to_owned(),
        specifier: "fixture-api".to_owned(),
        pure_load: false,
        origin: origin(),
        members: vec![
            CoreForeignMember::Function {
                type_parameters: Vec::new(),
                mode: ForeignCallMode::Task,
                call_kind: ForeignCallKind::Function,
                symbol: "fixture/main::fetch".to_owned(),
                name: "fetch".to_owned(),
                host_name: "fetch".to_owned(),
                parameters: vec![CoreParameter {
                    id: "values".to_owned(),
                    kind: "named".to_owned(),
                    type_ref: CoreType::Named {
                        name: "Array".to_owned(),
                        arguments: vec![foreign_type("Argument")],
                    },
                }],
                rest_parameter: false,
                callback_lifetimes: Vec::new(),
                release: None,
                return_type: foreign_type("Result"),
                origin: origin(),
            },
            CoreForeignMember::Value {
                symbol: "fixture/main::value".to_owned(),
                name: "value".to_owned(),
                host_name: "value".to_owned(),
                type_ref: foreign_type("Value"),
                origin: origin(),
            },
            CoreForeignMember::Namespace {
                symbol: "fixture/main::nested".to_owned(),
                name: "nested".to_owned(),
                host_name: "nested".to_owned(),
                origin: origin(),
                members: vec![CoreForeignMember::Value {
                    symbol: "fixture/main::nested.value".to_owned(),
                    name: "value".to_owned(),
                    host_name: "value".to_owned(),
                    type_ref: foreign_type("Nested"),
                    origin: origin(),
                }],
            },
        ],
    });
    let plan = TypeScriptOutputPlan::new([("fixture/domain".to_owned(), "./domain.js".to_owned())]);

    let lowered = lower_module_imports(&module, &plan).unwrap();

    assert_eq!(lowered.imports.len(), 1);
    assert_eq!(lowered.imports[0].bindings.len(), names.len());
    for name in names {
        let canonical = format!("fixture/domain::{name}");
        assert_eq!(
            lowered.type_names.get(&canonical).map(String::as_str),
            Some(name)
        );
        assert!(lowered.imports[0]
            .bindings
            .iter()
            .any(|binding| binding.type_only && binding.canonical == canonical));
    }
}

#[test]
fn freshens_same_spelling_owners_and_rewrites_exact_type_occurrences() {
    let left = "fixture/left::Hand";
    let right = "fixture/right::Hand";
    let mut module = module(
        vec![
            binding("Hand", left, "fixture/left", "Hand"),
            binding("Hand", right, "fixture/right", "Hand"),
        ],
        vec![external("Hand", left), external("Hand", right)],
    );
    module.adts.push(CoreAdt {
        newtype: false,
        symbol: "fixture/main::Hand".to_owned(),
        name: "Hand".to_owned(),
        visibility: Visibility::Private,
        opaque: false,
        type_parameters: Vec::new(),
        variants: Vec::new(),
        origin: origin(),
    });
    let plan = TypeScriptOutputPlan::new([
        ("fixture/left".to_owned(), "./left.js".to_owned()),
        ("fixture/right".to_owned(), "./right.js".to_owned()),
    ]);

    let lowered = lower_core_module_to_typescript_ir_with_plan(module, &plan).unwrap();
    let parameters = match &lowered.functions[0] {
        crate::TypeScriptFunction::ConstFunction { parameters, .. } => parameters,
    };

    assert_eq!(parameters[0].type_name, "Hand_1");
    assert_eq!(parameters[1].type_name, "Hand_2");
    assert_eq!(lowered.source_imports[0].bindings[0].local, "Hand_1");
    assert_eq!(lowered.source_imports[1].bindings[0].local, "Hand_2");
}

#[test]
fn rejects_missing_binding_provider_or_output_plan_without_a_spelling_fallback() {
    let canonical = "fixture/domain::Hand";
    let missing_binding = module(
        Vec::new(),
        vec![CoreType::Named {
            name: "Maybe".to_owned(),
            arguments: vec![external("Hand", canonical)],
        }],
    );
    assert_eq!(
        lower_core_module_to_typescript_ir_with_plan(
            missing_binding,
            &TypeScriptOutputPlan::default(),
        )
        .unwrap_err(),
        TypeScriptLoweringError::MissingExternalTypeBinding {
            canonical: canonical.to_owned(),
        }
    );

    let missing_provider = module(
        vec![ExternalTypeBinding {
            arity: None,
            spelling: "Hand".to_owned(),
            canonical: canonical.to_owned(),
            provider: None,
        }],
        vec![external("Hand", canonical)],
    );
    assert_eq!(
        lower_module_imports(&missing_provider, &TypeScriptOutputPlan::default())
            .err()
            .unwrap(),
        TypeScriptLoweringError::MissingSourceTypeProvider {
            canonical: canonical.to_owned(),
        }
    );

    let missing_output = module(
        vec![binding("Hand", canonical, "fixture/domain", "Hand")],
        vec![external("Hand", canonical)],
    );
    assert_eq!(
        lower_module_imports(&missing_output, &TypeScriptOutputPlan::default())
            .err()
            .unwrap(),
        TypeScriptLoweringError::MissingTypeOutputSpecifier {
            module: "fixture/domain".to_owned(),
            canonical: canonical.to_owned(),
        }
    );
}
