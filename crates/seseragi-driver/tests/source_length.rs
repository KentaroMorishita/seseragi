//! The time of an analysis follows the length of the source.
use seseragi_driver::{analyze_module, CompileInput};
use std::{
    fmt::Write,
    time::{Duration, Instant},
};

const SMALL: usize = 150;
const GROWTH: usize = 6;
/// Between the growth of a linear analysis (6) and a quadratic one (36).
const LIMIT: u32 = 15;

fn fastest(source: &str) -> Duration {
    (0..3)
        .map(|_| {
            let started = Instant::now();
            let analysis = analyze_module(CompileInput::new("long.ssrg", "fixture/long", source));
            let elapsed = started.elapsed();
            assert!(
                analysis.diagnostics.diagnostics.is_empty(),
                "{:?}",
                analysis.diagnostics
            );
            elapsed
        })
        .min()
        .expect("three runs")
}

fn assert_follows_length(name: &str, source: impl Fn(usize) -> String) {
    let small = fastest(&source(SMALL));
    let large = fastest(&source(SMALL * GROWTH));
    assert!(
        large < small * LIMIT,
        "{name}: {small:?} became {large:?} for {GROWTH} times the source"
    );
}

#[test]
fn functions() {
    assert_follows_length("functions", |count| {
        (0..count).fold(String::new(), |mut source, at| {
            writeln!(
                source,
                "fn f{at} a: Int -> Int = if a > {at} then a + {at} else a * 2"
            )
            .unwrap();
            source
        })
    });
}

#[test]
fn calls_of_earlier_functions() {
    assert_follows_length("calls", |count| {
        (1..count).fold("fn f0 a: Int -> Int = a\n".to_owned(), |mut source, at| {
            let before = at - 1;
            writeln!(source, "fn f{at} a: Int -> Int = f{before} (f{before} a)").unwrap();
            source
        })
    });
}

#[test]
fn statements_of_an_effect() {
    assert_follows_length("statements", |count| {
        let statements = (0..count).fold(String::new(), |mut source, at| {
            writeln!(source, "  let x{at} = {at} + 1\n  println (show x{at})").unwrap();
            source
        });
        format!("pub effect fn main = do {{\n{statements}}}\n")
    });
}

#[test]
fn lets_of_a_block() {
    assert_follows_length("lets", |count| {
        let lets = (1..count).fold(String::new(), |mut source, at| {
            writeln!(source, "  let x{at} = x{} + 1", at - 1).unwrap();
            source
        });
        format!(
            "fn f a: Int -> Int = {{\n  let x0 = a\n{lets}  x{}\n}}\n",
            count - 1
        )
    });
}

#[test]
fn effects_without_a_written_type_above_the_ones_they_call() {
    assert_follows_length("effects", |count| {
        let mut source = String::new();
        for at in 1..count {
            writeln!(source, "effect fn e{} = do {{ e{at} () }}", at - 1).unwrap();
        }
        writeln!(source, "effect fn e{} = println \"end\"", count - 1).unwrap();
        source
    });
}

#[test]
fn derived_instances() {
    assert_follows_length("derived instances", |count| {
        (0..count / 2).fold(String::new(), |mut source, at| {
            writeln!(
                source,
                "type B{at}<A> deriving Eq, Show = | N{at} | S{at} A"
            )
            .unwrap();
            source
        })
    });
}

#[test]
fn lines_of_comments() {
    // A parser reads comments faster than code.
    assert_follows_length("comments", |count| {
        format!("{}let a = 1\n", "// a line\n".repeat(count * 40))
    });
}
