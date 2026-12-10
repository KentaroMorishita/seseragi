use seseragi_driver::{compile_module, CompileInput};

fn compile(source: &str) -> Result<(), Vec<(String, String)>> {
    compile_module(CompileInput::new("main.ssrg", "main.ssrg", source))
        .map(|_| ())
        .map_err(|artifact| {
            artifact
                .diagnostics
                .into_iter()
                .map(|diagnostic| (diagnostic.code, diagnostic.message_key))
                .collect()
        })
}

const MAIN: &str = "pub effect fn main -> Unit with Console fails ConsoleError = println \"x\"\n";

#[test]
fn every_reference_to_todo_stops_the_build() {
    let source = format!(
        "fn f -> Int = todo \"later\"\n\
         fn g x: Int -> String = if x > 0 then \"p\" else todo \"negative\"\n{MAIN}"
    );
    let todo = ("SES-T0001".to_owned(), "todo.placeholder".to_owned());
    assert_eq!(compile(&source), Err(vec![todo.clone(), todo]));
}

#[test]
fn a_local_todo_shadows_the_standard_one() {
    let source = "fn todo note: String -> Int = 1\n\
                  pub effect fn main -> Unit with Console fails ConsoleError = println $ show (todo \"x\")\n";
    assert_eq!(compile(source), Ok(()));
}

#[test]
fn random_entropy_and_signal_types_need_no_import() {
    let source = "import * as random from \"std/random\"\n\
                  import * as signals from \"std/signal\"\n\
                  fn roll -> Effect<{ random: Random }, Never, Int> = random.nextInt ()\n\
                  fn source e: Entropy -> Entropy = e\n\
                  fn twice s: Signal<Int> -> Signal<Int> = signals.map (\\n -> n * 2) s\n\
                  fn current s: MutableSignal<Int> -> MutableSignal<Int> = s\n\
                  pub effect fn main -> Unit with Console, Random fails ConsoleError = do {\n\
                  \x20 n <- roll ()\n\
                  \x20 println $ show n\n\
                  }\n";
    assert_eq!(compile(source), Ok(()));
}

#[test]
fn function_combinators_type_check_without_an_import() {
    let source = format!(
        "fn a -> Int = identity 3\n\
         fn b -> Int = const 1 \"x\"\n\
         fn c -> Int = compose (\\x -> x * 2) (\\x -> x + 1) 5\n\
         fn d -> String = flip (\\n: Int -> \\s: String -> s) \"s\" 1\n\
         fn e -> Int -> Int = const 0\n{MAIN}"
    );
    assert_eq!(compile(&source), Ok(()));
    let wrong = format!("fn f -> String = identity 1\n{MAIN}");
    assert!(
        matches!(compile(&wrong), Err(errors) if errors.iter().all(|(code, _)| code == "SES-T0101"))
    );
}

#[test]
fn function_combinators_lower_to_core_without_a_runtime_call() {
    let source = format!(
        "fn a -> Int = compose (\\x -> x * 2) identity 5\n\
         fn b -> Int -> Int = flip const 1\n{MAIN}"
    );
    let core =
        seseragi_driver::compile_core_module(CompileInput::new("main.ssrg", "main.ssrg", &source))
            .unwrap_or_else(|error| panic!("{error:?}"))
            .core_ir;
    let json = serde_json::to_string(&core).unwrap();
    for name in ["identity", "const", "compose", "flip"] {
        assert!(
            !json.contains(&format!("std/prelude::{name}")),
            "{name} must not reach a backend"
        );
    }
}

#[test]
fn an_overapplied_combinator_applies_each_stage_before_the_next_argument() {
    let source = format!(
        "fn add x: Int -> y: Int -> Int = x + y\n\
         fn a -> Int = identity add 2 3\n{MAIN}"
    );
    let core =
        seseragi_driver::compile_core_module(CompileInput::new("main.ssrg", "main.ssrg", &source))
            .unwrap_or_else(|error| panic!("{error:?}"))
            .core_ir;
    let json = serde_json::to_string(&core).unwrap();
    // Each name first appears where it is bound, so the first occurrences
    // give the evaluation order: `identity add`, then `2`, then `(…) 2`,
    // then `3`.
    let first = |suffix: &str| {
        json.find(&format!("{suffix}\""))
            .unwrap_or_else(|| panic!("missing {suffix}"))
    };
    let order = ["$arg0", "$stage0", "$extra0", "$stage1", "$extra1"].map(first);
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{order:?}");
}

#[test]
fn stdin_error_constructors_need_no_import_and_match_exhaustively() {
    let describe = "fn describe e: StdinError -> Int = match e {\n\
                    \x20 StdinUnavailable -> 1\n\
                    \x20 StdinReadFailure -> 2\n\
                    \x20 ConcurrentStdinRead -> 3\n\
                    \x20 InvalidStdinUtf8 ({ offset }) -> offset\n\
                    \x20 StdinLineTooLong limit -> limit.limitBytes\n";
    let complete = format!(
        "{describe}\x20 StdinPositionOverflow -> 6\n}}\n\
         fn sample -> StdinError = InvalidStdinUtf8 ({{ offset: 3 }})\n{MAIN}"
    );
    assert_eq!(compile(&complete), Ok(()));
    let missing = format!("{describe}}}\n{MAIN}");
    assert_eq!(
        compile(&missing),
        Err(vec![(
            "SES-T0301".to_owned(),
            "match.non-exhaustive".to_owned()
        )])
    );
}

#[test]
fn a_stdin_error_from_std_stdin_matches_against_the_prelude_type() {
    let source = format!(
        "import * as stdin from \"std/stdin\"\n\
         import {{ StdinReadFailure }} from \"std/stdin\"\n\
         fn code e: StdinError -> Int = match e {{\n\
         \x20 stdin.StdinUnavailable -> 1\n\
         \x20 StdinReadFailure -> 2\n\
         \x20 _ -> 0\n\
         }}\n\
         fn sample -> Int = code ConcurrentStdinRead\n{MAIN}"
    );
    assert_eq!(compile(&source), Ok(()));
}

#[test]
fn a_local_constructor_shadows_a_prelude_stdin_error_constructor() {
    let source = format!(
        "type Mine =\n  | StdinUnavailable\n  | Other\n\
         fn mine -> Mine = StdinUnavailable\n{MAIN}"
    );
    assert_eq!(compile(&source), Ok(()));
}
