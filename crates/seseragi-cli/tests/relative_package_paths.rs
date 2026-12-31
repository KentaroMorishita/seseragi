//! A relative path to a file or directory inside a package selects that
//! package, whichever directory the command starts in (#1778).

#[allow(dead_code)]
#[path = "support/generic_impl_process.rs"]
mod process;

use process::{bounded, successful};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Fixture {
    _scratch: tempfile::TempDir,
    /// Captured output goes here, so it stays outside the package.
    output: PathBuf,
    package: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let output = scratch.path().join("output");
        let package = scratch.path().join("package");
        for directory in [
            &output,
            &package.join("src"),
            &package.join("tests"),
            &package.join("benchmarks"),
        ] {
            fs::create_dir_all(directory).unwrap();
        }
        for (path, source) in [
            (
                "seseragi.toml",
                "[package]\nname = \"fixture/probe\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n[run]\nentry = \"main\"\ntarget = \"process\"\n[benchmark]\ntarget = \"node\"\nwarmup = 0\nsamples = 3\nminimum_sample_ms = 1\n",
            ),
            (
                "src/domain.ssrg",
                "pub fn twice x: Int -> Int = x * 2\n",
            ),
            (
                "src/main.ssrg",
                "import { twice } from \"./domain\"\npub effect fn main = println (show (twice 21))\n",
            ),
            (
                "tests/main.ssrg",
                "import * as t from \"std/test\"\npub let tests: t.Test = t.test \"relative path\" (t.equal 42 42)\n",
            ),
            (
                "benchmarks/basic.ssrg",
                "import * as benchmark from \"std/benchmark\"\nimport * as effects from \"std/effect\"\npub let benchmarks: benchmark.Benchmark = benchmark.benchmark \"relative path\" (effects.succeed ())\n",
            ),
        ] {
            fs::write(package.join(path), source).unwrap();
        }
        let fixture = Self {
            _scratch: scratch,
            output,
            package,
        };
        fixture.succeeds(".", &["lock", "update", "."]);
        fixture
    }

    fn succeeds(&self, directory: &str, arguments: &[&str]) -> String {
        succeeds_in(&self.package.join(directory), &self.output, arguments)
    }
}

fn succeeds_in(directory: &Path, output: &Path, arguments: &[&str]) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_seseragi"));
    command.args(arguments).current_dir(directory);
    String::from_utf8(successful(bounded(&mut command, output)).stdout).unwrap()
}

/// The current directory, relative to the package, and a path given there.
const SPELLINGS: [(&str, &str); 9] = [
    (".", "./src/main.ssrg"),
    (".", "src/main.ssrg"),
    (".", "src"),
    (".", "src/../src/main.ssrg"),
    ("src", "main.ssrg"),
    ("src", "./main.ssrg"),
    ("src", "."),
    ("src", "../src/main.ssrg"),
    ("tests", "../src/main.ssrg"),
];

#[test]
fn run_selects_the_package_on_ts_and_native() {
    let fixture = Fixture::new();
    for (directory, path) in SPELLINGS {
        assert_eq!(
            fixture.succeeds(directory, &["run", path]),
            "42\n",
            "run {path} in {directory}"
        );
        assert_eq!(
            fixture.succeeds(directory, &["run", "--target", "native", path]),
            "42\n",
            "run --target native {path} in {directory}"
        );
    }
}

#[test]
fn other_commands_select_the_package() {
    let fixture = Fixture::new();
    let dist = fixture.output.join("dist");
    let dist = dist.to_str().unwrap();
    for (directory, path) in SPELLINGS {
        let context = format!("{path} in {directory}");
        fixture.succeeds(directory, &["lint", path]);
        fixture.succeeds(directory, &["build", path, "--out-dir", dist]);
        fixture.succeeds(directory, &["doc", path]);
        let tests = fixture.succeeds(directory, &["test", path]);
        assert!(tests.contains("relative path"), "test {context}: {tests}");
        let benchmarks = fixture.succeeds(directory, &["benchmark", path]);
        assert!(
            benchmarks.contains("relative path"),
            "benchmark {context}: {benchmarks}"
        );
    }
}

#[test]
fn a_file_outside_every_package_runs_by_itself() {
    let fixture = Fixture::new();
    let loose = fixture.package.parent().unwrap().join("loose");
    fs::create_dir(&loose).unwrap();
    fs::write(
        loose.join("single.ssrg"),
        "pub effect fn main = println \"single\"\n",
    )
    .unwrap();
    for path in ["single.ssrg", "./single.ssrg"] {
        assert_eq!(
            succeeds_in(&loose, &fixture.output, &["run", path]),
            "single\n"
        );
    }
    // The package in the current directory does not contain the file.
    assert_eq!(
        fixture.succeeds(".", &["run", "../loose/single.ssrg"]),
        "single\n"
    );
}

#[test]
fn a_missing_file_is_an_error_inside_a_package() {
    let fixture = Fixture::new();
    for (directory, path) in [
        (".", "src/missing.ssrg"),
        (".", "./src/missing.ssrg"),
        ("src", "missing.ssrg"),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_seseragi"));
        command
            .args(["run", path])
            .current_dir(fixture.package.join(directory));
        let output = bounded(&mut command, &fixture.output);
        assert!(!output.status.success(), "run {path} in {directory}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.contains(&format!("failed to read {path}")),
            "run {path} in {directory}: {stderr}"
        );
    }
}

#[test]
fn a_file_that_the_package_does_not_start_from_is_an_error() {
    let fixture = Fixture::new();
    let output = fixture.output.join("dist");
    let output = output.to_str().unwrap();
    fs::create_dir_all(fixture.package.join("scripts")).unwrap();
    for file in ["src/other.ssrg", "scripts/tool.ssrg"] {
        // Its own error would have been left out as well.
        fs::write(
            fixture.package.join(file),
            "pub effect fn main = println missing\n",
        )
        .unwrap();
    }
    fixture.succeeds(".", &["lock", "update", "."]);
    for (directory, path) in [
        (".", "src/other.ssrg"),
        (".", "scripts/tool.ssrg"),
        ("scripts", "tool.ssrg"),
    ] {
        for arguments in [
            &["run", path][..],
            &["run", "--target", "native", path],
            &["build", path, "--out-dir", output],
            &["build", path, "--target", "native", "--out-dir", output],
            &["build", path, "--emit", "none"],
            &["dev", path, "--target", "native"],
        ] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_seseragi"));
            command
                .args(arguments)
                .current_dir(fixture.package.join(directory));
            let result = bounded(&mut command, &fixture.output);
            // The error shows paths with the separator of the host.
            let stderr = String::from_utf8(result.stderr).unwrap().replace('\\', "/");
            assert_eq!(result.status.code(), Some(2), "{arguments:?}: {stderr}");
            assert!(result.stdout.is_empty(), "{arguments:?}");
            assert!(
                stderr.contains(&format!("{path} is not where the package starts"))
                    && stderr.contains("src/main.ssrg"),
                "{arguments:?}: {stderr}"
            );
            assert!(!Path::new(output).exists(), "{arguments:?}");
        }
    }
}

#[test]
fn build_takes_an_exported_file_and_run_does_not() {
    let fixture = Fixture::new();
    let manifest = fixture.package.join("seseragi.toml");
    let source = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, format!("{source}\n[exports]\n\".\" = \"api\"\n")).unwrap();
    fs::write(
        fixture.package.join("src/api.ssrg"),
        "pub let answer: Int = 42\n",
    )
    .unwrap();
    fixture.succeeds(".", &["lock", "update", "."]);
    fixture.succeeds(".", &["build", "src/api.ssrg", "--emit", "none"]);
    let mut command = Command::new(env!("CARGO_BIN_EXE_seseragi"));
    command
        .args(["run", "src/api.ssrg"])
        .current_dir(&fixture.package);
    let result = bounded(&mut command, &fixture.output);
    assert_eq!(result.status.code(), Some(2));
}
