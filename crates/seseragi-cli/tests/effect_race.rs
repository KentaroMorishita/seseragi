//! `effects.race` starts both sides in the same scheduler turn in input order,
//! so a side that crosses an I/O checkpoint (`println`) yields its turn while
//! an immediately succeeding side finishes first, matching TS and native (#1760).
//! Within one turn the number of steps does not matter: the left side wins, and
//! so does the lowest index of a parallel failure (#2103).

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
            "1\n",
        ),
        (
            "race-lines-vs-long-compute-steps",
            r#"import * as effects from "std/effect"

effect fn lines label: String -> count: Int -> Unit with Console fails ConsoleError =
  if count <= 0 then succeed () else do {
    println (label + show count)
    lines label (count - 1)
  }

effect fn steps count: Int -> Unit with Console fails ConsoleError =
  if count <= 0 then succeed () else do {
    _ <- succeed ()
    steps (count - 1)
  }

pub effect fn main -> Unit with Console fails ConsoleError = do {
  effects.race (lines "a" 3) (steps 100)
  println "end"
}
"#,
            "a3\na2\na1\nend\n",
        ),
        (
            "fork-steps-then-println-vs-lines",
            r#"import * as effects from "std/effect"

effect fn lines label: String -> count: Int -> Unit with Console fails ConsoleError =
  if count <= 0 then succeed () else do {
    println (label + show count)
    lines label (count - 1)
  }

effect fn stepsThen label: String -> count: Int -> Unit with Console fails ConsoleError =
  if count <= 0 then println label else do {
    _ <- succeed ()
    stepsThen label (count - 1)
  }

pub effect fn main -> Unit with Console fails ConsoleError = do {
  fiber <- effects.fork (stepsThen "a" 50)
  lines "m" 4
  effects.join fiber
}
"#,
            "m4\nm3\nm2\nm1\na\n",
        ),
        (
            "fork-steps-then-println-interrupted-after-println",
            r#"import * as effects from "std/effect"

effect fn stepsThen label: String -> count: Int -> Unit with Console fails ConsoleError =
  if count <= 0 then println label else do {
    _ <- succeed ()
    stepsThen label (count - 1)
  }

pub effect fn main -> Unit with Console fails ConsoleError = do {
  fiber <- effects.fork (stepsThen "a" 4)
  println "m"
  effects.interrupt fiber
  println "end"
}
"#,
            "m\nend\n",
        ),
        (
            "println-then-succeed-vs-mapped-succeed",
            r#"import * as effects from "std/effect"

effect fn loud -> Int with Console fails ConsoleError = do {
  println "loud"
  succeed 1
}

effect fn mapped -> Int with Console fails ConsoleError =
  succeed 2 |> map (\x -> x)

pub effect fn main -> Unit with Console fails ConsoleError = do {
  r <- effects.race (loud ()) (mapped ())
  println (show r)
}
"#,
            "loud\n2\n",
        ),
        (
            "mapped-succeed-vs-println-then-succeed",
            r#"import * as effects from "std/effect"

effect fn mapped -> Int with Console fails ConsoleError =
  succeed 1 |> map (\x -> x)

effect fn loud -> Int with Console fails ConsoleError = do {
  println "loud"
  succeed 2
}

pub effect fn main -> Unit with Console fails ConsoleError = do {
  r <- effects.race (mapped ()) (loud ())
  println (show r)
}
"#,
            "loud\n1\n",
        ),
        (
            "mapped-succeed-vs-chained-succeed",
            r#"import * as effects from "std/effect"

effect fn mapped -> Int =
  succeed 1 |> map (\x -> x)

effect fn chained -> Int = do {
  _ <- succeed ()
  succeed 2
}

pub effect fn main -> Unit with Console fails ConsoleError = do {
  r <- effects.race (mapped ()) (chained ())
  println (show r)
}
"#,
            "1\n",
        ),
        (
            "mapped-succeed-vs-immediate-succeed",
            r#"import * as effects from "std/effect"

pub effect fn main -> Unit with Console fails ConsoleError = do {
  r <- effects.race (succeed 1 |> map (\x -> x)) (succeed 2)
  println (show r)
}
"#,
            "1\n",
        ),
        (
            "map-error-attempt-recover-vs-chained-succeed",
            r#"import * as effects from "std/effect"

effect fn maybeFail flag: Bool -> Int fails String =
  if flag then fail "e" else succeed 1

effect fn chained -> Int fails String = do {
  _ <- succeed ()
  succeed 2
}

effect fn chainedEither -> Either<String, Int> = do {
  _ <- succeed ()
  let r: Either<String, Int> = Right 2
  succeed r
}

pub effect fn main -> Unit with Console fails ConsoleError = do {
  a <- effects.recover (\_ -> succeed 0) (effects.race (effects.mapError (\e -> e) (maybeFail False)) (chained ()))
  b <- effects.race (effects.recover (\_ -> succeed 0) (maybeFail False)) (effects.recover (\_ -> succeed 0) (chained ()))
  c <- effects.race (effects.attempt (maybeFail False)) (chainedEither ())
  let label = match c {
    Right x -> show x
    Left _ -> "err"
  }
  println (show a + "," + show b + "," + label)
}
"#,
            "1,1,1\n",
        ),
        (
            "fail-combinators-in-race",
            r#"import * as effects from "std/effect"

effect fn ok -> Int fails String = succeed 1

effect fn boom -> Int fails String = fail "e"

effect fn handled -> Int fails String =
  effects.attempt (boom ()) |> map (\_ -> 2)

effect fn recovered -> Int fails String =
  effects.recover (\_ -> succeed 2) (boom ())

effect fn mappedErr -> Int fails String =
  effects.mapError (\e -> e + "!") (boom ())

effect fn chained -> Int fails String = do {
  _ <- succeed ()
  succeed 3
}

fn render value: Either<String, Int> -> String =
  match value {
    Right x -> "R:" + show x
    Left e -> "L:" + e
  }

pub effect fn main -> Unit with Console fails ConsoleError = do {
  r1 <- effects.attempt (effects.race (ok ()) (handled ()))
  r2 <- effects.attempt (effects.race (ok ()) (recovered ()))
  r3 <- effects.attempt (effects.race (ok ()) (mappedErr ()))
  r4 <- effects.attempt (effects.race (handled ()) (chained ()))
  r5 <- effects.attempt (effects.race (mappedErr ()) (chained ()))
  println (render r1 + "," + render r2 + "," + render r3 + "," + render r4 + "," + render r5)
}
"#,
            "R:1,R:1,R:1,R:2,L:e!\n",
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

#[test]
fn ties_of_one_turn_do_not_depend_on_the_number_of_steps() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/spec/fixtures/rust-backend")
        .canonicalize()
        .unwrap();
    let expected = fs::read_to_string(fixtures.join("effect-turn-ties.stdout")).unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let (ts, native) = run_both_targets(&fixtures.join("effect-turn-ties.ssrg"), scratch.path());
    assert_eq!(ts, expected);
    assert_eq!(native, expected);
}
