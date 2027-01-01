//! Ctrl-C reaches the CLI and the program it runs, as a terminal sends it.
#![cfg(unix)]

#[path = "../../test-support/native_cache.rs"]
mod native_cache;
#[path = "support/generic_impl_process.rs"]
mod process;

use process::{bounded, successful, OwnedChild};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{Duration, Instant},
};

const LIMIT: Duration = Duration::from_secs(300);

/// Each target, and the file that its program runs.
const PROGRAMS: [(&str, &str); 2] = [("node", "entry.ts"), ("native", "/program")];

const PROGRAM: &str = r#"import * as effects from "std/effect"

fn burn count: Int -> total: Int -> Int =
  if count == 0 then total else burn (count - 1) ((total + count) % 1000)

effect fn spin n: Int -> Unit = do {
  _ <- effects.yieldNow ()
  spin (burn 100000 n)
}

fn note text: String -> Effect<{ console: Console }, Never, Unit> =
  effects.recover (\e -> succeed ()) (println text)

pub effect fn main -> Unit
with Console = do {
  _ <- note "started"
  effects.ensuring (note "cleaned") (spin 0)
}
"#;

/// Its output ends at once, so no operation of it waits for the host. The
/// timeout and Ctrl-C each have to end one loop.
const BUSY_OUTPUT: &str = r#"import * as effects from "std/effect"
import * as time from "std/time"

fn burn count: Int -> total: Int -> Int =
  if count == 0 then total else burn (count - 1) ((total + count) % 1000)

fn note text: String -> Effect<{ console: Console }, Never, Unit> =
  effects.recover (\e -> succeed ()) (println text)

effect fn repeat n: Int -> Unit
with Console = do {
  _ <- note "x"
  repeat (burn 100000 n)
}

pub effect fn main -> Unit
with Console, Clock = do {
  let limit = match time.milliseconds 100 {
    Right duration -> duration
    Left _ -> time.zeroDuration ()
  }
  result <- effects.timeout limit (repeat 0)
  _ <- note (show result)
  effects.ensuring (note "cleaned") (repeat 0)
}
"#;

const TESTS: &str = r#"import * as test from "std/test"
import * as effects from "std/effect"

fn burn count: Int -> total: Int -> Int =
  if count == 0 then total else burn (count - 1) ((total + count) % 1000)

effect fn spin n: Int -> Unit
fails test.TestFailure = do {
  _ <- effects.yieldNow ()
  spin (burn 100000 n)
}

fn note text: String -> Effect<{ console: Console }, Never, Unit> =
  effects.recover (\e -> succeed ()) (println text)

effect fn hang u: Unit -> Unit
with { console: Console }
fails test.TestFailure = effects.ensuring (note "cleaned") (spin 0)

pub let tests: test.Test = test.suite "s" [
  test.test "first" (test.equal 1 1),
  test.test "hang" (hang ()),
  test.test "after" (test.equal 1 1)
]
"#;

fn cli(scratch: &Path) -> Command {
    let mut command = native_cache::command(env!("CARGO_BIN_EXE_seseragi"));
    command.env("TMPDIR", scratch);
    command
}

fn package(directory: &Path, tests: &str) -> PathBuf {
    package_of(directory, PROGRAM, tests)
}

fn package_of(directory: &Path, program: &str, tests: &str) -> PathBuf {
    let package = directory.join("package");
    fs::create_dir_all(package.join("src")).unwrap();
    fs::create_dir_all(package.join("tests")).unwrap();
    fs::write(
        package.join("seseragi.toml"),
        concat!(
            "[package]\nname = \"fixture/interrupt\"\nversion = \"0.0.0\"\n",
            "language = \">=0.1.0 <0.2.0\"\n\n[exports]\n\".\" = \"main\"\n\n",
            "[run]\nentry = \"main\"\ntarget = \"process\"\n",
        ),
    )
    .unwrap();
    fs::write(package.join("src/main.ssrg"), program).unwrap();
    fs::write(package.join("tests/cases.ssrg"), tests).unwrap();
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["lock", "update"])
            .arg(&package),
        directory,
    ));
    package
}

/// Presses Ctrl-C once the program has used the processor for a while. The
/// programs here compute between their yields, which wait for a timer on Node,
/// so this does not depend on how busy the host is.
fn interrupt(command: &mut Command, directory: &Path, program: &str) -> Output {
    stop(command, directory, program, &[2], true)
}

/// Sends `signals`, more than half a second apart, to the CLI alone or to the
/// CLI and the program.
fn stop(
    command: &mut Command,
    directory: &Path,
    program: &str,
    signals: &[i32],
    both: bool,
) -> Output {
    unsafe extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }
    let mut child = OwnedChild::start(command, directory);
    let deadline = Instant::now() + LIMIT;
    while processor_seconds(child.id(), program) < 3.0 {
        assert!(Instant::now() < deadline, "the program did not start");
        std::thread::sleep(Duration::from_millis(100));
    }
    let cli = child.id() as i32;
    for (index, signal) in signals.iter().enumerate() {
        if index > 0 {
            std::thread::sleep(Duration::from_millis(700));
        }
        assert_eq!(unsafe { kill(if both { -cli } else { cli }, *signal) }, 0);
    }
    let output = child.wait(LIMIT);
    // Nothing in the group outlives the CLI.
    assert_ne!(unsafe { kill(-cli, 0) }, 0, "a program is left");
    output
}

/// The time of the process in the group that runs `program`, named at the
/// start of its command line, after the options of Bun.
fn processor_seconds(group: u32, program: &str) -> f64 {
    let output = Command::new("ps")
        .args(["-axo", "pgid=,pid=,time=,command="])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let same = fields.next()? == group.to_string();
            let other = fields.next()? != group.to_string();
            let time = fields.next()?;
            (same && other && fields.take(5).any(|word| word.ends_with(program))).then(|| {
                time.split(':').fold(0.0, |total, part| {
                    total * 60.0 + part.parse::<f64>().unwrap_or(0.0)
                })
            })
        })
        .fold(0.0, f64::max)
}

fn left(scratch: &Path) -> Vec<String> {
    fs::read_dir(scratch)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("seseragi-") || name.starts_with(".tmp"))
        .collect()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn an_interrupted_test_run_cleans_up_and_starts_no_other_case() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package(directory, TESTS);
    for (target, program) in PROGRAMS {
        let temporary = directory.join(target);
        fs::create_dir(&temporary).unwrap();
        let output = interrupt(
            cli(&temporary).arg("test").arg(&package).args([
                "--target",
                target,
                "--timeout",
                "600000",
            ]),
            directory,
            program,
        );
        assert_eq!(output.status.code(), Some(130), "{target}: {output:?}");
        assert_eq!(
            text(&output.stdout),
            "PASS cases::s::first\nFAIL cases::s::hang\n1 passed; 1 failed; 0 skipped\n",
            "{target}"
        );
        assert_eq!(
            text(&output.stderr),
            "cases::s::hang: interrupted\ncases::s::hang stdout:\ncleaned\n",
            "{target}"
        );
        assert_eq!(left(&temporary), [""; 0], "{target}");
    }
}

#[test]
fn an_interrupted_program_ends_before_the_cli_does() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package(directory, TESTS);
    for (target, program) in PROGRAMS {
        let temporary = directory.join(target);
        fs::create_dir(&temporary).unwrap();
        let mut command = cli(&temporary);
        command.arg("run").arg(&package);
        if target == "native" {
            command.args(["--target", target]);
        }
        let output = interrupt(&mut command, directory, program);
        assert_eq!(output.status.code(), Some(130), "{target}: {output:?}");
        assert_eq!(text(&output.stdout), "started\ncleaned\n", "{target}");
        assert_eq!(left(&temporary), [""; 0], "{target}");
    }
}

#[test]
fn a_signal_to_the_cli_alone_stops_the_program_too() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package(directory, TESTS);
    for (target, program) in PROGRAMS {
        for (name, signal, both, code) in [
            ("interrupt", 2, false, 130),
            ("terminate", 15, false, 143),
            ("terminate-both", 15, true, 143),
        ] {
            let case = format!("{target}-{name}");
            let temporary = directory.join(&case);
            fs::create_dir(&temporary).unwrap();
            let mut command = cli(&temporary);
            command.arg("run").arg(&package);
            if target == "native" {
                command.args(["--target", target]);
            }
            let output = stop(&mut command, directory, program, &[signal], both);
            assert_eq!(output.status.code(), Some(code), "{case}: {output:?}");
            assert_eq!(text(&output.stdout), "started\ncleaned\n", "{case}");
            assert_eq!(left(&temporary), [""; 0], "{case}");
        }
        let temporary = directory.join(format!("{target}-test"));
        fs::create_dir(&temporary).unwrap();
        let mut command = cli(&temporary);
        command.arg("test").arg(&package);
        command.args(["--target", target, "--timeout-ms", "600000"]);
        let output = stop(&mut command, directory, program, &[15], false);
        assert_eq!(output.status.code(), Some(130), "{target}: {output:?}");
        assert!(text(&output.stderr).contains("interrupted"), "{target}");
        assert_eq!(left(&temporary), [""; 0], "{target}");
    }
}

#[test]
fn a_second_signal_to_the_cli_ends_a_program_that_does_not_stop() {
    const STUCK: &str = r#"import * as effects from "std/effect"

fn burn count: Int -> total: Int -> Int =
  if count == 0 then total else burn (count - 1) ((total + count) % 1000)

fn note text: String -> Effect<{ console: Console }, Never, Unit> =
  effects.recover (\e -> succeed ()) (println text)

effect fn spin n: Int -> Unit = do {
  _ <- effects.yieldNow ()
  spin (burn 100000 n)
}

pub effect fn main -> Unit
with Console = do {
  _ <- note "started"
  effects.ensuring (spin 0) (spin 0)
}
"#;
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package_of(directory, STUCK, TESTS);
    for (target, program) in PROGRAMS {
        let temporary = directory.join(target);
        fs::create_dir(&temporary).unwrap();
        let mut command = cli(&temporary);
        command.arg("run").arg(&package);
        if target == "native" {
            command.args(["--target", target]);
        }
        let output = stop(&mut command, directory, program, &[15, 15], false);
        assert_eq!(output.status.code(), Some(143), "{target}: {output:?}");
        assert!(
            text(&output.stderr).contains("second termination signal"),
            "{target}: {output:?}"
        );
        assert_eq!(left(&temporary), [""; 0], "{target}");
    }
}

#[test]
fn output_that_never_waits_holds_back_neither_a_timeout_nor_ctrl_c() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package_of(directory, BUSY_OUTPUT, TESTS);
    for (target, program) in PROGRAMS {
        let temporary = directory.join(target);
        fs::create_dir(&temporary).unwrap();
        let mut command = cli(&temporary);
        command.arg("run").arg(&package);
        if target == "native" {
            command.args(["--target", target]);
        }
        let output = interrupt(&mut command, directory, program);
        assert_eq!(output.status.code(), Some(130), "{target}");
        let stdout = text(&output.stdout);
        let others: Vec<_> = stdout.lines().filter(|line| *line != "x").collect();
        assert_eq!(others, ["Nothing", "cleaned"], "{target}");
    }
}

#[test]
fn a_defect_while_the_tests_are_built_is_a_discovery_error() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let defect = package(
        directory,
        concat!(
            "import * as test from \"std/test\"\n\n",
            "fn boom x: Int -> Int = x / 0\n\n",
            "pub let tests: test.Test = test.test \"a\" (test.equal 1 (boom 1))\n",
        ),
    );
    for (target, _) in PROGRAMS {
        let output = bounded(
            cli(directory)
                .arg("test")
                .arg(&defect)
                .args(["--target", target]),
            directory,
        );
        assert_eq!(output.status.code(), Some(2), "{target}: {output:?}");
        assert_eq!(text(&output.stdout), "", "{target}");
        assert_eq!(
            text(&output.stderr),
            "seseragi: tests/cases.ssrg:3:25: Seseragi Int division by zero\n",
            "{target}"
        );
    }
}

#[test]
fn a_package_without_tests_says_what_is_missing() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let empty = package(directory, "pub let four: Int = 4\n");
    let output = bounded(
        cli(directory)
            .arg("test")
            .arg(&empty)
            .args(["--target", "node"]),
        directory,
    );
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        text(&output.stderr),
        "seseragi: test discovery found no `pub let tests: test.Test` under the test root\n"
    );
}
