//! The `with` names of an `effect fn` on both targets: every spelling of a
//! standard service runs, and a name that is not one is a compile error.
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

#[allow(dead_code)]
#[path = "support/generic_impl_process.rs"]
mod process;
use process::{bounded, successful};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "seseragi-with-service-names-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn runs_on_both_targets(source: &str, stdout: &str) {
    let scratch = Scratch::new();
    let file = scratch.0.join("main.ssrg");
    fs::write(&file, source).unwrap();
    let ts = successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(&file),
        &scratch.0,
    ));
    assert_eq!(String::from_utf8_lossy(&ts.stdout), stdout);
    let native = successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["run", "--target", "native"])
            .arg(&file),
        &scratch.0,
    ));
    assert_eq!(String::from_utf8_lossy(&native.stdout), stdout);
}

fn refused_on_both_targets(source: &str, messages: &[&str]) {
    let scratch = Scratch::new();
    let file = scratch.0.join("main.ssrg");
    fs::write(&file, source).unwrap();
    for target in ["process", "native"] {
        let output = bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .args(["run", "--target", target])
                .arg(&file),
            &scratch.0,
        );
        assert!(!output.status.success(), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        for message in messages {
            assert!(stderr.contains(message), "{target}\n{stderr}");
        }
    }
}

#[test]
fn every_spelling_of_a_standard_service_runs() {
    runs_on_both_targets(
        r#"import * as c from "std/clock"
import * as f from "std/fs"
import { Clock as Time } from "std/clock"

pub effect fn one -> Int with Clock = succeed 1
pub effect fn two -> Int with c.Clock = do {
  _ <- c.now ()
  succeed 2
}
pub effect fn three -> Int with Time, f.FileSystem = do {
  _ <- c.now ()
  succeed 3
}
effect fn hidden -> Int with Clock = succeed 4
pub effect fn four = hidden ()

pub effect fn main = do {
  a <- one ()
  b <- two ()
  c <- three ()
  d <- four ()
  println (show [a, b, c, d])
}
"#,
        "[1, 2, 3, 4]\n",
    );
}

#[test]
fn a_name_that_is_not_a_service_is_a_compile_error() {
    refused_on_both_targets(
        "effect fn six -> Int with Consol = succeed 6\npub effect fn main = do {\n  n <- six ()\n  println (show n)\n}\n",
        &["main.ssrg:1:27: error[SES-N0001]", "Did you mean `Console`?"],
    );
    refused_on_both_targets(
        "effect fn six -> Int with Maybe<Int> = succeed 6\npub effect fn main = println \"x\"\n",
        &[
            "main.ssrg:1:27: error[SES-E0001]",
            "`Maybe` is not a service",
        ],
    );
}
