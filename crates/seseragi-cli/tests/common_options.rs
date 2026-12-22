//! The compiler options of spec 12.19 that `run`, `build` and `doc` share:
//! `--diagnostic-format`, `--deny-warnings` and `doc --output`.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

/// A program whose only diagnostic is a Warning (`SES-L0101`).
const WARNING_PROGRAM: &str = r#"import * as html from "std/web/html"
import * as svg from "std/web/svg"

pub effect fn main = do {
  let broken: svg.Svg<Unit> = svg.rect { x: 1.0, widht: 2.0 }
  println (html.renderToString (svg.toHtml broken))
}
"#;

const CLEAN_PROGRAM: &str = "pub effect fn main = println \"clean\"\n";

fn seseragi(directory: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(arguments)
        .current_dir(directory)
        .output()
        .unwrap()
}

fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn package(root: &Path, main: &str) {
    write(
        &root.join("seseragi.toml"),
        "[package]\nname = \"fixture/app\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n\n[run]\nentry = \"main\"\ntarget = \"process\"\n",
    );
    write(&root.join("src/main.ssrg"), main);
    let locked = seseragi(root, &["lock", "update", "."]);
    assert!(locked.status.success(), "{locked:?}");
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn deny_warnings_stops_a_single_file_before_output_or_execution() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(&root.join("warn.ssrg"), WARNING_PROGRAM);
    write(&root.join("clean.ssrg"), CLEAN_PROGRAM);

    let built = seseragi(root, &["build", "warn.ssrg", "--out-dir", "plain"]);
    assert_eq!(built.status.code(), Some(0), "{built:?}");
    assert!(stderr(&built).contains("warning[SES-L0101]"));

    let denied = seseragi(
        root,
        &[
            "build",
            "warn.ssrg",
            "--out-dir",
            "denied",
            "--deny-warnings",
        ],
    );
    assert_eq!(denied.status.code(), Some(1), "{denied:?}");
    assert!(stderr(&denied).contains("warning[SES-L0101]"));
    assert!(!root.join("denied").exists());

    let ran = seseragi(root, &["run", "warn.ssrg", "--deny-warnings"]);
    assert_eq!(ran.status.code(), Some(1), "{ran:?}");
    assert!(ran.stdout.is_empty(), "the program must not start");

    let clean = seseragi(
        root,
        &[
            "build",
            "clean.ssrg",
            "--out-dir",
            "clean",
            "--deny-warnings",
        ],
    );
    assert_eq!(clean.status.code(), Some(0), "{clean:?}");
    assert!(root.join("clean").exists());
}

#[test]
fn packages_report_warnings_and_deny_them_like_a_single_file() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    package(root, WARNING_PROGRAM);

    let ran = seseragi(root, &["run", "."]);
    assert_eq!(ran.status.code(), Some(0), "{ran:?}");
    assert!(stderr(&ran).contains("warning[SES-L0101]"), "{ran:?}");
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        "<rect x=\"1\"></rect>\n"
    );

    let denied = seseragi(root, &["run", ".", "--deny-warnings"]);
    assert_eq!(denied.status.code(), Some(1), "{denied:?}");
    assert!(denied.stdout.is_empty());

    let built = seseragi(root, &["build", ".", "--out-dir", "out", "--deny-warnings"]);
    assert_eq!(built.status.code(), Some(1), "{built:?}");
    assert!(!root.join("out").exists());

    let json = seseragi(
        root,
        &[
            "build",
            ".",
            "--out-dir",
            "out",
            "--diagnostic-format",
            "json",
        ],
    );
    assert_eq!(json.status.code(), Some(0), "{json:?}");
    let report: serde_json::Value = serde_json::from_slice(&json.stderr).unwrap();
    assert_eq!(report["schema"], 1);
    assert_eq!(
        report["diagnostics"][0]["diagnostics"]["diagnostics"][0]["code"],
        "SES-L0101"
    );
}

#[test]
fn build_reports_compile_errors_as_json() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(
        &root.join("broken.ssrg"),
        "pub effect fn main = println missing\n",
    );
    let output = seseragi(
        root,
        &["build", "broken.ssrg", "--diagnostic-format", "json"],
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(report["diagnostics"][0]["path"], "broken.ssrg");
    assert_eq!(
        report["diagnostics"][0]["diagnostics"]["diagnostics"][0]["severity"],
        "Error"
    );
}

#[test]
fn options_are_checked_before_the_command_starts() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(&root.join("clean.ssrg"), CLEAN_PROGRAM);
    for arguments in [
        vec!["build", "clean.ssrg", "--deny-warnings", "--deny-warnings"],
        vec!["build", "clean.ssrg", "--diagnostic-format", "human"],
        vec!["run", "clean.ssrg", "--deny-warnings", "--deny-warnings"],
        // The native and wasm builds print their own text diagnostics.
        vec![
            "build",
            "clean.ssrg",
            "--target",
            "native",
            "--deny-warnings",
        ],
        vec![
            "build",
            "clean.ssrg",
            "--target",
            "native",
            "--diagnostic-format",
            "json",
        ],
        vec!["run", "clean.ssrg", "--target", "native", "--deny-warnings"],
    ] {
        let output = seseragi(root, &arguments);
        assert_eq!(output.status.code(), Some(2), "{arguments:?}: {output:?}");
        assert!(!root.join("dist").exists(), "{arguments:?}");
    }
}

#[test]
fn doc_writes_to_the_output_directory_inside_the_package() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    package(
        root,
        "/// Adds one.\npub fn next value: Int -> Int = value + 1\n\npub effect fn main = println (show (next 1))\n",
    );
    let output = seseragi(root, &["doc", ".", "--output", "./site/api/"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(root.join("site/api/index.html").is_file());
    assert!(!root.join("dist/doc").exists());

    for value in ["../outside", "site/../../outside", "/absolute", ".", ""] {
        let rejected = seseragi(root, &["doc", ".", "--output", value]);
        assert_eq!(rejected.status.code(), Some(2), "{value:?}: {rejected:?}");
    }
    assert!(!root.parent().unwrap().join("outside").exists());
    let twice = seseragi(root, &["doc", ".", "--output", "a", "--output", "b"]);
    assert_eq!(twice.status.code(), Some(2));
}
