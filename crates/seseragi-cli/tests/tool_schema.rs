//! `seseragi options --json`, `seseragi target capabilities` and `--locked`
//! (spec 12.19).

#[path = "support/project_stdout.rs"]
mod project_stdout;

use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn seseragi(directory: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(arguments)
        .current_dir(directory)
        .output()
        .unwrap()
}

fn answer(arguments: &[&str]) -> Value {
    let output = seseragi(Path::new("."), arguments);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn option<'a>(schema: &'a Value, command: &str, id: &str) -> &'a Value {
    schema["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == command)
        .and_then(|entry| {
            let options = entry["options"].as_array().unwrap();
            options.iter().find(|option| option["id"] == id)
        })
        .unwrap_or_else(|| panic!("{command} has no {id}"))
}

#[test]
fn options_describes_every_command() {
    let schema = answer(&["options", "--json"]);
    assert_eq!(schema["schema"], 1);
    assert_eq!(schema["toolVersion"], env!("CARGO_PKG_VERSION"));
    assert!(schema["languageVersion"].is_string());
    assert!(schema["unicodeVersion"].is_string());
    assert_eq!(
        option(&schema, "build", "emit")["enumValues"],
        json!([
            "javascript",
            "library",
            "embedding",
            "declarations",
            "interface",
            "none"
        ])
    );
    assert_eq!(
        option(&schema, "build", "target"),
        &json!({
            "id": "target",
            "flags": ["--target"],
            "value": "Enum",
            "enumValues": ["process", "web", "wasm", "native"],
            "repeatable": false,
            "default": null,
            "manifestKey": "run.target",
            "stability": "Stable",
        })
    );
    assert_eq!(
        option(&schema, "run", "target")["enumValues"],
        json!(["process", "native"])
    );
    let provider = option(
        &schema,
        "experimental build-native",
        "experimental-provider",
    );
    assert_eq!(provider["repeatable"], true);
    assert_eq!(provider["stability"], "Experimental");
    for arguments in [&["options"][..], &["options", "--json", "x"]] {
        let output = seseragi(Path::new("."), arguments);
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
    }
}

/// Every flag and closed value in the schema passes the parser of its
/// command. The path does not exist, so no command does any work.
#[test]
fn commands_accept_what_the_schema_lists() {
    let schema = answer(&["options", "--json"]);
    let directory = tempfile::tempdir().unwrap();
    for command in schema["commands"].as_array().unwrap() {
        let name = command["name"].as_str().unwrap();
        // These take no path, and `upgrade` would reach the network.
        if name.starts_with("experimental ")
            || ["new", "options", "target capabilities", "upgrade"].contains(&name)
        {
            continue;
        }
        for option in command["options"].as_array().unwrap() {
            let values = match option["value"].as_str().unwrap() {
                "Boolean" => vec![None],
                "Integer" | "Float" => vec![Some("3")],
                "String" if option["id"].as_str().unwrap().ends_with("-seed") => {
                    vec![Some("entropy"), Some("3")]
                }
                "String" | "Path" => vec![Some("x")],
                _ => {
                    let values = option["enumValues"].as_array().unwrap();
                    values.iter().map(Value::as_str).collect()
                }
            };
            for flag in option["flags"].as_array().unwrap() {
                let flag = flag.as_str().unwrap();
                for value in &values {
                    let mut arguments = name.split(' ').collect::<Vec<_>>();
                    if flag != "--stdin-file" {
                        arguments.push("missing.ssrg");
                    }
                    arguments.push(flag);
                    arguments.extend(value);
                    let output = seseragi(directory.path(), &arguments);
                    let error = stderr(&output);
                    for refusal in [
                        "unknown",
                        "unsupported",
                        "does not support",
                        "unexpected",
                        "requires a",
                    ] {
                        assert!(
                            !error.contains(refusal) || error.contains("requires a package"),
                            "{arguments:?}: {error}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn target_capabilities_matches_what_a_build_accepts() {
    let availability = |target: &str, service: &str| {
        let answer = answer(&["target", "capabilities", target, "--json"]);
        let services = answer["services"].as_array().unwrap();
        services
            .iter()
            .find(|entry| entry["name"] == service)
            .unwrap()["availability"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    for (service, expected) in [
        ("console", ["Required", "Required", "Required"]),
        ("fileSystem", ["Required", "Unavailable", "Required"]),
        ("webDom", ["Unavailable", "Required", "Unavailable"]),
        ("postgres", ["Required", "Unavailable", "Optional"]),
    ] {
        for (target, expected) in ["process", "web", "native"].into_iter().zip(expected) {
            assert_eq!(
                availability(target, service),
                expected,
                "{target} {service}"
            );
        }
    }
    let unknown = seseragi(
        Path::new("."),
        &["target", "capabilities", "moon", "--json"],
    );
    assert_eq!(unknown.status.code(), Some(2));
    assert!(unknown.stdout.is_empty());
    let diagnostic: Value = serde_json::from_slice(&unknown.stderr).unwrap();
    assert_eq!(diagnostic["diagnostics"][0]["code"], "SES-K0203");
}

/// The answer is byte-for-byte stable apart from the toolchain's version.
#[test]
fn target_capabilities_prints_the_recorded_answer() {
    let output = seseragi(
        Path::new("."),
        &["target", "capabilities", "process", "--json"],
    );
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/spec/fixtures/projects/target-capabilities");
    let expected = project_stdout::expected_file(&fixture);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).replace(
            &format!("\"{}\"", env!("CARGO_PKG_VERSION")),
            "\"TOOLCHAIN\""
        ),
        fs::read_to_string(expected).unwrap()
    );
}

#[test]
fn locked_exits_with_status_1_and_never_updates_the_lockfile() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let manifest = "[package]\nname = \"fixture/app\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n\n[run]\nentry = \"main\"\ntarget = \"process\"\n";
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("seseragi.toml"), manifest).unwrap();
    fs::write(
        root.join("src/main.ssrg"),
        "pub effect fn main = println \"ran\"\n",
    )
    .unwrap();
    let lockfile = root.join("seseragi.lock");
    let commands = [
        &["run", ".", "--locked"][..],
        &["run", ".", "--locked", "--target", "native"],
        &["build", ".", "--locked"],
        &["build", ".", "--locked", "--target", "native"],
    ];

    for command in commands {
        let missing = seseragi(root, command);
        assert_eq!(missing.status.code(), Some(1), "{missing:?}");
        assert!(stderr(&missing).contains("SES-K0102"), "{missing:?}");
        assert!(!lockfile.exists());
    }

    assert!(seseragi(root, &["lock", "update"]).status.success());
    let current = seseragi(root, &["run", ".", "--locked"]);
    assert_eq!(current.status.code(), Some(0), "{current:?}");
    assert_eq!(String::from_utf8_lossy(&current.stdout), "ran\n");

    // Only compiling finds a changed provider selection.
    let locked = fs::read_to_string(&lockfile).unwrap();
    fs::write(
        root.join("src/main.ssrg"),
        "import * as clock from \"std/clock\"\n\npub effect fn main = do {\n  _now <- clock.now ()\n  println \"ran\"\n}\n",
    )
    .unwrap();
    assert!(seseragi(root, &["lock", "update"]).status.success());
    let with_clock = fs::read_to_string(&lockfile).unwrap();
    let selection = with_clock.find("[[provider").expect("a provider selection");
    let without = &with_clock[..selection];
    fs::write(&lockfile, without).unwrap();
    let provider = seseragi(root, &["build", ".", "--locked"]);
    assert_eq!(provider.status.code(), Some(1), "{provider:?}");
    assert!(stderr(&provider).contains("provider selection"));
    assert_eq!(fs::read_to_string(&lockfile).unwrap(), without);

    fs::write(&lockfile, &locked).unwrap();
    fs::write(
        root.join("seseragi.toml"),
        manifest.replace("0.0.0", "0.0.1"),
    )
    .unwrap();
    for command in commands {
        let stale = seseragi(root, command);
        assert_eq!(stale.status.code(), Some(1), "{stale:?}");
        assert!(stderr(&stale).contains("SES-K0102"), "{stale:?}");
        assert_eq!(fs::read_to_string(&lockfile).unwrap(), locked);
    }
    // Without the option the same lockfile is a tool error.
    assert_eq!(seseragi(root, &["build", "."]).status.code(), Some(2));
    assert!(!root.join("dist").exists());

    let single = seseragi(root, &["run", "missing.ssrg", "--locked"]);
    assert_eq!(single.status.code(), Some(2));
    assert!(stderr(&single).contains("--locked requires a package"));
}

#[test]
fn rejects_non_repeatable_options_before_reading_inputs() {
    for args in [
        "format --check --check -",
        "doc --test --test",
        "doc --include-private --include-private",
        "doc --target node --target native",
        "test --filter one --filter two",
        "test --exact one --exact two",
        "test --jobs 1 --jobs 2",
        "test --seed -1 --seed 2",
        "test --target native --target node",
        "test --timeout 1 --timeout-ms 2",
        "test --timeout-ms 1 --timeout 2",
    ] {
        let args = args.split_whitespace().collect::<Vec<_>>();
        let output = seseragi(Path::new("."), &args);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert!(
            stderr(&output).contains("may only be specified once"),
            "{args:?}: {output:?}"
        );
    }
}

#[test]
fn tool_targets_are_checked_before_loading_the_package() {
    let schema = answer(&["options", "--json"]);
    for command in ["doc", "test", "benchmark"] {
        let values = &option(&schema, command, "target")["enumValues"];
        for target in ["node", "process", "test-js", "native", "invalid"] {
            let valid = target != "invalid" && !(command == "doc" && target == "native");
            assert_eq!(
                values.as_array().unwrap().iter().any(|item| item == target),
                valid
            );
            let output = seseragi(
                Path::new("."),
                &[command, "missing-package", "--target", target],
            );
            assert_eq!(output.status.code(), Some(2));
            let message = stderr(&output);
            if valid {
                assert!(message.contains("expects a package"), "{message}");
            } else {
                assert!(
                    message.contains(&format!("{command} target `{target}` is unsupported")),
                    "{message}"
                );
            }
        }
    }
}
