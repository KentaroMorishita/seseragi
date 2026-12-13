//! A polymorphic local `let` inside an `effect fn` `do` block (such as
//! `let bind = flatMap` or `let bind = \f -> \x -> x >>= f`) instantiates its
//! type constructor independently at each use site across `Effect` (with
//! service and `Never` widening) and `Maybe`, on both TS and native (#1757).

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
fn local_let_flat_map_instantiates_independently_across_effect_and_maybe_on_ts_and_native() {
    let cases = [
        (
            "effect-failure-and-maybe",
            r#"import * as effects from "std/effect"

effect fn seven -> Int fails String = effects.succeed 7

pub effect fn main = do {
  let bind = flatMap
  a <- effects.attempt (bind (\n -> succeed (n + 1)) (seven ()))
  println (show a)
  println (show (bind (\n -> Just (n + 1)) (Just 1)))
}
"#,
            "Right 8\nJust 2\n",
        ),
        (
            "effect-service-and-maybe",
            r#"pub effect fn main = do {
  let bind = flatMap
  g <- bind (\n -> succeed (n + 1)) (println "source" |> map (\_ -> 1))
  println (show g)
  println (show (bind (\n -> Just (n + 1)) (Just 1)))
}
"#,
            "source\n2\nJust 2\n",
        ),
        (
            "effect-two-different-failures",
            r#"import * as effects from "std/effect"

effect fn seven -> Int fails String = effects.succeed 7

pub effect fn main = do {
  let bind = flatMap
  a <- effects.attempt (bind (\n -> succeed (n + 1)) (seven ()))
  println (show a)
  b <- bind (\n -> succeed (n + 1)) (succeed 3)
  println (show b)
}
"#,
            "Right 8\n4\n",
        ),
        (
            "lambda-bind-two-different-failures",
            r#"import * as effects from "std/effect"

effect fn seven -> Int fails String = effects.succeed 7

pub effect fn main = do {
  let bind = \f -> \x -> x >>= f
  a <- effects.attempt (bind (\n -> succeed (n + 1)) (seven ()))
  println (show a)
  b <- bind (\n -> succeed (n + 1)) (succeed 3)
  println (show b)
}
"#,
            "Right 8\n4\n",
        ),
    ];

    let scratch = tempfile::tempdir().unwrap();
    for (name, source, expected) in cases {
        let file = scratch.path().join(format!("{name}.ssrg"));
        fs::write(&file, source).unwrap();
        let (ts, native) = run_both_targets(&file, scratch.path());
        assert_eq!(ts, expected, "ts mismatch for {name}");
        assert_eq!(native, expected, "native mismatch for {name}");
    }
}

#[test]
fn local_let_flat_map_still_rejects_mismatched_non_never_effect_failures() {
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("mismatched-failures.ssrg");
    fs::write(
        &file,
        r#"import * as effects from "std/effect"

effect fn seven -> Int fails String = effects.succeed 7
effect fn failInt -> Int fails Int = effects.fail 1

pub effect fn main = do {
  let bind = flatMap
  a <- bind (\_ -> failInt ()) (seven ())
  println (show a)
}
"#,
    )
    .unwrap();
    for args in [
        vec!["run".to_owned()],
        vec!["run".to_owned(), "--target".to_owned(), "native".to_owned()],
    ] {
        let mut command = cli();
        command.args(&args).arg(&file);
        let output = bounded(&mut command, scratch.path());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success(),
            "expected failure mismatch to be rejected for {args:?}:\n{}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(
            stderr.contains("SES-T0101"),
            "expected SES-T0101 for {args:?}, got:\n{stderr}"
        );
    }
}
