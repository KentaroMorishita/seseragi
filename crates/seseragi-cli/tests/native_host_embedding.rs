//! `build --target native --emit embedding` (spec 11.14): a Rust host calls
//! the functions that `run.exports` selects.

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn seseragi(directory: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(arguments)
        .current_dir(directory)
        .output()
        .unwrap()
}

fn package(root: &Path, name: &str, exports: &str, source: &str) {
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("seseragi.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n\n[run]\nentry = \"api\"\nexports = {exports}\n"),
    )
    .unwrap();
    fs::write(root.join("src/api.ssrg"), source).unwrap();
    let locked = seseragi(root, &["lock", "update", "."]);
    assert!(locked.status.success(), "{locked:?}");
}

fn embed(root: &Path, destination: &Path) -> Output {
    seseragi(
        root,
        &[
            "build",
            ".",
            "--target",
            "native",
            "--emit",
            "embedding",
            "--out-dir",
            destination.to_str().unwrap(),
        ],
    )
}

const API: &str = r#"import { Clock, sleep } from "std/clock"
import { Console, ConsoleError, println } from "std/console"
import { Random, nextInt } from "std/random"
import { Bytes } from "std/bytes"
import * as effects from "std/effect"
import * as time from "std/time"

let prefix: String = "hello, "

pub fn greet name: String -> String = `${prefix}${name}`
pub fn total values: Array<Int> -> Int = sum values
pub fn echo flag: Bool -> size: Float -> data: Bytes -> Array<Bytes> =
  if flag then [data] else []
pub fn half value: Float -> Float = value / 2.0
pub fn ready -> Bool = True
pub fn same<A> value: A -> A where Show<A> = value
pub fn loop self: Int -> Int = self
pub fn divide left: Int -> right: Int -> Int = left / right
pub fn deep n: Int -> Int = if n == 0 then 0 else 1 + deep (n - 1)

pub effect fn check value: Int -> Int fails String =
  if value < 0 then effects.fail "negative" else effects.succeed value

pub effect fn pause milliseconds: Int -> Unit with Clock fails String = do {
  duration <- time.milliseconds milliseconds |> effects.fromEither |> effects.mapError (\_ -> "duration")
  sleep duration
}

pub effect fn say line: String -> Unit with Console fails String =
  println line |> effects.mapError (\_ -> "console")

pub effect fn draw -> Int with Random = nextInt ()
"#;

const EXPORTS: &str = r#"["greet", "total", "echo", "half", "ready", "sameText=same<String>", "loop", "divide", "deep", "check", "pause", "say", "draw"]"#;

const HOST: &str = r##"use seseragi_fixture_api as api;
use seseragi_fixture_other as other;
use std::{future::Future, pin::pin, sync::Arc, task::{Context, Poll, Wake, Waker}, thread, time::{Duration, Instant}};

struct Unpark(thread::Thread);
impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}
fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut Context::from_waker(&waker)) {
            Poll::Ready(value) => return value,
            Poll::Pending => thread::park(),
        }
    }
}

fn main() {
    use api::HostOutcome::{Cancelled, Defect, Failure, Success};
    let runtime = api::create().unwrap();
    let second = api::create().unwrap();
    let call = runtime.invoke();
    assert_eq!(call.greet("host".into()).wait(), Ok(Success("hello, host".into())));
    assert_eq!(block_on(second.invoke().total(vec![1, 2, 3])), Ok(Success(6)));
    assert_eq!(call.echo(true, 1.0, vec![0, 255]).wait(), Ok(Success(vec![vec![0, 255]])));
    assert_eq!(call.half(1.0).wait(), Ok(Success(0.5)));
    assert_eq!(call.ready().wait(), Ok(Success(true)));
    assert_eq!(call.sameText("text".into()).wait(), Ok(Success("text".into())));
    assert_eq!(call.r#loop(4).wait(), Ok(Success(4)));
    assert_eq!(call.check(3).wait(), Ok(Success(3)));
    assert_eq!(call.check(-3).wait(), Ok(Failure("negative".into())));
    assert!(matches!(call.draw().wait(), Ok(Success(_))));
    assert_eq!(call.say("from the program".into()).wait(), Ok(Success(())));
    let refused = call.total(vec![0, i64::MAX]).wait().unwrap_err();
    assert_eq!(refused.to_string(), "values[1]: 9223372036854775807 is outside the range of Int");
    for defect in [call.divide(1, 0).wait(), call.deep(100_000_000).wait()] {
        assert!(matches!(defect, Ok(Defect(_))), "{defect:?}");
    }

    let started = Instant::now();
    let pauses = [runtime.invoke().pause(300), runtime.invoke().pause(300), second.invoke().pause(300)];
    for pause in pauses {
        assert_eq!(pause.wait(), Ok(Success(())));
    }
    assert!(started.elapsed() >= Duration::from_millis(300));
    let long = call.pause(600_000);
    long.canceller().cancel();
    assert_eq!(long.wait(), Ok(Cancelled));

    let long = call.pause(600_000);
    runtime.close().wait().unwrap();
    assert_eq!(long.wait(), Ok(Cancelled));
    assert_eq!(call.ready().wait(), Err(api::HostInvokeError::Closed));
    let again = api::create().unwrap();
    assert_eq!(again.invoke().greet("again".into()).wait(), Ok(Success("hello, again".into())));

    let other = other::create().unwrap();
    assert_eq!(other.invoke().one().wait(), Ok(other::HostOutcome::Success(1)));
    assert_eq!(api::SESERAGI_VERSION, other::SESERAGI_VERSION);
    println!("done");
}
"##;

#[test]
fn a_rust_host_calls_the_exported_functions_of_two_packages() {
    let directory = tempfile::tempdir().unwrap();
    let host = directory.path().join("host");
    package(&directory.path().join("api"), "fixture/api", EXPORTS, API);
    package(
        &directory.path().join("other"),
        "fixture/other",
        r#"["one"]"#,
        "pub fn one -> Int = 1\n",
    );
    // Both crates lie in the host's workspace, so Cargo makes them members.
    for name in ["api", "other"] {
        let built = embed(
            &directory.path().join(name),
            &host.join("generated").join(name),
        );
        assert!(built.status.success(), "{built:?}");
    }
    fs::create_dir_all(host.join("src")).unwrap();
    fs::write(
        host.join("Cargo.toml"),
        "[package]\nname = \"host\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[dependencies]\nseseragi-fixture-api = { path = \"generated/api\" }\nseseragi-fixture-other = { path = \"generated/other\" }\n\n[workspace]\n\n[profile.dev]\ndebug = false\nincremental = false\n",
    )
    .unwrap();
    fs::write(host.join("src/main.rs"), HOST).unwrap();
    let run = Command::new(env!("CARGO"))
        .args(["run", "--quiet", "--offline"])
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("RUSTFLAGS")
        .current_dir(&host)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{text}");
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "from the program\ndone\n"
    );
    // The generated crates compile without warnings, and a defect is not
    // printed.
    assert_eq!(text, "");
}

#[test]
fn what_a_rust_host_cannot_have_is_refused_and_writes_nothing() {
    for (exports, source, code, message) in [
        (
            r#"["first"]"#,
            "pub fn first pair: (Int, Int) -> Int = 1\n",
            "SES-F0104",
            "a Rust host cannot call `first`",
        ),
        (
            r#"["find"]"#,
            "pub fn find value: Int -> Maybe<Int> = Just value\n",
            "SES-F0104",
            "the type `std/prelude::Maybe` cannot cross the boundary",
        ),
        (
            r#"["keep"]"#,
            "pub fn keep<A> value: A -> A = value\n",
            "SES-F0104",
            "it is generic",
        ),
        (
            r#"["read"]"#,
            "import * as effects from \"std/effect\"\n\npub effect fn read -> Unit with Stdin fails String = do {\n  _ <- readLine () |> mapError (\\_ -> \"stdin\")\n  effects.succeed ()\n}\n",
            "SES-K0203",
            "a native Host Embedding cannot provide `std/prelude::Stdin`",
        ),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("package");
        package(&root, "fixture/refused", exports, source);
        let destination = directory.path().join("out");
        let refused = embed(&root, &destination);
        let error = String::from_utf8_lossy(&refused.stderr);
        assert_eq!(refused.status.code(), Some(2), "{error}");
        assert!(error.contains(code), "{error}");
        assert!(error.contains(message), "{error}");
        assert!(!destination.exists());
    }
}

#[test]
fn the_native_target_has_no_other_host_output() {
    let directory = tempfile::tempdir().unwrap();
    package(
        directory.path(),
        "fixture/options",
        r#"["one"]"#,
        "pub fn one -> Int = 1\n",
    );
    for (options, message) in [
        (
            &["--emit", "declarations"][..],
            "the native target supports only --emit embedding",
        ),
        (
            &["--emit", "embedding", "--host-target", "workers"][..],
            "--host-target is not supported by the native target",
        ),
    ] {
        let refused = seseragi(
            directory.path(),
            &[&["build", ".", "--target", "native"][..], options].concat(),
        );
        let error = String::from_utf8_lossy(&refused.stderr);
        assert_eq!(refused.status.code(), Some(2), "{error}");
        assert!(error.contains(message), "{error}");
    }
}
