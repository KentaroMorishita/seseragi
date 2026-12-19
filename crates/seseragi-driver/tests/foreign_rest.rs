//! A foreign call's rest parameter (spec 7.8) is an `Array<A>` on the
//! Seseragi side; the TypeScript adapter spreads its elements into the host
//! call after the other arguments.
use seseragi_driver::{compile_module, CompileInput};

#[test]
fn a_rest_parameter_is_an_array_that_the_adapter_spreads() {
    let result = compile_module(CompileInput::new(
        "foreign.ssrg",
        "fixture/foreign-rest",
        r#"
pub foreign "typescript" from "./text.mjs" {
  pure fn join separator: String -> ...parts: Array<String> -> String
  task fn count ...values: Array<Int> -> Int
  pure fn label value: Int -> String
}
pub fn joined unit: Unit -> String = join ", " ["a", "b"]
"#,
    ))
    .unwrap();
    assert!(
        result.diagnostics.diagnostics.is_empty(),
        "{:?}",
        result.diagnostics.diagnostics
    );
    let ts = result.generated.typescript;
    let line = |name: &str| {
        ts.lines()
            .find(|line| line.contains(&format!("{name} = ")))
            .unwrap_or_else(|| panic!("{name}: {ts}"))
            .to_owned()
    };
    assert!(
        line("join")
            .contains(r#"[separator, parts], ["string", { array: "string" }], "string", true)"#),
        "{ts}"
    );
    assert!(
        line("count").contains(r#"[values], [{ array: "int" }], "int", true)"#),
        "{ts}"
    );
    assert!(line("label").contains(r#"["int"], "string")"#), "{ts}");
}
