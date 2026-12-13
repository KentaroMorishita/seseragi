//! `effects.race` starts both sides in the same scheduler turn in input order,
//! so a side that crosses an I/O checkpoint (`println`) yields its turn while
//! an immediately succeeding side finishes first, matching TS and native (#1760).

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
fn effect_race_matches_ts_and_native_across_io_checkpoint_and_same_turn_ties() {
    let cases = [
        (
            "println-then-succeed-vs-succeed",
            r#"import * as effects from "std/effect"

effect fn loud -> Int with Console fails ConsoleError = do {
  println "loud"
  succeed 1
}

effect fn quiet -> Int with Console fails ConsoleError = succeed 2

pub effect fn main = do {
  r <- effects.race (loud ()) (quiet ())
  println (show r)
}
"#,
            "loud\n2\n",
        ),
        (
            "println-then-succeed-vs-chained-succeed",
            r#"import * as effects from "std/effect"

effect fn loud -> Int with Console fails ConsoleError = do {
  println "loud"
  succeed 1
}

effect fn quiet -> Int with Console fails ConsoleError = do {
  _ <- succeed ()
  succeed 2
}

pub effect fn main = do {
  r <- effects.race (loud ()) (quiet ())
  println (show r)
}
"#,
            "loud\n2\n",
        ),
        (
            "two-printlns-vs-succeed-and-println",
            r#"import * as effects from "std/effect"

effect fn left -> Int with Console fails ConsoleError = do {
  println "l1"
  println "l2"
  succeed 1
}

effect fn right -> Int with Console fails ConsoleError = do {
  _ <- succeed ()
  println "r1"
  succeed 2
}

pub effect fn main = do {
  r <- effects.race (left ()) (right ())
  println (show r)
}
"#,
            "l1\nr1\nl2\n2\n",
        ),
        (
            "both-immediate-succeed-prefers-left",
            r#"import * as effects from "std/effect"

pub effect fn main = do {
  r <- effects.race (succeed 1) (succeed 2)
  println (show r)
}
"#,
            "1\n",
        ),
        (
            "chained-succeed-vs-immediate-succeed",
            r#"import * as effects from "std/effect"

effect fn threeSteps -> Int = do {
  _ <- succeed ()
  _ <- succeed ()
  succeed 1
}

pub effect fn main = do {
  r <- effects.race (threeSteps ()) (succeed 2)
  println (show r)
}
"#,
            "2\n",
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

    let file = scratch.path().join("three-succeeds-vs-two-printlns.ssrg");
    fs::write(
        &file,
        r#"import * as effects from "std/effect"

effect fn left -> Int with Console fails ConsoleError = do {
  _ <- succeed ()
  _ <- succeed ()
  _ <- succeed ()
  succeed 1
}

effect fn right -> Int with Console fails ConsoleError = do {
  println "r1"
  println "r2"
  succeed 2
}

pub effect fn main = do {
  r <- effects.race (left ()) (right ())
  println (show r)
}
"#,
    )
    .unwrap();
    let (ts, native) = run_both_targets(&file, scratch.path());
    assert_eq!(
        ts.lines().last(),
        Some("1"),
        "ts winner mismatch for three-succeeds-vs-two-printlns: {ts:?}"
    );
    assert_eq!(
        native.lines().last(),
        Some("1"),
        "native winner mismatch for three-succeeds-vs-two-printlns: {native:?}"
    );
}
