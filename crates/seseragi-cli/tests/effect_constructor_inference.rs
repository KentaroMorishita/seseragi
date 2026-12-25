//! Spec 9.8 `succeed` and `fail` work in any expression position, and spec
//! 4.13 lets the first bind or the final expression fix a do block's monad.
//! Spec 2.12 fixes a call's type arguments from every argument and the
//! expected type, and spec 5.5 lets an Effect run where more services are
//! offered. Each program prints the same lines on the TypeScript and native
//! targets.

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
fn imported -> Effect<{}, String, Int> = effects.succeed 5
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
  h <- imported () |> recover (\e: String -> effects.succeed 0)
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
        r#"pub type AppError deriving Show =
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

#[test]
fn a_generic_argument_do_block_takes_its_monad_from_the_first_action() {
    runs_on_both_targets(
        r#"import * as st from "std/transformer/state"
import { StateT } from "std/transformer/state"
import * as wt from "std/transformer/writer"
import * as et from "std/transformer/either"
import { EitherT } from "std/transformer/either"

fn step -> StateT<Int, Maybe, Int> = do {
  n <- st.get ()
  st.put (n + 1)
  pure n
}

fn listened -> wt.WriterT<Array<String>, Maybe, Int> = do {
  (v, logs) <- wt.listen (do { wt.tell ["b"]; pure 1 })
  pure (v + 1)
}

fn checked x: Int -> EitherT<String, Effect<{ console: Console }, ConsoleError, _>, Int> = do {
  et.lift (println `x=${x}`)
  if x > 1 then et.fromEither (Left "too big") else pure (x * 10)
}

pub effect fn main -> Unit with Console fails ConsoleError = do {
  println $ show (st.run 5 (do { step (); step () }))
  println $ show (wt.run (listened ()))
  a <- et.run (checked 1)
  b <- et.run (checked 2)
  println `${show a} ${show b}`
}
"#,
        "Just (6, 7)\nJust (2, [b])\nx=1\nx=2\nRight 10 Left too big\n",
    );
}

#[test]
fn a_later_argument_fixes_the_lambda_of_an_applicative_chain() {
    runs_on_both_targets(
        r#"import { forEachUntil, Continue, Break } from "std/effect"

pub effect fn main -> Unit with Console fails ConsoleError = do {
  forEach (\n -> do { println $ show n; pure () }) [1, 2]
  forEachUntil (\n -> do { println $ show n; pure (if n > 3 then Break else Continue) }) [3, 4, 5]
  println $ show ((\x y -> x + y) <$> Just 2 <*> Just 3)
  println $ show (Just (\x y -> x * y) <*> Just 2 <*> Just 3)
  s <- succeed (\a b -> a - b) <*> succeed 9 <*> succeed 3
  println $ show s
}
"#,
        "1\n2\n3\n4\nJust 5\nJust 6\n6\n",
    );
}

#[test]
fn provide_accepts_a_record_with_more_services_than_needed() {
    runs_on_both_targets(
        r#"import { provide, service } from "std/effect"

pub effect fn main -> Unit with Console fails ConsoleError = do {
  v <- provide { console: "fake", other: 1 } (service (\env: { console: String } -> env.console))
  println v
}
"#,
        "fake\n",
    );
}

#[test]
fn imported_succeed_and_fail_take_every_effect_type_argument() {
    runs_on_both_targets(
        r#"import * as effects from "std/effect"
import { succeed, fail, recover } from "std/effect"

fn boom<E> e: E -> Effect<{}, E, Int> = fail e
fn branch n: Int -> Effect<{}, String, Int> =
  if n < 0 then effects.fail "negative" else effects.succeed n
fn needs -> Effect<{ console: Console }, ConsoleError, Int> = succeed 4

pub effect fn main -> Unit with Console fails ConsoleError = do {
  a <- boom "x" |> recover (\e: String -> succeed 1)
  b <- branch (-1) |> recover (\e: String -> succeed 2)
  c <- branch 3 |> recover (\e: String -> succeed 0)
  d <- needs ()
  println `${a} ${b} ${c} ${d}`
}
"#,
        "1 2 3 4\n",
    );
}
