//! A `do` statement whose value nothing uses keeps a type that nothing fixes,
//! such as the left side of `_ <- Left "stop"`. It runs and short-circuits the
//! same way on both targets. The strict TypeScript check of these cases is not
//! covered here; `basic_standard` checks the cases that pass it.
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
            "seseragi-do-unfixed-values-{}-{}",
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
    for target in [&["run"][..], &["run", "--target", "native"]] {
        let output = successful(bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .args(target)
                .arg(&file),
            &scratch.0,
        ));
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            stdout,
            "{target:?}"
        );
    }
}

#[test]
fn either_do_stops_at_a_left_whose_right_side_nothing_fixes() {
    runs_on_both_targets(
        "fn stopped -> Either<String, Int> = do {\n  _ <- Left \"stopped\"\n  Right 1\n}\n\nfn statement -> Either<String, Int> = do {\n  Left \"early\"\n  Right 2\n}\n\npub effect fn main = do {\n  println $ show (stopped ())\n  println $ show (statement ())\n}\n",
        "Left stopped\nLeft early\n",
    );
}

#[test]
fn transformer_do_stops_at_an_empty_value_whose_type_nothing_fixes() {
    runs_on_both_targets(
        "import * as maybeT from \"std/transformer/maybe\"\nimport * as eitherT from \"std/transformer/either\"\nimport { MaybeT } from \"std/transformer/maybe\"\nimport { EitherT } from \"std/transformer/either\"\n\nfn none -> MaybeT<Array, Int> = do {\n  a <- maybeT.lift [1, 2]\n  _ <- maybeT.fromMaybe Nothing\n  pure a\n}\n\nfn left -> EitherT<String, Maybe, Int> = do {\n  a <- eitherT.lift (Just 1)\n  _ <- eitherT.fromEither (Left \"stop\")\n  pure a\n}\n\npub effect fn main = do {\n  println $ show (maybeT.run (none ()))\n  println $ show (eitherT.run (left ()))\n}\n",
        "[Nothing, Nothing]\nJust (Left stop)\n",
    );
}
