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
