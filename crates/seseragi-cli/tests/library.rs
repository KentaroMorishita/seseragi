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

#[test]
fn unsupported_public_functions_stop_the_build() {
    for (name, source, reason, primary) in [
        (
            "trait",
            "pub fn same<A> left: A -> right: A -> Bool\nwhere Eq<A> =\n  left == right\n",
            "trait constraint",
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
            "pub fn apply f: (Int -> Int) -> value: Int -> Int = f value\n",
            "function value",
            ":1:",
        ),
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
    let output = seseragi(&package.0, &["build", ".", "--out-dir", "dist"]);
    let error = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        !output.status.success() && error.contains("library-types.d.ts"),
        "{error}"
    );
    assert!(!package.0.join("dist").exists());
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
