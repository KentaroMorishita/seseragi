//! A native program calls `foreign` functions through the package's Rust
//! bridge (spec 7.16).
#[path = "../../test-support/native_cache.rs"]
mod native_cache;

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[allow(dead_code)]
#[path = "support/generic_impl_process.rs"]
mod process;
use process::{bounded, successful};

const FIXTURE: &str = "examples/spec/fixtures/rust-foreign-bridges/text-tools";
const HANDLES: &str = "examples/spec/fixtures/rust-foreign-bridges/counters";
const CALLBACKS: &str = "examples/spec/fixtures/rust-foreign-bridges/callbacks";
const REGISTRATIONS: &str = "examples/spec/fixtures/rust-foreign-bridges/registrations";

fn cli() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_seseragi"));
    native_cache::configure(&mut command);
    command
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn fixture(root: &Path) -> PathBuf {
    fixture_of(root, FIXTURE)
}

fn fixture_of(root: &Path, fixture: &str) -> PathBuf {
    let package = root.join("app");
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(fixture),
        &package,
    );
    package
}

fn edit(path: &Path, from: &str, to: &str) {
    let text = fs::read_to_string(path).unwrap();
    assert!(text.contains(from), "{}: {from}", path.display());
    fs::write(path, text.replacen(from, to, 1)).unwrap();
}

fn lock(package: &Path) {
    successful(bounded(
        cli().args(["lock", "update"]).arg(package),
        package,
    ));
}

fn build(package: &Path) -> std::process::Output {
    bounded(
        cli()
            .args(["build", "--target", "native"])
            .arg(package)
            .arg("--out-dir")
            .arg(package.join("out")),
        package,
    )
}

fn program(package: &Path) -> PathBuf {
    package.join("out").join(if cfg!(windows) {
        "program.exe"
    } else {
        "program"
    })
}

fn refused(package: &Path) -> String {
    lock(package);
    let result = build(package);
    assert!(!result.status.success(), "{result:?}");
    String::from_utf8_lossy(&result.stderr).into_owned()
}

#[test]
fn foreign_functions_run_through_the_native_bridge() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

// Blocks of several modules can name one bridge; it registers the functions
// of all of them, and each block's check accepts the others' functions.
#[test]
fn blocks_of_several_modules_share_one_bridge() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    fs::write(
        package.join("src/extra.ssrg"),
        "pub foreign \"typescript\" from \"./host.mjs\" {\n  pure fn shout text: String -> String\n}\n",
    )
    .unwrap();
    edit(
        &package.join("src/main.ssrg"),
        "import * as effects from \"std/effect\"\n",
        "import * as effects from \"std/effect\"\nimport * as extra from \"./extra\"\n",
    );
    edit(
        &package.join("src/main.ssrg"),
        "  println (describe missing)\n",
        "  println (describe missing)\n  println (extra.shout \"shared\")\n",
    );
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap() + "SHARED!\n"
    );
}

// The bridge stands in for the TypeScript host, so both targets print the
// same lines, including the task failure's `Js.Error`.
#[test]
fn the_typescript_target_prints_what_the_native_bridge_prints() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    lock(&package);
    let run = successful(bounded(cli().arg("run").arg(&package), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

#[test]
fn a_bridge_without_a_used_function_stops_before_main() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    edit(
        &package.join("native/src/lib.rs"),
        ".one_shot(\"greeting\",",
        ".one_shot(\"unused\",",
    );
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert_eq!(run.status.code(), Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("fixture/native-foreign-bridge")
            && stderr.contains("foreign \"./host.mjs\"")
            && stderr.contains("operation greeting has no handler"),
        "{stderr}"
    );
}

#[test]
fn a_specifier_without_a_bridge_is_refused_at_the_used_declaration() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    edit(
        &package.join("seseragi.toml"),
        "\"./host.mjs\" = \"host\"",
        "\"./other.mjs\" = \"host\"",
    );
    let stderr = refused(&package);
    assert!(
        stderr.contains("foreign member `add` from \"./host.mjs\" has no native bridge"),
        "{stderr}"
    );
    assert!(stderr.contains("main.ssrg"), "{stderr}");
}

// A tuple crosses the TypeScript boundary (spec 7.7) but not a native bridge
// (7.16). A type that crosses neither is refused earlier, with `SES-F0001`.
#[test]
fn a_type_that_does_not_cross_a_bridge_is_refused_at_its_declaration() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    edit(
        &package.join("src/main.ssrg"),
        "pure fn greeting -> String",
        "pure fn greeting -> (String, Int)",
    );
    edit(
        &package.join("src/main.ssrg"),
        "println (greeting ())",
        "println (show (greeting ()))",
    );
    let stderr = refused(&package);
    assert!(
        stderr.contains("foreign member `greeting` from \"./host.mjs\" uses a type that does not cross a native bridge yet"),
        "{stderr}"
    );
}

// A type parameter does not cross a bridge either, though the function is a
// top-level one.
#[test]
fn a_generic_function_is_refused_for_its_type() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    edit(
        &package.join("src/main.ssrg"),
        "pure fn greeting -> String",
        "pure fn greeting<T> value: T -> T",
    );
    edit(
        &package.join("src/main.ssrg"),
        "println (greeting ())",
        "println (greeting \"generic\")",
    );
    let stderr = refused(&package);
    assert!(
        stderr.contains("foreign member `greeting` from \"./host.mjs\" uses a type that does not cross a native bridge yet"),
        "{stderr}"
    );
}

#[test]
fn a_bridge_crate_change_makes_the_lock_stale() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    lock(&package);
    let locked = fs::read_to_string(package.join("seseragi.lock")).unwrap();
    // Cargo's output in the crate directory is not package content.
    let target = package.join("native/target");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("leftover"), "build output").unwrap();
    lock(&package);
    assert_eq!(
        fs::read_to_string(package.join("seseragi.lock")).unwrap(),
        locked
    );
    let library = package.join("native/src/lib.rs");
    let text = fs::read_to_string(&library).unwrap() + "\n// changed after locking\n";
    fs::write(&library, text).unwrap();
    let result = build(&package);
    assert!(!result.status.success(), "{result:?}");
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("SES-K0102"), "{stderr}");
}

// Objects of an opaque type cross the bridge as handles: the constructor
// makes one, and methods and properties take it as their receiver.
#[test]
fn host_objects_cross_the_native_bridge_as_handles() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_of(scratch.path(), HANDLES);
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

#[test]
fn the_typescript_target_keeps_the_same_host_objects() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_of(scratch.path(), HANDLES);
    lock(&package);
    let run = successful(bounded(cli().arg("run").arg(&package), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

// When the program no longer refers to a host object, its handle goes back
// to the bridge, which can then free what the object holds.
#[test]
fn a_host_object_the_program_drops_is_handed_back_to_its_bridge() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_of(scratch.path(), HANDLES);
    let library = package.join("native/src/lib.rs");
    edit(
        &library,
        "use std::sync::Mutex;\n",
        "use std::sync::Mutex;\nuse std::sync::atomic::{AtomicI64, Ordering};\n\nstatic LIVE: AtomicI64 = AtomicI64::new(0);\n\nimpl Drop for Counter {\n    fn drop(&mut self) {\n        LIVE.fetch_sub(1, Ordering::SeqCst);\n    }\n}\n",
    );
    edit(
        &library,
        "    fn new(name: String, start: i64) -> Self {\n",
        "    fn new(name: String, start: i64) -> Self {\n        LIVE.fetch_add(1, Ordering::SeqCst);\n",
    );
    edit(
        &library,
        "        .one_shot(\"increment\",",
        "        .one_shot(\"live\", |_, _| done(Value::Int(LIVE.load(Ordering::SeqCst))))\n        .one_shot(\"increment\",",
    );
    edit(
        &package.join("src/main.ssrg"),
        "  pure fn names counters: Array<Counter> -> String\n",
        "  pure fn names counters: Array<Counter> -> String\n  pure fn live -> Int\n",
    );
    edit(
        &package.join("src/main.ssrg"),
        "    Right line -> println line\n  }\n",
        "    Right line -> println line\n  }\n  println (show (live ()))\n",
    );
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "15 1 16 second first,second\n0\n"
    );
}

// A handle goes back only to the bridge that made it, so another bridge's
// function cannot take an opaque type of this block.
#[test]
fn an_opaque_type_of_another_bridge_is_refused_at_the_declaration() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_of(scratch.path(), HANDLES);
    fs::write(
        package.join("src/other.mjs"),
        "export const describe = (counter) => counter.name\n",
    )
    .unwrap();
    edit(
        &package.join("src/main.ssrg"),
        "effect fn exercise",
        "foreign \"typescript\" from \"./other.mjs\" {\n  pure fn describe counter: Counter -> String\n}\n\neffect fn exercise",
    );
    edit(
        &package.join("src/main.ssrg"),
        "${counterName second}",
        "${describe second}",
    );
    edit(
        &package.join("seseragi.toml"),
        "\"./host.mjs\" = \"host\"",
        "\"./host.mjs\" = \"host\"\n\"./other.mjs\" = \"other\"",
    );
    let library = package.join("native/src/lib.rs");
    let text = fs::read_to_string(&library).unwrap()
        + "\npub fn other() -> Provider {\n    Provider::new()\n}\n";
    fs::write(&library, text).unwrap();
    let stderr = refused(&package);
    assert!(
        stderr.contains("foreign member `describe` from \"./other.mjs\" uses a type that does not cross a native bridge yet"),
        "{stderr}"
    );
}

fn run_native(package: &Path) -> String {
    lock(package);
    successful(build(package));
    let run = successful(bounded(&mut Command::new(program(package)), package));
    String::from_utf8_lossy(&run.stdout).into_owned()
}

// A pure function takes the program's functions as callbacks, which the
// bridge calls before it returns, also with a callback that calls the host
// again and with several callbacks in one call.
#[test]
fn callbacks_run_through_the_native_bridge() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_of(scratch.path(), CALLBACKS);
    assert_eq!(
        run_native(&package),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

#[test]
fn the_typescript_target_calls_the_same_callbacks() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_of(scratch.path(), CALLBACKS);
    lock(&package);
    let run = successful(bounded(cli().arg("run").arg(&package), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

// The program lends a callback only until the call returns; the bridge's
// later invocation is aborted without running the program's function.
#[test]
fn a_callback_kept_past_its_call_does_not_run() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_of(scratch.path(), CALLBACKS);
    edit(
        &package.join("src/main.ssrg"),
        "  println (mapWords (\\word -> shout word) \"nested host calls\")\n",
        "  println (mapWords (\\word -> shout word) \"nested host calls\")\n  println (later ())\n",
    );
    let expected = fs::read_to_string(package.join("expected.stdout"))
        .unwrap()
        .replacen("CALLS!\n", "CALLS!\naborted\n", 1);
    assert_eq!(run_native(&package), expected);
}

// Only the calling thread runs a callback, as the host would before it
// returns; an invocation from another thread is aborted.
#[test]
fn a_callback_from_another_thread_does_not_run() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_of(scratch.path(), CALLBACKS);
    edit(
        &package.join("src/main.ssrg"),
        "  println (both",
        "  println (fromThread (\\text -> shout text))\n  println (both",
    );
    let expected = fs::read_to_string(package.join("expected.stdout"))
        .unwrap()
        .replacen("14\n", "14\naborted\n", 1);
    assert_eq!(run_native(&package), expected);
}

// A task function's bridge calls the callback on its worker thread; the
// program runs it on its own thread, and a defect there is the task's.
#[test]
fn a_defect_in_a_task_callback_is_the_defect_of_the_task() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_of(scratch.path(), CALLBACKS);
    edit(
        &package.join("src/main.ssrg"),
        "mapTask (\\word -> shout word)",
        "mapTask (\\word -> show (9007199254740991 + 1))",
    );
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert_eq!(run.status.code(), Some(70), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("Int overflow"), "{stderr}");
}

// A defect in a callback is the defect of its call, not the bridge's error
// about the aborted invocation.
#[test]
fn a_defect_in_a_callback_is_the_defect_of_its_call() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_of(scratch.path(), CALLBACKS);
    edit(
        &package.join("src/main.ssrg"),
        "  println (both",
        "  println (show (fold (\\total -> \\value -> total + value) 9007199254740991 [1]))\n  println (both",
    );
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert_eq!(run.status.code(), Some(70), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("Int overflow"), "{stderr}");
    assert!(!stderr.contains("a callback was aborted"), "{stderr}");
}

// The host keeps callbacks until a task completes or until the program
// releases a registration, also when a cancellation ends the registering
// call before the host answered it.
#[test]
fn kept_callbacks_run_through_the_native_bridge() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_of(scratch.path(), REGISTRATIONS);
    assert_eq!(
        run_native(&package),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

#[test]
fn the_typescript_target_keeps_the_same_callbacks() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_of(scratch.path(), REGISTRATIONS);
    lock(&package);
    let run = successful(bounded(cli().arg("run").arg(&package), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

// A defect in a `retained` callback ends only the host's invocation: the
// host answers "closed" for it on both targets, and the program goes on.
#[test]
fn a_defect_in_a_retained_callback_goes_to_the_host() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_of(scratch.path(), REGISTRATIONS);
    edit(
        &package.join("src/main.ssrg"),
        "`first(${text})`",
        "show (9007199254740991 + 1)",
    );
    let expected = fs::read_to_string(package.join("expected.stdout"))
        .unwrap()
        .replace("first(1)", "closed")
        .replace("first(2)", "closed");
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(String::from_utf8_lossy(&run.stdout), expected);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("Int overflow"), "{stderr}");
    let run = successful(bounded(cli().arg("run").arg(&package), &package));
    assert_eq!(String::from_utf8_lossy(&run.stdout), expected);
}

// The program needs the release operation even when it never runs the
// release Task: a cancelled registration is released with it.
#[test]
fn a_bridge_without_the_release_operation_stops_the_program() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_of(scratch.path(), REGISTRATIONS);
    edit(
        &package.join("native/src/lib.rs"),
        ".one_shot(\"offSlowly\", release)",
        "",
    );
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert_eq!(run.status.code(), Some(2), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("offSlowly"), "{stderr}");
}

// The program never got the registration, so nothing in it can handle the
// failure: the cleanup of the cancelled call ends the program.
#[test]
fn a_failed_release_after_a_cancelled_registration_is_a_defect() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_of(scratch.path(), REGISTRATIONS);
    edit(
        &package.join("src/main.ssrg"),
        "release onSlowly function \"off\"",
        "release onSlowly function \"offBroken\"",
    );
    edit(
        &package.join("src/host.mjs"),
        "const offs = []",
        "export const offBroken = () => {\n  throw new Error(\"off failed\")\n}\nconst offs = []",
    );
    edit(
        &package.join("native/src/lib.rs"),
        ".one_shot(\"offSlowly\", release)",
        ".one_shot(\"offSlowly\", |_, _| Completion::Done(Ok(Outcome::Failure(Value::String(\"off failed\".into())))))",
    );
    lock(&package);
    successful(build(&package));
    for run in [
        bounded(&mut Command::new(program(&package)), &package),
        bounded(cli().arg("run").arg(&package), &package),
    ] {
        assert_eq!(run.status.code(), Some(70), "{run:?}");
        let stdout = String::from_utf8_lossy(&run.stdout);
        assert!(stdout.ends_with("refused\n"), "{stdout}");
    }
}

// A defect in another callback of the registering call keeps the
// registration from the program, so the call releases it before it ends.
#[test]
fn a_defect_while_registering_releases_the_registration() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_of(scratch.path(), REGISTRATIONS);
    let main = package.join("src/main.ssrg");
    edit(&main, "`now(${text})`", "show (9007199254740991 + 1)");
    edit(
        &main,
        "  mixed <- host $ onMixed",
        "  mixed <- effects.ensuring (reportCount ()) $ host $ onMixed",
    );
    edit(
        &main,
        "pub effect fn main",
        "effect fn reportCount -> Unit with Console = do {\n  left <- count () |> effects.recover (\\_ -> effects.succeed 99)\n  println `left ${left}` |> effects.recover (\\_ -> effects.succeed ())\n}\n\npub effect fn main",
    );
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert_eq!(run.status.code(), Some(70), "{run:?}");
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(stdout.ends_with("scoped(4)\nleft 0\n"), "{stdout}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("Int overflow"), "{stderr}");
}
