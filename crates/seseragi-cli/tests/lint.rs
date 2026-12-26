use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let nonce = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("seseragi-lint-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn write(&self, relative: &str, source: &str) -> PathBuf {
        let path = self.root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, source).unwrap();
        path
    }

    fn run(&self, arguments: &[&str], path: &Path) -> Output {
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("lint")
            .args(arguments)
            .arg(path)
            .output()
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn frame(message: &serde_json::Value) -> Vec<u8> {
    let payload = serde_json::to_vec(message).unwrap();
    format!("Content-Length: {}\r\n\r\n", payload.len())
        .into_bytes()
        .into_iter()
        .chain(payload)
        .collect()
}

fn messages(bytes: &[u8]) -> Vec<serde_json::Value> {
    let mut remaining = bytes;
    let mut result = Vec::new();
    while !remaining.is_empty() {
        let boundary = remaining
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .unwrap();
        let headers = std::str::from_utf8(&remaining[..boundary]).unwrap();
        let length = headers
            .lines()
            .find_map(|line| line.strip_prefix("Content-Length: "))
            .unwrap()
            .parse::<usize>()
            .unwrap();
        let payload_start = boundary + 4;
        result.push(
            serde_json::from_slice(&remaining[payload_start..payload_start + length]).unwrap(),
        );
        remaining = &remaining[payload_start + length..];
    }
    result
}

fn utf8_position(source: &str, offset: usize) -> serde_json::Value {
    let prefix = &source[..offset];
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count();
    let character = prefix
        .rsplit_once('\n')
        .map_or(prefix.len(), |(_, line)| line.len());
    serde_json::json!({"line": line, "character": character})
}

#[test]
fn single_file_lint_is_warn_only_unless_denied() {
    let fixture = Fixture::new();
    let path = fixture.write(
        "main.ssrg",
        "pub fn value -> Int = {\n  let unused = 1\n  let used = 2\n  used\n}\n",
    );
    let default = fixture.run(&[], &path);
    assert_eq!(default.status.code(), Some(0));
    assert!(default.stdout.is_empty());
    let text = String::from_utf8_lossy(&default.stderr);
    assert!(text.contains("SES-L0301"), "{text}");
    assert!(text.contains("unused"), "{text}");
    assert!(
        !text.contains("`used` has no resolved references"),
        "{text}"
    );

    let denied = fixture.run(&["--deny-warnings", "--diagnostic-format", "json"], &path);
    assert_eq!(denied.status.code(), Some(1));
    assert!(denied.stdout.is_empty());
    let value: serde_json::Value = serde_json::from_slice(&denied.stderr).unwrap();
    let diagnostics = value["diagnostics"][0]["diagnostics"]["diagnostics"]
        .as_array()
        .unwrap();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0]["code"], "SES-L0301");
    assert_eq!(diagnostics[0]["severity"], "Warning");
    assert_eq!(diagnostics[0]["messageKey"], "lint.unused-local-binding");
    assert_eq!(diagnostics[0]["fixes"], serde_json::json!([]));
    let range = &diagnostics[0]["primary"];
    let source = fs::read_to_string(path).unwrap();
    assert_eq!(
        &source[range["start"].as_u64().unwrap() as usize..range["end"].as_u64().unwrap() as usize],
        "unused"
    );
}

#[test]
fn deprecated_reference_is_positioned_and_denied_without_blocking_native_emission() {
    let fixture = Fixture::new();
    let source = "// 🙂\npub deprecated \"Use modern\" since \"0.61.0\"\nfn historical value: Int -> Int = if value < 0 then historical 0 else value\npub fn answer -> Int = historical 41\n";
    let path = fixture.write("deprecated.ssrg", source);
    let default = fixture.run(&[], &path);
    assert_eq!(default.status.code(), Some(0));
    let text = String::from_utf8_lossy(&default.stderr);
    assert!(
        text.contains("SES-L0201") && text.contains("Use modern") && text.contains("0.61.0"),
        "{text}"
    );
    let denied = fixture.run(&["--deny-warnings", "--diagnostic-format", "json"], &path);
    assert_eq!(denied.status.code(), Some(1));
    let value: serde_json::Value = serde_json::from_slice(&denied.stderr).unwrap();
    let facts = value["diagnostics"][0]["diagnostics"]["diagnostics"]
        .as_array()
        .unwrap();
    assert_eq!(facts.len(), 1, "{facts:?}");
    let fact = &facts[0];
    assert_eq!(fact["code"], "SES-L0201");
    let start = fact["primary"]["start"].as_u64().unwrap() as usize;
    let end = fact["primary"]["end"].as_u64().unwrap() as usize;
    assert_eq!(start, source.rfind("historical 41").unwrap());
    assert_eq!(&source[start..end], "historical");
    assert_eq!(
        fact["related"][0]["source"],
        path.to_string_lossy().as_ref()
    );
    assert_eq!(fact["fixes"], serde_json::json!([]));
    let rust = fixture.root.join("deprecated.rs");
    let run = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .env("PATH", "")
        .args(["experimental", "emit-rust"])
        .arg(&path)
        .args(["--entry", "answer", "--output"])
        .arg(&rust)
        .output()
        .unwrap();
    assert_eq!(
        run.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(!fs::read(rust).unwrap().is_empty());
}

#[test]
fn deprecated_member_warning_preserves_cli_exit_and_provider_location() {
    let fixture = Fixture::new();
    let source = "// 🙂\npub struct Box { value: Int }\nimpl Box { pub deprecated \"Use read\" since \"0.61.0\" fn old self: Box -> Int = self.value }\npub fn answer box: Box -> Int = box.old\n";
    let path = fixture.write("member.ssrg", source);
    let default = fixture.run(&[], &path);
    assert_eq!(default.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&default.stderr).contains("SES-L0201"));
    let denied = fixture.run(&["--deny-warnings", "--diagnostic-format", "json"], &path);
    assert_eq!(denied.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&denied.stderr).unwrap();
    let facts = json["diagnostics"][0]["diagnostics"]["diagnostics"]
        .as_array()
        .unwrap();
    assert_eq!(facts.len(), 1, "{facts:#?}");
    assert_eq!(facts[0]["code"], "SES-L0201");
    assert_eq!(
        facts[0]["related"][0]["source"],
        path.to_string_lossy().as_ref()
    );
    assert_eq!(
        facts[0]["primary"]["start"].as_u64().unwrap() as usize,
        source.rfind("box.old").unwrap() + "box.".len()
    );
}

#[test]
fn cli_json_and_lsp_publish_the_same_utf8_lint_fact() {
    let fixture = Fixture::new();
    let source = "import { abs } from \"std/int\"\nimport * as eff from \"std/effect\"\nimport * as signals from \"std/signal\"\nfn privateUnused -> Int = 0\npub fn value -> Int = {\n  // 🙂\n  let unused = 1\n  let lost = eff.succeed 1\n  if True then 1 else 2\n}\npub effect fn discard source: signals.Signal<Int> -> Unit =\n do {\n signals.subscribe (\\value -> eff.succeed ()) source\n eff.succeed ()\n }\npub fn snapshot source: signals.MutableSignal<Int> -> Task<Int> = signals.read source\n";
    let path = fixture.write("unicode.ssrg", source);
    let output = fixture.run(&["--diagnostic-format", "json"], &path);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let cli: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    let cli_diagnostics = cli["diagnostics"][0]["diagnostics"]["diagnostics"]
        .as_array()
        .unwrap();

    let uri = url::Url::from_file_path(&path).unwrap().to_string();
    let input = [
        serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {"general": {"positionEncodings": ["utf-8"]}}}
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": uri, "languageId": "seseragi", "version": 1, "text": source
            }}
        }),
        serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}),
        serde_json::json!({"jsonrpc": "2.0", "method": "exit"}),
    ];
    let framed = input.iter().flat_map(frame).collect::<Vec<_>>();
    let mut output = Vec::new();
    seseragi_lsp::run(Cursor::new(framed), &mut output).unwrap();
    let lsp = messages(&output);
    let lsp_diagnostics = lsp
        .iter()
        .find(|message| message["method"] == "textDocument/publishDiagnostics")
        .unwrap()["params"]["diagnostics"]
        .as_array()
        .unwrap();
    assert_eq!(cli_diagnostics.len(), 7);
    assert_eq!(
        cli_diagnostics
            .iter()
            .map(|diagnostic| diagnostic["code"].as_str().unwrap())
            .collect::<std::collections::BTreeSet<_>>(),
        std::collections::BTreeSet::from([
            "SES-L0301",
            "SES-L0302",
            "SES-L0303",
            "SES-L0304",
            "SES-L0305",
            "SES-L0306",
            "SES-L0307"
        ])
    );
    assert_eq!(lsp_diagnostics.len(), cli_diagnostics.len());
    for (cli_diagnostic, lsp_diagnostic) in cli_diagnostics.iter().zip(lsp_diagnostics) {
        assert_eq!(lsp_diagnostic["code"], cli_diagnostic["code"]);
        assert_eq!(lsp_diagnostic["severity"], 2);
        assert_eq!(cli_diagnostic["severity"], "Warning");
        assert_eq!(
            lsp_diagnostic["data"]["messageKey"],
            cli_diagnostic["messageKey"]
        );
        assert_eq!(lsp_diagnostic["data"]["lint"], cli_diagnostic["lint"]);
        let start = cli_diagnostic["primary"]["start"].as_u64().unwrap() as usize;
        let end = cli_diagnostic["primary"]["end"].as_u64().unwrap() as usize;
        assert_eq!(
            lsp_diagnostic["range"]["start"],
            utf8_position(source, start)
        );
        assert_eq!(lsp_diagnostic["range"]["end"], utf8_position(source, end));
    }
}

#[test]
fn readonly_signal_input_warns_without_auto_fix_and_preserves_owner_mutation() {
    let fixture = Fixture::new();
    let source = "import * as signals from \"std/signal\"\npub fn snapshot source: signals.MutableSignal<Int> -> Task<Int> = signals.read source\npub fn readOnly source: signals.Signal<Int> -> Task<Int> = signals.read source\npub effect fn main -> Unit with Console fails ConsoleError = do {\n owner <- signals.make 42\n first <- snapshot owner\n constant <- readOnly (signals.constant 42)\n shared <- readOnly owner\n signals.set 43 owner\n changed <- readOnly owner\n original <- snapshot owner\n println (show first)\n println (show constant)\n println (show shared)\n println (show changed)\n println (show original)\n}\n";
    let path = fixture.write("signal.ssrg", source);
    let lint = fixture.run(&["--diagnostic-format", "json"], &path);
    assert_eq!(
        lint.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&lint.stderr)
    );
    let wire: serde_json::Value = serde_json::from_slice(&lint.stderr).unwrap();
    let facts = wire["diagnostics"][0]["diagnostics"]["diagnostics"]
        .as_array()
        .unwrap();
    assert_eq!(facts.len(), 1, "{wire:#}");
    assert_eq!(facts[0]["code"], "SES-L0307");
    assert_eq!(facts[0]["fixes"], serde_json::json!([]));
    assert_eq!(facts[0]["lint"]["fixSafety"], "non-fixable");
    let denied = fixture.run(&["--deny-warnings"], &path);
    assert_eq!(denied.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&denied.stderr).contains("SES-L0307"));
    let run = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(
        String::from_utf8(run.stdout).unwrap(),
        "42\n42\n42\n43\n43\n"
    );
    let generalized = fixture.write(
        "generalized.ssrg",
        &source
            .replace(
                "pub fn snapshot source: signals.MutableSignal<Int>",
                "pub fn snapshot source: signals.Signal<Int>",
            )
            .replace(
                "constant <- readOnly (signals.constant 42)",
                "constant <- snapshot (signals.constant 42)",
            ),
    );
    let lint = fixture.run(&["--diagnostic-format", "json"], &generalized);
    assert_eq!(lint.status.code(), Some(0));
    let wire: serde_json::Value = serde_json::from_slice(&lint.stderr).unwrap();
    assert!(wire["diagnostics"][0]["diagnostics"]["diagnostics"]
        .as_array()
        .unwrap()
        .is_empty());
    let run = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&generalized)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(
        String::from_utf8(run.stdout).unwrap(),
        "42\n42\n42\n43\n43\n"
    );
}

#[test]
fn missing_source_inside_a_package_is_rejected() {
    let fixture = Fixture::new();
    fixture.write(
        "seseragi.toml",
        "[package]\nname = \"fixture/lint-missing\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n\n[exports]\n\".\" = \"main\"\n",
    );
    fixture.write("src/main.ssrg", "pub let value: Int = 1\n");
    let missing = fixture.root.join("src/missing.ssrg");
    let output = fixture.run(&[], &missing);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("lint path does not exist"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn compiler_errors_are_not_downgraded_or_followed_by_speculative_lints() {
    let fixture = Fixture::new();
    let path = fixture.write(
        "broken.ssrg",
        "pub fn value -> Int = {\n  let unused = missing\n  1\n}\n",
    );
    let output = fixture.run(&["--diagnostic-format", "json"], &path);
    assert_eq!(output.status.code(), Some(2));
    let value: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    let diagnostics = value["diagnostics"][0]["diagnostics"]["diagnostics"]
        .as_array()
        .unwrap();
    assert!(diagnostics.iter().any(|entry| entry["severity"] == "Error"));
    assert!(diagnostics.iter().all(|entry| entry["code"] != "SES-L0301"));
}

#[test]
fn package_lint_analyzes_linked_modules_in_source_order() {
    let fixture = Fixture::new();
    fixture.write(
        "seseragi.toml",
        "[package]\nname = \"fixture/lint\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n\n[exports]\n\".\" = \"main\"\n",
    );
    fixture.write(
        "src/main.ssrg",
        "import { answer } from \"./util\"\n\npub fn main -> Int = {\n  let unusedMain = 1\n  answer\n}\n",
    );
    fixture.write(
        "src/util.ssrg",
        "pub let answer: Int = {\n  let unusedUtil = 2\n  42\n}\n",
    );
    let output = fixture.run(&["--diagnostic-format", "json"], &fixture.root);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    let documents = value["diagnostics"].as_array().unwrap();
    assert_eq!(documents.len(), 2);
    assert!(documents[0]["path"]
        .as_str()
        .unwrap()
        .ends_with("src/main.ssrg"));
    assert!(documents[1]["path"]
        .as_str()
        .unwrap()
        .ends_with("src/util.ssrg"));
    assert_eq!(
        documents[0]["diagnostics"]["diagnostics"][0]["code"],
        "SES-L0301"
    );
    assert_eq!(
        documents[1]["diagnostics"]["diagnostics"][0]["code"],
        "SES-L0301"
    );

    fixture.write("src/main.ssrg", "pub let result: Int =\n");
    let broken = fixture.run(&["--diagnostic-format", "json"], &fixture.root);
    assert_eq!(broken.status.code(), Some(2));
    let value: serde_json::Value = serde_json::from_slice(&broken.stderr).unwrap();
    assert!(value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|document| {
            document["diagnostics"]["diagnostics"]
                .as_array()
                .is_some_and(|entries| entries.iter().any(|entry| entry["severity"] == "Error"))
        }));
}

#[test]
fn dependency_is_used_for_analysis_but_not_linted() {
    let fixture = Fixture::new();
    fixture.write(
        "seseragi.toml",
        "[package]\nname = \"fixture/lint-root\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n\n[dependencies]\ndomain = { package = \"fixture/lint-domain\", path = \"vendor/domain\" }\n",
    );
    fixture.write(
        "src/main.ssrg",
        "import { answer } from \"domain\"\n\npub let result: Int = answer\n",
    );
    fixture.write(
        "vendor/domain/seseragi.toml",
        "[package]\nname = \"fixture/lint-domain\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n\n[exports]\n\".\" = \"lib\"\n",
    );
    let dependency = "import * as signals from \"std/signal\"\npub let answer: Int = {\n  let unusedDependency = 1\n  42\n}\npub fn snapshot source: signals.MutableSignal<Int> -> Task<Int> = signals.read source\n";
    fixture.write("vendor/domain/src/lib.ssrg", dependency);
    let output = fixture.run(&["--diagnostic-format", "json"], &fixture.root);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    let documents = value["diagnostics"].as_array().unwrap();
    assert_eq!(documents.len(), 1);
    assert!(documents[0]["path"]
        .as_str()
        .unwrap()
        .ends_with("src/main.ssrg"));
    assert_eq!(
        documents[0]["diagnostics"]["diagnostics"],
        serde_json::json!([])
    );

    fixture.write(
        "vendor/domain/src/lib.ssrg",
        "pub let answer: Int = missing\n",
    );
    let broken = fixture.run(&["--diagnostic-format", "json"], &fixture.root);
    assert_eq!(broken.status.code(), Some(2));
    let value: serde_json::Value = serde_json::from_slice(&broken.stderr).unwrap();
    let documents = value["diagnostics"].as_array().unwrap();
    assert!(documents.iter().any(|document| {
        document["path"]
            .as_str()
            .is_some_and(|path| path.ends_with("vendor/domain/src/lib.ssrg"))
            && document["diagnostics"]["diagnostics"]
                .as_array()
                .is_some_and(|entries| entries.iter().any(|entry| entry["severity"] == "Error"))
    }));
}

#[test]
fn package_readonly_signal_fact_belongs_to_the_implementation_module() {
    let fixture = Fixture::new();
    fixture.write(
        "seseragi.toml",
        "[package]\nname = \"fixture/lint-signals\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n",
    );
    fixture.write("src/main.ssrg", "import * as signals from \"std/signal\"\nimport { snapshot } from \"./util\"\npub fn forward source: signals.MutableSignal<Int> -> Task<Int> = snapshot source\n");
    fixture.write("src/util.ssrg", "import * as signals from \"std/signal\"\npub fn snapshot source: signals.MutableSignal<Int> -> Task<Int> = signals.read source\n");
    let output = fixture.run(&["--diagnostic-format", "json"], &fixture.root);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let wire: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    let documents = wire["diagnostics"].as_array().unwrap();
    assert_eq!(documents.len(), 2);
    assert!(documents[0]["path"]
        .as_str()
        .unwrap()
        .ends_with("src/main.ssrg"));
    assert!(documents[0]["diagnostics"]["diagnostics"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(documents[1]["path"]
        .as_str()
        .unwrap()
        .ends_with("src/util.ssrg"));
    let facts = documents[1]["diagnostics"]["diagnostics"]
        .as_array()
        .unwrap();
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0]["code"], "SES-L0307");
    assert_eq!(facts[0]["lint"]["confidence"], "proven");
}

#[test]
fn malformed_expression_never_passes_cli_lint_or_reaches_runtime() {
    let fixture = Fixture::new();
    let source = "pub fn same value: Int -> Int = (fn inputValue: Int => inputValue) value\npub effect fn main -> Unit with Console fails ConsoleError = println $ show (same 7)\n";
    let path = fixture.write("malformed.ssrg", source);
    let lint = fixture.run(&["--diagnostic-format", "json"], &path);
    assert_eq!(lint.status.code(), Some(2));
    let diagnostic: serde_json::Value = serde_json::from_slice(&lint.stderr).unwrap();
    assert!(diagnostic["diagnostics"][0]["diagnostics"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["code"] == "SES-P0001"));
    let run = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&run.stderr).contains("SES-P0001"));
    assert!(!String::from_utf8_lossy(&run.stderr).contains("runtime-defect"));
}

#[test]
fn explains_only_the_selected_saved_local_literal_conflict() {
    let fixture = Fixture::new();
    let source = "fn broken -> Int = {\n  let label: String = 42\n  0\n}\n";
    let path = fixture.write("broken.ssrg", source);
    let json = fixture.run(&["--diagnostic-format", "json"], &path);
    let value: serde_json::Value = serde_json::from_slice(&json.stderr).unwrap();
    let diagnostic = &value["diagnostics"][0]["diagnostics"]["diagnostics"][0];
    assert_eq!(diagnostic["id"], "d1");
    assert!(diagnostic["typeDifference"].get("localLiteral").is_none());
    let output = fixture.run(&["--explain", "d1"], &path);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        output.stderr,
        fixture.run(&["--explain", "d1"], &path).stderr
    );
    let text = String::from_utf8(output.stderr).unwrap();
    let default = fixture.run(&[], &path);
    assert!(text.starts_with(std::str::from_utf8(&default.stderr).unwrap()));
    assert!(text.ends_with("  d1.1 [34..40) annotation: [] -> String\n  d1.2 [43..45) literal: [] -> Int\n  d1.3 [43..45) conflict(d1.1, d1.2): [String, Int] -> <unknown>\n"), "{text}");
    for (args, reason) in [
        (vec!["--explain", "d2"], "unknown diagnostic ID"),
        (
            vec!["--explain", "d1", "--explain", "d2"],
            "only be specified once",
        ),
        (
            vec!["--explain", "d1", "--diagnostic-format", "json"],
            "requires text",
        ),
    ] {
        let output = fixture.run(&args, &path);
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8(output.stderr).unwrap().contains(reason));
    }
    fixture.write("broken.ssrg", "let broken = missing\n");
    let output = fixture.run(&["--explain", "d1"], &path);
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.contains("no saved inference explanation"), "{text}");
    assert!(!text.contains("conflict("));
}

#[test]
fn explain_rejects_a_diagnostic_id_shared_by_two_modules() {
    let fixture = Fixture::new();
    fixture.write(
        "seseragi.toml",
        "[package]\nname = \"fixture/lint\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n\n[exports]\n\".\" = \"main\"\n",
    );
    let source = "fn broken -> Int = {\n  let label: String = 42\n  0\n}\n";
    fixture.write("src/main.ssrg", source);
    fixture.write("src/util.ssrg", source);
    let output = fixture.run(&["--explain", "d1"], &fixture.root);
    let text = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        text.contains("ambiguous diagnostic ID `d1` across files"),
        "{text}"
    );
    assert!(!text.contains("conflict("));
}

/// The explanation lines of the first diagnostic of `source`.
fn explanation(source: &str) -> String {
    let fixture = Fixture::new();
    let path = fixture.write("explained.ssrg", source);
    let output = fixture.run(&["--explain", "d1"], &path);
    assert_eq!(output.status.code(), Some(2));
    let text = String::from_utf8(output.stderr).unwrap();
    let (_, explained) = text
        .split_once("UTF-8 bytes)\n")
        .unwrap_or_else(|| panic!("no explanation for {source}: {text}"));
    explained.to_owned()
}

/// Each constraint is its source text, rule and type, in source order.
/// `expected_first` says whether the first one is the expected side.
fn assert_explains(source: &str, constraints: [(&str, &str, &str); 2], expected_first: bool) {
    let mut from = 0;
    let mut lines = String::new();
    let mut ranges = Vec::new();
    for (index, (text, rule, type_name)) in constraints.iter().enumerate() {
        let start = from + source[from..].find(text).unwrap();
        from = start + text.len();
        ranges.push(format!("[{start}..{from})"));
        lines.push_str(&format!(
            "  d1.{} [{start}..{from}) {rule}: [] -> {type_name}\n",
            index + 1
        ));
    }
    let (expected, actual) = if expected_first { (0, 1) } else { (1, 0) };
    lines.push_str(&format!(
        "  d1.3 {} conflict(d1.{}, d1.{}): [{}, {}] -> <unknown>\n",
        ranges[actual],
        expected + 1,
        actual + 1,
        constraints[expected].2,
        constraints[actual].2,
    ));
    assert_eq!(explanation(source), lines, "{source}");
}

#[test]
fn explains_application_argument_conflicts() {
    assert_explains(
        "let total = add 1 \"two\"\nfn add x: Int -> y: Int -> Int = x + y\n",
        [
            ("add", "parameter 2", "Int"),
            ("\"two\"", "argument 2", "String"),
        ],
        true,
    );
}

#[test]
fn explains_operator_operand_conflicts() {
    for (expression, constraints, expected_first) in [
        (
            "1 == \"one\"",
            [("1", "operand", "Int"), ("\"one\"", "operand", "String")],
            true,
        ),
        (
            "True && 1",
            [("&&", "operator", "Bool"), ("1", "operand", "Int")],
            true,
        ),
        (
            "1 || True",
            [("1", "operand", "Int"), ("||", "operator", "Bool")],
            false,
        ),
        (
            "!1",
            [("!", "operator", "Bool"), ("1", "operand", "Int")],
            true,
        ),
        (
            "-\"one\"",
            [
                ("-", "operator", "Int or Float"),
                ("\"one\"", "operand", "String"),
            ],
            true,
        ),
        (
            "Just 1 ?? \"one\"",
            [
                ("Just 1", "operand element", "Int"),
                ("\"one\"", "operand", "String"),
            ],
            true,
        ),
    ] {
        assert_explains(
            &format!("let value = {expression}\n"),
            constraints,
            expected_first,
        );
    }
}

#[test]
fn explains_function_result_conflicts() {
    assert_explains(
        "fn label value: String -> Int = value\n",
        [("Int", "annotation", "Int"), ("value", "body", "String")],
        true,
    );
    assert_explains(
        "fn outer -> Int = {\n  fn label value: String -> Bool = value\n  0\n}\n",
        [("Bool", "annotation", "Bool"), ("value", "body", "String")],
        true,
    );
}

#[test]
fn explanations_name_type_variables_in_source_order() {
    assert_explains(
        "fn swap<Left, Right> left: Left -> right: Right -> Maybe<Right> = left\n",
        [
            ("Maybe<Right>", "annotation", "Maybe<a>"),
            ("left", "body", "b"),
        ],
        true,
    );
}

#[test]
fn explains_effect_success_conflicts() {
    assert_explains(
        "effect fn load -> Int = {\n  succeed \"one\"\n}\n",
        [
            ("Int", "annotation", "Int"),
            ("succeed \"one\"", "success", "String"),
        ],
        true,
    );
}

#[test]
fn explanations_keep_type_variables_of_the_same_name_apart() {
    for parameter in ["T", "U"] {
        assert_steps(
            &format!(
                "fn use<T> v: T -> Int = size v\nfn size<{parameter}> x: Maybe<{parameter}> -> Int = 0\n"
            ),
            &[
                "d1.1 `size` instantiate size: [Maybe<a> -> Int] -> Maybe<b> -> Int",
                "d1.2 `size` parameter 1: [] -> Maybe<b>",
                "d1.3 `v` argument 1: [] -> c",
                "d1.4 `size` generalize size: [] -> Maybe<a> -> Int",
                "d1.5 `v` conflict(d1.2, d1.3): [Maybe<b>, c] -> <unknown>",
            ],
        );
    }
    // The open `A` of `Nothing` is not the declared `A`.
    assert_explains(
        "fn none<A> x: A -> Array<A> = Nothing\n",
        [
            ("Array<A>", "annotation", "Array<a>"),
            ("Nothing", "body", "Maybe<b>"),
        ],
        true,
    );
    // An earlier argument fixes `T` of `same` to the caller's `T`.
    assert_steps(
        "fn use<T> v: T -> w: Maybe<T> -> Int = same v w\nfn same<T> x: T -> y: T -> Int = 0\n",
        &[
            "d1.1 `same` instantiate same: [a -> a -> Int] -> b -> b -> Int",
            "d1.2 `same` parameter 2: [] -> b",
            "d1.3 `v` argument 1: [] -> b",
            "d1.4 `w` argument 2: [] -> Maybe<b>",
            "d1.5 `same` generalize same: [] -> a -> a -> Int",
            "d1.6 `w` conflict(d1.2, d1.4): [b, Maybe<b>] -> <unknown>",
        ],
    );
    // One parameter of `pick` is fixed and the other one is open.
    assert_steps(
        "fn use<T> v: T -> w: T -> Int = pick v w\nfn pick<U, T> x: U -> y: Either<U, T> -> Int = 0\n",
        &[
            "d1.1 `pick` instantiate pick: [a -> Either<a, b> -> Int] -> c -> Either<c, d> -> Int",
            "d1.2 `pick` parameter 2: [] -> Either<c, d>",
            "d1.3 `v` argument 1: [] -> c",
            "d1.4 `w` argument 2: [] -> c",
            "d1.5 `pick` generalize pick: [] -> a -> Either<a, b> -> Int",
            "d1.6 `w` conflict(d1.2, d1.4): [Either<c, d>, c] -> <unknown>",
        ],
    );
}

#[test]
fn explains_an_assignment_to_a_value_that_is_not_a_signal() {
    assert_eq!(
        explanation("effect fn main = do {\n  let n = 1\n  n := 2\n}\n"),
        concat!(
            "  d1.1 [36..37) operand: [] -> Int\n",
            "  d1.2 [38..40) operator: [] -> MutableSignal<<unknown>>\n",
            "  d1.3 [36..37) conflict(d1.2, d1.1): [MutableSignal<<unknown>>, Int] -> <unknown>\n",
        )
    );
}

#[test]
fn explains_binding_conflicts_of_any_value() {
    for source in [
        "fn size text: String -> Int = 1\n\nfn f x: Int -> Int = {\n  let y: Bool = size \"a\"\n  x\n}\n",
        "fn size text: String -> Int = 1\n\nlet y: Bool = size \"a\"\n",
    ] {
        assert_explains(
            source,
            [
                ("Bool", "annotation", "Bool"),
                ("size \"a\"", "value", "Int"),
            ],
            true,
        );
    }
}

#[test]
fn explains_lambda_body_conflicts() {
    for (source, annotation) in [
        ("fn f -> Int -> String = \\x -> x + 1\n", "Int -> String"),
        ("let f: Int -> String = \\x -> x + 1\n", "Int -> String"),
        (
            "fn f -> Int -> Int -> String = \\y -> \\x -> x + 1\n",
            "Int -> Int -> String",
        ),
        (
            "fn g n: Int -> Int = {\n  let f: Int -> String = \\x -> x + 1\n  n\n}\n",
            "Int -> String",
        ),
        (
            "fn g n: Int -> Int = {\n  fn f -> Int -> String = \\x -> x + 1\n  n\n}\n",
            "Int -> String",
        ),
    ] {
        assert_explains(
            source,
            [
                (annotation, "annotation result", "String"),
                ("x + 1", "body", "Int"),
            ],
            true,
        );
    }
    assert_explains(
        "fn text -> String = apply (\\x -> x + 1)\n\nfn apply f: (Int -> String) -> String = f 1\n",
        [
            ("apply", "parameter 1 result", "String"),
            ("x + 1", "body", "Int"),
        ],
        true,
    );
}

#[test]
fn explains_mismatches_inside_other_values() {
    assert_steps(
        "let fs: Array<Int -> String> = [\\x -> \"a\", \\x -> x + 1]\n",
        &[
            "d1.1 `Array<Int -> String>` annotation element result: [] -> String",
            "d1.2 `x + 1` body: [] -> Int",
            "d1.3 `x + 1` conflict(d1.1, d1.2): [String, Int] -> <unknown>",
        ],
    );
    assert_steps(
        "let fs: Array<List<Int -> String>> = [`[\\x -> x + 1]]\n",
        &[
            "d1.1 `Array<List<Int -> String>>` annotation element element result: [] -> String",
            "d1.2 `x + 1` body: [] -> Int",
            "d1.3 `x + 1` conflict(d1.1, d1.2): [String, Int] -> <unknown>",
        ],
    );
    assert_steps(
        "fn use fs: Array<Int -> String> -> Int = 1\nlet r = use [\\x -> x + 1]\n",
        &[
            "d1.1 `use` parameter 1 element result: [] -> String",
            "d1.2 `x + 1` body: [] -> Int",
            "d1.3 `x + 1` conflict(d1.1, d1.2): [String, Int] -> <unknown>",
        ],
    );
    assert_steps(
        "let p: (Int, Int -> String) = (1, \\x -> x + 1)\n",
        &[
            "d1.1 `(Int, Int -> String)` annotation item 2 result: [] -> String",
            "d1.2 `x + 1` body: [] -> Int",
            "d1.3 `x + 1` conflict(d1.1, d1.2): [String, Int] -> <unknown>",
        ],
    );
    assert_steps(
        "let p: (Array<Int>, Int) = ([\"a\"], 1)\n",
        &[
            "d1.1 `(Array<Int>, Int)` annotation item 1 element: [] -> Int",
            "d1.2 `\"a\"` element: [] -> String",
            "d1.3 `\"a\"` conflict(d1.1, d1.2): [Int, String] -> <unknown>",
        ],
    );
    assert_steps(
        "let p: { f: Int -> String } = { f: \\x -> x + 1 }\n",
        &[
            "d1.1 `{ f: Int -> String }` annotation field f result: [] -> String",
            "d1.2 `x + 1` body: [] -> Int",
            "d1.3 `x + 1` conflict(d1.1, d1.2): [String, Int] -> <unknown>",
        ],
    );
    assert_steps(
        "struct S { f: Int -> String }\nlet s = S { f: \\x -> x + 1 }\n",
        &[
            "d1.1 `S` field f result: [] -> String",
            "d1.2 `x + 1` body: [] -> Int",
            "d1.3 `x + 1` conflict(d1.1, d1.2): [String, Int] -> <unknown>",
        ],
    );
    assert_steps(
        "struct S { f: Array<Int> }\nlet s = S { f: [\"a\"] }\n",
        &[
            "d1.1 `S` field f element: [] -> Int",
            "d1.2 `\"a\"` element: [] -> String",
            "d1.3 `\"a\"` conflict(d1.1, d1.2): [Int, String] -> <unknown>",
        ],
    );
}

#[test]
fn explains_lambda_parameter_index_and_range_conflicts() {
    assert_steps(
        "let f: Int -> Int = \\x: String -> 1\n",
        &[
            "d1.1 `Int -> Int` annotation parameter: [] -> Int",
            "d1.2 `String` annotation: [] -> String",
            "d1.3 `String` conflict(d1.1, d1.2): [Int, String] -> <unknown>",
        ],
    );
    assert_steps(
        "let r = 1..\"a\"\n",
        &[
            "d1.1 `..` operator: [] -> Int",
            "d1.2 `\"a\"` operand: [] -> String",
            "d1.3 `\"a\"` conflict(d1.1, d1.2): [Int, String] -> <unknown>",
        ],
    );
    assert_steps(
        "fn at values: Array<Int> -> Maybe<Int> = values[\"x\"]\n",
        &[
            "d1.1 `values[\"x\"]` array index: [] -> Int",
            "d1.2 `\"x\"` index: [] -> String",
            "d1.3 `\"x\"` conflict(d1.1, d1.2): [Int, String] -> <unknown>",
        ],
    );
}

#[test]
fn explains_pattern_conflicts() {
    for (value, pattern, rule, expected, actual) in [
        ("1 + 2", "\"a\"", "scrutinee", "Int", "String"),
        ("1 + 2", "Just x", "scrutinee", "Int", "Maybe<a>"),
        (
            "1 + 2",
            "(a, b)",
            "scrutinee",
            "Int",
            "(<unknown>, <unknown>)",
        ),
        ("1 + 2", "`[x]", "scrutinee", "Int", "List<<unknown>>"),
        (
            "1 + 2",
            "{ name }",
            "scrutinee",
            "Int",
            "{ name: <unknown> }",
        ),
        ("Just 7", "Just \"a\"", "scrutinee part", "Int", "String"),
    ] {
        let source = format!("fn f -> Int = match {value} {{\n  {pattern} -> 1\n  _ -> 0\n}}\n");
        let mismatched = pattern.strip_prefix("Just \"").map_or(pattern, |_| "\"a\"");
        assert_explains(
            &source,
            [(value, rule, expected), (mismatched, "pattern", actual)],
            true,
        );
    }
    for (source, value) in [
        ("fn f -> Int = {\n  let (a, b) = 1 + 2\n  1\n}\n", "1 + 2"),
        ("fn f -> Array<Int> = [1 | (a, b) <- [7, 8]]\n", "[7, 8]"),
    ] {
        assert_explains(
            source,
            [
                ("(a, b)", "pattern", "(<unknown>, <unknown>)"),
                (value, "value", "Int"),
            ],
            false,
        );
    }
}

#[test]
fn explains_condition_and_branch_conflicts() {
    for (source, constraints) in [
        (
            "fn f n: Int -> Int = if n * 1 then 1 else 2\n",
            [("if", "if", "Bool"), ("n * 1", "condition", "Int")],
        ),
        (
            "fn f b: Bool -> Int = if b then 1 else \"a\"\n",
            [
                ("1", "then branch", "Int"),
                ("\"a\"", "else branch", "String"),
            ],
        ),
        (
            "fn f n: Int -> Int = match n {\n  0 -> 7\n  _ -> \"a\"\n}\n",
            [("7", "branch", "Int"), ("\"a\"", "branch", "String")],
        ),
    ] {
        assert_explains(source, constraints, true);
    }
    for source in [
        "fn f n: Int -> Int = match n {\n  m when m + 1 -> 1\n  _ -> 0\n}\n",
        "fn f -> Array<Int> = [m | m <- [1, 2], m + 1]\n",
    ] {
        let start = source.find("m + 1").unwrap();
        let end = start + "m + 1".len();
        assert_eq!(
            explanation(source),
            format!(
                "  d1.1 [{start}..{end}) guard: [] -> Bool\n  d1.2 [{start}..{end}) condition: [] -> Int\n  d1.3 [{start}..{end}) conflict(d1.1, d1.2): [Bool, Int] -> <unknown>\n"
            )
        );
    }
}

#[test]
fn explains_element_and_field_conflicts() {
    for (source, constraints) in [
        (
            "let xs = [1, \"a\"]\n",
            [("1", "element 1", "Int"), ("\"a\"", "element", "String")],
        ),
        (
            "let xs: List<Int> = `[1, \"a\"]\n",
            [
                ("List<Int>", "annotation element", "Int"),
                ("\"a\"", "element", "String"),
            ],
        ),
        (
            "let xs: Array<String> = [x + 1 | x <- [1, 2]]\n",
            [
                ("Array<String>", "annotation element", "String"),
                ("x + 1", "element", "Int"),
            ],
        ),
        (
            "let t = total [1, \"a\"]\n\nfn total xs: Array<Int> -> Int = 1\n",
            [
                ("total", "parameter 1 element", "Int"),
                ("\"a\"", "element", "String"),
            ],
        ),
        (
            "let p = P { name: 1 }\n\nstruct P { name: String }\n",
            [("P", "field name", "String"), ("1", "value", "Int")],
        ),
    ] {
        assert_explains(source, constraints, true);
    }

    let text = explanation(
        "struct P { name: String }\nstruct Q { name: String }\n\nfn f q: Q -> P = P { ...q, name: \"a\" }\n",
    );
    assert!(text.contains(") struct: [] -> P\n"), "{text}");
    assert!(text.contains(") spread: [] -> Q\n"), "{text}");
}

/// Asserts every line of the explanation of `d1`, with each span as its text.
fn assert_steps(source: &str, expected: &[&str]) {
    let text = explanation(source);
    let lines = text
        .lines()
        .map(|line| {
            let (id, rest) = line.trim().split_once(" [").unwrap();
            let (span, rest) = rest.split_once(") ").unwrap();
            let (start, end) = span.split_once("..").unwrap();
            let place = &source[start.parse().unwrap()..end.parse().unwrap()];
            format!("{id} `{place}` {rest}")
        })
        .collect::<Vec<_>>();
    assert_eq!(lines, expected, "{source}");
}

#[test]
fn explains_the_use_of_a_generic_function() {
    assert_steps(
        "fn pair<A> x: A -> y: A -> A = x\n\nlet p = pair 1 \"a\"\n",
        &[
            "d1.1 `pair` generalize pair: [] -> a -> a -> a",
            "d1.2 `pair` instantiate pair: [a -> a -> a] -> Int -> Int -> Int",
            "d1.3 `pair` parameter 2: [] -> Int",
            "d1.4 `1` argument 1: [] -> Int",
            "d1.5 `\"a\"` argument 2: [] -> String",
            "d1.6 `\"a\"` conflict(d1.3, d1.5): [Int, String] -> <unknown>",
        ],
    );
    // The annotation of `p` decides the type, and `"b"` does not fit it either.
    assert_steps(
        "fn pair<A> x: A -> y: A -> A = x\n\nlet p: Int = pair \"a\" \"b\"\n",
        &[
            "d1.1 `pair` generalize pair: [] -> a -> a -> a",
            "d1.2 `pair` instantiate pair: [a -> a -> a] -> Int -> Int -> Int",
            "d1.3 `pair` parameter 1: [] -> Int",
            "d1.4 `\"a\"` argument 1: [] -> String",
            "d1.5 `\"a\"` conflict(d1.3, d1.4): [Int, String] -> <unknown>",
        ],
    );
    // The caller's `A` is not the `A` of `pair`, which its type argument fixes.
    assert_steps(
        "fn pair<A> x: A -> y: A -> A = x\n\nfn twice<A> v: A -> A = pair<A> v 1\n",
        &[
            "d1.1 `pair` generalize pair: [] -> a -> a -> a",
            "d1.2 `pair<A>` instantiate pair: [a -> a -> a] -> b -> b -> b",
            "d1.3 `pair<A>` parameter 2: [] -> b",
            "d1.4 `1` argument 2: [] -> Int",
            "d1.5 `1` conflict(d1.3, d1.4): [b, Int] -> <unknown>",
        ],
    );
}

#[test]
fn explains_the_use_of_a_generalized_local_let() {
    assert_steps(
        "fn main -> Int = {\n  let keep = \\x -> \\y -> if True then x else y\n  let r = keep 1 \"a\"\n  1\n}\n",
        &[
            "d1.1 `keep` generalize keep: [] -> a -> a -> a",
            "d1.2 `keep` instantiate keep: [a -> a -> a] -> Int -> Int -> Int",
            "d1.3 `keep` parameter 2: [] -> Int",
            "d1.4 `1` argument 1: [] -> Int",
            "d1.5 `\"a\"` argument 2: [] -> String",
            "d1.6 `\"a\"` conflict(d1.3, d1.5): [Int, String] -> <unknown>",
        ],
    );
}

#[test]
fn explains_a_mismatch_inside_an_argument_of_a_generic_function() {
    assert_steps(
        "let r: Array<String> = map (\\x -> x + 1) [1, 2]\n",
        &[
            "d1.1 `map` instantiate map: [(a -> b) -> c<a> -> c<b>] -> (Int -> String) -> Array<Int> -> Array<String>",
            "d1.2 `map` parameter 1 result: [] -> String",
            "d1.3 `x + 1` body: [] -> Int",
            "d1.4 `[1, 2]` argument 2: [] -> Array<Int>",
            "d1.5 `x + 1` conflict(d1.2, d1.3): [String, Int] -> <unknown>",
        ],
    );
    assert_steps(
        "fn first<A> x: A -> xs: Array<A> -> A = x\n\nlet r = first 1 [\"a\"]\n",
        &[
            "d1.1 `first` generalize first: [] -> a -> Array<a> -> a",
            "d1.2 `first` instantiate first: [a -> Array<a> -> a] -> Int -> Array<Int> -> Int",
            "d1.3 `first` parameter 2 element: [] -> Int",
            "d1.4 `1` argument 1: [] -> Int",
            "d1.5 `\"a\"` element: [] -> String",
            "d1.6 `\"a\"` conflict(d1.3, d1.5): [Int, String] -> <unknown>",
        ],
    );
}

#[test]
fn explains_an_operator_with_its_operands_in_source_order() {
    assert_steps(
        "let r = Just 1 >>= 3\n",
        &[
            "d1.1 `Just 1` argument 1: [] -> Maybe<Int>",
            "d1.2 `>>=` instantiate >>=: [a<b> -> (b -> a<c>) -> a<c>] -> Maybe<Int> -> (Int -> Maybe<d>) -> Maybe<d>",
            "d1.3 `>>=` parameter 2: [] -> Int -> Maybe<d>",
            "d1.4 `3` argument 2: [] -> Int",
            "d1.5 `3` conflict(d1.3, d1.4): [Int -> Maybe<d>, Int] -> <unknown>",
        ],
    );
    // An element inside the right operand.
    assert_steps(
        "let r: Array<Int> = [1] >>= \\x -> [\"a\"]\n",
        &[
            "d1.1 `[1]` argument 1: [] -> Array<Int>",
            "d1.2 `>>=` instantiate >>=: [a<b> -> (b -> a<c>) -> a<c>] -> Array<Int> -> (Int -> Array<Int>) -> Array<Int>",
            "d1.3 `>>=` parameter 2 element: [] -> Int",
            "d1.4 `\"a\"` element: [] -> String",
            "d1.5 `\"a\"` conflict(d1.3, d1.4): [Int, String] -> <unknown>",
        ],
    );
}

#[test]
fn explains_a_generic_value_that_does_not_fit() {
    assert_steps(
        "fn id<A> x: A -> A = x\n\nlet f: Int -> String = id\n",
        &[
            "d1.1 `id` generalize id: [] -> a -> a",
            "d1.2 `Int -> String` annotation: [] -> Int -> String",
            "d1.3 `id` instantiate id: [a -> a] -> Int -> Int",
            "d1.4 `id` value: [] -> Int -> Int",
            "d1.5 `id` conflict(d1.2, d1.4): [Int -> String, Int -> Int] -> <unknown>",
        ],
    );
    // A local `let`, the body of a function and an argument work the same way.
    assert_steps(
        "fn g -> Int = {\n  let same = \\x -> x\n  let f: Int -> String = same\n  1\n}\n",
        &[
            "d1.1 `same` generalize same: [] -> a -> a",
            "d1.2 `Int -> String` annotation: [] -> Int -> String",
            "d1.3 `same` instantiate same: [a -> a] -> Int -> Int",
            "d1.4 `same` value: [] -> Int -> Int",
            "d1.5 `same` conflict(d1.2, d1.4): [Int -> String, Int -> Int] -> <unknown>",
        ],
    );
    assert_steps(
        "fn id<A> x: A -> A = x\n\nfn use f: (Int -> String) -> Int = 1\nlet r = use id\n",
        &[
            "d1.1 `id` generalize id: [] -> a -> a",
            "d1.2 `use` parameter 1: [] -> Int -> String",
            "d1.3 `id` instantiate id: [a -> a] -> Int -> Int",
            "d1.4 `id` argument 1: [] -> Int -> Int",
            "d1.5 `id` conflict(d1.2, d1.4): [Int -> String, Int -> Int] -> <unknown>",
        ],
    );
}

#[test]
fn explains_an_element_of_a_nested_collection() {
    assert_steps(
        "let r = [[1], [\"a\"]]\n",
        &[
            "d1.1 `[1]` element 1 element: [] -> Int",
            "d1.2 `\"a\"` element: [] -> String",
            "d1.3 `\"a\"` conflict(d1.1, d1.2): [Int, String] -> <unknown>",
        ],
    );
    assert_steps(
        "let r = [[1, \"a\"], [2]]\n",
        &[
            "d1.1 `1` element 1: [] -> Int",
            "d1.2 `\"a\"` element: [] -> String",
            "d1.3 `\"a\"` conflict(d1.1, d1.2): [Int, String] -> <unknown>",
        ],
    );
    assert_steps(
        "let r: Array<Array<Int>> = [[1], [\"a\"]]\n",
        &[
            "d1.1 `Array<Array<Int>>` annotation element element: [] -> Int",
            "d1.2 `\"a\"` element: [] -> String",
            "d1.3 `\"a\"` conflict(d1.1, d1.2): [Int, String] -> <unknown>",
        ],
    );
}

#[test]
fn explains_the_field_that_fixed_a_generic_struct() {
    assert_steps(
        "struct Box<A> { value: A, other: A }\n\nlet b = Box { value: 1, other: \"a\" }\n",
        &[
            "d1.1 `Box` instantiate Box: [Box<a>] -> Box<Int>",
            "d1.2 `Box` field other: [] -> Int",
            "d1.3 `1` value: [] -> Int",
            "d1.4 `\"a\"` value: [] -> String",
            "d1.5 `\"a\"` conflict(d1.2, d1.4): [Int, String] -> <unknown>",
        ],
    );
}

#[test]
fn a_literal_has_the_same_rule_in_a_top_level_let() {
    assert_explains(
        "let y: String = 42\n",
        [("String", "annotation", "String"), ("42", "literal", "Int")],
        true,
    );
}

/// Asserts the lines of the explanation of `d1`, without the spans. Each line
/// of `expected` may stand for a longer one that starts with it.
fn assert_searches(source: &str, expected: &[&str]) {
    let text = explanation(source);
    let lines = text
        .lines()
        .map(|line| line.split_once(") ").map_or(line, |(_, rest)| rest))
        .collect::<Vec<_>>();
    assert_eq!(lines.len(), expected.len(), "{text}");
    for (line, expected) in lines.iter().zip(expected) {
        assert!(line.starts_with(expected), "{expected}: {text}");
    }
}

#[test]
fn explains_an_operator_without_an_instance() {
    let text = explanation("let x = 1 + \"a\"\n");
    for line in [
        "  d1.1 [10..11) constraint: [Int, String] -> Add<Int, String, <unknown>>\n",
        ") candidate Add<Int, Int, Int>: [Int, String] -> rejected, argument 2 must be Int, got String\n",
        ") candidate Add<String, String, String>: [Int, String] -> rejected, argument 1 must be String, got Int\n",
        ") no instance(d1.1): [Add<Int, String, <unknown>>] -> <unknown>\n",
    ] {
        assert!(text.contains(line), "{line}: {text}");
    }
}

#[test]
fn explains_the_instances_that_the_module_declares() {
    let render = "\
trait Render<A> { fn render value: A -> String }
instance Render<Int> { fn render value: Int -> String = \"i\" }
";
    let maybe = "instance<A> Render<Maybe<A>> where Render<A> { fn render value: Maybe<A> -> String = \"m\" }\n";
    // Source order: the candidate below the use comes after the constraint.
    assert_searches(
        &format!("{render}let x = render (Just \"a\")\n{maybe}"),
        &[
            "candidate Render<Int>: [Maybe<String>] -> rejected, argument 1 must be Int, got Maybe<String>",
            "constraint: [Maybe<String>] -> Render<Maybe<String>>",
            "candidate Render<Maybe<a>>: [Maybe<String>] -> rejected, requires Render<String>, which has no instance",
            "no instance(d1.2): [Render<Maybe<String>>] -> <unknown>",
        ],
    );
}

#[test]
fn explains_a_derived_instance_and_counts_unrelated_standard_ones() {
    assert_searches(
        "struct Plain { value: Int }\ntype Tree<A> deriving Show = | Leaf A\nfn f value: Plain -> String = show (Leaf value)\n",
        &[
            "candidate Show<Tree<a>>: [Tree<Plain>] -> rejected, requires Show<Plain>, which has no instance",
            "constraint: [Tree<Plain>] -> Show<Tree<Plain>>",
            "",
            "no instance(d1.2): [Show<Tree<Plain>>] -> <unknown>",
        ],
    );
}

#[test]
fn explains_the_constraints_that_a_where_gives() {
    // `Show<A>` holds, so the pair lacks only `Show<B>`.
    assert_searches(
        "type Pair<A, B> deriving Show = | Pair (A, B)\nfn f<A, B> x: A -> y: B -> String where Show<A> = show (Pair (x, y))\n",
        &[
            "candidate Show<Pair<c, d>>: [Pair<a, b>] -> rejected, requires Show<b>, which has no instance",
            "constraint: [Pair<a, b>] -> Show<Pair<a, b>>",
            "candidate where Show<a>: [Pair<a, b>] -> rejected, argument 1 must be a, got Pair<a, b>",
            "",
            "no instance(d1.2): [Show<Pair<a, b>>] -> <unknown>",
        ],
    );
}

#[test]
fn a_syntax_error_comes_before_an_error_about_an_import() {
    let fixture = Fixture::new();
    fixture.write(
        "seseragi.toml",
        "[package]\nname = \"fixture/syntax-first\"\nversion = \"0.1.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n\n[exports]\n\".\" = \"main\"\n",
    );
    // A missing file, a module that imports itself, and an undeclared package.
    for specifier in ["./none", "./main", "undeclared"] {
        fixture.write(
            "src/main.ssrg",
            &format!("import {{ a }} from \"{specifier}\"\nlet v =\n"),
        );
        let output = fixture.run(&[], &fixture.root);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{specifier}: {stderr}");
        assert!(stderr.contains("SES-P0001"), "{specifier}: {stderr}");
    }
}

/// The exit code and the (path, codes) of every file with a diagnostic.
fn linted(
    fixture: &Fixture,
    path: &str,
    options: &[&str],
) -> (Option<i32>, Vec<(String, Vec<String>)>) {
    let mut arguments = vec!["--diagnostic-format", "json"];
    arguments.extend(options);
    let output = fixture.run(&arguments, &fixture.root.join(path));
    let value: serde_json::Value = serde_json::from_slice(&output.stderr)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)));
    let found = value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|document| {
            let codes = document["diagnostics"]["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .map(|entry| entry["code"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>();
            let path = Path::new(document["path"].as_str().unwrap());
            let mut names = path.iter().rev().take(2).collect::<Vec<_>>();
            names.reverse();
            let name = names.iter().collect::<PathBuf>();
            (!codes.is_empty()).then(|| (name.to_str().unwrap().to_owned(), codes))
        })
        .collect();
    (output.status.code(), found)
}

#[test]
fn a_test_or_benchmark_path_lints_what_it_names() {
    let fixture = Fixture::new();
    fixture.write(
        "seseragi.toml",
        "[package]\nname = \"fixture/lint-tools\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n",
    );
    let unused = "pub let answer: Int = {\n  let unused = 1\n  42\n}\n";
    fixture.write("src/main.ssrg", unused);
    let entry = |path: &str, code: &str| (path.to_owned(), vec![code.to_owned()]);
    for directory in ["tests", "benchmarks"] {
        let file = |name: &str| format!("{directory}/{name}.ssrg");
        // The same name as the source module, which it imports.
        fixture.write(
            &file("main"),
            "import { answer } from \"self/main\"\npub let copy: Int = {\n  let unused = 1\n  answer\n}\n",
        );
        let warning = vec![entry(&file("main"), "SES-L0301")];
        assert_eq!(
            linted(&fixture, &file("main"), &[]),
            (Some(0), warning.clone())
        );
        assert_eq!(
            linted(&fixture, &file("main"), &["--deny-warnings"]),
            (Some(1), warning.clone())
        );

        fixture.write(&file("typed"), "pub let bad: Int = \"s\"\n");
        let error = entry(&file("typed"), "SES-T0101");
        assert_eq!(
            linted(&fixture, &file("typed"), &[]),
            (Some(2), vec![error.clone()])
        );
        assert_eq!(
            linted(&fixture, directory, &[]),
            (Some(2), vec![warning[0].clone(), error])
        );
        // Another file does not matter.
        assert_eq!(linted(&fixture, &file("main"), &[]), (Some(0), warning));

        fixture.write(&file("typed"), "let = \n");
        assert_eq!(linted(&fixture, &file("typed"), &[]).0, Some(2));
    }
    // The package and its source files still select the source modules.
    let source = (Some(0), vec![entry("src/main.ssrg", "SES-L0301")]);
    assert_eq!(linted(&fixture, "", &[]), source);
    assert_eq!(linted(&fixture, "src/main.ssrg", &[]), source);

    fixture.write("src/main.ssrg", "pub let answer: Int = \"s\"\n");
    assert_eq!(
        linted(&fixture, "tests/main.ssrg", &[]),
        (
            Some(2),
            vec![
                entry("src/main.ssrg", "SES-T0101"),
                entry("tests/main.ssrg", "SES-L0301")
            ]
        )
    );
}

#[test]
fn a_file_outside_the_modules_of_a_package_is_linted_alone() {
    let fixture = Fixture::new();
    fixture.write(
        "seseragi.toml",
        "[package]\nname = \"fixture/lint-outside\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n",
    );
    let found = |path: &str, code: &str| vec![(path.to_owned(), vec![code.to_owned()])];
    let source = found("src/main.ssrg", "SES-L0301");
    let script = "scripts/tool.ssrg";
    fixture.write(
        "src/main.ssrg",
        "pub let answer: Int = {\n  let unused = 1\n  42\n}\n",
    );
    fixture.write(script, "pub let good: Int = 1\n");
    assert_eq!(linted(&fixture, script, &[]), (Some(0), Vec::new()));
    // Another directory of the package stands for the package.
    assert_eq!(linted(&fixture, "scripts", &[]), (Some(0), source.clone()));

    let error = found(script, "SES-T0101");
    fixture.write(script, "pub let bad: Int = \"s\"\n");
    assert_eq!(linted(&fixture, script, &[]), (Some(2), error.clone()));
    assert_eq!(linted(&fixture, "src/main.ssrg", &[]), (Some(0), source));

    // A package that does not load does not hide the file, or the reverse.
    fixture.write("src/main.ssrg", "import { none } from \"./none\"\n");
    assert_eq!(linted(&fixture, script, &[]), (Some(2), error));
    let (code, broken) = linted(&fixture, "src/main.ssrg", &[]);
    assert_eq!((code, broken[0].0.as_str()), (Some(2), "src/main.ssrg"));

    fixture.write(script, "let = \n");
    assert_eq!(linted(&fixture, script, &[]).0, Some(2));
}
