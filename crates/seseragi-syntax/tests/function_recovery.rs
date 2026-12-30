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
            let error = &tree.root.children[0].children[1].children[0];
            assert_eq!(error.kind, "error-signature");
            assert_eq!(
                (error.start_token, error.end_token),
                (missing.at_token, missing.at_token)
            );
        }
    }
}
