use std::{
    fs,
    path::{Path, PathBuf},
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
            "seseragi-runtime-errors-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(fs::canonicalize(path).unwrap())
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn compare(source: &str, marker: &str, message: &str, defect: bool) {
    compare_with_initialization(source, marker, message, defect, false);
}

fn compare_with_initialization(
    source: &str,
    marker: &str,
    message: &str,
    defect: bool,
    initializing: bool,
) {
    let scratch = Scratch::new();
    let file = scratch.0.join("probe-雪🙂.ssrg");
    fs::write(&file, source).unwrap();
    compare_program(
        &scratch,
        &file,
        &file,
        "probe-雪🙂.ssrg",
        source,
        marker,
        message,
        defect,
        initializing,
    );
}

fn compare_program(
    scratch: &Scratch,
    entry: &Path,
    file: &Path,
    relative_file: &str,
    source: &str,
    marker: &str,
    message: &str,
    defect: bool,
    initializing: bool,
) {
    let plain = bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(entry),
        &scratch.0,
    );
    let ts = bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(entry)
            .args(["--diagnostic-format", "json"]),
        &scratch.0,
    );
    let code = if defect { 70 } else { 1 };
    let start = source.find(marker).unwrap();
    let prefix = &source[..start];
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let column = prefix.rsplit('\n').next().unwrap().chars().count() + 1;
    assert_eq!(ts.status.code(), Some(code), "{ts:?}");
    assert_eq!(plain.status.code(), Some(code), "{plain:?}");
    assert!(plain.stdout.is_empty());
    assert!(ts.stdout.is_empty());
    let diagnostic: serde_json::Value = serde_json::from_slice(&ts.stderr).unwrap();
    assert_eq!(
        diagnostic["kind"],
        if defect { "Defect" } else { "TypedFailure" }
    );
    assert_eq!(diagnostic["message"], message);
    if defect {
        let frame = &diagnostic["groups"][0]["frames"][0];
        assert_eq!(frame["language"], "seseragi");
        assert_eq!(frame["range"]["start"], start);
        assert_eq!(frame["generated"], false);
    }
    assert_eq!(
        String::from_utf8(plain.stderr).unwrap(),
        if defect {
            format!(
                "{}:{line}:{column}: Seseragi Defect: {message}{}\n",
                relative_file,
                if initializing {
                    " (during module initialization)"
                } else {
                    ""
                }
            )
        } else if message.ends_with('\n') {
            message.to_owned()
        } else {
            format!("{message}\n")
        }
    );
    let output = scratch.0.join("native");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "build-native"])
            .arg(entry)
            .args(["--entry", "main", "--out-dir"])
            .arg(&output),
        &scratch.0,
    ));
    fs::remove_file(&file).unwrap();
    let native = bounded(
        &mut Command::new(output.join(format!("program{}", std::env::consts::EXE_SUFFIX))),
        &scratch.0,
    );
    assert_eq!(native.status.code(), ts.status.code(), "{native:?}");
    assert_eq!(native.stdout, ts.stdout);
    let label = if defect { "Seseragi Defect: " } else { "" };
    assert_eq!(
        String::from_utf8(native.stderr).unwrap(),
        format!(
            "{}:{line}:{column}: {label}{message}{}",
            relative_file,
            if message.ends_with('\n') { "" } else { "\n" }
        )
    );
}

#[test]
fn native_defects_keep_the_innermost_source_position_and_ts_exit_contract() {
    for (source, marker, message) in [
        ("fn boom n: Int -> Int = n / 0\n\npub effect fn main -> Unit with { console: Console } fails ConsoleError =\n  println `${boom 3}`\n", "n / 0", "Seseragi Int division by zero"),
        ("import * as effects from \"std/effect\"\nfn broken value: Int -> Int = value / 0\npub effect fn main -> Unit = do {\n  let value = broken 4\n  effects.succeed ()\n}\n", "value / 0", "Seseragi Int division by zero"),
        ("import * as effects from \"std/effect\"\npub effect fn main -> Unit = do {\n  let value = 9007199254740991 + 1\n  effects.succeed ()\n}\n", "9007199254740991 + 1", "Seseragi Int overflow"),
        ("import * as effects from \"std/effect\"\nimport * as ints from \"std/int\"\npub effect fn main -> Unit = do {\n  let value = ints.clamp 4 2 1\n  effects.succeed ()\n}\n", "ints.clamp 4 2 1", "Seseragi Int clamp lower bound exceeds upper bound"),
        ("import * as effects from \"std/effect\"\npub effect fn main -> Unit = effects.die \"explicit panic\"\n", "effects.die \"explicit panic\"", "explicit panic"),
        ("import * as effects from \"std/effect\"\nfn saved message: String -> Effect<{}, Never, Never> = {\n  let create = effects.die\n  create message\n}\npub effect fn main -> Unit = saved \"saved panic\"\n", "create message", "saved panic"),
        ("import * as effects from \"std/effect\"\npub effect fn main -> Unit = do {\n  let values = map (\\value: Int -> value / 0) [1]\n  effects.succeed ()\n}\n", "value / 0", "Seseragi Int division by zero"),
        ("import * as effects from \"std/effect\"\npub effect fn main -> Unit = do {\n  let text = \"雪🙂\"; let value = 1 / 0\n  effects.succeed ()\n}\n", "1 / 0", "Seseragi Int division by zero"),
    ] { compare(source, marker, message, true); }
    // JavaScript imports report the initialization phase as well as the exact
    // expression location; native execution retains its existing text format.
    compare_with_initialization("import * as effects from \"std/effect\"\nlet broken: Int = 1 / 0\npub effect fn main -> Unit = effects.succeed ()\n", "1 / 0", "Seseragi Int division by zero", true, true);
}

const EARLY_READ: &str = r#"struct Box { f: Int -> String }
fn label x: Int -> String = `雪${x}${later'}`
let box = Box { f: \x: Int -> label x }
let early = box.f 1
let later' = "end"
pub effect fn main = println early
"#;

#[test]
fn a_value_read_before_it_is_initialized_is_named_on_both_targets() {
    let message = "`later'` is read before it is initialized";
    compare_with_initialization(EARLY_READ, "later'}", message, true, true);
    // The callee of a call is a read too, and a read that happens in time
    // keeps its value.
    let callee = r#"struct Box { f: Int -> Int }
let box = Box { f: \x: Int -> if x == 0 then 0 else later x }
let first = box.f 0
let second = box.f 1
let later = \x: Int -> x + 1
pub effect fn main = println $ show (first, second)
"#;
    let message = "`later` is read before it is initialized";
    compare_with_initialization(callee, "later x", message, true, true);
}

/// A bundler turns `const` into `var` and can inline a value, so the check
/// must not depend on either.
#[test]
fn built_programs_stop_at_a_value_that_is_not_initialized() {
    let scratch = Scratch::new();
    fs::write(scratch.0.join("early.ssrg"), EARLY_READ).unwrap();
    for profile in ["development", "release"] {
        successful(bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .arg("build")
                .arg(scratch.0.join("early.ssrg"))
                .args(["--profile", profile, "--out-dir"])
                .arg(scratch.0.join(profile)),
            &scratch.0,
        ));
        let output = bounded(
            Command::new("bun").arg(scratch.0.join(profile).join("entry.js")),
            &scratch.0,
        );
        assert_eq!(output.status.code(), Some(70), "{profile} {output:?}");
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            "early.ssrg:2:37: Seseragi Defect: `later'` is read before it is initialized (during module initialization)\n",
            "{profile}"
        );
    }
}

#[test]
fn duration_projection_uses_the_same_int_overflow_defect_on_ts_and_native() {
    for expression in [
        "add (time.nanoseconds 1) (time.nanoseconds 9007199254740991)",
        "add (time.nanoseconds 2) (time.nanoseconds 9007199254740991)",
        "time.milliseconds 9007199255",
        "time.seconds 9007200",
        "time.minutes 150120",
        "time.hours 2502",
        "time.seconds 9223372036",
        "time.milliseconds 9223372036854",
        "add (time.nanoseconds 854775807) (time.seconds 9223372036)",
    ] {
        let source = format!(
            r#"import * as time from "std/time"
import * as effects from "std/effect"

fn add right: Either<time.DurationError, time.Duration>
  -> left: Either<time.DurationError, time.Duration>
  -> Either<time.DurationError, time.Duration> =
  match right {{
    Left error -> Left error
    Right rightValue -> match left {{
      Left error -> Left error
      Right leftValue -> time.addDuration rightValue leftValue
    }}
  }}

pub effect fn main -> Unit fails String = do {{
  value <- effects.fromEither ({expression}) |> effects.mapError show
  let nanos = time.toNanoseconds value
  effects.succeed ()
}}
"#
        );
        compare(
            &source,
            "time.toNanoseconds value",
            "Seseragi Int overflow",
            true,
        );
    }
}

#[test]
fn unhandled_native_errors_use_user_and_standard_show_instances() {
    compare("import * as effects from \"std/effect\"\npub effect fn main -> Unit fails String = effects.fail \"first\\nsecond\\n\"\n", "effects.fail", "first\nsecond\n", false);
    compare("import * as effects from \"std/effect\"\npub struct Problem { code: Int }\ninstance Show<Problem> {\n  fn show value: Problem -> String = \"problem \" + show value.code\n}\npub effect fn main -> Unit fails Problem = effects.fail (Problem { code: 7 })\n", "effects.fail (Problem", "problem 7", false);
    compare("import * as effects from \"std/effect\"\nimport * as paths from \"std/path\"\npub effect fn main -> Unit fails paths.PathError = effects.fail (paths.InvalidPathSegment \"a/b\")\n", "effects.fail (paths", "InvalidPathSegment a/b", false);
}

#[test]
fn rendered_benchmark_failure_preserves_ts_message_and_exit_kind() {
    compare(
        "import * as effects from \"std/effect\"\nimport * as benchmarks from \"std/benchmark\"\npub effect fn main -> Unit fails String = effects.mapError (\\error: benchmarks.BenchmarkFailure -> show error) (effects.fail (benchmarks.ExplicitBenchmarkFailure \"雪🙂\\nsecond\"))\n",
        "effects.fail",
        "ExplicitBenchmarkFailure 雪🙂\nsecond",
        false,
    );
}

#[test]
fn unhandled_native_sequence_failures_keep_the_declared_show_instance() {
    compare(
        "import * as effects from \"std/effect\"\npub struct Problem { code: Int }\ninstance Show<Problem> {\n  fn show value: Problem -> String = \"problem \" + show value.code\n}\npub effect fn main -> Unit fails Problem = do {\n  _result <- effects.fail (Problem { code: 7 })\n  effects.succeed ()\n}\n",
        "effects.fail (Problem",
        "problem 7",
        false,
    );
}

#[test]
fn imported_failures_keep_the_dependency_file_and_its_show_instance() {
    let scratch = Scratch::new();
    fs::create_dir_all(scratch.0.join("src/errors")).unwrap();
    fs::write(scratch.0.join("seseragi.toml"), "[package]\nname = \"fixture/runtime-errors\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n[run]\nentry = \"main\"\ntarget = \"process\"\n").unwrap();
    fs::write(scratch.0.join("src/main.ssrg"), "import { Problem, failed } from \"./errors/main\"\npub effect fn main -> Unit fails Problem = failed ()\n").unwrap();
    let file = scratch.0.join("src/errors/main.ssrg");
    let source = "import * as effects from \"std/effect\"\npub type Problem = | Problem Int\ninstance Show<Problem> {\n  fn show error: Problem -> String = match error { Problem code -> \"remote \" + show code }\n}\npub effect fn failed -> Unit fails Problem = effects.fail (Problem 9)\n";
    fs::write(&file, source).unwrap();
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["lock", "update"])
            .arg(&scratch.0),
        &scratch.0,
    ));
    compare_program(
        &scratch,
        &scratch.0,
        &file,
        "src/errors/main.ssrg",
        source,
        "effects.fail (Problem",
        "remote 9",
        false,
        false,
    );
}

#[test]
fn imported_defects_keep_the_innermost_dependency_source_in_both_targets() {
    let scratch = Scratch::new();
    fs::create_dir_all(scratch.0.join("src/errors")).unwrap();
    fs::write(scratch.0.join("seseragi.toml"), "[package]\nname = \"fixture/runtime-errors\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n[run]\nentry = \"main\"\ntarget = \"process\"\n").unwrap();
    fs::write(scratch.0.join("src/main.ssrg"), "import { broken } from \"./errors/main\"\npub effect fn main -> Unit with { console: Console } fails ConsoleError = println (show (broken 3))\n").unwrap();
    let file = scratch.0.join("src/errors/main.ssrg");
    let source = "pub fn broken value: Int -> Int = {\n  let text = \"雪🙂\"; let result = value / 0\n  result\n}\n";
    fs::write(&file, source).unwrap();
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["lock", "update"])
            .arg(&scratch.0),
        &scratch.0,
    ));
    compare_program(
        &scratch,
        &scratch.0,
        &file,
        "src/errors/main.ssrg",
        source,
        "value / 0",
        "Seseragi Int division by zero",
        true,
        false,
    );
}

#[test]
fn path_dependencies_use_their_own_package_relative_runtime_paths() {
    let scratch = Scratch::new();
    fs::create_dir_all(scratch.0.join("src")).unwrap();
    fs::create_dir_all(scratch.0.join("vendor/crasher/src/errors")).unwrap();
    fs::write(scratch.0.join("seseragi.toml"), "[package]\nname = \"fixture/runtime-consumer\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n[run]\nentry = \"main\"\ntarget = \"process\"\n[dependencies]\ncrasher = { package = \"fixture/crasher\", path = \"vendor/crasher\" }\n").unwrap();
    fs::write(scratch.0.join("vendor/crasher/seseragi.toml"), "[package]\nname = \"fixture/crasher\"\nversion = \"1.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n[exports]\n\".\" = \"errors/crash\"\n").unwrap();
    fs::write(
        scratch.0.join("src/main.ssrg"),
        "import { broken } from \"crasher\"\npub effect fn main = println (show (broken 3))\n",
    )
    .unwrap();
    let file = scratch.0.join("vendor/crasher/src/errors/crash.ssrg");
    let source = "pub fn broken value: Int -> Int = value / 0\n";
    fs::write(&file, source).unwrap();
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["lock", "update"])
            .arg(&scratch.0),
        &scratch.0,
    ));
    compare_program(
        &scratch,
        &scratch.0,
        &file,
        "src/errors/crash.ssrg",
        source,
        "value / 0",
        "Seseragi Int division by zero",
        true,
        false,
    );
}

/// Runs `main` with `source` on both targets, which must print the same text.
fn defect_output(name: &str, source: &str) -> String {
    let scratch = Scratch::new();
    let file = scratch.0.join(format!("{name}.ssrg"));
    fs::write(&file, source).unwrap();
    let outputs = ["process", "native"].map(|target| {
        let output = bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .args(["run", "--target", target])
                .arg(&file),
            &scratch.0,
        );
        assert_eq!(output.status.code(), Some(70), "{target}: {output:?}");
        String::from_utf8(output.stderr).unwrap()
    });
    assert_eq!(outputs[0], outputs[1], "{name}");
    outputs[0].clone()
}

#[test]
fn a_defect_in_cleanup_follows_the_defect_that_ended_the_scope() {
    let prelude = r#"import * as e from "std/effect"

fn fail divide: Bool -> Effect<{}, Never, Unit> = e.defer (
  \_u: Unit -> if (if divide then 1 / 0 else 1 % 0) == 0 then e.succeed () else e.succeed ()
)

effect fn acquired -> Int = e.succeed 1

effect fn resource -> Int = e.acquireRelease (acquired ()) (\_n: Int -> fail True)

effect fn both -> Unit = do {
  _resource <- resource ()
  fail False
}

effect fn typed -> Unit fails String = do {
  _resource <- resource ()
  e.fail "typed"
}
"#;
    let cases = [
        ("root", "pub effect fn main -> Unit = both ()", true),
        (
            "scoped",
            "pub effect fn main -> Unit = e.scoped (both ())",
            true,
        ),
        (
            "fiber",
            "pub effect fn main -> Unit = do {\n  fiber <- e.fork (both ())\n  e.join fiber\n}",
            true,
        ),
        (
            "typed",
            "pub effect fn main -> Unit fails String = e.scoped (typed ())",
            false,
        ),
    ];
    let outputs = std::thread::scope(|scope| {
        cases
            .map(|(name, main, _)| {
                scope.spawn(move || defect_output(name, &format!("{prelude}\n{main}\n")))
            })
            .map(|thread| thread.join().unwrap())
    });
    for ((name, _, both), output) in cases.iter().zip(outputs) {
        let cleanup = "Defect: Seseragi Int division by zero";
        let lines = output.lines().collect::<Vec<_>>();
        if *both {
            assert_eq!(lines.len(), 2, "{name}: {output}");
            assert!(
                lines[0].ends_with("Seseragi Defect: Seseragi Int remainder by zero"),
                "{name}: {output}"
            );
            assert!(
                lines[1].ends_with(&format!("Seseragi suppressed {cleanup}")),
                "{name}: {output}"
            );
        } else {
            assert_eq!(lines.len(), 1, "{name}: {output}");
            assert!(lines[0].ends_with(cleanup), "{name}: {output}");
        }
    }
}
