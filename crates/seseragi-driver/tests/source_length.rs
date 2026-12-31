//! The time of an analysis follows the length of the source.
use seseragi_driver::{analyze_module, analyze_project, CompileInput, ProjectModuleInput};
use seseragi_project::ModuleGraph;
use std::{
    fmt::Write,
    time::{Duration, Instant},
};

const SMALL: usize = 150;
const GROWTH: usize = 6;
/// Between the growth of a linear analysis (6) and a quadratic one (36).
const LIMIT: u32 = 15;

fn fastest(analyze: impl Fn()) -> Duration {
    (0..3)
        .map(|_| {
            let started = Instant::now();
            analyze();
            started.elapsed()
        })
        .min()
        .expect("three runs")
}

fn analyze(source: &str) {
    let analysis = analyze_module(CompileInput::new("long.ssrg", "fixture/long", source));
    assert!(
        analysis.diagnostics.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
}

fn assert_follows_length(name: &str, source: impl Fn(usize) -> String) {
    let small_source = source(SMALL);
    let large_source = source(SMALL * GROWTH);
    let small = fastest(|| analyze(&small_source));
    let large = fastest(|| analyze(&large_source));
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
fn operators_of_many_types() {
    assert_follows_length("operators of many types", |count| {
        (0..count / 3).fold(String::new(), |mut source, at| {
            writeln!(
                source,
                "struct S{at} {{ v: Int }}\nimpl S{at} {{\n  operator + self -> other: S{at} -> S{at} = S{at} {{ v: self.v + other.v }}\n}}"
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

/// Each module imports the one before it.
fn analyze_chain(modules: usize) {
    let name = |at: usize| format!("fixture/chain::m{at}");
    let mut graph = ModuleGraph::new();
    let mut inputs = Vec::new();
    for at in 0..modules {
        let mut source = format!("pub type T{at} deriving Eq, Show = | A{at} | B{at} Int\n");
        let mut imports = Vec::new();
        if at > 0 {
            let before = at - 1;
            imports.push((format!("./m{before}"), name(before)));
            source.insert_str(0, &format!("import {{ g{before} }} from \"./m{before}\"\n"));
            writeln!(source, "pub fn g{at} x: Int -> Int = g{before} x + 1").unwrap();
        } else {
            source.push_str("pub fn g0 x: Int -> Int = x\n");
        }
        graph.add_module(name(at), imports).unwrap();
        inputs.push(ProjectModuleInput::new(
            format!("m{at}.ssrg"),
            name(at),
            source,
            format!("dist/m{at}.js"),
        ));
    }
    let analysis = analyze_project(graph, inputs).unwrap();
    assert_eq!(analysis.documents.len(), modules);
    for document in analysis.documents.values() {
        assert!(document.diagnostics.diagnostics.is_empty());
    }
}

#[test]
fn modules_that_import_one_another() {
    let small = fastest(|| analyze_chain(25));
    let large = fastest(|| analyze_chain(25 * GROWTH));
    assert!(
        large < small * LIMIT,
        "chain: {small:?} became {large:?} for {GROWTH} times the modules"
    );
}
