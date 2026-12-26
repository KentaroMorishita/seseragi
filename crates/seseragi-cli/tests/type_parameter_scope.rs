//! A type parameter hides a type of the module that has the same name, inside
//! the declaration that introduces it. Elsewhere the name is the type of the
//! module, and the two never mix.

use std::{fs, process::Command};

const TYPES: &str = "pub type A deriving Show, Eq =
  | One
  | Two Int

pub struct Box<B> deriving Show { value: B, tag: A }

pub fn wrap<B> value: B -> Box<B> = Box { value: value, tag: Two 1 }
pub fn tagOf<A> box: Box<A> -> String = show box.tag
pub operator<A> infixr 5 <+>
  left: A -> right: A -> A
where Semigroup<A> =
  append left right
";

const MAIN: &str = "import { operator <+> } from \"./types\"
import * as types from \"./types\"
import { A, One, Two, tagOf, wrap } from \"./types\"

fn keep<A> value: A -> A = value
fn plain value: A -> A = value
fn both<A> left: A -> right: types.A -> (A, types.A) = (left, right)
fn shown<A> value: A -> String where Show<A> = {
  fn inner<B> other: B -> String where Show<B> = show value + \"/\" + show other
  inner value
}
fn nested<A> value: A -> A = {
  fn again other: A -> A = other
  again value
}
effect fn say<A> value: A -> Unit with Console fails ConsoleError where Show<A> =
  println (show value)

pub effect fn main -> Unit with Console fails ConsoleError = do {
  println $ show $ wrap \"x\"
  println $ tagOf (wrap 1)
  println $ \"a\" <+> \"b\"
  println $ show $ keep One == plain One
  println $ show $ both 1 One
  println $ shown (Two 3)
  println $ show $ nested 4
  say One
}
";

const OUTPUT: &str = "Box { value: x, tag: Two 1 }
Two 1
ab
True
(1, One)
Two 3/Two 3
4
One
";

/// The same program runs on both backends, with a type that the type parameters
/// share their name with and with one that they do not.
#[test]
fn a_type_parameter_hides_a_type_of_the_module() {
    for name in ["A", "Unrelated"] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(
            root.join("seseragi.toml"),
            "[package]\nname = \"fixture/type-parameter-scope\"\nversion = \"0.0.0\"\n\
             language = \">=0.1.0\"\n\n[run]\nentry = \"main\"\ntarget = \"process\"\n",
        )
        .unwrap();
        let types = TYPES
            .replace("type A ", &format!("type {name} "))
            .replace("tag: A", &format!("tag: {name}"));
        let main = MAIN
            .replace("{ A,", &format!("{{ {name},"))
            .replace("types.A", &format!("types.{name}"))
            .replace(
                "plain value: A -> A",
                &format!("plain value: {name} -> {name}"),
            );
        fs::write(root.join("src/types.ssrg"), types).unwrap();
        fs::write(root.join("src/main.ssrg"), main).unwrap();
        let lock = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["lock", "update"])
            .arg(root)
            .output()
            .unwrap();
        assert!(lock.status.success(), "{lock:?}");
        for target in ["process", "native"] {
            let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .args(["run", "--target", target])
                .arg(root)
                .output()
                .unwrap();
            assert!(output.status.success(), "{name} {target}: {output:?}");
            assert_eq!(String::from_utf8_lossy(&output.stdout), OUTPUT);
        }
    }
}

/// A value of the module's type is not a value of the type parameter.
#[test]
fn a_type_of_the_module_does_not_fit_the_type_parameter() {
    for body in [
        "fn f<A> x: A -> A = Zero",
        "fn f<A> x: A -> Array<A> = [Zero]",
        "fn f<A> x: A -> Int = match x {\n  Zero -> 1\n}",
        "fn f<A> x: A -> A = {\n  fn g y: A -> A = Zero\n  g x\n}",
        "fn g x: A -> Int = 1\nfn f<A> x: A -> Int = g x",
        "operator<A> infixr 5 <+>\n  left: A -> right: A -> A =\n  Zero",
    ] {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("main.ssrg");
        fs::write(&input, format!("type A =\n  | Zero\n\n{body}\n")).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("lint")
            .arg(&input)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{body}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("SES-T0101"), "{body}: {stderr}");
    }
}
