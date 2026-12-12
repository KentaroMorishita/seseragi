//! Qualified `Trait.method` (spec 4.5) and `Type.method` (spec 1.5, 4.8) calls
//! work for standard, local, and imported traits and types on both TS and native.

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
fn qualified_trait_and_type_methods_match_on_ts_and_native() {
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("main.ssrg");
    fs::write(
        &file,
        r#"import * as text from "std/text"

struct Foo deriving Eq, Show { x: Int }
impl Foo {
  fn get self: Foo -> Int = self.x
  fn add self: Foo -> n: Int -> Int = self.x + n
}

struct Pair<A, B> deriving Eq, Show {
  first: A,
  second: B,
}
impl<A, B> Pair<A, B> {
  fn swap self: Pair<A, B> -> Pair<B, A> =
    Pair { first: self.second, second: self.first }
}

newtype UserId deriving Eq, Show = Int
impl UserId {
  fn raw self: UserId -> Int = match self { UserId n -> n }
}

type Color deriving Eq, Show =
  | Red
  | Blue
impl Color {
  fn label self: Color -> String =
    match self {
      Red -> "red"
      Blue -> "blue"
    }
}

trait A<T> {
  fn render value: T -> String
}
trait B<T> {
  fn render value: T -> String
}
instance A<Int> {
  fn render value: Int -> String = "A:" + show value
}
instance B<Int> {
  fn render value: Int -> String = "B:" + show value
}

fn both<T> value: T -> String
where A<T>, B<T> =
  A.render value + "/" + B.render value

fn showOrd o: Ordering -> String =
  match o {
    Less -> "Less"
    Equal -> "Equal"
    Greater -> "Greater"
  }

pub effect fn main = do {
  let f = Foo { x: 10 }
  let p = Pair { first: 1, second: "two" }
  let eqInt: Int -> Int -> Bool = Eq.eq
  let pureMaybe: Maybe<Int> = Applicative.pure 10
  let emptyStr: String = Monoid.empty ()
  println (text.join "|" [
    show (Eq.eq 1 1),
    show (eqInt 1 2),
    showOrd (Ord.compare 1 2),
    Show.show 42,
    show (map Show.show [1, 2, 3]),
    show (Functor.map (\n: Int -> n + 1) (Just 5)),
    show pureMaybe,
    show (Monad.flatMap (\n: Int -> Just (n * 2)) (Just 21)),
    Semigroup.append "a" "b",
    emptyStr
  ])
  println (text.join "|" [
    A.render 42,
    B.render 42,
    both 7,
    show (map A.render [1, 2]),
    show (map B.render [1, 2])
  ])
  println (text.join "|" [
    show (Foo.get f),
    show (Foo.add f 5),
    show (f |> Foo.get),
    show (map Foo.get [Foo { x: 1 }, Foo { x: 2 }]),
    show (Pair.swap p),
    show (p |> Pair.swap),
    show (UserId.raw (UserId 7)),
    show (map UserId.raw [UserId 1, UserId 2]),
    Color.label Red,
    show (map Color.label [Red, Blue])
  ])
}
"#,
    )
    .unwrap();

    let expected = concat!(
        "True|False|Less|42|[1, 2, 3]|Just 6|Just 10|Just 42|ab|\n",
        "A:42|B:42|A:7/B:7|[A:1, A:2]|[B:1, B:2]\n",
        "10|15|10|[1, 2]|Pair { first: two, second: 1 }|Pair { first: two, second: 1 }|7|[1, 2]|red|[red, blue]\n",
    );
    let (ts, native) = run_both_targets(&file, scratch.path());
    assert_eq!(ts, expected);
    assert_eq!(native, expected);
}

#[test]
fn qualified_trait_and_type_methods_work_across_modules_on_ts_and_native() {
    let domain = r#"pub trait Render<A> {
  fn render value: A -> String
}

pub struct Counter {
  n: Int,
}

impl Counter {
  pub fn value self: Counter -> Int = self.n
  fn secret self: Counter -> Int = self.n * 2
}
"#;

    let cases = [
        r#"import { Render, Counter } from "./domain"

struct Badge { label: String }
instance Render<Badge> {
  fn render value: Badge -> String = value.label
}

pub effect fn main = do {
  let c = Counter { n: 9 }
  println (Render.render (Badge { label: "named" }) + ":" + show (Counter.value c) + ":" + show (map Counter.value [c]))
}
"#,
        r#"import { Render as Display, Counter as Tally } from "./domain"

struct Badge { label: String }
instance Display<Badge> {
  fn render value: Badge -> String = value.label
}

pub effect fn main = do {
  let c = Tally { n: 9 }
  println (Display.render (Badge { label: "alias" }) + ":" + show (Tally.value c) + ":" + show (map Tally.value [c]))
}
"#,
        r#"import * as domain from "./domain"

struct Badge { label: String }
instance domain.Render<Badge> {
  fn render value: Badge -> String = value.label
}

pub effect fn main = do {
  let c = domain.Counter { n: 9 }
  println (domain.Render.render (Badge { label: "ns" }) + ":" + show (domain.Counter.value c) + ":" + show (map domain.Counter.value [c]))
}
"#,
    ];
    let expecteds = ["named:9:[9]\n", "alias:9:[9]\n", "ns:9:[9]\n"];

    for (main, expected) in cases.into_iter().zip(expecteds) {
        let scratch = tempfile::tempdir().unwrap();
        let package = scratch.path().join("package");
        let src = package.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("domain.ssrg"), domain).unwrap();
        fs::write(src.join("main.ssrg"), main).unwrap();
        fs::write(
            package.join("seseragi.toml"),
            "[package]\nname = \"fixture/qualified-methods\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n[run]\nentry = \"main\"\ntarget = \"process\"\n",
        )
        .unwrap();
        successful(bounded(
            cli().args(["lock", "update"]).arg(&package),
            scratch.path(),
        ));
        let (ts, native) = run_both_targets(&package, scratch.path());
        assert_eq!(ts, expected, "{main}");
        assert_eq!(native, expected, "{main}");
    }
}

#[test]
fn unknown_or_private_qualified_methods_report_targeted_diagnostics() {
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("err.ssrg");
    fs::write(
        &file,
        r#"struct Foo { x: Int }
impl Foo {
  fn get self: Foo -> Int = self.x
}

pub effect fn main = do {
  let f = Foo { x: 1 }
  println (show (Eq.nope 1 1))
  println (show (Foo.nope f))
}
"#,
    )
    .unwrap();

    let output = bounded(cli().arg("run").arg(&file), scratch.path());
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("trait `Eq` has no method `nope`"),
        "unexpected stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("type `Foo` has no method `nope`"),
        "unexpected stderr:\n{stderr}"
    );
    assert!(
        !stderr.contains("`Eq` is not defined"),
        "should not claim Eq is undefined:\n{stderr}"
    );
    assert!(
        !stderr.contains("`Foo` is not defined"),
        "should not claim Foo is undefined:\n{stderr}"
    );

    // Private imported impl method must remain rejected.
    let package = scratch.path().join("private-pkg");
    let src = package.join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(
        src.join("domain.ssrg"),
        "pub struct Counter { n: Int }\nimpl Counter { fn secret self: Counter -> Int = self.n }\n",
    )
    .unwrap();
    fs::write(
        src.join("main.ssrg"),
        "import * as domain from \"./domain\"\npub effect fn main = println (show (domain.Counter.secret (domain.Counter { n: 1 })))\n",
    )
    .unwrap();
    fs::write(
        package.join("seseragi.toml"),
        "[package]\nname = \"fixture/private-qualified-method\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n[run]\nentry = \"main\"\ntarget = \"process\"\n",
    )
    .unwrap();
    successful(bounded(
        cli().args(["lock", "update"]).arg(&package),
        scratch.path(),
    ));
    let private_out = bounded(cli().arg("run").arg(&package), scratch.path());
    assert!(!private_out.status.success());
    let private_err = String::from_utf8_lossy(&private_out.stderr);
    assert!(
        private_err.contains("has no method `secret`"),
        "unexpected stderr:\n{private_err}"
    );
}

#[test]
fn nullary_constructors_and_types_sharing_trait_names_preserve_method_calls() {
    // 1. Nullary constructors with names matching Prelude or local traits
    //    keep value-receiver method calls (both 0-arg and extra-arg), and a
    //    local struct sharing a Prelude trait name resolves Type.method first.
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("main.ssrg");
    fs::write(
        &file,
        r#"type Op =
  | Add
  | Sub

impl Op {
  fn label self: Op -> String =
    match self {
      Add -> "add"
      Sub -> "sub"
    }
  fn run self: Op -> n: Int -> String =
    match self {
      Add -> "add:" + show n
      Sub -> "sub:" + show n
    }
}

trait Red<T> {
  fn paint value: T -> String
}
type Light = | Red
impl Light {
  fn label self: Light -> String = "red-light"
}

struct Show { n: Int }
impl Show {
  fn get self: Show -> Int = self.n
}

pub effect fn main = do {
  println (Add.label + "|" + Sub.label + "|" + Add.run 1 + "|" + Red.label + "|" + show (Show.get (Show { n: 5 })))
}
"#,
    )
    .unwrap();

    let expected = "add|sub|add:1|red-light|5\n";
    let (ts, native) = run_both_targets(&file, scratch.path());
    assert_eq!(ts, expected);
    assert_eq!(native, expected);

    // 2. Imported nullary constructor sharing its type name (named, aliased,
    //    and namespace-qualified) keeps value-receiver method calls.
    let lib = r#"pub type Empty = | Empty
impl Empty {
  pub fn label self: Empty -> String = "e"
}
"#;
    for main in [
        "import { Empty } from \"./lib\"\npub effect fn main = println Empty.label\n",
        "import { Empty as E } from \"./lib\"\npub effect fn main = println E.label\n",
        "import * as lib from \"./lib\"\npub effect fn main = println lib.Empty.label\n",
    ] {
        let pkg_dir = tempfile::tempdir().unwrap();
        let package = pkg_dir.path().join("package");
        let src = package.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("lib.ssrg"), lib).unwrap();
        fs::write(src.join("main.ssrg"), main).unwrap();
        fs::write(
            package.join("seseragi.toml"),
            "[package]\nname = \"fixture/nullary-method-receiver\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n[run]\nentry = \"main\"\ntarget = \"process\"\n",
        )
        .unwrap();
        successful(bounded(
            cli().args(["lock", "update"]).arg(&package),
            pkg_dir.path(),
        ));
        let (ts, native) = run_both_targets(&package, pkg_dir.path());
        assert_eq!(ts, "e\n", "{main}");
        assert_eq!(native, "e\n", "{main}");
    }
}
