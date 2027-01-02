#[path = "support/project_stdout.rs"]
mod project_stdout;

use std::ffi::OsStr;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(unix)]
#[path = "support/generic_impl_process.rs"]
mod process;

static NEXT_LOCKED_PROJECT_ID: AtomicU64 = AtomicU64::new(0);
static NEXT_FORMAT_DIRECTORY_ID: AtomicU64 = AtomicU64::new(0);

fn repository_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

struct LockedProject {
    root: PathBuf,
    path: PathBuf,
}

impl LockedProject {
    fn copy(source: &Path) -> Self {
        fn copy_directory(source: &Path, destination: &Path) {
            fs::create_dir_all(destination).unwrap();
            for entry in fs::read_dir(source).unwrap() {
                let entry = entry.unwrap();
                let from = entry.path();
                let to = destination.join(entry.file_name());
                if from.is_dir() {
                    copy_directory(&from, &to);
                } else if entry.file_name() != "seseragi.lock" {
                    fs::copy(from, to).unwrap();
                }
            }
        }

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = NEXT_LOCKED_PROJECT_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "seseragi-run-locked-{}-{nonce}-{sequence}",
            std::process::id()
        ));
        let path = root.join("project");
        copy_directory(source, &path);
        let updated = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["lock", "update"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            updated.status.success(),
            "{}",
            String::from_utf8_lossy(&updated.stderr)
        );
        Self { root, path }
    }
}

impl Deref for LockedProject {
    type Target = Path;

    fn deref(&self) -> &Self::Target {
        &self.path
    }
}

impl AsRef<Path> for LockedProject {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<OsStr> for LockedProject {
    fn as_ref(&self) -> &OsStr {
        self.path.as_os_str()
    }
}

impl Drop for LockedProject {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn assert_target_mismatch(output: &std::process::Output) {
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    let stderr = String::from_utf8_lossy(&output.stderr);
    for expected in ["SES-K0203 provider.target-mismatch", "browser"] {
        assert!(
            stderr.contains(expected),
            "missing {expected:?} in {stderr}"
        );
    }
    if stderr.contains("target mismatch before execution") {
        for expected in [
            "required capabilities: dom",
            "selected target: process",
            "selected target capabilities: console, logger, stdin, process",
            "missing capabilities: dom",
            "available target contracts: browser",
        ] {
            assert!(
                stderr.contains(expected),
                "missing {expected:?} in {stderr}"
            );
        }
    } else {
        for expected in [
            "standard module `std/web/dom`",
            "target: bun-process",
            "compatible targets: browser",
        ] {
            assert!(
                stderr.contains(expected),
                "missing {expected:?} in {stderr}"
            );
        }
    }
    assert!(!stderr.contains("runtime defect"));
}

#[test]
fn rejects_unsupported_dom_before_single_file_and_project_execution() {
    let fixtures = repository_root().join("crates/seseragi-cli/tests/fixtures");
    let file = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(fixtures.join("target-mismatch.ssrg"))
        .output()
        .unwrap();
    assert_target_mismatch(&file);
    for project in [
        fixtures.join("target-mismatch-project"),
        repository_root().join("examples/spec/fixtures/projects/std-parity-target"),
    ] {
        let project = LockedProject::copy(&project);
        let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(&project)
            .output()
            .unwrap();
        assert_target_mismatch(&output);
        assert_import_mismatch(
            &String::from_utf8_lossy(&output.stderr),
            "src/main.ssrg:0..34",
        );
    }
}

fn assert_import_mismatch(stderr: &str, location: &str) {
    let mut lines = stderr.lines();
    let diagnostic = lines.find(|line| line.contains("SES-K0203 provider.target-mismatch:"));
    assert!(diagnostic.is_some(), "missing target mismatch in {stderr}");
    let position = lines.next().unwrap_or_default().replace('\\', "/");
    assert!(
        position.trim_start().starts_with("at ") && position.ends_with(&format!("/{location}")),
        "expected {location} in {stderr}"
    );
}

#[test]
fn rejects_browser_only_file_module_at_the_import_on_process() {
    let project = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/file-target-mismatch"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&project)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_import_mismatch(&stderr, "src/main.ssrg:0..36");
    for expected in ["std/web/file", "target `bun-process`"] {
        assert!(
            stderr.contains(expected),
            "missing {expected:?} in {stderr}"
        );
    }
}

#[test]
fn runs_the_phase_one_program_without_fixture_metadata() {
    let root = repository_root();
    let program = root.join("examples/spec/artifacts/schema-1/rock-paper-scissors-cli/main.ssrg");
    let mut child = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(program)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"rock\nscissors\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "Player 1 wins!\n");
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_the_stdin_lines_project_with_console_and_structured_logging() {
    let package =
        LockedProject::copy(&repository_root().join("examples/spec/fixtures/projects/stdin-lines"));
    let mut child = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&fs::read(package.join("input.txt")).unwrap())
        .unwrap();
    let output = child.wait_with_output().unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.stdout,
        fs::read(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(
        output.stderr,
        fs::read(package.join("expected.stderr")).unwrap()
    );
}

#[test]
fn keeps_log_correlation_explicit_and_domain_error_messages_safe() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/log-correlation"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.stdout,
        fs::read(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(
        output.stderr,
        fs::read(package.join("expected.stderr")).unwrap()
    );
    assert!(!output
        .stdout
        .windows(b"private-".len())
        .any(|w| w == b"private-"));
    assert!(!output
        .stderr
        .windows(b"private-".len())
        .any(|w| w == b"private-"));
}

#[test]
fn renders_typed_failure_and_preserves_the_program_exit_class() {
    let root = repository_root();
    let program = root.join("examples/spec/artifacts/schema-1/rock-paper-scissors-cli/main.ssrg");
    let mut child = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(program)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"lizard\n").unwrap();
    let output = child.wait_with_output().unwrap();

    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "UnknownHand lizard\n"
    );
}

#[test]
fn renders_unhandled_typed_failure_as_one_json_runtime_diagnostic() {
    let program = repository_root()
        .join("examples/spec/artifacts/schema-1/rock-paper-scissors-cli/main.ssrg");
    let mut child = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(program)
        .args(["--diagnostic-format", "json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"lizard\n").unwrap();
    let output = child.wait_with_output().unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    let diagnostic: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(diagnostic["schema"], 1);
    assert_eq!(diagnostic["kind"], "TypedFailure");
    assert_eq!(diagnostic["phase"], serde_json::Value::Null);
    assert_eq!(diagnostic["message"], "UnknownHand lizard");
    assert_eq!(diagnostic["groups"], serde_json::json!([]));
}

#[test]
fn runs_the_manifest_discovered_split_phase_one_program() {
    let package = LockedProject::copy(
        &repository_root()
            .join("examples/spec/artifacts/project-schema-1/rock-paper-scissors-cli-split"),
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(".")
        .current_dir(&package)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"paper\nrock\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "Player 1 wins!\n");
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn renders_a_split_package_typed_failure() {
    let package = LockedProject::copy(
        &repository_root()
            .join("examples/spec/artifacts/project-schema-1/rock-paper-scissors-cli-split"),
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"lizard\n").unwrap();
    let output = child.wait_with_output().unwrap();

    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "InputFailure (UnknownHand lizard)\n"
    );
}

#[test]
fn runs_a_local_path_dependency_package() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/package-path-dependency-basic"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_the_portable_standard_parity_package() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/std-parity-portable"),
    );
    let expected = std::fs::read_to_string(package.join("expected.stdout")).unwrap();
    let source_entry = package.join("src/main.ssrg");
    for entry in [package.as_ref(), source_entry.as_path()] {
        let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(entry)
            .output()
            .unwrap();

        assert_eq!(
            output.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    }
}

#[test]
fn runs_imported_derived_json_codecs() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/imported-derived-json-codecs"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn array_index_evaluates_receiver_and_offset_once_in_source_order() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/foreign-pure-load"),
    );
    fs::create_dir_all(package.join("host")).unwrap();
    fs::write(
        package.join("host/order.mjs"),
        r#"
const events = [];
export function values() { events.push("receiver"); return [10, 20]; }
export function offset() { events.push("index"); return 1; }
export function trace() { return events.join(","); }
"#,
    )
    .unwrap();
    fs::write(
        package.join("src/main.ssrg"),
        r#"
foreign "typescript" from "../host/order.mjs" {
  pure fn values unit: Unit -> Array<Int>
  pure fn offset unit: Unit -> Int
  pure fn trace unit: Unit -> String
}
let selected = (values ())[offset ()]
pub effect fn main = do {
  println $ show selected
  println (trace ())
}
"#,
    )
    .unwrap();
    let updated = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(["lock", "update"])
        .arg(&package)
        .output()
        .unwrap();
    assert!(
        updated.status.success(),
        "{}",
        String::from_utf8_lossy(&updated.stderr)
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "Just 20\nreceiver,index\n"
    );
}

#[test]
fn foreign_callbacks_ignore_extra_host_arguments_and_nullable_results_become_maybe() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/foreign-pure-load"),
    );
    fs::write(
        package.join("host/interop.mjs"),
        r#"
const table = { value: "found", null: null };
export const lookup = (key) => table[key];
export const mapValues = (callback, values) => values.map(callback);
export const callWithNothing = (callback) => callback();
"#,
    )
    .unwrap();
    let run = |main: &str| {
        fs::write(package.join("src/main.ssrg"), main).unwrap();
        let updated = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["lock", "update"])
            .arg(&package)
            .output()
            .unwrap();
        assert!(
            updated.status.success(),
            "{}",
            String::from_utf8_lossy(&updated.stderr)
        );
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(&package)
            .output()
            .unwrap()
    };
    let output = run(r#"
foreign "typescript" from "../host/interop.mjs" {
  pure fn lookup key: String -> Js.Nullable<String>
  pure fn mapValues callback: (String -> String) -> values: Array<String> -> Array<String>
}
pub effect fn main = do {
  println $ show (mapValues (\s -> s + "!") ["a", "b"])
  println $ show (Js.nullableToMaybe (lookup "value"))
  println $ show (Js.nullableToMaybe (lookup "null"))
  println $ show (Js.nullableToMaybe (lookup "missing"))
}
"#);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "[a!, b!]\nJust found\nNothing\nNothing\n"
    );

    // Fewer arguments than the callback declares is still a defect, and the
    // diagnostic says why.
    let output = run(r#"
foreign "typescript" from "../host/interop.mjs" {
  pure fn callWithNothing callback: (String -> String) -> String
}
pub effect fn main = println (callWithNothing (\s -> s))
"#);
    assert_eq!(output.status.code(), Some(70));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(
            "foreign pure binding callWithNothing threw: \
             argument 1 was called with 0 argument(s), expected 1"
        ),
        "{stderr}"
    );
}

#[test]
fn runs_array_index() {
    let package =
        LockedProject::copy(&repository_root().join("examples/spec/fixtures/projects/array-index"));
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_transformers() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/transformers"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_monoid_wrappers() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/monoid-wrappers"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_effect_until() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/effect-until"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_effect_match() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/effect-match"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");

    let artifact = package.root.join("artifact");
    let built = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("build")
        .arg(&package)
        .arg("--out-dir")
        .arg(&artifact)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    fs::write(
        artifact.join("lifecycle.ts"),
        include_str!("fixtures/effect-match-lifecycle.ts"),
    )
    .unwrap();
    let lifecycle = Command::new("bun")
        .arg("run")
        .arg("lifecycle.ts")
        .current_dir(&artifact)
        .output()
        .unwrap();
    assert!(
        lifecycle.status.success(),
        "{}",
        String::from_utf8_lossy(&lifecycle.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&lifecycle.stdout),
        "coldness, failure, cancellation: ok\n"
    );
    assert!(
        lifecycle.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&lifecycle.stderr)
    );
}

#[test]
fn runs_foreign_string_scalars() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/foreign-string-scalars"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_hkt_erasure() {
    let package =
        LockedProject::copy(&repository_root().join("examples/spec/fixtures/projects/hkt-erasure"));
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_callable_values() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/callable-values"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_inline_polymorphic_inference() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/inline-polymorphic-inference"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_imported_derived_structural_instances() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/imported-derived-structural"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_effect_temporal_control() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/effect-temporal-control"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_reproducible_random_seed() {
    for fixture in ["random-seed", "random-shuffle"] {
        let package = LockedProject::copy(
            &repository_root()
                .join("examples/spec/fixtures/projects")
                .join(fixture),
        );
        let first = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(&package)
            .output()
            .unwrap();
        let second = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(&package)
            .output()
            .unwrap();

        let expected = std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap();
        for output in [first, second] {
            assert_eq!(
                output.status.code(),
                Some(0),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
            assert_eq!(String::from_utf8_lossy(&output.stderr), "");
        }
    }
}

#[test]
fn command_line_random_seed_overrides_the_manifest_for_one_run() {
    let package =
        LockedProject::copy(&repository_root().join("examples/spec/fixtures/projects/random-seed"));
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(&package)
            .args(["--random-seed", "17"])
            .output()
            .unwrap()
    };
    let first = run();
    let second = run();

    assert_eq!(first.status.code(), Some(0));
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(first.stdout, second.stdout);
    assert_ne!(
        first.stdout,
        fs::read(project_stdout::expected_file(&package)).unwrap(),
        "the manifest seed must not win over the invocation"
    );
    assert_eq!(String::from_utf8_lossy(&first.stderr), "");
    assert_eq!(String::from_utf8_lossy(&second.stderr), "");
}

#[test]
fn runs_pinned_timezones_with_explicit_dst_resolution() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/timezones-dst"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_filesystem_temporary_cleanup() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/filesystem-temporary-cleanup"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_captured_child_process_from_relative_and_absolute_package_paths() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/child-process-captured"),
    );
    let source = std::fs::read_to_string(package.join("src/main.ssrg")).unwrap();
    assert!(!source.contains("runtime-bun"));
    assert!(!source.contains("node:child_process"));

    let expected = std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap();
    assert_child_process_run(&package, Path::new("."), &expected);
    assert_child_process_run(&package.root, Path::new("./project"), &expected);
    assert_child_process_run(&repository_root(), &package, &expected);
}

fn assert_child_process_run(current_directory: &Path, package: &Path, expected: &str) {
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(package)
        .current_dir(current_directory)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_effect_concurrency_primitives() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/effect-concurrency-primitives"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_effect_tail_recursive_queue_worker_to_completion() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/effect-tail-recursion"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[cfg(unix)]
fn interrupt_process_target(package: &LockedProject) -> std::process::Output {
    use std::os::unix::fs::PermissionsExt;

    let directory = package.root.join("interrupt");
    let bin = directory.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let bun = process::runtime("bun", &directory);
    let pid_file = directory.join("runtime.pid");
    let preload = directory.join("interrupt.cjs");
    fs::write(
        &preload,
        r#"const fs = require("node:fs");
const timeout = setTimeout(() => process.exit(124), 10000);
const ready = setInterval(() => {
  if (process.listenerCount("SIGINT") === 0) return;
  clearInterval(ready);
  fs.writeFileSync(process.env.SESERAGI_INTERRUPT_PID, String(process.pid));
  process.kill(process.pid, "SIGINT");
}, 5);
timeout.unref();
ready.unref();
"#,
    )
    .unwrap();
    let wrapper = bin.join("bun");
    let executable = format!("'{}'", bun.to_str().unwrap().replace('\'', "'\\''"));
    fs::write(&wrapper, format!(
        "#!/bin/sh\nif [ \"$1\" = run ]; then shift; exec {executable} run --preload \"$SESERAGI_INTERRUPT_PRELOAD\" \"$@\"; fi\nexec {executable} \"$@\"\n"
    )).unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    let mut paths = vec![bin];
    paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    let mut child = process::OwnedChild::start(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(package)
            .env("PATH", std::env::join_paths(paths).unwrap())
            .env("SESERAGI_INTERRUPT_PRELOAD", preload)
            .env("SESERAGI_INTERRUPT_PID", &pid_file),
        &directory,
    );
    fs::write(directory.join("cli.pid"), child.id().to_string()).unwrap();
    let output = child.wait(Duration::from_secs(15));
    let runtime_pid: u32 = fs::read_to_string(pid_file)
        .unwrap_or_else(|error| {
            panic!(
                "runtime did not record its SIGINT: {error}\nstdout:\n{}\nstderr:\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            )
        })
        .parse()
        .unwrap();
    assert!(runtime_pid > 0);
    output
}

#[cfg(unix)]
#[test]
fn forwards_interrupt_to_the_process_signal_stream() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/process-shutdown-forward"),
    );
    let output = interrupt_process_target(&package);

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.stdout,
        fs::read(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn command_line_signal_policy_overrides_the_manifest_for_one_run() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/process-shutdown-forward"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .args([
            "--signal-mode",
            "cancel",
            "--shutdown-grace-ms",
            "0",
            "--diagnostic-format",
            "json",
        ])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    let diagnostic: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(diagnostic["kind"], "TypedFailure");
    assert_eq!(diagnostic["phase"], serde_json::Value::Null);
    assert!(diagnostic["message"]
        .as_str()
        .unwrap()
        .contains("ReservedProcessSignal Interrupt"));
}

#[cfg(unix)]
#[test]
fn cancels_the_root_effect_and_preserves_the_signal_exit_status() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/process-shutdown-cancel"),
    );
    let output = interrupt_process_target(&package);

    assert_eq!(output.status.code(), Some(130));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_effect_resource_scope() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/effect-resource-scope"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_stream_cold_resource() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/stream-cold-resource"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_typeclass_operator_parity_project() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/typeclass-operator-parity"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_standard_evidence_parity_project() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/standard-evidence-parity"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn diagnoses_missing_signal_monad_operator_instance() {
    let source = repository_root()
        .join("crates/seseragi-cli/tests/fixtures/typeclass-signal-monad-negative.ssrg");
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(source)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[SES-T0201]"), "{stderr}");
    assert!(stderr.contains("no Monad instance matches"), "{stderr}");
    assert!(!stderr.contains("runtime defect"), "{stderr}");
}

#[test]
fn diagnoses_intentionally_unavailable_float_eq_evidence() {
    let source = repository_root()
        .join("crates/seseragi-cli/tests/fixtures/standard-evidence-float-eq-negative.ssrg");
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(source)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[SES-T0201]"), "{stderr}");
    assert!(
        stderr.contains("Float has no Eq instance; compare with `ieeeEq`"),
        "{stderr}"
    );
    assert!(!stderr.contains("runtime defect"), "{stderr}");
}

#[test]
fn diagnoses_intentionally_unavailable_float_hash_evidence() {
    let source = repository_root()
        .join("crates/seseragi-cli/tests/fixtures/standard-evidence-float-hash-negative.ssrg");
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(source)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error[SES-T0201]"), "{stderr}");
    assert!(
        stderr.contains("no Hash instance matches the inferred call arguments"),
        "{stderr}"
    );
    assert!(!stderr.contains("runtime defect"), "{stderr}");
}

#[test]
fn runs_effect_stream_simultaneous_failure() {
    let package = LockedProject::copy(
        &repository_root()
            .join("examples/spec/fixtures/projects/effect-stream-simultaneous-failure"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_the_small_response_http_client_surface_from_seseragi_source() {
    let listener = TcpListener::bind(("127.0.0.1", 41287)).unwrap();
    let server = std::thread::spawn(move || {
        let (mut connection, _) = listener.accept().unwrap();
        connection
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut request = Vec::new();
        let mut buffer = [0_u8; 1024];
        loop {
            let count = connection.read(&mut buffer).unwrap();
            if count == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..count]);
            let Some(head_end) = request.windows(4).position(|part| part == b"\r\n\r\n") else {
                continue;
            };
            let head = String::from_utf8_lossy(&request[..head_end + 4]);
            let content_length = head
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .and_then(|value| value.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            if request.len() >= head_end + 4 + content_length {
                break;
            }
        }
        let request = String::from_utf8_lossy(&request);
        assert!(
            request.starts_with("POST /upload HTTP/1.1\r\n"),
            "{request}"
        );
        assert!(
            request
                .to_ascii_lowercase()
                .contains("x-seseragi: small-response\r\n"),
            "{request}"
        );
        assert!(request.ends_with("seseragi"), "{request}");
        connection
            .write_all(
                b"HTTP/1.1 201 Created\r\nContent-Type: text/plain\r\nContent-Length: 5\r\nConnection: close\r\n\r\nready",
            )
            .unwrap();
    });

    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/provider-http-client-e2e"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    server.join().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_a_real_bun_http_provider_from_seseragi_source() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/provider-http-server-e2e"),
    );
    let source = std::fs::read_to_string(package.join("src/main.ssrg")).unwrap();
    assert!(!source.contains("runtime-bun"));
    assert!(!source.contains("seseragi/runtime-bun#http-server"));
    run_http_server_fixture(
        &package,
        b"{\"name\":\"Mio\"}",
        "201",
        "{\"id\":42,\"name\":\"Mio\"}",
    );
    run_http_server_fixture(&package, b"not json", "400", "invalid json");
    run_http_server_fixture(&package, &[0xff], "400", "invalid utf-8");
}

#[test]
fn runs_websocket_client_and_server_from_seseragi_source() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/provider-websocket-e2e"),
    );
    let source = std::fs::read_to_string(package.join("src/main.ssrg")).unwrap();
    assert!(!source.contains("runtime-bun"));
    assert!(!source.contains("Bun.serve"));

    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_sse_server_and_client_from_seseragi_source() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/sse-server-client-e2e"),
    );
    let source = std::fs::read_to_string(package.join("src/main.ssrg")).unwrap();
    assert!(!source.contains("runtime-bun"));
    assert!(!source.contains("EventSource"));

    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

fn run_http_server_fixture(
    package: &Path,
    body: &[u8],
    expected_status: &str,
    expected_body: &str,
) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(package)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let connection = (0..2400).find_map(|_| match TcpStream::connect(("127.0.0.1", 41286)) {
        Ok(stream) => Some(stream),
        Err(_) => {
            std::thread::sleep(Duration::from_millis(25));
            None
        }
    });
    let Some(mut connection) = connection else {
        let _ = child.kill();
        let output = child.wait_with_output().unwrap();
        panic!(
            "Seseragi HTTP provider did not start\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    };
    let mut request = format!(
        "POST /users?source=e2e HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    request.extend_from_slice(body);
    connection.write_all(&request).unwrap();
    let mut response = String::new();
    connection.read_to_string(&mut response).unwrap();
    assert!(
        response.starts_with(&format!("HTTP/1.1 {expected_status}")),
        "{response}"
    );
    if expected_status == "201" {
        assert!(
            response
                .to_ascii_lowercase()
                .contains("content-type: application/json; charset=utf-8"),
            "{response}"
        );
        assert!(
            response
                .to_ascii_lowercase()
                .contains("x-seseragi-method: post"),
            "{response}"
        );
    }
    assert!(response.contains(expected_body), "{response}");

    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_only_entry_reachable_modules_in_a_local_project() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/entry-rooted-runtime"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_foreign_typescript_project_fixtures() {
    for fixture in [
        "foreign-failure-phases",
        "foreign-pure-load",
        "foreign-task-load",
        "foreign-task-single-flight",
    ] {
        let package = LockedProject::copy(
            &repository_root()
                .join("examples/spec/fixtures/projects")
                .join(fixture),
        );
        let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(&package)
            .output()
            .unwrap();

        assert_eq!(
            output.status.code(),
            Some(0),
            "{fixture}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap(),
            "{fixture}"
        );
        assert_eq!(String::from_utf8_lossy(&output.stderr), "", "{fixture}");
    }
}

#[test]
fn runs_source_map_rejection_as_a_typed_foreign_failure() {
    let fixture = repository_root().join("examples/spec/fixtures/projects/source-map-rejection");
    let package = LockedProject::copy(&fixture);
    let expectation: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(fixture.join("project.expect.json")).unwrap())
            .unwrap();
    let arguments = expectation["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|argument| argument.as_str().unwrap())
        .collect::<Vec<_>>();
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .args(arguments)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        std::fs::read_to_string(package.join("expected.stderr")).unwrap()
    );
}

#[test]
fn renders_runtime_defects_as_json_without_changing_the_exit_class() {
    let package = LockedProject::copy(
        &repository_root().join("crates/seseragi-cli/tests/fixtures/runtime-defect-project"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .args(["--diagnostic-format", "json"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(70));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    let diagnostic: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(diagnostic["schema"], 1);
    assert_eq!(diagnostic["kind"], "Defect");
    assert_eq!(diagnostic["phase"], serde_json::Value::Null);
    assert!(diagnostic["message"]
        .as_str()
        .unwrap()
        .contains("foreign pure binding explode threw"));
    assert!(diagnostic["groups"].is_array());
}

#[test]
fn invocation_target_overrides_the_manifest_without_rewriting_it() {
    let package = LockedProject::copy(
        &repository_root().join("crates/seseragi-cli/tests/fixtures/run-option-project"),
    );
    let manifest_before = fs::read(package.join("seseragi.toml")).unwrap();
    let unsupported = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();
    assert_eq!(unsupported.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&unsupported.stderr)
        .contains("run does not support the `web` target"));

    let overridden = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(["run", "--target", "process"])
        .arg(&package)
        .output()
        .unwrap();
    assert_eq!(
        overridden.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&overridden.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&overridden.stdout),
        "process override\n"
    );
    assert_eq!(
        fs::read(package.join("seseragi.toml")).unwrap(),
        manifest_before
    );
}

#[test]
fn single_file_and_package_compile_diagnostics_share_the_json_envelope() {
    let fixture = repository_root()
        .join("crates/seseragi-cli/tests/fixtures/typeclass-signal-monad-negative.ssrg");
    let single = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&fixture)
        .args(["--diagnostic-format", "json"])
        .output()
        .unwrap();

    let package = LockedProject::copy(
        &repository_root().join("crates/seseragi-cli/tests/fixtures/compile-diagnostic-project"),
    );
    let project = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .args(["--target", "process", "--diagnostic-format", "json"])
        .output()
        .unwrap();

    for output in [single, project] {
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(String::from_utf8_lossy(&output.stdout), "");
        let envelope: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(envelope["schema"], 1);
        assert_eq!(envelope["toolVersion"], env!("CARGO_PKG_VERSION"));
        assert_eq!(envelope["languageVersion"], "0.1.0");
        assert_eq!(
            envelope["unicodeVersion"],
            seseragi_release::UNICODE_VERSION
        );
        let diagnostics = envelope["diagnostics"].as_array().unwrap();
        assert!(!diagnostics.is_empty());
        assert!(diagnostics
            .iter()
            .any(|document| document["diagnostics"]["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|diagnostic| diagnostic["code"] == "SES-T0201")));
    }
}

#[test]
fn rejects_invalid_run_options_before_execution_and_documents_the_contract() {
    let source = repository_root()
        .join("examples/spec/artifacts/schema-1/rock-paper-scissors-cli/main.ssrg");
    for arguments in [
        vec!["--diagnostic-format", "human"],
        vec!["--target", "browser"],
        vec!["--random-seed", "not-an-integer"],
        vec!["--signal-mode", "forward", "--shutdown-grace-ms", "1"],
        vec!["--target", "process", "--target", "process"],
        vec!["--unknown"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(&source)
            .args(arguments)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(String::from_utf8_lossy(&output.stdout), "");
        assert!(String::from_utf8_lossy(&output.stderr).starts_with("seseragi: "));
    }

    let help = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(["run", "--help"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&help.stdout);
    for expected in [
        "--target process|native",
        "--diagnostic-format text|json",
        "--signal-mode cancel|forward",
        "--shutdown-grace-ms ms",
        "--hash-seed entropy|int",
        "--random-seed entropy|int",
    ] {
        assert!(stdout.contains(expected), "missing {expected:?} in help");
    }
}

#[test]
fn runs_logical_conditions_with_branch_values_and_short_circuiting() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/logical-short-circuit"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_canonical_reduce_with_curried_lambdas() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/prelude-reduce-lambda"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        std::fs::read_to_string(project_stdout::expected_file(&package)).unwrap()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_the_postgres_package_and_preserves_driver_failure_as_typed() {
    let package = repository_root().join("examples/spec/fixtures/projects/postgres-application");
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(package)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("DriverFailure DriverError"), "{stderr}");
    assert!(stderr.contains("operation: query"), "{stderr}");
    assert!(stderr.contains("code: ECONNREFUSED"), "{stderr}");
    assert!(!stderr.contains("runtime defect"), "{stderr}");
    assert!(!stderr.contains("runtime-postgres#pg"), "{stderr}");
}

#[test]
fn runs_the_sqlite_package_with_commit_rollback_and_cleanup() {
    let package = repository_root().join("examples/spec/fixtures/projects/sqlite-application");
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(package)
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn reports_compiler_diagnostics_with_source_ranges() {
    let program = repository_root()
        .join("examples/spec/artifacts/semantic-diagnostics-schema-1/unknown-pure-name/main.ssrg");
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&program)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(&format!("{}:1:", program.display())));
    assert!(stderr.contains("error[SES-N0001]: Name could not be resolved"));
    assert!(stderr.contains("pub fn useMissing value: Int -> Int = missing"));
    assert!(stderr.contains("= help:"));
    assert!(!stderr.contains("name.unresolved"));
}

#[test]
fn formats_a_file_and_supports_check_mode() {
    assert_file_formatting(
        "pub fn identity value: Int -> Int =   \r\n      value   \r\n",
        "pub fn identity value: Int -> Int = value\n",
    );
}

#[test]
fn formats_dogfood_indentation_and_converges() {
    assert_file_formatting(
        include_str!("../../seseragi-formatter/tests/fixtures/dogfood-indentation.input.ssrg"),
        include_str!("../../seseragi-formatter/tests/fixtures/dogfood-indentation.expected.ssrg"),
    );
}

#[test]
fn formats_inline_trait_and_instance_without_joining_declarations() {
    assert_file_formatting(
        include_str!("../../seseragi-formatter/tests/fixtures/inline-trait-instance.input.ssrg"),
        include_str!("../../seseragi-formatter/tests/fixtures/inline-trait-instance.expected.ssrg"),
    );
}

#[test]
fn formats_match_regression_fixtures_and_converges() {
    for (input, expected) in [
        (
            include_str!(
                "../../seseragi-formatter/tests/fixtures/nested-match-arm-boundaries.input.ssrg"
            ),
            include_str!(
                "../../seseragi-formatter/tests/fixtures/nested-match-arm-boundaries.expected.ssrg"
            ),
        ),
        (
            include_str!(
                "../../seseragi-formatter/tests/fixtures/record-field-inline-match.input.ssrg"
            ),
            include_str!(
                "../../seseragi-formatter/tests/fixtures/record-field-inline-match.expected.ssrg"
            ),
        ),
    ] {
        assert_file_formatting(input, expected);
    }
}

fn assert_file_formatting(source: &str, expected: &str) {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let sequence = NEXT_FORMAT_DIRECTORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "seseragi-format-{}-{timestamp}-{sequence}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let source_path = directory.join("main.ssrg");
    std::fs::write(&source_path, source).unwrap();

    let before = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(["format", "--check"])
        .arg(&source_path)
        .output()
        .unwrap();
    assert_eq!(before.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&before.stderr).contains("not canonically formatted"));

    let formatted = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("format")
        .arg(&source_path)
        .output()
        .unwrap();
    assert_eq!(formatted.status.code(), Some(0));
    assert_eq!(std::fs::read_to_string(&source_path).unwrap(), expected);

    let after = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(["format", "--check"])
        .arg(&source_path)
        .output()
        .unwrap();
    assert_eq!(after.status.code(), Some(0));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn phase_one_goal_program_passes_format_check() {
    let program = repository_root()
        .join("examples/spec/artifacts/schema-1/rock-paper-scissors-cli/main.ssrg");
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(["format", "--check"])
        .arg(program)
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

#[test]
fn runs_char_literal() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/char-literal"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

#[test]
fn runs_char_literal_lesson_02() {
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(repository_root().join("examples/spec/lessons/02-values-and-functions.ssrg"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "answer: 42, initial: 瀬, million: 1000000\n"
    );
}

#[test]
fn runs_maybe_fallback() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/maybe-fallback"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

#[test]
fn runs_list_cons() {
    let package =
        LockedProject::copy(&repository_root().join("examples/spec/fixtures/projects/list-cons"));
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

#[test]
fn runs_local_effect_fn() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/local-effect-fn"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

#[test]
fn runs_local_rec() {
    let package =
        LockedProject::copy(&repository_root().join("examples/spec/fixtures/projects/local-rec"));
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

#[test]
fn runs_opaque_struct() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/opaque-struct"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

#[test]
fn runs_combined_named_namespace_and_aliased_re_exports() {
    let package = LockedProject::copy(
        &repository_root().join("examples/spec/fixtures/projects/combined-re-exports"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&package)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        fs::read_to_string(package.join("expected.stdout")).unwrap()
    );
}

#[test]
fn passes_everything_after_the_separator_to_the_program_on_both_targets() {
    let directory = tempfile::tempdir().unwrap();
    let program = directory.path().join("arguments.ssrg");
    fs::write(
        &program,
        "import * as effects from \"std/effect\"\nimport * as process from \"std/process\"\n\npub effect fn main -> Unit with process: process.Process, Console fails String = do {\n  args <- process.arguments () |> effects.mapError show\n  println (show args) |> effects.mapError show\n}\n",
    )
    .unwrap();
    for target in ["process", "native"] {
        let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(&program)
            .args([
                "--target",
                target,
                "--show-internals",
                "--",
                "--show-internals",
                "Alice",
                "--help",
                "two words",
                "--target",
            ])
            .output()
            .unwrap();
        // The first native run on a machine announces the Rust toolchain it
        // downloads; that note is not program output.
        let stderr = String::from_utf8_lossy(&output.stderr)
            .lines()
            .filter(|line| !line.starts_with("Preparing Rust "))
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(stderr, "", "{target} stderr");
        assert_eq!(output.status.code(), Some(0), "{target}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "[--show-internals, Alice, --help, two words, --target]\n",
            "{target}"
        );
    }
}

#[test]
fn text_failures_show_their_places_and_internals_add_boundaries() {
    let run = |package: &LockedProject, code: i32, args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(package)
            .args(args)
            .output()
            .unwrap();
        let text = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(code), "{text}");
        assert!(output.stdout.is_empty());
        assert!(
            !text.contains("file:") && !text.contains(&package.display().to_string()),
            "{text}"
        );
        text
    };
    let root = repository_root();
    let task =
        LockedProject::copy(&root.join("examples/spec/fixtures/projects/source-map-rejection"));
    let pure = LockedProject::copy(
        &root.join("crates/seseragi-cli/tests/fixtures/runtime-defect-project"),
    );
    for (package, code) in [(&task, 1), (&pure, 70)] {
        assert_eq!(
            run(package, code, &["--diagnostic-format", "json"]),
            run(
                package,
                code,
                &["--show-internals", "--diagnostic-format", "json"]
            )
        );
    }

    assert_eq!(
        run(&task, 1, &[]),
        "Js.Error(PromiseRejection): boom\n\
         Thrown\n  [typescript] failNow package://fixture/source-map-rejection/host/failure.mjs:36-59\n\
         Observed\n  [seseragi] main seseragi://fixture/source-map-rejection/main:134-144\n  \
         [interop] failNow - generated\n"
    );

    let text = run(&pure, 70, &[]);
    let (message, frames) = text.split_once('\n').unwrap();
    assert!(message.contains("Seseragi Defect: foreign pure binding explode threw"));
    assert!(
        frames.starts_with(
            "Thrown\n  [seseragi] main seseragi://fixture/runtime-defect-project/main:"
        ) && frames.contains("\n  [typescript] explode package://fixture/runtime-defect-project/"),
        "{text}"
    );

    // The host has no such export, so the boundary is both where the call
    // fails and what the `do` receives it from.
    let source = pure.join("src/main.ssrg");
    fs::write(
        &source,
        "foreign \"typescript\" from \"../host/defect.mjs\" {\n  task fn missing -> Unit\n}\n\
         pub effect fn main -> Unit\nfails Js.Error = do {\n  _ <- missing ()\n  succeed ()\n}\n",
    )
    .unwrap();
    let updated = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(["lock", "update"])
        .arg(&*pure)
        .status()
        .unwrap();
    assert!(updated.success());
    let boundaries = |args: &[&str]| run(&pure, 1, args).matches("  [interop] ").count();
    assert_eq!(boundaries(&[]), 1);
    assert_eq!(boundaries(&["--show-internals"]), 2);

    // The message of a defect inside Seseragi already names its position.
    fs::write(
        &source,
        "fn half n: Int -> Int = 10 / n\n\
         pub effect fn main -> Unit = do {\n  let _ = half 0\n  succeed ()\n}\n",
    )
    .unwrap();
    let updated = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(["lock", "update"])
        .arg(&*pure)
        .status()
        .unwrap();
    assert!(updated.success());
    assert_eq!(run(&pure, 70, &[]).lines().count(), 1);
    assert!(run(&pure, 70, &["--show-internals"]).contains("\nThrown\n  [seseragi] half "));
}

#[test]
fn a_foreign_failure_names_the_call_the_host_and_the_receiver() {
    let package = LockedProject::copy(
        &repository_root().join("crates/seseragi-cli/tests/fixtures/foreign-failure-frames"),
    );
    let frames = |package: &LockedProject| {
        let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(package)
            .args(["--diagnostic-format", "json"])
            .output()
            .unwrap();
        let text = String::from_utf8(output.stderr).unwrap();
        let diagnostic: serde_json::Value = serde_json::from_str(&text).expect(&text);
        diagnostic["groups"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|group| {
                group["frames"].as_array().unwrap().iter().map(|frame| {
                    format!(
                        "{} {} {}",
                        group["role"].as_str().unwrap(),
                        frame["language"].as_str().unwrap(),
                        frame["function"].as_str().unwrap_or("-")
                    )
                })
            })
            .collect::<Vec<_>>()
    };
    let source = package.join("src/main.ssrg");
    let rewrite = |text: String| {
        fs::write(&source, text).unwrap();
        let updated = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["lock", "update"])
            .arg(&*package)
            .status()
            .unwrap();
        assert!(updated.success());
    };
    assert_eq!(
        frames(&package),
        [
            "Initiated seseragi make",
            "Thrown typescript named",
            "Thrown typescript inner",
            "Observed seseragi main",
            "Observed interop named",
        ]
    );

    // A call that a `do` receives where it is written is one place.
    let text = fs::read_to_string(&source).unwrap();
    rewrite(text.replace("_ <- job", "_ <- named \"direct\""));
    assert_eq!(
        frames(&package),
        [
            "Thrown typescript named",
            "Thrown typescript inner",
            "Observed seseragi main",
            "Observed interop named",
        ]
    );

    let text = text
        .replace("  task fn named", "  pure fn named")
        .replace("Effect<{}, Js.Error, String>", "String")
        .replace("_ <- job", "let _ = job");
    rewrite(text);
    assert_eq!(
        frames(&package),
        [
            "Thrown seseragi make",
            "Thrown typescript named",
            "Thrown typescript inner",
        ]
    );
}

#[test]
fn a_host_source_map_moves_the_failure_to_the_original_source() {
    let package = LockedProject::copy(
        &repository_root().join("crates/seseragi-cli/tests/fixtures/foreign-failure-frames"),
    );
    let host = package.join("host/failure.mjs");
    let code = fs::read_to_string(&host).unwrap();
    // Every line of the original is one line further down.
    let map = serde_json::json!({
        "version": 3,
        "sources": ["failure.ts"],
        "sourcesContent": [format!("// typed\n{code}")],
        "names": [],
        "mappings": vec!["AACA"; code.lines().count()].join(";"),
    });
    fs::write(
        &host,
        format!("{code}//# sourceMappingURL=failure.mjs.map\n"),
    )
    .unwrap();
    let run = |map: &str, args: &[&str]| {
        fs::write(package.join("host/failure.mjs.map"), map).unwrap();
        let updated = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["lock", "update"])
            .arg(&*package)
            .status()
            .unwrap();
        assert!(updated.success());
        let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(&package)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        String::from_utf8(output.stderr).unwrap()
    };
    let throw = "throw new Error(`inner ${label}`)";
    let start = code.find(throw).unwrap();
    let frame = |file: &str, start: usize| {
        format!(
            "inner package://fixture/foreign-failure-frames/host/{file}:{start}-{}",
            start + throw.len()
        )
    };
    let warning = "warning: cannot read the source map of \
                   package://fixture/foreign-failure-frames/host/failure.mjs\n";

    let text = run(&map.to_string(), &[]);
    assert!(
        text.contains(&frame("failure.ts", start + "// typed\n".len())),
        "{text}"
    );
    assert!(!text.contains("warning"), "{text}");

    let text = run("{", &[]);
    assert!(
        text.starts_with("Js.Error(SynchronousThrow): inner task\n"),
        "{text}"
    );
    assert!(text.contains(&frame("failure.mjs", start)), "{text}");
    assert!(text.ends_with(warning), "{text}");

    let text = run("{", &["--diagnostic-format", "json"]);
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(text.contains("host/failure.mjs") && !text.contains("warning"));
}
