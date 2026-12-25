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
    package_with(root, name, exports, source, "");
}

/// `dependencies` ends the manifest.
fn package_with(root: &Path, name: &str, exports: &str, source: &str, dependencies: &str) {
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("seseragi.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n\n[run]\nentry = \"api\"\nexports = {exports}\n{dependencies}"),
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

/// Builds and runs a host with these dependencies, without the network.
fn run_host(host: &Path, dependencies: &str, manifest_end: &str, source: &str) -> Output {
    fs::create_dir_all(host.join("src")).unwrap();
    fs::write(
        host.join("Cargo.toml"),
        format!("[package]\nname = \"host\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[dependencies]\n{dependencies}\n[workspace]\n\n[profile.dev]\ndebug = false\nincremental = false\n{manifest_end}"),
    )
    .unwrap();
    fs::write(host.join("src/main.rs"), source).unwrap();
    Command::new(env!("CARGO"))
        .args(["run", "--quiet", "--offline"])
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("RUSTFLAGS")
        .current_dir(host)
        .output()
        .unwrap()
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
    let run = run_host(
        &host,
        "seseragi-fixture_api = { path = \"generated/api\" }\nseseragi-fixture_other = { path = \"generated/other\" }\n",
        "",
        HOST,
    );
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

const WEB: &str = r#"import * as http from "std/http"
import * as ws from "std/websocket"
import * as effects from "std/effect"
import * as streams from "std/stream"
import * as text from "std/text"
import * as arrays from "std/array"
import * as sqlite from "sqlite"
import { Statement } from "sqlite"

pub effect fn fetch address: String -> String with httpClient: http.HttpClient fails String = do {
  url <- http.parseUrl address |> effects.fromEither |> effects.mapError show
  response <- http.sendEmpty (http.defaultBodyLimit ()) (http.request http.get url) |> effects.mapError show
  text.decodeUtf8 response.body |> effects.fromEither |> effects.mapError show
}

pub effect fn connect address: String -> Unit with webSocketClient: ws.WebSocketClient fails String = do {
  capacity <- streams.bufferCapacity 1 |> effects.fromEither |> effects.mapError show
  _ <- effects.scoped (ws.connect { url: address, protocols: [], receiveBuffer: capacity }) |> effects.mapError ws.errorMessage
  succeed ()
}

pub effect fn count name: String -> Int with sqlite: sqlite.Sqlite fails String =
  countIn name |> effects.mapError show

effect fn countIn name: String -> Int with sqlite: sqlite.Sqlite fails sqlite.Error = do {
  database <- sqlite.openMemory 1000
  _ <- sqlite.execute database (Statement { sql: "create table people (id integer, name text, active integer)", values: sqlite.emptyValues () })
  _ <- sqlite.execute database (Statement {
    sql: "insert into people (id, name, active) values (?, ?, ?)",
    values: [sqlite.intValue 1, sqlite.textValue name, sqlite.boolValue True]
  })
  found <- sqlite.query database (Statement { sql: "select id, name, active from people order by id", values: sqlite.emptyValues () }) (sqlite.string "name")
  sqlite.close database
  succeed $ arrays.length found.rows
}
"#;

const SECOND: &str = r#"import * as http from "std/http"
import * as effects from "std/effect"

pub effect fn status address: String -> Int with httpClient: http.HttpClient fails String = do {
  url <- http.parseUrl address |> effects.fromEither |> effects.mapError show
  response <- http.sendEmpty (http.defaultBodyLimit ()) (http.request http.get url) |> effects.mapError show
  succeed $ http.statusCode (http.responseStatus response)
}
"#;

const WEB_HOST: &str = r#"use std::{io::{Read, Write}, net::TcpListener, thread};

fn main() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    // The peers that https and wss reach do not speak TLS.
    let server = thread::spawn(move || {
        for _ in 0..5 {
            let (mut peer, _) = listener.accept().unwrap();
            let _ = peer.read(&mut [0; 4096]).unwrap();
            let _ = peer.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello");
        }
    });
    // A provider that does not start fails `create`, and the next one can work.
    std::env::set_var("REFUSE_SQLITE", "1");
    println!("{:?}", seseragi_fixture_web::create().err());
    std::env::remove_var("REFUSE_SQLITE");
    let web = seseragi_fixture_web::create().unwrap();
    let second = seseragi_fixture_second::create().unwrap();
    println!("{:?}", web.invoke().fetch(format!("http://{address}/")).wait());
    println!("{:?}", second.invoke().status(format!("http://{address}/")).wait());
    println!("{:?}", web.invoke().fetch(format!("https://{address}/")).wait());
    println!("{:?}", web.invoke().connect(format!("wss://{address}/")).wait());
    println!("{:?}", web.invoke().count("Ada".into()).wait());
    // The provider of the package serves one runtime at a time.
    println!("{:?}", seseragi_fixture_web::create().err());
    println!("{:?}", web.invoke().count("Bo".into()).wait());
    web.close().wait().unwrap();
    let again = seseragi_fixture_web::create().unwrap();
    println!("{:?}", again.invoke().count("Cy".into()).wait());
    again.close().wait().unwrap();
    // The toolchain's client serves several.
    let third = seseragi_fixture_second::create().unwrap();
    second.close().wait().unwrap();
    println!("{:?}", third.invoke().status(format!("http://{address}/")).wait());
    third.close().wait().unwrap();
    server.join().unwrap();
}
"#;

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to.join(entry.file_name()));
        } else {
            fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }
}

/// Two embeddings use the toolchain's client, and one a provider of a package.
#[test]
fn a_rust_host_runs_programs_with_provider_crates() {
    let directory = tempfile::tempdir().unwrap();
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    copy(
        &repository.join("examples/spec/packages/sqlite"),
        &directory.path().join("sqlite"),
    );
    copy(
        &repository.join(
            "examples/spec/fixtures/rust-provider-projects/memory-sqlite/vendor/memory-sqlite",
        ),
        &directory.path().join("memory-sqlite"),
    );
    let manifest = directory
        .path()
        .join("memory-sqlite/native/sqlite/Cargo.toml");
    let source = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        source.replacen(
            "[package]\n",
            "[package]\nlinks = \"memory-sqlite\"\nbuild = \"build.rs\"\n",
            1,
        ),
    )
    .unwrap();
    fs::write(manifest.with_file_name("build.rs"), "fn main() {}\n").unwrap();
    let library = manifest.with_file_name("src/lib.rs");
    let source = fs::read_to_string(&library).unwrap();
    let start = "pub fn sqlite_provider() -> Provider {\n";
    assert!(source.contains(start));
    fs::write(
        &library,
        source.replace(
            start,
            &format!("{start}    assert!(std::env::var_os(\"REFUSE_SQLITE\").is_none());\n"),
        ),
    )
    .unwrap();
    package_with(
        &directory.path().join("web"),
        "fixture/web",
        r#"["fetch", "connect", "count"]"#,
        WEB,
        SQLITE,
    );
    package(
        &directory.path().join("second"),
        "fixture/second",
        r#"["status"]"#,
        SECOND,
    );
    let host = directory.path().join("host");
    // A file of the last build that this one has no use for goes away, and
    // the host's own file stays.
    let crates = host.join("generated/web/crates");
    fs::create_dir_all(crates.join("old")).unwrap();
    let foreign = embed(&directory.path().join("web"), &host.join("generated/web"));
    assert_eq!(foreign.status.code(), Some(2), "{foreign:?}");
    assert!(!host.join("generated/web/Cargo.toml").exists());
    fs::write(crates.join(".seseragi-files"), "crates/old/build.rs\n").unwrap();
    fs::write(crates.join("old/build.rs"), "").unwrap();
    fs::write(crates.join("own.txt"), "").unwrap();
    for name in ["web", "second"] {
        let built = embed(
            &directory.path().join(name),
            &host.join("generated").join(name),
        );
        assert!(built.status.success(), "{built:?}");
        let warned = String::from_utf8_lossy(&built.stderr).contains("links = \"memory-sqlite\"");
        assert_eq!(warned, name == "web", "{built:?}");
    }
    assert!(!crates.join("old").exists());
    assert!(crates.join("own.txt").exists());
    // The toolchain's crates.io sources stand in for the network.
    let clients = repository.join("crates/seseragi-native-clients");
    tar::Archive::new(flate2::read::GzDecoder::new(
        fs::File::open(clients.join("vendor.tar.gz")).unwrap(),
    ))
    .unpack(host.join("crates-io"))
    .unwrap();
    copy(&clients.join("ring"), &host.join("ring"));
    fs::create_dir_all(host.join(".cargo")).unwrap();
    fs::write(
        host.join(".cargo/config.toml"),
        "[source.crates-io]\nreplace-with = \"local\"\n\n[source.local]\ndirectory = \"crates-io\"\n",
    )
    .unwrap();
    let run = run_host(
        &host,
        "seseragi-fixture_web = { path = \"generated/web\" }\nseseragi-fixture_second = { path = \"generated/second\" }\n",
        "\n[patch.crates-io]\nring = { path = \"ring\" }\n",
        WEB_HOST,
    );
    let text = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{text}");
    let output = String::from_utf8_lossy(&run.stdout);
    let lines = output.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 10, "{output}");
    assert!(lines[0].contains("panicked while registering"), "{output}");
    let lines = &lines[1..];
    assert_eq!(lines[0], "Ok(Success(\"hello\"))");
    assert_eq!(lines[1], "Ok(Success(200))");
    assert!(lines[2].contains("HttpTlsFailure"), "{output}");
    assert!(lines[3].starts_with("Ok(Failure("), "{output}");
    assert_eq!(lines[4], "Ok(Success(1))");
    assert!(
        lines[5].contains("serves one runtime at a time"),
        "{output}"
    );
    assert_eq!(
        lines[6..],
        ["Ok(Success(1))", "Ok(Success(1))", "Ok(Success(200))"]
    );
    // The provider of the package served the database, not the built-in one.
    assert!(text.contains("sqlite-provider: close"), "{text}");
}

/// The SQLite package and a provider for it, next to the program.
const SQLITE: &str = "\n[dependencies]\nsqlite = { package = \"seseragi/sqlite\", path = \"../sqlite\" }\nmemory = { package = \"acceptance/memory-sqlite\", path = \"../memory-sqlite\" }\n\n[providers]\n\"seseragi/sqlite::Sqlite\" = \"acceptance/memory-sqlite#sqlite\"\n";

const BRIDGED: &str = r#"import * as effects from "std/effect"

foreign "typescript" from "./host.mjs" {
  opaque type Registration
  pure fn shout text: String -> String
  task fn on listener: retained (String -> String) -> Registration
  task fn off registration: Registration -> Unit = release on function "off"
  task fn emit text: String -> String
}

let prefix: String = "heard "

pub fn loud text: String -> String = shout text
pub effect fn listen -> Unit fails String = do {
  _ <- on (\text -> prefix + text) |> effects.mapError show
  succeed ()
}
pub effect fn say text: String -> String fails String =
  emit text |> effects.mapError show
"#;

const BRIDGE: &str = r#"use seseragi_provider_abi::{
    Call, Callback, Completion, HandleToken, Outcome, Provider, Reply, Value,
};
use std::sync::Mutex;

// It outlives the runtime whose program lent it.
static LISTENER: Mutex<Option<Callback>> = Mutex::new(None);

fn done(value: Value) -> Completion {
    Completion::Done(Ok(Outcome::Success(value)))
}

fn text(input: &Value) -> String {
    match input {
        Value::Array(arguments) => match &arguments[0] {
            Value::String(text) => text.clone(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

pub fn host() -> Provider {
    Provider::new()
        .one_shot("shout", |input, _: Call| done(Value::String(text(&input).to_uppercase())))
        .one_shot("on", |_, call: Call| {
            *LISTENER.lock().unwrap() = call.callback();
            done(Value::Handle(HandleToken::new(())))
        })
        .one_shot("off", |_, _: Call| done(Value::Unit))
        .one_shot("emit", |input, _: Call| {
            let listener = LISTENER.lock().unwrap().clone();
            let input = Value::Array(vec![
                Value::Int(0),
                Value::Array(vec![Value::String(text(&input))]),
            ]);
            done(match listener.map(|listener| listener.invoke(input).reply()) {
                Some(Reply::Value(answer)) => answer,
                Some(_) => Value::String("closed".into()),
                None => Value::String("nobody".into()),
            })
        })
}
"#;

const BRIDGED_HOST: &str = r#"fn main() {
    let first = seseragi_fixture_bridged::create().unwrap();
    println!("{:?}", first.invoke().loud("hi".into()).wait());
    println!("{:?}", first.invoke().say("1".into()).wait());
    println!("{:?}", first.invoke().listen().wait());
    // No invocation runs while the bridge calls back into this one's listener.
    println!("{:?}", first.invoke().say("2".into()).wait());
    println!("{:?}", seseragi_fixture_bridged::create().err());
    first.close().wait().unwrap();
    // The program never released the listener; closing the runtime closed it.
    let second = seseragi_fixture_bridged::create().unwrap();
    println!("{:?}", second.invoke().say("3".into()).wait());
    second.close().wait().unwrap();
}
"#;

/// Writes a package with the bridge crate `bridge` for `./host.mjs`.
fn bridged(root: &Path, exports: &str, source: &str) {
    fs::create_dir_all(root.join("native/src")).unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("native/Cargo.toml"),
        "[package]\nname = \"bridge\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[dependencies]\nseseragi-provider-abi = \"1\"\n",
    )
    .unwrap();
    fs::write(root.join("native/src/lib.rs"), BRIDGE).unwrap();
    fs::write(
        root.join("src/host.mjs"),
        "export const shout = (text) => text\nexport const on = () => 0\nexport const off = () => {}\nexport const emit = (text) => text\n",
    )
    .unwrap();
    fs::write(
        root.join("package.json"),
        "{ \"name\": \"bridged\", \"private\": true, \"type\": \"module\" }\n",
    )
    .unwrap();
    fs::write(
        root.join("bun.lock"),
        "{\n  \"lockfileVersion\": 1,\n  \"packages\": {}\n}\n",
    )
    .unwrap();
    package_with(
        root,
        "fixture/bridged",
        exports,
        source,
        "\n[foreign.typescript]\nresolver = \"node\"\nmanifest = \"package.json\"\nlockfile = \"bun.lock\"\n\n[foreign.native]\ncrate = \"native\"\n\n[foreign.native.modules]\n\"./host.mjs\" = \"host\"\n",
    );
}

#[test]
fn a_rust_host_runs_programs_with_foreign_bridges() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("package");
    let host = directory.path().join("host");
    bridged(&root, r#"["loud", "listen", "say"]"#, BRIDGED);
    let built = embed(&root, &host.join("generated"));
    assert!(built.status.success(), "{built:?}");
    let run = run_host(
        &host,
        "seseragi-fixture_bridged = { path = \"generated\" }\n",
        "",
        BRIDGED_HOST,
    );
    let text = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{text}");
    let output = String::from_utf8_lossy(&run.stdout);
    let lines = output.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 6, "{output}");
    assert_eq!(
        lines[..4],
        [
            "Ok(Success(\"HI\"))",
            "Ok(Success(\"nobody\"))",
            "Ok(Success(()))",
            "Ok(Success(\"heard 2\"))",
        ]
    );
    assert!(
        lines[4].contains("serves one runtime at a time"),
        "{output}"
    );
    assert_eq!(lines[5], "Ok(Success(\"closed\"))");
}

/// Two packages can name their crates alike; one would replace the other.
#[test]
fn two_crates_with_one_name_are_refused() {
    let directory = tempfile::tempdir().unwrap();
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (from, to) in [
        ("examples/spec/packages/sqlite", "sqlite"),
        (
            "examples/spec/fixtures/rust-provider-projects/memory-sqlite/vendor/memory-sqlite",
            "memory-sqlite",
        ),
    ] {
        copy(&repository.join(from), &directory.path().join(to));
    }
    let provider = fs::read_to_string(
        directory
            .path()
            .join("memory-sqlite/native/sqlite/Cargo.toml"),
    )
    .unwrap();
    let name = provider
        .lines()
        .find_map(|line| line.strip_prefix("name = "))
        .unwrap()
        .trim_matches('"')
        .to_owned();
    let root = directory.path().join("package");
    bridged(&root, r#"["one"]"#, "pub fn one -> Int = 1\n");
    let bridge = root.join("native/Cargo.toml");
    let source = fs::read_to_string(&bridge).unwrap();
    fs::write(
        &bridge,
        source.replace("\"bridge\"", &format!("\"{name}\"")),
    )
    .unwrap();
    let manifest = fs::read_to_string(root.join("seseragi.toml")).unwrap();
    let dependencies = manifest.split_once("[\"one\"]\n").unwrap().1;
    package_with(
        &root,
        "fixture/bridged",
        r#"["loud", "open"]"#,
        "import * as effects from \"std/effect\"\nimport * as sqlite from \"sqlite\"\n\nforeign \"typescript\" from \"./host.mjs\" {\n  pure fn shout text: String -> String\n}\n\npub fn loud text: String -> String = shout text\npub effect fn open -> Unit with sqlite: sqlite.Sqlite fails String = do {\n  database <- sqlite.openMemory 1000 |> effects.mapError show\n  sqlite.close database |> effects.mapError show\n}\n",
        &format!("{dependencies}{SQLITE}"),
    );
    let destination = directory.path().join("out");
    let refused = embed(&root, &destination);
    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(!refused.status.success(), "{error}");
    assert!(
        error.contains("cannot use two Rust crates named"),
        "{error}"
    );
    assert!(!destination.exists());
}

#[test]
fn a_bridge_that_no_function_uses_is_not_written() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("package");
    bridged(
        &root,
        r#"["one"]"#,
        "foreign \"typescript\" from \"./host.mjs\" {\n  pure fn shout text: String -> String\n}\n\npub fn one -> Int = 1\n",
    );
    let destination = directory.path().join("out");
    let built = embed(&root, &destination);
    assert!(built.status.success(), "{built:?}");
    assert!(!destination.join("crates").exists());
}

const TYPES: &str = r#"import * as arrays from "std/array"

pub struct User { name: String, age: Int, self: Maybe<String> }
pub newtype UserId = Int
pub struct Result { value: String }

pub type Shape =
  | Dot
  | Circle Float
  | Box { width: Int, height: Int, label?: String }

pub type Tree<A> =
  | Leaf
  | Node { left: Tree<A>, value: A, right: Maybe<Tree<A>> }

pub struct Pair<A, B> { first: A, second: Array<B> }
pub struct Folder { name: String, folders: Array<Folder> }

// Names that the generated code uses too.
pub struct Entry<K, V> { key: K, value: V }
pub struct V { value: Int }
pub newtype Ok = Int
pub newtype Some = Int
pub type HostValue =
  | HostPath { v: V, ok: Ok, some?: Some }

pub type Refusal =
  | TooYoung User
  | Unknown UserId

pub fn older user: User -> User = User { ...user, age: user.age + 1 }

pub fn double shape: Shape -> Shape = match shape {
  Dot -> Dot
  Circle radius -> Circle (radius * 2.0)
  Box box -> Box ({ ...box, width: box.width * 2 })
}

pub fn grow tree: Tree<Int> -> Tree<Int> =
  Node ({ left: tree, value: 1, right: Just (Node ({ left: Leaf, value: 2, right: Nothing })) })

pub fn sizes pair: Pair<Char, UserId> -> (Char, Int) = (pair.first, arrays.length pair.second)

pub fn inside folder: Folder -> Folder = Folder { name: "outer", folders: [folder] }

pub fn named result: Result -> Either<Result, Maybe<Result>> =
  if result.value == "" then Left result else Right (Just result)

pub effect fn admit user: User -> UserId fails Refusal =
  if user.age < 0 then fail (Unknown (UserId 0))
  else if user.age < 18 then fail (TooYoung user)
  else succeed (UserId user.age)

pub fn swap entry: Entry<Int, String> -> Entry<String, Int> =
  Entry { key: entry.value, value: entry.key }

pub fn same value: HostValue -> HostValue = value

pub fn ignore tree: Tree<Int> -> Int = 0
pub fn both first: Tree<Int> -> second: Tree<Int> -> Int = 0

fn deep count: Int -> tree: Tree<Int> -> Tree<Int> =
  if count == 0 then tree
  else deep (count - 1) (Node ({ left: tree, value: count, right: Nothing }))

pub fn chain count: Int -> Tree<Int> = deep count Leaf
"#;

const TYPES_HOST: &str = r#"use seseragi_fixture_types::{
    types::{self, Entry, Folder, HostValue, Pair, Result, Shape, Tree, User, UserId, V},
    HostInvokeError, HostOutcome,
};

fn main() {
    let runtime = seseragi_fixture_types::create().unwrap();
    let invoke = runtime.invoke();
    let user = |age| User { name: "Ada".into(), age, self_: Some("me".into()) };
    println!("{:?}", invoke.older(user(36)).wait().unwrap());
    let boxed = |label| Shape::Box { width: 2, height: 3, label };
    for shape in [Shape::Dot, Shape::Circle(1.5), boxed(None), boxed(Some("a".into()))] {
        println!("{:?}", invoke.double(shape).wait().unwrap());
    }
    println!("{:?}", invoke.grow(Tree::Leaf).wait().unwrap());
    let pair = Pair { first: 'x', second: vec![UserId(1), UserId(2)] };
    println!("{:?}", invoke.sizes(pair).wait().unwrap());
    let folder = Folder { name: "inner".into(), folders: vec![] };
    println!("{:?}", invoke.inside(folder).wait().unwrap());
    for value in ["", "x"] {
        println!("{:?}", invoke.named(Result { value: value.into() }).wait().unwrap());
    }
    for age in [-1, 17, 18] {
        println!("{:?}", invoke.admit(user(age)).wait().unwrap());
    }
    // An argument is checked wherever it holds an Int.
    let refused = |error| match error {
        HostInvokeError::InvalidArgument { path, .. } => path,
        other => panic!("{other}"),
    };
    println!("{}", refused(invoke.older(user(i64::MAX)).wait().unwrap_err()));
    let shape = Shape::Box { width: 1, height: i64::MIN, label: None };
    println!("{}", refused(invoke.double(shape).wait().unwrap_err()));
    let pair = Pair { first: 'x', second: vec![UserId(1), UserId(i64::MAX)] };
    println!("{}", refused(invoke.sizes(pair).wait().unwrap_err()));
    let entry = Entry { key: 1, value: "one".into() };
    println!("{:?}", invoke.swap(entry).wait().unwrap());
    let value = HostValue::HostPath { v: V { value: 1 }, ok: types::Ok(2), some: Some(types::Some(3)) };
    println!("{:?}", invoke.same(value).wait().unwrap());
    // So does an argument, wherever its conversion runs out of stack.
    for depth in [20_000, 300_000, 500_000, 1_000_000] {
        let mut tree = Tree::Leaf;
        for value in 0..depth {
            tree = Tree::Node { left: Box::new(tree), value, right: None };
        }
        let ended = invoke.ignore(tree).wait().unwrap();
        if depth == 20_000 || depth == 1_000_000 {
            println!("{}", matches!(ended, HostOutcome::Defect(_)));
        }
    }
    // Nor does the rest of an argument, or another argument, that would drop
    // after the check has stopped or found an error.
    let huge = |value| {
        let mut tree = Tree::Leaf;
        for _ in 0..5_000_000 {
            tree = Tree::Node { left: Box::new(tree), value: 0, right: None };
        }
        Tree::Node { left: Box::new(tree), value, right: None }
    };
    for (first, second) in [(huge(0), Tree::Leaf), (Tree::Leaf, huge(i64::MAX)), (huge(0), huge(0))] {
        let ended = invoke.both(first, second).wait().unwrap();
        println!("{}", matches!(ended, HostOutcome::Defect(_)));
    }
    // A result too deep to convert ends the call, not the process.
    let deep = invoke.chain(1_000_000).wait().unwrap();
    println!("{}", matches!(deep, HostOutcome::Defect(_)));
    println!("{:?}", invoke.chain(1).wait().unwrap());
    runtime.close().wait().unwrap();
}
"#;

#[test]
fn a_rust_host_uses_the_types_of_the_program() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("package");
    let host = directory.path().join("host");
    package(
        &root,
        "fixture/types",
        r#"["older", "double", "grow", "sizes", "inside", "named", "admit", "chain", "swap", "same", "ignore", "both"]"#,
        TYPES,
    );
    let built = embed(&root, &host.join("generated"));
    assert!(built.status.success(), "{built:?}");
    let run = run_host(
        &host,
        "seseragi-fixture_types = { path = \"generated\" }\n",
        "",
        TYPES_HOST,
    );
    let text = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{text}");
    assert!(!text.contains("warning"), "{text}");
    let output = String::from_utf8_lossy(&run.stdout);
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        [
            r#"Success(User { name: "Ada", age: 37, self_: Some("me") })"#,
            "Success(Dot)",
            "Success(Circle(3.0))",
            "Success(Box { height: 3, label: None, width: 4 })",
            r#"Success(Box { height: 3, label: Some("a"), width: 4 })"#,
            "Success(Node { left: Leaf, right: Some(Node { left: Leaf, right: None, value: 2 }), value: 1 })",
            "Success(('x', 2))",
            r#"Success(Folder { name: "outer", folders: [Folder { name: "inner", folders: [] }] })"#,
            r#"Success(Err(Result { value: "" }))"#,
            r#"Success(Ok(Some(Result { value: "x" })))"#,
            "Failure(Unknown(UserId(0)))",
            r#"Failure(TooYoung(User { name: "Ada", age: 17, self_: Some("me") }))"#,
            "Success(UserId(18))",
            "user.age",
            "shape.height",
            "pair.second[1]",
            r#"Success(Entry { key: "one", value: 1 })"#,
            "Success(HostPath { ok: Ok(2), some: Some(Some(3)), v: V { value: 1 } })",
            "false",
            "true",
            "true",
            "true",
            "true",
            "true",
            "Success(Node { left: Leaf, right: None, value: 1 })",
        ]
    );
}

#[test]
fn what_a_rust_host_cannot_have_is_refused_and_writes_nothing() {
    for (exports, source, code, message) in [
        (
            r#"["first"]"#,
            "pub fn first pair: { x: Int } -> Int = 1\n",
            "SES-F0104",
            "declare it as a struct",
        ),
        (
            r#"["find"]"#,
            "pub fn find value: Int -> List<Int> = `[value]\n",
            "SES-F0104",
            "the type `std/prelude::List` cannot cross the boundary",
        ),
        (
            r#"["find"]"#,
            "pub struct Rule { check: Int -> Bool }\n\npub fn find rule: Rule -> Int = 1\n",
            "SES-F0104",
            "the field `check`: a function cannot cross the boundary",
        ),
        (
            r#"["find"]"#,
            "pub opaque struct Secret { value: Int }\n\npub fn find secret: Secret -> Int = 1\n",
            "SES-F0104",
            "because it is opaque",
        ),
        (
            r#"["find"]"#,
            "pub struct Tag<A> { value: Int }\n\npub fn find tag: Tag<Int> -> Int = 1\n",
            "SES-F0104",
            "no value has the type parameter `A`",
        ),
        (
            r#"["find"]"#,
            "pub type Nested<A> =\n  | Flat A\n  | Deeper Nested<Array<A>>\n\npub fn find nested: Nested<Int> -> Int = 1\n",
            "SES-F0104",
            "contains itself with other type arguments",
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

const SHARED: &str = r#"import { Clock, sleep } from "std/clock"
import * as effects from "std/effect"
import * as time from "std/time"
import * as text from "std/text"

pub struct Point { x: Int, y: Float }
pub newtype UserId = Int
pub type Shape =
  | Dot
  | Circle Float
  | Named { at: Point, label?: String }

pub fn total values: Array<Int> -> Int = sum values
pub fn divide left: Int -> right: Int -> (Int, Int) = (left / right, left % right)
pub fn scale left: Float -> right: Float -> Float = left * right
pub fn quotient left: Float -> right: Float -> Float = left / right
pub fn shout value: String -> String = `${text.toUpper value}!`
pub fn letter value: Char -> Char = value
pub fn nothing -> Unit = ()
pub fn point x: Int -> Point = Point { x: x, y: 0.5 }
pub fn move shape: Shape -> Shape = match shape {
  Dot -> Dot
  Circle radius -> Circle (radius * 2.0)
  Named named -> Named ({ ...named, at: Point { ...named.at, x: named.at.x + 1 } })
}
pub fn find ids: Array<UserId> -> Maybe<UserId> = match ids {
  [first, ...rest] -> Just first
  _ -> Nothing
}
pub fn choose value: Int -> Either<String, Int> =
  if value < 0 then Left "negative" else Right value

pub effect fn check value: Int -> Int fails Shape =
  if value < 0 then effects.fail (Circle 1.5) else effects.succeed value

pub effect fn pause milliseconds: Int -> Unit with Clock fails String = do {
  duration <- time.milliseconds milliseconds |> effects.fromEither |> effects.mapError (\_ -> "duration")
  sleep duration
}
"#;

/// Prints a float by its bits, so that `-0.0` and the last digit count.
const SHARED_RUST_HOST: &str = r#"use seseragi_fixture_shared::{
    create, types::{Point, Shape, UserId}, HostInvokeError, HostOutcome,
};

fn float(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}
fn shape(value: Shape) -> String {
    match value {
        Shape::Dot => "Dot".into(),
        Shape::Circle(radius) => format!("Circle {}", float(radius)),
        Shape::Named { at, label } => {
            format!("Named {} {} {}", at.x, float(at.y), label.unwrap_or("-".into()))
        }
    }
}
fn show<T, E>(
    outcome: Result<HostOutcome<T, E>, HostInvokeError>,
    value: impl Fn(T) -> String,
    error: impl Fn(E) -> String,
) {
    println!("{}", match outcome {
        Ok(HostOutcome::Success(result)) => format!("success {}", value(result)),
        Ok(HostOutcome::Failure(failure)) => format!("failure {}", error(failure)),
        Ok(HostOutcome::Cancelled) => "cancelled".into(),
        Ok(HostOutcome::Defect(_)) => "defect".into(),
        Err(_) => "refused".into(),
    });
}

fn main() {
    let runtime = create().unwrap();
    let call = runtime.invoke();
    // A JavaScript host refuses such an argument, and such a result is a defect.
    assert!(matches!(call.scale(f64::NAN, 1.0).wait(), Ok(HostOutcome::Success(value)) if value.is_nan()));
    assert_eq!(call.quotient(1.0, 0.0).wait(), Ok(HostOutcome::Success(f64::INFINITY)));
    macro_rules! pure {
        ($outcome:expr, $value:expr) => { show($outcome.wait(), $value, |never| match never {}) };
    }
    for values in [vec![], vec![1, 2, 3], vec![9007199254740991], vec![9007199254740991, 1], vec![9007199254740992]] {
        pure!(call.total(values), |value| value.to_string());
    }
    for (left, right) in [(7, 2), (-7, 2), (7, -2), (0, -5), (1, 0)] {
        pure!(call.divide(left, right), |(quotient, rest)| format!("{quotient} {rest}"));
    }
    for (left, right) in [(0.1, 3.0), (-0.0, 1.0), (1e300, 0.1), (5e-324, 0.5)] {
        pure!(call.scale(left, right), float);
        pure!(call.quotient(left, right), float);
    }
    for value in ["", "ada", "stra\u{df}e \u{1f600}"] {
        pure!(call.shout(value.into()), |value| value);
    }
    pure!(call.letter('\u{1f600}'), |value| value.to_string());
    pure!(call.nothing(), |()| "unit".into());
    let Ok(HostOutcome::Success(at)) = call.point(1).wait() else { panic!() };
    assert_eq!(at, Point { x: 1, y: 0.5 });
    let named = |label| Shape::Named { at: at.clone(), label };
    for value in [Shape::Dot, Shape::Circle(0.1), named(None), named(Some("a".into()))] {
        pure!(call.r#move(value), shape);
    }
    for ids in [vec![], vec![UserId(4), UserId(5)]] {
        pure!(call.find(ids), |found| found.map_or("none".into(), |UserId(id)| id.to_string()));
    }
    for value in [-1, 1] {
        pure!(call.choose(value), |chosen| match chosen {
            Ok(value) => format!("right {value}"),
            Err(error) => format!("left {error}"),
        });
        show(call.check(value).wait(), |value| value.to_string(), shape);
    }
    show(call.pause(1).wait(), |()| "unit".into(), |error| error);
    show(call.pause(-1).wait(), |()| "unit".into(), |error| error);
    let long = call.pause(600_000);
    long.canceller().cancel();
    show(long.wait(), |()| "unit".into(), |error| error);
    let long = call.pause(600_000);
    runtime.close().wait().unwrap();
    show(long.wait(), |()| "unit".into(), |error| error);
    pure!(call.nothing(), |()| "unit".into());
}
"#;

const SHARED_JAVASCRIPT_HOST: &str = r#"import { create } from "./dist/host-embedding.js"

const float = (value) => {
  const view = new DataView(new ArrayBuffer(8))
  view.setFloat64(0, value)
  return view.getBigUint64(0).toString(16).padStart(16, "0")
}
const shape = (value) => {
  if (value.tag === "Dot") return "Dot"
  if (value.tag === "Circle") return `Circle ${float(value.value)}`
  const { at, label } = value.value
  return `Named ${at.x} ${float(at.y)} ${label ?? "-"}`
}
const unit = (value) => (value === undefined ? "unit" : "not unit")
const text = (value) => value
const show = async (outcome, value, error = text) => {
  const result = await outcome.catch(() => ({ kind: "refused" }))
  if (result.kind === "success") console.log(`success ${value(result.value)}`)
  else if (result.kind === "failure") console.log(`failure ${error(result.error)}`)
  else console.log(result.kind)
}

const runtime = await create()
const call = (name, ...input) => runtime.invoke(name, input)
for (const values of [[], [1, 2, 3], [9007199254740991], [9007199254740991, 1], [9007199254740992]]) {
  await show(call("total", values), String)
}
for (const pair of [[7, 2], [-7, 2], [7, -2], [0, -5], [1, 0]]) {
  await show(call("divide", ...pair), ([quotient, rest]) => `${quotient} ${rest}`)
}
for (const pair of [[0.1, 3], [-0, 1], [1e300, 0.1], [5e-324, 0.5]]) {
  await show(call("scale", ...pair), float)
  await show(call("quotient", ...pair), float)
}
for (const value of ["", "ada", "stra\u{df}e \u{1f600}"]) await show(call("shout", value), text)
await show(call("letter", "\u{1f600}"), text)
await show(call("nothing"), unit)
// This host can only pass a struct that the program returned.
const at = (await call("point", 1)).value
const named = (label) => ({ tag: "Named", value: { at, ...label } })
for (const value of [{ tag: "Dot" }, { tag: "Circle", value: 0.1 }, named({}), named({ label: "a" })]) {
  await show(call("move", value), shape)
}
const id = (value) => ({ tag: "UserId", value })
for (const ids of [[], [id(4), id(5)]]) {
  await show(call("find", ids), (found) => (found.tag === "Nothing" ? "none" : String(found.value.value)))
}
for (const value of [-1, 1]) {
  await show(call("choose", value), (chosen) => `${chosen.tag.toLowerCase()} ${chosen.value}`)
  await show(call("check", value), String, shape)
}
await show(call("pause", 1), unit)
await show(call("pause", -1), unit)
const controller = new AbortController()
const cancelled = runtime.invoke("pause", [600_000], { signal: controller.signal })
controller.abort()
await show(cancelled, unit)
const long = call("pause", 600_000)
await runtime.close()
await show(long, unit)
await show(call("nothing"), unit)
"#;

/// The two hosts print the outcomes of the same calls.
#[test]
fn a_rust_host_and_a_javascript_host_get_the_same_outcomes() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("package");
    let host = directory.path().join("host");
    package(
        &root,
        "fixture/shared",
        r#"["total", "divide", "scale", "quotient", "shout", "letter", "nothing", "point", "move", "find", "choose", "check", "pause"]"#,
        SHARED,
    );
    let built = embed(&root, &host.join("generated"));
    assert!(built.status.success(), "{built:?}");
    let native = run_host(
        &host,
        "seseragi-fixture_shared = { path = \"generated\" }\n",
        "",
        SHARED_RUST_HOST,
    );
    assert!(native.status.success(), "{native:?}");

    let script = directory.path().join("javascript");
    let dist = script.join("dist");
    let built = seseragi(
        &root,
        &[
            "build",
            ".",
            "--emit",
            "embedding",
            "--out-dir",
            dist.to_str().unwrap(),
        ],
    );
    assert!(built.status.success(), "{built:?}");
    fs::write(script.join("host.mjs"), SHARED_JAVASCRIPT_HOST).unwrap();
    let javascript = Command::new("bun")
        .arg("host.mjs")
        .current_dir(&script)
        .output()
        .unwrap();
    assert!(javascript.status.success(), "{javascript:?}");

    let native = String::from_utf8(native.stdout).unwrap();
    let javascript = String::from_utf8(javascript.stdout).unwrap();
    assert_eq!(
        native.lines().collect::<Vec<_>>(),
        javascript.lines().collect::<Vec<_>>()
    );
    // Every kind of outcome took part in the comparison.
    for kind in ["success ", "failure ", "cancelled", "defect", "refused"] {
        assert!(
            native.lines().any(|line| line.starts_with(kind)),
            "{native}"
        );
    }
}
