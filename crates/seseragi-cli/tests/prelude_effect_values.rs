//! `mapError`, `fromEither` and `printValue` run as ordinary function values,
//! with and without written type arguments, on both targets.

#[allow(dead_code)]
#[path = "support/generic_impl_process.rs"]
mod process;

use process::{bounded, successful};
use std::{fs, process::Command};

const SOURCE: &str = r#"import * as console from "std/console"
import * as effects from "std/effect"
pub fn lift value: Either<String, Int> -> Effect<{}, String, Int> = {
  let f: Either<String, Int> -> Effect<{}, String, Int> = fromEither
  f value
}
pub fn direct value: Either<Int, Int> -> Effect<{}, String, Int> =
  mapError show (fromEither value)
pub fn log value: Int -> Effect<{ console: Console }, ConsoleError, Unit> = printValue value
pub fn logs u: Unit -> Effect<{ console: Console }, ConsoleError, Unit> = {
  let f: Int -> Effect<{ console: Console }, ConsoleError, Unit> = printValue
  f 9
}
pub fn qualified value: Int -> Effect<{ console: Console }, ConsoleError, Unit> = console.printValue value
pub fn renamed e: Effect<{}, Int, Int> -> Effect<{}, String, Int> = {
  let f: (Int -> String) -> Effect<{}, Int, Int> -> Effect<{}, String, Int> = mapError
  f show e
}
pub effect fn main -> Unit with Console fails String = do {
  value <- lift (Right 3)
  other <- direct (Right 4)
  third <- renamed (succeed 5)
  fourth <- mapError<{}, Int, String, Int> show (succeed 6)
  fifth <- fromEither<{}, String, Int> (Right 7)
  log value |> mapError (\e -> show e)
  console.printValue True |> mapError (\e -> show e)
  logs () |> mapError (\e -> show e)
  printValue<Int> fifth |> mapError (\e -> show e)
  println (show (value + other + third + fourth + fifth)) |> mapError (\e -> show e)
  qualified 1 |> mapError (\e -> show e)
  forEach printValue [3, 4] |> mapError (\e -> show e)
  forEach console.printValue [5] |> mapError (\e -> show e)
  ones <- traverse succeed [1, 2]
  twos <- traverse fromEither [Right 6, Right 7]
  threes <- traverse effects.fromEither [Right 8]
  println (show (ones, twos, threes)) |> mapError (\e -> show e)
}
"#;

#[test]
fn prelude_effect_functions_run_as_values_on_ts_and_native() {
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("main.ssrg");
    fs::write(&file, SOURCE).unwrap();
    for target in ["process", "native"] {
        let run = successful(bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .args(["run", "--target", target])
                .arg(&file),
            scratch.path(),
        ));
        assert_eq!(
            String::from_utf8(run.stdout).unwrap(),
            "3True9725\n1345([1, 2], [6, 7], [8])\n",
            "{target}"
        );
    }
}
