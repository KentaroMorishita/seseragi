//! `Duration` has `Eq`, `Ord` and `Hash` by its nanoseconds (spec 10.10), with
//! the same results on both backends.

use std::{fs, process::Command};

const SOURCE: &str = "import * as time from \"std/time\"
import * as map from \"std/map\"
import * as set from \"std/set\"

fn larger<A> left: A -> right: A -> A where Ord<A> =
  if compare left right == Less then right else left

pub struct Slot deriving Show, Eq, Ord, Hash { wait: time.Duration }

fn report -> Either<time.DurationError, Array<String>> = do {
  short <- time.milliseconds 1
  same <- time.nanoseconds 1000000
  long <- time.hours 2000000
  Right [
    show (compare short long),
    show (compare long short),
    show (compare short same),
    show (short < long, short >= same, long <= short),
    show (larger short long),
    show (Slot { wait: short } < Slot { wait: long }),
    show (hash (time.zeroDuration ()), hash short, hash long),
    show (hash short == hash same),
    show (map.get same (map.singleton short \"found\")),
    show (set.size (set.insert same (set.insert long (set.singleton short))))
  ]
}

pub effect fn main -> Unit with Console fails ConsoleError =
  match report () {
    Right lines -> println (join \"\\n\" lines)
    Left error -> println (show error)
  }
";

#[test]
fn durations_order_and_hash_alike_on_both_backends() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("main.ssrg");
    fs::write(&input, SOURCE).unwrap();
    let outputs = ["process", "native"].map(|target| {
        let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["run", "--target", target])
            .arg(&input)
            .output()
            .unwrap();
        assert!(output.status.success(), "{target}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    });
    assert_eq!(outputs[0], outputs[1]);
    let lines = outputs[0].lines().collect::<Vec<_>>();
    assert_eq!(
        lines[..6],
        [
            "Less",
            "Greater",
            "Equal",
            "(True, True, False)",
            "7200000000000000000",
            "True"
        ]
    );
    assert_eq!(lines[7..], ["True", "Just found", "2"]);
}
