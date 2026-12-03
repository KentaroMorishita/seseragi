//! A native program calls a direct dependency's Rust provider through the
//! Rust Provider Runtime ABI (spec 15.56–15.62).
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

const FIXTURE: &str = "examples/spec/fixtures/rust-provider-projects/fixed-clock";
const PROVIDER: &str = "vendor/fixed-clock/native/clock";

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
    let package = root.join("app");
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(FIXTURE),
        &package,
    );
    package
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

#[test]
fn a_dependency_clock_provider_runs_through_the_abi() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    lock(&package);
    let lock_text = fs::read_to_string(package.join("seseragi.lock")).unwrap();
    assert!(lock_text.contains("provider = \"acceptance/fixed-clock#clock\""));
    assert!(lock_text.contains("entry_module = \"acceptance/fixed-clock/native/clock\""));
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(package.join("out/rust-backend.json")).unwrap()).unwrap();
    let clock = metadata["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|receipt| receipt["service"] == "std/clock::Clock")
        .unwrap();
    assert_eq!(clock["provider"], "acceptance/fixed-clock#clock");
    assert_eq!(clock["selection"], "explicit");
}

#[test]
fn a_registration_that_misses_a_used_operation_stops_before_main() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    let library = package.join(PROVIDER).join("src/lib.rs");
    let source = fs::read_to_string(&library).unwrap();
    let without_sleep = source
        .split("        .one_shot(\"sleep\"")
        .next()
        .unwrap()
        .to_owned()
        + "}\n";
    fs::write(&library, without_sleep).unwrap();
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert_eq!(run.status.code(), Some(2), "{run:?}");
    assert!(run.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("acceptance/fixed-clock#clock") && stderr.contains("sleep has no handler"),
        "{stderr}"
    );
}

#[test]
fn provider_crates_are_checked_before_cargo_runs() {
    for (case, replace, code) in [
        ("abi-major", "seseragi-provider-abi = \"2\"", "SES-K0205"),
        (
            "internal-crate",
            "seseragi-provider-abi = \"1\"\nseseragi-native-runtime = \"0\"",
            "SES-K0205",
        ),
        (
            "other-dependency",
            "seseragi-provider-abi = \"1\"\nitoa = \"1\"",
            "SES-K0206",
        ),
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let package = fixture(scratch.path());
        let manifest = package.join(PROVIDER).join("Cargo.toml");
        let text = fs::read_to_string(&manifest)
            .unwrap()
            .replace("seseragi-provider-abi = \"1\"", replace);
        fs::write(&manifest, text).unwrap();
        lock(&package);
        let built = build(&package);
        assert_eq!(built.status.code(), Some(2), "{case}: {built:?}");
        let stderr = String::from_utf8_lossy(&built.stderr);
        assert!(stderr.contains(code), "{case}: {stderr}");
        assert!(!package.join("out").exists(), "{case}");
    }
}

#[test]
fn a_rust_provider_of_another_service_is_not_called_yet() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    let artifact = package.join("vendor/fixed-clock/providers/clock.json");
    let text = fs::read_to_string(&artifact)
        .unwrap()
        .replace("\"std/clock::Clock\"", "\"std/random::Random\"");
    fs::write(&artifact, text).unwrap();
    lock(&package);
    let built = build(&package);
    assert_eq!(built.status.code(), Some(2), "{built:?}");
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(
        stderr.contains("SES-RUST-0001") && stderr.contains("std/random::Random"),
        "{stderr}"
    );
}
