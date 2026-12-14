use seseragi_driver::{analyze_module, compile_module, BuildProfile, CompileInput};

#[test]
fn primitive_named_type_parameters_do_not_break_reduce_or_comprehensions_in_other_functions() {
    let cases = [
        (
            "Int",
            "reduce 0 (\\a -> \\b -> a + b) [1, 2, 3]",
            "[-x + 1 | x <- [1, 2]]",
            "`[x + 1 | x <- `[1, 2]]",
        ),
        (
            "Float",
            "reduce 0.0 (\\a -> \\b -> a + b) [1.5, 2.5]",
            "[-x + 1.0 | x <- [1.5]]",
            "`[x + 1.0 | x <- `[1.5]]",
        ),
        (
            "Bool",
            "reduce True (\\a -> \\b -> a && b) [True, False]",
            "[!x | x <- [True, False], x]",
            "`[!x | x <- `[True]]",
        ),
        (
            "String",
            "reduce \"\" (\\a -> \\b -> a + b) [\"a\", \"b\"]",
            "[x + \"!\" | x <- [\"hi\"]]",
            "`[x + \"!\" | x <- `[\"hi\"]]",
        ),
        (
            "Char",
            "reduce 0 (\\a -> \\b -> if b == 'a' then a + 1 else a) ['a', 'b', 'a']",
            "[x | x <- ['a', 'b'], x == 'a']",
            "`[x | x <- `['a']]",
        ),
        (
            "Unit",
            "reduce 0 (\\a -> \\b -> if b == () then a + 1 else a) [(), ()]",
            "[x | x <- [()]]",
            "`[x | x <- `[()]]",
        ),
    ];

    for profile in [BuildProfile::Development, BuildProfile::Release] {
        for (name, reduce_expr, array_comp, list_comp) in cases {
            let source = format!(
                "fn over<{name}> x: {name} -> {name} = x\n\
                 pub effect fn main = do {{\n\
                   println (show ({reduce_expr}))\n\
                   println (show ({array_comp}))\n\
                   println (show ({list_comp}))\n\
                 }}\n"
            );
            let input = || {
                CompileInput::new("type-param-shadow.ssrg", "fixture/shadow", &source)
                    .with_profile(profile)
            };
            compile_module(input()).unwrap_or_else(|error| panic!("{name}:\n{source}\n{error:#?}"));
            let diagnostics = analyze_module(input()).diagnostics.diagnostics;
            assert!(
                diagnostics.is_empty(),
                "{name}: unexpected diagnostics: {diagnostics:#?}"
            );
        }
    }
}

#[test]
fn primitive_named_type_parameters_remain_type_parameters_within_their_own_scope() {
    for source in [
        "fn over<Int> x: Int -> Int = x + 1\n",
        "fn over<Int> x: Int -> Int = -x\n",
        "fn over<Bool> x: Bool -> Bool = !x\n",
        "fn over<String> x: String -> String = x + \"a\"\n",
    ] {
        let input = CompileInput::new("scoped-param.ssrg", "fixture/shadow", source);
        assert!(
            compile_module(input).is_err(),
            "type parameter unexpectedly accepted primitive operation:\n{source}"
        );
    }
}
