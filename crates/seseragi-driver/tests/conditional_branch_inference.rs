use seseragi_driver::{compile_module, BuildProfile, CompileInput};

#[test]
fn conditional_callback_branches_infer_the_same_checked_maybe_payload_in_both_orders() {
    let original = include_str!(
        "../../../examples/spec/fixtures/rust-backend-regressions/conditional-maybe-callback.ssrg"
    );
    for profile in [BuildProfile::Development, BuildProfile::Release] {
        for source in [
            original.to_owned(),
            original.replace(
                "Just (value + 10) else Nothing",
                "Nothing else Just (value + 10)",
            ),
        ] {
            compile_module(
                CompileInput::new("branch-雪🙂.ssrg", "fixture/branch", &source)
                    .with_profile(profile),
            )
            .unwrap_or_else(|error| panic!("{error:#?}"));
        }
    }
}

#[test]
fn conditional_inference_preserves_lexical_generic_payload_and_nominal_owners() {
    let source="pub type Item = | Item Int\npub fn generic<A> value:A -> Maybe<A> = if True then Nothing else Just value\npub fn first value:Int -> Maybe<Item> = if value == 0 then Just (Item value) else Nothing\npub fn second value:Int -> Maybe<Item> = if value == 0 then Nothing else Just (Item value)\n";
    compile_module(CompileInput::new(
        "branch-owner.ssrg",
        "fixture/branch-owner",
        source,
    ))
    .unwrap();
    for branches in ["Just (One 1) else Just (Two 1)", "Just 1 else Just True"] {
        let source=format!("type One = | One Int\ntype Two = | Two Int\npub fn probe value:Int -> Unit = {{let invalid = if value == 0 then {branches};()}}\n");
        let diagnostics = compile_module(CompileInput::new(
            "branch-wrong.ssrg",
            "fixture/branch-wrong",
            &source,
        ))
        .unwrap_err();
        assert!(
            diagnostics
                .diagnostics
                .iter()
                .any(|d| d.message_key == "if.branch-type-mismatch"),
            "{diagnostics:?}"
        );
    }
}

/// The message keys of `let z = <expression>` in a module of its own.
fn messages(expression: &str) -> Vec<String> {
    let source = format!("let z = {expression}\n\npub let shown: Int = 1\n");
    match compile_module(CompileInput::new(
        "open.ssrg",
        "fixture/open-branch",
        &source,
    )) {
        Ok(_) => Vec::new(),
        Err(error) => error
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message_key.clone())
            .collect(),
    }
}

#[test]
fn an_open_branch_takes_its_type_from_any_other_branch() {
    for (open, closed) in [
        ("Nothing", "Just (sum [1])"),
        ("[]", "[sum [1]]"),
        ("Left 1", "Right (sum [1])"),
        ("(Nothing, 1)", "(Just (sum [1]), 1)"),
        ("{ q: Nothing }", "{ q: Just (sum [1]) }"),
        ("Just Nothing", "Just (Just (sum [1]))"),
        ("succeed Nothing", "succeed (Just (sum [1]))"),
        ("succeed []", "succeed [sum [1]]"),
    ] {
        for (first, second) in [(open, closed), (closed, open)] {
            for expression in [
                format!("if 1 == 1 then {first} else {second}"),
                format!("match 1 {{ 1 -> {first}; _ -> {second} }}"),
                format!("match 1 {{ 1 -> {first}; 2 -> {second}; _ -> {first} }}"),
                format!("[{first}, {second}]"),
                format!("`[{first}, {second}, {first}]"),
            ] {
                assert_eq!(messages(&expression), Vec::<String>::new(), "{expression}");
            }
        }
    }
}

/// Every order of three branches.
const ORDERS: [[usize; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

#[test]
fn three_branches_fix_each_other_in_every_order() {
    for (branches, accepted) in [
        (["fail \"f\"", "succeed [n]", "succeed []"], true),
        (
            ["fail \"f\"", "succeed (none ())", "succeed (Just n)"],
            true,
        ),
        (
            ["fail \"f\"", "succeed (Left n)", "succeed (Right \"a\")"],
            true,
        ),
        (["fail \"f\"", "succeed [n]", "succeed [\"a\"]"], false),
        (["succeed []", "succeed [n]", "succeed [\"a\"]"], false),
    ] {
        for order in ORDERS {
            let [first, second, third] = order.map(|index| branches[index]);
            for body in [
                format!("match n {{ 0 -> {first}; 1 -> {second}; _ -> {third} }}"),
                format!("if n == 0 then {first} else if n == 1 then {second} else {third}"),
            ] {
                let source = format!(
                    "fn none<T> u: Unit -> Maybe<T> = Nothing\n\neffect fn act n: Int = {body}\n"
                );
                let result = compile_module(CompileInput::new(
                    "orders.ssrg",
                    "fixture/branch-orders",
                    &source,
                ));
                assert_eq!(result.is_ok(), accepted, "{source}");
            }
        }
    }
    for (branches, accepted) in [
        (["([1], Nothing)", "([], Nothing)", "([], Just 1)"], true),
        (
            [
                "{ a: [], b: Nothing }",
                "{ a: [1], b: Nothing }",
                "{ a: [], b: Just 1 }",
            ],
            true,
        ),
        (["Just []", "Nothing", "Just [1]"], true),
        (
            ["([1], Nothing)", "([], Nothing)", "([\"a\"], Just 1)"],
            false,
        ),
    ] {
        for order in ORDERS {
            let [first, second, third] = order.map(|index| branches[index]);
            for expression in [
                format!("match 1 {{ 0 -> {first}; 1 -> {second}; _ -> {third} }}"),
                format!("[{first}, {second}, {third}]"),
            ] {
                assert_eq!(messages(&expression).is_empty(), accepted, "{expression}");
            }
        }
    }
}

#[test]
fn a_parameter_that_no_branch_fixes_does_not_stop_the_others() {
    let chain = |[first, second, third]: [&str; 3]| {
        format!("if n == 0 then {first} else if n == 1 then {second} else {third}")
    };
    let mut values = vec![
        "if n == 0 then [] else [Nothing]".to_owned(),
        "if n == 0 then [Nothing] else []".to_owned(),
        "if n == 0 then none () else Nothing".to_owned(),
        "if n == 0 then Nothing else none ()".to_owned(),
    ];
    for branches in [
        ["Go n", "Idle", "Go 5"],
        ["([], Just n)", "([\"a\"], none ())", "([], Nothing)"],
    ] {
        for order in ORDERS {
            values.push(chain(order.map(|index| branches[index])));
        }
    }
    for value in values {
        for head in ["fn f n: Int", "fn f<A> x: A -> n: Int"] {
            let source = format!(
                "type Step<A, B> = | Go A | Stop B | Idle\nfn none<T> u: Unit -> Maybe<T> = Nothing\n{head} -> Int = {{\n  let z = {value}\n  n\n}}\n"
            );
            compile_module(CompileInput::new("open.ssrg", "fixture/left-open", &source))
                .unwrap_or_else(|error| panic!("{source}{error:#?}"));
        }
    }
}

// Trying one type for each arm, instead of each different type, takes minutes.
#[test]
fn a_match_with_many_open_arms_is_checked() {
    for arms in [&["[]", "[n]"][..], &["Nothing", "Just n", "none ()"]] {
        let arms = (0..240)
            .map(|index| format!("{index} -> {}; ", arms[index % arms.len()]))
            .collect::<String>();
        let source = format!(
            "fn none<T> u: Unit -> Maybe<T> = Nothing\nfn f n: Int -> Int = {{\n  let z = match n {{ {arms}_ -> {} }}\n  1\n}}\n",
            if arms.contains("Just") { "Just n" } else { "[n]" }
        );
        compile_module(CompileInput::new("open.ssrg", "fixture/many-arms", &source))
            .unwrap_or_else(|error| panic!("{error:#?}"));
    }
}

#[test]
fn branches_of_different_types_stay_errors_next_to_an_open_one() {
    for (expression, expected) in [
        (
            "match 1 { 1 -> Nothing; 2 -> Just 1; _ -> Just \"a\" }",
            "match.branch-type-mismatch",
        ),
        (
            "match 1 { 1 -> Nothing; _ -> Left 1 }",
            "match.branch-type-mismatch",
        ),
        (
            "match 1 { 1 -> Left 1; 2 -> Right \"a\"; _ -> Right 1 }",
            "match.branch-type-mismatch",
        ),
        ("if 1 == 1 then Nothing else 1", "if.branch-type-mismatch"),
    ] {
        assert_eq!(messages(expression), [expected], "{expression}");
    }
}

#[test]
fn a_type_in_scope_is_not_taken_for_the_parameter_of_a_constructor() {
    for (branches, accepted) in [
        (["Nothing", "Just n"], true),
        (["Nothing", "Just x"], true),
        (["Left x", "Right n"], true),
        (["Left n", "Right x"], true),
        (["succeed Nothing", "succeed (Just n)"], true),
        (["Just x", "Just n"], false),
        (["Left x", "Left n"], false),
        (["succeed (Just x)", "succeed (Just n)"], false),
    ] {
        for [first, second] in [branches, [branches[1], branches[0]]] {
            let value = format!("match n {{ 0 -> {first}; _ -> {second} }}");
            for source in [
                format!("fn f<A> x: A -> n: Int -> Int = {{\n  let z = {value}\n  n\n}}\n"),
                format!("fn f<B> x: B -> n: Int -> Int = {{\n  let z = {value}\n  n\n}}\n"),
                format!(
                    "type A = | K\nfn f x: A -> n: Int -> Int = {{\n  let z = {value}\n  n\n}}\n"
                ),
            ] {
                let result = compile_module(CompileInput::new(
                    "scope.ssrg",
                    "fixture/branch-scope",
                    &source,
                ));
                assert_eq!(result.is_ok(), accepted, "{source}");
            }
        }
    }
}

#[test]
fn an_effect_body_reports_only_the_last_check_of_a_branch() {
    for (body, expected) in [
        ("if n == 0 then succeed [] else succeed [n]", 0),
        ("match n { 0 -> succeed []; _ -> succeed [n] }", 0),
        (
            "match n { 0 -> do { println missing; succeed Nothing }; _ -> succeed (Just n) }",
            1,
        ),
        ("if n == 0 then succeed [] else succeed []", 2),
    ] {
        let source = format!("effect fn act n: Int = {body}\n\npub let shown: Int = 1\n");
        let found = match compile_module(CompileInput::new(
            "effect.ssrg",
            "fixture/effect-branch",
            &source,
        )) {
            Ok(_) => 0,
            Err(error) => error.diagnostics.len(),
        };
        assert_eq!(found, expected, "{body}");
    }
}

/// The siblings of `((missing, 1), 1)` fix another type at every level. When
/// each of them checks the branch inside again, the work doubles at every
/// level, and this test takes minutes. The parser accepts one more level.
#[test]
fn nested_tuple_branches_are_checked_once_at_each_type() {
    for level in ["(@, 1) else (1, 1)", "(1, @) else (1, 1)"] {
        let keys = |depth| {
            let value = (0..depth).fold("missing".to_owned(), |inner, _| {
                format!("if True then {}", level.replace('@', &inner))
            });
            let source = format!("let x = {value}\n");
            let error = compile_module(CompileInput::new(
                "nested.ssrg",
                "fixture/nested-branches",
                &source,
            ))
            .expect_err("a program with an undefined name");
            error
                .diagnostics
                .into_iter()
                .map(|diagnostic| diagnostic.message_key)
                .collect::<Vec<_>>()
        };
        let shallow = keys(3);
        assert!(shallow.iter().all(|key| !key.starts_with("parser.")));
        assert_eq!(keys(14), shallow, "{level}");
    }
}
