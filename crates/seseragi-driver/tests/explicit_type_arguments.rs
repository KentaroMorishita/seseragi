//! Written type arguments follow the order and the number of the declaration
//! (spec 2.8), also for the Prelude functions and for methods.
use seseragi_driver::{compile_module, CompileInput};

fn compile(source: &str) -> Vec<(String, String)> {
    let source = format!("import * as effects from \"std/effect\"\nimport * as console from \"std/console\"\n{source}\npub effect fn main = println \"x\"\n");
    let Err(error) = compile_module(CompileInput::new("main.ssrg", "main.ssrg", &source)) else {
        return Vec::new();
    };
    error
        .diagnostics
        .into_iter()
        .map(|diagnostic| {
            let at = &source[diagnostic.primary.start..diagnostic.primary.end];
            (diagnostic.message_key, at.to_owned())
        })
        .collect()
}

/// The expression as a value, in a function and in an Effect body.
fn in_both(expression: &str) -> [String; 2] {
    [
        format!("pub fn a u: Unit -> Int = {{\n  let f = {expression}\n  1\n}}"),
        format!("pub effect fn a u: Unit -> Int = do {{\n  let f = {expression}\n  succeed 1\n}}"),
    ]
}

#[test]
fn a_wrong_number_is_refused_for_every_prelude_effect_function() {
    for (name, arguments) in [
        ("println<Int>", "\"x\""),
        ("print<Int>", "\"x\""),
        ("readLine<Int>", "()"),
        ("printValue<Int, Int>", "1"),
        ("succeed<Int>", "1"),
        ("fail<Int>", "1"),
        ("fromEither<Int, Int>", "(Right 1)"),
        ("mapError<Int>", "show (fail 1)"),
        ("effects.fromEither<Int, Int>", "(Right 1)"),
        ("effects.fromMaybe<Int, Int>", "1 (Just 1)"),
        ("effects.mapError<Int>", "show (fail 1)"),
    ] {
        for expression in [name.to_owned(), format!("{name} {arguments}")] {
            for source in in_both(&expression) {
                let callee = name.split_once('<').unwrap().0;
                let found = compile(&source);
                assert_eq!(found.len(), 1, "{source}\n{found:?}");
                assert_eq!(found[0].0, "call.type-argument-arity-mismatch", "{source}");
                assert!(found[0].1.starts_with(callee), "{source}\n{found:?}");
            }
        }
    }
}

#[test]
fn a_type_that_the_arguments_do_not_have_is_refused() {
    for expression in [
        "printValue<String> 1",
        "succeed<{}, Never, String> 1",
        "fail<{}, String, Int> 1",
        "fromEither<{}, String, Int> (Left 1)",
        "mapError<{}, String, Int, Int> show (fail 1)",
    ] {
        for source in in_both(expression) {
            let found = compile(&source);
            assert_eq!(found.len(), 1, "{source}\n{found:?}");
            assert_eq!(found[0].0, "call.argument-type-mismatch", "{source}");
        }
    }
}

#[test]
fn a_method_used_as_a_value_takes_type_arguments() {
    let job = "pub struct Job<A> { value: A }\nimpl<A> Job<A> { pub fn pair<B> self: Job<A> -> other: B -> (A, B) = (self.value, other) }\n";
    for value in ["j.pair", "Job.pair"] {
        let source = |arguments: &str| {
            format!("{job}pub fn a j: Job<Int> -> Int = {{\n  let f = {value}{arguments}\n  1\n}}")
        };
        assert_eq!(compile(&source("<Int, String>")), [], "{value}");
        let found = compile(&source("<String>"));
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, "call.type-argument-arity-mismatch");
    }
}

#[test]
fn prelude_effect_functions_are_ordinary_values() {
    for source in [
        "pub fn a e: Effect<{}, Int, Int> -> Effect<{}, String, Int> = mapError show e",
        "pub fn a e: Effect<{}, Int, Int> -> Effect<{}, String, Int> = mapError<{}, Int, String, Int> show e",
        "pub fn a e: Either<String, Int> -> Effect<{}, String, Int> = fromEither e",
        "pub fn a n: Int -> Effect<{ console: Console }, ConsoleError, Unit> = printValue n",
        "pub effect fn a u: Unit -> Int fails String = do {\n  x <- mapError<{}, Int, String, Int> show (fail 1)\n  succeed x\n}",
        "pub effect fn a u: Unit -> Int fails String = do {\n  x <- fail 1 |> mapError<{}, Int, String, Int> show\n  succeed x\n}",
        "pub fn keep e: Effect<{}, Int, Int> -> Effect<{}, String, Int> = mapError show e\npub effect fn a u: Unit -> Int fails String = do {\n  x <- keep (fail 1)\n  succeed x\n}",
    ] {
        assert_eq!(compile(source), [], "{source}");
    }
}
