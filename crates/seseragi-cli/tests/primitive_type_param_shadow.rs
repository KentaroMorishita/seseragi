//! Type parameters named after primitive types (`Int`, `Float`, `Bool`,
//! `String`, `Char`, `Unit`) in one function must not break `reduce` or
//! comprehensions in other functions on either TS or native (#1783).

#[allow(dead_code)]
#[path = "support/generic_impl_process.rs"]
mod process;

use process::{bounded, successful};
use std::{fs, path::Path, process::Command};

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_seseragi"))
}

fn run_both_targets(path: &Path, directory: &Path) -> (String, String) {
    let ts = successful(bounded(cli().arg("run").arg(path), directory));
    let native = successful(bounded(
        cli().args(["run", "--target", "native"]).arg(path),
        directory,
    ));
    (
        String::from_utf8(ts.stdout).unwrap(),
        String::from_utf8(native.stdout).unwrap(),
    )
}

#[test]
fn primitive_named_type_parameters_match_ts_and_native_for_reduce_and_comprehensions() {
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("primitive_type_param_shadow.ssrg");
    fs::write(
        &file,
        r#"fn overInt<Int> x: Int -> Int = x
fn overFloat<Float> x: Float -> Float = x
fn overBool<Bool> x: Bool -> Bool = x
fn overString<String> x: String -> String = x
fn overChar<Char> x: Char -> Char = x
fn overUnit<Unit> x: Unit -> Unit = x

pub effect fn main = do {
  println (show (reduce 0 (\a -> \b -> a + b) [1, 2, 3]))
  println (show [!x | x <- [True]])
  println (show (reduce 0.0 (\a -> \b -> a + b) [1.5, 2.5]))
  println (show [x + "!" | x <- ["hi"]])
  println (show `[x | x <- `['a', 'b'], x == 'a'])
  println (show [x | x <- [()]])
}
"#,
    )
    .unwrap();

    let expected = "6\n[False]\n4.0\n[hi!]\n`[a]\n[()]\n";
    let (ts, native) = run_both_targets(&file, scratch.path());
    assert_eq!(ts, expected, "ts mismatch");
    assert_eq!(native, expected, "native mismatch");
}
