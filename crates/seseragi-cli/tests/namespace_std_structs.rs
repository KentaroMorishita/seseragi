#[path = "../../test-support/native_cache.rs"]
mod native_cache;

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn successful(output: Output) -> Output {
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn engine(name: &str) -> PathBuf {
    let found = successful(
        Command::new(if cfg!(windows) { "where" } else { "which" })
            .arg(name)
            .output()
            .unwrap(),
    );
    String::from_utf8(found.stdout)
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .into()
}

/// A std struct built through a namespace (`fs.FileMetadata { .. }`) gets
/// the runtime type name that an annotation of the same type gets, so the
/// generated TypeScript passes strict tsc on both targets' results.
#[test]
fn std_structs_built_through_a_namespace_keep_their_runtime_type() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let scratch = tempfile::Builder::new()
        .prefix("seseragi-namespace-std-structs-")
        .tempdir()
        .unwrap();
    let cli = env!("CARGO_BIN_EXE_seseragi");
    let fixtures = root.join("examples/spec/fixtures/rust-backend");
    let expected = fs::read(fixtures.join("namespace-std-structs.stdout")).unwrap();
    let source =
        native_cache::copy_input(&fixtures.join("namespace-std-structs.ssrg"), scratch.path());

    let site = scratch.path().join("process");
    successful(
        native_cache::command(cli)
            .arg("build")
            .arg(&source)
            .args([
                "--target",
                "process",
                "--profile",
                "development",
                "--out-dir",
            ])
            .arg(&site)
            .output()
            .unwrap(),
    );
    let main = fs::read_to_string(site.join("main.ts")).unwrap();
    assert!(!main.contains("$member$"), "{main}");
    for name in ["FileMetadata", "RegexOptions", "RegexSpan", "RegexCapture"] {
        assert!(
            main.contains(&format!("as unknown as {name})")),
            "{name}\n{main}"
        );
    }
    let config = scratch.path().join("tsconfig.json");
    fs::write(
        &config,
        serde_json::json!({
            "compilerOptions": {
                "strict": true, "skipLibCheck": false, "noEmit": true,
                "target": "ES2022", "module": "ESNext",
                "moduleResolution": "Bundler", "allowImportingTsExtensions": true,
                "types": ["bun", "node"],
                "typeRoots": [root.join("node_modules/@types")],
                "lib": ["ES2023", "DOM", "DOM.Iterable"]
            },
            "files": [site.join("entry.ts"), site.join("main.ts")]
        })
        .to_string(),
    )
    .unwrap();
    let engines = [engine("bun"), engine("node")];
    successful(
        Command::new(&engines[1])
            .arg(root.join("node_modules/typescript/bin/tsc"))
            .arg("--project")
            .arg(&config)
            .output()
            .unwrap(),
    );
    for engine in &engines {
        let executed = successful(
            Command::new(engine)
                .arg(site.join("entry.js"))
                .current_dir(scratch.path())
                .env("PATH", "")
                .output()
                .unwrap(),
        );
        assert_eq!(executed.stdout, expected);
    }

    let native = scratch.path().join("native");
    successful(
        native_cache::command(cli)
            .args(["experimental", "build-native"])
            .arg(&source)
            .args(["--entry", "main", "--out-dir"])
            .arg(&native)
            .output()
            .unwrap(),
    );
    let executed = successful(
        Command::new(native.join(if cfg!(windows) {
            "program.exe"
        } else {
            "program"
        }))
        .env("PATH", "")
        .output()
        .unwrap(),
    );
    assert_eq!(executed.stdout, expected);
}
