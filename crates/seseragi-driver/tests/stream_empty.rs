//! `std/stream`'s `empty` takes `()`, as the other `empty` functions of the
//! standard library do (spec 10.12).
use seseragi_driver::{compile_core_module, compile_module, CompileInput};

fn source(empty: &str) -> String {
    format!(
        "import * as streams from \"std/stream\"\n\n\
         pub effect fn main -> Unit with Console fails ConsoleError = do {{\n\
         \x20 let none: streams.Stream<{{}}, Never, Int> = {empty}\n\
         \x20 let some: streams.Stream<{{ console: Console }}, String, Int> = {empty}\n\
         \x20 values <- streams.runCollect none\n\
         \x20 println $ show values\n\
         }}\n"
    )
}

#[test]
fn empty_takes_unit_and_fits_the_surrounding_stream_type() {
    let source = source("streams.empty ()");
    let input = CompileInput::new("main.ssrg", "fixture/stream-empty", &source);
    compile_core_module(input.clone()).unwrap();
    compile_module(input).unwrap();
}

#[test]
fn empty_without_unit_is_a_type_error() {
    let source = source("streams.empty");
    let input = CompileInput::new("main.ssrg", "fixture/stream-empty", &source);
    let errors = compile_module(input).unwrap_err();
    assert!(
        errors
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "SES-T0101"),
        "{errors:#?}"
    );
}
