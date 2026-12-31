#[path = "../../test-support/native_cache.rs"]
mod native_cache;
#[path = "support/generic_impl_process.rs"]
mod process;

use process::{bounded, runtime, successful};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}
fn cli() -> Command {
    native_cache::command(env!("CARGO_BIN_EXE_seseragi"))
}
fn package(directory: &Path) -> PathBuf {
    let package = native_cache::copy_input(
        &root().join("examples/spec/fixtures/rust-backend-projects/std-test"),
        directory,
    );
    successful(bounded(
        cli().args(["lock", "update"]).arg(&package),
        directory,
    ));
    package
}
fn run_test(package: &Path, directory: &Path, target: &str, arguments: &[&str]) -> Output {
    bounded(
        cli()
            .arg("test")
            .arg(package)
            .args(["--target", target])
            .args(arguments),
        directory,
    )
}
fn compare(package: &Path, directory: &Path, arguments: &[&str], code: i32) -> Output {
    let ts = run_test(package, directory, "node", arguments);
    let native = run_test(package, directory, "native", arguments);
    assert_eq!(ts.status.code(), Some(code), "{ts:?}");
    assert_eq!(native.status.code(), Some(code), "{native:?}");
    assert_eq!(native.stdout, ts.stdout);
    assert_eq!(native.stderr, ts.stderr);
    ts
}

#[test]
fn std_test_apis_saved_generic_and_selected_dictionaries_match_strict_ts_bun_node_and_native() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let input = native_cache::copy_input(
        &root().join("examples/spec/fixtures/rust-backend/std-test.ssrg"),
        directory,
    );
    let expected = include_bytes!("../../../examples/spec/fixtures/rust-backend/std-test.stdout");
    let native = directory.join("native");
    successful(bounded(
        cli()
            .args(["experimental", "build-native"])
            .arg(&input)
            .args(["--entry", "main", "--out-dir"])
            .arg(&native),
        directory,
    ));
    let output = successful(bounded(
        Command::new(native.join(format!("program{}", std::env::consts::EXE_SUFFIX)))
            .env("PATH", "")
            .env("SESERAGI_NATIVE_METRICS", "1"),
        directory,
    ));
    assert_eq!(output.stdout, expected);
    assert!(
        String::from_utf8_lossy(&output.stderr).starts_with("native managed-live=0 "),
        "{output:?}"
    );
    for (profile, build_profile) in [
        ("development", seseragi_driver::BuildProfile::Development),
        ("release", seseragi_driver::BuildProfile::Release),
    ] {
        let dist = directory.join(profile);
        successful(bounded(
            cli()
                .arg("build")
                .arg(&input)
                .args(["--target", "process", "--profile", profile, "--out-dir"])
                .arg(&dist),
            directory,
        ));
        let raw = seseragi_driver::compile_module(
            seseragi_driver::CompileInput::new(
                "main.ssrg",
                "native/test",
                &fs::read_to_string(&input).unwrap(),
            )
            .with_profile(build_profile),
        )
        .unwrap();
        let raw_path = dist.join("raw-original.ts");
        fs::write(&raw_path, raw.generated.typescript).unwrap();
        let config = serde_json::json!({"compilerOptions":{
            "strict":true,"noEmit":true,"skipLibCheck":false,"target":"ES2022",
            "module":"ESNext","moduleResolution":"Bundler","allowImportingTsExtensions":true,
            "types":["bun","node"],"typeRoots":[root().join("node_modules/@types")],
            "baseUrl":root(),"paths":{"@seseragi/runtime/*":["runtime/ts/src/*"]},
            "lib":["ES2023","DOM","DOM.Iterable"]},"files":[raw_path]});
        let config_path = dist.join("raw-tsconfig.json");
        fs::write(&config_path, serde_json::to_vec(&config).unwrap()).unwrap();
        successful(bounded(
            Command::new(runtime("node", directory))
                .arg(root().join("node_modules/typescript/bin/tsc"))
                .arg("--project")
                .arg(config_path),
            directory,
        ));
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(dist.join("artifact-manifest.json")).unwrap())
                .unwrap();
        let entry = dist.join(manifest["entry"].as_str().unwrap());
        for engine in ["bun", "node"] {
            let output = successful(bounded(
                Command::new(runtime(engine, directory))
                    .arg(&entry)
                    .env("PATH", ""),
                directory,
            ));
            assert_eq!(output.stdout, expected, "{profile}/{engine}");
            assert!(output.stderr.is_empty(), "{output:?}");
        }
    }
}

#[test]
fn test_random_restarts_from_the_full_seed_regardless_of_case_order() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package(directory);
    let path = package.join("tests/basic.ssrg");
    let source = fs::read_to_string(&path).unwrap();
    let (helpers, _) = source.split_once("pub let tests:").unwrap();
    for names in [&["a"][..], &["b", "a"], &["a", "b"]] {
        let cases = names
            .iter()
            .map(|name| format!(r#"t.test "{name}" (environment ())"#))
            .collect::<Vec<_>>()
            .join(", ");
        fs::write(
            &path,
            format!("{helpers}pub let tests:t.Test = t.suite \"suite\" [{cases}]\n"),
        )
        .unwrap();
        let output = compare(&package, directory, &["--jobs", "1"], 0);
        let expected = names
            .iter()
            .map(|name| {
                format!("basic::suite::{name} stdout:\nseseragi-xoshiro256ss-v1\n755370490430936,3413550631330343\n")
            })
            .collect::<String>();
        assert_eq!(output.stderr, expected.as_bytes());
    }
    for (seed, draws) in [
        ("9223372036854775806", "-1210862518918325,2197995090997189"),
        ("9223372036854775807", "496452743748888,882698540604443"),
    ] {
        let output = compare(
            &package,
            directory,
            &["--exact", "basic::suite::a", "--seed", seed],
            0,
        );
        assert_eq!(
            output.stderr,
            format!("basic::suite::a stdout:\nseseragi-xoshiro256ss-v1\n{draws}\n").as_bytes()
        );
    }
}

#[test]
fn test_chance_consumes_one_draw_only_for_interior_probabilities() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package(directory);
    fs::write(
        package.join("tests/basic.ssrg"),
        r#"
import * as t from "std/test"
import * as r from "std/random"
import * as e from "std/effect"

effect fn chance p:Float =
  r.chance p |> e.mapError (\_ -> t.ExplicitTestFailure "invalid")
effect fn check = do {
  zero <- chance 0.0
  t.isFalse zero
  negative <- chance (-0.0)
  t.isFalse negative
  one <- chance 1.0
  t.isTrue one
  t.expectFailure (\_ -> True) (r.chance 1.1)
  n <- r.nextInt ()
  t.equal 755370490430936 n
}
effect fn interior = do {
  _ <- chance 0.5
  n <- r.nextInt ()
  t.equal 3413550631330343 n
}
pub let tests:t.Test = t.suite "chance" [
  t.test "endpoints" (check ()),
  t.test "interior" (interior ())
]
"#,
    )
    .unwrap();
    compare(&package, directory, &["--seed", "42"], 0);
}

#[test]
fn native_test_runner_matches_results_output_timeout_skip_and_seed_in_discovery_order() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package(directory);
    let output = compare(&package, directory, &[], 1);
    let expected = concat!(
        "PASS basic::suite::pass\nPASS basic::suite::false\nPASS basic::suite::unequal\n",
        "FAIL basic::suite::equal-failure\nFAIL basic::suite::not-equal-failure\n",
        "FAIL basic::suite::true-failure\nFAIL basic::suite::false-failure\nFAIL basic::suite::explicit\n",
        "PASS basic::suite::expected\nFAIL basic::suite::mismatch\nFAIL basic::suite::success\nFAIL basic::suite::defect\n",
        "SKIP basic::suite::skipped::one -- outer\nSKIP basic::suite::skipped::two -- inner\n",
        "FAIL basic::suite::timeout\nPASS basic::suite::zero\nPASS basic::suite::output\nPASS basic::suite::environment\n",
        "PASS second::pass\n8 passed; 9 failed; 2 skipped\n"
    );
    assert_eq!(output.stdout, expected.as_bytes());
    assert_eq!(output.stderr, concat!(
        "basic::suite::equal-failure: values are not equal; expected 1; actual 2\n",
        "basic::suite::not-equal-failure: values are equal; actual \"雪\"\n",
        "basic::suite::true-failure: expected true; expected true; actual false\n",
        "basic::suite::false-failure: expected false; expected false; actual true\n",
        "basic::suite::explicit: boom\nbasic::suite::mismatch: typed failure did not match: \"typed\"\n",
        "basic::suite::success: expected a typed failure\nbasic::suite::defect: defect: tests/basic.ssrg:18:28: kaboom\n",
        "basic::suite::timeout: timed out after 2 ms\n",
        "basic::suite::output stdout:\nout雪\nbasic::suite::output stderr:\nerr🙂\n",
        "{\"level\":\"info\",\"message\":\"message\",\"fields\":[]}\n",
        "basic::suite::environment stdout:\nseseragi-xoshiro256ss-v1\n755370490430936,3413550631330343\n"
    ).as_bytes());
    let replay = compare(&package, directory, &["--jobs", "1"], 1);
    assert_eq!(replay.stdout, output.stdout);
    assert_eq!(replay.stderr, output.stderr);
    let selected = compare(
        &package,
        directory,
        &["--exact", "basic::suite::environment"],
        0,
    );
    assert_eq!(
        selected.stdout,
        b"PASS basic::suite::environment\n1 passed; 0 failed; 0 skipped\n"
    );
    assert_eq!(
        selected.stderr,
        b"basic::suite::environment stdout:\nseseragi-xoshiro256ss-v1\n755370490430936,3413550631330343\n"
    );
    let skipped = compare(&package, directory, &["--filter", "skipped"], 0);
    assert_eq!(skipped.stdout, b"SKIP basic::suite::skipped::one -- outer\nSKIP basic::suite::skipped::two -- inner\n0 passed; 0 failed; 2 skipped\n");
    let empty = compare(&package, directory, &["--filter", "missing"], 2);
    assert!(empty.stdout.is_empty());
    assert_eq!(
        empty.stderr,
        b"seseragi: test selection matched zero cases\n"
    );
    for seed in ["-9007199254740991", "9223372036854775807"] {
        compare(
            &package,
            directory,
            &["--exact", "basic::suite::environment", "--seed", seed],
            0,
        );
    }
    let native = bounded(
        cli()
            .arg("test")
            .arg(&package)
            .args(["--target", "native"])
            .env("SESERAGI_NATIVE_METRICS", "1"),
        directory,
    );
    assert_eq!(native.status.code(), Some(1));
    assert_eq!(native.stdout, output.stdout);
    let stderr = String::from_utf8(native.stderr).unwrap();
    assert!(stderr
        .strip_prefix(std::str::from_utf8(&output.stderr).unwrap())
        .unwrap()
        .starts_with("native managed-live=0 "));
}

#[test]
fn native_discovery_rejects_invalid_names_duplicates_and_empty_trees_like_ts() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package(directory);
    fs::remove_file(package.join("tests/second.ssrg")).unwrap();
    for (expression, detail) in [
        ("t.test \" x\" (t.isTrue True)", "basic: case name \" x\" is not allowed; it cannot be empty, start or end with a space, or contain \"::\" or a control character"),
        ("t.suite \"雪　\" []", "basic: suite name \"雪　\" is not allowed; it cannot be empty, start or end with a space, or contain \"::\" or a control character"),
        ("t.skip \"a\\tb\" (t.test \"ok\" (t.isTrue True))", "basic: skip reason \"a\\tb\" is not allowed; it cannot be empty, start or end with a space, or contain \"::\" or a control character"),
        ("t.test \"\" (t.isTrue True)", "basic: case name \"\" is not allowed; it cannot be empty, start or end with a space, or contain \"::\" or a control character"),
        ("t.suite \"a::b\" [t.test \"ok\" (t.isTrue True)]", "basic: suite name \"a::b\" is not allowed; it cannot be empty, start or end with a space, or contain \"::\" or a control character"),
        ("t.skip \"later\\nnow\" (t.test \"ok\" (t.isTrue True))", "basic: skip reason \"later\\nnow\" is not allowed; it cannot be empty, start or end with a space, or contain \"::\" or a control character"),
        ("t.test \"bad\\rname\" (t.isTrue True)", "basic: case name \"bad\\rname\" is not allowed; it cannot be empty, start or end with a space, or contain \"::\" or a control character"),
        ("t.suite \"s\" [t.test \"same\" (t.isTrue True),t.skip \"later\" (t.test \"same\" (t.isTrue True))]", "duplicate test name basic::s::same"),
        ("t.suite \"empty\" []", "test selection matched zero cases"),
    ] {
        fs::write(package.join("tests/basic.ssrg"), format!("import * as t from \"std/test\"\npub let tests:t.Test = {expression}\n")).unwrap();
        let output = compare(&package, directory, &["--filter", "missing"], 2);
        assert!(output.stdout.is_empty());
        assert_eq!(output.stderr, format!("seseragi: {detail}\n").as_bytes());
    }
}

#[test]
fn native_timeouts_cancel_owned_effects_run_finalizers_and_report_cleanup_leaks_like_ts() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package(directory);
    fs::remove_file(package.join("tests/second.ssrg")).unwrap();
    fs::write(package.join("tests/basic.ssrg"), r#"
import * as t from "std/test"
import * as e from "std/effect"
import * as d from "std/deferred"
import * as time from "std/time"
effect fn wait -> Unit = do { gate <- d.make<Never,Unit> (); d.await gate }
effect fn ignore _error:ConsoleError -> Unit with Console = e.succeed ()
effect fn acquired -> Unit with Console = e.succeed ()
fn release _resource:Unit -> Effect<{},Never,Unit> = wait ()
effect fn released _resource:Unit -> Unit with Console = println "released" |> e.recover ignore
effect fn clean = do { e.acquireRelease (acquired ()) released; wait () }
effect fn timeoutLeak = do { e.acquireRelease (e.succeed ()) release; wait () }
effect fn defectLeak -> Unit = do { e.acquireRelease (e.succeed ()) release; e.die "defect" }
effect fn successLeak -> Unit = do { e.acquireRelease (e.succeed ()) release; e.succeed () }
effect fn childLeak -> Unit = do { _child <- e.fork (e.ensuring (wait ()) (wait ())); e.yieldNow () }
let short = match time.nanoseconds 999999 { Left _ -> time.zeroDuration (); Right duration -> duration }
pub let tests:t.Test = t.suite "cleanup" [
  t.timeout short (t.test "timeout" (clean ())),
  t.timeout short (t.test "timeout-leak" (timeoutLeak ())),
  t.test "defect-leak" (defectLeak ()),
  t.test "success-leak" (successLeak ()),
  t.test "child-leak" (childLeak ()),
  t.test "after" (t.isTrue True)
]
"#).unwrap();
    let output = compare(&package, directory, &[], 1);
    assert_eq!(output.stdout, b"FAIL basic::cleanup::timeout\nFAIL basic::cleanup::timeout-leak\nFAIL basic::cleanup::defect-leak\nFAIL basic::cleanup::success-leak\nFAIL basic::cleanup::child-leak\nPASS basic::cleanup::after\n1 passed; 5 failed; 0 skipped\n");
    assert_eq!(output.stderr, b"basic::cleanup::timeout: timed out after 0 ms\nbasic::cleanup::timeout stdout:\nreleased\nbasic::cleanup::timeout-leak: resource leak after timeout\nbasic::cleanup::defect-leak: resource leak after defect\nbasic::cleanup::success-leak: resource leak during cleanup\nbasic::cleanup::child-leak: resource leak during cleanup\n");
    let manifest = package.join("seseragi.toml");
    fs::write(
        &manifest,
        fs::read_to_string(&manifest)
            .unwrap()
            .replace("cleanup_grace_ms = 20", "cleanup_grace_ms = 0"),
    )
    .unwrap();
    successful(bounded(
        cli().args(["lock", "update"]).arg(&package),
        directory,
    ));
    let output = compare(
        &package,
        directory,
        &["--exact", "basic::cleanup::timeout"],
        1,
    );
    assert_eq!(
        output.stderr,
        b"basic::cleanup::timeout: timed out after 0 ms\nbasic::cleanup::timeout stdout:\nreleased\n"
    );
}

#[test]
fn a_test_times_out_only_while_nothing_can_run_like_ts() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package(directory);
    fs::remove_file(package.join("tests/second.ssrg")).unwrap();
    // On TS a test's timer fires only after every runnable step has run, so a
    // body that never waits finishes even with a zero timeout. A body that
    // waits or yields still times out.
    fs::write(
        package.join("tests/basic.ssrg"),
        r#"
import * as t from "std/test"
import * as e from "std/effect"
import * as d from "std/deferred"
import * as refs from "std/ref"
import * as time from "std/time"
effect fn wait -> Unit = do { gate <- d.make<Never,Unit> (); d.await gate }
effect fn spin counter:refs.Ref<Int> -> steps:Int -> Unit =
  if steps == 0 then e.succeed () else do {
    refs.update (\count:Int -> count + 1) counter
    spin counter (steps - 1)
  }
effect fn busy -> Unit = do { counter <- refs.make 0; spin counter 20000 }
// Two Fibers that never wait but yield: a yield lets a due timer fire.
effect fn rounds counter:refs.Ref<Int> -> Unit = do {
  spin counter 30000
  e.yieldNow ()
  spin counter 30000
}
effect fn yielding -> Unit = do {
  counter <- refs.make 0
  first <- e.fork (rounds counter)
  spin counter 15000
  rounds counter
  e.join first
}
pub let tests:t.Test = t.suite "steps" [
  t.timeout (time.zeroDuration ()) (t.test "first" (busy ())),
  t.timeout (time.zeroDuration ()) (t.test "second" (busy ())),
  t.timeout (time.zeroDuration ()) (t.test "waits" (wait ())),
  t.timeout (time.zeroDuration ()) (t.test "third" (busy ())),
  t.timeout (time.zeroDuration ()) (t.test "yielding" (yielding ()))
]
"#,
    )
    .unwrap();
    for jobs in ["1", "4"] {
        let output = compare(&package, directory, &["--jobs", jobs], 1);
        assert_eq!(
            output.stdout,
            b"PASS basic::steps::first\nPASS basic::steps::second\nFAIL basic::steps::waits\nPASS basic::steps::third\nFAIL basic::steps::yielding\n3 passed; 2 failed; 0 skipped\n",
            "{jobs}"
        );
        assert_eq!(
            output.stderr,
            b"basic::steps::waits: timed out after 0 ms\nbasic::steps::yielding: timed out after 0 ms\n",
            "{jobs}"
        );
    }
}

#[test]
fn cleanup_grace_zero_matches_timeout_deadline_rules_like_ts() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package(directory);
    fs::remove_file(package.join("tests/second.ssrg")).unwrap();
    let manifest = package.join("seseragi.toml");
    fs::write(
        &manifest,
        fs::read_to_string(&manifest)
            .unwrap()
            .replace("cleanup_grace_ms = 20", "cleanup_grace_ms = 0"),
    )
    .unwrap();
    fs::write(
        package.join("tests/basic.ssrg"),
        r#"
import * as t from "std/test"
import * as e from "std/effect"
import * as d from "std/deferred"
import * as clock from "std/clock"
import * as time from "std/time"
effect fn wait -> Unit = do { gate <- d.make<Never,Unit> (); d.await gate }
effect fn yieldLoop -> Unit = do { e.yieldNow (); yieldLoop () }
effect fn okChild -> Unit = do {
  _ <- e.fork (e.ensuring (e.succeed ()) (wait ()))
  e.yieldNow ()
}
effect fn ensuringWait -> Unit = e.ensuring (e.succeed ()) (wait ())
effect fn ensuringSleep -> Unit with Clock = match time.milliseconds 1 {
  Left _ -> e.succeed ()
  Right duration -> e.ensuring (clock.sleep duration) (wait ())
}
effect fn ensuringYieldLoop -> Unit = e.ensuring (yieldLoop ()) (wait ())
let zero = time.zeroDuration ()
pub let tests:t.Test = t.suite "grace-zero" [
  t.test "ok-child" (okChild ()),
  t.timeout zero (t.test "waits" (wait ())),
  t.timeout zero (t.test "ensuring-immediate" (ensuringWait ())),
  t.timeout zero (t.test "yield-loop" (yieldLoop ())),
  t.timeout zero (t.test "cleanup-sleep" (ensuringSleep ())),
  t.timeout zero (t.test "cleanup-yield-loop" (ensuringYieldLoop ()))
]
"#,
    )
    .unwrap();
    successful(bounded(
        cli().args(["lock", "update"]).arg(&package),
        directory,
    ));
    let output = compare(&package, directory, &[], 1);
    assert_eq!(
        output.stdout,
        b"PASS basic::grace-zero::ok-child\nFAIL basic::grace-zero::waits\nFAIL basic::grace-zero::ensuring-immediate\nFAIL basic::grace-zero::yield-loop\nFAIL basic::grace-zero::cleanup-sleep\nFAIL basic::grace-zero::cleanup-yield-loop\n1 passed; 5 failed; 0 skipped\n"
    );
    assert_eq!(
        output.stderr,
        b"basic::grace-zero::waits: timed out after 0 ms\nbasic::grace-zero::ensuring-immediate: timed out after 0 ms\nbasic::grace-zero::yield-loop: timed out after 0 ms\nbasic::grace-zero::cleanup-sleep: resource leak after timeout\nbasic::grace-zero::cleanup-yield-loop: resource leak after timeout\n"
    );
}

#[test]
fn the_test_clock_moves_to_one_deadline_at_a_time() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package(directory);
    fs::remove_file(package.join("tests/second.ssrg")).unwrap();
    fs::write(
        package.join("tests/basic.ssrg"),
        r#"
import * as t from "std/test"
import * as e from "std/effect"
import * as clock from "std/clock"
import { Clock } from "std/clock"
import * as time from "std/time"
import * as streams from "std/stream"
fn wait value: Int -> time.Duration = match time.milliseconds value {
  Left _ -> time.zeroDuration ()
  Right duration -> duration
}
fn layered layers: Int -> source: streams.Stream<{}, Never, Int> -> streams.Stream<{}, Never, Int> =
  if layers == 0 then source else layered (layers - 1) (streams.map (\value: Int -> value) source)
effect fn debounced layers: Int -> Unit with Clock fails t.TestFailure = do {
  values <- streams.runCollect (streams.debounce (wait 10) (layered layers (streams.fromArray [1, 2, 3])))
  t.equal [3] values
}
effect fn throttled layers: Int -> Unit with Clock fails t.TestFailure = do {
  values <- streams.runCollect (streams.throttleFirst (wait 10) (layered layers (streams.fromArray [1, 2, 3])))
  t.equal [1] values
}
effect fn after delay: Int -> yields: Int -> name: String -> String with Clock = do {
  clock.sleep (wait delay)
  for _ <- 0 .. yields { e.yieldNow () }
  e.succeed name
}
effect fn elapsed start: time.Instant -> expected: Int -> Unit with Clock fails t.TestFailure = do {
  end <- clock.now ()
  let passed = match time.durationBetween start end {
    Left _ -> -1
    Right duration -> time.toNanoseconds duration
  }
  t.equal (expected * 1000000) passed
}
effect fn sameDeadline yields: Int -> Unit with Clock fails t.TestFailure = do {
  winner <- e.race (after 10 yields "left") (after 10 0 "right")
  t.equal "left" winner
}
effect fn earliest -> Unit with Clock fails t.TestFailure = do {
  start <- clock.now ()
  winner <- e.race (after 50 0 "late") (after 10 0 "early")
  t.equal "early" winner
  elapsed start 10
}
effect fn together -> Unit with Clock fails t.TestFailure = do {
  start <- clock.now ()
  _ <- e.parallel [after 1000 0 "a", after 2000 0 "b", after 1000 0 "c"]
  elapsed start 2000
}
effect fn yielding -> Unit with Clock fails t.TestFailure = do {
  start <- clock.now ()
  sleeper <- e.fork (after 10 0 "asleep")
  for _ <- 0 .. 20 { e.yieldNow () }
  elapsed start 0
  _ <- e.join sleeper
  elapsed start 10
}
effect fn expired -> Unit with Clock fails t.TestFailure = do {
  result <- e.timeout (wait 10) (after 20 0 "late")
  t.equal Nothing result
}
pub let tests: t.Test = t.suite "clock" [
  t.test "debounce 0" (debounced 0),
  t.test "debounce 20" (debounced 20),
  t.test "throttle 0" (throttled 0),
  t.test "throttle 20" (throttled 20),
  t.test "same deadline" (sameDeadline 0),
  t.test "same deadline with work" (sameDeadline 5),
  t.test "earliest" (earliest ()),
  t.test "together" (together ()),
  t.test "yielding" (yielding ()),
  t.test "expired" (expired ())
]
"#,
    )
    .unwrap();
    let output = compare(&package, directory, &[], 0);
    assert!(
        output.stdout.ends_with(b"10 passed; 0 failed; 0 skipped\n"),
        "{output:?}"
    );
}

#[test]
fn merged_streams_keep_the_order_of_turns_on_the_test_clock() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package(directory);
    // The left side never runs out, and both it and the consumer sleep.
    fs::write(
        package.join("tests/basic.ssrg"),
        r#"
import * as t from "std/test"
import * as e from "std/effect"
import * as clock from "std/clock"
import { Clock } from "std/clock"
import * as time from "std/time"
import * as refs from "std/ref"
import * as streams from "std/stream"
effect fn nap -> Unit with Clock = match time.milliseconds 10 {
  Left _ -> e.succeed ()
  Right duration -> clock.sleep duration
}
fn counting -> streams.Stream<{ clock: Clock }, Never, Int> =
  streams.flatMap (\_: Unit -> streams.unfold (\n: Int -> Just (n, n + 1)) 0) (streams.fromEffect (nap ()))
effect fn keep seen: refs.Ref<String> -> value: Int -> Unit with Clock = do {
  refs.update (\values: String -> `${values} ${value}`) seen
  nap ()
  e.yieldNow ()
}
effect fn ordered -> Unit with Clock fails t.TestFailure = do {
  seen <- refs.make ""
  streams.merge (streams.fromArray [100, 200, 300]) (counting ())
    |> streams.take 8
    |> streams.runForEach (keep seen)
  values <- refs.get seen
  t.equal " 100 0 200 1 300 2 3 4" values
}
pub let tests: t.Test = t.test "merge" (ordered ())
"#,
    )
    .unwrap();
    let output = compare(&package, directory, &[], 0);
    assert!(output.stdout.starts_with(b"PASS "), "{output:?}");
}

#[test]
fn native_test_cases_read_and_provide_services_like_ts() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package(directory);
    // The test environment gives services to `effects.service`; a projection
    // passes them on or replaces them for one inner Effect.
    fs::write(
        package.join("tests/services.ssrg"),
        r#"import * as effects from "std/effect"
import * as test from "std/test"

struct Settings { label: String, }

fn label -> Effect<{ settings: Settings }, Never, String> =
  effects.service (\environment -> environment.settings.label)

fn console -> Effect<test.TestEnvironment, Never, Console> =
  effects.service (\environment -> environment.console)

pub let tests: test.Test = test.suite "provided-services" [
  test.test "reads a provided service" (do {
    value <- effects.provideSome (\_environment: test.TestEnvironment -> { settings: Settings { label: "ok" } }) (label ())
    test.equal "ok" value
  }),
  test.test "passes the console on" (do {
    saved <- console ()
    effects.provide { console: saved } (effects.succeed ())
  })
]
"#,
    )
    .unwrap();
    let output = compare(&package, directory, &["--filter", "provided-services"], 0);
    assert_eq!(
        output.stdout,
        concat!(
            "PASS services::provided-services::reads a provided service\n",
            "PASS services::provided-services::passes the console on\n",
            "2 passed; 0 failed; 0 skipped\n"
        )
        .as_bytes()
    );
}

#[test]
fn property_shrinking_and_law_suites_match_on_both_targets() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package(directory);
    fs::remove_file(package.join("tests/second.ssrg")).unwrap();
    fs::write(
        package.join("tests/basic.ssrg"),
        r#"import * as t from "std/test"

fn yes u:Unit -> Bool = True
fn no u:Unit -> Bool = False
fn draw n:Int -> Int = n
fn smaller n:Int -> Array<Int> = if n > 1 then [0, 1] else []
fn zero n:Int -> Bool = n == 0
fn never n:Int -> Bool = False
fn same n:Int -> Array<Int> = [n]

pub let tests:t.Test = t.suite "checks" [
  t.functorLaws "f" yes no,
  t.applicativeLaws "a" yes yes yes yes,
  t.monadLaws "m" yes yes yes,
  t.semigroupLaws "s" yes,
  t.monoidLaws "unit" yes yes yes,
  t.property "small" 3 draw smaller zero,
  t.property "bounded" 1 draw same never,
  t.property "empty" 0 draw smaller zero,
  t.skip "later" (t.property "skip" 1 draw same never)
]
"#,
    )
    .unwrap();
    let output = compare(&package, directory, &["--seed", "9223372036854775807"], 1);
    let errors = String::from_utf8(output.stderr).unwrap();
    for expected in [
        "f::composition: expected true",
        "small: seed=9223372036854775807 input=1",
        "bounded: seed=9223372036854775807 input=496452743748888",
        "empty: property requires positive trials",
    ] {
        assert!(errors.contains(expected), "{errors}");
    }
    assert!(String::from_utf8(output.stdout)
        .unwrap()
        .contains("12 passed; 4 failed; 1 skipped"));
}

#[test]
fn test_defects_name_the_source_position_in_a_body_and_in_module_initialization() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package(directory);
    fs::remove_file(package.join("tests/second.ssrg")).unwrap();
    let write = |tests: &str| {
        fs::write(
            package.join("tests/basic.ssrg"),
            format!(
                "import * as t from \"std/test\"\nimport * as e from \"std/effect\"\nfn divide n:Int -> Int = 1 / n\n{tests}\n"
            ),
        )
        .unwrap();
    };
    write("pub let tests:t.Test = t.test \"divides\" (e.defer (\\u -> t.equal 0 (divide 0)))");
    let output = compare(&package, directory, &[], 1);
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "basic::divides: defect: tests/basic.ssrg:3:26: Seseragi Int division by zero\n"
    );
    write("let zero:Int = divide 0\npub let tests:t.Test = t.test \"divides\" (t.equal 0 zero)");
    let output = compare(&package, directory, &[], 2);
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "seseragi: tests/basic.ssrg:3:26: Seseragi Int division by zero\n"
    );
}

#[test]
fn a_defect_in_cleanup_fails_only_its_own_case() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package(directory);
    fs::remove_file(package.join("tests/second.ssrg")).unwrap();
    fs::write(
        package.join("tests/basic.ssrg"),
        r#"import * as t from "std/test"
import * as e from "std/effect"
fn divide n:Int -> Int = 1 / n
fn release _resource:Int -> Effect<{},Never,Unit> = e.defer (\u -> if divide 0 == 0 then e.succeed () else e.succeed ())
effect fn acquired -> Int = e.succeed 1
effect fn withResource body:Effect<{},t.TestFailure,Unit> -> Unit fails t.TestFailure = do {
  _resource <- e.acquireRelease (acquired ()) release
  body
}
pub let tests:t.Test = t.suite "cleanup" [
  t.test "passes" (withResource (t.isTrue True)),
  t.test "fails" (withResource (t.fail "body")),
  t.test "defect" (withResource (e.defer (\u -> t.equal 1 (1 % 0)))),
  t.test "next" (t.isTrue True)
]
"#,
    )
    .unwrap();
    let output = compare(&package, directory, &[], 1);
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "FAIL basic::cleanup::passes\nFAIL basic::cleanup::fails\nFAIL basic::cleanup::defect\nPASS basic::cleanup::next\n1 passed; 3 failed; 0 skipped\n"
    );
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "basic::cleanup::passes: defect: tests/basic.ssrg:3:26: Seseragi Int division by zero\nbasic::cleanup::fails: defect: tests/basic.ssrg:3:26: Seseragi Int division by zero\nbasic::cleanup::defect: defect: tests/basic.ssrg:13:60: Seseragi Int remainder by zero\n"
    );
}

#[test]
fn a_scope_closes_in_the_same_order_however_its_body_ends() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let package = package(directory);
    fs::remove_file(package.join("tests/second.ssrg")).unwrap();
    fs::write(
        package.join("tests/basic.ssrg"),
        r#"
import * as t from "std/test"
import * as e from "std/effect"
import * as d from "std/deferred"
import * as clock from "std/clock"
import * as time from "std/time"
effect fn note text: String -> Unit with Console =
  println text |> e.attempt |> map (\_: Either<ConsoleError, Unit> -> ())
effect fn pause -> Unit with Clock = match time.milliseconds 5 {
  Right duration -> clock.sleep duration
  Left _ -> succeed ()
}
effect fn turns count: Int -> Unit = if count == 0 then succeed () else do {
  e.yieldNow ()
  turns (count - 1)
}
effect fn hang -> Unit = do { gate <- d.make<Never, Unit> (); d.await gate }
effect fn resource name: String -> Unit with Console =
  e.acquireRelease (e.succeed ()) (\_: Unit -> note name)
effect fn child name: String -> Unit with Console = e.ensuring (note name) (hang ())
effect fn nested last: Effect<{}, String, Unit> -> Unit with Console fails String =
  e.ensuring (note "outer") (e.ensuring (note "inner") (do {
    resource "resource"
    _child <- e.fork (child "child")
    last
  }))
effect fn held last: Effect<{}, String, Unit> -> Unit with Console fails String =
  e.bracket (e.succeed ()) (\_: Unit -> do { resource "resource"; last }) (\_: Unit -> \_: e.EffectExit<String, Unit> -> note "release")
effect fn ended body: Effect<{ console: Console }, String, Unit> -> Unit with Console = do {
  fiber <- e.fork body
  exit <- e.await fiber
  note (show exit)
}
effect fn cancelled body: Effect<{ console: Console }, String, Unit> -> Unit with Console = do {
  fiber <- e.fork body
  e.yieldNow ()
  e.interrupt fiber
  exit <- e.await fiber
  note (show exit)
}
// The cleanup of one Fiber waits for the end of another in the same scope.
effect fn waiting -> Unit with Console = e.scoped (do {
  first <- e.fork (hang ())
  _second <- e.fork (e.ensuring (do { exit <- e.await first; note (show exit) }) (hang ()))
  e.yieldNow ()
})
// The test clock stands still while another Fiber can go on, also when one of
// the two is in a cleanup.
effect fn sleepsLast -> Unit with Console, Clock = do {
  busy <- e.fork (do { turns 20; note "turns" })
  fiber <- e.fork (e.ensuring (do { pause (); note "slept" }) (hang ()))
  e.interrupt fiber
  e.join busy
}
effect fn yieldsFirst -> Unit with Console, Clock = do {
  fiber <- e.fork (e.scoped (e.acquireRelease (succeed ()) (\_: Unit -> do { turns 20; note "turns" })))
  pause ()
  note "slept"
  e.join fiber
}
pub let tests: t.Test = t.suite "scope" [
  t.test "nested-success" (ended (nested (e.succeed ()))),
  t.test "nested-failure" (ended (nested (e.fail "no"))),
  t.test "nested-cancel" (cancelled (nested (hang ()))),
  t.test "bracket-success" (ended (held (e.succeed ()))),
  t.test "bracket-failure" (ended (held (e.fail "no"))),
  t.test "bracket-cancel" (cancelled (held (hang ()))),
  t.test "siblings" (waiting ()),
  t.test "sleep-in-cleanup" (sleepsLast ()),
  t.test "yield-in-cleanup" (yieldsFirst ())
]
"#,
    )
    .unwrap();
    let output = compare(&package, directory, &[], 0);
    let nested = "inner\nouter\nchild\nresource\n";
    let held = "release\nresource\n";
    let mut expected = String::new();
    for (name, order, exit) in [
        ("nested-success", nested, "FiberSucceeded ()"),
        ("nested-failure", nested, "FiberFailed no"),
        ("nested-cancel", nested, "FiberCancelled"),
        ("bracket-success", held, "FiberSucceeded ()"),
        ("bracket-failure", held, "FiberFailed no"),
        ("bracket-cancel", held, "FiberCancelled"),
        ("siblings", "", "FiberCancelled"),
        ("sleep-in-cleanup", "turns\n", "slept"),
        ("yield-in-cleanup", "turns\n", "slept"),
    ] {
        expected += &format!("basic::scope::{name} stdout:\n{order}{exit}\n");
    }
    assert_eq!(String::from_utf8(output.stderr).unwrap(), expected);
}

#[test]
fn redirected_test_reports_keep_plain_text_in_discovery_order() {
    let temp = tempfile::tempdir().unwrap();
    let directory = temp.path();
    let package = package(directory);
    fs::remove_file(package.join("tests/second.ssrg")).unwrap();
    fs::write(
        package.join("tests/basic.ssrg"),
        r#"import * as t from "std/test"
import * as effects from "std/effect"
import * as console from "std/console"
effect fn say text:String = do {
  println text |> effects.mapError (\_:ConsoleError -> t.ExplicitTestFailure "console")
  console.errorLine "\u{9B}31merr\u{9B}0m" |> effects.mapError (\_:ConsoleError -> t.ExplicitTestFailure "console")
}
pub let tests:t.Test = t.suite "root" [
  t.test "z" (t.fail "\u{1B}[31mfirst\u{1B}[0m"),
  t.test "\u{9B}31ma\u{9B}0m" (say "\u{1B}[32mmiddle\u{1B}[0m"),
  t.test "b" (t.fail "\u{1B}]8;;https://example.org\u{1B}\\最後\u{1B}]8;;\u{7}\n[31m")
]
"#,
    )
    .unwrap();
    let output = compare(&package, directory, &["--jobs", "3"], 1);
    assert_eq!(
        output.stdout,
        b"FAIL basic::root::z\nPASS basic::root::a\nFAIL basic::root::b\n1 passed; 2 failed; 0 skipped\n"
    );
    assert_eq!(
        output.stderr,
        "basic::root::z: first\nbasic::root::a stdout:\nmiddle\nbasic::root::a stderr:\nerr\nbasic::root::b: 最後\n[31m\n".as_bytes()
    );
}

#[test]
fn redirected_test_reports_keep_non_ansi_characters_and_select_by_original_name() {
    let temp = tempfile::tempdir().unwrap();
    let directory = temp.path();
    let package = package(directory);
    fs::remove_file(package.join("tests/second.ssrg")).unwrap();
    fs::write(
        package.join("tests/basic.ssrg"),
        r#"import * as t from "std/test"
pub let tests:t.Test = t.skip "\u{9B}33mlater\u{9B}0m" (t.test "a\u{85}b\u{9B}0m" (t.fail "never"))
"#,
    )
    .unwrap();
    let output = compare(
        &package,
        directory,
        &["--exact", "basic::a\u{85}b\u{9b}0m"],
        0,
    );
    assert_eq!(
        output.stdout,
        "SKIP basic::a\u{85}b -- later\n0 passed; 0 failed; 1 skipped\n".as_bytes()
    );
    assert!(output.stderr.is_empty());
}
