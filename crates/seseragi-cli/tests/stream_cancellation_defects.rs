//! Cancelling a running stream reports the defect of its cleanup (spec 5.11),
//! alike on both backends.

use std::{fs, process::Command};

const DECLARATIONS: &str = "import * as clock from \"std/clock\"
import * as eff from \"std/effect\"
import * as stream from \"std/stream\"
import * as time from \"std/time\"

fn ms n: Int -> time.Duration = match time.milliseconds n {
  Right duration -> duration
  Left _ -> time.zeroDuration ()
}

effect fn release _u: Unit -> Unit = do {
  _ <- eff.die \"cleanup\"
  eff.succeed ()
}

effect fn wait -> Int with Clock = do {
  eff.acquireRelease (eff.succeed ()) release
  clock.sleep (ms 60000)
  eff.succeed 1
}

";

#[test]
fn cancelling_a_stream_reports_its_cleanup_defect_on_both_backends() {
    let directory = tempfile::tempdir().unwrap();
    let programs = [
        (
            "interrupt",
            "  fiber <- eff.fork (stream.runCollect (stream.fromEffect (wait ())))
  clock.sleep (ms 40)
  eff.interrupt fiber
  println \"unreachable\"",
        ),
        (
            "timeout",
            "  result <- eff.timeout (ms 40) (stream.runCollect (stream.fromEffect (wait ())))
  println (show result)",
        ),
    ];
    for (name, body) in programs {
        let input = directory.path().join(format!("{name}.ssrg"));
        fs::write(
            &input,
            format!("{DECLARATIONS}pub effect fn main = do {{\n{body}\n}}\n"),
        )
        .unwrap();
        for target in ["process", "native"] {
            let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .args(["run", "--target", target])
                .arg(&input)
                .output()
                .unwrap();
            let errors = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(70), "{name} {target}: {errors}");
            assert!(output.stdout.is_empty(), "{name} {target}");
            assert_eq!(
                errors.matches("Defect").count(),
                1,
                "{name} {target}: {errors}"
            );
            assert!(
                errors.contains("Seseragi Defect: cleanup"),
                "{name} {target}: {errors}"
            );
        }
    }
}

const RELEASES: &str = "import * as eff from \"std/effect\"
import * as stream from \"std/stream\"

effect fn pause count: Int -> Unit = if count == 0 then eff.succeed () else do {
  eff.yieldNow ()
  let next: Effect<{}, Never, Unit> = pause (count - 1)
  next
}

effect fn release name: String -> turns: Int -> _u: Unit -> Unit = do {
  pause turns
  _ <- eff.die name
  eff.succeed ()
}

// One value whose release fails after `turns` checkpoints.
effect fn hold name: String -> turns: Int -> Int = do {
  eff.acquireRelease (eff.succeed ()) (release name turns)
  eff.succeed 1
}

effect fn failing -> Int = do {
  eff.acquireRelease (eff.succeed ()) (release \"cleanup\" 0)
  _ <- eff.die \"body\"
  eff.succeed 1
}

";

// The first defect is the primary one, and later ones are attached to it.
#[test]
fn the_defect_of_a_stream_that_happened_first_is_primary_on_both_backends() {
    let directory = tempfile::tempdir().unwrap();
    let pair = |operation: &str, left: u32, right: u32| {
        format!(
            "stream.{operation} (stream.fromEffect (hold \"left\" {left})) \
             (stream.fromEffect (hold \"right\" {right}))"
        )
    };
    let programs = [
        ("zip-left", pair("zip", 0, 40), ["left", "right"]),
        ("zip-right", pair("zip", 40, 0), ["right", "left"]),
        ("merge-left", pair("merge", 0, 40), ["left", "right"]),
        ("merge-right", pair("merge", 40, 0), ["right", "left"]),
        (
            "body",
            "stream.fromEffect (failing ())".to_owned(),
            ["body", "cleanup"],
        ),
    ];
    for (name, source, [first, second]) in programs {
        let input = directory.path().join(format!("{name}.ssrg"));
        fs::write(
            &input,
            format!(
                "{RELEASES}pub effect fn main = do {{\n  values <- stream.runCollect ({source})\n  println (show values)\n}}\n"
            ),
        )
        .unwrap();
        for target in ["process", "native"] {
            let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .args(["run", "--target", target])
                .arg(&input)
                .output()
                .unwrap();
            let errors = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(70), "{name} {target}: {errors}");
            let reported: Vec<_> = errors
                .lines()
                .filter_map(|line| line.split_once(" Seseragi "))
                .map(|(_, defect)| defect.to_owned())
                .collect();
            assert_eq!(
                reported,
                [
                    format!("Defect: {first}"),
                    format!("suppressed Defect: {second}")
                ],
                "{name} {target}: {errors}"
            );
        }
    }
}

// When both sides stop at once, a defect is reported even if the other side
// stops with a defect or a typed failure of its own.
#[test]
fn a_defect_of_either_side_is_reported_on_both_backends() {
    let directory = tempfile::tempdir().unwrap();
    let die = |name: &str| format!("stream.fromEffect (stop \"{name}\")");
    let refuse = "stream.fromEffect (refuse ())".to_owned();
    let programs = [
        (
            "zip-both",
            "zip",
            die("first"),
            die("second"),
            vec!["second", "first"],
        ),
        (
            "zip-failure",
            "zip",
            die("first"),
            refuse.clone(),
            vec!["first"],
        ),
        (
            "merge-both",
            "merge",
            die("first"),
            die("second"),
            vec!["second", "first"],
        ),
        (
            "merge-failure",
            "merge",
            die("first"),
            refuse,
            vec!["first"],
        ),
    ];
    for (name, operation, first, second, defects) in programs {
        let input = directory.path().join(format!("{name}.ssrg"));
        fs::write(
            &input,
            format!(
                "import * as eff from \"std/effect\"
import * as stream from \"std/stream\"

effect fn stop name: String -> Int fails String = do {{
  _ <- eff.die name
  eff.succeed 1
}}

effect fn refuse -> Int fails String = eff.fail \"typed\"

pub effect fn main = do {{
  result <- eff.attempt (stream.runCollect (stream.{operation} ({first}) ({second})))
  println (show result)
}}
"
            ),
        )
        .unwrap();
        for target in ["process", "native"] {
            let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .args(["run", "--target", target])
                .arg(&input)
                .output()
                .unwrap();
            let errors = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(70), "{name} {target}: {errors}");
            let reported: Vec<_> = errors
                .lines()
                .filter_map(|line| line.split_once("Defect: "))
                .map(|(_, defect)| defect)
                .collect();
            assert_eq!(reported, defects, "{name} {target}: {errors}");
        }
    }
}
