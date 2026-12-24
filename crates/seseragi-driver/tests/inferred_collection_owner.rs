use seseragi_driver::{analyze_module, compile_module, BuildProfile, CompileInput};

#[test]
fn original_array_shadow_keeps_its_literal_owner_through_generic_call_inference() {
    let original = include_str!("../../../examples/spec/fixtures/rust-backend-regressions/inferred-builtin-array-owner.ssrg");
    for profile in [BuildProfile::Development, BuildProfile::Release] {
        for source in [
            original.to_owned(),
            original.replace("show [Box [1, 2]]", "show [Box [[], [1, 2]]]"),
        ] {
            let input = || {
                CompileInput::new("owner-雪🙂.ssrg", "proof/owner", &source).with_profile(profile)
            };
            compile_module(input()).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
            assert!(analyze_module(input()).diagnostics.diagnostics.is_empty());
        }
    }
}

#[test]
fn inferred_builtin_literals_do_not_match_same_named_nominal_parameters() {
    for profile in [BuildProfile::Development, BuildProfile::Release] {
        for (decl, literal_expr, nominal_expr) in [
            (
                "pub type Array<A> = | LocalArray A\nfn keep<A> value: Array<A> -> Array<A> = value\npub fn probe -> Array<Int> =",
                "keep [1, 2]",
                "keep (LocalArray 1)",
            ),
            (
                "pub type List<A> = | LocalList A\nfn keep<A> value: List<A> -> List<A> = value\npub fn probe -> List<Int> =",
                "keep `[1, 2]",
                "keep (LocalList 1)",
            ),
        ] {
            for (expression, should_reject) in [(literal_expr, true), (nominal_expr, false)] {
                let source = format!("{decl} {expression}\n");
                let input = CompileInput::new("nominal-雪🙂.ssrg", "proof/owner", &source)
                    .with_profile(profile);
                if should_reject {
                    assert!(
                        compile_module(input).is_err(),
                        "builtin literal matched nominal type: {source}"
                    );
                } else {
                    compile_module(input).unwrap();
                }
            }
        }
    }
}

#[test]
fn original_list_and_comprehension_shadow_keep_their_literal_owners() {
    let array_original = include_str!(
        "../../../examples/spec/fixtures/rust-backend-regressions/inferred-builtin-array-owner.ssrg"
    );
    let list_original = include_str!(
        "../../../examples/spec/fixtures/rust-backend-regressions/inferred-builtin-list-owner.ssrg"
    );
    for profile in [BuildProfile::Development, BuildProfile::Release] {
        for source in [
            list_original.to_owned(),
            array_original.replace(
                "show [Box [1, 2]]",
                "show [Box [[Just 1], [Nothing | x <- [1, 2]]]]",
            ),
            array_original.replace("show [Box [1, 2]]", "show [Box [[], [x | x <- [1, 2]]]]"),
        ] {
            let input = || {
                CompileInput::new("owner-list-雪🙂.ssrg", "proof/owner", &source)
                    .with_profile(profile)
            };
            compile_module(input()).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
            assert!(analyze_module(input()).diagnostics.diagnostics.is_empty());
        }
    }
}
