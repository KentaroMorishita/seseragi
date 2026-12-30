use seseragi_syntax::{lex, parse_cst, parse_diagnostics};

#[test]
fn incomplete_function_headers_keep_the_insertion_point_inside_the_declaration() {
    for (header, offset, expected, key) in [
        (
            "pub fn id<A x: A -> A = x",
            11,
            ">",
            "parser.invalid-type-parameters",
        ),
        ("pub fn id<A", 11, ">", "parser.invalid-type-parameters"),
        (
            "pub fn id x:",
            12,
            "parameter type",
            "parser.function-annotations-required",
        ),
        (
            "pub fn id x: Int ->",
            19,
            "result type",
            "parser.function-annotations-required",
        ),
        (
            "pub fn id x: Int -> = x",
            19,
            "result type",
            "parser.function-annotations-required",
        ),
        ("pub fn id<F<_>, A> x: F<A> -> F<A> = x", 0, "", ""),
        ("pub fn id<A> x: A -> A = x", 0, "", ""),
        ("pub fn id x: Int -> Int = x", 0, "", ""),
        (
            "fn f x: -> Int = 1",
            7,
            "parameter type",
            "parser.function-annotations-required",
        ),
        (
            "fn f x: -> y: Int -> Int = 1",
            7,
            "parameter type",
            "parser.function-annotations-required",
        ),
    ] {
        for tail in ["", "\npub let next: Int = missing"] {
            let source = format!("{header}{tail}");
            let tokens = lex("test", &source).tokens;
            let tree = parse_cst("test", &source);
            assert_eq!(tree.root.end_token, tokens.len() - 1);
            assert_eq!(tree.root.children.len(), 1 + usize::from(!tail.is_empty()));
            if !tail.is_empty() {
                let next = &tree.root.children[1];
                assert_eq!(next.kind, "top-decl");
                assert_eq!(tokens[next.start_token].start, header.len() + 1);
            }
            let diagnostics = parse_diagnostics("test", &source).diagnostics;
            assert_eq!(
                diagnostics.len(),
                usize::from(!expected.is_empty()),
                "{source}: {diagnostics:?}"
            );
            if expected.is_empty() {
                assert!(tree.missing.is_empty() && tree.errors.is_empty());
                continue;
            }
            assert_eq!(diagnostics[0].message_key, key, "{source}");
            assert!(diagnostics[0].primary.end <= header.len());
            assert_eq!(tree.missing.len(), 1, "{source}");
            let missing = &tree.missing[0];
            assert_eq!(missing.expected, expected);
            assert_eq!(missing.at_byte, offset);
            assert_eq!(tokens[missing.at_token].start, offset);
            let fn_decl = tree.root.children[0]
                .children
                .iter()
                .find(|child| child.kind == "fn-decl")
                .expect("fn-decl child");
            let error = &fn_decl.children[0];
            assert_eq!(error.kind, "error-signature");
            assert_eq!(
                (error.start_token, error.end_token),
                (missing.at_token, missing.at_token)
            );
        }
    }
}

#[test]
fn incomplete_effect_function_headers_record_missing_tokens() {
    for (header, offset, expected) in [
        ("effect fn id<A x: A -> A = x", 14, ">"),
        ("effect fn f x: -> Int = 1", 14, "parameter type"),
        ("effect fn f x: Int -> = 1", 21, "result type"),
        ("effect fn f x: Int -> Int = 1", 0, ""),
    ] {
        let tokens = lex("test", header).tokens;
        let tree = parse_cst("test", header);
        assert_eq!(tree.root.end_token, tokens.len() - 1);
        assert_eq!(tree.root.children.len(), 1);
        if expected.is_empty() {
            assert!(
                tree.missing.is_empty() && tree.errors.is_empty(),
                "{header}"
            );
            continue;
        }
        assert_eq!(tree.missing.len(), 1, "{header}: {:?}", tree.missing);
        let missing = &tree.missing[0];
        assert_eq!(missing.expected, expected, "{header}");
        assert_eq!(missing.at_byte, offset, "{header}");
        assert_eq!(tokens[missing.at_token].start, offset, "{header}");
        let effect_decl = &tree.root.children[0].children[0];
        assert_eq!(effect_decl.kind, "effect-fn-decl", "{header}");
        let error = effect_decl
            .children
            .iter()
            .find(|child| child.kind == "error-signature")
            .unwrap_or_else(|| panic!("missing error-signature in {header}: {effect_decl:?}"));
        assert_eq!(
            (error.start_token, error.end_token),
            (missing.at_token, missing.at_token)
        );
    }
}

#[test]
fn method_type_gaps_preserve_the_next_declaration() {
    for (head, method, marker) in [
        ("trait T<A>", "fn f x: -> A", ":"),
        ("trait T<A>", "fn f x: A ->", "->"),
        ("instance T<Int>", "fn f x: -> Int = x", ":"),
        ("instance T<Int>", "fn f x: Int -> = x", "->"),
        ("trait T<A>", "fn f x: A -> A", ""),
        ("instance T<Int>", "fn f x: Int -> Int = x", ""),
    ] {
        let source = format!("{head} {{\n  {method}\n}}\nfn g x: Int -> Int = x");
        let tree = parse_cst("test", &source);
        let tokens = lex("test", &source).tokens;
        let diagnostics = parse_diagnostics("test", &source).diagnostics;
        assert_eq!(tree.root.children.len(), 2);
        let next = &tree.root.children[1];
        assert_eq!(next.kind, "top-decl");
        assert_eq!(tokens[next.start_token].start, source.find("fn g").unwrap());
        let children = &tree.root.children[0].children;
        assert!(tree.errors.is_empty());
        if marker.is_empty() {
            assert!(tree.missing.is_empty() && diagnostics.is_empty());
            let decl = children
                .iter()
                .find(|n| n.kind == "complete-declaration")
                .unwrap();
            assert_eq!(decl.children[0].kind, "complete-member");
            continue;
        }
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(
            diagnostics[0].message_key,
            "parser.function-annotations-required"
        );
        assert_eq!(tree.missing.len(), 1, "{source}");
        let gap = &tree.missing[0];
        assert_eq!(
            gap.expected,
            if marker == ":" {
                "parameter type"
            } else {
                "result type"
            }
        );
        assert_eq!(gap.at_byte, source.find(marker).unwrap() + marker.len());
        assert_eq!(tokens[gap.at_token].start, gap.at_byte);
        assert!(children.iter().any(|n| n.kind == "error-signature"
            && n.start_token == gap.at_token
            && n.end_token == gap.at_token));
    }
}

#[test]
fn method_gaps_stop_at_sibling_boundaries() {
    let source = "trait T<A> {
  fn first x: A ->;
  fn valid x: A -> A;
  fn last x: -> A
}";
    let tree = parse_cst("test", source);
    let gaps: Vec<_> = tree.missing.iter().map(|gap| gap.at_byte).collect();
    assert_eq!(
        gaps,
        [source.find(';').unwrap(), source.rfind(':').unwrap() + 1]
    );
    let decl = tree.root.children[0]
        .children
        .iter()
        .find(|n| n.kind == "complete-declaration")
        .unwrap();
    assert_eq!(decl.children.len(), 1);
    let tokens = lex("test", source).tokens;
    assert_eq!(
        tokens[decl.children[0].start_token].start,
        source.find("fn valid").unwrap()
    );
}

#[test]
fn record_field_type_gaps_stay_in_the_annotation() {
    for header in [
        "fn f x: { a:| } -> Int = 1",
        "fn f x: Int -> { a:| } = x",
        "fn f x: { a:| , b: Int } -> Int = 1",
        "fn f x: { a: { b:| } } -> Int = 1",
        "let x: { a:| } = y",
    ] {
        let offset = header.find('|').unwrap();
        for fill in ["", " Int"] {
            let line = header.replace('|', fill);
            let source = format!("{line}\nfn g x: Int -> Int = x");
            let tokens = lex("test", &source).tokens;
            let tree = parse_cst("test", &source);
            assert_eq!(tree.root.children.len(), 2);
            assert_eq!(
                tokens[tree.root.children[1].start_token].start,
                line.len() + 1
            );
            let diagnostics = parse_diagnostics("test", &source).diagnostics;
            assert_eq!(diagnostics.len(), usize::from(fill.is_empty()), "{source}");
            assert!(tree.errors.is_empty());
            assert_eq!(tree.missing.len(), usize::from(fill.is_empty()), "{source}");
            if fill.is_empty() {
                let gap = &tree.missing[0];
                assert_eq!(gap.expected, "field type");
                assert_eq!(gap.at_byte, offset);
                assert_eq!(tokens[gap.at_token].start, offset);
                assert!(diagnostics[0].primary.end <= line.len());
            }
        }
    }
    for source in ["let x: Int = { a: }", "fn f x: Int -> Int = { a: }"] {
        assert!(parse_cst("test", source)
            .missing
            .iter()
            .all(|m| m.expected != "field type"));
    }
}
