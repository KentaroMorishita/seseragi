use seseragi_backend_rust::emit_rust_project;
use seseragi_lowering::CoreModule;

fn project() -> (Vec<CoreModule>, String) {
    let loaded = seseragi_project::load_local_project(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/spec/fixtures/rust-backend-projects/linked"
    ))
    .unwrap();
    let core = seseragi_driver::compile_core_local_project(&loaded).unwrap();
    (
        core.compiled
            .order
            .iter()
            .map(|id| core.compiled.modules[id].core_ir.clone())
            .collect(),
        core.entry_module,
    )
}

#[test]
fn canonical_project_owners_and_entry_module_are_checked() {
    let (modules, entry) = project();
    let refs = modules.iter().collect::<Vec<_>>();
    let emitted = emit_rust_project(&refs, &entry, "probe").unwrap();
    assert_eq!(emitted.metadata.modules.len(), 5);
    assert_eq!(emitted.metadata.entry, format!("{entry}::probe"));
    assert!(emit_rust_project(&refs, &entry, "privateValue").is_err());
    let mut reversed = refs.clone();
    reversed.reverse();
    let error = emit_rust_project(&reversed, &entry, "probe").unwrap_err();
    assert!(error.origin.is_some());
    assert!(error.message.contains("dependency"));
    let mut duplicate = refs;
    duplicate.push(&modules[0]);
    assert!(emit_rust_project(&duplicate, &entry, "probe").is_err());
}

#[test]
fn inherent_method_owners_require_a_local_nominal_declaration_and_unique_symbols() {
    let module = seseragi_driver::compile_core_module(seseragi_driver::CompileInput::new(
        "methods.ssrg",
        "fixture/methods::main",
        include_str!("../../../examples/spec/fixtures/rust-backend/generic-struct-methods.ssrg"),
    ))
    .unwrap()
    .core_ir;
    emit_rust_project(&[&module], &module.module, "probe").unwrap();
    let index = module
        .functions
        .iter()
        .position(|function| function.symbol.ends_with("::Box::map"))
        .unwrap();
    for symbol in [
        "other/main::Box::map",
        "fixture/methods::main::Unknown::map",
        "fixture/methods::main::Box::map::nested",
        "fixture/methods::main::Box::",
    ] {
        let mut forged = module.clone();
        forged.functions[index].symbol = symbol.into();
        let error = emit_rust_project(&[&forged], &forged.module, "probe").unwrap_err();
        assert_eq!(
            error.message, "Rust backend: invalid or duplicate canonical symbol owner",
            "{symbol}"
        );
        assert_eq!(error.origin, Some(forged.functions[index].origin.clone()));
        assert_eq!(error.module.as_deref(), Some(forged.module.as_str()));
    }
    let mut duplicate = module.clone();
    duplicate.functions.push(module.functions[index].clone());
    let error = emit_rust_project(&[&duplicate], &duplicate.module, "probe").unwrap_err();
    assert_eq!(
        error.message,
        "Rust backend: invalid or duplicate canonical symbol owner"
    );
}

fn counterfeit_import(value: &mut serde_json::Value, kind: usize) -> usize {
    match value {
        serde_json::Value::Object(fields) => {
            if fields.get("kind").and_then(|v| v.as_str()) == Some("imported")
                && fields.contains_key("providerModule")
            {
                if kind == 0 {
                    fields.insert("providerModule".into(), "counterfeit/provider".into());
                } else {
                    fields.insert("kind".into(), "local".into());
                    fields.remove("providerModule");
                }
                1
            } else {
                fields
                    .values_mut()
                    .map(|v| counterfeit_import(v, kind))
                    .sum()
            }
        }
        serde_json::Value::Array(items) => {
            items.iter_mut().map(|v| counterfeit_import(v, kind)).sum()
        }
        _ => 0,
    }
}

#[test]
fn imported_evidence_cannot_be_rebound_to_a_name_or_a_local_factory() {
    let (modules, entry) = project();
    for kind in 0..2 {
        let mut encoded = serde_json::to_value(&modules).unwrap();
        for module in encoded.as_array_mut().unwrap() {
            for key in ["adts", "bindings", "functions"] {
                module
                    .as_object_mut()
                    .unwrap()
                    .entry(key)
                    .or_insert(serde_json::json!([]));
            }
        }
        assert!(counterfeit_import(&mut encoded, kind) > 0);
        let changed: Vec<CoreModule> = serde_json::from_value(encoded).unwrap();
        let error =
            emit_rust_project(&changed.iter().collect::<Vec<_>>(), &entry, "probe").unwrap_err();
        assert!(error.message.contains("provider owner"), "{error:?}");
        assert!(error.origin.is_some());
        assert!(error.module.is_some());
    }
}

#[test]
fn display_children_keep_provider_identity_and_instantiated_types() {
    for fixture in [
        "tuple-display",
        "array-display",
        "instance-alias",
        "local-dictionaries",
        "method-dictionaries",
    ] {
        let loaded = seseragi_project::load_local_project(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples/spec/fixtures/rust-backend-projects")
                .join(fixture),
        )
        .unwrap();
        let checked = seseragi_driver::compile_core_local_project(&loaded).unwrap();
        let modules = checked
            .compiled
            .order
            .iter()
            .map(|id| checked.compiled.modules[id].core_ir.clone())
            .collect::<Vec<_>>();
        emit_rust_project(
            &modules.iter().collect::<Vec<_>>(),
            &checked.entry_module,
            "main",
        )
        .unwrap();
        fn mutate(value: &mut serde_json::Value, kind: usize) -> usize {
            match value {
                serde_json::Value::Object(fields) => {
                    if fields.get("kind").and_then(|v| v.as_str()) == Some("imported")
                        && fields
                            .get("identity")
                            .and_then(|v| v.as_str())
                            .is_some_and(|v| {
                                (v.contains("::Box<") || v.contains("::Holder<"))
                                    && (v.starts_with("std/prelude::Show<")
                                        || v.contains("::trait(Render)<"))
                            })
                    {
                        if kind == 0 {
                            fields.insert("providerModule".into(), "counterfeit/provider".into());
                        } else if kind == 1 {
                            fields.insert(
                                "typeArguments".into(),
                                serde_json::json!([{"kind":"named","name":"Bool","arguments":[]}]),
                            );
                        } else {
                            let child = fields["evidenceArguments"][0]["constraint"]
                                .as_object_mut()
                                .unwrap();
                            child.insert("traitIdentity".into(), "user::Show".into());
                        }
                        1
                    } else {
                        fields.values_mut().map(|v| mutate(v, kind)).sum()
                    }
                }
                serde_json::Value::Array(items) => items.iter_mut().map(|v| mutate(v, kind)).sum(),
                _ => 0,
            }
        }
        for kind in 0..3 {
            let mut encoded = serde_json::to_value(&modules).unwrap();
            for module in encoded.as_array_mut().unwrap() {
                for key in ["adts", "bindings", "functions"] {
                    module
                        .as_object_mut()
                        .unwrap()
                        .entry(key)
                        .or_insert(serde_json::json!([]));
                }
            }
            assert!(mutate(&mut encoded, kind) > 0);
            let changed: Vec<CoreModule> = serde_json::from_value(encoded).unwrap();
            let result = emit_rust_project(
                &changed.iter().collect::<Vec<_>>(),
                &checked.entry_module,
                "main",
            );
            let Err(error) = result else {
                panic!("{fixture}: counterfeit kind {kind} was accepted");
            };
            assert_eq!(error.code, "SES-RUST-0001");
            assert!(error.origin.is_some());
            assert!(error.module.is_some());
        }
    }
}

#[test]
fn operator_partial_project_keeps_the_selected_provider_owner() {
    for fixture in ["operator-partials", "equality-partials"] {
        let loaded = seseragi_project::load_local_project(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples/spec/fixtures/rust-backend-projects")
                .join(fixture),
        )
        .unwrap();
        let checked = seseragi_driver::compile_core_local_project(&loaded).unwrap();
        let modules = checked
            .compiled
            .order
            .iter()
            .map(|id| checked.compiled.modules[id].core_ir.clone())
            .collect::<Vec<_>>();
        emit_rust_project(
            &modules.iter().collect::<Vec<_>>(),
            &checked.entry_module,
            "probe",
        )
        .unwrap();
        for kind in 0..2 {
            let mut encoded = serde_json::to_value(&modules).unwrap();
            for module in encoded.as_array_mut().unwrap() {
                for key in ["adts", "bindings", "functions"] {
                    module
                        .as_object_mut()
                        .unwrap()
                        .entry(key)
                        .or_insert(serde_json::json!([]));
                }
            }
            assert!(counterfeit_import(&mut encoded, kind) > 0);
            let changed: Vec<CoreModule> = serde_json::from_value(encoded).unwrap();
            let error = emit_rust_project(
                &changed.iter().collect::<Vec<_>>(),
                &checked.entry_module,
                "probe",
            )
            .unwrap_err();
            assert!(error.message.contains("provider owner"), "{error:?}");
            assert!(error.origin.is_some());
        }
    }
}

#[test]
fn initialization_uses_source_import_postorder_instead_of_checking_order() {
    let loaded = seseragi_project::load_local_project(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/spec/fixtures/rust-backend-projects/globals"
    ))
    .unwrap();
    let core = seseragi_driver::compile_core_local_project(&loaded).unwrap();
    let modules = core
        .compiled
        .order
        .iter()
        .map(|id| &core.compiled.modules[id].core_ir)
        .collect::<Vec<_>>();
    let prefix = core.entry_module.rsplit_once("::").unwrap().0;
    let left = format!("{prefix}::left");
    let lib = format!("{prefix}::lib");
    let position = |order: &[String], id: &str| order.iter().position(|m| m == id).unwrap();
    assert!(position(&core.compiled.order, &left) < position(&core.compiled.order, &lib));
    let artifact = emit_rust_project(&modules, &core.entry_module, "main").unwrap();
    assert!(
        position(&artifact.metadata.modules, &lib) < position(&artifact.metadata.modules, &left)
    );
    assert_eq!(
        artifact.metadata.modules,
        seseragi_lowering::core_module_initialization_order(&modules, &core.entry_module).unwrap()
    );
}

#[test]
fn constructor_method_declarations_keep_their_package_owner_and_kind() {
    let loaded = seseragi_project::load_local_project(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/spec/fixtures/rust-backend-projects/constructor-methods"),
    )
    .unwrap();
    let core = seseragi_driver::compile_core_local_project(&loaded).unwrap();
    let modules = core
        .compiled
        .order
        .iter()
        .map(|id| core.compiled.modules[id].core_ir.clone())
        .collect::<Vec<_>>();
    assert_eq!(modules.len(), 3);
    emit_rust_project(
        &modules.iter().collect::<Vec<_>>(),
        &core.entry_module,
        "main",
    )
    .unwrap();
    for mutation in 0..3 {
        let mut changed = modules.clone();
        let declaration = changed
            .iter_mut()
            .find_map(|m| m.trait_methods.first_mut())
            .unwrap();
        match mutation {
            0 => declaration.trait_identity = "counterfeit::trait(Pick)".into(),
            1 => declaration.trait_parameters[0].arity = 0,
            _ => declaration.signature.type_parameters[0].arity = 1,
        }
        let error = emit_rust_project(
            &changed.iter().collect::<Vec<_>>(),
            &core.entry_module,
            "main",
        )
        .unwrap_err();
        assert_eq!(error.code, "SES-RUST-0001");
        assert!(error.origin.is_some());
    }
}

#[test]
fn method_owned_constructors_keep_their_package_owner_and_kind() {
    let loaded = seseragi_project::load_local_project(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/spec/fixtures/rust-backend-projects/method-constructors"),
    )
    .unwrap();
    let core = seseragi_driver::compile_core_local_project(&loaded).unwrap();
    let modules = core
        .compiled
        .order
        .iter()
        .map(|id| core.compiled.modules[id].core_ir.clone())
        .collect::<Vec<_>>();
    assert_eq!(modules.len(), 3);
    emit_rust_project(
        &modules.iter().collect::<Vec<_>>(),
        &core.entry_module,
        "main",
    )
    .unwrap();
    for mutation in 0..4 {
        let mut changed = modules.clone();
        let declaration = changed
            .iter_mut()
            .find_map(|m| m.trait_methods.first_mut())
            .unwrap();
        match mutation {
            0 => declaration.trait_identity = "counterfeit::trait(Pick)".into(),
            1 => declaration.trait_parameters[0].arity = 0,
            2 => declaration.signature.type_parameters[0].arity = 0,
            _ => declaration.signature.type_parameters[0].arity = 2,
        }
        let error = emit_rust_project(
            &changed.iter().collect::<Vec<_>>(),
            &core.entry_module,
            "main",
        )
        .unwrap_err();
        assert_eq!(error.code, "SES-RUST-0001");
        assert!(error.origin.is_some());
    }
}

#[test]
fn method_owned_constraints_keep_their_package_contract_and_frames() {
    for fixture in ["method-wheres", "method-direct-wheres"] {
        let loaded = seseragi_project::load_local_project(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples/spec/fixtures/rust-backend-projects")
                .join(fixture),
        )
        .unwrap();
        let core = seseragi_driver::compile_core_local_project(&loaded).unwrap();
        let modules = core
            .compiled
            .order
            .iter()
            .map(|id| core.compiled.modules[id].core_ir.clone())
            .collect::<Vec<_>>();
        assert_eq!(modules.len(), 3);
        emit_rust_project(
            &modules.iter().collect::<Vec<_>>(),
            &core.entry_module,
            "main",
        )
        .unwrap();
        for mutation in 0..3 {
            let mut changed = modules.clone();
            let declaration = changed
                .iter_mut()
                .find_map(|m| m.trait_methods.first_mut())
                .unwrap();
            match mutation {
                0 => declaration.constraints[0].trait_identity = Some("std/prelude::Debug".into()),
                1 => declaration.signature.type_parameters[0].arity = 1,
                _ => declaration.constraints.clear(),
            }
            let error = emit_rust_project(
                &changed.iter().collect::<Vec<_>>(),
                &core.entry_module,
                "main",
            )
            .unwrap_err();
            assert_eq!(error.code, "SES-RUST-0001");
            assert!(error.origin.is_some());
        }
    }
}

// A dependency's foreign opaque type and function, imported but never used,
// do not need a native bridge: the type still has a declared owner.
#[test]
fn unused_foreign_imports_need_no_native_bridge() {
    let loaded = seseragi_project::load_local_project(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/spec/fixtures/rust-backend-projects/foreign-unused"
    ))
    .unwrap();
    let core = seseragi_driver::compile_core_local_project(&loaded).unwrap();
    let modules = core
        .compiled
        .order
        .iter()
        .map(|id| core.compiled.modules[id].core_ir.clone())
        .collect::<Vec<_>>();
    let refs = modules.iter().collect::<Vec<_>>();
    emit_rust_project(&refs, &core.entry_module, "main").unwrap();
    let diagnostics = seseragi_backend_rust::diagnose_rust_project(
        &refs,
        &core.entry_module,
        seseragi_backend_rust::RustDiagnosticTarget::Native,
        &seseragi_backend_rust::RustTargetOptions::default(),
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}
