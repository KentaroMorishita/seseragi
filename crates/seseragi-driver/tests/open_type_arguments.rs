//! Spec 2.12: the value arguments and the expected type of a call decide its
//! type arguments. The value of a `<-` has no expected type, so the Effect
//! that surrounds the block, such as the contract of an `effect fn`, does not
//! decide them.
use seseragi_driver::{analyze_module, CompileInput};

const IMPORTS: &str = "import * as effects from \"std/effect\"\n\
                       import * as queue from \"std/queue\"\n\
                       import { QueueClosed } from \"std/queue\"\n";
const OPEN: &str = "do {\n  q <- queue.unbounded ()\n  queue.close q\n  queue.take q\n}";
const EXPLICIT: &str = "do {\n  q <- queue.unbounded<Int> ()\n  queue.close q\n  queue.take q\n}";

/// Each error with the source it points at.
fn errors(declaration: &str) -> Vec<(String, String)> {
    let source = format!("{IMPORTS}{declaration}\n");
    analyze_module(CompileInput::new(
        "open.ssrg",
        "fixture/open-type-arguments",
        &source,
    ))
    .diagnostics
    .diagnostics
    .iter()
    .map(|diagnostic| {
        (
            diagnostic.message_key.clone(),
            source[diagnostic.primary.start..diagnostic.primary.end].to_owned(),
        )
    })
    .collect()
}

/// `block` in every place that expects an Effect which succeeds with `Int`.
fn places(block: &str) -> Vec<String> {
    let contract = "effect fn next -> Int fails QueueClosed";
    vec![
        format!("{contract} = {block}"),
        format!("fn next u: Unit -> Effect<{{}}, QueueClosed, Int> = {block}"),
        format!("fn outer u: Unit -> Int = {{\n  {contract} = {block}\n  1\n}}"),
        format!("{contract} = if True then {block} else succeed 1"),
        format!("{contract} = match Just 1 {{\n  Just n -> {block}\n  Nothing -> succeed 2\n}}"),
        format!("{contract} = succeed 1 |> flatMap (\\n -> {block})"),
        format!("{contract} = do {{\n  succeed 1\n  {block}\n}}"),
        format!("{contract} = do {{\n  let e: Effect<{{}}, QueueClosed, Int> = {block}\n  e\n}}"),
    ]
}

#[test]
fn the_expected_effect_of_a_block_does_not_fix_a_call_that_a_bind_takes() {
    for declaration in places(OPEN) {
        assert_eq!(
            errors(&declaration),
            [(
                "call.type-arguments-unresolved".to_owned(),
                "queue.unbounded ()".to_owned()
            )],
            "{declaration}"
        );
    }
}

#[test]
fn an_explicit_type_argument_fixes_the_call() {
    for declaration in places(EXPLICIT) {
        assert_eq!(errors(&declaration), [], "{declaration}");
    }
}

/// `Ordering` is the type of these results even though the module never names
/// it. A type of the same name that the module declares stays its own.
#[test]
fn the_result_of_compare_has_a_type_without_naming_it() {
    for declaration in [
        "fn text left: Int -> right: Int -> String = show (compare left right)",
        "fn text left: Int -> right: Int -> String = debug (Just (compare left right))",
        "fn text left: Int -> right: Int -> String = `${compare left right}`",
        "fn same left: Int -> right: Int -> Bool = compare left right == compare right left",
        "type Ordering deriving Show =\n  | Up\n  | Down\nfn text -> String = show Up",
    ] {
        assert_eq!(errors(declaration), [], "{declaration}");
    }
    assert_eq!(
        errors("type Ordering =\n  | Up\n  | Down\nfn text -> String = show Up"),
        [("instance.missing".to_owned(), "show".to_owned())]
    );
}
