use crate::{
    type_module, type_module_public_interface, TypedInstanceEvidence, TypedInstanceImplementation,
    TypedType,
};
use seseragi_syntax::InterfaceType;

mod alias_constructors;
mod alias_heads;
mod overlap;
mod structural_aliases;
mod unsupported_shapes;
mod where_order;

#[test]
fn selects_non_generic_derived_show_as_typed_evidence() {
    let typed = type_module(
        "artifact/derived-show/main.ssrg",
        "type AppError deriving Show =\n  | StdinFailure StdinError\n  | UnknownHand String\n  | ConsoleFailure ConsoleError\n",
    );

    assert_eq!(typed.instances.len(), 1);
    let instance = &typed.instances[0];
    assert_eq!(instance.identity, "Show<artifact/derived-show::AppError>");
    assert_eq!(instance.trait_name, "Show");
    assert_eq!(instance.arguments, vec![named("AppError")]);
    assert_eq!(
        instance.type_identity.as_deref(),
        Some("artifact/derived-show::AppError")
    );
    assert!(instance.constraints.is_empty());
    assert!(matches!(
        &instance.implementation,
        TypedInstanceImplementation::DerivedShow {
            adt_symbol,
            payload_evidence,
            ..
        }
            if adt_symbol == "artifact/derived-show::AppError"
                && payload_evidence.len() == 3
                && payload_evidence.iter().all(|evidence| matches!(
                    evidence.evidence,
                    TypedInstanceEvidence::Standard { .. }
                ))
    ));

    let json = serde_json::to_value(&typed).expect("typed module serializes");
    assert_eq!(json["instances"][0]["trait"], "Show");
    assert_eq!(
        json["instances"][0]["implementation"]["kind"],
        "derived-show"
    );
}

#[test]
fn accepts_payload_with_a_local_derived_show_instance() {
    let typed = type_module(
        "artifact/nested-derived-show/main.ssrg",
        "type Outer deriving Show = | Nested Detail\ntype Detail deriving Show = | Message String\n",
    );

    assert_eq!(typed.instances.len(), 2);
    assert_eq!(
        typed.instances[0].type_identity.as_deref(),
        Some("artifact/nested-derived-show::Outer")
    );
    assert_eq!(
        typed.instances[1].type_identity.as_deref(),
        Some("artifact/nested-derived-show::Detail")
    );
    assert!(matches!(
        &typed.instances[0].implementation,
        TypedInstanceImplementation::DerivedShow {
            payload_evidence,
            ..
        } if matches!(
            payload_evidence.as_slice(),
            [evidence] if matches!(
                &evidence.evidence,
                TypedInstanceEvidence::Local { identity, .. }
                    if identity == "Show<artifact/nested-derived-show::Detail>"
            )
        )
    ));
}

#[test]
fn excludes_derived_show_when_a_payload_instance_is_not_supported() {
    let typed = type_module(
        "artifact/unsupported-derived-show/main.ssrg",
        "type Callback deriving Show = | Callback (Int -> Int)\n",
    );

    assert!(typed.instances.is_empty());
}

#[test]
fn derives_show_and_debug_for_generic_adt_struct_and_newtype() {
    let typed = type_module(
        "artifact/generic-derived-display/main.ssrg",
        "\
type Box<A> deriving Show, Debug = | Box Array<A>
struct Profile<A> deriving Show, Debug { name: String, value: A }
newtype UserId deriving Show, Debug = Int
",
    );

    assert_eq!(typed.instances.len(), 6);
    for trait_name in ["Show", "Debug"] {
        let boxed = typed
            .instances
            .iter()
            .find(|instance| {
                instance.trait_name == trait_name
                    && instance
                        .type_identity
                        .as_deref()
                        .is_some_and(|identity| identity.contains("::Box<$0>"))
            })
            .expect("generic ADT display instance");
        assert_eq!(boxed.type_parameters, ["A"]);
        assert_eq!(
            boxed.constraints,
            [crate::TypedConstraint {
                name: trait_name.to_owned(),
                arguments: vec![named("A")],
            }]
        );
        assert!(matches!(
            &boxed.implementation,
            TypedInstanceImplementation::DerivedShow {
                payload_evidence,
                ..
            } if matches!(
                payload_evidence.as_slice(),
                [evidence] if matches!(
                    &evidence.evidence,
                    TypedInstanceEvidence::Standard {
                        evidence_arguments,
                        ..
                    } if matches!(
                        evidence_arguments.as_slice(),
                        [crate::TypedCallEvidence {
                            evidence: TypedInstanceEvidence::Parameter { index: 0 },
                            ..
                        }]
                    )
                )
            )
        ));
    }

    assert!(typed.instances.iter().any(|instance| {
        instance
            .type_identity
            .as_deref()
            .is_some_and(|identity| identity.contains("::Profile<$0>"))
            && instance.trait_name == "Debug"
    }));
    assert!(typed.instances.iter().any(|instance| {
        instance.type_identity.as_deref() == Some("artifact/generic-derived-display::UserId")
            && instance.trait_name == "Show"
    }));
}

#[test]
fn derives_json_codecs_with_generic_constraints_and_newtype_shape() {
    let typed = type_module(
        "artifact/derived-json/main.ssrg",
        "\
type Tree<A> deriving JsonEncode, JsonDecode = | Leaf A | Branch (Tree<A>, Tree<A>)
struct Profile<A> deriving JsonEncode, JsonDecode { name: String, value: A }
newtype UserId deriving JsonEncode, JsonDecode = Int
",
    );

    assert_eq!(typed.instances.len(), 6);
    for trait_name in ["JsonEncode", "JsonDecode"] {
        let tree = typed
            .instances
            .iter()
            .find(|instance| {
                instance.trait_name == trait_name && instance.identity.contains("Tree<$0>")
            })
            .expect("generic recursive JSON instance");
        assert_eq!(
            tree.constraints,
            [crate::TypedConstraint {
                name: trait_name.to_owned(),
                arguments: vec![named("A")],
            }]
        );
        assert!(matches!(
            &tree.implementation,
            TypedInstanceImplementation::DerivedJson {
                transparent_newtype: false,
                payload_evidence,
                ..
            } if payload_evidence.len() == 2
        ));

        let user_id = typed
            .instances
            .iter()
            .find(|instance| {
                instance.trait_name == trait_name && instance.identity.contains("UserId")
            })
            .expect("newtype JSON instance");
        assert!(matches!(
            user_id.implementation,
            TypedInstanceImplementation::DerivedJson {
                transparent_newtype: true,
                ..
            }
        ));
    }
}

#[test]
fn projects_selected_evidence_as_show_adt_interface_instance() {
    let interface = type_module_public_interface(
        "artifact/public-derived-show/main.ssrg",
        "pub type AppError deriving Show = | UnknownHand String\n",
    );

    assert_eq!(interface.instances.len(), 1);
    assert_eq!(
        interface.instances[0].identity.as_deref(),
        Some("Show<artifact/public-derived-show::AppError>")
    );
    assert_eq!(interface.instances[0].trait_name, "Show");
    assert_eq!(
        interface.instances[0].head,
        InterfaceType::Apply {
            constructor: "Show".to_owned(),
            arguments: vec![InterfaceType::ExternalNamed {
                name: "AppError".to_owned(),
                canonical: "artifact/public-derived-show::AppError".to_owned(),
                provider_module: "artifact/public-derived-show".to_owned(),
                provider_export: "AppError".to_owned(),
                arguments: Vec::new(),
            }],
        }
    );
    assert!(interface.instances[0].constraints.is_empty());

    let json = serde_json::to_value(&interface).expect("typed interface serializes");
    assert_eq!(
        json["instances"][0]["identity"],
        "Show<artifact/public-derived-show::AppError>"
    );
}

#[test]
fn assigns_distinct_identities_to_same_spelling_in_different_modules() {
    let source = "pub type AppError deriving Show = | Failed String\n";
    let left = type_module_public_interface("fixture/left/main.ssrg", source);
    let right = type_module_public_interface("fixture/right/main.ssrg", source);

    assert_eq!(
        left.instances[0].identity.as_deref(),
        Some("Show<fixture/left::AppError>")
    );
    assert_eq!(
        right.instances[0].identity.as_deref(),
        Some("Show<fixture/right::AppError>")
    );
    assert_ne!(left.instances[0].identity, right.instances[0].identity);
}

#[test]
fn types_user_defined_instance_methods_without_duplicating_the_interface_head() {
    let source = "\
pub type Badge = | Active
pub trait Identity<A> { fn identity value: A -> A }
instance Identity<Badge> { fn identity value: Badge -> Badge = value }
";
    let typed = type_module("artifact/user-instance/main.ssrg", source);

    assert_eq!(typed.instances.len(), 1);
    let instance = &typed.instances[0];
    assert_eq!(
        instance.identity,
        "artifact/user-instance::trait(Identity)<artifact/user-instance::Badge>"
    );
    assert_eq!(
        instance.trait_identity,
        "artifact/user-instance::trait(Identity)"
    );
    assert_eq!(instance.arguments, vec![named("Badge")]);
    assert_eq!(
        instance.argument_identities,
        ["artifact/user-instance::Badge"]
    );
    assert!(instance.type_identity.is_none());
    assert!(matches!(
        &instance.implementation,
        TypedInstanceImplementation::UserDefined { methods }
            if matches!(
                methods.as_slice(),
                [method]
                    if method.name == "identity"
                        && matches!(
                            &method.body,
                            crate::TypedExpr::Variable { name, type_ref, .. }
                                if name == "value" && type_ref == &named("Badge")
                        )
            )
    ));

    let interface = type_module_public_interface("artifact/user-instance/main.ssrg", source);
    assert_eq!(interface.instances.len(), 1);
    assert_eq!(
        interface.instances[0].identity.as_deref(),
        Some("artifact/user-instance::trait(Identity)<artifact/user-instance::Badge>")
    );
}

#[test]
fn retains_the_primary_type_identity_for_a_user_defined_show_instance() {
    let source = "\
type Badge = | Active
instance Show<Badge> { fn show value: Badge -> String = \"active\" }
";
    let typed = type_module("artifact/user-show-instance/main.ssrg", source);

    assert_eq!(typed.instances.len(), 1);
    assert_eq!(
        typed.instances[0].type_identity.as_deref(),
        Some("artifact/user-show-instance::Badge")
    );
}

#[test]
fn alpha_normalizes_generic_instance_binders_in_canonical_identity() {
    let source_for = |binder: &str| {
        format!(
            "trait Identity<A> {{ fn identity value: A -> A }}\n\
             instance<{binder}> Identity<{binder}> {{ fn identity value: {binder} -> {binder} = value }}\n"
        )
    };
    let left = type_module("artifact/generic-instance/main.ssrg", &source_for("T"));
    let right = type_module("artifact/generic-instance/main.ssrg", &source_for("Value"));

    assert_eq!(
        left.instances[0].identity,
        "artifact/generic-instance::trait(Identity)<$0>"
    );
    assert_eq!(left.instances[0].identity, right.instances[0].identity);
    assert_eq!(left.instances[0].type_parameters, vec!["T"]);
    assert_eq!(right.instances[0].type_parameters, vec!["Value"]);
}

#[test]
fn selects_local_instance_evidence_for_a_trait_method_call() {
    let typed = type_module(
        "artifact/trait-method-call/main.ssrg",
        "pub type Badge = | Active\n\
         pub trait Render<A> { fn render value: A -> String }\n\
         instance Render<Badge> { fn render value: Badge -> String = \"active\" }\n\
         pub fn label value: Badge -> String = render value\n",
    );

    let call = typed.declarations.iter().find_map(|declaration| {
        let crate::TypedDecl::Fn { symbol, body, .. } = declaration else {
            return None;
        };
        symbol.ends_with("::label").then_some(body)
    });
    assert!(matches!(
        call,
        Some(crate::TypedExpr::Call {
            trait_dispatch: Some(crate::TypedTraitDispatch { trait_identity, method, .. }),
            evidence,
            ..
        }) if trait_identity == "artifact/trait-method-call::trait(Render)"
            && method == "render"
            && matches!(evidence.as_slice(), [crate::TypedCallEvidence {
                evidence: TypedInstanceEvidence::Local { identity, .. },
                ..
            }] if identity == "artifact/trait-method-call::trait(Render)<artifact/trait-method-call::Badge>")
    ));
}

#[test]
fn selects_one_same_named_trait_method_from_argument_instance_evidence() {
    let typed = type_module(
        "artifact/trait-method-candidates/main.ssrg",
        "pub type Badge = | Active\n\
         pub type Mode = | Automatic\n\
         pub trait Render<A> { fn present value: A -> String }\n\
         pub trait Describe<A> { fn present value: A -> String }\n\
         instance Render<Badge> { fn present value: Badge -> String = \"active\" }\n\
         instance Describe<Mode> { fn present value: Mode -> String = \"automatic\" }\n\
         pub fn badge value: Badge -> String = present value\n\
         pub fn mode value: Mode -> String = present value\n",
    );

    let calls = typed
        .declarations
        .iter()
        .filter_map(|declaration| {
            let crate::TypedDecl::Fn { symbol, body, .. } = declaration else {
                return None;
            };
            Some((symbol.as_str(), body))
        })
        .collect::<Vec<_>>();
    assert!(matches!(
        calls.as_slice(),
        [(badge, crate::TypedExpr::Call {
            trait_dispatch: Some(crate::TypedTraitDispatch { trait_identity: badge_trait, .. }),
            evidence: badge_evidence,
            ..
        }), (mode, crate::TypedExpr::Call {
            trait_dispatch: Some(crate::TypedTraitDispatch { trait_identity: mode_trait, .. }),
            evidence: mode_evidence,
            ..
        })]
            if badge.ends_with("::badge")
                && mode.ends_with("::mode")
                && badge_trait.ends_with("::trait(Render)")
                && mode_trait.ends_with("::trait(Describe)")
                && matches!(badge_evidence.as_slice(), [crate::TypedCallEvidence {
                    evidence: TypedInstanceEvidence::Local { identity, .. }, ..
                }] if identity.ends_with("::trait(Render)<artifact/trait-method-candidates::Badge>"))
                && matches!(mode_evidence.as_slice(), [crate::TypedCallEvidence {
                    evidence: TypedInstanceEvidence::Local { identity, .. }, ..
                }] if identity.ends_with("::trait(Describe)<artifact/trait-method-candidates::Mode>"))
    ));
}

#[test]
fn selects_unconstrained_generic_local_instance_with_concrete_type_arguments() {
    let typed = type_module(
        "artifact/generic-instance-dispatch/main.ssrg",
        "pub trait Tag<A> { fn tag value: A -> String }\n\
         instance<T> Tag<Maybe<T>> { fn tag value: Maybe<T> -> String = \"maybe\" }\n\
         pub fn label value: Maybe<Int> -> String = tag value\n",
    );

    let call = typed.declarations.iter().find_map(|declaration| {
        let crate::TypedDecl::Fn { symbol, body, .. } = declaration else {
            return None;
        };
        symbol.ends_with("::label").then_some(body)
    });
    assert!(matches!(
        call,
        Some(crate::TypedExpr::Call {
            trait_dispatch: Some(crate::TypedTraitDispatch { trait_identity, method, .. }),
            evidence,
            ..
        }) if trait_identity == "artifact/generic-instance-dispatch::trait(Tag)"
            && method == "tag"
            && matches!(evidence.as_slice(), [crate::TypedCallEvidence {
                evidence: TypedInstanceEvidence::Local {
                    identity,
                    type_arguments,
                    ..
                },
                ..
            }] if identity == "artifact/generic-instance-dispatch::trait(Tag)<std/prelude::Maybe<$0>>"
                && type_arguments == &[named("Int")])
    ));
}

#[test]
fn selects_required_local_evidence_for_a_constrained_generic_instance() {
    let typed = type_module(
        "artifact/constrained-instance-dispatch/main.ssrg",
        "pub type Badge = | Active\n\
         pub trait Ready<A> { fn ready value: A -> String }\n\
         pub trait Render<A> { fn render value: A -> String }\n\
         instance Ready<Badge> { fn ready value: Badge -> String = \"active\" }\n\
         instance<T> Render<Maybe<T>> where Ready<T> {\n\
           fn render value: Maybe<T> -> String = \"ready\"\n\
         }\n\
         pub fn label value: Maybe<Badge> -> String = render value\n",
    );

    let call = typed.declarations.iter().find_map(|declaration| {
        let crate::TypedDecl::Fn { symbol, body, .. } = declaration else {
            return None;
        };
        symbol.ends_with("::label").then_some(body)
    });
    assert!(matches!(
        call,
        Some(crate::TypedExpr::Call {
            evidence,
            ..
        }) if matches!(evidence.as_slice(), [crate::TypedCallEvidence {
            evidence: TypedInstanceEvidence::Local {
                identity,
                type_arguments,
                evidence_arguments,
            },
            ..
        }] if identity == "artifact/constrained-instance-dispatch::trait(Render)<std/prelude::Maybe<$0>>"
            && type_arguments == &[named("Badge")]
            && matches!(evidence_arguments.as_slice(), [crate::TypedCallEvidence {
                constraint: crate::TypedConstraint { name, arguments },
                trait_identity: Some(trait_identity),
                evidence: TypedInstanceEvidence::Local {
                    identity: required_identity,
                    ..
                },
            }] if trait_identity == "artifact/constrained-instance-dispatch::trait(Ready)"
                && name == "Ready"
                && arguments == &[named("Badge")]
                && required_identity == "artifact/constrained-instance-dispatch::trait(Ready)<artifact/constrained-instance-dispatch::Badge>"))
    ));
}

#[test]
fn uses_instance_constraint_evidence_inside_a_method_body() {
    let typed = type_module(
        "artifact/scoped-instance-evidence/main.ssrg",
        "pub type Badge = | Active\n\
         pub trait Ready<A> { fn ready value: A -> String }\n\
         pub trait Inspect<A> { fn inspect value: A -> String }\n\
         instance Ready<Badge> { fn ready value: Badge -> String = \"active\" }\n\
         instance<T> Inspect<Maybe<T>> where Ready<T> {\n\
           fn inspect value: Maybe<T> -> String =\n\
             match value {\n\
               Nothing -> \"empty\"\n\
               Just item -> ready item\n\
             }\n\
         }\n",
    );

    assert!(matches!(
        &typed.instances[1].implementation,
        TypedInstanceImplementation::UserDefined { methods }
            if matches!(methods.as_slice(), [method]
                if matches!(&method.body, crate::TypedExpr::Match { arms, .. }
                    if matches!(arms.as_slice(), [_, arm]
                        if matches!(&arm.body, crate::TypedExpr::Call { evidence, .. }
                            if matches!(evidence.as_slice(), [crate::TypedCallEvidence {
                                evidence: TypedInstanceEvidence::Parameter { index: 0 },
                                ..
                            }])))))
    ));
}

#[test]
fn selects_method_constraint_evidence_for_the_call_and_method_body() {
    let typed = type_module(
        "artifact/method-constraint-dispatch/main.ssrg",
        "pub type Badge = | Active\n\
         pub trait Labeled<A> { fn label value: A -> String }\n\
         pub trait Render<A> {\n\
           fn render value: A -> String where Labeled<A>\n\
         }\n\
         instance Labeled<Badge> { fn label value: Badge -> String = \"active\" }\n\
         instance Render<Badge> {\n\
           fn render value: Badge -> String where Labeled<Badge> = label value\n\
         }\n\
         pub fn status value: Badge -> String = render value\n",
    );

    assert!(matches!(
        &typed.instances[1].implementation,
        TypedInstanceImplementation::UserDefined { methods }
            if matches!(methods.as_slice(), [method]
                if matches!(&method.body, crate::TypedExpr::Call { evidence, .. }
                    if matches!(evidence.as_slice(), [crate::TypedCallEvidence {
                        evidence: TypedInstanceEvidence::Parameter { index: 0 },
                        ..
                    }])))
    ));

    let call = typed.declarations.iter().find_map(|declaration| {
        let crate::TypedDecl::Fn { symbol, body, .. } = declaration else {
            return None;
        };
        symbol.ends_with("::status").then_some(body)
    });
    assert!(matches!(
        call,
        Some(crate::TypedExpr::Call {
            evidence,
            ..
        }) if matches!(evidence.as_slice(), [
            crate::TypedCallEvidence {
                evidence: TypedInstanceEvidence::Local { identity: render, .. },
                ..
            },
            crate::TypedCallEvidence {
                evidence: TypedInstanceEvidence::Local { identity: labeled, .. },
                ..
            },
        ] if render == "artifact/method-constraint-dispatch::trait(Render)<artifact/method-constraint-dispatch::Badge>"
            && labeled == "artifact/method-constraint-dispatch::trait(Labeled)<artifact/method-constraint-dispatch::Badge>")
    ));
}

fn named(name: &str) -> TypedType {
    TypedType::Named {
        name: name.to_owned(),
        arguments: Vec::new(),
    }
}

#[test]
fn derives_structural_instances_with_nominal_eq_requirements() {
    let typed = type_module(
        "artifact/derived-structural/main.ssrg",
        r#"
struct Profile<A> deriving Eq, Ord, Hash { name: String, value: A }
newtype UserId deriving Eq, Ord, Hash = Int
type Tree<A> deriving Eq, Ord, Hash = | Leaf A | Branch (Tree<A>, Tree<A>)
"#,
    );
    assert_eq!(typed.instances.len(), 9, "{:#?}", typed.instances);
    for instance in &typed.instances {
        assert!(matches!(
            &instance.implementation,
            TypedInstanceImplementation::DerivedStructural { .. }
        ));
        if instance.trait_name != "Eq" {
            assert_eq!(instance.constraints[0].name, "Eq");
        }
    }
}

#[test]
fn derives_eq_for_nested_standard_payloads() {
    for payload in [
        "Array<A>",
        "List<A>",
        "Maybe<A>",
        "Either<String, A>",
        "Array<List<Maybe<Either<String, A>>>>",
    ] {
        let source = format!("struct Nested<A> deriving Eq {{ value: {payload} }}\n");
        let typed = type_module("artifact/derived-nested/main.ssrg", &source);
        assert_eq!(
            typed.instances.len(),
            1,
            "{payload}: {:?}",
            crate::semantic_diagnostics("artifact/derived-nested/main.ssrg", &source)
        );
    }
}

#[test]
fn structural_deriving_does_not_constrain_nested_phantom_parameters() {
    let typed = type_module("artifact/derived-phantom/main.ssrg", "type Phantom<A> deriving Eq = | Phantom\nstruct Outer<A> deriving Eq { value: Phantom<A> }\n");
    assert_eq!(typed.instances.len(), 2);
    assert!(typed
        .instances
        .iter()
        .all(|instance| instance.constraints.is_empty()));
}

#[test]
fn structural_deriving_accepts_conditional_explicit_eq_evidence() {
    let source = "struct Box<A> deriving Hash { value: A }\ninstance<A> Eq<Box<A>> where Show<A> { fn eq left: Box<A> -> right: Box<A> -> Bool = show left.value == show right.value }\n";
    let typed = type_module("artifact/derived-custom-eq/main.ssrg", source);
    assert!(
        typed
            .instances
            .iter()
            .any(|instance| instance.trait_name == "Hash"),
        "{:?}",
        crate::semantic_diagnostics("artifact/derived-custom-eq/main.ssrg", source)
    );
}

#[test]
fn structural_deriving_composes_nested_generic_nominal_evidence() {
    let source = "struct Detail<A> deriving Eq, Ord, Hash { value: A }\nstruct Outer<A> deriving Eq, Ord, Hash { nested: Detail<A> }\n";
    let typed = type_module("artifact/derived-nested-generic/main.ssrg", source);
    assert_eq!(
        typed.instances.len(),
        6,
        "{:?}",
        crate::semantic_diagnostics("artifact/derived-nested-generic/main.ssrg", source)
    );
}

mod constructor_coherence;
