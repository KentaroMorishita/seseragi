use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[path = "support/generic_impl_process.rs"]
mod process;
use process::{bounded, runtime, successful};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

// The standard error types that derive Eq compare the same way on native,
// Bun and Node.
#[test]
fn standard_error_equality_matches_bun_node_and_native() {
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "seseragi-std-error-equality-{}",
        std::process::id()
    )));
    fs::create_dir(&scratch.0).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let input = root.join("examples/spec/fixtures/rust-backend/std-error-equality.ssrg");
    let expected = fs::read(input.with_extension("stdout")).unwrap();
    let directory = &scratch.0;
    let input = process::copy_input(&input, directory);
    let native = directory.join("native");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "build-native"])
            .arg(&input)
            .args(["--entry", "main", "--out-dir"])
            .arg(&native),
        directory,
    ));
    let output = successful(bounded(
        Command::new(native.join(format!("program{}", std::env::consts::EXE_SUFFIX)))
            .env("PATH", "")
            .env("SESERAGI_NATIVE_METRICS", "1"),
        directory,
    ));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&expected),
        "native"
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("managed-live=0"),
        "native: {output:?}"
    );
    let ts = directory.join("ts");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("build")
            .arg(&input)
            .args(["--target", "process", "--out-dir"])
            .arg(&ts),
        directory,
    ));
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(ts.join("artifact-manifest.json")).unwrap()).unwrap();
    let entry = ts.join(manifest["entry"].as_str().unwrap());
    for engine in ["bun", "node"] {
        let output = successful(bounded(
            Command::new(runtime(engine, directory))
                .arg(&entry)
                .env("PATH", ""),
            directory,
        ));
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&expected),
            "{engine}"
        );
        assert!(output.stderr.is_empty(), "{engine}: {output:?}");
    }
}
