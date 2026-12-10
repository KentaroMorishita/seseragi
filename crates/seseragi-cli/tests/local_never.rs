//! A module may declare its own type spelled `Never`. The Prelude `Never`
//! that std signatures, generic call defaults and inferred Effect contracts
//! supply must stay the Prelude type there, and the module's own `Never`
//! must stay an ordinary failure type.

use std::{fs, path::Path, process::Command};

#[path = "support/generic_impl_process.rs"]
mod process;
use process::{bounded, runtime, successful};

fn run_both(source: &str, stdout: &str, directory: &Path) {
    let input = directory.join("main.ssrg");
    fs::write(&input, source).unwrap();
    run_input(&input, stdout, directory);
}

fn run_input(input: &Path, stdout: &str, directory: &Path) {
    for output in outputs(input, directory) {
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), stdout);
    }
}

/// Builds `input` for native and TS, runs both programs, and returns their
/// outputs in that order.
fn outputs(input: &Path, directory: &Path) -> [std::process::Output; 2] {
    let native = directory.join("native");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "build-native"])
            .arg(input)
            .args(["--entry", "main", "--profile", "development", "--out-dir"])
            .arg(&native),
        directory,
    ));
    let native_output = bounded(
        Command::new(native.join(format!("program{}", std::env::consts::EXE_SUFFIX)))
            .current_dir(directory)
            .env("PATH", ""),
        directory,
    );

    let ts = directory.join("ts");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("build")
            .arg(input)
            .args(["--target", "process", "--source-map", "omit", "--out-dir"])
            .arg(&ts),
        directory,
    ));
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(ts.join("artifact-manifest.json")).unwrap()).unwrap();
    let ts_output = bounded(
        Command::new(runtime("bun", directory))
            .arg(ts.join(manifest["entry"].as_str().unwrap()))
            .current_dir(directory)
            .env("PATH", ""),
        directory,
    );
    [native_output, ts_output]
}

#[test]
fn a_local_never_type_leaves_the_prelude_never_failure_alone() {
    let scratch = tempfile::tempdir().unwrap();
    run_both(
        r#"import * as effects from "std/effect"

type Never deriving Show = | Fake

let imported = effects.succeed 1

fn ready<R, E> value: Int -> Effect<R, E, Int> = pure value

effect fn three -> Int = do {
  pure 3
}

effect fn boom -> Int fails Never = effects.fail Fake

pub effect fn main = do {
  a <- imported
  println (show a)
  b <- ready 2
  println (show b)
  c <- three ()
  println (show c)
  d <- effects.attempt (boom ())
  println (show d)
}
"#,
        "1\n2\n3\nLeft Fake\n",
        scratch.path(),
    );
}

#[test]
fn a_type_parameter_named_never_keeps_written_prelude_never_annotations() {
    let scratch = tempfile::tempdir().unwrap();
    run_both(
        r#"import * as effects from "std/effect"

fn identity<Never> value: Never -> Never = value

effect fn ready -> Int = pure (identity 1)

effect fn attempted -> Either<Never, Int> = effects.attempt (ready ())

pub effect fn main = do {
  r <- attempted ()
  println (show r)
}
"#,
        "Right 1\n",
        scratch.path(),
    );
}

#[test]
fn an_imported_prelude_never_failure_widens_in_the_consumer() {
    // The library shadows `Never` with a type parameter, so its interface
    // spells the Prelude `Never` failure of `ready` by its canonical name.
    for own_never in ["", "type Never deriving Show = | Fake\n"] {
        let scratch = tempfile::tempdir().unwrap();
        let project = scratch.path().join("package");
        let src = project.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(
            src.join("lib.ssrg"),
            "pub fn identity<Never> value: Never -> Never = value\n\npub effect fn ready -> Int = pure 1\n",
        )
        .unwrap();
        fs::write(
            src.join("main.ssrg"),
            format!(
                r#"import * as effects from "std/effect"
import * as lib from "./lib"

{own_never}type Error deriving Show = | Oops

fn widened -> Effect<{{}}, Error, Int> = lib.ready ()

pub effect fn main = do {{
  a <- effects.attempt (widened ())
  println (show a)
  b <- lib.ready ()
  println (show b)
}}
"#
            ),
        )
        .unwrap();
        fs::write(
            project.join("seseragi.toml"),
            "[package]\nname = \"fixture/local-never\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n[run]\nentry = \"main\"\ntarget = \"process\"\n",
        )
        .unwrap();
        successful(bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .args(["lock", "update"])
                .arg(&project),
            scratch.path(),
        ));
        run_input(&project, "Right 1\n1\n", scratch.path());
    }
}

#[test]
fn main_shows_a_failure_that_holds_the_prelude_never() {
    let scratch = tempfile::tempdir().unwrap();
    let input = scratch.path().join("main.ssrg");
    fs::write(
        &input,
        r#"import * as effects from "std/effect"

fn identity<Never> value: Never -> Never = value

effect fn ready -> Int = pure 1

pub effect fn main = do {
  r <- effects.attempt (ready ())
  effects.fail r
  pure ()
}
"#,
    )
    .unwrap();
    for output in outputs(&input, scratch.path()) {
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).ends_with("Right 1\n"),
            "{output:?}"
        );
    }
}

#[test]
fn effect_branches_join_an_inferred_and_a_written_prelude_never() {
    let scratch = tempfile::tempdir().unwrap();
    run_both(
        r#"import * as effects from "std/effect"

type Error deriving Show = | Oops

fn identity<Never> value: Never -> Never = value

effect fn ready -> Int = pure 1

effect fn attempted -> Either<Never, Int> fails Error = effects.attempt (ready ())

pub effect fn main = do {
  a <- effects.attempt (if True then effects.attempt (ready ()) else attempted ())
  println (show a)
  b <- effects.attempt (match False {
    True -> effects.attempt (ready ())
    False -> attempted ()
  })
  println (show b)
  c <- effects.attempt (match 2 {
    0 -> effects.attempt (ready ())
    1 -> attempted ()
    _ -> attempted ()
  })
  println (show c)
}
"#,
        "Right (Right 1)\nRight (Right 1)\nRight (Right 1)\n",
        scratch.path(),
    );
}

#[test]
fn prelude_succeed_and_signal_operators_stay_infallible_beside_a_local_never() {
    let scratch = tempfile::tempdir().unwrap();
    run_both(
        r#"import * as signals from "std/signal"

type Never deriving Show = | Fake

effect fn bump counter: MutableSignal<Int> -> Int = do {
  counter := 5
  value <- *counter
  pure (value + 1)
}

effect fn ready -> Int = succeed 3

effect fn quiet -> Unit = succeed ()

pub effect fn main = do {
  counter <- signals.make 1
  n <- bump counter
  println (show n)
  m <- ready ()
  println (show m)
  quiet ()
}
"#,
        "6\n3\n",
        scratch.path(),
    );
}

#[test]
fn a_local_never_failure_still_conflicts_with_another_failure() {
    let scratch = tempfile::tempdir().unwrap();
    let input = scratch.path().join("main.ssrg");
    fs::write(
        &input,
        r#"import * as effects from "std/effect"

type Never = | Fake

effect fn boom -> Int fails Never = effects.fail Fake

pub effect fn main = do {
  v <- boom ()
  println (show v)
}
"#,
    )
    .unwrap();
    let output = bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("build")
            .arg(&input)
            .args(["--target", "process", "--out-dir"])
            .arg(scratch.path().join("ts")),
        scratch.path(),
    );
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("SES-E0001") && stderr.contains("operation can fail with Never"),
        "{stderr}"
    );
}

#[test]
fn an_effect_fn_without_fails_rejects_a_local_never_failure() {
    let scratch = tempfile::tempdir().unwrap();
    let input = scratch.path().join("main.ssrg");
    fs::write(
        &input,
        r#"import * as effects from "std/effect"

type Never = | Fake

effect fn boom -> Int fails Never = effects.fail Fake

effect fn bad -> Int = boom ()

pub effect fn main = do {
  v <- bad ()
  println (show v)
}
"#,
    )
    .unwrap();
    let output = bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("build")
            .arg(&input)
            .args(["--target", "process", "--out-dir"])
            .arg(scratch.path().join("ts")),
        scratch.path(),
    );
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("main.ssrg:7:"), "{stderr}");
}
