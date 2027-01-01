use serde_json::json;
use seseragi_lowering::GeneratedModule;
use seseragi_semantics::TypedModuleInterface;
use seseragi_syntax::{
    ByteSpan, InterfaceDependency, InterfaceExport, InterfaceImport, InterfaceInstance,
    InterfaceScheme, InterfaceType, Visibility,
};

use crate::execution_case::effect_contract::model::{
    DictionaryImport, EffectEntryContract, FailureRenderer, ProjectFailureRendererCatalog,
};

mod project;

fn named(name: &str) -> InterfaceType {
    InterfaceType::Named {
        name: name.to_owned(),
        arguments: Vec::new(),
    }
}

fn type_export(name: &str) -> InterfaceExport {
    InterfaceExport {
        environment_parameters: Vec::new(),
        symbol: format!("artifact/example::{name}"),
        namespace: "type".to_owned(),
        name: name.to_owned(),
        deprecation: None,
        constructor_of: None,
        call_arity: None,
        visibility: Visibility::Public,
        declaration_kind: Some("type".to_owned()),
        declaration: ByteSpan { start: 0, end: 8 },
        scheme: InterfaceScheme {
            type_parameters: Vec::new(),
            constraints: Vec::new(),
            type_ref: InterfaceType::TypeConstructor {
                name: name.to_owned(),
                arity: 0,
            },
        },
        methods: Vec::new(),
        representation: None,
    }
}

fn show_instance(type_ref: InterfaceType) -> InterfaceInstance {
    InterfaceInstance {
        identity: Some("Show<artifact/example::AppError>".to_owned()),
        provider_module: Some("artifact/example".to_owned()),
        trait_identity: Some("Show".to_owned()),
        argument_identities: vec!["artifact/example::AppError".to_owned()],
        type_identity: Some("artifact/example::AppError".to_owned()),
        trait_name: "Show".to_owned(),
        type_parameters: Vec::new(),
        head: InterfaceType::Apply {
            constructor: "Show".to_owned(),
            arguments: vec![type_ref],
        },
        constraints: Vec::new(),
        origin: ByteSpan { start: 0, end: 8 },
    }
}

fn interface_with_exports(
    exports: Vec<InterfaceExport>,
    instances: Vec<InterfaceInstance>,
) -> TypedModuleInterface {
    TypedModuleInterface {
        namespace_deprecations: Vec::new(),
        operator_deprecations: Vec::new(),
        schema: 1,
        stage: "typed-interface".to_owned(),
        module: "artifact/example".to_owned(),
        source: "main.ssrg".to_owned(),
        dependencies: Vec::new(),
        exports,
        operators: Vec::new(),
        instances: instances.into_iter().map(std::sync::Arc::new).collect(),
    }
}

fn interface(instances: Vec<InterfaceInstance>) -> TypedModuleInterface {
    interface_with_exports(vec![type_export("AppError")], instances)
}

fn interface_with_imported_type(name: &str) -> TypedModuleInterface {
    let mut interface = interface_with_exports(Vec::new(), Vec::new());
    interface.dependencies = vec![InterfaceDependency {
        specifier: "./domain".to_owned(),
        module: "artifact/domain".to_owned(),
        origin: ByteSpan { start: 0, end: 20 },
        imports: vec![InterfaceImport {
            namespace: "type".to_owned(),
            name: name.to_owned(),
            symbol: format!("artifact/domain::{name}"),
            local_name: None,
        }],
    }];
    interface
}

fn generated_instances(instances: serde_json::Value) -> GeneratedModule {
    generated_module("artifact/example", instances)
}

fn generated_module(module: &str, instances: serde_json::Value) -> GeneratedModule {
    serde_json::from_value(json!({
        "schema": 1,
        "module": module,
        "target": "typescript-es2022",
        "runtime": {
            "identity": "@seseragi/runtime",
            "abiMajor": 1,
            "unicodeVersion": seseragi_syntax::unicode::UNICODE_VERSION,
            "requirements": []
        },
        "exports": [],
        "instances": instances,
        "outputs": {
            "typescript": "main.ts",
            "sourceMap": "main.ts.map"
        }
    }))
    .unwrap()
}

fn generated_show(dictionary_export: &str) -> serde_json::Value {
    json!({
        "identity": "Show<artifact/example::AppError>",
        "trait": "Show",
        "arguments": [{ "kind": "reference", "name": "AppError", "arguments": [] }],
        "head": { "kind": "reference", "name": "AppError", "arguments": [] },
        "typeIdentity": "artifact/example::AppError",
        "dictionaryExport": dictionary_export,
    })
}

fn resolve_effect_entry_contract(
    interface: &TypedModuleInterface,
    failure: &InterfaceType,
    generated_module: &GeneratedModule,
) -> Result<EffectEntryContract, String> {
    super::resolve_effect_entry_contract(interface, failure, generated_module, "./main.ts")
}

#[test]
fn canonical_standard_failures_preserve_runtime_renderers_and_reject_forged_owners() {
    let generated = generated_instances(json!([]));
    let catalog = ProjectFailureRendererCatalog::new(
        Vec::<(String, &GeneratedModule)>::new(),
        Vec::<(String, &TypedModuleInterface)>::new(),
        Vec::<(String, String)>::new(),
    );
    for (name, provider) in [
        ("Never", "std/prelude"),
        ("Int", "std/prelude"),
        ("String", "std/prelude"),
        ("ConsoleError", "std/prelude"),
        ("ConsoleError", "std/console"),
        ("StdinError", "std/prelude"),
        ("StdinError", "std/stdin"),
    ] {
        let typed = interface_with_exports(vec![type_export(name)], Vec::new());
        let failure = InterfaceType::ExternalNamed {
            name: "RenamedFailure".to_owned(),
            canonical: format!("std/prelude::{name}"),
            provider_module: provider.to_owned(),
            provider_export: name.to_owned(),
            arguments: Vec::new(),
        };
        let expected =
            resolve_effect_entry_contract(&interface(Vec::new()), &named(name), &generated)
                .unwrap();
        assert_eq!(
            resolve_effect_entry_contract(&typed, &failure, &generated).unwrap(),
            expected
        );
        assert_eq!(
            super::project::resolve(&typed, &failure, &generated, "./main.ts", &catalog).unwrap(),
            expected
        );
        for field in ["canonical", "provider", "export", "arguments"] {
            let mut forged = failure.clone();
            let InterfaceType::ExternalNamed {
                canonical,
                provider_module,
                provider_export,
                arguments,
                ..
            } = &mut forged
            else {
                unreachable!()
            };
            match field {
                "canonical" => *canonical = format!("artifact/other::{name}"),
                "provider" => *provider_module = "artifact/other".to_owned(),
                "export" => *provider_export = "Other".to_owned(),
                "arguments" => arguments.push(named("Int")),
                _ => unreachable!(),
            }
            assert!(
                resolve_effect_entry_contract(&typed, &forged, &generated).is_err(),
                "{name}: {field}"
            );
            assert!(
                super::project::resolve(&typed, &forged, &generated, "./main.ts", &catalog)
                    .is_err(),
                "{name}: {field}"
            );
        }
    }
}

#[test]
fn leaves_never_without_a_dictionary_contract() {
    let typed = interface(Vec::new());
    let generated = generated_instances(json!([]));

    assert_eq!(
        resolve_effect_entry_contract(&typed, &named("Never"), &generated).unwrap(),
        EffectEntryContract {
            failure_renderer: FailureRenderer::Never,
        }
    );
}

#[test]
fn resolves_a_unique_selected_show_dictionary_from_generated_metadata() {
    let typed = interface(vec![show_instance(named("AppError"))]);
    let generated = generated_instances(json!([generated_show("__ssrg$instance$Show$0")]));

    assert_eq!(
        resolve_effect_entry_contract(&typed, &named("AppError"), &generated).unwrap(),
        EffectEntryContract {
            failure_renderer: FailureRenderer::Show {
                dictionary: DictionaryImport {
                    module: "./main.ts".to_owned(),
                    export: "__ssrg$instance$Show$0".to_owned(),
                },
            },
        }
    );
}

#[test]
fn resolves_standard_show_dictionaries_without_local_instance_metadata() {
    let typed = interface_with_exports(Vec::new(), Vec::new());
    let generated = generated_instances(json!([]));

    for (failure, export) in [
        ("Int", "intShow"),
        ("String", "stringShow"),
        ("ConsoleError", "consoleErrorShow"),
        ("StdinError", "stdinErrorShow"),
    ] {
        assert_eq!(
            resolve_effect_entry_contract(&typed, &named(failure), &generated).unwrap(),
            EffectEntryContract {
                failure_renderer: FailureRenderer::Show {
                    dictionary: DictionaryImport {
                        module: "@seseragi/runtime/show".to_owned(),
                        export: export.to_owned(),
                    },
                },
            }
        );
    }
}

#[test]
fn local_export_shadows_a_standard_failure_type_spelling() {
    let generated = generated_instances(json!([]));

    for failure in ["Never", "String", "ConsoleError", "StdinError"] {
        let local = interface_with_exports(vec![type_export(failure)], Vec::new());
        let error = resolve_effect_entry_contract(&local, &named(failure), &generated).unwrap_err();

        assert!(error.contains("requires a selected Show instance"));
        assert!(!error.contains("@seseragi/runtime/show"));
    }
}

#[test]
fn imported_user_type_shadows_a_standard_failure_type_spelling() {
    let generated = generated_instances(json!([]));

    for failure in ["Never", "String", "ConsoleError", "StdinError"] {
        let imported = interface_with_imported_type(failure);
        let error =
            resolve_effect_entry_contract(&imported, &named(failure), &generated).unwrap_err();

        assert!(error.contains("resolves to user type artifact/domain"));
        assert!(error.contains("not standard runtime type"));
        assert!(!error.contains("@seseragi/runtime/show"));
    }
}

#[test]
fn requires_exactly_one_typed_interface_show_instance() {
    let generated = generated_instances(json!([generated_show("showAppError")]));
    let missing =
        resolve_effect_entry_contract(&interface(Vec::new()), &named("AppError"), &generated)
            .unwrap_err();
    assert!(missing.contains("requires a selected Show instance"));

    let duplicate = resolve_effect_entry_contract(
        &interface(vec![
            show_instance(named("AppError")),
            show_instance(named("AppError")),
        ]),
        &named("AppError"),
        &generated,
    )
    .unwrap_err();
    assert!(duplicate.contains("expected exactly one"));
}

#[test]
fn requires_exactly_one_matching_generated_dictionary() {
    let typed = interface(vec![show_instance(named("AppError"))]);
    let missing =
        resolve_effect_entry_contract(&typed, &named("AppError"), &generated_instances(json!([])))
            .unwrap_err();
    assert!(missing.contains("missing the Show dictionary"));

    let duplicate = resolve_effect_entry_contract(
        &typed,
        &named("AppError"),
        &generated_instances(json!([
            generated_show("showAppError1"),
            generated_show("showAppError2")
        ])),
    )
    .unwrap_err();
    assert!(duplicate.contains("duplicate Show dictionaries"));
}

#[test]
fn canonical_local_failure_owner_preserves_selected_show_for_both_entry_paths() {
    let failure = InterfaceType::ExternalNamed {
        name: "RenamedError".to_owned(),
        canonical: "artifact/example::AppError".to_owned(),
        provider_module: "artifact/example".to_owned(),
        provider_export: "AppError".to_owned(),
        arguments: Vec::new(),
    };
    let generated = generated_instances(json!([generated_show("showAppError")]));
    let catalog = ProjectFailureRendererCatalog::new(
        Vec::<(String, &GeneratedModule)>::new(),
        Vec::<(String, &TypedModuleInterface)>::new(),
        Vec::<(String, String)>::new(),
    );
    for head in [named("AppError"), failure.clone()] {
        let typed = interface(vec![show_instance(head)]);
        let expected = EffectEntryContract {
            failure_renderer: FailureRenderer::Show {
                dictionary: DictionaryImport {
                    module: "./main.ts".to_owned(),
                    export: "showAppError".to_owned(),
                },
            },
        };
        assert_eq!(
            resolve_effect_entry_contract(&typed, &failure, &generated).unwrap(),
            expected
        );
        assert_eq!(
            super::project::resolve(&typed, &failure, &generated, "./main.ts", &catalog).unwrap(),
            expected
        );
        for kind in ["canonical", "provider", "export", "arguments"] {
            let mut forged = failure.clone();
            let InterfaceType::ExternalNamed {
                canonical,
                provider_module,
                provider_export,
                arguments,
                ..
            } = &mut forged
            else {
                unreachable!();
            };
            match kind {
                "canonical" => *canonical = "artifact/other::AppError".to_owned(),
                "provider" => *provider_module = "artifact/other".to_owned(),
                "export" => *provider_export = "OtherError".to_owned(),
                "arguments" => arguments.push(named("Int")),
                _ => unreachable!(),
            }
            assert!(
                resolve_effect_entry_contract(&typed, &forged, &generated).is_err(),
                "{kind}"
            );
            assert!(
                super::project::resolve(&typed, &forged, &generated, "./main.ts", &catalog)
                    .is_err(),
                "{kind}"
            );
        }
    }
}

#[test]
fn local_failure_dictionary_head_checks_canonical_owner_and_export() {
    let head = InterfaceType::ExternalNamed {
        name: "RenamedError".to_owned(),
        canonical: "artifact/example::AppError".to_owned(),
        provider_module: "artifact/example".to_owned(),
        provider_export: "AppError".to_owned(),
        arguments: Vec::new(),
    };
    let generated = generated_instances(json!([generated_show("showAppError")]));
    assert!(resolve_effect_entry_contract(
        &interface(vec![show_instance(head.clone())]),
        &named("AppError"),
        &generated,
    )
    .is_ok());

    for kind in ["canonical", "provider", "export", "arguments"] {
        let mut forged = head.clone();
        let InterfaceType::ExternalNamed {
            canonical,
            provider_module,
            provider_export,
            arguments,
            ..
        } = &mut forged
        else {
            unreachable!();
        };
        match kind {
            "canonical" => *canonical = "artifact/other::AppError".to_owned(),
            "provider" => *provider_module = "artifact/other".to_owned(),
            "export" => *provider_export = "OtherError".to_owned(),
            "arguments" => arguments.push(named("Int")),
            _ => unreachable!(),
        }
        let error = resolve_effect_entry_contract(
            &interface(vec![show_instance(forged)]),
            &named("AppError"),
            &generated,
        )
        .unwrap_err();
        assert!(
            error.contains("requires a selected Show instance"),
            "{kind}: {error}"
        );
    }
}

#[test]
fn rejects_dictionary_exports_that_cannot_be_imported_as_typescript_names() {
    let typed = interface(vec![show_instance(named("AppError"))]);
    let generated = generated_instances(json!([generated_show("bad-name;inject()")]));

    let error = resolve_effect_entry_contract(&typed, &named("AppError"), &generated).unwrap_err();

    assert!(error.contains("invalid dictionaryExport"));
}
