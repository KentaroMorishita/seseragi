use seseragi_driver::{analyze_module, compile_module, BuildProfile, CompileInput};

#[test]
fn nested_record_struct_fields_survive_compile_and_analysis_in_both_profiles() {
    let original = include_str!(
        "../../../examples/spec/fixtures/rust-backend-regressions/nested-record-struct-field.ssrg"
    );
    let construction = "// 雪🙂\nstruct Envelope<A> { first: A, payload: { label: String }, after: Bool }\nlet value = Envelope { first: 7, payload: { label: \"雪🙂\" }, after: True }\nfn probe value: Envelope<Int> -> Bool = value.after\n";
    for source in [original, construction] {
        for profile in [BuildProfile::Development, BuildProfile::Release] {
            let input = || {
                CompileInput::new("nested-雪🙂.ssrg", "proof/struct", source).with_profile(profile)
            };
            let compiled = compile_module(input()).unwrap();
            assert!(analyze_module(input()).diagnostics.diagnostics.is_empty());
            assert_eq!(
                compiled.core_ir.structs[0]
                    .fields
                    .iter()
                    .map(|f| f.name.as_str())
                    .collect::<Vec<_>>(),
                ["first", "payload", "after"]
            );
        }
    }
}

#[test]
fn fields_after_nested_records_keep_their_actual_type_error_and_utf8_span() {
    let source = "// 雪🙂\nstruct Envelope { payload: { label: String }, after: Bool }\nlet value = Envelope { payload: { label: \"雪🙂\" }, after: 42 }\n";
    for profile in [BuildProfile::Development, BuildProfile::Release] {
        let input =
            || CompileInput::new("nested-雪🙂.ssrg", "proof/struct", source).with_profile(profile);
        let error = compile_module(input()).unwrap_err();
        let diagnostic = error
            .diagnostics
            .iter()
            .find(|d| d.message_key == "struct.field-type-mismatch")
            .unwrap_or_else(|| panic!("{error:?}"));
        assert_eq!(
            &source[diagnostic.primary.start..diagnostic.primary.end],
            "42"
        );
        assert_eq!(analyze_module(input()).diagnostics, error);
    }
}

#[test]
fn adts_and_newtypes_are_not_unchecked_struct_record_casts() {
    for source in [
        "// 雫🙂\ntype Key = | Key { value: Int }\nlet invalid = Key { value: 42 }\n",
        "// 雫🙂\nnewtype Key = { value: Int }\nlet invalid = Key { value: 42 }\n",
        "// 雫🙂\ntype Key = | First { value: Int } | Second\nlet invalid = Key { value: 42 }\n",
        "// 雫🙂\nalias Key = Int\nlet invalid = Key {}\n",
        "// 雫🙂\nimport * as maps from \"std/map\"\nalias Key = maps.Map<String, Int>\nlet invalid = Key {}\n",
        "// 雫🙂\ntype Wrapped = | Wrap Int\nalias Key = Wrapped\nlet invalid = Key {}\n",
        "// 雫🙂\nlet invalid = Int {}\n",
        "// 雫🙂\nstruct Box<A> { value: A }\nalias Key<A> = Box<A>\nlet invalid = Key<Int, Bool> { value: 42 }\n",
        include_str!("fixtures/struct-style-adt-map.ssrg"),
    ] {
        for profile in [BuildProfile::Development, BuildProfile::Release] {
            let input = || {
                CompileInput::new("struct-雪🙂.ssrg", "proof/struct", source).with_profile(profile)
            };
            let error =
                compile_module(input()).expect_err("construction needs a checked struct target");
            let diagnostics: Vec<_> = error
                .diagnostics
                .iter()
                .filter(|d| d.message_key == "struct.construction-on-non-struct")
                .collect();
            assert!(!diagnostics.is_empty(), "{error:?}");
            for diagnostic in diagnostics {
                assert_eq!(diagnostic.code, "SES-T0101");
                assert_eq!(
                    &source[diagnostic.primary.start..diagnostic.primary.end],
                    if source.contains("let invalid = Int {") { "Int" } else { "Key" }
                );
            }
            assert_eq!(analyze_module(input()).diagnostics, error);
        }
    }
}

#[test]
fn ordinary_struct_alias_and_explicit_adt_record_payload_remain_valid() {
    for source in [
        "struct Key { value: Int }\nlet valid = Key { value: 42 }\n",
        "struct Key { value: Int }\nalias Alias = Key\nlet valid = Alias { value: 42 }\n",
        "struct Box<A> { value: A }\nalias Alias<A> = Box<A>\nlet valid = Alias<Int> { value: 42 }\n",
        "struct Pair<A, B> { first: A, second: B }\nalias Swap<A, B> = Pair<B, A>\nlet valid = Swap<Int, String> { first: \"snow\", second: 42 }\n",
        "struct Box<A> { value: A }\nalias Fixed = Box<Int>\nlet valid = Fixed { value: 42 }\n",
        "struct Box<A> { value: A }\nalias Alias<A> = Box<A>\nfn make<A> value: A -> Alias<A> = Alias<A> { value }\nlet valid = make 42\n",
        "type Key = | Key { value: Int }\nlet valid = Key ({ value: 42 })\n",
        "newtype Key = { value: Int }\nlet valid = Key ({ value: 42 })\n",
    ] {
        for profile in [BuildProfile::Development, BuildProfile::Release] {
            compile_module(
                CompileInput::new("struct-control.ssrg", "proof/struct", source)
                    .with_profile(profile),
            )
            .unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        }
    }
}

#[test]
fn aliases_check_fields_against_the_canonical_struct_arguments() {
    for (source, key, expected) in [
        ("struct Box { value: Int }\nalias Key = Box\nlet invalid = Key { value: False }\n", "struct.field-type-mismatch", "False"),
        ("struct Box<A> { value: A }\nalias Key = Box<Int>\nlet invalid = Key { value: False }\n", "struct.field-type-mismatch", "False"),
        ("struct Pair<A, B> { first: A, second: B }\nalias Key<A> = Pair<Int, A>\nlet invalid = Key<String> { first: False, second: \"snow\" }\n", "struct.field-type-mismatch", "False"),
        ("struct Pair<A, B> { first: A, second: B }\nalias Key<A> = Pair<A, A>\nlet invalid = Key<Int> { first: 1, second: False }\n", "struct.field-type-mismatch", "False"),
        ("import * as maps from \"std/map\"\nstruct Store { values: maps.Map<String, Int> }\nalias Key = Store\nlet invalid = Key { values: {} }\n", "struct.field-type-mismatch", "{}"),
        ("struct Box { value: Int }\nalias Key = Box\nlet invalid = Key {}\n", "struct.field-missing", "Key"),
    ] {
        let source=format!("// 雫🙂\n{source}");
        for profile in [BuildProfile::Development, BuildProfile::Release] {
            let input=||CompileInput::new("alias-fields-雪🙂.ssrg","proof/struct",&source).with_profile(profile);
            let error=compile_module(input()).expect_err("alias fields require their resolved struct contracts");
            let diagnostic=error.diagnostics.iter().find(|d|d.message_key==key).unwrap_or_else(||panic!("{source}\n{error:?}"));
            assert_eq!(&source[diagnostic.primary.start..diagnostic.primary.end],expected);
            assert_eq!(analyze_module(input()).diagnostics,error);
        }
    }
}

#[test]
fn a_field_without_type_parameters_checks_its_value_while_the_struct_infers_the_rest() {
    let source = "// 雪🙂\nstruct Tagged<T> { value: T, note: Maybe<Int> }\nlet ok = Tagged { value: True, note: Nothing }\nlet bad = Tagged { value: True, note: Just \"雪🙂\" }\n";
    for profile in [BuildProfile::Development, BuildProfile::Release] {
        let input =
            || CompileInput::new("tagged-雪🙂.ssrg", "proof/struct", source).with_profile(profile);
        let error = compile_module(input()).unwrap_err();
        assert_eq!(error.diagnostics.len(), 1, "{error:?}");
        let diagnostic = &error.diagnostics[0];
        assert_eq!(
            &source[diagnostic.primary.start..diagnostic.primary.end],
            "\"雪🙂\"",
            "{error:?}"
        );
        assert_eq!(analyze_module(input()).diagnostics, error);
    }
}

#[test]
fn an_open_value_takes_the_field_type_that_the_other_fields_decide() {
    let source = "// 雪🙂\nstruct Pair<A> { first: A, second: Maybe<A> }\nlet ok = Pair { second: Nothing, first: 1 }\nlet empty = Pair { first: 1, second: [] }\n";
    for profile in [BuildProfile::Development, BuildProfile::Release] {
        let input =
            || CompileInput::new("pair-雪🙂.ssrg", "proof/struct", source).with_profile(profile);
        let error = compile_module(input()).unwrap_err();
        assert_eq!(error.diagnostics.len(), 1, "{error:?}");
        let diagnostic = &error.diagnostics[0];
        assert_eq!(
            &source[diagnostic.primary.start..diagnostic.primary.end],
            "[]",
            "{error:?}"
        );
        assert_eq!(analyze_module(input()).diagnostics, error);
    }
}

#[test]
fn open_values_fix_what_they_can_and_the_other_fields_the_rest() {
    let source = "struct Half<A, B> { x: Either<A, B>, y: B }\nstruct Two<A, B> { x: Either<A, B>, y: B, z: A }\nstruct Both<A> { a: A, b: Maybe<A> }\nlet half = Half { x: Left 1, y: \"雪🙂\" }\nlet later = Half { x: Left 1, y: Nothing }\nlet first = Half { y: Nothing, x: Left 1 }\nfn same<A, B> x: A -> y: B -> Two<A, B> = Two { x: Left x, y, z: x }\nfn swapped<B, A> x: A -> y: B -> Two<A, B> = Two { x: Left x, y, z: x }\nlet empty = Both { a: Nothing, b: Nothing }\nlet right = Both { a: Right 2, b: Nothing }\nstruct Same<A> { p: A, q: A }\nlet deeper = Same { p: Nothing, q: Just Nothing }\nlet shallower = Same { q: Just Nothing, p: Nothing }\nlet sides = Half { x: Right (Left 1), y: Right \"x\" }\nlet flipped = Half { y: Right \"x\", x: Right (Left 1) }\n";
    for profile in [BuildProfile::Development, BuildProfile::Release] {
        let input = || CompileInput::new("open.ssrg", "proof/struct", source).with_profile(profile);
        assert!(
            compile_module(input()).is_ok(),
            "{:?}",
            compile_module(input()).err()
        );
    }
}

#[test]
fn a_nested_struct_with_a_wrong_field_is_checked_once_per_level() {
    // Typing every level again would double the work per level.
    let mut value = "Nothing".to_owned();
    for _ in 0..10 {
        value = format!("Just (P {{ b: {value}, a: Nothing }})");
    }
    let source =
        format!("struct P<A> {{ a: A, b: Maybe<A> }}\nlet p = P {{ a: Nothing, b: {value} }}\n");
    let error =
        compile_module(CompileInput::new("nested.ssrg", "proof/struct", &source)).unwrap_err();
    assert!(
        error
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code == "SES-T0101"),
        "{error:?}"
    );
}

#[test]
fn an_open_value_of_another_type_is_reported_at_the_value() {
    let source = "struct Pair<A> { first: A, second: Maybe<A> }\nlet bad = Pair { first: 1, second: Just \"雪🙂\" }\n";
    let error = compile_module(CompileInput::new("pair.ssrg", "proof/struct", source)).unwrap_err();
    assert_eq!(error.diagnostics.len(), 1, "{error:?}");
    let diagnostic = &error.diagnostics[0];
    assert_eq!(diagnostic.code, "SES-T0101", "{error:?}");
    assert_eq!(
        &source[diagnostic.primary.start..diagnostic.primary.end],
        "Just \"雪🙂\"",
        "{error:?}"
    );
}
