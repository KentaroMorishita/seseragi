//! `build --emit embedding|declarations|interface` (spec 11.14, 12.19).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const MODEL: &str = r#"pub type Color deriving Eq =
  | Red
  | Custom String

pub type Tree<A> =
  | Leaf
  | Node (Tree<A>, A, Tree<A>)

pub struct Point { x: Int, y: Float }

pub opaque struct Ticket { id: Int }

pub newtype UserId = Int

pub struct Greeter { greet: String -> String }

pub struct ReadonlyArray { size: Int }

pub fn newTicket id: Int -> Ticket = Ticket { id: id }
"#;

const API: &str = r#"import { Color, Tree, Point, Ticket, UserId, Greeter, ReadonlyArray, newTicket } from "./model"

alias Name = String

pub fn add x: Int -> y: Int -> Int = x + y

pub fn now -> Int = 1

pub effect fn greet name: Name = println name

pub fn first<A> fallback: A -> values: List<A> -> Maybe<A> = Just fallback

pub fn paint color: Color -> point: Point -> { point: Point, name: Name } = { point: point, name: "a" }

pub fn same<A> left: A -> right: A -> Bool
where Eq<A> = left == right

pub fn tree value: Tree<Int> -> Tree<Int> = value

pub fn keep id: UserId -> Either<String, UserId> = Right id

pub fn ticket id: Int -> Ticket = newTicket id

pub fn named pair: (Int, String) -> (Int, String) = pair

pub fn ready value: Bool -> Task<Bool> = succeed value

pub fn twice change: (Int -> Int) -> value: Int -> Int = change (change value)

pub effect fn ask name: String -> String with greeter: Greeter = succeed name

pub fn sizes value: ReadonlyArray -> Array<Int> = [value.size]

fn hidden value: Int -> Int = value
"#;

const EXPORTS: &str = r#"["add", "now", "greet", "first", "paint", "sameColor=same<Color>", "tree", "keep", "ticket", "named", "ready", "ask", "sizes"]"#;

fn repository() -> PathBuf {
    // `canonicalize` gives a `\\?\` path on Windows, which Bun cannot import.
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .to_path_buf()
}

fn seseragi(directory: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(arguments)
        .current_dir(directory)
        .output()
        .unwrap()
}

/// A package that has no `main`; `run` is the rest of its `[run]` table.
fn package(root: &Path, run: &str) {
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("seseragi.toml"),
        format!("[package]\nname = \"fixture/host\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n\n[run]\nentry = \"api\"\n{run}\n"),
    )
    .unwrap();
    fs::write(root.join("src/model.ssrg"), MODEL).unwrap();
    fs::write(root.join("src/api.ssrg"), API).unwrap();
    let locked = seseragi(root, &["lock", "update", "."]);
    assert!(locked.status.success(), "{locked:?}");
}

fn emit(root: &Path, value: &str, options: &[&str]) -> Output {
    seseragi(
        root,
        &[&["build", ".", "--emit", value][..], options].concat(),
    )
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn declarations_type_check_against_correct_and_incorrect_hosts() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    package(root, &format!("exports = {EXPORTS}"));
    let built = emit(root, "declarations", &[]);
    assert_eq!(built.status.code(), Some(0), "{built:?}");
    assert_eq!(
        fs::read_dir(root.join("dist")).unwrap().count(),
        1,
        "only the declarations are written"
    );

    let declarations = fs::read_to_string(root.join("dist/host-embedding.d.ts")).unwrap();
    assert!(
        !declarations.contains("Greeter"),
        "the environment is not declared: {declarations}"
    );

    // `@ts-expect-error` is itself an error when the next line type checks.
    fs::write(
        root.join("host.ts"),
        r#"import { create, type Point, type ReadonlyArray_2, type Tree } from "./dist/host-embedding"
// @ts-expect-error a brand is not exported
import { hostBrand1 } from "./dist/host-embedding"

const runtime = await create({ bindings: {} })
const sum = await runtime.invoke("add", [1, 2])
if (sum.kind === "success") sum.value satisfies number
if (sum.kind === "failure") sum.error satisfies never
await runtime.invoke("now", [])
const greeted = await runtime.invoke("greet", ["a"], { signal: new AbortController().signal })
if (greeted.kind === "failure") greeted.error.message satisfies string
const first = await runtime.invoke("first", ["a", { tag: "Empty" }])
if (first.kind === "success" && first.value.tag === "Just") first.value.value satisfies string
await runtime.invoke("sameColor", [{ tag: "Red" }, { tag: "Custom", value: "blue" }])
const tree: Tree<number> = { tag: "Node", value: [{ tag: "Leaf" }, 1, { tag: "Leaf" }] }
await runtime.invoke("tree", [tree])
await runtime.invoke("keep", [{ tag: "UserId", value: 1 }])
await runtime.invoke("named", [[1, "a"]])
const ready = await runtime.invoke("ready", [true])
if (ready.kind === "success") ready.value satisfies boolean
const asked = await runtime.invoke("ask", ["a"])
if (asked.kind === "success") asked.value satisfies string
const sizes = await runtime.invoke("sizes", [null as unknown as ReadonlyArray_2])
if (sizes.kind === "success") sizes.value satisfies readonly number[]
await runtime.close()

// @ts-expect-error the second argument is missing
await runtime.invoke("add", [1])
// @ts-expect-error a function of Unit takes no argument
await runtime.invoke("now", [undefined])
// @ts-expect-error the tuple is one argument
await runtime.invoke("named", [1, "a"])
// @ts-expect-error not exported
await runtime.invoke("same", [1, 1])
// @ts-expect-error a struct is nominal
const point: Point = { x: 1, y: 2 }
const ticket = await runtime.invoke("ticket", [1])
// @ts-expect-error an opaque type hides its fields
if (ticket.kind === "success") ticket.value.id
"#,
    )
    .unwrap();
    let checked = typecheck(root, "es2022,dom", &["host.ts"]);
    assert!(
        checked.status.success(),
        "{}\n{declarations}",
        String::from_utf8_lossy(&checked.stdout)
    );
}

/// The runtime's `renderHostEmbeddingDeclaration` writes the same API.
#[test]
fn declarations_match_the_runtime_declaration_helper() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    package(root, r#"exports = ["add", "now"]"#);
    let built = emit(root, "declarations", &[]);
    assert_eq!(built.status.code(), Some(0), "{built:?}");
    let helper = repository().join("runtime/ts/src/host-embedding-dts.ts");
    let script = format!(
        r#"import {{ renderHostEmbeddingDeclaration }} from {helper:?}
process.stdout.write(renderHostEmbeddingDeclaration({{ exports: [
  {{ name: "add", inputType: "readonly [x: number, y: number]", failureType: "never", successType: "number" }},
  {{ name: "now", inputType: "readonly []", failureType: "never", successType: "number" }},
] }}))"#
    );
    let rendered = Command::new("bun").args(["-e", &script]).output().unwrap();
    assert!(rendered.status.success(), "{rendered:?}");
    let body = |text: &str| {
        text.split_once("export type HostInvokeResult")
            .unwrap()
            .1
            .to_owned()
    };
    assert_eq!(
        body(&fs::read_to_string(root.join("dist/host-embedding.d.ts")).unwrap()),
        body(&String::from_utf8(rendered.stdout).unwrap())
    );
}

#[test]
fn interface_lists_seseragi_types_and_is_reproducible() {
    let directory = tempfile::tempdir().unwrap();
    let mut outputs = Vec::new();
    for name in ["one", "two"] {
        let root = directory.path().join(name);
        package(
            &root,
            r#"exports = ["greet", "first", "twice", "ticket", "paint", "sameColor=same<Color>"]"#,
        );
        let built = emit(&root, "interface", &[]);
        assert_eq!(built.status.code(), Some(0), "{built:?}");
        assert_eq!(fs::read_dir(root.join("dist")).unwrap().count(), 1);
        outputs.push(fs::read_to_string(root.join("dist/host-embedding.json")).unwrap());
    }
    assert_eq!(
        outputs[0], outputs[1],
        "the bytes do not depend on the path"
    );

    let interface: serde_json::Value = serde_json::from_str(&outputs[0]).unwrap();
    assert_eq!(interface["schema"], 1);
    assert_eq!(interface["kind"], "host-embedding-interface");
    let functions = interface["functions"].as_array().unwrap();
    let names = functions
        .iter()
        .map(|function| function["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        ["greet", "first", "twice", "ticket", "paint", "sameColor"]
    );
    let greet = &functions[0];
    assert_eq!(greet["effect"], true);
    assert_eq!(greet["parameters"][0]["name"], "name");
    assert_eq!(
        greet["parameters"][0]["type"]["name"],
        "std/prelude::String"
    );
    assert_eq!(greet["environment"]["fields"][0]["name"], "console");
    assert_eq!(greet["failure"]["name"], "std/prelude::ConsoleError");
    assert_eq!(functions[1]["typeParameters"][0]["name"], "A");
    // TypeScript has no form for this type, and the interface needs none.
    assert_eq!(functions[2]["parameters"][0]["type"]["kind"], "function");
    assert_eq!(functions[5]["function"], "same");

    let types = interface["types"].as_array().unwrap();
    let kinds = types
        .iter()
        .map(|ty| {
            let name = ty["name"].as_str().unwrap().rsplit("::").next().unwrap();
            (name, ty["kind"].as_str().unwrap())
        })
        .collect::<Vec<_>>();
    assert_eq!(
        kinds,
        [("Color", "adt"), ("Point", "struct"), ("Ticket", "opaque")]
    );
    assert!(types[2].get("fields").is_none(), "{:?}", types[2]);
}

#[test]
fn rejected_selections_report_a_diagnostic_and_write_nothing() {
    let directory = tempfile::tempdir().unwrap();
    for (index, (value, run, code)) in [
        ("declarations", r#"exports = ["add", "twice"]"#, "SES-F0104"),
        ("declarations", r#"exports = ["same"]"#, "SES-K0101"),
        ("interface", r#"exports = ["same"]"#, "SES-K0101"),
        ("interface", r#"exports = ["hidden"]"#, "SES-K0101"),
        ("interface", r#"exports = ["missing"]"#, "SES-K0101"),
        ("interface", r#"exports = ["same<Point>"]"#, "error[SES-"),
        ("interface", "", "add run.exports"),
        (
            "interface",
            "target = \"web\"\nexports = [\"add\"]",
            "not supported by the web target",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let root = directory.path().join(index.to_string());
        package(&root, run);
        let rejected = emit(&root, value, &[]);
        assert_eq!(rejected.status.code(), Some(2), "{run}: {rejected:?}");
        assert!(stderr(&rejected).contains(code), "{run}: {rejected:?}");
        assert!(!root.join("dist").exists(), "{run}");
    }

    let root = directory.path().join("0");
    let json = emit(&root, "declarations", &["--diagnostic-format", "json"]);
    let report: serde_json::Value = serde_json::from_slice(&json.stderr).unwrap();
    let diagnostic = &report["diagnostics"][0]["diagnostics"]["diagnostics"][0];
    assert_eq!(diagnostic["code"], "SES-F0104");
}

/// Runs `script` as a host of the output in `root/dist`.
fn host(root: &Path, runtime: &str, script: &str) -> Output {
    fs::write(root.join("host.mjs"), script).unwrap();
    Command::new(runtime)
        .arg("host.mjs")
        .current_dir(root)
        .output()
        .unwrap()
}

const EMBEDDED: &str = r#"import { create } from "./dist/host-embedding.js"

const show = (value) =>
  console.log(JSON.stringify(value, (_, item) => typeof item === "bigint" ? `${item}n` : item))
const runtime = await create({ bindings: {} })
const other = await create()
show(await runtime.invoke("add", [1, 2]))
show(await runtime.invoke("now", []))
show(await runtime.invoke("greet", ["Ada"]))
show(await runtime.invoke("first", ["a", { tag: "Empty" }]))
show(await runtime.invoke("sameColor", [{ tag: "Custom", value: "x" }, { tag: "Custom", value: "x" }]))
show(await runtime.invoke("tree", [{ tag: "Node", value: [{ tag: "Leaf" }, 1, { tag: "Leaf" }] }]))
show(await runtime.invoke("keep", [{ tag: "UserId", value: 7 }]))
show(await runtime.invoke("named", [[1, "a"]]))
show(await runtime.invoke("ready", [true]))
show(await runtime.invoke("ticketId", [(await runtime.invoke("ticket", [9])).value]))
show(await runtime.invoke("fail", [-1]))
const rejected = (invocation) => invocation.then(() => "accepted", (error) => `${error.code}: ${error.message}`)
show(await rejected(runtime.invoke("ticketId", [{ id: 9 }])))
show(await rejected(runtime.invoke("add", [1, "2"])))
show(await rejected(runtime.invoke("hidden", [1])))
await runtime.close()
show(await rejected(runtime.invoke("add", [1, 2])))
show(await other.invoke("add", [3, 4]))
await other.close()
show(await create({ bindings: { console: "secret" } }).catch((error) => error.message))
"#;

const EMBEDDED_OUTPUT: &str = r#"{"kind":"success","value":3}
{"kind":"success","value":1}
Ada
{"kind":"success"}
{"kind":"success","value":{"tag":"Just","value":"a"}}
{"kind":"success","value":true}
{"kind":"success","value":{"tag":"Node","value":[{"tag":"Leaf"},1,{"tag":"Leaf"}]}}
{"kind":"success","value":{"tag":"Right","value":{"tag":"UserId","value":7}}}
{"kind":"success","value":[1,"a"]}
{"kind":"success","value":true}
{"kind":"success","value":9}
{"kind":"failure","error":"negative"}
"invalid-input: input[0] must be a fixture/host@0.0.0::model::Ticket that the program returned"
"invalid-input: input[1] must be a safe integer"
"unknown-function: unknown host export: hidden"
"closed: host runtime is closed"
{"kind":"success","value":7}
"host binding is not accepted: console"
"#;

/// A program with the functions `EMBEDDED` calls.
fn embedded_package(root: &Path) {
    package(root, r#"exports = ["add"]"#);
    let model = format!("{MODEL}\npub fn ticketNumber ticket: Ticket -> Int = ticket.id\n");
    fs::write(root.join("src/model.ssrg"), model).unwrap();
    let api = API.replace("newTicket }", "newTicket, ticketNumber }")
        + r#"
pub fn ticketId ticket: Ticket -> Int = ticketNumber ticket

pub effect fn fail value: Int -> Int fails String =
  if value < 0 then effects.fail "negative" else effects.succeed value
"#;
    fs::write(
        root.join("src/api.ssrg"),
        format!("import * as effects from \"std/effect\"\n{api}"),
    )
    .unwrap();
    let manifest = fs::read_to_string(root.join("seseragi.toml")).unwrap();
    fs::write(
        root.join("seseragi.toml"),
        manifest.replace(
            r#"exports = ["add"]"#,
            r#"exports = ["add", "now", "greet", "first", "sameColor=same<Color>", "tree", "keep", "ticket", "ticketId", "named", "ready", "fail"]"#,
        ),
    )
    .unwrap();
    let locked = seseragi(root, &["lock", "update", "."]);
    assert!(locked.status.success(), "{locked:?}");
}

#[test]
fn a_host_calls_the_exported_functions() {
    for (runtime, target, profile) in [
        ("bun", "bun-process", "development"),
        ("bun", "bun-process", "release"),
        ("node", "node-process", "development"),
        ("node", "node-process", "release"),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        embedded_package(root);
        let built = emit(
            root,
            "embedding",
            &["--host-target", target, "--profile", profile],
        );
        assert_eq!(built.status.code(), Some(0), "{built:?}");
        let ran = host(root, runtime, EMBEDDED);
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout),
            EMBEDDED_OUTPUT,
            "{target} {profile}: {}",
            stderr(&ran)
        );
        assert_eq!(ran.status.code(), Some(0));
        // A later build replaces the output.
        let again = emit(root, "embedding", &["--host-target", target]);
        assert_eq!(again.status.code(), Some(0), "{again:?}");
    }
}

/// A package whose only module is `source`, with the given exports.
fn typecheck(root: &Path, lib: &str, files: &[&str]) -> Output {
    Command::new("bun")
        .arg(repository().join("node_modules/typescript/bin/tsc"))
        .args(["--noEmit", "--strict", "--exactOptionalPropertyTypes"])
        .args(["--target", "es2022", "--module", "esnext"])
        .args(["--moduleResolution", "bundler"])
        .args(["--lib", lib])
        .args(files)
        .current_dir(root)
        .output()
        .unwrap()
}

fn d1_package(root: &Path) {
    let library = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec/packages/d1");
    fs::create_dir_all(root.join("d1/src")).unwrap();
    for file in ["seseragi.toml", "src/lib.ssrg"] {
        fs::copy(library.join(file), root.join("d1").join(file)).unwrap();
    }
    package(root, "exports = [\"add\", \"names\"]");
    let manifest = root.join("seseragi.toml");
    let mut text = fs::read_to_string(&manifest).unwrap();
    text.push_str("\n[dependencies]\nd1 = { package = \"seseragi/d1\", path = \"d1\" }\n");
    fs::write(manifest, text).unwrap();
    fs::write(root.join("src/api.ssrg"), D1).unwrap();
    let locked = seseragi(root, &["lock", "update", "."]);
    assert!(locked.status.success(), "{locked:?}");
}

fn single(root: &Path, exports: &str, source: &str) {
    package(root, &format!("exports = {exports}"));
    fs::write(root.join("src/api.ssrg"), source).unwrap();
    let locked = seseragi(root, &["lock", "update", "."]);
    assert!(locked.status.success(), "{locked:?}");
}

/// The service of a package has the package's version in its name.
#[test]
fn a_service_of_a_package_has_its_provider() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let library = repository().join("examples/spec/packages/sqlite");
    fs::create_dir_all(root.join("sqlite/src")).unwrap();
    for file in ["seseragi.toml", "src/lib.ssrg"] {
        fs::copy(library.join(file), root.join("sqlite").join(file)).unwrap();
    }
    package(root, "exports = [\"one\"]");
    let manifest = root.join("seseragi.toml");
    let mut text = fs::read_to_string(&manifest).unwrap();
    text.push_str(
        "\n[dependencies]\nsqlite = { package = \"seseragi/sqlite\", path = \"sqlite\" }\n",
    );
    fs::write(manifest, text).unwrap();
    fs::write(
        root.join("src/api.ssrg"),
        r#"import { Error, Sqlite, Statement, emptyValues, int, openMemory, query } from "sqlite"
import * as effects from "std/effect"

pub effect fn one -> Array<Int> with sqlite: Sqlite fails Error = do {
  database <- openMemory 0
  found <- query database (Statement { sql: "select 1 n", values: emptyValues () }) (int "n")
  effects.succeed found.rows
}
"#,
    )
    .unwrap();
    let locked = seseragi(root, &["lock", "update", "."]);
    assert!(locked.status.success(), "{locked:?}");
    let built = emit(root, "embedding", &[]);
    assert_eq!(built.status.code(), Some(0), "{built:?}");
    // The program's `Error` must not hide the one that the declarations extend.
    let declarations = fs::read_to_string(root.join("dist/host-embedding.d.ts")).unwrap();
    assert!(!declarations.contains("type Error "), "{declarations}");
    assert!(declarations.contains("extends Error {"), "{declarations}");
    let ran = host(
        root,
        "bun",
        r#"import { create } from "./dist/host-embedding.js"
const runtime = await create()
console.log(JSON.stringify(await runtime.invoke("one", [])))
await runtime.close()
"#,
    );
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        "{\"kind\":\"success\",\"value\":[1]}\n",
        "{}",
        stderr(&ran)
    );
}

const CLOCK: &str = r#"import { Clock, sleep } from "std/clock"
import * as time from "std/time"
import * as effects from "std/effect"

pub effect fn wait -> String with clock: Clock fails String = do {
  short <- time.milliseconds 5 |> effects.fromEither |> effects.mapError (\_ -> "duration")
  sleep short
  effects.succeed "waited"
}
"#;

#[test]
fn a_service_comes_from_the_provider_of_the_host_target() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    single(root, r#"["wait"]"#, CLOCK);
    let built = emit(root, "embedding", &[]);
    assert_eq!(built.status.code(), Some(0), "{built:?}");
    let ran = host(
        root,
        "bun",
        r#"import { create } from "./dist/host-embedding.js"
const runtime = await create()
console.log(JSON.stringify(await runtime.invoke("wait", [])))
const next = await create()
const pending = next.invoke("wait", [])
await runtime.close()
console.log((await pending).kind)
await next.close()
console.log(await create({ bindings: { clock: "secret" } }).catch((error) => error.message))
"#,
    );
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        "{\"kind\":\"success\",\"value\":\"waited\"}\nsuccess\nhost binding is not accepted: clock\n",
        "{}",
        stderr(&ran)
    );

    let before = fs::read(root.join("dist/host-embedding.js")).unwrap();
    let refused = emit(root, "embedding", &["--host-target", "node-process"]);
    assert_eq!(refused.status.code(), Some(2), "{refused:?}");
    let message = stderr(&refused);
    assert!(message.contains("SES-K0201"), "{message}");
    assert!(
        message.contains("`wait` needs the environment field `clock`"),
        "{message}"
    );
    assert_eq!(
        fs::read(root.join("dist/host-embedding.js")).unwrap(),
        before
    );
}

#[test]
fn an_environment_that_a_host_cannot_have_is_refused() {
    let cases = [
        (
            r#"["ask"]"#,
            "import { Stdin } from \"std/stdin\"\n\npub effect fn ask -> Int with stdin: Stdin = succeed 1\n",
            "SES-K0203",
            "standard input belongs to the whole process",
        ),
        (
            r#"["ask"]"#,
            "pub struct Greeter { greet: String -> String }\n\npub effect fn ask name: String -> String with greeter: Greeter = succeed name\n",
            "SES-K0203",
            "is not a service that a host adapter provides",
        ),
        (
            r#"["one", "two"]"#,
            "import { Clock } from \"std/clock\"\n\npub effect fn one -> Int with service: Clock = succeed 1\n\npub effect fn two -> Int with service: Console = succeed 2\n",
            "SES-K0101",
            "the environment field `service` is `std/clock::Clock` in `one`",
        ),
    ];
    for (exports, source, code, reason) in cases {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        single(root, exports, source);
        let refused = emit(root, "embedding", &[]);
        let message = stderr(&refused);
        assert_eq!(refused.status.code(), Some(2), "{message}");
        assert!(
            message.contains(code) && message.contains(reason),
            "{message}"
        );
        assert!(!root.join("dist").exists());
    }
}

#[test]
fn the_host_target_needs_an_embedding() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    package(root, r#"exports = ["add"]"#);
    for (options, reason) in [
        (
            ["--emit", "interface", "--host-target", "bun-process"],
            "requires --emit embedding",
        ),
        (
            ["--emit", "embedding", "--host-target", "browser"],
            "requires bun-process, node-process, or workers",
        ),
    ] {
        let refused = seseragi(root, &[&["build", "."][..], &options].concat());
        assert_eq!(refused.status.code(), Some(2));
        assert!(stderr(&refused).contains(reason), "{refused:?}");
    }
}

/// Names that JavaScript does not allow are written differently in the
/// generated module; the host keeps the Seseragi name.
#[test]
fn a_host_calls_functions_whose_names_javascript_reserves() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    single(
        root,
        r#"["delete", "next'"]"#,
        "pub fn delete x: Int -> Int = x + 1\n\npub fn next' x: Int -> Int = x + 2\n",
    );
    let built = emit(root, "embedding", &[]);
    assert_eq!(built.status.code(), Some(0), "{built:?}");
    let ran = host(
        root,
        "bun",
        r#"import { create } from "./dist/host-embedding.js"
const runtime = await create()
for (const name of ["delete", "next'"]) {
  console.log(JSON.stringify(await runtime.invoke(name, [1])))
}
await runtime.close()
"#,
    );
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        "{\"kind\":\"success\",\"value\":2}\n{\"kind\":\"success\",\"value\":3}\n",
        "{}",
        stderr(&ran)
    );
}

const WORKERS: &str = r#"import { Clock, sleep } from "std/clock"
import { Random, intBetween } from "std/random"
import * as time from "std/time"
import * as effects from "std/effect"

pub effect fn wait -> Int with Clock, Console, Random fails String = do {
  short <- time.milliseconds 5 |> effects.fromEither |> effects.mapError show
  sleep short
  print "wait" |> effects.mapError show
  println "ed" |> effects.mapError show
  print "tail" |> effects.mapError show
  intBetween 7 8 |> effects.mapError show
}
"#;

/// The output must load where there is no Node.js module, so the host here
/// bundles it for a target without them.
#[test]
fn workers_output_needs_no_node_module() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    single(root, r#"["wait"]"#, WORKERS);
    let built = emit(root, "embedding", &["--host-target", "workers"]);
    assert_eq!(built.status.code(), Some(0), "{built:?}");
    fs::write(
        root.join("worker.js"),
        r#"import { create } from "./dist/host-embedding.js"
const runtime = await create()
console.log(JSON.stringify(await runtime.invoke("wait", [])))
await runtime.close()
"#,
    )
    .unwrap();
    let bundled = Command::new("bun")
        .args(["build", "worker.js", "--target=browser", "--format=esm"])
        .args(["--outfile=bundle.mjs"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(bundled.status.success(), "{bundled:?}");
    let bundle = fs::read_to_string(root.join("bundle.mjs")).unwrap();
    assert!(!bundle.contains("node:"), "{bundle}");
    let ran = Command::new("node")
        .arg("bundle.mjs")
        .current_dir(root)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        "waited\n{\"kind\":\"success\",\"value\":7}\ntail\n",
        "{}",
        stderr(&ran)
    );
}

const D1: &str = r#"import { D1, Error, Statement, emptyValues, execute, intValue, query, string, textValue } from "d1"
import * as effects from "std/effect"

pub effect fn add id: Int -> name: String -> Int with d1: D1 fails Error = do {
  saved <- execute (Statement { sql: "insert into t(id, name) values (?, ?)", values: [intValue id, textValue name] })
  effects.succeed saved.changes
}

pub effect fn names -> Array<String> with d1: D1 fails Error = do {
  found <- query (Statement { sql: "select name from t order by id", values: emptyValues () }) (string "name")
  effects.succeed found.rows
}
"#;

/// The database of the host here records the calls; it is no D1.
#[test]
fn a_host_binds_the_database_of_a_d1_service() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    d1_package(root);
    for (target, code) in [("bun-process", "SES-K0201"), ("node-process", "SES-K0201")] {
        let refused = emit(root, "embedding", &["--host-target", target]);
        assert_eq!(refused.status.code(), Some(2), "{refused:?}");
        assert!(stderr(&refused).contains(code), "{}", stderr(&refused));
    }
    let built = emit(root, "embedding", &["--host-target", "workers"]);
    assert_eq!(built.status.code(), Some(0), "{built:?}");
    let declarations = fs::read_to_string(root.join("dist/host-embedding.d.ts")).unwrap();
    assert!(
        declarations.contains("  bindings: Readonly<{\n    d1: HostD1Database\n  }>"),
        "{declarations}"
    );
    let ran = host(
        root,
        "bun",
        r#"import { create } from "./dist/host-embedding.js"
class Statement {
  constructor(sql, values = []) { Object.assign(this, { sql, values }) }
  bind(...values) { return new Statement(this.sql, values) }
  async all() {
    if (this.values[0] === 9) throw new Error("D1_ERROR: UNIQUE constraint failed: t.id: SQLITE_CONSTRAINT")
    console.log(JSON.stringify([this.sql, this.values]))
    return { results: [{ name: "a" }, { name: "b" }], meta: { changes: 1, last_row_id: 1 } }
  }
}
class Database {
  prepare(sql) { return new Statement(sql) }
  async batch(statements) { return Promise.all(statements.map((s) => s.all())) }
}
for (const options of [undefined, { bindings: { d1: {} } }]) {
  await create(options).catch((error) => console.log(error.message))
}
const runtime = await create({ bindings: { d1: new Database() } })
console.log(JSON.stringify(await runtime.invoke("add", [1, "a"])))
console.log(JSON.stringify(await runtime.invoke("names", [])))
console.log(JSON.stringify(await runtime.invoke("add", [9, "a"])))
await runtime.close()
"#,
    );
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        r#"host binding is missing: d1
host binding has the wrong type: d1
["insert into t(id, name) values (?, ?)",[1,"a"]]
{"kind":"success","value":1}
["select name from t order by id",[]]
{"kind":"success","value":["a","b"]}
{"kind":"failure","error":{"tag":"DriverFailure","value":{"operation":"execute","code":"SQLITE_CONSTRAINT","message":"UNIQUE constraint failed: t.id: SQLITE_CONSTRAINT"}}}
"#,
        "{}",
        stderr(&ran)
    );
}

/// The host passes the database of Cloudflare as it is.
#[test]
fn the_type_of_a_d1_database_fits_the_declared_binding() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    d1_package(root);
    let emitted = emit(root, "declarations", &[]);
    assert_eq!(emitted.status.code(), Some(0), "{emitted:?}");
    let types = repository().join("node_modules/@cloudflare/workers-types/index.d.ts");
    fs::write(
        root.join("host.ts"),
        format!(
            r#"/// <reference path={types:?} />
import {{ create }} from "./dist/host-embedding.js"
declare const env: {{ DB: D1Database }}
await create({{ bindings: {{ d1: env.DB }} }})
// @ts-expect-error the database is required
await create()
// @ts-expect-error the binding must be a database
await create({{ bindings: {{ d1: {{}} }} }})
"#
        ),
    )
    .unwrap();
    let checked = typecheck(root, "es2022", &["host.ts"]);
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stdout)
    );
}

#[test]
fn workers_have_no_process_and_no_file_system() {
    for (source, code) in [
        (
            "import { Process } from \"std/process\"\n\npub effect fn run -> Int with Process = succeed 1\n",
            "SES-K0203",
        ),
        (
            "import { FileSystem } from \"std/fs\"\nimport * as effects from \"std/effect\"\n\npub effect fn run -> Int with FileSystem = effects.succeed 1\n",
            "SES-K0201",
        ),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        single(root, r#"["run"]"#, source);
        let built = emit(root, "embedding", &["--host-target", "workers"]);
        assert_eq!(built.status.code(), Some(2), "{built:?}");
        assert!(stderr(&built).contains(code), "{}", stderr(&built));
        assert!(!root.join("dist").exists());
    }
}
