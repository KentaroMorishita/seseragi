//! The `function` of a frame in the runtime diagnostic JSON (spec 7.15) is the
//! name the source gives to the code that failed, or null when it has none.

use std::{fs, process::Command};

use serde_json::{json, Value};

fn failing_frame(source: &str) -> Value {
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("probe.ssrg");
    fs::write(&file, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&file)
        .args(["--diagnostic-format", "json"])
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(70), "{source}\n{stderr}");
    let diagnostic: Value = serde_json::from_str(&stderr).unwrap();
    diagnostic["groups"][0]["frames"][0].clone()
}

const MAIN: &str = "pub effect fn main -> Unit with Console fails ConsoleError =";

#[test]
fn a_defect_names_the_innermost_source_function() {
    for (declarations, body, name) in [
        ("fn boom n: Int -> Int = 1 / n", "println $ show (boom 0)", "boom"),
        // A reserved word and an apostrophe are written differently in JS.
        ("fn default n: Int -> Int = 1 / n", "println $ show (default 0)", "default"),
        ("fn boom' n: Int -> Int = 1 / n", "println $ show (boom' 0)", "boom'"),
        (
            "fn outer n: Int -> Int = {\n  fn inner m: Int -> Int = 1 / m\n  inner n\n}",
            "println $ show (outer 0)",
            "inner",
        ),
        (
            "fn outer n: Int -> Int = {\n  let half = \\m: Int -> 1 / m\n  half n\n}",
            "println $ show (outer 0)",
            "half",
        ),
        // A lambda with no name of its own belongs to the function around it.
        (
            "fn each xs: Array<Int> -> Array<Int> = map (\\x -> 1 / x) xs",
            "println $ show (each [0])",
            "each",
        ),
        (
            "struct Score { value: Int }\ninstance Show<Score> {\n  fn show score: Score -> String = `${1 / score.value}`\n}",
            "println $ show (Score { value: 0 })",
            "show",
        ),
        (
            "struct Score { value: Int }\nimpl Score {\n  fn inverse self: Score -> Int = 1 / self.value\n}",
            "println $ show ((Score { value: 0 }).inverse)",
            "inverse",
        ),
        (
            "operator infixl 6 <+> left: Int -> right: Int -> Int = left / right",
            "println $ show (1 <+> 0)",
            "<+>",
        ),
        (
            "struct Score { value: Int }\nimpl Score {\n  operator + self -> other: Score -> Score = Score { value: self.value / other.value }\n}",
            "println $ show (Score { value: 1 } + Score { value: 0 }).value",
            "+",
        ),
        (
            "struct Score { value: Int }\ninstance Add<Score, Score, Int> {\n  fn add left: Score -> right: Score -> Int = left.value / right.value\n}",
            "println $ show (Score { value: 1 } + Score { value: 0 })",
            "add",
        ),
        ("let broken: Int = 1 / 0", "println $ show broken", "broken"),
        ("", "println $ show (1 / 0)", "main"),
    ] {
        let source = format!("{declarations}\n{MAIN} {body}\n");
        assert_eq!(failing_frame(&source)["function"], json!(name), "{source}");
    }
}
