//! Inference through generic calls whose arguments fix each other (#1714).
//!
//! A lambda whose parameter a later argument fixes keeps that type when the
//! argument is itself a `map` call, and the whole call is an argument of
//! another generic call.

use seseragi_driver::{analyze_module, CompileInput};

fn assert_checks(source: &str) {
    let analysis = analyze_module(CompileInput::new(
        "pipeline.ssrg",
        "fixture/pipeline",
        source,
    ));
    assert!(
        analysis.diagnostics.diagnostics.is_empty(),
        "{source}\n{:#?}",
        analysis.diagnostics
    );
}

#[test]
fn a_lambda_after_a_map_takes_its_parameter_from_the_mapped_value() {
    for body in [
        "input |> map (\\x -> x + 1) |> arrays.filter (\\x -> x > 2) |> reduce 0 (+)",
        "reduce 0 (+) (arrays.filter (\\x -> x > 2) (map (\\x -> x + 1) input))",
        "input |> map (\\x -> x + 1) |> map (\\x -> x + 2) |> reduce 0 (+)",
    ] {
        assert_checks(&format!(
            "import * as arrays from \"std/array\"\n\
             fn pipeline input: Array<Int> -> Int = {body}\n\
             pub effect fn main = println (show (pipeline [1, 2, 3, 4, 5]))\n"
        ));
    }
}

#[test]
fn a_functor_over_an_effect_with_an_open_failure_keeps_the_failure_open() {
    // The expected `Effect<{}, _, Score>` leaves the failure open. `F` is
    // `Effect<{}, _>`, and `F<Unit>` is `Effect<{}, _, Unit>`, not
    // `Effect<{}, Unit>`.
    for body in [
        "pub fn mapped -> Effect<{}, String, Score> = map (\\_: Unit -> Score 0) (effects.fail \"expected\")",
        "pub fn mapped -> Effect<{}, String, Score> = (\\_: Unit -> Score 0) <$> effects.fail \"expected\"",
        "pub fn mapped -> Effect<{}, String, Score> = effects.defer (\\_ -> (\\_: Unit -> Score 0) <$> effects.fail \"expected\")",
        "pub fn mapped -> Effect<{}, Never, Score> = effects.defer (\\_ -> (\\_: Unit -> Score 0) <$> effects.fail \"expected\") |> effects.recover (\\_ -> effects.succeed $ Score 41)",
    ] {
        assert_checks(&format!(
            "import * as effects from \"std/effect\"\n\
             pub newtype Score deriving Show = Int\n\
             {body}\n\
             pub effect fn main = println (show 1)\n"
        ));
    }
}
