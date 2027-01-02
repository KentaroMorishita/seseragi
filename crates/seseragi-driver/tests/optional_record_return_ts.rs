//! Regression tests for #2885 and #2891: functions, block-local functions,
//! and impl operators returning a record with optional fields must emit a
//! return type annotation so reading an omitted field directly from the call
//! result passes `tsc --strict --noEmit`.

use serde_json::json;
use seseragi_driver::{compile_module, BuildProfile, CompileInput};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root")
}

fn node_modules_root(root: &Path) -> PathBuf {
    if root.join("node_modules/typescript/bin/tsc").is_file() {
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

#[test]
fn reading_omitted_optional_field_from_function_result_passes_strict_tsc() {
    let source = r#"
alias O = { f?: Int, y: Int }

fn omitted b: Bool -> O = { y: 1 }

fn generic<A> b: Bool -> { f?: A, y: Int } = { y: 1 }

fn block_local n: Int -> Maybe<Int> = {
  fn g b: Int -> O = { y: b }
  (g n).f
}

struct P { n: Int }

impl P {
  operator + self -> other: P -> O = { y: 10 }
}

let p = P { n: 1 }

pub effect fn main = do {
  println (show (omitted True).f)
  println (show (generic<Int> True).f)
  println (show (block_local 1))
  println (show (p + p).f)
}
"#;
    let compiled = compile_module(
        CompileInput::new("optional_return.ssrg", "test/optional_return", source)
            .with_profile(BuildProfile::Development),
    )
    .expect("module compiles");

    let root = repository_root();
    let modules_root = node_modules_root(&root);
    let tsc = modules_root.join("node_modules/typescript/bin/tsc");
    assert!(
        tsc.is_file(),
        "TypeScript compiler not found at {}",
        tsc.display()
    );
    let scratch = TempDir::new("seseragi-optional-return-");
    let ts_path = scratch.path().join("main.ts");
    fs::write(&ts_path, &compiled.generated.typescript).expect("write generated ts");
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
        "files": [ts_path]
    });
    let config_path = scratch.path().join("tsconfig.json");
    fs::write(&config_path, serde_json::to_vec(&config).unwrap()).unwrap();
    let output = Command::new("node")
        .arg(&tsc)
        .arg("--project")
        .arg(&config_path)
        .output()
        .expect("run tsc");
    assert!(
        output.status.success(),
        "strict tsc failed:\n{}\n{}\ngenerated:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
        compiled.generated.typescript
    );
}
