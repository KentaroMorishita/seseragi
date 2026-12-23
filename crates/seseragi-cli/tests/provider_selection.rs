//! The root manifest's `[providers]` on the TypeScript targets (spec 15.13).

use std::{fs, path::Path, process::Command, process::Output};

const SERVICE: &str = "std/random::Random";

fn package(root: &Path, provider: Option<&str>, source: &str) {
    let selection = provider.map_or(String::new(), |provider| {
        format!("\n[providers]\n\"{SERVICE}\" = \"{provider}\"\n")
    });
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("seseragi.toml"),
        format!(
            "[package]\nname = \"fixture/selection\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n\n[run]\nentry = \"main\"\ntarget = \"process\"\n{selection}"
        ),
    )
    .unwrap();
    fs::write(root.join("src/main.ssrg"), source).unwrap();
    // The lock of a selection no target accepts is written all the same.
    let locked = seseragi(root, &["lock", "update", "."]);
    assert!(locked.status.success(), "{locked:?}");
}

fn seseragi(root: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(arguments)
        .current_dir(root)
        .output()
        .unwrap()
}

const USES_RANDOM: &str = r#"import * as random from "std/random"

pub effect fn main -> Unit with Console, Random fails ConsoleError = do {
  _ <- random.nextInt ()
  println "ran"
}
"#;

#[test]
fn an_unavailable_selection_stops_before_main() {
    // The second provider exists, but for another target.
    for provider in ["example/none#random", "seseragi/runtime-native#random"] {
        let scratch = tempfile::tempdir().unwrap();
        package(scratch.path(), Some(provider), USES_RANDOM);
        for arguments in [
            &["run", "."][..],
            &["build", ".", "--target", "process", "--out-dir", "out"][..],
        ] {
            let output = seseragi(scratch.path(), arguments);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(2), "{arguments:?}: {stderr}");
            assert_eq!(String::from_utf8_lossy(&output.stdout), "", "{arguments:?}");
            assert!(
                stderr.contains(&format!(
                    "SES-K0208 provider.selection-unavailable: the provider selection for {SERVICE} selects {provider}, which is not an available provider of it for bun-process\n  at "
                )),
                "{stderr}"
            );
            assert!(!stderr.contains('{'), "{stderr}");
        }
    }
}

#[test]
fn a_selection_of_the_default_provider_runs() {
    let scratch = tempfile::tempdir().unwrap();
    package(scratch.path(), Some("seseragi/runtime#random"), USES_RANDOM);
    let output = seseragi(scratch.path(), &["run", "."]);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "ran\n",
        "{output:?}"
    );
}

#[test]
fn a_selection_for_an_unused_service_is_ignored() {
    let scratch = tempfile::tempdir().unwrap();
    package(
        scratch.path(),
        Some("example/none#random"),
        "pub effect fn main -> Unit with Console fails ConsoleError = println \"ran\"\n",
    );
    let output = seseragi(scratch.path(), &["run", "."]);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "ran\n",
        "{output:?}"
    );
}

#[test]
fn the_native_diagnostic_is_a_sentence() {
    let scratch = tempfile::tempdir().unwrap();
    package(scratch.path(), Some("seseragi/runtime#random"), USES_RANDOM);
    let output = seseragi(
        scratch.path(),
        &[
            "experimental",
            "emit-rust",
            ".",
            "--entry",
            "main",
            "--output",
            "main.rs",
        ],
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(
        stderr.contains(&format!(
            "SES-K0208 provider.selection-unavailable: the provider selection for {SERVICE} selects seseragi/runtime#random, which is not an available provider of it for native-process\n"
        )),
        "{stderr}"
    );
    assert!(!stderr.contains('{'), "{stderr}");
}
