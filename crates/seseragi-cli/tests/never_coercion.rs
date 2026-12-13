//! Standard `Never` bottom-type coercion (spec 2.2, 2.8, 3.3) works in return,
//! let, call, if, match, array/list, struct, record, and fallback positions on
//! both TS and native, while keeping local `type Never`, reverse coercion,
//! invariant type arguments, and function parameters sound.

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
fn never_coerces_to_any_expected_type_and_joins_branches_on_ts_and_native() {
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("main.ssrg");
    fs::write(
        &file,
        r#"import * as text from "std/text"

struct Box { v: Int }

fn add1 n: Int -> Int = n + 1

fn absurd x: Never -> Int = x

fn absurdAny<A> x: Never -> A = x

fn viaLet x: Never -> Int = {
  let n: Int = x
  n
}

fn viaArg x: Never -> Int = add1 x

fn viaStruct x: Never -> Box = Box { v: x }

fn viaRecord x: Never -> { v: Int } = { v: x }

fn viaTuple x: Never -> (Int, String) = (x, "a")

fn viaFallback x: Never -> Int = Just 42 ?? x

fn branchRight b: Bool -> x: Never -> Int =
  if b then 42 else x

fn branchLeft b: Bool -> x: Never -> Int =
  if b then x else 42

fn unwrapRightFirst e: Either<Never, Int> -> Int =
  match e {
    Right n -> n
    Left x -> x
  }

fn unwrapLeftFirst e: Either<Never, Int> -> Int =
  match e {
    Left x -> x
    Right n -> n
  }

fn arraysWithNever x: Never -> Array<Int> = [x, 1, 2]
fn arraysWithNeverSecond x: Never -> Array<Int> = [1, x, 2]
fn listsWithNever x: Never -> List<Int> = `[x, 1, 2]
fn maybeArrayWithNever x: Never -> Array<Maybe<Int>> = [x, Just 1, Nothing]

pub effect fn main = do {
  let r1 = unwrapRightFirst (Right 42)
  let r2 = unwrapLeftFirst (Right 99)
  println (text.join "|" [show r1, show r2])
}
"#,
    )
    .unwrap();

    let (ts, native) = run_both_targets(&file, scratch.path());
    assert_eq!(ts, "42|99\n");
    assert_eq!(native, "42|99\n");
}

#[test]
fn never_coercion_rejects_local_never_reverse_invariant_and_fn_param() {
    let cases = [
        (
            "reverse",
            "fn bad x: Int -> Never = x\npub effect fn main = println \"ok\"\n",
        ),
        (
            "local-never",
            "type Never = | LocalNever\nfn bad x: Never -> Int = x\npub effect fn main = println \"ok\"\n",
        ),
        (
            "invariant-array",
            "fn bad xs: Array<Never> -> Array<Int> = xs\npub effect fn main = println \"ok\"\n",
        ),
        (
            "fn-param",
            "fn applyInt f: (Int -> Int) -> Int = f 1\nfn bad f: (Never -> Int) -> Int = applyInt f\npub effect fn main = println \"ok\"\n",
        ),
        (
            "fn-param-tuple-never",
            "fn app f: ((Int, Int) -> String) -> String = f (1, 2)\nfn first t: (Never, Int) -> String = match t { (n, _) -> n }\npub effect fn main = println (app first)\n",
        ),
        (
            "fn-param-fn-return-never",
            "fn app f: ((Int -> Int) -> String) -> String = f (\\n -> n)\nfn call g: (Int -> Never) -> String = g 1\npub effect fn main = println (app call)\n",
        ),
    ];

    for (name, source) in cases {
        let scratch = tempfile::tempdir().unwrap();
        let file = scratch.path().join(format!("{name}.ssrg"));
        fs::write(&file, source).unwrap();
        let output = bounded(cli().arg("run").arg(&file), scratch.path());
        assert!(
            !output.status.success(),
            "case `{name}` unexpectedly succeeded:\n{}",
            String::from_utf8_lossy(&output.stdout)
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("SES-T0101"),
            "case `{name}` expected SES-T0101, got:\n{stderr}"
        );
    }
}
