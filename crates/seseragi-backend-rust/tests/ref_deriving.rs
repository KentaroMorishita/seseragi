#[path = "../../test-support/native_runtime.rs"]
mod link;

use seseragi_backend_rust::emit_rust_module;
use seseragi_driver::{compile_core_module, CompileInput};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

static SERIAL: AtomicUsize = AtomicUsize::new(0);

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(source: &str, entry: &str, expected: &str) {
    let core = compile_core_module(CompileInput::new(
        "ref-deriving.ssrg",
        "native/main",
        source,
    ))
    .unwrap()
    .core_ir;
    let artifact = emit_rust_module(&core, entry).unwrap();
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "seseragi-ref-deriving-{}-{}",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    )));
    fs::create_dir(&scratch.0).unwrap();
    let input = scratch.0.join("program.rs");
    let binary = scratch.0.join(if cfg!(windows) {
        "program.exe"
    } else {
        "program"
    });
    link::write_program(&input, artifact.source).unwrap();
    let compile_output = Command::new("rustc")
        .args(["--edition=2021", "-O", "-o"])
        .arg(&binary)
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        compile_output.status.success(),
        "{}",
        String::from_utf8_lossy(&compile_output.stderr)
    );
    let output = Command::new(&binary).env("PATH", "").output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
}

#[test]
fn local_ref_struct_adt_and_newtype_support_deriving_on_native() {
    run(
        r#"
struct Ref deriving Show, Debug, Eq, Ord { v: Char }

pub effect fn main = do {
  let a = Ref { v: 'a' }
  let c = Ref { v: 'c' }
  println (show c)
  println (show [c])
  println (debug c)
  println (show (a == a))
  println (show (a < c))
}
"#,
        "main",
        "Ref { v: c }\n[Ref { v: c }]\nRef { v: 'c' }\nTrue\nTrue\n",
    );

    run(
        r#"
type Ref deriving Show, Debug, Eq, Ord = | Ref Char

pub effect fn main = do {
  let a = Ref 'a'
  let c = Ref 'c'
  println (show c)
  println (debug c)
  println (show (a == a))
  println (show (a < c))
}
"#,
        "main",
        "Ref c\nRef 'c'\nTrue\nTrue\n",
    );

    run(
        r#"
newtype Ref deriving Show, Debug, Eq, Ord = Char

pub effect fn main = do {
  let a = Ref 'a'
  let c = Ref 'c'
  println (show c)
  println (debug c)
  println (show (a == a))
  println (show (a < c))
}
"#,
        "main",
        "Ref c\nRef 'c'\nTrue\nTrue\n",
    );
}

#[test]
fn local_derived_ref_and_standard_ref_coexist_in_the_same_module() {
    run(
        r#"
import * as refs from "std/ref"

struct Ref deriving Show, Eq { v: Char }

pub effect fn main = do {
  cell <- refs.make 10
  refs.update (\n -> n + 5) cell
  n <- refs.get cell
  let local = Ref { v: 'c' }
  println (show local + ":" + show (local == Ref { v: 'c' }) + ":" + show n)
}
"#,
        "main",
        "Ref { v: c }:True:15\n",
    );

    run(
        r#"
import * as refs from "std/ref"
import { Ref as Cell } from "std/ref"

type Ref<A> deriving Show = | Ref A

trait Describe<T> {
  fn describe<A> state: T -> value: A -> String where Show<A>
}

instance Describe<Cell<String>> {
  fn describe<A> state: Cell<String> -> value: A -> String where Show<A> = show value
}

pub effect fn main = do {
  state <- refs.make "kept"
  let local = Ref 'z'
  println (show local + ":" + describe state 42)
}
"#,
        "main",
        "Ref z:42\n",
    );
}

#[test]
fn inferred_standard_ref_without_type_import_still_works() {
    run(
        r#"
import * as refs from "std/ref"

pub effect fn main = do {
  cell <- refs.make 2
  prev <- refs.modify (\n -> (n, n * 3)) cell
  next <- refs.get cell
  println (show prev + ":" + show next)
}
"#,
        "main",
        "2:6\n",
    );
}
