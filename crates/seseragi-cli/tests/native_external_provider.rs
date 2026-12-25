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
    fixture_at(root, FIXTURE)
}

fn fixture_at(root: &Path, fixture: &str) -> PathBuf {
    let package = root.join("app");
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(fixture),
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
        (
            "abi-by-path",
            "seseragi-provider-abi = { version = \"1\", path = \"../abi\" }",
            "SES-K0205",
        ),
        (
            "git-dependency",
            "seseragi-provider-abi = \"1\"\nitoa = { git = \"https://example.invalid/itoa\" }",
            "SES-K0206",
        ),
        (
            "path-dependency",
            "seseragi-provider-abi = \"1\"\nitoa = { path = \"../itoa\" }",
            "SES-K0206",
        ),
        (
            "target-dependency",
            "seseragi-provider-abi = \"1\"\n\n[target.'cfg(any(unix, windows))'.dependencies]\nitoa = \"1\"",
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
        .replace("\"std/clock::Clock\"", "\"acceptance/other::Other\"");
    fs::write(&artifact, text).unwrap();
    lock(&package);
    let built = build(&package);
    assert_eq!(built.status.code(), Some(2), "{built:?}");
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(
        stderr.contains("SES-RUST-0001") && stderr.contains("acceptance/other::Other"),
        "{stderr}"
    );
}

#[test]
fn a_provider_package_named_by_two_dependency_keys_is_one_candidate() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    let manifest = package.join("seseragi.toml");
    let text = fs::read_to_string(&manifest).unwrap().replace(
        "clock = { package = \"acceptance/fixed-clock\", path = \"vendor/fixed-clock\" }",
        "clock = { package = \"acceptance/fixed-clock\", path = \"vendor/fixed-clock\" }\nalias = { package = \"acceptance/fixed-clock\", path = \"vendor/fixed-clock\" }",
    );
    fs::write(&manifest, text).unwrap();
    lock(&package);
    successful(build(&package));
}

#[test]
fn an_experimental_entry_checks_the_external_provider_too() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    let artifact = package.join("vendor/fixed-clock/providers/clock.json");
    let text = fs::read_to_string(&artifact)
        .unwrap()
        .replace("\"abiMajor\": 1", "\"abiMajor\": 2");
    fs::write(&artifact, text).unwrap();
    let main = package.join("src/main.ssrg");
    let source = fs::read_to_string(&main).unwrap()
        + "\npub effect fn probe -> Unit with Clock = do { clock.now (); succeed () }\n";
    fs::write(&main, source).unwrap();
    lock(&package);
    let output = package.join("probe").join("program.rs");
    fs::create_dir(output.parent().unwrap()).unwrap();
    let result = bounded(
        cli()
            .args(["experimental", "emit-rust"])
            .arg(&package)
            .args([
                "--entry",
                "probe",
                "--provider",
                "std/clock::Clock=acceptance/fixed-clock#clock",
                "--output",
            ])
            .arg(&output),
        &package,
    );
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("SES-K0205"), "{stderr}");
    assert!(!output.exists());
}

#[test]
fn the_program_supervises_a_provider_until_its_handler_returns() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    let library = package.join(PROVIDER).join("src/lib.rs");
    let text = fs::read_to_string(&library).unwrap().replace(
        "            let nanoseconds = NEXT.fetch_add(STEP, Ordering::SeqCst);\n            Completion::Done(Ok(Outcome::Success(Value::record([\n                (\"seconds\", Value::Int((nanoseconds / 1_000_000_000) as i64)),\n                (\"nanoseconds\", Value::Int((nanoseconds % 1_000_000_000) as i64)),\n            ]))))",
        "            let nanoseconds = NEXT.fetch_add(STEP, Ordering::SeqCst);\n            let completer = call.completer().unwrap();\n            completer.complete(Ok(Outcome::Success(Value::record([\n                (\"seconds\", Value::Int((nanoseconds / 1_000_000_000) as i64)),\n                (\"nanoseconds\", Value::Int((nanoseconds % 1_000_000_000) as i64)),\n            ]))));\n            std::thread::sleep(std::time::Duration::from_millis(100));\n            eprintln!(\"cleanup after now\");\n            Completion::Pending",
    ).replace(".one_shot(\"now\", |_, _| {", ".one_shot(\"now\", |_, call| {");
    assert!(text.contains("cleanup after now"));
    fs::write(&library, text).unwrap();
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(String::from_utf8_lossy(&run.stdout), "1500000000\n");
    assert_eq!(
        String::from_utf8_lossy(&run.stderr)
            .matches("cleanup after now")
            .count(),
        2
    );
}

#[test]
fn a_provider_crate_change_makes_the_lock_stale() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    lock(&package);
    let locked = fs::read_to_string(package.join("seseragi.lock")).unwrap();
    // Cargo's output in the crate directory is not package content.
    let target = package.join(PROVIDER).join("target");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("leftover"), "build output").unwrap();
    lock(&package);
    assert_eq!(
        fs::read_to_string(package.join("seseragi.lock")).unwrap(),
        locked
    );
    let library = package.join(PROVIDER).join("src/lib.rs");
    let text = fs::read_to_string(&library).unwrap() + "\n// changed after locking\n";
    fs::write(&library, text).unwrap();
    let result = build(&package);
    assert!(!result.status.success(), "{result:?}");
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("SES-K0102"), "{stderr}");
}

#[test]
fn a_provider_of_a_newer_contract_minor_is_compatible() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    let artifact = package.join("vendor/fixed-clock/providers/clock.json");
    let text = fs::read_to_string(&artifact)
        .unwrap()
        .replace("\"minor\": 0", "\"minor\": 1");
    fs::write(&artifact, text).unwrap();
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

const STEP_LOCK: &str = "a5f0d8b1c4e7f2a3b6c9d0e1f4a7b2c5d8e3f6a9b0c1d4e7f2a5b8c3d6e9f0a1";

/// Makes the fixture's provider take its step from `fixed-step`, a crate it
/// vendors the way `cargo vendor` does.
fn vendor_step(package: &Path) {
    let provider = package.join(PROVIDER);
    vendor_crate(
        &provider,
        ("fixed-step", "1.0.0", STEP_LOCK),
        "",
        "pub const STEP: u64 = 1_500_000_000;\n",
    );
    fs::write(
        provider.join("Cargo.lock"),
        format!(
            "version = 4\n\n[[package]]\nname = \"acceptance-fixed-clock\"\nversion = \"0.1.0\"\ndependencies = [\"fixed-step\", \"seseragi-provider-abi\"]\n\n[[package]]\nname = \"fixed-step\"\nversion = \"1.0.0\"\nsource = \"{CRATES_IO}\"\nchecksum = \"{STEP_LOCK}\"\n\n[[package]]\nname = \"seseragi-provider-abi\"\nversion = \"1.0.0\"\nsource = \"{CRATES_IO}\"\nchecksum = \"{}\"\n",
            "0".repeat(64)
        ),
    )
    .unwrap();
    depend_on_step(&provider, "fixed-step = \"1\"");
}

const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// Writes `vendor/<name>-<version>/` as `cargo vendor --versioned-dirs`
/// does, with `package` as its locked checksum.
fn vendor_crate(
    provider: &Path,
    (name, version, package): (&str, &str, &str),
    dependencies: &str,
    library: &str,
) {
    use sha2::{Digest, Sha256};
    let vendored = provider.join(format!("vendor/{name}-{version}"));
    fs::create_dir_all(vendored.join("src")).unwrap();
    let manifest = format!(
        "[package]\nname = \"{name}\"\nversion = \"{version}\"\nedition = \"2021\"\n{dependencies}"
    );
    let mut checksums = serde_json::Map::new();
    for (path, text) in [("Cargo.toml", manifest.as_str()), ("src/lib.rs", library)] {
        fs::write(vendored.join(path), text).unwrap();
        checksums.insert(
            path.into(),
            format!("{:x}", Sha256::digest(text.as_bytes())).into(),
        );
    }
    fs::write(
        vendored.join(".cargo-checksum.json"),
        serde_json::json!({ "files": checksums, "package": package }).to_string(),
    )
    .unwrap();
}

/// Makes the provider take its step from `fixed_step`.
fn depend_on_step(provider: &Path, dependencies: &str) {
    let manifest = provider.join("Cargo.toml");
    let text = fs::read_to_string(&manifest).unwrap().replace(
        "seseragi-provider-abi = \"1\"",
        &format!("seseragi-provider-abi = \"1\"\n{dependencies}"),
    );
    fs::write(&manifest, text).unwrap();
    let library = provider.join("src/lib.rs");
    let text = fs::read_to_string(&library)
        .unwrap()
        .replace("const STEP: u64 = 1_500_000_000;", "use fixed_step::STEP;");
    assert!(text.contains("use fixed_step::STEP;"));
    fs::write(&library, text).unwrap();
}

fn run(package: &Path) -> String {
    let run = successful(bounded(&mut Command::new(program(package)), package));
    String::from_utf8_lossy(&run.stdout).into_owned()
}

#[test]
fn a_changed_vendored_crate_is_rebuilt() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    vendor_step(&package);
    lock(&package);
    successful(build(&package));
    assert_eq!(run(&package), "1500000000\n");
    vendor_crate(
        &package.join(PROVIDER),
        ("fixed-step", "1.0.0", STEP_LOCK),
        "",
        "pub const STEP: u64 = 500_000_000;\n",
    );
    lock(&package);
    successful(build(&package));
    assert_eq!(run(&package), "500000000\n");
}

#[test]
fn the_build_keeps_the_resolution_the_provider_locked() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    let provider = package.join(PROVIDER);
    let [one, two, helper] = ["1", "2", "3"].map(|digit| digit.repeat(64));
    // Both versions admit `*`; Cargo alone would pick 2.0.0 for the provider.
    vendor_crate(
        &provider,
        ("fixed-step", "1.0.0", &one),
        "",
        "pub const STEP: u64 = 1_500_000_000;\n",
    );
    vendor_crate(
        &provider,
        ("fixed-step", "2.0.0", &two),
        "",
        "pub const STEP: u64 = 1;\n",
    );
    vendor_crate(
        &provider,
        ("step-helper", "1.0.0", &helper),
        "\n[dependencies]\nfixed-step = \"2\"\n",
        "pub fn step() -> u64 { fixed_step::STEP }\n",
    );
    fs::write(
        provider.join("Cargo.lock"),
        format!(
            "version = 4\n\n[[package]]\nname = \"acceptance-fixed-clock\"\nversion = \"0.1.0\"\ndependencies = [\"fixed-step 1.0.0\", \"seseragi-provider-abi\", \"step-helper\"]\n\n[[package]]\nname = \"fixed-step\"\nversion = \"1.0.0\"\nsource = \"{CRATES_IO}\"\nchecksum = \"{one}\"\n\n[[package]]\nname = \"fixed-step\"\nversion = \"2.0.0\"\nsource = \"{CRATES_IO}\"\nchecksum = \"{two}\"\n\n[[package]]\nname = \"seseragi-provider-abi\"\nversion = \"1.0.0\"\nsource = \"{CRATES_IO}\"\nchecksum = \"{}\"\n\n[[package]]\nname = \"step-helper\"\nversion = \"1.0.0\"\nsource = \"{CRATES_IO}\"\nchecksum = \"{helper}\"\ndependencies = [\"fixed-step 2.0.0\"]\n",
            "0".repeat(64)
        ),
    )
    .unwrap();
    depend_on_step(&provider, "fixed-step = \"*\"\nstep-helper = \"1\"");
    lock(&package);
    successful(build(&package));
    assert_eq!(run(&package), "1500000000\n");
}

#[test]
fn a_provider_builds_with_the_crates_it_vendors() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    vendor_step(&package);
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

#[test]
fn an_external_provider_and_the_toolchain_clients_share_a_build() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture(scratch.path());
    vendor_step(&package);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    // A server without TLS.
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        for _ in 0..2 {
            let (mut peer, _) = listener.accept().unwrap();
            let _ = peer.read(&mut [0; 1024]);
            let _ = peer.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
        }
    });
    let source = r#"import * as clock from "std/clock"
import { Clock } from "std/clock"
import * as effects from "std/effect"
import * as http from "std/http"
import * as streams from "std/stream"
import * as time from "std/time"
import * as websocket from "std/websocket"

fn connected result: Either<websocket.WebSocketError, websocket.WebSocketConnection> -> String = match result {
  Left (websocket.WebSocketConnectionFailed _) -> "WebSocketConnectionFailed"
  _ -> "unexpected connection"
}

fn result response: Either<http.HttpError, http.Response> -> String = match response {
  Left (http.HttpTlsFailure _) -> "HttpTlsFailure"
  _ -> "unexpected response"
}

pub effect fn main -> Unit with Clock, Console, { httpClient: http.HttpClient, webSocketClient: websocket.WebSocketClient } fails String = do {
  clock.sleep (time.zeroDuration ())
  url <- http.parseUrl "https://ADDRESS/" |> effects.fromEither |> effects.mapError show
  response <- effects.attempt (http.sendEmpty (http.defaultBodyLimit ()) (http.request http.get url))
  println (result response) |> effects.mapError show
  capacity <- streams.bufferCapacity 4 |> effects.fromEither |> effects.mapError (\_ -> "capacity")
  connection <- effects.attempt (websocket.connect { url: "wss://ADDRESS/", protocols: [], receiveBuffer: capacity })
  println (connected connection) |> effects.mapError show
}
"#;
    fs::write(
        package.join("src/main.ssrg"),
        source.replace("ADDRESS", &address.to_string()),
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    assert_eq!(run(&package), "HttpTlsFailure\nWebSocketConnectionFailed\n");
}

#[test]
fn vendored_crates_are_checked_before_cargo_runs() {
    let provider = |package: &Path| package.join(PROVIDER);
    let edit = |path: PathBuf, from: &str, to: &str| {
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{}", path.display());
        fs::write(&path, text.replace(from, to)).unwrap();
    };
    let cases: [(&str, &dyn Fn(&Path)); 6] = [
        ("changed-file", &|package| {
            fs::write(
                provider(package).join("vendor/fixed-step-1.0.0/src/lib.rs"),
                "pub const STEP: u64 = 1;\n",
            )
            .unwrap();
        }),
        ("unlisted-file", &|package| {
            fs::write(
                provider(package).join("vendor/fixed-step-1.0.0/src/value.rs"),
                "1\n",
            )
            .unwrap();
        }),
        ("missing-crate", &|package| {
            fs::remove_dir_all(provider(package).join("vendor/fixed-step-1.0.0")).unwrap();
        }),
        ("git-source", &|package| {
            edit(
                provider(package).join("Cargo.lock"),
                &format!("source = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"{STEP_LOCK}\""),
                "source = \"git+https://example.invalid/fixed-step#0\"",
            );
        }),
        ("unpinned", &|package| {
            edit(
                provider(package).join("Cargo.toml"),
                "fixed-step = \"1\"",
                "fixed-step = \"1\"\nitoa = \"1\"",
            );
        }),
        ("no-lock", &|package| {
            fs::remove_file(provider(package).join("Cargo.lock")).unwrap();
        }),
    ];
    for (case, change) in cases {
        let scratch = tempfile::tempdir().unwrap();
        let package = fixture(scratch.path());
        vendor_step(&package);
        change(&package);
        lock(&package);
        let built = build(&package);
        assert_eq!(built.status.code(), Some(2), "{case}: {built:?}");
        let stderr = String::from_utf8_lossy(&built.stderr);
        assert!(stderr.contains("SES-K0206"), "{case}: {stderr}");
        assert!(!package.join("out").exists(), "{case}");
    }
}

const RANDOM_FIXTURE: &str = "examples/spec/fixtures/rust-provider-projects/fixed-random";
const RANDOM_PROVIDER: &str = "vendor/fixed-random/native/random";

#[test]
fn entropy_and_random_providers_run_through_the_abi() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), RANDOM_FIXTURE);
    lock(&package);
    successful(build(&package));
    assert_eq!(
        run(&package),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(package.join("out/rust-backend.json")).unwrap()).unwrap();
    for (service, provider) in [
        ("std/entropy::Entropy", "acceptance/fixed-random#entropy"),
        ("std/random::Random", "acceptance/fixed-random#random"),
    ] {
        let receipt = metadata["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|receipt| receipt["service"] == service)
            .unwrap();
        assert_eq!(receipt["provider"], provider);
        assert_eq!(receipt["selection"], "explicit");
    }
}

#[test]
fn a_random_answer_outside_the_contract_is_a_defect() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), RANDOM_FIXTURE);
    let library = package.join(RANDOM_PROVIDER).join("src/lib.rs");
    let text = fs::read_to_string(&library).unwrap().replace(
        "done(Value::Int(length as i64 - 1))",
        "done(Value::Int(length as i64))",
    );
    assert!(text.contains("done(Value::Int(length as i64))"));
    fs::write(&library, text).unwrap();
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert!(!run.status.success(), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("acceptance/fixed-random#random std/random::Random#chooseIndex (result)"),
        "{stderr}"
    );
}

#[test]
fn a_random_int_outside_the_safe_range_is_a_defect() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), RANDOM_FIXTURE);
    let library = package.join(RANDOM_PROVIDER).join("src/lib.rs");
    let text = fs::read_to_string(&library)
        .unwrap()
        .replace("done(Value::Int(42))", "done(Value::Int(i64::MAX))");
    assert!(text.contains("i64::MAX"));
    fs::write(&library, text).unwrap();
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert!(!run.status.success(), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("std/random::Random#nextInt (result): expected a safe-integer Int"),
        "{stderr}"
    );
    assert!(!String::from_utf8_lossy(&run.stdout).contains("9223372036854775807"));
}

#[test]
fn a_random_provider_without_a_used_operation_stops_before_main() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), RANDOM_FIXTURE);
    let library = package.join(RANDOM_PROVIDER).join("src/lib.rs");
    let text = fs::read_to_string(&library).unwrap().replace(
        ".one_shot(\"nextBool\", |_, _| done(Value::Bool(true)))",
        "",
    );
    fs::write(&library, text).unwrap();
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert_eq!(run.status.code(), Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("nextBool"), "{stderr}");
}

const CHILD_FIXTURE: &str = "examples/spec/fixtures/rust-provider-projects/fixed-child-process";
const CHILD_PROVIDER: &str = "vendor/fixed-child/native/child";

#[test]
fn a_child_processes_provider_runs_through_the_abi() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), CHILD_FIXTURE);
    lock(&package);
    successful(build(&package));
    assert_eq!(
        run(&package),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(package.join("out/rust-backend.json")).unwrap()).unwrap();
    let receipt = metadata["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|receipt| receipt["service"] == "std/child-process::ChildProcesses")
        .unwrap();
    assert_eq!(
        receipt["provider"],
        "acceptance/fixed-child#child-processes"
    );
}

#[test]
fn an_invalid_path_from_a_child_processes_provider_is_a_defect() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), CHILD_FIXTURE);
    let library = package.join(CHILD_PROVIDER).join("src/lib.rs");
    let text = fs::read_to_string(&library).unwrap().replace(
        "(\"executable\", executable(command)),",
        "(\"executable\", Value::variant(\"ExecutablePath\", Value::String(\"bad\\\\path\".into()))),",
    );
    assert!(text.contains("bad\\\\path"));
    fs::write(&library, text).unwrap();
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert!(!run.status.success(), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains(
            "std/child-process::ChildProcesses#runCaptured (result): invalid portable path"
        ),
        "{stderr}"
    );
}

#[test]
fn a_child_processes_provider_gets_the_application_root_and_positive_limits() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), CHILD_FIXTURE);
    let library = package.join(CHILD_PROVIDER).join("src/lib.rs");
    let text = fs::read_to_string(&library).unwrap().replace(
        "(\"limitBytes\", Value::Int(limit.parse().unwrap_or(0))),",
        "(\"limitBytes\", Value::Int(0)),",
    );
    assert!(text.contains("Value::Int(0)),"));
    fs::write(&library, text).unwrap();
    lock(&package);
    successful(build(&package));
    let run = bounded(
        Command::new(program(&package)).env("SESERAGI_APPLICATION_ROOT", "/srv/app"),
        &package,
    );
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        stdout.contains("SearchPath:plain [] dir=/srv/app "),
        "{stdout}"
    );
    assert!(stdout.contains("dir=work/dir "), "{stdout}");
    assert!(!run.status.success(), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("runCaptured (result): expected a positive safe-integer limitBytes"),
        "{stderr}"
    );
}

const STREAMING_HEAD: &str = r#"import * as children from "std/child-process"
import { ChildProcesses } from "std/child-process"
import { Clock } from "std/clock"
import * as clock from "std/clock"
import * as deferred from "std/deferred"
import * as effects from "std/effect"
import * as streams from "std/stream"
import * as text from "std/text"
import * as time from "std/time"

fn millis value: Int -> time.Duration = match time.milliseconds value {
  Right duration -> duration
  Left _ -> time.zeroDuration ()
}

effect fn say line: String -> Unit with Console fails String =
  println line |> effects.mapError show

effect fn named executable: String -> children.Command fails String =
  children.command (children.SearchPath executable) |> effects.fromEither |> effects.mapError show

fn write value: String -> children.ChildInput = children.WriteChildStdin (text.encodeUtf8 value)

fn label event: children.ChildEvent -> String = match event {
  children.ChildStdoutChunk chunk -> "[out:" + text.decodeUtf8Lossy chunk + "]"
  children.ChildStderrChunk chunk -> "[err:" + text.decodeUtf8Lossy chunk + "]"
  children.ChildExitedWith status -> "[" + show status + "]"
}

fn append state: String -> event: children.ChildEvent -> String = state + label event
"#;

/// The child-process fixture with another program and an edited provider.
fn streaming_package(root: &Path, main: &str, edits: &[(&str, &str)]) -> PathBuf {
    let package = fixture_at(root, CHILD_FIXTURE);
    fs::write(
        package.join("src/main.ssrg"),
        format!("{STREAMING_HEAD}{main}"),
    )
    .unwrap();
    let library = package.join(CHILD_PROVIDER).join("src/lib.rs");
    let mut text = fs::read_to_string(&library).unwrap();
    for (from, to) in edits {
        assert!(text.contains(from), "{from}");
        text = text.replace(from, to);
    }
    fs::write(&library, text).unwrap();
    lock(&package);
    successful(build(&package));
    package
}

#[test]
fn a_closed_attachment_and_an_early_exit_cancel_the_input_and_stop_the_child() {
    let scratch = tempfile::tempdir().unwrap();
    // The second item never comes, so its pull runs when the provider closes
    // the attachment, and when the consumer leaves after one event. The
    // consumer waits until that pull has started.
    let package = streaming_package(
        scratch.path(),
        r#"
effect fn cancelled -> Unit with Console = println "input cancelled" |> effects.recover ignored
effect fn ignored _error: ConsoleError -> Unit = effects.succeed ()

effect fn stuck pulled: deferred.Deferred<Never, Unit> -> children.ChildInput with Clock, Console = effects.onCancel (cancelled ()) (do {
  _started <- deferred.succeed () pulled
  _slept <- clock.sleep (millis 600000)
  effects.succeed (write "late")
})

fn input pulled: deferred.Deferred<Never, Unit> -> streams.Stream<{clock: Clock, console: Console}, Never, children.ChildInput> =
  streams.concat (streams.fromEffect (stuck pulled)) (streams.fromArray [write "one"])

effect fn after<A> pulled: deferred.Deferred<Never, Unit> -> event: A -> A = do {
  _started <- deferred.await pulled
  effects.succeed event
}

pub effect fn main -> Unit with Console, Clock, ChildProcesses fails String = do {
  closing <- deferred.make<Never, Unit> ()
  early <- named "early"
  exited <- streams.runFold "" append (children.runStreaming (input closing) early) |> effects.mapError show
  say exited
  leaving <- deferred.make<Never, Unit> ()
  plain <- named "plain"
  let events = children.runStreaming (input leaving) plain |> streams.mapError show
  let late = streams.flatMap (\event: children.ChildEvent -> streams.fromEffect (after leaving event |> effects.mapError show)) events
  first <- streams.runFold "" append (streams.take 1 late)
  say first
}
"#,
        &[],
    );
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "input cancelled\n[ChildExited 4]\ninput cancelled\n[out:one]\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&run.stderr)
            .matches("child stopped")
            .count(),
        2
    );
}

const PLAIN_STREAMING: &str = r#"
pub effect fn main -> Unit with Console, ChildProcesses fails String = do {
  say "started"
  plain <- named "plain"
  let input: streams.Stream<{}, Never, children.ChildInput> = streams.fromArray [write "one", write "two"]
  events <- streams.runFold "" append (children.runStreaming input plain) |> effects.mapError show
  say events
}
"#;

#[test]
fn a_streaming_handler_may_pull_its_input_while_it_registers() {
    let scratch = tempfile::tempdir().unwrap();
    let package = streaming_package(
        scratch.path(),
        PLAIN_STREAMING,
        &[(
            "    let demand = Arc::new(Demand::default());\n    let worker",
            "    input.next();\n    let demand = Arc::new(Demand::default());\n    let worker",
        )],
    );
    assert_eq!(run(&package), "started\n[out:two][ChildExited 0]\n");
}

#[test]
fn a_streaming_provider_without_an_attachment_stops_before_main() {
    let scratch = tempfile::tempdir().unwrap();
    let package = streaming_package(
        scratch.path(),
        PLAIN_STREAMING,
        &[(
            ".subscription_with_attachment(\"runStreaming\", run_streaming)",
            ".subscription(\"runStreaming\", |command, sink| run_streaming(command, Attachment::empty(), sink))",
        )],
    );
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert_eq!(run.status.code(), Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("operation runStreaming is registered without its input stream"),
        "{stderr}"
    );
}

/// The stderr of a streaming program that ends with a defect.
fn streaming_defect(main: &str, edits: &[(&str, &str)]) -> String {
    let scratch = tempfile::tempdir().unwrap();
    let package = streaming_package(scratch.path(), main, edits);
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert!(!run.status.success(), "{run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout), "started\n");
    let stderr = String::from_utf8_lossy(&run.stderr).into_owned();
    assert!(stderr.contains("child stopped"), "{stderr}");
    stderr
}

#[test]
fn a_streaming_answer_outside_the_contract_is_a_defect() {
    let event = streaming_defect(
        PLAIN_STREAMING,
        &[(
            "Value::variant(\"ChildStdoutChunk\", Value::Bytes(bytes))",
            "{ let _ = bytes; Value::variant(\"ChildStdoutChunk\", Value::Unit) }",
        )],
    );
    assert!(
        event.contains("runStreaming (result): expected Bytes"),
        "{event}"
    );
    // The input did not fail, so no failure of it can end the Stream.
    let failure = streaming_defect(
        PLAIN_STREAMING,
        &[(
            "emit(Value::variant(\"ChildStdoutChunk\", Value::Bytes(bytes)))",
            "{ let _ = bytes; sink.failure(Value::variant(\"input\", Value::Unit)) }",
        )],
    );
    assert!(
        failure.contains("runStreaming (result): expected the failure the input stream reported"),
        "{failure}"
    );
}

#[test]
fn a_defect_of_the_streaming_input_is_not_its_end() {
    let stderr = streaming_defect(
        r#"
fn divide value: Int -> children.ChildInput = write (show (1 / value))

pub effect fn main -> Unit with Console, ChildProcesses fails String = do {
  say "started"
  plain <- named "plain"
  let input: streams.Stream<{}, Never, children.ChildInput> = streams.map divide (streams.fromArray [1, 0])
  events <- streams.runFold "" append (children.runStreaming input plain) |> effects.mapError show
  say events
}
"#,
        &[],
    );
    assert!(stderr.to_lowercase().contains("zero"), "{stderr}");
}

const CLIENT_FIXTURE: &str = "examples/spec/fixtures/rust-provider-projects/memory-http-client";
const CLIENT_PROVIDER: &str = "vendor/memory-http/native/http/src/lib.rs";

#[test]
fn an_http_client_provider_runs_through_the_abi() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), CLIENT_FIXTURE);
    lock(&package);
    let locked = fs::read_to_string(package.join("seseragi.lock")).unwrap();
    assert!(
        locked.contains("acceptance/memory-http#http-client"),
        "{locked}"
    );
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
    // Every exchange that reached the provider released it.
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!(stderr.matches("exchange closed").count(), 13, "{stderr}");
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(package.join("out/rust-backend.json")).unwrap()).unwrap();
    let receipt = metadata["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|receipt| receipt["service"] == "std/http::HttpClient")
        .unwrap();
    assert_eq!(receipt["provider"], "acceptance/memory-http#http-client");
}

const CLIENT_HEAD: &str = r#"import * as bytes from "std/bytes"
import * as http from "std/http"
import { HttpClient } from "std/http"
import { Clock } from "std/clock"
import * as clock from "std/clock"
import * as deferred from "std/deferred"
import * as effects from "std/effect"
import * as streams from "std/stream"
import * as text from "std/text"
import * as time from "std/time"

fn millis value: Int -> time.Duration = match time.milliseconds value {
  Right duration -> duration
  Left _ -> time.zeroDuration ()
}

effect fn say line: String -> Unit with Console fails String =
  println line |> effects.mapError show

effect fn request path: String -> http.Request fails String = do {
  url <- http.parseUrl ("https://memory.test/" + path) |> effects.fromEither |> effects.mapError show
  effects.succeed (http.request http.post url)
}

fn failed<E> error: Either<E, http.HttpError> -> String = match error {
  Left _ -> "body failed"
  Right failure -> http.errorMessage failure
}

fn step state: String -> event: http.HttpEvent -> String = match event {
  http.ResponseBodyChunk chunk -> state + "[" + text.decodeUtf8Lossy chunk + "]"
  _ -> state + "[event]"
}
"#;

/// The HTTP client fixture with another program and an edited provider.
fn client_package(root: &Path, main: &str, edits: &[(&str, &str)]) -> PathBuf {
    let package = fixture_at(root, CLIENT_FIXTURE);
    fs::write(
        package.join("src/main.ssrg"),
        format!("{CLIENT_HEAD}{main}"),
    )
    .unwrap();
    let library = package.join(CLIENT_PROVIDER);
    let mut text = fs::read_to_string(&library).unwrap();
    for (from, to) in edits {
        assert!(text.contains(from), "{from}");
        text = text.replace(from, to);
    }
    fs::write(&library, text).unwrap();
    lock(&package);
    successful(build(&package));
    package
}

#[test]
fn an_early_response_and_a_timeout_cancel_the_request_body() {
    let scratch = tempfile::tempdir().unwrap();
    // The second chunk never comes, so its pull runs when the provider
    // answers early, and when the timeout ends an exchange that waits.
    let package = client_package(
        scratch.path(),
        r#"
effect fn ignored _error: ConsoleError -> Unit = effects.succeed ()
effect fn cancelled -> Unit with Console = println "body cancelled" |> effects.recover ignored

effect fn stuck -> bytes.Bytes with Clock, Console = effects.onCancel (cancelled ()) (do {
  _slept <- clock.sleep (millis 600000)
  effects.succeed (text.encodeUtf8 "late")
})

fn body -> http.Body<{clock: Clock, console: Console}, Never> =
  http.streamBody (streams.concat (streams.fromEffect (stuck ())) (streams.fromArray [text.encodeUtf8 "one"]))

pub effect fn main -> Unit with Console, Clock, HttpClient fails String = do {
  early <- request "early"
  answered <- streams.runFold "" step (http.exchange (body ()) early) |> effects.mapError failed
  say answered
  echo <- request "echo"
  waiting <- effects.timeout (millis 2000) (streams.runFold "" step (http.exchange (body ()) echo) |> effects.mapError failed)
  say (match waiting { Just _ -> "answered"; Nothing -> "timed out" })
}
"#,
        &[],
    );
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "body cancelled\n[event][early]\nbody cancelled\ntimed out\n"
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!(stderr.matches("exchange closed").count(), 2, "{stderr}");
}

const PLAIN_SEND: &str = r#"
pub effect fn main -> Unit with Console, HttpClient fails String = do {
  say "started"
  echo <- request "echo"
  response <- http.sendBytes (http.defaultBodyLimit ()) (text.encodeUtf8 "hi") echo |> effects.mapError http.errorMessage
  say (text.decodeUtf8Lossy response.body)
}
"#;

#[test]
fn an_http_client_provider_without_an_attachment_stops_before_main() {
    let scratch = tempfile::tempdir().unwrap();
    let package = client_package(
        scratch.path(),
        PLAIN_SEND,
        &[(
            ".subscription_with_attachment(\"exchange\", exchange)",
            ".subscription(\"exchange\", |request, sink| exchange(request, Attachment::empty(), sink))",
        )],
    );
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert_eq!(run.status.code(), Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("operation exchange is registered without its input stream"),
        "{stderr}"
    );
}

#[test]
fn an_http_answer_outside_the_contract_ends_the_exchange() {
    for (from, to, message) in [
        (
            "(\"status\", Value::Int(status))",
            "(\"status\", Value::Int(status * 100))",
            "exchange (result): expected an HTTP status from 100 to 999",
        ),
        (
            "Value::Bytes(bytes.to_vec())",
            "Value::Bytes({ let _ = bytes; Vec::new() })",
            "exchange (result): expected a non-empty Bytes chunk",
        ),
        // A chunk that is too long is a failure of the exchange, not a defect.
        (
            "Value::Bytes(bytes.to_vec())",
            "Value::Bytes({ let _ = bytes; vec![0; 65_537] })",
            "HttpProtocolFailure: response body chunk size is invalid",
        ),
        // The body did not fail, so no failure of it can end the exchange.
        (
            "AttachmentItem::End => break,",
            "AttachmentItem::End => {\n                let own = seseragi_provider_abi::HandleToken::new(0_i64);\n                sink.failure(Value::variant(\"HttpRequestBodyFailure\", Value::Handle(own)));\n                return;\n            }",
            "exchange (result): expected the failure the request body reported",
        ),
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let package = client_package(scratch.path(), PLAIN_SEND, &[(from, to)]);
        let run = bounded(&mut Command::new(program(&package)), &package);
        assert!(!run.status.success(), "{run:?}");
        assert_eq!(String::from_utf8_lossy(&run.stdout), "started\n");
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(stderr.contains(message), "{message}: {stderr}");
        assert!(stderr.contains("exchange closed"), "{stderr}");
    }
}

#[test]
fn a_request_body_that_dies_or_is_cancelled_is_not_its_end() {
    let scratch = tempfile::tempdir().unwrap();
    let package = client_package(
        scratch.path(),
        r#"
effect fn joined -> bytes.Bytes = do {
  never <- deferred.make<Never, bytes.Bytes> ()
  worker <- effects.fork (deferred.await never)
  effects.interrupt worker
  effects.join worker
}

fn divide value: Int -> bytes.Bytes = text.encodeUtf8 (show (1 / value))

pub effect fn main -> Unit with Console, HttpClient fails String = do {
  echo <- request "echo"
  let cancelled: http.Body<{}, Never> = http.streamBody (streams.fromEffect (joined ()))
  result <- effects.attempt (streams.runFold "" step (http.exchange cancelled echo))
  say (match result { Right events -> events; Left error -> failed error })
  let dying: http.Body<{}, Never> = http.streamBody (streams.map divide (streams.fromArray [1, 0]))
  events <- streams.runFold "" step (http.exchange dying echo) |> effects.mapError failed
  say events
}
"#,
        &[],
    );
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert!(!run.status.success(), "{run:?}");
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "HttpRequestBodyFailure: request body was cancelled\n"
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.to_lowercase().contains("zero"), "{stderr}");
    assert!(!stderr.contains("suppressed"), "{stderr}");
    assert_eq!(stderr.matches("exchange closed").count(), 2, "{stderr}");
}

const FS_FIXTURE: &str = "examples/spec/fixtures/rust-provider-projects/memory-filesystem";
const FS_PROVIDER: &str = "vendor/memory-fs/native/fs";

#[test]
fn a_filesystem_provider_runs_std_fs_through_its_resources() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), FS_FIXTURE);
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
    // Every handle a read or a write opened is closed, after a failure too.
    let stderr = String::from_utf8_lossy(&run.stderr);
    // Every handle a read, a write, or a listing opened is closed, after a
    // failure too, and both temporaries are cleaned up.
    assert_eq!(stderr.matches("memory-fs: closed").count(), 12, "{stderr}");
    assert_eq!(
        stderr.matches("memory-fs: cleaned tmp/").count(),
        2,
        "{stderr}"
    );
}

#[test]
fn a_read_failure_and_a_cancellation_still_close_the_handle() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), FS_FIXTURE);
    let library = package.join(FS_PROVIDER).join("src/lib.rs");
    // The second read of a file fails, and a read of `slow.txt` takes long.
    let text = fs::read_to_string(&library)
        .unwrap()
        .replace(
            "            let end = (*offset + 4.min(*limit as usize)).min(content.len());",
            "            if file.path == \"data/slow.txt\" {\n                std::thread::sleep(std::time::Duration::from_millis(300));\n            }\n            if *offset > 0 && file.path == \"data/hello.txt\" {\n                return fail(\"read\", \"EIO\");\n            }\n            let end = (*offset + 4.min(*limit as usize)).min(content.len());",
        )
        .replace(
            "(\"data/latin1.bin\".to_owned(), vec![0xff, 0xfe]),",
            "(\"data/latin1.bin\".to_owned(), vec![0xff, 0xfe]),\n        (\"data/slow.txt\".to_owned(), b\"slow\".to_vec()),",
        );
    assert!(text.contains("EIO") && text.contains("slow.txt"));
    fs::write(&library, text).unwrap();
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as fs from "std/fs"
import { FileSystem } from "std/fs"
import * as effects from "std/effect"
import * as paths from "std/path"
import * as time from "std/time"
import * as streams from "std/stream"
import { Clock } from "std/clock"

fn millis value: Int -> time.Duration = match time.milliseconds value {
  Right duration -> duration
  Left _ -> millis 0
}

pub effect fn main -> Unit with Console, Clock, fileSystem: FileSystem fails String = do {
  hello <- paths.parse "data/hello.txt" |> effects.fromEither |> effects.mapError show
  failed <- effects.attempt (fs.readBytes hello |> effects.mapError show)
  println (match failed { Left error -> error; Right _ -> "read" }) |> effects.mapError show
  slow <- paths.parse "data/slow.txt" |> effects.fromEither |> effects.mapError show
  late <- effects.timeout (millis 20) (fs.readBytes slow |> effects.mapError show)
  println (match late { Just _ -> "read"; Nothing -> "timed out" }) |> effects.mapError show
  capacity <- streams.bufferCapacity 2 |> effects.fromEither |> effects.mapError show
  chunked <- effects.timeout (millis 20) (streams.runCollect (fs.readChunks capacity slow) |> effects.mapError show)
  println (match chunked { Just _ -> "chunks"; Nothing -> "chunks timed out" }) |> effects.mapError show
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        stdout.contains("kind: OtherFileSystemError EIO"),
        "{stdout}"
    );
    assert!(
        stdout.ends_with("timed out\nchunks timed out\n"),
        "{stdout}"
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("memory-fs: closed data/hello.txt"),
        "{stderr}"
    );
    // Both the readBytes and the readChunks of slow.txt were cancelled,
    // and each closed its handle.
    assert_eq!(
        stderr.matches("memory-fs: closed data/slow.txt").count(),
        2,
        "{stderr}"
    );
}

#[test]
fn late_directory_handles_and_temporary_cleanup_failures_keep_their_resources() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), FS_FIXTURE);
    let library = package.join(FS_PROVIDER).join("src/lib.rs");
    // Opening `data` takes long, and cleaning up a temporary fails.
    let text = fs::read_to_string(&library)
        .unwrap()
        .replace(
            "            if !listed.lock().unwrap().contains(&path) {",
            "            if path == \"data\" {\n                std::thread::sleep(std::time::Duration::from_millis(300));\n            }\n            if !listed.lock().unwrap().contains(&path) {",
        )
        .replace(
            "                    eprintln!(\"memory-fs: cleaned {path}\");\n                    done(Value::Unit)",
            "                    eprintln!(\"memory-fs: cleaned {path}\");\n                    fail(\"cleanupTemporary\", \"EACCES\")",
        );
    assert!(text.contains("from_millis(300)") && text.contains("\"EACCES\""));
    fs::write(&library, text).unwrap();
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as fs from "std/fs"
import { FileSystem } from "std/fs"
import * as effects from "std/effect"
import * as paths from "std/path"
import * as time from "std/time"
import * as streams from "std/stream"
import { Clock } from "std/clock"

fn millis value: Int -> time.Duration = match time.milliseconds value {
  Right duration -> duration
  Left _ -> millis 0
}

pub effect fn main -> Unit with Console, Clock, fileSystem: FileSystem fails String = do {
  data <- paths.parse "data" |> effects.fromEither |> effects.mapError show
  listed <- effects.timeout (millis 20) (streams.runCollect (fs.list data) |> effects.mapError show)
  println (match listed { Just _ -> "listed"; Nothing -> "list timed out" }) |> effects.mapError show
  cleaned <- effects.attempt (fs.withTemporaryFile "note" (\file: paths.Path -> effects.succeed (paths.render file)) |> effects.mapError show)
  println (match cleaned { Left error -> error; Right path -> path }) |> effects.mapError show
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(stdout.starts_with("list timed out\n"), "{stdout}");
    // The cleanup failure names the temporary, not `.`.
    assert!(
        stdout.contains("operation: RemovePath, path: tmp/note-file"),
        "{stdout}"
    );
    // The directory that opened after the timeout was released with
    // closeDirectory, not close.
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("memory-fs: closed directory data"),
        "{stderr}"
    );
    assert!(!stderr.contains("defect"), "{stderr}");
}

const TZ_FIXTURE: &str = "examples/spec/fixtures/rust-provider-projects/fixed-timezones";
const TZ_PROVIDER: &str = "vendor/fixed-tz/native/tz";

#[test]
fn a_timezones_provider_runs_through_the_abi() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), TZ_FIXTURE);
    lock(&package);
    successful(build(&package));
    assert_eq!(
        run(&package),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

#[test]
fn a_time_zone_the_bundled_data_does_not_have_is_a_defect() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), TZ_FIXTURE);
    let library = package.join(TZ_PROVIDER).join("src/lib.rs");
    let text = fs::read_to_string(&library).unwrap().replace(
        "                (\"id\", Value::String(id)),",
        "                (\"id\", Value::String(\"Nowhere/Land\".into())),",
    );
    assert!(text.contains("Nowhere/Land"));
    fs::write(&library, text).unwrap();
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert!(!run.status.success(), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("std/time::TimeZones#loadTimeZone (result): the bundled time zone data has no Nowhere/Land"),
        "{stderr}"
    );
}

const WS_FIXTURE: &str = "examples/spec/fixtures/rust-provider-projects/echo-websocket";
const WS_PROVIDER: &str = "vendor/echo-ws/native/ws";

#[test]
fn a_websocket_client_provider_runs_through_the_abi() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), WS_FIXTURE);
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
    // Every connection closes once: two explicitly, one when its receive
    // buffer overflows, and one when its scope ends.
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!(stderr.matches("echo-ws: closed").count(), 4, "{stderr}");
    assert_eq!(
        stderr
            .matches("echo-ws: closed 1008 \"receive buffer overflow\"")
            .count(),
        1,
        "{stderr}"
    );
}

#[test]
fn a_cancelled_pull_and_a_late_connection_keep_the_websocket_resources() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), WS_FIXTURE);
    let library = package.join(WS_PROVIDER).join("src/lib.rs");
    // Connecting to `/slow` takes long.
    let text = fs::read_to_string(&library).unwrap().replace(
        "            eprintln!(\"echo-ws: connected {url}\");",
        "            if url.ends_with(\"/slow\") {\n                std::thread::sleep(std::time::Duration::from_millis(300));\n            }\n            eprintln!(\"echo-ws: connected {url}\");",
    );
    assert!(text.contains("/slow"));
    fs::write(&library, text).unwrap();
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as websocket from "std/websocket"
import * as effects from "std/effect"
import * as streams from "std/stream"
import * as time from "std/time"
import * as bytes from "std/bytes"
import { Clock } from "std/clock"

fn millis value: Int -> time.Duration = match time.milliseconds value {
  Right duration -> duration
  Left _ -> millis 0
}

fn capacity -> streams.BufferCapacity = match streams.bufferCapacity 8 {
  Right value -> value
  Left _ -> capacity ()
}

fn same value: String -> String = value
fn bytesLabel _value: bytes.Bytes -> String = "bytes"
fn closeLabel _close: websocket.WebSocketClose -> String = "close"
fn texts event: websocket.WebSocketEvent -> String =
  websocket.foldEvent same bytesLabel closeLabel event

pub effect fn main -> Unit with Console, Clock, { webSocketClient: websocket.WebSocketClient } fails String = do {
  slow <- effects.timeout (millis 20) (websocket.connect { url: "ws://echo.test/slow", protocols: [], receiveBuffer: capacity () } |> effects.mapError websocket.errorMessage)
  println (match slow { Just _ -> "connected"; Nothing -> "connect timed out" }) |> effects.mapError show
  connection <- websocket.connect { url: "ws://echo.test/quiet", protocols: [], receiveBuffer: capacity () } |> effects.mapError websocket.errorMessage
  quiet <- effects.timeout (millis 20) (websocket.messages connection |> streams.take 1 |> streams.runCollect |> effects.mapError websocket.errorMessage)
  println (match quiet { Just _ -> "received"; Nothing -> "receive timed out" }) |> effects.mapError show
  websocket.sendText "after" connection |> effects.mapError websocket.errorMessage
  events <- websocket.messages connection |> streams.take 1 |> streams.runCollect |> effects.mapError websocket.errorMessage
  println (show (map texts events)) |> effects.mapError show
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "connect timed out\nreceive timed out\n[after]\n"
    );
    // The connection that opened after the timeout is closed, and so is the
    // other one when `main`'s scope ends.
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("echo-ws: connected ws://echo.test/slow"),
        "{stderr}"
    );
    assert_eq!(
        stderr.matches("echo-ws: closed 1000").count(),
        2,
        "{stderr}"
    );
}

#[test]
fn an_event_outside_the_contract_is_a_defect() {
    for (field, injected) in [
        (
            "(\"wasClean\", Value::Bool(true)),",
            "(\"wasClean\", Value::Int(1)),",
        ),
        (
            "(\"code\", Value::Int(*code)),",
            "(\"code\", Value::Int(999)),",
        ),
        (
            "(\"code\", Value::Int(*code)),",
            "(\"code\", Value::Int(5000)),",
        ),
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let package = fixture_at(scratch.path(), WS_FIXTURE);
        let library = package.join(WS_PROVIDER).join("src/lib.rs");
        let text = fs::read_to_string(&library)
            .unwrap()
            .replace(field, injected);
        assert!(text.contains(injected));
        fs::write(&library, text).unwrap();
        lock(&package);
        successful(build(&package));
        let run = bounded(&mut Command::new(program(&package)), &package);
        assert!(!run.status.success(), "{injected}: {run:?}");
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(
            stderr.contains(
                "std/websocket::WebSocketClient#receive (result): invalid WebSocketEvent"
            ),
            "{injected}: {stderr}"
        );
    }
}

#[test]
fn a_second_messages_stream_on_a_connection_is_a_defect() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), WS_FIXTURE);
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as websocket from "std/websocket"
import * as effects from "std/effect"
import * as streams from "std/stream"

fn capacity -> streams.BufferCapacity = match streams.bufferCapacity 8 {
  Right value -> value
  Left _ -> capacity ()
}

effect fn nested connection: websocket.WebSocketConnection -> _event: websocket.WebSocketEvent -> Unit fails websocket.WebSocketError = do {
  _ <- websocket.messages connection |> streams.take 1 |> streams.runCollect
  effects.succeed ()
}

pub effect fn main -> Unit with { webSocketClient: websocket.WebSocketClient } fails String = do {
  connection <- websocket.connect { url: "ws://echo.test/twice", protocols: [], receiveBuffer: capacity () } |> effects.mapError websocket.errorMessage
  websocket.sendText "x" connection |> effects.mapError websocket.errorMessage
  websocket.messages connection |> streams.take 1 |> streams.runForEach (nested connection) |> effects.mapError websocket.errorMessage
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert!(!run.status.success(), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("WebSocket connection already has an active receiver"),
        "{stderr}"
    );
    // The provider never saw the second registration, and the connection
    // still closes.
    assert!(stderr.contains("echo-ws: closed 1000"), "{stderr}");
}

#[test]
fn an_overflow_cleanup_defect_is_not_lost_behind_the_failure() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), WS_FIXTURE);
    let library = package.join(WS_PROVIDER).join("src/lib.rs");
    // The provider's unsubscribe callback panics.
    let text = fs::read_to_string(&library).unwrap().replace(
        "                move || {\n                    let mut state = detached.state.lock().unwrap();",
        "                move || {\n                    panic!(\"unsubscribe exploded\");\n                    #[allow(unreachable_code)]\n                    let mut state = detached.state.lock().unwrap();",
    );
    assert!(text.contains("unsubscribe exploded"));
    fs::write(&library, text).unwrap();
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as websocket from "std/websocket"
import * as effects from "std/effect"
import * as streams from "std/stream"

fn capacity -> streams.BufferCapacity = match streams.bufferCapacity 1 {
  Right value -> value
  Left _ -> capacity ()
}

pub effect fn main -> Unit with Console, { webSocketClient: websocket.WebSocketClient } fails String = do {
  connection <- websocket.connect { url: "ws://echo.test/flood", protocols: [], receiveBuffer: capacity () } |> effects.mapError websocket.errorMessage
  websocket.sendText "a" connection |> effects.mapError websocket.errorMessage
  websocket.sendText "b" connection |> effects.mapError websocket.errorMessage
  result <- effects.attempt (websocket.messages connection |> streams.runCollect)
  println (match result { Right _ -> "received"; Left error -> "caught " + websocket.errorMessage error }) |> effects.mapError show
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert!(!run.status.success(), "{run:?}");
    assert!(
        !String::from_utf8_lossy(&run.stdout).contains("caught"),
        "{run:?}"
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("unsubscribe exploded"), "{stderr}");
    // The overflowed connection is still closed.
    assert!(stderr.contains("echo-ws: closed 1008"), "{stderr}");
}

#[test]
fn a_late_connection_whose_close_fails_is_a_cleanup_defect() {
    late_close_defect("panic!(\"close exploded\");", "close exploded");
}

#[test]
fn a_typed_failure_from_a_cleanup_close_is_a_cleanup_defect() {
    late_close_defect(
        "return fail(\"WebSocketClosed\", \"refused\");",
        "closeConnection (result): std/websocket::WebSocketClient#closeConnection declares no typed failure",
    );
}

/// Connecting takes long and closing fails with `injected`, so the
/// connection that opens after a timeout fails to close.
fn late_close_defect(injected: &str, expected: &str) {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), WS_FIXTURE);
    let library = package.join(WS_PROVIDER).join("src/lib.rs");
    // Connecting takes long, and closing panics.
    let text = fs::read_to_string(&library)
        .unwrap()
        .replace(
            "            eprintln!(\"echo-ws: connected {url}\");",
            "            std::thread::sleep(std::time::Duration::from_millis(300));\n            eprintln!(\"echo-ws: connected {url}\");",
        )
        .replace(
            ".one_shot(\"closeConnection\", |input, _| {",
            &format!(".one_shot(\"closeConnection\", |input, _| {{\n            if input.field(\"code\").is_some() {{\n                {injected}\n            }}"),
        );
    assert!(text.contains(injected));
    fs::write(&library, text).unwrap();
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as websocket from "std/websocket"
import * as effects from "std/effect"
import * as streams from "std/stream"
import * as time from "std/time"
import { Clock } from "std/clock"

fn millis value: Int -> time.Duration = match time.milliseconds value {
  Right duration -> duration
  Left _ -> millis 0
}

fn capacity -> streams.BufferCapacity = match streams.bufferCapacity 8 {
  Right value -> value
  Left _ -> capacity ()
}

pub effect fn main -> Unit with Console, Clock, { webSocketClient: websocket.WebSocketClient } fails String = do {
  slow <- effects.timeout (millis 20) (websocket.connect { url: "ws://echo.test/slow", protocols: [], receiveBuffer: capacity () } |> effects.mapError websocket.errorMessage)
  println (match slow { Just _ -> "connected"; Nothing -> "connect timed out" }) |> effects.mapError show
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert!(!run.status.success(), "{run:?}");
    assert!(
        !String::from_utf8_lossy(&run.stdout).contains("timed out"),
        "{run:?}"
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains(expected), "{stderr}");
}

#[test]
fn a_release_defect_after_a_cancelled_read_is_a_cleanup_defect() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), FS_FIXTURE);
    let library = package.join(FS_PROVIDER).join("src/lib.rs");
    // Reading `slow.txt` takes long, and closing it panics.
    let text = fs::read_to_string(&library)
        .unwrap()
        .replace(
            "            eprintln!(\"memory-fs: closed {}\", file.path);",
            "            if file.path == \"data/slow.txt\" {\n                panic!(\"close exploded\");\n            }\n            eprintln!(\"memory-fs: closed {}\", file.path);",
        )
        .replace(
            "            let end = (*offset + 4.min(*limit as usize)).min(content.len());",
            "            if file.path == \"data/slow.txt\" {\n                std::thread::sleep(std::time::Duration::from_millis(300));\n            }\n            let end = (*offset + 4.min(*limit as usize)).min(content.len());",
        )
        .replace(
            "(\"data/latin1.bin\".to_owned(), vec![0xff, 0xfe]),",
            "(\"data/latin1.bin\".to_owned(), vec![0xff, 0xfe]),\n        (\"data/slow.txt\".to_owned(), b\"slow\".to_vec()),",
        );
    assert!(
        text.contains("close exploded") && text.contains("data/slow.txt\".to_owned(), b\"slow\"")
    );
    fs::write(&library, text).unwrap();
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as fs from "std/fs"
import { FileSystem } from "std/fs"
import * as effects from "std/effect"
import * as paths from "std/path"
import * as time from "std/time"
import { Clock } from "std/clock"

fn millis value: Int -> time.Duration = match time.milliseconds value {
  Right duration -> duration
  Left _ -> millis 0
}

pub effect fn main -> Unit with Console, Clock, fileSystem: FileSystem fails String = do {
  slow <- paths.parse "data/slow.txt" |> effects.fromEither |> effects.mapError show
  late <- effects.timeout (millis 20) (fs.readBytes slow |> effects.mapError show)
  println (match late { Just _ -> "read"; Nothing -> "timed out" }) |> effects.mapError show
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(!run.status.success(), "{run:?}");
    assert!(
        !String::from_utf8_lossy(&run.stdout).contains("timed out"),
        "{run:?}"
    );
    assert!(stderr.contains("close exploded"), "{stderr}");
}

const HTTP_FIXTURE: &str = "examples/spec/fixtures/rust-provider-projects/memory-http-server";
const HTTP_PROVIDER: &str = "vendor/memory-http/native/http";

#[test]
fn an_http_server_provider_serves_requests_through_the_lent_handler() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), HTTP_FIXTURE);
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    // Each server takes its requests in order, a handler defect answers 500,
    // and a request after serveOnce's first or after the close is aborted.
    let mut rest = stderr.as_ref();
    for line in [
        "memory-http: listening on 127.0.0.1:1",
        "memory-http: GET /hello -> 200 content-type=text/plain; charset=utf-8 \"hello GET\"",
        "memory-http: POST /echo -> 201 x-echo=yes \"ping\"",
        "memory-http: GET /stream -> 200  stream [\"ab\", \"cd\"]",
        "native HTTP server: request handler failed: boom",
        "memory-http: GET /boom -> 500  \"\"",
        "memory-http: closed 1",
        "memory-http: listening on *:2",
        "memory-http: GET /once -> 200 content-type=text/plain; charset=utf-8 \"once\"",
        "memory-http: GET /again -> aborted",
        "memory-http: closed 2",
        "memory-http: listening on *:3",
        "memory-http: GET /slow -> aborted",
        "memory-http: closed 3",
    ] {
        let at = rest
            .find(line)
            .unwrap_or_else(|| panic!("{line} is missing or out of order in {stderr}"));
        rest = &rest[at + line.len()..];
    }
    // Every server closes once, after its requests ended.
    assert_eq!(stderr.matches("memory-http: closed").count(), 3, "{stderr}");
}

#[test]
fn a_server_that_listens_after_cancellation_takes_no_request_and_is_closed() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), HTTP_FIXTURE);
    let library = package.join(HTTP_PROVIDER).join("src/lib.rs");
    // Listening on port 4 takes long.
    let text = fs::read_to_string(&library).unwrap().replace(
        "            eprintln!(\"memory-http: listening on {hostname}:{port}\");",
        "            if *port == 4 {\n                std::thread::sleep(std::time::Duration::from_millis(300));\n            }\n            eprintln!(\"memory-http: listening on {hostname}:{port}\");",
    );
    assert!(text.contains("from_millis(300)"));
    fs::write(&library, text).unwrap();
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as server from "std/http/server"
import * as effects from "std/effect"
import * as time from "std/time"
import { Clock } from "std/clock"

fn millis value: Int -> time.Duration = match time.milliseconds value {
  Right duration -> duration
  Left _ -> millis 0
}

pub effect fn main -> Unit with Console, Clock, { httpServer: server.HttpServer } fails String = do {
  late <- effects.timeout (millis 20) (server.listen { port: 4, handler: server.pureHandler (\_: server.HttpServerRequest -> server.emptyResponse 204 []) } |> effects.mapError server.errorMessage)
  println (match late { Just _ -> "listening"; Nothing -> "listen timed out" }) |> effects.mapError show
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(String::from_utf8_lossy(&run.stdout), "listen timed out\n");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("memory-http: GET /late -> aborted"),
        "{stderr}"
    );
    assert_eq!(
        stderr.matches("memory-http: closed 4").count(),
        1,
        "{stderr}"
    );
}

#[test]
fn invalid_listen_options_and_a_failed_close_are_defects() {
    for (case, port, injected, expected) in [
        (
            "port",
            "70000",
            "",
            "HttpServer#listen (input): HTTP server options are invalid",
        ),
        (
            "close",
            "1",
            "panic!(\"close exploded\");",
            "HttpServer#close (call): the provider panicked: close exploded",
        ),
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let package = fixture_at(scratch.path(), HTTP_FIXTURE);
        let library = package.join(HTTP_PROVIDER).join("src/lib.rs");
        let text = fs::read_to_string(&library).unwrap().replace(
            "            eprintln!(\"memory-http: closed {}\", server.port);",
            &format!("            {injected}\n            eprintln!(\"memory-http: closed {{}}\", server.port);"),
        );
        assert!(text.contains(injected), "{case}");
        fs::write(&library, text).unwrap();
        fs::write(
            package.join("src/main.ssrg"),
            format!(
                r#"import * as server from "std/http/server"
import * as effects from "std/effect"

pub effect fn main -> Unit with Console, {{ httpServer: server.HttpServer }} fails String = do {{
  handle <- server.listen {{ port: {port}, handler: server.pureHandler (\_: server.HttpServerRequest -> server.emptyResponse 204 []) }} |> effects.mapError server.errorMessage
  server.close handle
  println "closed" |> effects.mapError show
}}
"#
            ),
        )
        .unwrap();
        lock(&package);
        successful(build(&package));
        let run = bounded(&mut Command::new(program(&package)), &package);
        assert!(!run.status.success(), "{case}: {run:?}");
        assert!(
            !String::from_utf8_lossy(&run.stdout).contains("closed"),
            "{case}: {run:?}"
        );
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(stderr.contains(expected), "{case}: {stderr}");
    }
}

#[test]
fn a_request_the_codec_rejects_is_aborted_and_the_server_keeps_serving() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), HTTP_FIXTURE);
    let library = package.join(HTTP_PROVIDER).join("src/lib.rs");
    // The provider hands over /hello as Unit.
    let text = fs::read_to_string(&library).unwrap().replace(
        "        let invocation = callback.invoke(request(method, path, body));",
        "        let invocation = callback.invoke(if path == \"/hello\" {\n            Value::Unit\n        } else {\n            request(method, path, body)\n        });",
    );
    assert!(text.contains("Value::Unit\n"));
    fs::write(&library, text).unwrap();
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("HttpServer#listen (callback input): invalid request"),
        "{stderr}"
    );
    assert!(
        stderr.contains("memory-http: GET /hello -> aborted"),
        "{stderr}"
    );
    assert!(
        stderr.contains("memory-http: POST /echo -> 201 x-echo=yes \"ping\""),
        "{stderr}"
    );
}

const WS_SERVER_FIXTURE: &str =
    "examples/spec/fixtures/rust-provider-projects/memory-websocket-server";
const WS_SERVER_PROVIDER: &str = "vendor/memory-ws/native/ws";

#[test]
fn a_websocket_server_provider_hands_connections_to_the_lent_handler() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), WS_SERVER_FIXTURE);
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    // The handlers answer through the provider; the provider closes each
    // connection as its handler ended, and the server's close closes the
    // open ones with 1001 and waits for their handlers.
    let mut rest = stderr.as_ref();
    for line in [
        "memory-ws: listening on 1/socket",
        "memory-ws: chat got text \"echo hello\"",
        "memory-ws: chat got bytes [1, 2]",
        "memory-ws: chat closed 1000 \"handler completed\"",
        "memory-ws: boom closed 1011 \"handler failed\"",
        "memory-ws: server 1 closed",
        "memory-ws: listening on 2/quiet",
        "memory-ws: quiet closed 1001 \"server shutdown\"",
        "memory-ws: server 2 closed",
    ] {
        let at = rest
            .find(line)
            .unwrap_or_else(|| panic!("{line} is missing or out of order in {stderr}"));
        rest = &rest[at + line.len()..];
    }
    assert_eq!(stderr.matches("memory-ws: server").count(), 2, "{stderr}");
}

#[test]
fn a_connection_with_a_protocol_the_server_does_not_offer_runs_no_handler() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), WS_SERVER_FIXTURE);
    let library = package.join(WS_SERVER_PROVIDER).join("src/lib.rs");
    let text = fs::read_to_string(&library).unwrap().replace(
        "(\"protocol\", Value::String(protocol.into())),",
        "(\"protocol\", Value::String(if label == \"boom\" { \"other\" } else { protocol }.into())),",
    );
    assert!(text.contains("\"other\""));
    fs::write(&library, text).unwrap();
    lock(&package);
    successful(build(&package));
    // The server rejects that connection and keeps serving the others.
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout"))
            .unwrap()
            .replacen("[] open\n", "", 1)
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("WebSocketServer#listen (callback input): invalid accepted connection"),
        "{stderr}"
    );
    assert!(stderr.contains("memory-ws: boom closed 1011"), "{stderr}");
}

#[test]
fn a_websocket_server_that_listens_after_cancellation_runs_no_handler_and_is_closed() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), WS_SERVER_FIXTURE);
    let library = package.join(WS_SERVER_PROVIDER).join("src/lib.rs");
    // Listening on port 4 takes long.
    let text = fs::read_to_string(&library).unwrap().replace(
        "            eprintln!(\"memory-ws: listening on {port}{path}\");",
        "            if *port == 4 {\n                std::thread::sleep(std::time::Duration::from_millis(300));\n            }\n            eprintln!(\"memory-ws: listening on {port}{path}\");",
    );
    assert!(text.contains("from_millis(300)"));
    fs::write(&library, text).unwrap();
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as websocket from "std/websocket"
import * as server from "std/websocket/server"
import * as effects from "std/effect"
import * as streams from "std/stream"
import * as time from "std/time"
import { Clock } from "std/clock"

fn millis value: Int -> time.Duration = match time.milliseconds value {
  Right duration -> duration
  Left _ -> millis 0
}

fn capacity -> streams.BufferCapacity = match streams.bufferCapacity 4 {
  Right value -> value
  Left _ -> capacity ()
}

effect fn handler connection: websocket.WebSocketConnection -> Unit = effects.succeed ()

pub effect fn main -> Unit with Console, Clock, { webSocketServer: server.WebSocketServer } fails String = do {
  late <- effects.timeout (millis 20) (server.listen { port: 4, path: "/late", protocols: [], receiveBuffer: capacity (), handler } |> effects.mapError websocket.errorMessage)
  println (match late { Just _ -> "listening"; Nothing -> "listen timed out" }) |> effects.mapError show
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(String::from_utf8_lossy(&run.stdout), "listen timed out\n");
    let stderr = String::from_utf8_lossy(&run.stderr);
    // The connection closes once: with 1011 when the handler was refused
    // first, or with 1001 when the close came first.
    assert_eq!(
        stderr.matches("memory-ws: late closed").count(),
        1,
        "{stderr}"
    );
    assert_eq!(
        stderr.matches("memory-ws: server 4 closed").count(),
        1,
        "{stderr}"
    );
}

#[test]
fn invalid_websocket_server_options_and_a_failed_close_are_defects() {
    for (case, address, injected, expected) in [
        (
            "port",
            "port: 70000, path: \"/\"",
            "",
            "WebSocket server options are invalid",
        ),
        (
            "fragment",
            "port: 2, path: \"/ws#frag\"",
            "",
            "WebSocket server options are invalid",
        ),
        (
            "hostname",
            "hostname: \"local host\", port: 2, path: \"/\"",
            "",
            "WebSocket server options are invalid",
        ),
        (
            "close",
            "port: 2, path: \"/\"",
            "panic!(\"close exploded\");",
            "WebSocketServer#closeServer (call): the provider panicked: close exploded",
        ),
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let package = fixture_at(scratch.path(), WS_SERVER_FIXTURE);
        let library = package.join(WS_SERVER_PROVIDER).join("src/lib.rs");
        let text = fs::read_to_string(&library).unwrap().replace(
            "            eprintln!(\"memory-ws: server {} closed\", server.port);",
            &format!("            {injected}\n            eprintln!(\"memory-ws: server {{}} closed\", server.port);"),
        );
        assert!(text.contains(injected), "{case}");
        fs::write(&library, text).unwrap();
        fs::write(
            package.join("src/main.ssrg"),
            format!(
                r#"import * as websocket from "std/websocket"
import * as server from "std/websocket/server"
import * as effects from "std/effect"
import * as streams from "std/stream"

fn capacity -> streams.BufferCapacity = match streams.bufferCapacity 4 {{
  Right value -> value
  Left _ -> capacity ()
}}

effect fn handler connection: websocket.WebSocketConnection -> Unit = effects.succeed ()

pub effect fn main -> Unit with Console, {{ webSocketServer: server.WebSocketServer }} fails String = do {{
  handle <- server.listen {{ {address}, protocols: [], receiveBuffer: capacity (), handler }} |> effects.mapError websocket.errorMessage
  server.closeServer handle
  println "closed" |> effects.mapError show
}}
"#
            ),
        )
        .unwrap();
        lock(&package);
        successful(build(&package));
        let run = bounded(&mut Command::new(program(&package)), &package);
        assert!(!run.status.success(), "{case}: {run:?}");
        assert!(
            !String::from_utf8_lossy(&run.stdout).contains("closed"),
            "{case}: {run:?}"
        );
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(stderr.contains(expected), "{case}: {stderr}");
    }
}

#[test]
fn a_request_its_provider_abandons_cancels_the_handler() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), HTTP_FIXTURE);
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as server from "std/http/server"
import * as effects from "std/effect"
import * as deferred from "std/deferred"
import * as refs from "std/ref"
import * as time from "std/time"
import * as clock from "std/clock"
import { Clock } from "std/clock"

fn millis value: Int -> time.Duration = match time.milliseconds value {
  Right duration -> duration
  Left _ -> millis 0
}

effect fn note log: refs.Ref<String> -> message: String -> Unit = do {
  current <- refs.get log
  refs.set (current + message + ";") log
}

effect fn stall gate: deferred.Deferred<Never, server.HttpServerResponse> -> server.HttpServerResponse = deferred.await gate

effect fn hanging log: refs.Ref<String> -> request: server.HttpServerRequest -> server.HttpServerResponse = do {
  effects.acquireRelease (note log "hanging") (\_: Unit -> note log "released")
  gate <- deferred.make ()
  stall gate
}

pub effect fn main -> Unit with Console, Clock, { httpServer: server.HttpServer } fails String = do {
  log <- refs.make ""
  handle <- server.listen { port: 5, handler: hanging log } |> effects.mapError server.errorMessage
  clock.sleep (millis 300)
  notes <- refs.get log
  println ("before close " + notes) |> effects.mapError show
  server.close handle
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    // The handler is cancelled when the provider gives its request up, not
    // only when the server closes.
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "before close hanging;released;\n"
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("memory-http: GET /gone -> aborted"),
        "{stderr}"
    );
}

#[test]
fn a_concurrent_server_close_waits_for_the_close_in_flight() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), HTTP_FIXTURE);
    let library = package.join(HTTP_PROVIDER).join("src/lib.rs");
    // Closing takes long.
    let text = fs::read_to_string(&library).unwrap().replace(
        "            eprintln!(\"memory-http: closed {}\", server.port);",
        "            std::thread::sleep(std::time::Duration::from_millis(400));\n            eprintln!(\"memory-http: closed {}\", server.port);",
    );
    assert!(text.contains("from_millis(400)"));
    fs::write(&library, text).unwrap();
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as server from "std/http/server"
import * as effects from "std/effect"
import * as time from "std/time"
import * as clock from "std/clock"
import { Clock } from "std/clock"

fn millis value: Int -> time.Duration = match time.milliseconds value {
  Right duration -> duration
  Left _ -> millis 0
}

pub effect fn main -> Unit with Console, Clock, { httpServer: server.HttpServer } fails String = do {
  handle <- server.listen { port: 6, handler: server.pureHandler (\_: server.HttpServerRequest -> server.emptyResponse 204 []) } |> effects.mapError server.errorMessage
  first <- effects.fork (server.close handle)
  clock.sleep (millis 20)
  second <- effects.timeout (millis 100) (server.close handle)
  println (match second { Just _ -> "second close returned early"; Nothing -> "second close waited" }) |> effects.mapError show
  _ <- effects.await first
  println "done" |> effects.mapError show
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "second close waited\ndone\n"
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!(
        stderr.matches("memory-http: closed 6").count(),
        1,
        "{stderr}"
    );
}

#[test]
fn a_websocket_server_program_reading_messages_needs_the_close_an_overflow_calls() {
    let scratch = tempfile::tempdir().unwrap();
    let package = fixture_at(scratch.path(), WS_SERVER_FIXTURE);
    let library = package.join(WS_SERVER_PROVIDER).join("src/lib.rs");
    // The provider registers no closeConnection handler.
    let text = fs::read_to_string(&library).unwrap().replace(
        ".one_shot(\"closeConnection\", |input, _| {",
        ".one_shot(\"closeConnectionMissing\", |input, _| {",
    );
    assert!(text.contains("closeConnectionMissing"));
    fs::write(&library, text).unwrap();
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as websocket from "std/websocket"
import * as server from "std/websocket/server"
import * as effects from "std/effect"
import * as streams from "std/stream"

fn capacity -> streams.BufferCapacity = match streams.bufferCapacity 4 {
  Right value -> value
  Left _ -> capacity ()
}

effect fn handler connection: websocket.WebSocketConnection -> Unit = do {
  _ <- effects.attempt (websocket.messages connection |> streams.runCollect)
  effects.succeed ()
}

pub effect fn main -> Unit with Console, { webSocketServer: server.WebSocketServer } fails String = do {
  handle <- server.listen { port: 2, path: "/", protocols: [], receiveBuffer: capacity (), handler } |> effects.mapError websocket.errorMessage
  server.closeServer handle
  println "closed" |> effects.mapError show
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    // The registration does not match what the program uses, so it stops
    // before main.
    assert_eq!(run.status.code(), Some(2), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("closeConnection"), "{stderr}");
    assert!(String::from_utf8_lossy(&run.stdout).is_empty(), "{run:?}");
}

const SQLITE_FIXTURE: &str = "examples/spec/fixtures/rust-provider-projects/memory-sqlite";

fn sqlite_fixture(root: &Path) -> PathBuf {
    let package = fixture_at(root, SQLITE_FIXTURE);
    let sqlite_source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec/packages/sqlite");
    copy(&sqlite_source, &root.join("packages/sqlite"));
    let manifest_path = package.join("seseragi.toml");
    let manifest = fs::read_to_string(&manifest_path)
        .unwrap()
        .replace("\"../../../packages/sqlite\"", "\"../packages/sqlite\"");
    fs::write(&manifest_path, manifest).unwrap();
    package
}

#[test]
fn a_sqlite_provider_runs_queries_transactions_decoders_and_errors() {
    let scratch = tempfile::tempdir().unwrap();
    let package = sqlite_fixture(scratch.path());
    lock(&package);
    let lock_text = fs::read_to_string(package.join("seseragi.lock")).unwrap();
    assert!(lock_text.contains("provider = \"acceptance/memory-sqlite#sqlite\""));
    assert!(lock_text.contains("service = \"seseragi/sqlite::Sqlite\""));
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("sqlite-provider: rollback"), "{stderr}");
    assert!(stderr.contains("sqlite-provider: close"), "{stderr}");
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(package.join("out/rust-backend.json")).unwrap()).unwrap();
    let sqlite = metadata["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|receipt| receipt["service"] == "seseragi/sqlite::Sqlite")
        .unwrap();
    assert_eq!(sqlite["provider"], "acceptance/memory-sqlite#sqlite");
    assert_eq!(sqlite["selection"], "explicit");
}

#[test]
fn a_sqlite_provider_rolls_back_and_closes_on_scope_exit_and_invalid_cell_is_a_defect() {
    let scratch = tempfile::tempdir().unwrap();
    let package = sqlite_fixture(scratch.path());
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as sqlite from "sqlite"
import { Statement } from "sqlite"

pub effect fn main -> Unit with sqlite: sqlite.Sqlite fails sqlite.Error = do {
  database <- sqlite.openMemory 1000
  _ <- sqlite.query database (Statement { sql: "select_invalid_cell", values: sqlite.emptyValues () }) (sqlite.int "id")
  sqlite.close database
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert_eq!(run.status.code(), Some(70), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("provider-boundary defect") && stderr.contains("sqlite-provider: close"),
        "{stderr}"
    );
}

#[test]
fn sqlite_input_that_sqlite_cannot_take_is_a_failure() {
    let scratch = tempfile::tempdir().unwrap();
    let package = sqlite_fixture(scratch.path());
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as effects from "std/effect"
import * as sqlite from "sqlite"
import { DriverError, FileConfig, Statement } from "sqlite"

fn told result: Either<sqlite.Error, Unit> -> String = match result {
  Left (sqlite.DriverFailure DriverError { message: message }) -> message
  Left _ -> "another failure"
  Right _ -> "success"
}

effect fn select database: sqlite.Database -> sql: String -> values: Array<sqlite.Value>
  -> Unit with sqlite: sqlite.Sqlite fails sqlite.Error = do {
  _ <- sqlite.query database (Statement { sql: sql, values: values }) (sqlite.int "id")
  succeed ()
}

effect fn file name: String -> readOnly: Bool -> timeout: Int
  -> Unit with sqlite: sqlite.Sqlite fails sqlite.Error = do {
  _ <- sqlite.openFile FileConfig {
    filename: name, readOnly: readOnly, create: True, busyTimeoutMillis: timeout
  }
  succeed ()
}

effect fn say result: Either<sqlite.Error, Unit> -> Unit with Console fails sqlite.Error =
  println (told result) |> mapError (\_ -> sqlite.DriverFailure DriverError {
    operation: "println", code: "", message: ""
  })

pub effect fn main -> Unit with sqlite: sqlite.Sqlite, Console fails sqlite.Error = do {
  database <- sqlite.openMemory 1000
  empty <- effects.attempt $ select database "" []
  say empty
  nul <- effects.attempt $ select database "select 1\0" []
  say nul
  nan <- effects.attempt $ select database "select ?" [sqlite.floatValue (0.0 / 0.0)]
  say nan
  both <- effects.attempt $ file "a.db" True 1
  say both
  late <- effects.attempt $ file "a.db" False (-1)
  say late
  sqlite.close database
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "the SQL is empty\nthe SQL contains NUL\nNaN cannot be bound\n\
         a read-only database cannot be created\nthe busy timeout is out of range\n",
        "{run:?}"
    );
    assert_eq!(run.status.code(), Some(0), "{run:?}");
}

#[test]
fn a_sqlite_transaction_rolls_back_and_scope_closes_database() {
    let scratch = tempfile::tempdir().unwrap();
    let package = sqlite_fixture(scratch.path());
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as console from "std/console"
import * as effects from "std/effect"
import * as sqlite from "sqlite"
import { DriverError, Statement } from "sqlite"

fn consoleError _error: console.ConsoleError -> sqlite.Error =
  sqlite.DriverFailure (DriverError {
    operation: "console",
    code: "CONSOLE_ERROR",
    message: "console write failed",
  })

pub effect fn main -> Unit with Console, sqlite: sqlite.Sqlite fails sqlite.Error = do {
  database <- sqlite.openMemory 1000
  _ <- sqlite.execute database (Statement { sql: "create table people (id integer, name text, active integer)", values: sqlite.emptyValues () })
  _ <- sqlite.transaction database (
    sqlite.transactionThen (
      sqlite.transactionExecute (Statement {
        sql: "insert into people (id, name, active) values (?, ?, ?)",
        values: [sqlite.intValue 1, sqlite.textValue "Inside", sqlite.boolValue True],
      })
    ) (
      sqlite.transactionExecute (Statement {
        sql: "insert into missing_table (id) values (?)",
        values: [sqlite.intValue 1],
      })
    )
  ) |> effects.attempt
  rows <- sqlite.query database (Statement { sql: "select id, name, active from people order by id", values: sqlite.emptyValues () }) (sqlite.int "id")
  console.println `rows-after-rollback:${show rows.rows}` |> effects.mapError consoleError
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "rows-after-rollback:[]\n"
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("sqlite-provider: rollback"), "{stderr}");
    // Scope exit finalizer closes the database automatically without explicit sqlite.close.
    assert!(stderr.contains("sqlite-provider: close"), "{stderr}");
}

const POSTGRES_FIXTURE: &str = "examples/spec/fixtures/rust-provider-projects/memory-postgres";

fn postgres_fixture(root: &Path) -> PathBuf {
    let package = fixture_at(root, POSTGRES_FIXTURE);
    let postgres_source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec/packages/postgres");
    copy(&postgres_source, &root.join("packages/postgres"));
    let manifest_path = package.join("seseragi.toml");
    let manifest = fs::read_to_string(&manifest_path)
        .unwrap()
        .replace("\"../../../packages/postgres\"", "\"../packages/postgres\"");
    fs::write(&manifest_path, manifest).unwrap();
    package
}

#[test]
fn a_postgres_provider_runs_pool_queries_transactions_cursors_decoders_and_errors() {
    let scratch = tempfile::tempdir().unwrap();
    let package = postgres_fixture(scratch.path());
    lock(&package);
    let lock_text = fs::read_to_string(package.join("seseragi.lock")).unwrap();
    assert!(lock_text.contains("provider = \"acceptance/memory-postgres#postgres\""));
    assert!(lock_text.contains("service = \"seseragi/postgres::Postgres\""));
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains("postgres-provider: rollback"), "{stderr}");
    assert!(
        stderr.contains("postgres-provider: closeCursor"),
        "{stderr}"
    );
    assert!(stderr.contains("postgres-provider: closePool"), "{stderr}");
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(package.join("out/rust-backend.json")).unwrap()).unwrap();
    let postgres = metadata["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|receipt| receipt["service"] == "seseragi/postgres::Postgres")
        .unwrap();
    assert_eq!(postgres["provider"], "acceptance/memory-postgres#postgres");
    assert_eq!(postgres["selection"], "explicit");
}

#[test]
fn postgres_input_that_postgresql_cannot_take_is_a_failure() {
    let scratch = tempfile::tempdir().unwrap();
    let package = postgres_fixture(scratch.path());
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as bytes from "std/bytes"
import * as effects from "std/effect"
import * as postgres from "postgres"
import { Config, DriverError, Query, QueryResult } from "postgres"

fn told<A> result: Either<postgres.Error, A> -> String = match result {
  Left (postgres.DriverFailure DriverError { message: message }) -> message
  Left _ -> "another failure"
  Right _ -> "success"
}

effect fn say text: String -> Unit with Console fails postgres.Error =
  println text |> mapError (\_ -> postgres.DriverFailure DriverError {
    operation: "println", code: "", message: ""
  })

fn sql text: String -> Query = Query { text: text, values: [] }

pub effect fn main -> Unit with postgres: postgres.Postgres, Console fails postgres.Error = do {
  unnamed <- effects.attempt $ postgres.openPool Config { connectionString: "", maxConnections: 1 }
  say (told unnamed)
  none <- effects.attempt $ postgres.openPool Config { connectionString: "db", maxConnections: 0 }
  say (told none)
  pool <- postgres.openPool Config { connectionString: "db", maxConnections: 1 }
  empty <- effects.attempt $ postgres.query pool (sql "") (postgres.int "id")
  say (told empty)
  nul <- effects.attempt $ postgres.openCursor (sql "select 1\0") pool
  say (told nul)
  cursor <- postgres.openCursor (sql "select id, name, active from people order by id") pool
  zero <- effects.attempt $ postgres.fetch 0 (postgres.int "id") cursor
  say (told zero)
  postgres.closeCursor cursor
  postgres.query pool Query {
    text: "insert into items (id, score, payload, note) values ($1, $2, $3, $4)",
    values: [
      postgres.intValue 1,
      postgres.floatValue (0.0 / 0.0),
      postgres.bytesValue (bytes.empty ()),
      postgres.nullValue ()
    ]
  } (postgres.int "id")
  items <- postgres.query pool (sql "select id, score, payload, note from items") (postgres.float "score")
  let QueryResult { rows: rows } = items
  say (show rows)
  postgres.closePool pool
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "the connection string is empty\n\
         the maximum number of connections is out of range\n\
         the SQL is empty\nthe SQL contains NUL\n\
         the fetch limit is out of range\n[NaN]\n",
        "{run:?}"
    );
    assert_eq!(run.status.code(), Some(0), "{run:?}");
}

#[test]
fn a_postgres_provider_closes_cursors_before_pool_on_scope_exit() {
    let scratch = tempfile::tempdir().unwrap();
    let package = postgres_fixture(scratch.path());
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as effects from "std/effect"
import * as postgres from "postgres"
import { Config, Query } from "postgres"

pub effect fn main -> Unit with postgres: postgres.Postgres fails postgres.Error = do {
  pool <- postgres.openPool (Config {
    connectionString: "postgres://fixture:fixture@127.0.0.1:5432/test",
    maxConnections: 2,
  })
  cursor <- postgres.openCursor (Query { text: "select id, name, active from people order by id", values: postgres.emptyValues () }) pool
  _ <- postgres.fetch 1 (postgres.int "id") cursor
  effects.succeed ()
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = successful(bounded(&mut Command::new(program(&package)), &package));
    let stderr = String::from_utf8_lossy(&run.stderr);
    let cursor_pos = stderr
        .find("postgres-provider: closeCursor")
        .unwrap_or_else(|| panic!("missing closeCursor in {stderr}"));
    let pool_pos = stderr
        .find("postgres-provider: closePool")
        .unwrap_or_else(|| panic!("missing closePool in {stderr}"));
    assert!(
        cursor_pos < pool_pos,
        "cursor must close before pool: {stderr}"
    );
}

#[test]
fn a_postgres_provider_boundary_violation_is_a_defect() {
    let scratch = tempfile::tempdir().unwrap();
    let package = postgres_fixture(scratch.path());
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as postgres from "postgres"
import { Config, Query } from "postgres"

pub effect fn main -> Unit with postgres: postgres.Postgres fails postgres.Error = do {
  pool <- postgres.openPool (Config {
    connectionString: "postgres://fixture:fixture@127.0.0.1:5432/test",
    maxConnections: 2,
  })
  _ <- postgres.query pool (Query { text: "select_invalid_cell", values: postgres.emptyValues () }) (postgres.int "id")
  postgres.closePool pool
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert_eq!(run.status.code(), Some(70), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("provider-boundary defect")
            && stderr.contains("postgres-provider: closePool"),
        "{stderr}"
    );
}

#[test]
fn a_postgres_commit_after_pool_closure_is_rejected() {
    let scratch = tempfile::tempdir().unwrap();
    let package = postgres_fixture(scratch.path());
    let library = package.join("vendor/memory-postgres/native/postgres/src/lib.rs");
    let text = fs::read_to_string(&library).unwrap().replace(
        "    if trimmed == \"select_invalid_cell\" {",
        "    if trimmed == \"slow_tx_query\" {\n        std::thread::sleep(std::time::Duration::from_millis(150));\n        return done(Value::record([\n            (\"rows\", Value::Array(vec![Value::record([(\"id\", Value::Int(1))])])),\n            (\"rowCount\", Value::Int(1)),\n            (\"command\", Value::String(\"SELECT\".into())),\n        ]));\n    }\n    if trimmed == \"select_invalid_cell\" {",
    );
    assert!(text.contains("slow_tx_query"));
    fs::write(&library, text).unwrap();
    fs::write(
        package.join("src/main.ssrg"),
        r#"import * as effects from "std/effect"
import * as time from "std/time"
import * as clock from "std/clock"
import { Clock } from "std/clock"
import * as postgres from "postgres"
import { Config, Query } from "postgres"

fn millis value: Int -> time.Duration = match time.milliseconds value {
  Right duration -> duration
  Left _ -> millis 0
}

pub effect fn main -> Unit with Clock, postgres: postgres.Postgres fails postgres.Error = do {
  pool <- postgres.openPool (Config {
    connectionString: "postgres://fixture:fixture@127.0.0.1:5432/test",
    maxConnections: 2,
  })
  closer <- effects.fork (do {
    _ <- clock.sleep (millis 20)
    postgres.closePool pool
  })
  _ <- postgres.transaction pool (
    postgres.transactionQuery
      (Query { text: "slow_tx_query", values: postgres.emptyValues () })
      (postgres.int "id")
  )
  _ <- effects.join closer
  effects.succeed ()
}
"#,
    )
    .unwrap();
    lock(&package);
    successful(build(&package));
    let run = bounded(&mut Command::new(program(&package)), &package);
    assert_eq!(run.status.code(), Some(70), "{run:?}");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        (stderr.contains("PostgreSQL transaction resource is closed")
            || stderr.contains("PostgreSQL pool resource is closed"))
            && stderr.contains("postgres-provider: rollback")
            && stderr.contains("postgres-provider: closePool"),
        "{stderr}"
    );
}
