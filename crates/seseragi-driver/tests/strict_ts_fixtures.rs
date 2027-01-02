//! Sweeps standalone `examples/spec/fixtures/rust-backend` fixtures through a
//! single strict `tsc --noEmit` invocation to catch emitted TypeScript holes
//! such as missing recursive return annotations or mismatched generic arguments.

use serde_json::json;
use seseragi_driver::{compile_module, BuildProfile, CompileInput};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Known strict-`tsc` failures tracked by #2835, keyed by fixture stem and
/// exact `(TS error code, count)` pairs. Any new error, count change, or newly
/// passing fixture fails the test so this list can only shrink intentionally.
const KNOWN_FAILURES: &[(&str, &[(&str, usize)])] = &[
    (
        "local-recursion",
        &[("TS7022", 1), ("TS7023", 4), ("TS7024", 11)],
    ),
    ("local-tail-recursion", &[("TS2322", 2)]),
    ("record-spread", &[("TS2783", 1)]),
    ("tail-evidence", &[("TS2322", 2)]),
];

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root")
}

fn node_modules_root(root: &Path) -> PathBuf {
    let direct = root.join("node_modules/typescript/bin/tsc");
    if direct.is_file() {
        return root.to_path_buf();
    }
    if let Ok(output) = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
    {
        if output.status.success() {
            let common = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if let Some(parent) = Path::new(&common).parent() {
                if parent.join("node_modules/typescript/bin/tsc").is_file() {
                    return parent.to_path_buf();
                }
            }
        }
    }
    root.to_path_buf()
}

fn find_tsc(root: &Path) -> PathBuf {
    node_modules_root(root).join("node_modules/typescript/bin/tsc")
}

fn find_js_runtime() -> &'static str {
    for candidate in ["node", "bun"] {
        if Command::new(candidate)
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
        {
            return candidate;
        }
    }
    panic!("strict_ts_fixtures requires node or bun to run tsc");
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!("{prefix}{}-{nanos}", std::process::id()));
        fs::create_dir(&path).expect("create temporary directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Parses `tsc` diagnostic lines into `fixture_stem -> (error_code -> count)`.
/// Returns an error if any `error TS...` line does not match a compiled fixture.
fn parse_tsc_errors(
    stdout: &str,
    prefix: &str,
) -> Result<BTreeMap<String, BTreeMap<String, usize>>, Vec<String>> {
    let mut actual: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut unrecognized = Vec::new();
    for line in stdout.lines() {
        let Some((_, after_error)) = line.split_once(": error ") else {
            continue;
        };
        let Some((code, _)) = after_error.split_once(':') else {
            unrecognized.push(line.to_owned());
            continue;
        };
        let path_part = line.split_once('(').map(|(path, _)| path).unwrap_or("");
        let stripped = path_part.strip_prefix(prefix).unwrap_or(path_part);
        let file = stripped
            .rsplit_once("..")
            .map(|(_, rest)| rest.trim_start_matches(['.', '/']))
            .unwrap_or(stripped)
            .rsplit('/')
            .next()
            .unwrap_or("");
        let Some(stem) = file.strip_suffix(".ts") else {
            unrecognized.push(line.to_owned());
            continue;
        };
        *actual
            .entry(stem.to_owned())
            .or_default()
            .entry(code.trim().to_owned())
            .or_insert(0) += 1;
    }
    if unrecognized.is_empty() {
        Ok(actual)
    } else {
        Err(unrecognized)
    }
}

fn check_against_known_failures(actual: &BTreeMap<String, BTreeMap<String, usize>>) -> Vec<String> {
    let mut expected = BTreeMap::new();
    for (stem, codes) in KNOWN_FAILURES {
        let map = codes
            .iter()
            .map(|(code, count)| ((*code).to_owned(), *count))
            .collect::<BTreeMap<_, _>>();
        expected.insert((*stem).to_owned(), map);
    }

    let mut problems = Vec::new();
    for (stem, codes) in actual {
        match expected.get(stem) {
            None => {
                problems.push(format!(
                    "unexpected strict tsc failure in `{stem}`: {codes:?}"
                ));
            }
            Some(expected_codes) if expected_codes != codes => {
                problems.push(format!(
                    "strict tsc errors changed for known fixture `{stem}`: expected {expected_codes:?}, actual {codes:?}; update KNOWN_FAILURES in strict_ts_fixtures.rs"
                ));
            }
            Some(_) => {}
        }
    }
    for stem in expected.keys() {
        if !actual.contains_key(stem) {
            problems.push(format!(
                "known failing fixture `{stem}` now passes strict tsc; remove it from KNOWN_FAILURES in strict_ts_fixtures.rs"
            ));
        }
    }
    problems
}

#[test]
#[ignore = "runs in the dedicated strict-ts-fixtures CI job to avoid duplicating the tsc sweep in native"]
fn standalone_rust_backend_fixtures_pass_strict_typescript() {
    let root = repository_root();
    let tsc = find_tsc(&root);
    assert!(
        tsc.is_file(),
        "TypeScript compiler not found at {}; install workspace dependencies first",
        tsc.display()
    );
    let fixtures_dir = root.join("examples/spec/fixtures/rust-backend");
    let mut entries = fs::read_dir(&fixtures_dir)
        .expect("read rust-backend fixtures directory")
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| {
            path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("ssrg")
        })
        .collect::<Vec<_>>();
    entries.sort();

    let scratch = TempDir::new("seseragi-strict-ts-fixtures-");
    let mut files = Vec::new();
    let mut failed_to_compile = Vec::new();

    for path in entries {
        let stem = path
            .file_stem()
            .and_then(|name| name.to_str())
            .expect("UTF-8 fixture name");
        let source = fs::read_to_string(&path).expect("read fixture source");
        let source_name = format!("examples/spec/fixtures/rust-backend/{stem}.ssrg");
        let module_id = format!("fixture/rust-backend/{stem}");
        let compiled = match compile_module(
            CompileInput::new(&source_name, &module_id, &source)
                .with_profile(BuildProfile::Development),
        ) {
            Ok(compiled) => compiled,
            Err(_) => {
                failed_to_compile.push(stem.to_owned());
                continue;
            }
        };
        let output_path = scratch.path().join(format!("{stem}.ts"));
        fs::write(&output_path, &compiled.generated.typescript).expect("write generated ts");
        files.push(output_path);
    }

    assert!(
        failed_to_compile.is_empty(),
        "rust-backend fixtures failed to compile standalone: {}",
        failed_to_compile.join(", ")
    );
    assert!(
        files.len() >= 400,
        "expected at least 400 standalone rust-backend fixtures, compiled {}",
        files.len()
    );

    let modules_root = node_modules_root(&root);
    let config = json!({
        "compilerOptions": {
            "strict": true,
            "noEmit": true,
            "skipLibCheck": true,
            "target": "ES2022",
            "module": "ESNext",
            "moduleResolution": "Bundler",
            "types": ["bun", "node"],
            "typeRoots": [modules_root.join("node_modules/@types")],
            "baseUrl": root,
            "paths": {
                "@seseragi/runtime/*": ["runtime/ts/src/*"]
            },
            "lib": ["ES2023", "DOM", "DOM.Iterable"],
            "allowImportingTsExtensions": true
        },
        "files": files
    });
    let config_path = scratch.path().join("tsconfig.json");
    fs::write(
        &config_path,
        serde_json::to_vec(&config).expect("encode tsconfig"),
    )
    .expect("write tsconfig");

    let output = Command::new(find_js_runtime())
        .arg(&tsc)
        .arg("--project")
        .arg(&config_path)
        .output()
        .expect("run tsc");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let prefix = format!("{}/", scratch.path().display());
    if !stderr.trim().is_empty() {
        panic!("strict tsc wrote to stderr:\n{stderr}");
    }
    let actual = parse_tsc_errors(&stdout, &prefix).unwrap_or_else(|unrecognized| {
        panic!(
            "unrecognized strict tsc error lines across {} compiled fixtures:\n{}",
            files.len(),
            unrecognized.join("\n")
        )
    });
    let problems = check_against_known_failures(&actual);
    if !problems.is_empty() {
        panic!(
            "strict tsc mismatch across {} compiled fixtures:\n{}\n\nraw tsc output:\n{stdout}",
            files.len(),
            problems.join("\n")
        );
    }
}
