//! A process program uses the TypeScript provider of a direct dependency
//! (spec 15.10–15.14).
use std::{fs, path::Path, process::Command, process::Output};

const MAIN: &str = r#"import { now } from "std/clock"
import { durationBetween } from "std/time"

pub effect fn main -> Unit with Console, Clock fails ConsoleError = do {
  start <- now ()
  end <- now ()
  println $ show (durationBetween start end)
}
"#;

const PROVIDER: &str = r#"import { providerRuntimeAbi } from "@seseragi/runtime/provider"
import { defineProviderPackage } from "@seseragi/runtime/provider-package"
import { step } from "./lib/step.js"

let current = 0n
export const provider = defineProviderPackage({
  abi: providerRuntimeAbi,
  provider: "acme/clock#clock",
  service: "std/clock::Clock",
  targets: ["bun-process"],
  operations: {
    async now() {
      current += step
      return { kind: "success", value: current }
    },
    async sleep() {
      return { kind: "success", value: undefined }
    },
  },
})
"#;

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn manifest(module: &str, targets: &str, host_packages: &str) -> String {
    format!(
        r#"{{
  "schema": 1,
  "kind": "runtime-provider",
  "identity": "acme/clock#clock",
  "service": "std/clock::Clock",
  "contractVersion": {{ "major": 1, "minor": 0 }},
  "backend": {{ "family": "typescript", "abiMajor": 1 }},
  "targets": [{targets}],
  "entry": {{ "module": "{module}", "export": "provider" }},
  "requires": {{ "runtimeFeatures": [], "hostPackages": [{host_packages}] }}
}}"#
    )
}

/// An application whose dependency `acme/clock` has a Clock provider that
/// moves by five milliseconds for each reading.
fn application(root: &Path, selects: bool) {
    let selection = if selects {
        "\n[providers]\n\"std/clock::Clock\" = \"acme/clock#clock\"\n"
    } else {
        ""
    };
    write(
        root,
        "seseragi.toml",
        &format!("[package]\nname = \"fixture/app\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n\n[run]\nentry = \"main\"\ntarget = \"process\"\n\n[dependencies]\nclock = {{ package = \"acme/clock\", path = \"vendor/clock\" }}\n{selection}"),
    );
    write(root, "src/main.ssrg", MAIN);
    write(
        root,
        "vendor/clock/seseragi.toml",
        "[package]\nname = \"acme/clock\"\nversion = \"1.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n\n[exports]\n\".\" = \"clock\"\n\n[provider]\nartifacts = [\"provider.json\"]\n",
    );
    write(
        root,
        "vendor/clock/src/clock.ssrg",
        "pub let name: String = \"clock\"\n",
    );
    write(
        root,
        "vendor/clock/provider.json",
        &manifest("./provider/clock.js", "\"bun-process\"", ""),
    );
    write(root, "vendor/clock/provider/clock.js", PROVIDER);
    write(
        root,
        "vendor/clock/provider/lib/step.js",
        "export const step = 5_000_000n\n",
    );
}

fn seseragi(root: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(arguments)
        .current_dir(root)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn refused(output: &Output) -> String {
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_selected_provider_runs_and_builds() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    application(root, true);
    stdout(&seseragi(root, &["lock", "update", "."]));
    let lock = fs::read_to_string(root.join("seseragi.lock")).unwrap();
    assert!(lock.contains("acme/clock/provider/clock.js"), "{lock}");
    let expected = stdout(&seseragi(root, &["run", "."]));
    assert!(expected.contains('5'), "{expected}");
    for profile in ["development", "release"] {
        let directory = format!("out-{profile}");
        stdout(&seseragi(
            root,
            &["build", ".", "--profile", profile, "--out-dir", &directory],
        ));
        for host in ["bun", "node"] {
            let output = Command::new(host)
                .arg("entry.js")
                .current_dir(root.join(&directory))
                .output()
                .unwrap();
            assert_eq!(stdout(&output), expected, "{host} {profile}");
        }
    }
}

/// The package in `docs/PROVIDER_AUTHORING.md`: three files and no source root.
#[test]
fn the_package_of_the_authoring_guide_runs() {
    let guide = include_str!("../../../docs/PROVIDER_AUTHORING.md");
    let example = |language: &str, start: &str| {
        let opening = format!("```{language}\n{start}");
        let from = guide.find(&opening).unwrap() + language.len() + 4;
        guide[from..].split("```").next().unwrap()
    };
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    application(root, true);
    fs::remove_dir_all(root.join("vendor/clock")).unwrap();
    let manifest = "[package]\nname = \"acme/clock\"\nversion = \"1.0.0\"\nlanguage = \"^0.1.0\"\n";
    write(
        root,
        "vendor/clock/seseragi.toml",
        &format!("{manifest}\n{}", example("toml", "[provider]")),
    );
    write(root, "vendor/clock/provider.json", example("json", "{"));
    write(
        root,
        "vendor/clock/provider/clock.js",
        example("js", "import { providerRuntimeAbi }"),
    );
    stdout(&seseragi(root, &["lock", "update", "."]));
    stdout(&seseragi(root, &["run", "."]));

    // A package that exports a module still needs its source root.
    write(
        root,
        "vendor/clock/seseragi.toml",
        &format!(
            "{manifest}\n[exports]\n\".\" = \"clock\"\n\n{}",
            example("toml", "[provider]")
        ),
    );
    seseragi(root, &["lock", "update", "."]);
    let error = refused(&seseragi(root, &["run", "."]));
    assert!(error.contains("entry does not exist"), "{error}");
}

#[test]
fn a_dependency_alone_does_not_change_the_provider() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    application(root, false);
    stdout(&seseragi(root, &["lock", "update", "."]));
    stdout(&seseragi(root, &["run", "."]));
    let lock = fs::read_to_string(root.join("seseragi.lock")).unwrap();
    assert!(!lock.contains("acme/clock#clock"), "{lock}");
}

#[test]
fn a_broken_artifact_stops_without_a_selection() {
    let provider = "vendor/clock/provider.json";
    let entry = "vendor/clock/provider/clock.js";
    let good = "\"bun-process\"";
    let cases = [
        (provider, "{".to_owned(), "invalid JSON schema"),
        (
            provider,
            manifest("./provider/clock.ts", good, ""),
            "must be a .js or .mjs file",
        ),
        (
            provider,
            manifest("./clock.js", good, ""),
            "must be a file in a directory of the package",
        ),
        (
            provider,
            manifest("./provider/../../clock.js", good, ""),
            "must be a file in a directory of the package",
        ),
        (
            provider,
            manifest("acme/clock/provider", good, ""),
            "by a path such as ./provider/clock.js",
        ),
        (
            provider,
            manifest("./provider/none.js", good, ""),
            "provider module provider/none.js",
        ),
        (
            provider,
            manifest("./provider/clock.js", good, "").replace("acme/clock#", "acme/other#"),
            "does not start with the package name acme/clock",
        ),
        (
            entry,
            format!("import \"left-pad\"\n{PROVIDER}"),
            "requires.hostPackages does not list left-pad",
        ),
        (
            entry,
            format!("import \"../src/clock.js\"\n{PROVIDER}"),
            "provider module",
        ),
    ];
    // A file between the entry and a package must not hide the import.
    let helpers = ["helper.ts", "helper.cjs", "helper"].map(|name| {
        (
            entry,
            format!("import \"./{name}\"\n{PROVIDER}"),
            "must be a .js, .mjs or .json file",
        )
    });
    for (path, text, expected) in cases.into_iter().chain(helpers) {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        // The program does not select the provider.
        application(root, false);
        stdout(&seseragi(root, &["lock", "update", "."]));
        let lock = fs::read_to_string(root.join("seseragi.lock")).unwrap();
        write(root, path, &text);
        for name in ["helper.ts", "helper.cjs", "helper"] {
            write(
                root,
                &format!("vendor/clock/provider/{name}"),
                "import \"left-pad\"\n",
            );
        }
        // The error shows paths with the separator of the host.
        let stderr = refused(&seseragi(root, &["lock", "update", "."])).replace('\\', "/");
        assert!(stderr.contains(expected), "{expected}: {stderr}");
        assert_eq!(
            fs::read_to_string(root.join("seseragi.lock")).unwrap(),
            lock
        );
    }
}

#[test]
fn a_provider_that_cannot_serve_the_target_is_refused() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    application(root, true);
    write(
        root,
        "vendor/clock/provider.json",
        &manifest("./provider/clock.js", "\"browser\"", ""),
    );
    stdout(&seseragi(root, &["lock", "update", "."]));
    let stderr = refused(&seseragi(root, &["run", "."]));
    assert!(stderr.contains("SES-K0203"), "{stderr}");

    write(
        root,
        "vendor/clock/provider.json",
        &manifest(
            "./provider/clock.js",
            "\"bun-process\"",
            r#"{ "name": "left-pad", "version": "^1.0.0" }"#,
        ),
    );
    stdout(&seseragi(root, &["lock", "update", "."]));
    let stderr = refused(&seseragi(root, &["run", "."]));
    assert!(
        stderr.contains("SES-K0206") && stderr.contains("left-pad"),
        "{stderr}"
    );
}

#[test]
fn a_provider_of_the_other_backend_is_explained() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    application(root, true);
    stdout(&seseragi(root, &["lock", "update", "."]));
    let stderr = refused(&seseragi(
        root,
        &["build", ".", "--target", "native", "--out-dir", "native"],
    ));
    assert!(
        stderr.contains("SES-K0208")
            && stderr.contains("it is a provider for the typescript backend (bun-process)"),
        "{stderr}"
    );
}

#[test]
fn an_embedding_does_not_use_the_provider_yet() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    application(root, true);
    let toml = fs::read_to_string(root.join("seseragi.toml")).unwrap();
    write(
        root,
        "seseragi.toml",
        &toml.replace("[run]\n", "[run]\nexports = [\"main\"]\n"),
    );
    stdout(&seseragi(root, &["lock", "update", "."]));
    let stderr = refused(&seseragi(
        root,
        &[
            "build",
            ".",
            "--emit",
            "embedding",
            "--out-dir",
            "embedding",
        ],
    ));
    assert!(
        stderr.contains("SES-K0208")
            && stderr.contains("only the process target uses the TypeScript providers"),
        "{stderr}"
    );
}

#[test]
fn host_packages_come_from_the_provider_package() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    application(root, true);
    let clock = "vendor/clock";
    write(
        root,
        &format!("{clock}/provider.json"),
        &manifest(
            "./provider/clock.js",
            "\"bun-process\"",
            r#"{ "name": "step", "version": "^1.0.0" }"#,
        ),
    );
    write(
        root,
        &format!("{clock}/provider/clock.js"),
        &PROVIDER.replace("./lib/step.js", "step"),
    );
    let toml = fs::read_to_string(root.join(clock).join("seseragi.toml")).unwrap();
    write(
        root,
        &format!("{clock}/seseragi.toml"),
        &format!("{toml}\n[foreign.typescript]\nresolver = \"node\"\nmanifest = \"package.json\"\nlockfile = \"package-lock.json\"\n"),
    );
    write(
        root,
        &format!("{clock}/package.json"),
        r#"{ "name": "clock", "dependencies": { "step": "^1.0.0" } }"#,
    );
    write(
        root,
        &format!("{clock}/package-lock.json"),
        r#"{ "lockfileVersion": 3, "packages": { "": { "dependencies": { "step": "^1.0.0" } }, "node_modules/step": { "version": "1.2.0" } } }"#,
    );
    write(
        root,
        &format!("{clock}/node_modules/step/package.json"),
        r#"{ "name": "step", "version": "1.2.0", "type": "module", "exports": "./index.js" }"#,
    );
    write(
        root,
        &format!("{clock}/node_modules/step/index.js"),
        "export const step = 7_000_000n\n",
    );
    stdout(&seseragi(root, &["lock", "update", "."]));
    let output = stdout(&seseragi(root, &["run", "."]));
    assert!(output.contains('7'), "{output}");
}
