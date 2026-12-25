//! `build --emit library` (spec 7.12, 7.14): TypeScript calls a package.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Package(PathBuf);

impl Drop for Package {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn package(name: &str, manifest: &str, files: &[(&str, &str)]) -> Package {
    let root = std::env::temp_dir().join(format!("seseragi-library-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("seseragi.toml"),
        format!("[package]\nname = \"test/library\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n\n{manifest}"),
    )
    .unwrap();
    for (path, source) in files {
        let path = root.join("src").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    if files.iter().any(|(_, source)| source.contains("foreign ")) {
        let host = root.join("host");
        fs::create_dir_all(&host).unwrap();
        fs::write(host.join("api.mjs"), "export {}\n").unwrap();
        fs::write(
            host.join("package.json"),
            "{\"name\":\"host\",\"type\":\"module\"}\n",
        )
        .unwrap();
        fs::write(
            host.join("bun.lock"),
            "{\"lockfileVersion\":1,\"packages\":{}}\n",
        )
        .unwrap();
        let manifest = root.join("seseragi.toml");
        let mut text = fs::read_to_string(&manifest).unwrap();
        text.push_str("\n[foreign.typescript]\nresolver = \"node\"\nmanifest = \"host/package.json\"\nlockfile = \"host/bun.lock\"\n");
        fs::write(manifest, text).unwrap();
    }
    let package = Package(root);
    success(&seseragi(&package.0, &["lock", "update", "."]));
    package
}

fn seseragi(root: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(arguments)
        .current_dir(root)
        .output()
        .unwrap()
}

fn success(output: &Output) -> String {
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Checks a caller with strict TypeScript, then runs it on both hosts.
fn call(package: &Package, caller: &str) -> String {
    let path = package.0.join("caller.mts");
    fs::write(&path, caller).unwrap();
    success(
        &Command::new("node")
            .arg(repository().join("node_modules/typescript/bin/tsc"))
            .args(["--strict", "--target", "es2022", "--module", "nodenext"])
            .args(["--moduleResolution", "nodenext"])
            .arg(&path)
            .current_dir(&package.0)
            .output()
            .unwrap(),
    );
    let run = |host: &str| {
        success(
            &Command::new(host)
                .arg(package.0.join("caller.mjs"))
                .current_dir(&package.0)
                .output()
                .unwrap(),
        )
    };
    let output = run("node");
    assert_eq!(output, run("bun"));
    output
}

const API: &str = r#"pub struct User { name: String, age: Int }
pub type Shape = | Circle Float | Empty

pub fn add x: Int -> y: Int -> Int = x + y
pub fn answer _unit: Unit -> Int = 42
pub fn firstOr<A> fallback: A -> values: Array<A> -> A =
  match values {
    [first, ...rest] -> first
    [] -> fallback
  }
pub fn user name: String -> age: Int -> User = User { name: name, age: age }
pub fn nameOf value: User -> String = value.name
pub fn area shape: Shape -> Maybe<Float> = match shape {
  Circle radius -> Just (radius * radius)
  Empty -> Nothing
}
pub fn delete value: Int -> Int = value - 1
pub effect fn halve value: Int -> Int fails String =
  if value % 2 == 0 then succeed (value / 2) else fail "odd"
"#;

#[test]
fn a_package_without_run_is_called_from_typescript_on_both_hosts() {
    let package = package("call", "[exports]\n\".\" = \"api\"\n", &[("api.ssrg", API)]);
    success(&seseragi(&package.0, &["build", ".", "--out-dir", "dist"]));
    let declarations = fs::read_to_string(package.0.join("dist/api.d.ts")).unwrap();
    assert!(declarations.contains("export declare function add(x: number, y: number): number;\n"));
    let output = call(
        &package,
        r#"import * as api from "./dist/api.js"
const total: number = api.add(1, 2)
const first: string = api.firstOr("none", ["a", "b"])
const user: api.User = api.user("Mio", 3)
const half = await api.halve(8)
const odd = await api.halve(3)
let rejected = ""
try { api.add(1.5, 2) } catch (error) { rejected = (error as Error).name }
console.log(JSON.stringify([total, api.answer(), first, api.nameOf(user), user.age]))
console.log(JSON.stringify([api.area({ tag: "Circle", value: 2 }), api.area({ tag: "Empty" })]))
console.log(JSON.stringify([half, odd, rejected, api.delete(3)]))
"#,
    );
    assert_eq!(
        output,
        "[3,42,\"a\",\"Mio\",3]\n[{\"tag\":\"Just\",\"value\":4},{\"tag\":\"Nothing\"}]\n[{\"tag\":\"Right\",\"value\":4},{\"tag\":\"Left\",\"value\":\"odd\"},\"HostValueError\",2]\n"
    );
}

#[test]
fn modules_share_the_types_they_pass_to_each_other() {
    let package = package(
        "shared",
        "[run]\nentry = \"main\"\n\n[exports]\n\"make\" = \"deep/make\"\n\"read\" = \"read\"\n\"again\" = \"read\"\n",
        &[
            ("model.ssrg", "pub struct User { name: String }\n"),
            ("deep/make.ssrg", "import { User } from \"../model\"\npub fn make name: String -> User = User { name: name }\n"),
            ("read.ssrg", "import { User } from \"./model\"\npub fn read user: User -> String = user.name\n"),
            ("main.ssrg", "pub effect fn main -> Unit with Console fails ConsoleError = println \"main\"\n"),
        ],
    );
    for profile in ["development", "release"] {
        success(&seseragi(
            &package.0,
            &[
                "build",
                ".",
                "--emit",
                "library",
                "--profile",
                profile,
                "--out-dir",
                "dist",
            ],
        ));
        let output = call(
            &package,
            "import { make } from \"./dist/deep/make.js\"\nimport { read } from \"./dist/read.js\"\nconsole.log(read(make(\"Mio\")))\n",
        );
        assert_eq!(output, "Mio\n", "{profile}");
    }
}

/// `lib` only gathers other modules, and `a` imports a part of `b`.
#[test]
fn a_facade_exports_the_functions_of_other_modules() {
    let package = package(
        "facade",
        "[exports]\n\".\" = \"lib\"\n\"a\" = \"a\"\n\"b\" = \"b\"\n",
        &[
            ("lib.ssrg", "pub import { User, make as makeUser } from \"./b\"\npub import { double } from \"./a\"\npub fn name user: User -> String = user.name\n"),
            ("a.ssrg", "import { one } from \"./b\"\npub fn double value: Int -> Int = value * 2 * one ()\n"),
            ("b.ssrg", "pub struct User { name: String }\npub fn make name: String -> User = User { name: name }\npub fn one _unit: Unit -> Int = 1\nimpl User {\n  pub fn shout self: User -> String = self.name\n}\n"),
        ],
    );
    for profile in ["development", "release"] {
        success(&seseragi(
            &package.0,
            &["build", ".", "--profile", profile, "--out-dir", "dist"],
        ));
        let output = call(
            &package,
            "import * as lib from \"./dist/lib.js\"\nimport { make, one } from \"./dist/b.js\"\nconst user: lib.User = make(\"Mio\")\nconsole.log(lib.name(user), lib.name(lib.makeUser(\"Rin\")), lib.double(2), one(), Object.keys(lib).join())\n",
        );
        assert_eq!(output, "Mio Rin 4 1 double,makeUser,name\n", "{profile}");
    }
}

#[test]
fn a_public_foreign_block_with_only_types_is_allowed() {
    let package = package(
        "foreign-types",
        "[exports]\n\".\" = \"api\"\n",
        &[
            ("api.ssrg", "pub foreign \"typescript\" from \"../host/api.mjs\" {\n  opaque type Handle\n}\npub fn one _unit: Unit -> Int = 1\n"),
        ],
    );
    success(&seseragi(&package.0, &["build", ".", "--out-dir", "dist"]));
    let output = call(
        &package,
        "import { one } from \"./dist/api.js\"\nconsole.log(one())\n",
    );
    assert_eq!(output, "1\n");
}

#[test]
fn unsupported_public_functions_stop_the_build() {
    for (name, source, reason, primary) in [
        (
            "trait",
            "pub fn same<A> left: A -> right: A -> Bool\nwhere Eq<A> =\n  left == right\n",
            "has no setting for it",
            ":2:7",
        ),
        (
            "environment",
            "pub effect fn hello -> Unit with Console fails ConsoleError = println \"x\"\n",
            "environment is not empty",
            ":1:",
        ),
        (
            "function",
            "pub fn apply f: (Int -> Int) -> Array<Int -> Int> = [f]\n",
            "function value",
            ":1:",
        ),
        ("function-nested", "alias Table = { run: Int -> Int }\npub fn apply table: Table -> value: Int -> Int = table.run value\n", "function value", ":2:"),
        ("function-parameter", "pub fn apply f: ((Int -> Int) -> Int) -> Int = f (\\x -> x)\n", "function value", ":1:"),
        ("function-effect", "pub fn count f: (Int -> Effect<{}, String, Int>) -> Int = 1\n", "Effect", ":1:"),
        ("function-inference", "pub fn count<A> f: (A -> Int) -> Int = 1\n", "cannot infer", ":1:"),
        ("operator", "pub operator infixl 6 <+> left: Int -> right: Int -> Int = left + right\npub fn one _unit: Unit -> Int = 1\n", "operator has no name", ":1:"),
        ("value", "pub let size: Int = 1\n", "only functions are exported", ":1:"),
        ("standard", "pub import { fromInt } from \"std/float\"\n", "package's modules", ":1:"),
        ("foreign", "pub foreign \"typescript\" from \"../host/api.mjs\" {\n  opaque type Handle\n  task fn open name: String -> Handle\n}\n", "foreign value", ":3:"),
        ("foreign-namespace", "pub foreign \"typescript\" from \"../host/api.mjs\" {\n  namespace files = \"Files\" {\n    task fn open name: String -> String\n  }\n}\n", "foreign value", ":3:"),
        (
            "inference",
            "pub fn none<A> _unit: Unit -> Maybe<A> = Nothing\n",
            "cannot infer",
            ":1:",
        ),
    ] {
        let package = package(
            name,
            "[exports]\n\".\" = \"api\"\n",
            &[("api.ssrg", source)],
        );
        let output = seseragi(&package.0, &["build", ".", "--out-dir", "dist"]);
        let error = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(output.status.code(), Some(2), "{name}: {error}");
        assert!(
            error.contains("SES-F0104") && error.contains(reason),
            "{name}: {error}"
        );
        assert!(error.contains(primary), "{name}: {error}");
        assert!(!package.0.join("dist").exists(), "{name}");
    }
}

#[test]
fn a_constraint_is_reported_where_the_fixture_expects_it() {
    let fixture = repository().join("examples/spec/fixtures/projects/typescript-abi-constrained");
    let package = package(
        "constrained",
        "[exports]\n\".\" = \"api\"\n",
        &[(
            "api.ssrg",
            &fs::read_to_string(fixture.join("src/api.ssrg")).unwrap(),
        )],
    );
    let output = seseragi(&package.0, &["build", ".", "--diagnostic-format", "json"]);
    assert_eq!(output.status.code(), Some(2));
    let error = String::from_utf8(output.stderr).unwrap();
    let actual: serde_json::Value = serde_json::from_str(&error).unwrap();
    assert!(error.contains("SES-F0104"), "{error}");
    assert!(actual.to_string().contains("\"start\":54"), "{error}");
    assert!(!package.0.join("dist").exists());
}

#[test]
fn a_name_the_package_already_writes_stops_the_build() {
    let package = package(
        "collision",
        "[exports]\n\"a\" = \"library-types\"\n\"b\" = \"other\"\n",
        &[
            (
                "library-types.ssrg",
                "pub struct User { name: String }\npub fn name user: User -> String = user.name\n",
            ),
            ("other.ssrg", "pub fn one _unit: Unit -> Int = 1\n"),
        ],
    );
    for emit in ["library", "declarations"] {
        let output = seseragi(
            &package.0,
            &["build", ".", "--emit", emit, "--out-dir", "dist"],
        );
        let error = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(
            !output.status.success() && error.contains("library-types.d.ts"),
            "{error}"
        );
        assert!(!package.0.join("dist").exists(), "{emit}");
    }
}

#[test]
fn declarations_alone_match_the_specified_form() {
    let fixture = repository().join("examples/spec/fixtures/projects/typescript-abi-generic");
    let package = package(
        "declarations",
        "[exports]\n\".\" = \"api\"\n",
        &[(
            "api.ssrg",
            &fs::read_to_string(fixture.join("src/api.ssrg")).unwrap(),
        )],
    );
    success(&seseragi(
        &package.0,
        &["build", ".", "--emit", "declarations", "--out-dir", "dist"],
    ));
    assert_eq!(
        fs::read_to_string(package.0.join("dist/api.d.ts")).unwrap(),
        fs::read_to_string(fixture.join("expected/api.d.ts")).unwrap()
    );
    assert!(!package.0.join("dist/api.js").exists());
}

const TRAITS: &str = r#"
[tool.typescript-abi.traits."std/prelude::Eq"]
name = "EqDictionary"

[tool.typescript-abi.traits."std/prelude::Eq".methods]
eq = "equals"

[tool.typescript-abi.traits."std/prelude::Ord"]
name = "OrdDictionary"

[tool.typescript-abi.traits."std/prelude::Ord".methods]
compare = "compare"

[tool.typescript-abi.traits."self/api::Size"]
name = "SizeDictionary"

[tool.typescript-abi.traits."self/api::Size".methods]
size = "size"
limit = "limit"
"#;

const DICTIONARIES: &str = r#"pub struct Item { count: Int }
pub trait Size<A> {
  fn size value: A -> Item
  fn limit _unit: Unit -> A
}
pub fn same<A> left: A -> right: A -> Bool
where Eq<A> =
  left == right
pub fn largest<A> left: A -> right: A -> A
where Ord<A> =
  if left == right || left > right then left else right
pub fn total<A, B> left: A -> right: B -> Int
where Size<A>, Eq<B> =
  if right == right then (size left).count else 0
pub fn most<A> _unit: Unit -> A
where Size<A> =
  limit ()
pub effect fn check<A> left: A -> right: A -> Bool fails String
where Eq<A> =
  if left == right then succeed True else fail "different"
"#;

#[test]
fn dictionaries_come_from_the_caller() {
    let package = package(
        "dictionaries",
        &format!("[exports]\n\".\" = \"api\"\n{TRAITS}"),
        &[("api.ssrg", DICTIONARIES)],
    );
    success(&seseragi(&package.0, &["build", ".", "--out-dir", "dist"]));
    let declarations = fs::read_to_string(package.0.join("dist/api.d.ts")).unwrap();
    for expected in [
        "export type EqDictionary<A> = { readonly equals: (argument0: A, argument1: A) => boolean }\n",
        "export type OrdDictionary<A> = EqDictionary<A> & { readonly compare: ",
        "export declare function same<A>(eq: EqDictionary<A>, left: A, right: A): boolean;\n",
        "export declare function total<A, B>(size: SizeDictionary<A>, eq: EqDictionary<B>, left: A, right: B): number;\n",
        "export declare function most<A>(size: SizeDictionary<A>): A;\n",
    ] {
        assert!(declarations.contains(expected), "{expected}\n{declarations}");
    }
    let output = call(
        &package,
        r#"import * as api from "./dist/api.js"
type User = { id: number; at: Date }
const eq: api.EqDictionary<User> = { equals: (left, right) => left.id === right.id }
const ord: api.OrdDictionary<User> = {
  ...eq,
  compare: (left, right) => ({ tag: left.id < right.id ? "Less" : left.id > right.id ? "Greater" : "Equal" }),
}
const a: User = { id: 1, at: new Date(0) }
const b: User = { id: 2, at: new Date(0) }
console.log(api.same(eq, a, { ...a }), api.same(eq, a, b), api.largest(ord, a, b) === b)
const item = { size: () => { throw new RangeError("own") }, limit: () => a }
console.log(api.most(item) === a)
try { api.total(item, eq, a, b) } catch (error) { console.log((error as Error).name) }
const wrong = { equals: () => "secret" } as unknown as api.EqDictionary<User>
for (const run of [() => api.same(wrong, a, b), () => api.same({} as api.EqDictionary<User>, a, b)]) {
  try { run() } catch (error) { console.log(String(error)) }
}
console.log(JSON.stringify([await api.check(eq, a, a), await api.check(eq, a, b)]))
console.log(await api.check(wrong, a, b).catch((error) => String(error)))
"#,
    );
    assert_eq!(
        output,
        "true false true\ntrue\nRangeError\nHostValueError: same arguments[0].equals result must be a boolean\nHostValueError: arguments[0].equals must be a function\n[{\"tag\":\"Right\",\"value\":true},{\"tag\":\"Left\",\"value\":\"different\"}]\nHostValueError: check arguments[0].equals result must be a boolean\n"
    );
    let manifest: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(package.0.join("dist/artifact-manifest.json")).unwrap(),
    )
    .unwrap();
    let record = &manifest["typescriptAbi"];
    assert_eq!(record["traits"].as_array().unwrap().len(), 3, "{record}");
    assert!(record["digest"].is_string() && record["generatorVersion"].is_string());
}

#[test]
fn a_trait_of_a_dependency_is_named_as_an_import() {
    let manifest = "[exports]\n\".\" = \"api\"\n\n[dependencies]\nshapes = { package = \"test/shapes\", path = \"dep\" }\n\n[tool.typescript-abi.traits.\"shapes::Area\"]\nname = \"AreaDictionary\"\nmethods = { area = \"area\" }\n";
    let root = package(
        "dependency-base",
        "[exports]\n\".\" = \"api\"\n",
        &[("api.ssrg", "pub fn one _unit: Unit -> Int = 1\n")],
    );
    fs::create_dir_all(root.0.join("dep/src")).unwrap();
    fs::write(
        root.0.join("dep/seseragi.toml"),
        "[package]\nname = \"test/shapes\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n\n[exports]\n\".\" = \"lib\"\n",
    )
    .unwrap();
    fs::write(
        root.0.join("dep/src/lib.ssrg"),
        "pub import { Area, measure } from \"./model\"\n",
    )
    .unwrap();
    fs::write(
        root.0.join("dep/src/model.ssrg"),
        "pub trait Area<A> { fn area value: A -> Int }\npub fn measure<A> value: A -> Int\nwhere Area<A> =\n  area value\n",
    )
    .unwrap();
    fs::write(
        root.0.join("seseragi.toml"),
        format!("[package]\nname = \"test/library\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n\n{manifest}"),
    )
    .unwrap();
    fs::write(
        root.0.join("src/api.ssrg"),
        "import { Area, measure } from \"shapes\"\npub fn twice<A> value: A -> Int\nwhere Area<A> =\n  measure value * 2\n",
    )
    .unwrap();
    success(&seseragi(&root.0, &["lock", "update", "."]));
    success(&seseragi(&root.0, &["build", ".", "--out-dir", "dist"]));
    let output = call(
        &root,
        "import { twice } from \"./dist/api.js\"\nconsole.log(twice({ area: (value: string) => value.length }, \"abc\"))\n",
    );
    assert_eq!(output, "6\n");
}

#[test]
fn wrong_trait_settings_name_their_key() {
    let eq = "[tool.typescript-abi.traits.\"std/prelude::Eq\"]\nname = \"EqDictionary\"\n";
    for (name, settings, reason) in [
        ("unknown-trait", "[tool.typescript-abi.traits.\"std/prelude::Equal\"]\nname = \"E\"\n".to_owned(), "std/prelude::Equal"),
        ("unknown-self", "[tool.typescript-abi.traits.\"self/api::Missing\"]\nname = \"E\"\n".to_owned(), "self/api::Missing"),
        ("undeclared",
            "[tool.typescript-abi.traits.\"other::Area\"]\nname = \"E\"\n".to_owned(),
            "undeclared dependency `other`",
        ),
        (
            "type-clash",
            eq.replace("EqDictionary", "Item") + "methods = { eq = \"equals\" }\n",
            "also a type of the package",
        ),
        (
            "missing-method", eq.to_owned(), "no name for `eq`"),
        ("unknown-method", format!("{eq}methods = {{ eq = \"equals\", ne = \"not\" }}\n"), "no method `ne`"),
        ("type-name", eq.replace("EqDictionary", "not a name") + "methods = { eq = \"equals\" }\n", "not a name"),
        ("parent-name", format!("{eq}methods = {{ eq = \"run\" }}\n[tool.typescript-abi.traits.\"std/prelude::Ord\"]\nname = \"OrdDictionary\"\nmethods = {{ compare = \"run\" }}\n"), "both named"),
    ] {
        let package = package(
            name,
            &format!("[exports]\n\".\" = \"api\"\n\n{settings}"),
            &[(
                "api.ssrg",
                "pub struct Item { count: Int }\npub fn same<A> left: A -> right: A -> Item\nwhere Eq<A> =\n  Item { count: if left == right then 1 else 0 }\n",
            )],
        );
        let output = seseragi(&package.0, &["build", ".", "--out-dir", "dist"]);
        let error = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(!output.status.success(), "{name}");
        assert!(error.contains("seseragi.toml") && error.contains(reason), "{name}: {error}");
        assert!(!package.0.join("dist").exists(), "{name}");
    }
}

#[test]
fn a_method_that_returns_an_effect_stops_the_build() {
    let package = package(
        "effect-method",
        "[exports]\n\".\" = \"api\"\n\n[tool.typescript-abi.traits.\"self/api::Load\"]\nname = \"LoadDictionary\"\nmethods = { load = \"load\" }\n",
        &[(
            "api.ssrg",
            "pub trait Load<A> { fn load value: A -> Effect<{}, String, Int> }\npub effect fn run<A> value: A -> Int fails String\nwhere Load<A> =\n  load value\n",
        )],
    );
    let output = seseragi(&package.0, &["build", ".", "--out-dir", "dist"]);
    let error = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        error.contains("SES-F0104") && error.contains("returns an Effect"),
        "{error}"
    );
}

#[test]
fn a_constraint_without_a_usable_setting_stops_the_build() {
    let ord = "[tool.typescript-abi.traits.\"std/prelude::Ord\"]\nname = \"OrdDictionary\"\nmethods = { compare = \"compare\" }\n";
    let functor = "[tool.typescript-abi.traits.\"std/prelude::Functor\"]\nname = \"FunctorDictionary\"\nmethods = { map = \"map\" }\n";
    for (name, settings, source, reason) in [
        ("no-parent", ord, "pub fn first<A> left: A -> right: A -> Bool\nwhere Ord<A> =\n  left < right\n", "`Eq`"),
        ("constructor", functor, "pub fn same<F<_>> value: F<Int> -> F<Int>\nwhere Functor<F> =\n  map (\\x -> x) value\n", "type"),
        ("nested", ord, "pub fn same<A> left: Array<A> -> right: Array<A> -> Bool\nwhere Eq<Array<A>> =\n  left == right\n", "type parameters"),
    ] {
        let package = package(
            name,
            &format!("[exports]\n\".\" = \"api\"\n\n{settings}"),
            &[("api.ssrg", source)],
        );
        let output = seseragi(&package.0, &["build", ".", "--out-dir", "dist"]);
        let error = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(
            error.contains("SES-F0104") && error.contains(":2:7") && error.contains(reason),
            "{name}: {error}"
        );
    }
}

#[test]
fn dictionaries_join_parents_and_keep_the_order_of_type_arguments() {
    let mut settings = String::from("[exports]\n\".\" = \"api\"\n\n[tool.typescript-abi.traits.\"std/prelude::Add\"]\nname = \"AddDictionary\"\nmethods = { add = \"plus\" }\n");
    for (name, method) in [
        ("Base", "base"),
        ("Left", "left"),
        ("Right", "right"),
        ("Both", "both"),
    ] {
        settings.push_str(&format!("[tool.typescript-abi.traits.\"self/api::{name}\"]\nname = \"{name}Dictionary\"\nmethods = {{ {method} = \"{method}\" }}\n"));
    }
    let package = package(
        "joined",
        &settings,
        &[(
            "api.ssrg",
            "pub trait Base<A> { fn base value: A -> Int }\npub trait Left<A> where Base<A> { fn left value: A -> Int }\npub trait Right<A> where Base<A> { fn right value: A -> Int }\npub trait Both<A> where Left<A>, Right<A> { fn both value: A -> Int }\npub fn all<A> both: A -> Int\nwhere Both<A> =\n  base both\npub fn sum<L, R, O> add: L -> right: R -> O\nwhere Add<L, R, O> =\n  add + right\n",
        )],
    );
    success(&seseragi(&package.0, &["build", ".", "--out-dir", "dist"]));
    let declarations = fs::read_to_string(package.0.join("dist/api.d.ts")).unwrap();
    for expected in [
        "export type BothDictionary<A> = LeftDictionary<A> & RightDictionary<A> & { readonly both: ",
        "all<A>(both_2: BothDictionary<A>, both: A): number;",
        "sum<L, R, O>(add_2: AddDictionary<L, R, O>, add: L, right: R): O;",
    ] {
        assert!(declarations.contains(expected), "{expected}\n{declarations}");
    }
    let output = call(
        &package,
        r#"import { all, sum } from "./dist/api.js"
const size = (value: string) => value.length
console.log(all({ base: size, left: size, right: size, both: size }, "abc"))
console.log(sum({ plus: (left: string, right: number) => [left, right] as const }, "a", 1).join())
"#,
    );
    assert_eq!(output, "3\na,1\n");
}

#[test]
fn functions_come_from_the_caller() {
    let package = package(
        "callbacks",
        "[exports]\n\".\" = \"api\"\n",
        &[(
            "api.ssrg",
            r#"alias Rule = Int -> Int -> Bool
pub opaque struct Check { rule: Int -> Int -> Bool }
pub fn mapAll<A, B> convert: (A -> B) -> values: Array<A> -> Array<B> =
  map convert values
pub fn test rule: Rule -> value: Int -> Bool = {
  let half = rule 1
  half value
}
pub fn make rule: Rule -> Check = Check { rule: rule }
pub fn use check: Check -> Bool = check.rule 1 2
pub fn lazy make: (Unit -> Int) -> Int = make ()
pub effect fn later convert: (Int -> Int) -> value: Int -> Int fails String =
  succeed (convert value)
"#,
        )],
    );
    success(&seseragi(&package.0, &["build", ".", "--out-dir", "dist"]));
    let declarations = fs::read_to_string(package.0.join("dist/api.d.ts")).unwrap();
    for expected in [
        "mapAll<A, B>(convert: (argument0: A) => B, values: ",
        "test(rule: (argument0: number, argument1: number) => boolean, value: number): boolean;",
        "lazy(make: () => number): number;",
    ] {
        assert!(
            declarations.contains(expected),
            "{expected}\n{declarations}"
        );
    }
    let output = call(
        &package,
        r#"import * as api from "./dist/api.js"
console.log(api.mapAll((n) => n.toFixed(1), [1, 2]).join(), api.test((a, b) => a < b, 2), api.lazy(() => 4))
console.log(api.mapAll((n: number) => api.lazy(() => n + 1), [1, 2]).join())
const wrong = (() => "secret") as unknown as () => boolean
const check = api.make(wrong)
const own = new RangeError("own")
const fail = () => { throw own }
for (const run of [() => api.use(check), () => api.test(1 as never, 2)]) {
  try { run() } catch (error) { console.log(String(error)) }
}
try { api.lazy(fail) } catch (error) { console.log(error === own) }
console.log(JSON.stringify(await api.later((n) => n * 2, 3)))
console.log(await api.later(fail, 3).catch((error) => error === own))
"#,
    );
    assert_eq!(
        output,
        "1.0,2.0 true 4\n2,3\nHostValueError: make arguments[0] result must be a boolean\nHostValueError: arguments[0] must be a function\ntrue\n{\"tag\":\"Right\",\"value\":6}\ntrue\n"
    );
}

/// A type parameter takes another name when a dictionary has its name.
#[test]
fn a_dictionary_can_have_the_name_of_a_type_parameter() {
    let package = package(
        "dictionary-name",
        "[exports]\n\".\" = \"api\"\n\n[tool.typescript-abi.traits.\"std/prelude::Eq\"]\nname = \"A\"\nmethods = { eq = \"equals\" }\n",
        &[(
            "api.ssrg",
            "pub fn same<A> left: A -> right: A -> Bool\nwhere Eq<A> =\n  left == right\n",
        )],
    );
    success(&seseragi(&package.0, &["build", ".", "--out-dir", "dist"]));
    let output = call(
        &package,
        "import { same, type A } from \"./dist/api.js\"\nconst eq: A<number> = { equals: (left, right) => left === right }\nconsole.log(same(eq, 1, 1))\n",
    );
    assert_eq!(output, "true\n");
}

/// Only the Host Embedding declarations use these names themselves.
#[test]
fn types_keep_names_that_only_host_embedding_reserves() {
    let package = package(
        "type-names",
        "[exports]\n\".\" = \"api\"\n",
        &[(
            "api.ssrg",
            "pub struct Error { message: String }\npub type HostRuntime = | Ready Error | Stopped\npub fn failed message: String -> HostRuntime = Ready (Error { message: message })\npub fn explain runtime: HostRuntime -> String = match runtime {\n  Ready error -> error.message\n  Stopped -> \"stopped\"\n}\n",
        )],
    );
    success(&seseragi(&package.0, &["build", "."]));
    let output = call(
        &package,
        r#"import { explain, failed, type Error, type HostRuntime } from "./dist/api.js"

const runtime: HostRuntime = failed("offline")
const message = (error: Error): string => error.message
console.log(explain(runtime), runtime.tag === "Ready" ? message(runtime.value) : "")
"#,
    );
    assert_eq!(output, "offline offline\n");
}

#[test]
fn a_stale_lockfile_stops_a_locked_build() {
    let package = package(
        "locked",
        "[exports]\n\".\" = \"api\"\n",
        &[("api.ssrg", "pub fn one _unit: Unit -> Int = 1\n")],
    );
    let manifest = package.0.join("seseragi.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, text.replace("0.0.0", "0.0.1")).unwrap();
    let output = seseragi(&package.0, &["build", ".", "--locked"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(!package.0.join("dist").exists());
    success(&seseragi(&package.0, &["lock", "update", "."]));
    success(&seseragi(&package.0, &["build", ".", "--locked"]));
}
