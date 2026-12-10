//! Spec 9.8 `succeed` and `fail` work in any expression position, and spec
//! 4.13 lets the first bind or the final expression fix a do block's monad.
//! Each program prints the same lines on the TypeScript and native targets.

#[allow(dead_code)]
#[path = "support/generic_impl_process.rs"]
mod process;

use process::{bounded, successful};
use std::{fs, process::Command};

fn runs_on_both_targets(source: &str, expected: &str) {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let file = directory.join("main.ssrg");
    fs::write(&file, source).unwrap();
    for target in ["process", "native"] {
        let output = successful(bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .arg("run")
                .arg(&file)
                .args(["--target", target]),
            directory,
        ));
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            expected,
            "{target}\n{source}"
        );
    }
}

#[test]
fn succeed_and_fail_build_effects_in_ordinary_functions() {
    runs_on_both_targets(
        r#"import * as effects from "std/effect"
import { recover } from "std/effect"

fn one -> Task<Int> = succeed 1
fn boom<E> e: E -> Effect<{}, E, Int> = fail e
fn lifted -> Effect<{ console: Console }, ConsoleError, Int> = succeed 7
fn saved -> Effect<{}, Never, String> = {
  let value = succeed "saved"
  value
}
fn branch n: Int -> Effect<{}, String, Int> =
  if n < 0 then fail "negative" else succeed n
fn imported<E> e: E -> Effect<{}, E, Int> = effects.fail e
fn chained n: Int -> Effect<{}, String, Int> = do {
  x <- succeed n
  fail `stop ${x}`
}

pub effect fn main -> Unit with Console fails ConsoleError = do {
  a <- one ()
  b <- lifted ()
  c <- saved ()
  d <- boom "bad" |> recover (\e: String -> succeed 2)
  f <- branch (-1) |> recover (\e: String -> succeed 3)
  g <- branch 4 |> recover (\e: String -> succeed 0)
  h <- imported "x" |> recover (\e: String -> effects.succeed 5)
  i <- chained 6 |> recover (\e: String -> succeed (if e == "stop 6" then 6 else 0))
  println `${a} ${b} ${c} ${d} ${f} ${g} ${h} ${i}`
}
"#,
        "1 7 saved 2 3 4 5 6\n",
    );
}

#[test]
fn a_do_block_without_an_expected_type_takes_its_monad_from_the_first_bind() {
    runs_on_both_targets(
        r#"import { recover } from "std/effect"

fn local -> Maybe<Int> = {
  let mx = do {
    a <- Just 1
    pure (a + 1)
  }
  mx
}
fn letsFirst -> Maybe<Int> = {
  let mx = do {
    let base = 4
    Just base
  }
  mx
}
fn start -> Either<String, Int> = Right 1
fn branches -> Either<String, Int> = {
  let ex = do {
    a <- start ()
    b <- if a > 0 then Right (a * 10) else Left "negative"
    pure (a + b)
  }
  ex
}
fn guarded n: Int -> Effect<{}, String, Int> = do {
  _ <- if n < 0 then fail "negative" else succeed ()
  pure n
}

pub effect fn main -> Unit with Console fails ConsoleError = do {
  let annotated: Maybe<Int> = do {
    a <- Just 5
    pure (a * 2)
  }
  let inferred = do {
    a <- Just 1
    pure (a + 1)
  }
  a <- guarded (-1) |> recover (\e: String -> succeed 0)
  b <- guarded 5 |> recover (\e: String -> succeed 0)
  println $ show (local ())
  println $ show (letsFirst ())
  println $ show (branches ())
  println $ show annotated
  println $ show inferred
  println `${a} ${b}`
}
"#,
        "Just 2\nJust 4\nRight 11\nJust 10\nJust 2\n0 5\n",
    );
}

#[test]
fn map_error_types_its_function_from_the_source_failure() {
    runs_on_both_targets(
        r#"type AppError deriving Show =
  | Output ConsoleError

pub effect fn main -> Unit with Console fails AppError = do {
  println "piped" |> mapError (\e -> Output e)
  mapError (\e -> Output e) (println "applied")
}
"#,
        "piped\napplied\n",
    );
}

#[test]
fn an_effect_widens_to_a_generic_requirement_merge() {
    runs_on_both_targets(
        r#"import { Clock, now } from "std/clock"

fn timed<R, E, A> eff: Effect<R, E, A> -> Effect<R & { clock: Clock }, E, A> =
  flatMap (\t -> eff) (now ())

fn widen<R, E, A> eff: Effect<R, E, A> -> Effect<R & { clock: Clock }, E, A> = eff

fn greet -> Effect<{ console: Console }, ConsoleError, Int> = do {
  println "hello"
  pure 3
}

pub effect fn main -> Unit with Console, Clock fails ConsoleError = do {
  a <- timed (greet ())
  b <- widen (greet ())
  println `${a} ${b}`
}
"#,
        "hello\nhello\n3 3\n",
    );
}
