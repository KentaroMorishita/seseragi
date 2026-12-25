//! Runs project fixtures the way a user runs them and compares the result
//! with `project.expect.json`.

#[allow(dead_code)]
#[path = "support/generic_impl_process.rs"]
mod process;

use process::{bounded, successful};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_seseragi"))
}

/// Copies a fixture, so that the lock file does not stay in the repository.
fn copied(name: &str, directory: &Path) -> (PathBuf, Value) {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/spec/fixtures/projects")
        .join(name);
    let package = directory.join(name);
    copy(&fixture, &package);
    let expected =
        serde_json::from_str(&fs::read_to_string(package.join("project.expect.json")).unwrap())
            .unwrap();
    (package, expected)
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

#[test]
fn runs_the_fixtures_that_expect_an_output() {
    for name in [
        "imported-derived-show-debug",
        "modules-reexport-run",
        "signal-transaction-lifetime",
    ] {
        let directory = tempfile::tempdir().unwrap();
        let (package, expected) = copied(name, directory.path());
        successful(bounded(
            cli().args(["lock", "update"]).arg(&package),
            directory.path(),
        ));
        for profile in ["development", "release"] {
            let output = successful(bounded(
                cli().args(["run", "--profile", profile]).arg(&package),
                directory.path(),
            ));
            assert_eq!(
                String::from_utf8(output.stdout).unwrap(),
                fs::read_to_string(package.join(expected["stdout"].as_str().unwrap())).unwrap(),
                "{name} {profile}"
            );
        }
    }
}

#[test]
fn reports_the_diagnostics_that_a_fixture_expects() {
    for name in [
        "modules-cycle",
        "modules-private-access",
        "package-invalid-manifest",
        "package-undeclared-dependency",
    ] {
        let directory = tempfile::tempdir().unwrap();
        let (package, expected) = copied(name, directory.path());
        let output = bounded(
            cli()
                .args(["lint", "--diagnostic-format", "json"])
                .arg(&package),
            directory.path(),
        );
        assert!(!output.status.success(), "{name}");
        let text =
            String::from_utf8(output.stderr).unwrap() + &String::from_utf8(output.stdout).unwrap();
        let actual: Value = serde_json::from_str(text.trim())
            .unwrap_or_else(|error| panic!("{name}: {error}\n{text}"));
        let found = actual["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|document| {
                let source = document["path"].as_str().unwrap();
                document["diagnostics"]["diagnostics"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(move |diagnostic| (source, diagnostic))
            })
            .collect::<Vec<_>>();
        let wanted = expected["diagnostics"].as_array().unwrap();
        assert_eq!(found.len(), wanted.len(), "{name}: {text}");
        for ((source, found), wanted) in found.iter().zip(wanted) {
            let file = wanted["file"].as_str().unwrap();
            assert!(Path::new(source).ends_with(file), "{name}: {source}");
            assert_eq!(found["code"], wanted["code"], "{name}");
            let (start, end) = (
                wanted["primary"]["start"].as_u64().unwrap(),
                wanted["primary"]["end"].as_u64().unwrap(),
            );
            assert_eq!(found["primary"]["start"], start, "{name}");
            assert_eq!(found["primary"]["end"], end, "{name}");
            let written = fs::read_to_string(package.join(file)).unwrap();
            assert_eq!(
                &written[start as usize..end as usize],
                wanted["primary"]["text"].as_str().unwrap(),
                "{name}"
            );
        }
    }
}
