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

// The standard errors and enumerations that derive Eq, Show and Ord compare
// and render the same way on native, Bun and Node.
#[test]
fn standard_derived_instances_match_bun_node_and_native() {
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "seseragi-std-error-equality-{}",
        std::process::id()
    )));
    fs::create_dir(&scratch.0).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    for name in [
        "std-error-equality",
        "std-derived-instances",
        "std-json-instances",
        "std-fs-process-instances",
        "std-path-instant-eq",
        "std-value-instances",
        "std-time-instances",
        "std-web-instances",
        "std-enum-instances",
        "std-log-instances",
        "std-sse-multipart-instances",
    ] {
        let input = root.join(format!("examples/spec/fixtures/rust-backend/{name}.ssrg"));
        let expected = fs::read(input.with_extension("stdout")).unwrap();
        let directory = &scratch.0.join(name);
        fs::create_dir(directory).unwrap();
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
            "{name} native"
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("managed-live=0"),
            "{name} native: {output:?}"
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
                "{name} {engine}"
            );
            assert!(output.stderr.is_empty(), "{name} {engine}: {output:?}");
        }
    }
}

// The mount options exist only where a DOM does, so native has no value of
// them; a program on Bun can still build, compare and show them.
#[test]
fn mount_options_and_modes_compare_and_show() {
    let scratch = Scratch(
        std::env::temp_dir().join(format!("seseragi-std-mount-options-{}", std::process::id())),
    );
    fs::create_dir(&scratch.0).unwrap();
    let input = scratch.0.join("main.ssrg");
    fs::write(
        &input,
        r#"import * as dom from "std/web/dom"

let small = dom.DomOptions {
  eventCapacity: 8,
  hydration: dom.HydrateStrict,
  cleanup: dom.PreserveRenderedDom
}

pub effect fn main -> Unit with console: Console fails ConsoleError = do {
  println $ show small
  println $ show dom.HydrateOrReplace
  println $ show dom.ClearRenderedDom
  println $ show (dom.defaultOptions () == dom.defaultOptions ())
  println $ show (dom.defaultOptions () == small)
  println $ show (dom.FreshMount == dom.HydrateStrict)
  println $ show (dom.ClearRenderedDom == dom.ClearRenderedDom)
}
"#,
    )
    .unwrap();
    let output = successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(&input),
        &scratch.0,
    ));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "DomOptions { eventCapacity: 8, hydration: HydrateStrict, cleanup: PreserveRenderedDom }\n\
         HydrateOrReplace\nClearRenderedDom\nTrue\nFalse\nFalse\nTrue\n"
    );
}

// Blob, storage and navigation errors come from a browser, so only the
// TypeScript target compares and shows them.
#[test]
fn browser_errors_compare_and_show() {
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "seseragi-std-browser-errors-{}",
        std::process::id()
    )));
    fs::create_dir(&scratch.0).unwrap();
    let input = scratch.0.join("main.ssrg");
    fs::write(
        &input,
        r#"import * as file from "std/web/file"
import * as storage from "std/web/storage"
import * as navigation from "std/web/navigation"

fn quota key: String -> storage.StorageError =
  storage.StorageQuotaExceeded ({ area: storage.Local, key, message: "full" })

fn limit size: Int -> file.BlobReadError =
  file.BlobReadLimitExceeded ({ limitBytes: 1, sizeBytes: size })

pub effect fn main -> Unit with console: Console fails ConsoleError = do {
  println $ show (limit 2 == limit 2, limit 2 == limit 3)
  println $ show (limit 2)
  println $ debug (file.BlobReadFailure "gone")
  println $ show (file.InvalidBlobMimeType "x" == file.InvalidBlobMimeType "x")
  println $ show (storage.Local == storage.Local, storage.Local == storage.Session)
  println $ show (quota "a" == quota "a", quota "a" == quota "b")
  println $ show (navigation.UrlContainsUserInfo == navigation.UnsupportedUrlScheme "x")
  println $ show (navigation.NavigationUnavailable "x" == navigation.NavigationUnavailable "y")
}
"#,
    )
    .unwrap();
    let output = successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(&input),
        &scratch.0,
    ));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "(True, False)\n\
         BlobReadLimitExceeded { limitBytes: 1, sizeBytes: 2 }\n\
         BlobReadFailure \"gone\"\n\
         True\n\
         (True, False)\n\
         (True, False)\n\
         False\n\
         False\n"
    );
}
