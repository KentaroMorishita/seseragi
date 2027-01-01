use serde_json::{json, Value};
use seseragi_driver::format_module;
use seseragi_source::{LineIndex, PositionEncoding};
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use url::Url;

#[path = "../../test-support/temporary.rs"]
mod temporary_support;

fn frame(message: &Value) -> Vec<u8> {
    let payload = serde_json::to_vec(message).unwrap();
    format!("Content-Length: {}\r\n\r\n", payload.len())
        .into_bytes()
        .into_iter()
        .chain(payload)
        .collect()
}

fn messages(bytes: &[u8]) -> Vec<Value> {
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

fn run_server(input: &[Value]) -> Vec<Value> {
    run_server_with_args(input, &[])
}

fn run_server_with_args(input: &[Value], args: &[&str]) -> Vec<Value> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_seseragi-lsp"));
    command.args(args);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        for message in input {
            stdin.write_all(&frame(message)).unwrap();
        }
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    messages(&output.stdout)
}

fn response(messages: &[Value], id: i64) -> &Value {
    messages.iter().find(|message| message["id"] == id).unwrap()
}

fn file_uri(path: &Path) -> String {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    Url::from_file_path(path).unwrap().into()
}

fn published<'messages>(messages: &'messages [Value], uri: &str) -> &'messages Value {
    messages
        .iter()
        .rev()
        .find(|message| {
            message["method"] == "textDocument/publishDiagnostics"
                && message["params"]["uri"] == uri
        })
        .unwrap_or_else(|| panic!("diagnostics for {uri}: {messages:#?}"))
}

fn open_package(
    workspace: &TempWorkspace,
    relative: &str,
    source: &str,
    encoding: &str,
) -> Vec<Value> {
    let uri = file_uri(&workspace.path().join(relative));
    run_server(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "rootUri": file_uri(workspace.path()),
            "capabilities": {"general": {"positionEncodings": [encoding]}}
        }}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": uri, "languageId": "seseragi", "version": 1, "text": source}
        }}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ])
}

fn target_manifest(target: Option<&str>) -> String {
    let mut manifest = "[package]\nname = \"fixture/target-diagnostics\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n[run]\nentry = \"main\"\n".to_owned();
    if let Some(target) = target {
        manifest.push_str(&format!("target = {target:?}\n"));
    }
    manifest
}

#[test]
fn native_target_reports_multiple_uses_at_the_backend_ranges_in_both_encodings() {
    let source = concat!(
        "import { renderUrl as compete, Url } from \"std/web/navigation\"\n",
        "pub fn protocols connection: Url -> (String, String) = { let _prefix = \"雪🙂\"; (compete connection, compete connection) }\n",
        "pub fn main -> Int = 1\n",
    );
    let core = seseragi_driver::compile_core_module(seseragi_driver::CompileInput::new(
        "main.ssrg",
        "target/main",
        source,
    ))
    .unwrap()
    .core_ir;
    let errors = seseragi_backend_rust::diagnose_rust_project(
        &[&core],
        &core.module,
        seseragi_backend_rust::RustDiagnosticTarget::Native,
        &seseragi_backend_rust::RustTargetOptions::default(),
    );
    assert_eq!(errors.len(), 2);
    for (name, encoding) in [
        ("utf-8", PositionEncoding::Utf8),
        ("utf-16", PositionEncoding::Utf16),
    ] {
        let workspace = TempWorkspace::new();
        workspace.write("seseragi.toml", &target_manifest(Some("native")));
        workspace.write("src/main.ssrg", source);
        let uri = file_uri(&workspace.path().join("src/main.ssrg"));
        let messages = open_package(&workspace, "src/main.ssrg", source, name);
        let diagnostics = published(&messages, &uri)["params"]["diagnostics"]
            .as_array()
            .unwrap();
        assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");
        for (diagnostic, error) in diagnostics.iter().zip(&errors) {
            let origin = error.origin.as_ref().unwrap();
            let index = LineIndex::new(source);
            let start = index.try_locate_encoded(origin.start, encoding).unwrap();
            let end = index.try_locate_encoded(origin.end, encoding).unwrap();
            assert_eq!(
                diagnostic["range"],
                json!({
                    "start": {"line": start.line, "character": start.character},
                    "end": {"line": end.line, "character": end.character},
                })
            );
            assert_eq!(diagnostic["severity"], 2);
            assert_eq!(diagnostic["code"], error.code);
            assert_eq!(
                diagnostic["message"],
                format!("native target: {}", error.message)
            );
            assert_eq!(
                diagnostic["data"]["messageKey"],
                "target.unsupported-feature"
            );
        }
    }
}

#[test]
fn ts_targets_keep_native_limitations_out_of_editor_diagnostics() {
    let source = "import * as nav from \"std/web/navigation\"\npub let saved: nav.Url -> String = nav.renderUrl\npub fn main -> Int = 1\n";
    seseragi_driver::compile_module(seseragi_driver::CompileInput::new(
        "main.ssrg",
        "target/main",
        source,
    ))
    .unwrap();
    for target in [None, Some("process"), Some("web")] {
        let workspace = TempWorkspace::new();
        workspace.write("seseragi.toml", &target_manifest(target));
        workspace.write("src/main.ssrg", source);
        let uri = file_uri(&workspace.path().join("src/main.ssrg"));
        let messages = open_package(&workspace, "src/main.ssrg", source, "utf-16");
        assert_eq!(
            published(&messages, &uri)["params"]["diagnostics"],
            json!([]),
            "{target:?}"
        );
    }
}

#[test]
fn native_support_does_not_hide_type_errors_or_warn_for_supported_file_operations() {
    let source =
        include_str!("../../../examples/spec/fixtures/rust-backend/filesystem-transform.ssrg");
    let workspace = TempWorkspace::new();
    workspace.write("seseragi.toml", &target_manifest(Some("native")));
    workspace.write("src/main.ssrg", source);
    let uri = file_uri(&workspace.path().join("src/main.ssrg"));
    let messages = open_package(&workspace, "src/main.ssrg", source, "utf-16");
    assert_eq!(
        published(&messages, &uri)["params"]["diagnostics"],
        json!([])
    );
    let broken = "import * as effects from \"std/effect\"\npub effect fn main -> Array<Int> = effects.parallel [effects.succeed \"wrong\"]\n";
    let mut expected = None;
    for target in ["native", "process"] {
        workspace.write("seseragi.toml", &target_manifest(Some(target)));
        workspace.write("src/main.ssrg", broken);
        let messages = open_package(&workspace, "src/main.ssrg", broken, "utf-16");
        let diagnostics = published(&messages, &uri)["params"]["diagnostics"]
            .as_array()
            .unwrap();
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic["severity"] == 1),
            "{diagnostics:?}"
        );
        assert!(diagnostics
            .iter()
            .all(|diagnostic| diagnostic["data"]["messageKey"] != "target.unsupported-feature"));
        if let Some(expected) = &expected {
            assert_eq!(diagnostics, expected);
        } else {
            expected = Some(diagnostics.clone());
        }
    }
}

#[test]
fn native_target_reports_dependency_features_in_the_defining_document() {
    let workspace = TempWorkspace::new();
    workspace.write("seseragi.toml", &(target_manifest(Some("native")) + "[dependencies]\nremote = { package = \"fixture/remote\", path = \"vendor/remote\" }\n"));
    workspace.write("vendor/remote/seseragi.toml", "[package]\nname = \"fixture/remote\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n[exports]\n\".\" = \"lib\"\n");
    let dependency = "import * as nav from \"std/web/navigation\"\npub fn task -> Int = { let _saved: nav.Url -> String = nav.renderUrl; 1 }\n";
    workspace.write("vendor/remote/src/lib.ssrg", dependency);
    let source = "import { task } from \"remote\"\nimport { value } from \"./lib\"\npub fn main -> Int = task ()\npub fn local -> Int = value\n";
    workspace.write("src/main.ssrg", source);
    workspace.write("src/lib.ssrg", "pub let value: Int = 42\n");
    let main_uri = file_uri(&workspace.path().join("src/main.ssrg"));
    let local_uri = file_uri(&workspace.path().join("src/lib.ssrg"));
    let dependency_uri = file_uri(&workspace.path().join("vendor/remote/src/lib.ssrg"));
    let messages = open_package(&workspace, "src/main.ssrg", source, "utf-16");
    assert_eq!(
        published(&messages, &main_uri)["params"]["diagnostics"],
        json!([])
    );
    assert_eq!(
        published(&messages, &local_uri)["params"]["diagnostics"],
        json!([])
    );
    let diagnostics = published(&messages, &dependency_uri)["params"]["diagnostics"]
        .as_array()
        .unwrap();
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(
        diagnostics[0]["range"]["start"],
        json!({"line": 1, "character": 55})
    );
    assert!(diagnostics[0]["message"]
        .as_str()
        .unwrap()
        .contains("std/web/navigation::renderUrl"));
}

#[test]
fn wasm_target_checks_selected_programs_without_warning_in_ts_ui_sources() {
    let workspace = TempWorkspace::new();
    workspace.write(
        "seseragi.toml",
        &(target_manifest(Some("web"))
            + "[web.programs.calculation]\nmodule = \"calculation\"\nexports = [\"amount\"]\n"),
    );
    let ui = "import * as effects from \"std/effect\"\npub effect fn main -> Array<Int> = effects.parallel [effects.succeed 1]\n";
    let program = "import * as math from \"std/math\"\npub fn unused -> Float = math.sin 1.0\npub fn amount -> Int = 42\n";
    workspace.write("src/main.ssrg", ui);
    workspace.write("src/calculation.ssrg", program);
    let main_uri = file_uri(&workspace.path().join("src/main.ssrg"));
    let program_uri = file_uri(&workspace.path().join("src/calculation.ssrg"));
    let messages = open_package(&workspace, "src/main.ssrg", ui, "utf-16");
    assert_eq!(
        published(&messages, &main_uri)["params"]["diagnostics"],
        json!([])
    );
    let diagnostics = published(&messages, &program_uri)["params"]["diagnostics"]
        .as_array()
        .unwrap();
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0]["severity"], 2);
    assert_eq!(
        diagnostics[0]["range"],
        json!({
            "start": {"line": 1, "character": 25},
            "end": {"line": 1, "character": 37},
        })
    );
    assert!(diagnostics[0]["message"]
        .as_str()
        .unwrap()
        .starts_with("WASM target: "));
    assert!(diagnostics[0]["message"]
        .as_str()
        .unwrap()
        .contains("rounds differently"));
}

#[test]
fn wasm_run_target_checks_its_entry_exports() {
    let workspace = TempWorkspace::new();
    workspace.write(
        "seseragi.toml",
        &(target_manifest(Some("wasm")) + "exports = [\"amount\", \"same<Int>\"]\n"),
    );
    // A program library has no main; only the selected exports are checked.
    let program = "import * as math from \"std/math\"\npub fn amount -> Float = math.sin 1.0\npub fn same<A> left: A -> right: A -> Bool where Eq<A> = left == right\n";
    workspace.write("src/main.ssrg", program);
    let uri = file_uri(&workspace.path().join("src/main.ssrg"));
    let messages = open_package(&workspace, "src/main.ssrg", program, "utf-16");
    let diagnostics = published(&messages, &uri)["params"]["diagnostics"]
        .as_array()
        .unwrap();
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0]["severity"], 2);
    assert_eq!(diagnostics[0]["range"]["start"]["line"], 1);
    assert!(diagnostics[0]["message"]
        .as_str()
        .unwrap()
        .starts_with("WASM target: "));
}

#[test]
fn batch_apis_warn_only_for_wasm_at_their_source_ranges() {
    let source = concat!(
        "import * as c from \"std/child-process\"\n",
        "import * as b from \"std/benchmark\"\n",
        "import * as t from \"std/test\"\n",
        "import * as s from \"std/signal\"\n",
        "import * as p from \"std/process\"\n",
        "import * as n from \"std/non-empty-list\"\n",
        "import * as streams from \"std/stream\"\n",
        "pub fn child -> c.CaptureLimit = { let _prefix = \"雪🙂\"; c.defaultCaptureLimit () }\n",
        "pub fn boxed -> Int = b.blackBox 42\n",
        "pub fn assertion -> Effect<{},t.TestFailure,Unit> = t.equal 1 1\n",
        "pub fn signal -> Task<s.MutableSignal<Int>> = s.make 1\n",
        "pub fn watch watched:n.NonEmptyList<p.ProcessSignal> -> streams.Stream<{process:p.Process},p.ProcessError,p.ProcessSignal> = p.signals watched\n",
        "pub fn main -> Int = 42\n",
    );
    let expressions = [
        ("c.defaultCaptureLimit ()", "native child process"),
        ("b.blackBox 42", "std/benchmark"),
        ("t.equal 1 1", "std/test"),
        ("s.make 1", "Signal"),
        ("p.signals watched", "native Process"),
    ];
    for (encoding_name, encoding) in [
        ("utf-8", PositionEncoding::Utf8),
        ("utf-16", PositionEncoding::Utf16),
    ] {
        for target in ["native", "web"] {
            let workspace = TempWorkspace::new();
            let mut manifest = target_manifest(Some(target));
            if target == "web" {
                manifest.push_str("[web.programs.main]\nmodule = \"main\"\nexports = [\"main\"]\n");
            }
            workspace.write("seseragi.toml", &manifest);
            workspace.write("src/main.ssrg", source);
            let uri = file_uri(&workspace.path().join("src/main.ssrg"));
            let messages = open_package(&workspace, "src/main.ssrg", source, encoding_name);
            let diagnostics = published(&messages, &uri)["params"]["diagnostics"]
                .as_array()
                .unwrap();
            if target == "native" {
                assert_eq!(diagnostics, &Vec::<Value>::new(), "{diagnostics:?}");
                continue;
            }
            assert_eq!(diagnostics.len(), expressions.len(), "{diagnostics:?}");
            let index = LineIndex::new(source);
            for (diagnostic, (expression, message)) in diagnostics.iter().zip(expressions) {
                let byte = source.find(expression).unwrap();
                let start = index.try_locate_encoded(byte, encoding).unwrap();
                let end = index
                    .try_locate_encoded(byte + expression.len(), encoding)
                    .unwrap();
                assert_eq!(
                    diagnostic["range"],
                    json!({
                        "start": {"line": start.line, "character": start.character},
                        "end": {"line": end.line, "character": end.character},
                    }),
                    "{expression}"
                );
                assert_eq!(diagnostic["severity"], 2);
                assert_eq!(diagnostic["code"], "SES-RUST-0001");
                assert_eq!(
                    diagnostic["data"]["messageKey"],
                    "target.unsupported-feature"
                );
                let actual = diagnostic["message"].as_str().unwrap();
                assert!(actual.starts_with("WASM target: "), "{actual}");
                assert!(actual.contains(message), "{actual}");
            }
        }
    }
}

#[test]
fn deprecated_symbols_remain_navigable_and_carry_editor_tags() {
    let uri = "file:///deprecation.ssrg";
    let source = "// 移行 🙂\npub deprecated \"Use modern 関数\" since \"0.61.0\"\nfn historical value: Int -> Int = if value < 0 then historical 0 else value\npub fn answer -> Int = historical 41\n";
    for (name, encoding) in [
        ("utf-8", PositionEncoding::Utf8),
        ("utf-16", PositionEncoding::Utf16),
    ] {
        let index = LineIndex::new(source);
        let use_byte = source.rfind("historical 41").unwrap();
        let use_position = index.try_locate_encoded(use_byte, encoding).unwrap();
        let definition = index
            .try_locate_encoded(source.find("fn historical").unwrap() + 3, encoding)
            .unwrap();
        let related = index
            .try_locate_encoded(source.find("deprecated").unwrap(), encoding)
            .unwrap();
        let position = json!({"line": use_position.line, "character": use_position.character});
        let input = [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"general":{"positionEncodings":[name]}}}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"seseragi","version":1,"text":source}}}),
            json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":position}}),
            json!({"jsonrpc":"2.0","id":3,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":position}}),
            json!({"jsonrpc":"2.0","id":4,"method":"textDocument/semanticTokens/full","params":{"textDocument":{"uri":uri}}}),
            json!({"jsonrpc":"2.0","id":5,"method":"textDocument/documentSymbol","params":{"textDocument":{"uri":uri}}}),
            json!({"jsonrpc":"2.0","id":6,"method":"textDocument/definition","params":{"textDocument":{"uri":uri},"position":position}}),
            json!({"jsonrpc":"2.0","id":7,"method":"textDocument/rename","params":{"textDocument":{"uri":uri},"position":position,"newName":"historicalRenamed"}}),
            json!({"jsonrpc":"2.0","id":8,"method":"shutdown"}),
            json!({"jsonrpc":"2.0","method":"exit"}),
        ];
        let messages = run_server(&input);
        let capabilities = &response(&messages, 1)["result"]["capabilities"];
        assert_eq!(capabilities["documentSymbolProvider"], true);
        assert_eq!(
            capabilities["semanticTokensProvider"]["legend"]["tokenModifiers"],
            json!(["deprecated"])
        );
        let facts = published(&messages, uri)["params"]["diagnostics"]
            .as_array()
            .unwrap();
        assert_eq!(facts.len(), 1, "{facts:?}");
        assert_eq!(facts[0]["code"], "SES-L0201");
        assert_eq!(facts[0]["tags"], json!([2]));
        assert_eq!(facts[0]["range"]["start"], position);
        assert_eq!(facts[0]["relatedInformation"][0]["location"]["uri"], uri);
        assert_eq!(
            facts[0]["relatedInformation"][0]["location"]["range"]["start"],
            json!({"line":related.line,"character":related.character})
        );
        let hover = response(&messages, 2)["result"]["contents"]["value"]
            .as_str()
            .unwrap();
        assert!(
            hover.contains("Use modern 関数") && hover.contains("0.61.0"),
            "{hover}"
        );
        let completion = response(&messages, 3)["result"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["label"] == "historical")
            .unwrap();
        assert_eq!(completion["tags"], json!([1]));
        assert!(completion["documentation"]["value"]
            .as_str()
            .unwrap()
            .contains("Use modern 関数"));
        let symbols = response(&messages, 5)["result"].as_array().unwrap();
        assert_eq!(
            symbols
                .iter()
                .find(|symbol| symbol["name"] == "historical")
                .unwrap()["tags"],
            json!([1])
        );
        assert!(symbols
            .iter()
            .find(|symbol| symbol["name"] == "answer")
            .unwrap()
            .get("tags")
            .is_none());
        let target = &response(&messages, 6)["result"];
        assert_eq!(target["uri"], uri);
        assert_eq!(
            target["range"]["start"],
            json!({"line":definition.line,"character":definition.character})
        );
        let document_changes = response(&messages, 7)["result"]["documentChanges"]
            .as_array()
            .unwrap();
        assert_eq!(document_changes.len(), 1);
        assert_eq!(document_changes[0]["textDocument"]["uri"], uri);
        assert_eq!(document_changes[0]["textDocument"]["version"], 1);
        let changes = &document_changes[0]["edits"];
        assert_eq!(changes.as_array().unwrap().len(), 3);
        assert!(changes
            .as_array()
            .unwrap()
            .iter()
            .all(|edit| edit["newText"] == "historicalRenamed"));
        let mut line = 0usize;
        let mut character = 0usize;
        let mut matched = false;
        for token in response(&messages, 4)["result"]["data"]
            .as_array()
            .unwrap()
            .chunks_exact(5)
        {
            let delta = token[0].as_u64().unwrap() as usize;
            line += delta;
            character = if delta == 0 {
                character + token[1].as_u64().unwrap() as usize
            } else {
                token[1].as_u64().unwrap() as usize
            };
            if line == use_position.line && character == use_position.character {
                assert_eq!(token[4], 1);
                matched = true;
            }
        }
        assert!(matched, "missing deprecated reference token");
    }
}

#[test]
fn imported_deprecation_related_locations_use_the_defining_unicode_document() {
    let workspace = TempWorkspace::new();
    workspace.write("seseragi.toml","[package]\nname = \"fixture/deprecation\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n[run]\nentry = \"main\"\ntarget = \"process\"\n");
    let model="// 元のAPI 🙂\npub deprecated \"Use modern\" since \"0.61.0\"\nfn old value: Int -> Int = value\n";
    let facade = "pub import { old } from \"./model\"\n";
    let main = "import { old } from \"./facade\"\npub let answer: Int = old 41\n";
    workspace.write("src/model.ssrg", model);
    workspace.write("src/facade.ssrg", facade);
    workspace.write("src/main.ssrg", main);
    let root_uri = file_uri(workspace.path());
    let model_uri = file_uri(&workspace.path().join("src/model.ssrg"));
    let main_uri = file_uri(&workspace.path().join("src/main.ssrg"));
    let facade_uri = file_uri(&workspace.path().join("src/facade.ssrg"));
    let input = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{},"workspaceFolders":[{"uri":root_uri,"name":"deprecation"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":main}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ];
    let messages = run_server(&input);
    for uri in [&main_uri, &facade_uri] {
        let facts = published(&messages, uri)["params"]["diagnostics"]
            .as_array()
            .unwrap();
        assert_eq!(facts.len(), 1, "{uri}: {facts:?}");
        assert_eq!(facts[0]["code"], "SES-L0201");
        let location = &facts[0]["relatedInformation"][0]["location"];
        assert_eq!(location["uri"], model_uri);
        let position = LineIndex::new(model)
            .try_locate_encoded(model.find("deprecated").unwrap(), PositionEncoding::Utf16)
            .unwrap();
        assert_eq!(
            location["range"]["start"],
            json!({"line":position.line,"character":position.character})
        );
        assert!(facts[0]["data"]["relatedSources"][0]["source"]
            .as_str()
            .unwrap()
            .ends_with("model.ssrg"));
    }
}

#[test]
fn inherent_deprecation_tags_and_rename_follow_the_nominal_owner() {
    let uri = "file:///member-deprecation.ssrg";
    let source = concat!(
        "// 移行 🙂\n",
        "pub struct Box { value: Int }\n",
        "impl Box { pub deprecated \"Use read 関数\" since \"0.61.0\" fn old self: Box -> Int = self.value }\n",
        "pub struct Plain { value: Int }\n",
        "impl Plain { pub fn modern self: Plain -> Int = self.value }\n",
        "pub fn answer box: Box -> Int = box.old\n",
        "pub fn ordinary plain: Plain -> Int = plain.modern\n",
    );
    for (name, encoding) in [
        ("utf-8", PositionEncoding::Utf8),
        ("utf-16", PositionEncoding::Utf16),
    ] {
        let index = LineIndex::new(source);
        let use_byte = source.find("box.old").unwrap() + "box.".len();
        let use_position = index.try_locate_encoded(use_byte, encoding).unwrap();
        let definition = index
            .try_locate_encoded(source.find("fn old").unwrap() + 3, encoding)
            .unwrap();
        let position = json!({"line":use_position.line,"character":use_position.character});
        let completion_position = index
            .try_locate_encoded(use_byte - "box.".len(), encoding)
            .unwrap();
        let input = [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"general":{"positionEncodings":[name]}}}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"seseragi","version":1,"text":source}}}),
            json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":position}}),
            json!({"jsonrpc":"2.0","id":3,"method":"textDocument/documentSymbol","params":{"textDocument":{"uri":uri}}}),
            json!({"jsonrpc":"2.0","id":4,"method":"textDocument/definition","params":{"textDocument":{"uri":uri},"position":position}}),
            json!({"jsonrpc":"2.0","id":5,"method":"textDocument/rename","params":{"textDocument":{"uri":uri},"position":position,"newName":"modern"}}),
            json!({"jsonrpc":"2.0","id":6,"method":"textDocument/semanticTokens/full","params":{"textDocument":{"uri":uri}}}),
            json!({"jsonrpc":"2.0","id":7,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":{"line":completion_position.line,"character":completion_position.character}}}),
            json!({"jsonrpc":"2.0","id":8,"method":"shutdown"}),
            json!({"jsonrpc":"2.0","method":"exit"}),
        ];
        let messages = run_server(&input);
        let facts = published(&messages, uri)["params"]["diagnostics"]
            .as_array()
            .unwrap();
        assert_eq!(facts.len(), 1, "{facts:#?}");
        assert_eq!(facts[0]["code"], "SES-L0201");
        assert_eq!(facts[0]["tags"], json!([2]));
        assert_eq!(facts[0]["range"]["start"], position);
        let hover = response(&messages, 2)["result"]["contents"]["value"]
            .as_str()
            .unwrap();
        assert!(
            hover.contains("Use read 関数") && hover.contains("0.61.0"),
            "{hover}"
        );
        let symbols = response(&messages, 3)["result"].as_array().unwrap();
        let old = symbols
            .iter()
            .find(|symbol| symbol["name"] == "old")
            .unwrap();
        assert_eq!(old["kind"], 6);
        assert_eq!(old["tags"], json!([1]));
        assert!(symbols
            .iter()
            .find(|symbol| symbol["name"] == "modern")
            .unwrap()
            .get("tags")
            .is_none());
        let target = &response(&messages, 4)["result"];
        assert_eq!(target["uri"], uri);
        assert_eq!(
            target["range"]["start"],
            json!({"line":definition.line,"character":definition.character})
        );
        let changes = response(&messages, 5)["result"]["documentChanges"]
            .as_array()
            .unwrap();
        assert_eq!(changes.len(), 1, "{changes:#?}");
        let edits = changes[0]["edits"].as_array().unwrap();
        assert_eq!(edits.len(), 2, "{edits:#?}");
        assert!(edits.iter().all(|edit| edit["newText"] == "modern"));
        let expected = [
            position.clone(),
            json!({"line":definition.line,"character":definition.character}),
        ];
        assert!(edits
            .iter()
            .all(|edit| expected.contains(&edit["range"]["start"])));
        assert!(response(&messages, 7)["result"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["label"] != "old"));
        let (mut line, mut character, mut matched) = (0usize, 0usize, false);
        for token in response(&messages, 6)["result"]["data"]
            .as_array()
            .unwrap()
            .chunks_exact(5)
        {
            let delta = token[0].as_u64().unwrap() as usize;
            line += delta;
            character = if delta == 0 {
                character + token[1].as_u64().unwrap() as usize
            } else {
                token[1].as_u64().unwrap() as usize
            };
            if line == use_position.line && character == use_position.character {
                assert_eq!(token[3], 13);
                assert_eq!(token[4], 1);
                matched = true;
            }
        }
        assert!(matched, "selected member token is absent");
    }
}

#[test]
fn binary_reports_its_distribution_contract() {
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi-lsp"))
        .arg("--version-json")
        .output()
        .unwrap();
    assert!(output.status.success());
    let version: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(version["name"], "seseragi-lsp");
    assert_eq!(version["version"], env!("CARGO_PKG_VERSION"));
    assert!(version["commit"].as_str().is_some());
    assert!(version["channel"].as_str().is_some());
    assert!(version["target"].as_str().is_some());
    assert!(version["dirty"].is_boolean());
    assert_eq!(version["protocolVersion"], 1);
    assert_eq!(version["analysisSchemaVersion"], 1);
}

#[test]
fn readonly_signal_parameter_facts_follow_document_versions_and_encoding() {
    let source = "// 🙂\nimport * as signals from \"std/signal\"\npub fn snapshot source: signals.MutableSignal<Int> -> Task<Int> = signals.read source\n";
    let mutation = source.replace(
        "Task<Int> = signals.read source",
        "Task<Unit> = signals.set 1 source",
    );
    let restored = format!("// moved 🙂\n{source}");
    let broken = format!("{restored}\npub let invalid: Int = missing\n");
    let uri = "file:///readonly-signal.ssrg";
    for (encoding_name, encoding) in [
        ("utf-8", PositionEncoding::Utf8),
        ("utf-16", PositionEncoding::Utf16),
    ] {
        let mut input = vec![
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"general":{"positionEncodings":[encoding_name]}}}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"seseragi","version":1,"text":source}}}),
        ];
        for (version, text) in [
            (2, mutation.as_str()),
            (3, restored.as_str()),
            (4, broken.as_str()),
            (5, source),
        ] {
            input.push(json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":version},"contentChanges":[{"text":text}]}}));
        }
        input.push(json!({"jsonrpc":"2.0","id":2,"method":"shutdown"}));
        input.push(json!({"jsonrpc":"2.0","method":"exit"}));
        let output = run_server(&input);
        let updates = output
            .iter()
            .filter(|message| {
                message["method"] == "textDocument/publishDiagnostics"
                    && message["params"]["uri"] == uri
            })
            .collect::<Vec<_>>();
        assert_eq!(updates.len(), 5, "{output:#?}");
        for (index, text) in [(0, source), (2, restored.as_str()), (4, source)] {
            let update = &updates[index]["params"];
            assert_eq!(update["version"], index + 1);
            let facts = update["diagnostics"].as_array().unwrap();
            assert_eq!(facts.len(), 1, "{update:#}");
            let fact = &facts[0];
            assert_eq!(fact["code"], "SES-L0307");
            assert_eq!(fact["severity"], 2);
            assert_eq!(fact["data"]["lint"]["confidence"], "proven");
            assert_eq!(fact["data"]["lint"]["fixSafety"], "non-fixable");
            let offset = text.find("source:").unwrap();
            let start = LineIndex::new(text)
                .try_locate_encoded(offset, encoding)
                .unwrap();
            let end = LineIndex::new(text)
                .try_locate_encoded(offset + "source".len(), encoding)
                .unwrap();
            assert_eq!(
                fact["range"]["start"],
                json!({"line":start.line,"character":start.character})
            );
            assert_eq!(
                fact["range"]["end"],
                json!({"line":end.line,"character":end.character})
            );
            assert_eq!(fact["relatedInformation"].as_array().unwrap().len(), 3);
        }
        assert!(updates[1]["params"]["diagnostics"]
            .as_array()
            .unwrap()
            .is_empty());
        assert_eq!(updates[3]["params"]["version"], 4);
        let errors = updates[3]["params"]["diagnostics"].as_array().unwrap();
        assert!(!errors.is_empty());
        assert!(errors
            .iter()
            .all(|fact| fact["severity"] == 1 && fact["code"] != "SES-L0307"));
    }
}

#[test]
fn binary_accepts_explicit_stdio_transport() {
    let input = [
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {}}
        }),
        json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ];

    let messages = run_server_with_args(&input, &["--stdio"]);
    assert_eq!(messages[0]["result"]["serverInfo"]["name"], "seseragi-lsp");
}

#[test]
fn hover_uses_shared_types_for_destructured_let_and_match_bindings() {
    let uri = "file:///pattern-binding-hover.ssrg";
    let source = concat!(
        "let operations: (Int -> Int, Int -> Int) = ",
        "(\\value: Int -> value + 1, \\value: Int -> value * 2)\n",
        "let (increment, double) = operations\n",
        "let result: Int = increment 10 + double 10\n",
        "fn label pair: (Int, String) -> String =\n",
        "  match pair {\n",
        "    (number, text) -> text\n",
        "  }\n",
    );
    let locate = |offset| {
        let position = LineIndex::new(source)
            .try_locate_encoded(offset, PositionEncoding::Utf16)
            .unwrap();
        json!({"line": position.line, "character": position.character})
    };
    let increment = source.rfind("increment 10").unwrap();
    let text = source.rfind("text\n").unwrap();
    let input = [
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {
                "textDocument": {"hover": {"contentFormat": ["plaintext"]}}
            }}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": uri, "languageId": "seseragi", "version": 1, "text": source
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/hover",
            "params": {"textDocument": {"uri": uri}, "position": locate(increment)}
        }),
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "textDocument/hover",
            "params": {"textDocument": {"uri": uri}, "position": locate(text)}
        }),
        json!({"jsonrpc": "2.0", "id": 4, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ];

    let messages = run_server(&input);
    let let_hover = response(&messages, 2)["result"]["contents"]["value"]
        .as_str()
        .expect("let binding hover");
    assert!(
        let_hover.contains("increment\n  arg1: Int\n  -> Int"),
        "{let_hover}"
    );
    assert!(!let_hover.contains("unknown"), "{let_hover}");

    let match_hover = response(&messages, 3)["result"]["contents"]["value"]
        .as_str()
        .expect("match binding hover");
    assert!(match_hover.contains("text:\nString"), "{match_hover}");
    assert!(!match_hover.contains("unknown"), "{match_hover}");
}

#[test]
fn prelude_registry_methods_reach_hover_and_completion_with_canonical_signatures() {
    let uri = "file:///prelude-registry.ssrg";
    let source = "fn same left: Int -> right: Int -> Bool = eq left right\nlet probe = tra\n";
    let index = LineIndex::new(source);
    let hover_offset = source.find("eq left").unwrap() + 1;
    let completion_offset = source.find("tra").unwrap() + 3;
    let hover = index
        .try_locate_encoded(hover_offset, PositionEncoding::Utf16)
        .unwrap();
    let completion = index
        .try_locate_encoded(completion_offset, PositionEncoding::Utf16)
        .unwrap();
    let input = [
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {"textDocument": {
                "hover": {"contentFormat": ["plaintext"]},
                "completion": {"completionItem": {"documentationFormat": ["plaintext"]}}
            }}}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": uri, "languageId": "seseragi", "version": 1, "text": source
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/hover",
            "params": {"textDocument": {"uri": uri}, "position": {
                "line": hover.line, "character": hover.character
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "textDocument/completion",
            "params": {"textDocument": {"uri": uri}, "position": {
                "line": completion.line, "character": completion.character
            }}
        }),
        json!({"jsonrpc": "2.0", "id": 4, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ];

    let messages = run_server(&input);
    let hover = response(&messages, 2)["result"]["contents"]["value"]
        .as_str()
        .expect("Eq.eq hover");
    assert!(hover.contains("eq"), "{hover}");
    assert!(hover.contains("Eq<"), "{hover}");
    assert!(hover.contains("Bool"), "{hover}");

    let completions = response(&messages, 3)["result"].as_array().unwrap();
    let traverse = completions
        .iter()
        .find(|item| item["data"]["identity"] == "std/prelude::Traversable::traverse")
        .expect("Traversable.traverse completion");
    let detail = traverse["detail"].as_str().expect("traverse detail");
    assert!(detail.contains("Traversable<F"), "{detail}");
    assert!(detail.contains("Applicative<G"), "{detail}");
    for (identity, result) in [
        ("std/maybe::traverse", "Maybe<F<B>>"),
        ("std/either::traverse", "Either<E, F<B>>"),
    ] {
        let item = completions
            .iter()
            .find(|item| item["data"]["identity"] == identity)
            .expect("module-specific traverse completion");
        let detail = item["detail"].as_str().expect("traverse detail");
        assert!(detail.contains("Traversable<F"), "{detail}");
        assert!(detail.contains(result), "{detail}");
        assert!(!detail.contains("Applicative<G"), "{detail}");
    }
    for name in [
        "Validation",
        "Valid",
        "Invalid",
        "valid",
        "invalid",
        "invalidMany",
        "fromEither",
        "toEither",
    ] {
        let item = completions
            .iter()
            .find(|item| item["data"]["identity"] == format!("std/validation::{name}"))
            .expect("Validation completion");
        let detail = item["detail"].as_str().expect("Validation detail");
        assert!(
            detail.contains(if name == "Validation" {
                "Validation<_, _>"
            } else {
                "Validation<E, A>"
            }),
            "{name}: {detail}"
        );
        if ["Invalid", "invalidMany", "toEither"].contains(&name) {
            assert!(detail.contains("NonEmptyList<E>"), "{name}: {detail}");
        }
    }
    for (identity, signature) in [
        ("std/char::fromCodePoint", "Int -> Maybe<Char>"),
        ("std/text::sliceScalars", "Either<TextSliceError, String>"),
        (
            "std/text/unicode::normalize",
            "NormalizationForm -> arg2: String -> String",
        ),
        (
            "std/text/grapheme::slice",
            "Either<GraphemeSliceError, String>",
        ),
        (
            "std/regex::compile",
            "String -> Either<RegexCompileError, Regex>",
        ),
        (
            "std/regex::find",
            "Regex -> arg2: String -> Maybe<RegexMatch>",
        ),
        (
            "std/bytes/hex::decode",
            "String -> Either<HexDecodeError, Bytes>",
        ),
        (
            "std/bytes/base64::decodeUrl",
            "String -> Either<Base64DecodeError, Bytes>",
        ),
        (
            "std/big-int::parse",
            "String -> Either<BigIntParseError, BigInt>",
        ),
        (
            "std/big-int::checkedPower",
            "Int -> arg2: BigInt -> Either<BigIntPowerError, BigInt>",
        ),
        (
            "std/decimal::parse",
            "String -> Either<DecimalParseError, Decimal>",
        ),
        (
            "std/decimal::divide",
            "DecimalContext -> arg2: Decimal -> arg3: Decimal -> Either<DecimalArithmeticError, Decimal>",
        ),
    ] {
        let item = completions
            .iter()
            .find(|item| item["data"]["identity"] == identity)
            .expect("canonical Unicode completion");
        assert!(
            item["detail"].as_str().unwrap().contains(signature),
            "{identity}: {item}"
        );
    }
}

#[test]
fn unicode_namespace_completion_keeps_combining_identifier_continuations() {
    let uri = "file:///unicode-completion.ssrg";
    let source =
        "import * as te\u{301}xt from \"std/text/unicode\"\npub fn value -> String = te\u{301}xt.";
    let character = source.lines().nth(1).unwrap().encode_utf16().count();
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{
            "uri":uri,"languageId":"seseragi","version":1,"text":source
        }}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{
            "textDocument":{"uri":uri},"position":{"line":1,"character":character}
        }}),
        json!({"jsonrpc":"2.0","id":3,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    let items = response(&messages, 2)["result"].as_array().unwrap();
    assert!(
        items
            .iter()
            .any(|item| item["data"]["identity"] == "std/text/unicode::normalize"),
        "normalize missing from {} completions",
        items.len()
    );
    assert!(
        items.iter().all(|item| item["data"]["identity"]
            .as_str()
            .unwrap()
            .starts_with("std/text/unicode::")),
        "namespace completion leaked other modules"
    );
}

#[test]
fn namespace_completion_keeps_the_module_until_the_next_argument() {
    let uri = "file:///math.ssrg";
    let source = "import * as math from \"std/math\"\npub fn amount -> Float = math.sin 1.0\n";
    let request = |id: i32, suffix: &str| {
        let character = "pub fn amount -> Float = math.".len() + suffix.len();
        json!({"jsonrpc":"2.0","id":id,"method":"textDocument/completion","params":{
            "textDocument":{"uri":uri},"position":{"line":1,"character":character}
        }})
    };
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{
            "uri":uri,"languageId":"seseragi","version":1,"text":source
        }}}),
        request(2, ""),
        request(3, "s"),
        request(4, "si"),
        request(5, "sin "),
        json!({"jsonrpc":"2.0","id":6,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    for id in 2..=4 {
        let items = response(&messages, id)["result"].as_array().unwrap();
        assert!(items.iter().any(|item| item["label"] == "sin"));
        assert!(items
            .iter()
            .all(|item| item["data"]["module"] == "std/math"));
    }
    let arguments = response(&messages, 5)["result"].as_array().unwrap();
    assert!(arguments.iter().any(|item| item["label"] == "amount"));
}

#[test]
fn inherent_member_completion_uses_the_receiver_owner_and_keeps_deprecated_tags() {
    let uri = "file:///member-completion.ssrg";
    let owners = concat!(
        "// 移行 🙂\n",
        "pub struct Box { value: Int }\n",
        "impl Box {\n",
        " pub deprecated \"Use read 関数\" since \"0.61.0\" fn old self: Box -> Int = self.value\n",
        " pub fn read self: Box -> Int = self.value\n",
        "}\n",
        "pub struct Plain { value: Int }\n",
        "impl Plain { pub fn old self: Plain -> Int = self.value }\n",
    );
    for (name, encoding) in [
        ("utf-8", PositionEncoding::Utf8),
        ("utf-16", PositionEncoding::Utf16),
    ] {
        let source =
            format!("{owners}pub fn answer box: Box -> Int = {{ let alias = box; alias.old }}\n");
        let editing = format!("{owners}pub fn answer box: Box -> Int = box.");
        let generic = format!("{owners}pub fn answer<Box> box: Box -> Box = box.");
        let plain = format!("{owners}pub fn answer value: Plain -> Int = value.");
        let chained = format!("{owners}pub struct Holder {{ box: Plain }}\npub fn answer box: Box -> holder: Holder -> Int = holder.box.");
        let position = |text: &str, byte: usize| {
            let position = LineIndex::new(text)
                .try_locate_encoded(byte, encoding)
                .unwrap();
            json!({"line":position.line,"character":position.character})
        };
        let input = [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"general":{"positionEncodings":[name]}}}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"seseragi","version":1,"text":source}}}),
            json!({"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":position(&source,source.rfind("alias.old").unwrap()+"alias.".len())}}),
            json!({"jsonrpc":"2.0","id":8,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":position(&source,source.rfind("alias.old").unwrap()+"alias.o".len())}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":2},"contentChanges":[{"text":editing}]}}),
            json!({"jsonrpc":"2.0","id":3,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":position(&editing,editing.len())}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":3},"contentChanges":[{"text":generic}]}}),
            json!({"jsonrpc":"2.0","id":4,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":position(&generic,generic.len())}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":4},"contentChanges":[{"text":plain}]}}),
            json!({"jsonrpc":"2.0","id":5,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":position(&plain,plain.len())}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":5},"contentChanges":[{"text":chained}]}}),
            json!({"jsonrpc":"2.0","id":6,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":position(&chained,chained.len())}}),
            json!({"jsonrpc":"2.0","id":7,"method":"shutdown"}),
            json!({"jsonrpc":"2.0","method":"exit"}),
        ];
        let messages = run_server(&input);
        for id in [2, 3, 8] {
            let methods = response(&messages, id)["result"].as_array().unwrap();
            assert_eq!(
                methods
                    .iter()
                    .map(|item| item["label"].as_str().unwrap())
                    .collect::<Vec<_>>(),
                ["old", "read"],
                "{name} {id}: {methods:#?}"
            );
            let old = &methods[0];
            assert_eq!(old["kind"], 2);
            assert_eq!(old["tags"], json!([1]));
            assert!(old["documentation"].to_string().contains("Use read 関数"));
            assert!(old["documentation"].to_string().contains("0.61.0"));
            assert!(methods[1].get("tags").is_none());
        }
        assert!(response(&messages, 4)["result"]
            .as_array()
            .unwrap()
            .is_empty());
        let methods = response(&messages, 5)["result"].as_array().unwrap();
        assert_eq!(methods.len(), 1);
        assert_eq!(methods[0]["label"], "old");
        assert!(methods[0].get("tags").is_none());
        assert!(methods[0]["data"]["identity"]
            .as_str()
            .unwrap()
            .ends_with("::Plain::old"));
        assert!(response(&messages, 6)["result"]
            .as_array()
            .unwrap()
            .is_empty());
    }
}

#[test]
fn selected_operator_notices_do_not_mark_ordinary_addition_or_offer_invalid_rename() {
    let uri = "file:///operator-notice.ssrg";
    let source = "// 演算 🙂\npub struct Box { value: Int }\nimpl Box { deprecated \"Use combine\" since \"0.61.0\" operator + self -> other: Box -> Box = other }\npub fn answer left: Box -> right: Box -> Box = left + right\npub fn ordinary -> Int = 1 + 2\n";
    for (name, encoding) in [
        ("utf-8", PositionEncoding::Utf8),
        ("utf-16", PositionEncoding::Utf16),
    ] {
        let locate = |byte| {
            let p = LineIndex::new(source)
                .try_locate_encoded(byte, encoding)
                .unwrap();
            json!({"line":p.line,"character":p.character})
        };
        let selected = locate(source.find("left + right").unwrap() + 5);
        let ordinary = locate(source.find("1 + 2").unwrap() + 2);
        let input = [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"general":{"positionEncodings":[name]}}}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"seseragi","version":1,"text":source}}}),
            json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":selected}}),
            json!({"jsonrpc":"2.0","id":3,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":ordinary}}),
            json!({"jsonrpc":"2.0","id":4,"method":"textDocument/documentSymbol","params":{"textDocument":{"uri":uri}}}),
            json!({"jsonrpc":"2.0","id":5,"method":"textDocument/semanticTokens/full","params":{"textDocument":{"uri":uri}}}),
            json!({"jsonrpc":"2.0","id":6,"method":"textDocument/prepareRename","params":{"textDocument":{"uri":uri},"position":selected}}),
            json!({"jsonrpc":"2.0","id":7,"method":"textDocument/definition","params":{"textDocument":{"uri":uri},"position":selected}}),
            json!({"jsonrpc":"2.0","id":8,"method":"textDocument/rename","params":{"textDocument":{"uri":uri},"position":selected,"newName":"++"}}),
            json!({"jsonrpc":"2.0","id":9,"method":"textDocument/definition","params":{"textDocument":{"uri":uri},"position":ordinary}}),
            json!({"jsonrpc":"2.0","id":10,"method":"shutdown"}),
            json!({"jsonrpc":"2.0","method":"exit"}),
        ];
        let messages = run_server(&input);
        assert!(response(&messages, 2)["result"]
            .to_string()
            .contains("Use combine"));
        assert!(!response(&messages, 3)["result"]
            .to_string()
            .contains("Use combine"));
        let symbols = response(&messages, 4)["result"].as_array().unwrap();
        let operator = symbols.iter().find(|symbol| symbol["name"] == "+").unwrap();
        assert_eq!(operator["tags"], json!([1]));
        assert_eq!(operator["kind"], 25);
        let mut line = 0;
        let mut character = 0;
        let mut tokens = std::collections::BTreeMap::new();
        for token in response(&messages, 5)["result"]["data"]
            .as_array()
            .unwrap()
            .chunks(5)
        {
            let delta_line = token[0].as_u64().unwrap();
            line += delta_line;
            character = if delta_line == 0 {
                character + token[1].as_u64().unwrap()
            } else {
                token[1].as_u64().unwrap()
            };
            tokens.insert((line, character), token[4].as_u64().unwrap());
        }
        assert_eq!(
            tokens[&(
                selected["line"].as_u64().unwrap(),
                selected["character"].as_u64().unwrap()
            )] & 1,
            1
        );
        assert_eq!(
            tokens[&(
                ordinary["line"].as_u64().unwrap(),
                ordinary["character"].as_u64().unwrap()
            )] & 1,
            0
        );
        assert!(response(&messages, 6)["result"].is_null());
        assert!(!response(&messages, 7)["result"].is_null());
        let declaration = source.find("operator +").unwrap() + "operator ".len();
        assert_eq!(
            response(&messages, 7)["result"],
            json!({"uri": uri, "range": {"start": locate(declaration), "end": locate(declaration + 1)}})
        );
        // The distributed pre-metadata LSP already rejects textual rename of
        // built-in operators. Adding exact implementation navigation preserves
        // that boundary rather than silently changing the selected trait.
        assert!(response(&messages, 8)["result"].is_null());
        assert!(response(&messages, 9)["result"].is_null());
        let facts = messages
            .iter()
            .filter(|message| message["method"] == "textDocument/publishDiagnostics")
            .flat_map(|message| message["params"]["diagnostics"].as_array().unwrap())
            .filter(|diagnostic| diagnostic["code"] == "SES-L0201")
            .collect::<Vec<_>>();
        assert_eq!(facts.len(), 1, "{facts:#?}");
        assert_eq!(facts[0]["range"]["start"], selected);
    }
}

#[test]
fn foreign_namespace_notices_reach_positioned_editor_features() {
    let uri = "file:///namespace-notice.ssrg";
    let source = "// 元 🙂\npub foreign \"typescript\" from \"./host.mjs\" { deprecated \"Use current\" since \"0.61.0\" namespace legacy { pure fn read value: Int -> Int } namespace current { pure fn read value: Int -> Int } }\npub fn answer -> Int = legacy . read 41\n";
    for (name, encoding) in [
        ("utf-8", PositionEncoding::Utf8),
        ("utf-16", PositionEncoding::Utf16),
    ] {
        let at = LineIndex::new(source)
            .try_locate_encoded(source.rfind("legacy . read").unwrap(), encoding)
            .unwrap();
        let end = LineIndex::new(source)
            .try_locate_encoded(source.len(), encoding)
            .unwrap();
        let input = [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"general":{"positionEncodings":[name]}}}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"seseragi","version":1,"text":source}}}),
            json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":{"line":at.line,"character":at.character}}}),
            json!({"jsonrpc":"2.0","id":3,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":{"line":end.line,"character":end.character}}}),
            json!({"jsonrpc":"2.0","id":4,"method":"textDocument/documentSymbol","params":{"textDocument":{"uri":uri}}}),
            json!({"jsonrpc":"2.0","id":5,"method":"textDocument/semanticTokens/full","params":{"textDocument":{"uri":uri}}}),
            json!({"jsonrpc":"2.0","id":6,"method":"textDocument/definition","params":{"textDocument":{"uri":uri},"position":{"line":at.line,"character":at.character}}}),
            json!({"jsonrpc":"2.0","id":7,"method":"shutdown"}),
            json!({"jsonrpc":"2.0","method":"exit"}),
        ];
        let messages = run_server(&input);
        assert!(response(&messages, 2)["result"]
            .to_string()
            .contains("Use current"));
        let completion = response(&messages, 3)["result"].as_array().unwrap();
        let owner = completion
            .iter()
            .find(|item| item["label"] == "legacy")
            .unwrap();
        assert_eq!(owner["kind"], 9);
        assert_eq!(owner["tags"], json!([1]));
        assert!(completion
            .iter()
            .filter(|item| item["label"]
                .as_str()
                .is_some_and(|name| name.ends_with("read")))
            .all(|item| item.get("tags").is_none()));
        let symbols = response(&messages, 4)["result"].as_array().unwrap();
        let owner = symbols
            .iter()
            .find(|item| item["name"] == "legacy")
            .unwrap();
        assert_eq!(owner["kind"], 3);
        assert_eq!(owner["tags"], json!([1]));
        assert!(response(&messages, 5)["result"]["data"]
            .as_array()
            .unwrap()
            .chunks(5)
            .any(|token| token[4].as_u64().unwrap() & 1 != 0));
        assert!(!response(&messages, 6)["result"].is_null());
        let facts = messages
            .iter()
            .filter(|message| message["method"] == "textDocument/publishDiagnostics")
            .flat_map(|message| message["params"]["diagnostics"].as_array().unwrap())
            .filter(|diagnostic| diagnostic["code"] == "SES-L0201")
            .collect::<Vec<_>>();
        assert_eq!(facts.len(), 1, "{facts:#?}");
        assert_eq!(
            facts[0]["range"]["start"],
            json!({"line":at.line,"character":at.character})
        );
        assert_eq!(facts[0]["tags"], json!([2]));
    }
}

const COMPLETION_LIBRARY: &str = r#"pub fn twice x: Int -> Int = x * 2
fn secret x: Int -> Int = x
pub type Shape =
  | Circle Int
  | Dot
pub opaque newtype Token = Int
pub trait Speak<A> {
  fn speak self: A -> String
}
pub deprecated "Use twice" since "0.2.0"
fn double x: Int -> Int = twice x
"#;

/// Completes at `|` in `src/main.ssrg`, with the library both beside it and in
/// a package that it depends on.
fn complete_beside_library(source: &str) -> Vec<Value> {
    let workspace = TempWorkspace::new();
    workspace.write("seseragi.toml", "[package]\nname=\"fixture/alias-completion\"\nversion=\"0.0.0\"\nlanguage=\">=0.1.0 <0.2.0\"\n[run]\nentry=\"main\"\ntarget=\"process\"\n[dependencies]\nshapes={package=\"fixture/shapes\",path=\"vendor/shapes\"}\n");
    workspace.write("vendor/shapes/seseragi.toml", "[package]\nname=\"fixture/shapes\"\nversion=\"1.0.0\"\nlanguage=\">=0.1.0 <0.2.0\"\n[exports]\n\".\"=\"lib\"\n");
    workspace.write("vendor/shapes/src/lib.ssrg", COMPLETION_LIBRARY);
    workspace.write("src/lib.ssrg", COMPLETION_LIBRARY);
    let offset = source.find('|').unwrap();
    let source = source.replacen('|', "", 1);
    // The lockfile is made from a program that parses.
    workspace.write(
        "src/main.ssrg",
        "import * as shapes from \"shapes\"\npub fn answer -> Int = shapes.twice 1\n",
    );
    let lock = seseragi_project::generate_lockfile(workspace.path()).unwrap();
    workspace.write("seseragi.lock", &seseragi_project::write_lockfile(&lock));
    let uri = file_uri(&workspace.path().join("src/main.ssrg"));
    let position = LineIndex::new(&source)
        .try_locate_encoded(offset, PositionEncoding::Utf16)
        .unwrap();
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{},"workspaceFolders":[{"uri":file_uri(workspace.path()),"name":"alias-completion"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"seseragi","version":1,"text":source}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":{"line":position.line,"character":position.character}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    response(&messages, 2)["result"].as_array().unwrap().clone()
}

fn labels(items: &[Value]) -> Vec<&str> {
    items
        .iter()
        .map(|item| item["label"].as_str().unwrap())
        .collect()
}

#[test]
fn an_alias_completes_the_public_names_of_a_project_module() {
    for specifier in ["./lib", "shapes"] {
        for member in ["lib.|", "lib.t|", "lib.|twice 1", "1 + lib.|"] {
            let items = complete_beside_library(&format!(
                "import * as lib from \"{specifier}\"\nlet value: Int = {member}\n"
            ));
            let mut names = labels(&items);
            names.sort_unstable();
            assert_eq!(
                names,
                ["Circle", "Dot", "Shape", "Speak", "Token", "double", "twice"],
                "{specifier} {member}"
            );
            let item = |name: &str| items.iter().find(|item| item["label"] == name).unwrap();
            assert_eq!(item("twice")["detail"], "twice arg1: Int -> Int");
            assert_eq!(item("twice")["kind"], 3);
            assert_eq!(item("Shape")["kind"], 7);
            assert_eq!(item("double")["tags"], json!([1]));
            assert!(item("double")["documentation"]
                .to_string()
                .contains("Use twice"));
            assert!(item("twice").get("tags").is_none());
        }
    }
}

#[test]
fn a_bare_name_completes_only_what_the_imports_bring_into_scope() {
    let has = |source: &str, name: &str| labels(&complete_beside_library(source)).contains(&name);

    // The right side is empty, as it is right after `=` is typed.
    let alias = "import * as lib from \"./lib\"\nlet value = |\n";
    assert!(has(alias, "lib"));
    for name in ["twice", "Shape", "Circle", "Dot", "Token", "lib.twice"] {
        assert!(!has(alias, name), "{name}");
    }
    let used = "import * as lib from \"./lib\"\nlet one = lib.twice 1\nlet value = 1 + |\n";
    assert!(!has(used, "twice"));
    assert!(!has(used, "lib.twice"));

    let named = "import { twice as double, Shape, Circle } from \"./lib\"\nlet value = |\n";
    for name in ["double", "Shape", "Circle"] {
        assert!(has(named, name), "{name}");
    }
    assert!(!has(named, "twice"));
    assert!(!has(named, "Dot"));
}

#[test]
fn path_package_member_completion_keeps_an_aliased_provider_owner_during_recovery() {
    let workspace = TempWorkspace::new();
    workspace.write("seseragi.toml", "[package]\nname=\"fixture/member-completion\"\nversion=\"0.0.0\"\nlanguage=\">=0.1.0 <0.2.0\"\n[run]\nentry=\"main\"\ntarget=\"process\"\n[dependencies]\nmodel={package=\"fixture/member-model\",path=\"vendor/model\"}\n");
    workspace.write("vendor/model/seseragi.toml", "[package]\nname=\"fixture/member-model\"\nversion=\"1.0.0\"\nlanguage=\">=0.1.0 <0.2.0\"\n[exports]\n\".\"=\"lib\"\n");
    workspace.write("vendor/model/src/lib.ssrg", "// provider 🙂\npub struct Box { value: Int }\nimpl Box {\n pub deprecated \"Use read\" fn old self: Box -> Int = self.value\n pub fn read self: Box -> Int = self.value\n}\n");
    let source = "import { Box as Container } from \"model\"\npub fn answer value: Container -> Int = value.old\n";
    workspace.write("src/main.ssrg", source);
    let lock = seseragi_project::generate_lockfile(workspace.path()).unwrap();
    workspace.write("seseragi.lock", &seseragi_project::write_lockfile(&lock));
    let uri = file_uri(&workspace.path().join("src/main.ssrg"));
    let editing = format!("{source}pub fn editing value: Container -> Int = value.");
    let position = LineIndex::new(&editing)
        .try_locate_encoded(editing.len(), PositionEncoding::Utf16)
        .unwrap();
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{},"workspaceFolders":[{"uri":file_uri(workspace.path()),"name":"member-completion"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"seseragi","version":1,"text":source}}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":2},"contentChanges":[{"text":editing}]}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":{"line":position.line,"character":position.character}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    let methods = response(&messages, 2)["result"].as_array().unwrap();
    assert_eq!(
        methods
            .iter()
            .map(|item| item["label"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["old", "read"],
        "{methods:#?}"
    );
    assert_eq!(
        methods[0]["data"]["identity"],
        "fixture/member-model@1.0.0::lib::Box::old"
    );
    assert_eq!(methods[0]["tags"], json!([1]));
    assert!(methods[0]["documentation"].to_string().contains("Use read"));
    assert!(methods[1].get("tags").is_none());
}

#[test]
fn namespace_completion_stays_scoped_inside_an_incomplete_nested_expression() {
    let uri = "file:///nested-completion.ssrg";
    let source = concat!(
        "// 🙂\n",
        "import * as html from \"std/web/html\"\n",
        "fn view -> html.Html<Never> =\n",
        "  html.main {\n",
        "    children: [\n",
        "      html.  \n",
    );
    let input = [
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {"general": {"positionEncodings": ["utf-16"]}}}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": uri, "languageId": "seseragi", "version": 1, "text": source
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/completion",
            "params": {
                "textDocument": {"uri": uri},
                "position": {"line": 5, "character": 13}
            }
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didChange",
            "params": {
                "textDocument": {"uri": uri, "version": 2},
                "contentChanges": [{"text": "import * as html from \"std/web/html\"\nfn view = unknown.\n"}]
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "textDocument/completion",
            "params": {
                "textDocument": {"uri": uri},
                "position": {"line": 1, "character": 18}
            }
        }),
        json!({"jsonrpc": "2.0", "id": 4, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ];

    let messages = run_server(&input);
    let nested = response(&messages, 2)["result"].as_array().unwrap();
    assert!(nested.iter().any(|item| item["label"] == "div"));
    assert!(nested.iter().any(|item| item["label"] == "span"));
    assert!(!nested.iter().any(|item| item["label"] == "Maybe"));
    assert!(!nested.iter().any(|item| item["label"] == "Monoid"));

    let unresolved = response(&messages, 3)["result"].as_array().unwrap();
    assert!(unresolved.is_empty(), "{unresolved:?}");
}

#[test]
fn expected_record_completion_uses_analysis_and_recovers_an_unclosed_record() {
    let uri = "file:///expected-record-completion.ssrg";
    let source = r##"import * as dom from "std/web/dom"
import * as html from "std/web/html"

type Mode = | Ready
type Action = | Reset
let initial_mode: Mode = Ready
fn update action: Action -> mode: Mode -> Mode = mode

pub effect fn main =
  dom.app {
    target: "#app",
    initial: initial_mode,
    update
  }
"##;
    let incomplete = r#"import * as dom from "std/web/dom"

pub effect fn main =
  dom.app {
"#;
    let lsp_position = |text: &str, byte_offset: usize| {
        let position = LineIndex::new(text)
            .try_locate_encoded(byte_offset, PositionEncoding::Utf16)
            .unwrap();
        json!({"line": position.line, "character": position.character})
    };
    let source_cursor = source.rfind("  }").expect("app record close") + 2;
    let value_cursor = source.rfind("initial_mode,").expect("record field value") + 4;
    let input = [
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {"general": {"positionEncodings": ["utf-16"]}}}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": uri, "languageId": "seseragi", "version": 1, "text": source
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/completion",
            "params": {
                "textDocument": {"uri": uri},
                "position": lsp_position(source, source_cursor)
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 5, "method": "textDocument/completion",
            "params": {
                "textDocument": {"uri": uri},
                "position": lsp_position(source, value_cursor)
            }
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didChange",
            "params": {
                "textDocument": {"uri": uri, "version": 2},
                "contentChanges": [{"text": incomplete}]
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "textDocument/completion",
            "params": {
                "textDocument": {"uri": uri},
                "position": lsp_position(incomplete, incomplete.len())
            }
        }),
        json!({"jsonrpc": "2.0", "id": 4, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ];

    let messages = run_server(&input);
    let complete = response(&messages, 2)["result"].as_array().unwrap();
    assert_eq!(complete.len(), 1, "{complete:?}");
    assert_eq!(complete[0]["label"], "view");
    assert_eq!(complete[0]["detail"], "Mode -> Html<Action>");
    assert_eq!(complete[0]["insertText"], "view: ");
    assert_eq!(complete[0]["kind"], 5);

    let value_completions = response(&messages, 5)["result"].as_array().unwrap();
    assert!(value_completions
        .iter()
        .any(|item| item["label"] == "initial_mode"));
    assert!(!value_completions
        .iter()
        .any(|item| item["data"]["kind"] == "expected-record-field"));

    let recovered = response(&messages, 3)["result"].as_array().unwrap();
    assert_eq!(
        recovered
            .iter()
            .map(|item| item["label"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["target", "initial", "update", "view"]
    );
}

#[test]
fn binary_serves_open_document_diagnostics_over_stdio() {
    let input = [
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {"general": {"positionEncodings": ["utf-16"]}}}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": "file:///human.ssrg", "languageId": "seseragi", "version": 1,
                "text": "// 🙂\npub let broken: Int =\n"
            }}
        }),
        json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ];
    let messages = run_server(&input);
    assert_eq!(
        messages[0]["result"]["capabilities"]["positionEncoding"],
        "utf-16"
    );
    assert_eq!(
        messages[0]["result"]["experimental"]["seseragi"]["protocolVersion"],
        1
    );
    assert_eq!(messages[1]["method"], "textDocument/publishDiagnostics");
    assert_eq!(messages[1]["params"]["uri"], "file:///human.ssrg");
    assert!(!messages[1]["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn binary_reports_unknown_name_in_a_valid_top_level_let_initializer() {
    let uri = "file:///product-e2e.ssrg";
    let input = [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {"textDocument": {
            "uri": uri, "languageId": "seseragi", "version": 1,
            "text": "let productE2eBroken = missingProductE2eName\n"
        }}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ];
    let messages = run_server(&input);
    let diagnostics = published(&messages, uri)["params"]["diagnostics"]
        .as_array()
        .unwrap();
    assert_eq!(diagnostics.len(), 1, "{diagnostics:#?}");
    assert_eq!(diagnostics[0]["code"], "SES-N0001");
    assert_eq!(
        diagnostics[0]["range"],
        json!({
            "start": {"line": 0, "character": 23},
            "end": {"line": 0, "character": 44}
        })
    );
}

#[test]
fn binary_formats_the_latest_document_with_the_shared_cli_formatter() {
    assert_document_formatting(
        include_str!("../../seseragi-formatter/tests/fixtures/canonical-layout.input.ssrg"),
        include_str!("../../seseragi-formatter/tests/fixtures/canonical-layout.expected.ssrg"),
    );
}

#[test]
fn binary_formats_dogfood_indentation_with_the_shared_formatter() {
    assert_document_formatting(
        include_str!("../../seseragi-formatter/tests/fixtures/dogfood-indentation.input.ssrg"),
        include_str!("../../seseragi-formatter/tests/fixtures/dogfood-indentation.expected.ssrg"),
    );
}

#[test]
fn binary_formats_nested_do_closers_once_and_preserves_recovery_documents() {
    assert_document_formatting(
        include_str!("../../seseragi-formatter/tests/fixtures/nested-do-closers.input.ssrg"),
        include_str!("../../seseragi-formatter/tests/fixtures/nested-do-closers.expected.ssrg"),
    );
}

fn assert_document_formatting(source: &str, expected: &str) {
    let uri = "file:///formatting.ssrg";
    let formatted = format_module(uri, source).expect("valid source");
    assert!(formatted.changed);
    assert_eq!(formatted.text, expected);

    for (encoding_name, encoding) in [
        ("utf-8", PositionEncoding::Utf8),
        ("utf-16", PositionEncoding::Utf16),
    ] {
        let input = [
            json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {
                    "capabilities": {
                        "general": {"positionEncodings": [encoding_name]}
                    }
                }
            }),
            json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": {"textDocument": {
                    "uri": uri, "languageId": "seseragi", "version": 1,
                    "text": source
                }}
            }),
            json!({
                "jsonrpc": "2.0", "id": 2, "method": "textDocument/formatting",
                "params": {
                    "textDocument": {"uri": uri},
                    "options": {"tabSize": 4, "insertSpaces": false}
                }
            }),
            json!({
                "jsonrpc": "2.0", "method": "textDocument/didChange",
                "params": {
                    "textDocument": {"uri": uri, "version": 2},
                    "contentChanges": [{"text": formatted.text.clone()}]
                }
            }),
            json!({
                "jsonrpc": "2.0", "id": 3, "method": "textDocument/formatting",
                "params": {
                    "textDocument": {"uri": uri},
                    "options": {"tabSize": 2, "insertSpaces": true}
                }
            }),
            json!({
                "jsonrpc": "2.0", "method": "textDocument/didChange",
                "params": {
                    "textDocument": {"uri": uri, "version": 3},
                    "contentChanges": [{"text": "pub let broken: Int =\n"}]
                }
            }),
            json!({
                "jsonrpc": "2.0", "id": 4, "method": "textDocument/formatting",
                "params": {
                    "textDocument": {"uri": uri},
                    "options": {"tabSize": 2, "insertSpaces": true}
                }
            }),
            json!({"jsonrpc": "2.0", "id": 5, "method": "shutdown"}),
            json!({"jsonrpc": "2.0", "method": "exit"}),
        ];

        let messages = run_server(&input);
        assert_eq!(
            response(&messages, 1)["result"]["capabilities"]["documentFormattingProvider"],
            true
        );

        let edits = response(&messages, 2)["result"].as_array().unwrap();
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0]["newText"], formatted.text);
        assert_eq!(
            edits[0]["range"]["start"],
            json!({"line": 0, "character": 0})
        );
        let end = LineIndex::new(source)
            .try_locate_encoded(source.len(), encoding)
            .unwrap();
        assert_eq!(
            edits[0]["range"]["end"],
            json!({"line": end.line, "character": end.character})
        );

        assert_eq!(response(&messages, 3)["result"], json!([]));
        assert_eq!(response(&messages, 4)["result"], json!([]));
        assert!(messages.iter().any(|message| {
            message["method"] == "textDocument/publishDiagnostics"
                && message["params"]["version"] == 3
                && message["params"]["diagnostics"]
                    .as_array()
                    .is_some_and(|diagnostics| !diagnostics.is_empty())
        }));
    }
}

#[test]
fn rename_honors_utf8_utf16_and_utf32_positions() {
    let uri = "file:///rename-position-encoding.ssrg";
    let source = concat!(
        "pub fn greet value: Int -> Int = value\n",
        "pub let result: Int = length \"🙂\" |> greet\n",
    );
    let definition = source.find("greet").unwrap();
    let reference = source.rfind("greet").unwrap();

    for (encoding_name, encoding) in [
        ("utf-8", PositionEncoding::Utf8),
        ("utf-16", PositionEncoding::Utf16),
        ("utf-32", PositionEncoding::Utf32),
    ] {
        let line_index = LineIndex::new(source);
        let request = line_index.try_locate_encoded(reference, encoding).unwrap();
        let definition_start = line_index.try_locate_encoded(definition, encoding).unwrap();
        let reference_start = line_index.try_locate_encoded(reference, encoding).unwrap();
        let input = [
            json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"capabilities": {
                    "general": {"positionEncodings": [encoding_name]}
                }}
            }),
            json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": {"textDocument": {
                    "uri": uri, "languageId": "seseragi", "version": 3, "text": source
                }}
            }),
            json!({
                "jsonrpc": "2.0", "id": 2, "method": "textDocument/rename",
                "params": {
                    "textDocument": {"uri": uri},
                    "position": {"line": request.line, "character": request.character},
                    "newName": "salute"
                }
            }),
            json!({"jsonrpc": "2.0", "id": 3, "method": "shutdown"}),
            json!({"jsonrpc": "2.0", "method": "exit"}),
        ];

        let messages = run_server(&input);
        assert_eq!(
            response(&messages, 1)["result"]["capabilities"]["positionEncoding"],
            encoding_name
        );
        let document_change = &response(&messages, 2)["result"]["documentChanges"][0];
        assert_eq!(document_change["textDocument"]["version"], 3);
        let edits = document_change["edits"].as_array().unwrap();
        assert_eq!(edits.len(), 2);
        assert!(edits.iter().any(|edit| {
            edit["range"]["start"]
                == json!({
                    "line": definition_start.line,
                    "character": definition_start.character
                })
        }));
        assert!(edits.iter().any(|edit| {
            edit["range"]["start"]
                == json!({
                    "line": reference_start.line,
                    "character": reference_start.character
                })
        }));
    }
}

#[test]
fn binary_serves_analysis_features_and_quick_fixes_over_stdio() {
    let uri = "file:///features.ssrg";
    let source = concat!(
        "// 🙂\n",
        "import * as html from \"std/web/html\"\n",
        "fn add left: Int -> right: Int -> Int = left + right\n",
        "let addOne: Int -> Int = add 1\n",
        "let page = html.\n",
    );
    let fixed_source = concat!(
        "pub struct User {\n",
        "  name: String,\n",
        "  score: Int,\n",
        "}\n",
        "\n",
        "let user: User = User { name: \"Aki\", score: 42 }\n",
        "let label: String = user.nmae\n",
    );
    let position = |line, character| json!({"line": line, "character": character});
    let input = [
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {
                "general": {"positionEncodings": ["utf-16"]},
                "textDocument": {
                    "hover": {"contentFormat": ["markdown", "plaintext"]},
                    "completion": {"completionItem": {
                        "documentationFormat": ["markdown", "plaintext"]
                    }},
                    "signatureHelp": {"signatureInformation": {
                        "documentationFormat": ["markdown", "plaintext"]
                    }}
                }
            }}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": uri, "languageId": "seseragi", "version": 1, "text": source
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/hover",
            "params": {"textDocument": {"uri": uri}, "position": position(3, 26)}
        }),
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "textDocument/completion",
            "params": {"textDocument": {"uri": uri}, "position": position(3, 30)}
        }),
        json!({
            "jsonrpc": "2.0", "id": 4, "method": "textDocument/signatureHelp",
            "params": {"textDocument": {"uri": uri}, "position": position(3, 30)}
        }),
        json!({
            "jsonrpc": "2.0", "id": 5, "method": "textDocument/definition",
            "params": {"textDocument": {"uri": uri}, "position": position(3, 26)}
        }),
        json!({
            "jsonrpc": "2.0", "id": 6, "method": "textDocument/semanticTokens/full",
            "params": {"textDocument": {"uri": uri}}
        }),
        json!({
            "jsonrpc": "2.0", "id": 10, "method": "textDocument/completion",
            "params": {"textDocument": {"uri": uri}, "position": position(4, 16)}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didChange",
            "params": {
                "textDocument": {"uri": uri, "version": 2},
                "contentChanges": [{"text": fixed_source}]
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 7, "method": "textDocument/codeAction",
            "params": {
                "textDocument": {"uri": uri},
                "range": {"start": position(0, 0), "end": position(7, 0)},
                "context": {"diagnostics": []}
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 8, "method": "textDocument/hover",
            "params": {"textDocument": {"uri": uri}, "position": position(99, 0)}
        }),
        json!({"jsonrpc": "2.0", "id": 9, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ];

    let messages = run_server(&input);
    let capabilities = &response(&messages, 1)["result"]["capabilities"];
    assert_eq!(capabilities["hoverProvider"], true);
    assert_eq!(capabilities["definitionProvider"], true);
    assert_eq!(capabilities["referencesProvider"], true);
    assert_eq!(capabilities["renameProvider"]["prepareProvider"], true);
    assert_eq!(capabilities["workspaceSymbolProvider"], true);
    assert!(
        capabilities["semanticTokensProvider"]["legend"]["tokenTypes"]
            .as_array()
            .is_some_and(|types| types.iter().any(|item| item == "operator"))
    );

    let hover = &response(&messages, 2)["result"];
    assert_eq!(hover["contents"]["kind"], "markdown");
    assert!(hover["contents"]["value"].as_str().is_some_and(|value| {
        value.contains("```seseragi\nadd\n  left: Int\n  -> right: Int\n  -> Int\n```")
            && value.contains("features.ssrg")
    }));

    let completions = response(&messages, 3)["result"].as_array().unwrap();
    assert!(completions.iter().any(|item| item["label"] == "addOne"));
    assert!(completions.iter().any(|item| item["label"] == "join"));
    let add = completions
        .iter()
        .find(|item| item["label"] == "add")
        .expect("function completion");
    assert!(add["detail"].as_str().is_some_and(|detail| {
        detail.contains("left: Int") && detail.contains("right: Int") && detail.ends_with("Int")
    }));
    assert_eq!(add["documentation"]["kind"], "markdown");
    assert!(add["documentation"]["value"]
        .as_str()
        .is_some_and(|value| value.starts_with('`') && value.contains("right: Int")));
    let add_one = completions
        .iter()
        .find(|item| item["label"] == "addOne")
        .expect("partial function completion");
    assert!(add_one["detail"]
        .as_str()
        .is_some_and(|detail| { detail.contains("arg1: Int") && detail.ends_with("Int") }));

    let signature = &response(&messages, 4)["result"];
    assert_eq!(signature["signatures"][0]["label"], add["detail"]);
    assert!(signature["signatures"][0]["label"]
        .as_str()
        .is_some_and(|label| !label.contains('`') && !label.contains('\n')));
    assert_eq!(
        signature["signatures"][0]["documentation"]["kind"],
        "markdown"
    );
    assert_eq!(signature["activeParameter"], 0);

    let definition = &response(&messages, 5)["result"];
    assert_eq!(definition["uri"], uri);
    assert_eq!(definition["range"]["start"], position(2, 3));

    assert!(!response(&messages, 6)["result"]["data"]
        .as_array()
        .unwrap()
        .is_empty());

    let namespace_completion = response(&messages, 10)["result"].as_array().unwrap();
    assert!(namespace_completion
        .iter()
        .any(|item| item["label"] == "div"));
    assert!(!namespace_completion
        .iter()
        .any(|item| item["label"] == "addOne"));

    let actions = response(&messages, 7)["result"].as_array().unwrap();
    assert!(actions
        .iter()
        .any(|action| { action["edit"]["changes"][uri][0]["newText"] == "name" }));
    assert!(response(&messages, 8)["result"].is_null());
}

#[test]
fn type_presentation_honors_plaintext_fallback_without_losing_structure() {
    let uri = "file:///type-presentation.ssrg";
    let source = concat!(
        "fn inspect options: { callback: (Int -> String), values: Array<Maybe<Int>> } -> Int = 1\n",
        "let inspectAgain = inspect\n",
    );
    let reference = source.rfind("inspect").expect("inspect reference");
    let position = LineIndex::new(source)
        .try_locate_encoded(reference, PositionEncoding::Utf16)
        .unwrap();
    let position = json!({"line": position.line, "character": position.character});
    let input = [
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {
                "general": {"positionEncodings": ["utf-16"]},
                "textDocument": {
                    "hover": {"contentFormat": ["plaintext", "markdown"]},
                    "completion": {"completionItem": {
                        "documentationFormat": ["plaintext"]
                    }},
                    "signatureHelp": {"signatureInformation": {
                        "documentationFormat": ["plaintext"]
                    }}
                }
            }}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": uri, "languageId": "seseragi", "version": 1, "text": source
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/hover",
            "params": {"textDocument": {"uri": uri}, "position": position}
        }),
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "textDocument/completion",
            "params": {"textDocument": {"uri": uri}, "position": position}
        }),
        json!({
            "jsonrpc": "2.0", "id": 4, "method": "textDocument/signatureHelp",
            "params": {"textDocument": {"uri": uri}, "position": position}
        }),
        json!({"jsonrpc": "2.0", "id": 5, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ];

    let messages = run_server(&input);
    let hover = &response(&messages, 2)["result"]["contents"];
    assert_eq!(hover["kind"], "plaintext");
    let hover_value = hover["value"].as_str().expect("plaintext hover");
    assert!(hover_value.contains("inspect\n  options: {"));
    assert!(hover_value.contains("callback: ("));
    assert!(hover_value.contains("values: Array<"));
    assert!(!hover_value.contains("```"));
    assert!(!hover_value.contains('`'));

    let completions = response(&messages, 3)["result"].as_array().unwrap();
    let inspect = completions
        .iter()
        .find(|item| item["label"] == "inspect")
        .expect("inspect completion");
    let compact = inspect["detail"].as_str().expect("compact detail");
    assert!(compact.contains("{ callback: (Int -> String), values: Array<Maybe<Int>> }"));
    assert!(!compact.contains('\n'));
    assert_eq!(inspect["documentation"]["kind"], "plaintext");
    assert!(inspect["documentation"]["value"]
        .as_str()
        .is_some_and(|value| value.starts_with(compact) && !value.contains('`')));

    let signature = &response(&messages, 4)["result"];
    assert_eq!(signature["signatures"][0]["label"], inspect["detail"]);
    assert_eq!(
        signature["signatures"][0]["documentation"]["kind"],
        "plaintext"
    );
}

#[test]
fn binary_resolves_reachable_workspace_imports_for_diagnostics_features_and_definitions() {
    let workspace = TempWorkspace::new();
    let main = concat!(
        "import { increment as next } from \"./domain\"\n",
        "pub fn run value: Int -> Int = next value\n",
    );
    let domain = "pub fn increment value: Int -> Int = value + 1\n";
    workspace.write("main.ssrg", main);
    workspace.write("domain.ssrg", domain);
    workspace.write("unrelated.ssrg", "pub let broken: Int = missing\n");

    let root_uri = file_uri(workspace.path());
    let main_uri = file_uri(&workspace.path().join("main.ssrg"));
    let domain_uri = file_uri(&workspace.path().join("domain.ssrg"));
    let imported = main.rfind("next value").unwrap();
    let imported_position = LineIndex::new(main)
        .try_locate_encoded(imported, PositionEncoding::Utf16)
        .unwrap();
    let import_original_position = LineIndex::new(main)
        .try_locate_encoded(main.find("increment").unwrap(), PositionEncoding::Utf16)
        .unwrap();
    let completion_position = LineIndex::new(main)
        .try_locate_encoded(main.len(), PositionEncoding::Utf16)
        .unwrap();
    let input = [
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "capabilities": {
                    "textDocument": {"hover": {"contentFormat": ["plaintext"]}}
                },
                "workspaceFolders": [{"uri": root_uri, "name": "fixture"}]
            }
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": main_uri, "languageId": "seseragi", "version": 1, "text": main
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/hover",
            "params": {"textDocument": {"uri": main_uri}, "position": {
                "line": imported_position.line, "character": imported_position.character
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "textDocument/definition",
            "params": {"textDocument": {"uri": main_uri}, "position": {
                "line": import_original_position.line,
                "character": import_original_position.character
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 4, "method": "textDocument/completion",
            "params": {"textDocument": {"uri": main_uri}, "position": {
                "line": completion_position.line, "character": completion_position.character
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 5, "method": "textDocument/references",
            "params": {
                "textDocument": {"uri": main_uri},
                "position": {
                    "line": import_original_position.line,
                    "character": import_original_position.character
                },
                "context": {"includeDeclaration": true}
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 6, "method": "textDocument/references",
            "params": {
                "textDocument": {"uri": main_uri},
                "position": {
                    "line": import_original_position.line,
                    "character": import_original_position.character
                },
                "context": {"includeDeclaration": false}
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 7, "method": "textDocument/prepareRename",
            "params": {"textDocument": {"uri": main_uri}, "position": {
                "line": import_original_position.line,
                "character": import_original_position.character
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 8, "method": "textDocument/rename",
            "params": {
                "textDocument": {"uri": main_uri},
                "position": {
                    "line": imported_position.line, "character": imported_position.character
                },
                "newName": "advance"
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 9, "method": "textDocument/rename",
            "params": {
                "textDocument": {"uri": main_uri},
                "position": {
                    "line": imported_position.line, "character": imported_position.character
                },
                "newName": "run"
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 10, "method": "workspace/symbol",
            "params": {"query": "INC"}
        }),
        json!({"jsonrpc": "2.0", "id": 11, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ];

    let messages = run_server(&input);
    let diagnostics = published(&messages, &main_uri)["params"]["diagnostics"]
        .as_array()
        .unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert!(published(&messages, &domain_uri)["params"]["diagnostics"]
        .as_array()
        .is_some_and(Vec::is_empty));

    let hover = response(&messages, 2)["result"]["contents"]["value"]
        .as_str()
        .expect("hover for imported function");
    assert!(hover.contains("increment"), "{hover}");
    let definition = &response(&messages, 3)["result"];
    assert_eq!(definition["uri"], domain_uri);
    assert_eq!(
        definition["range"]["start"],
        json!({"line": 0, "character": 7})
    );
    let references = response(&messages, 5)["result"].as_array().unwrap();
    assert!(references.iter().any(|location| {
        location["uri"] == domain_uri
            && location["range"]["start"] == json!({"line": 0, "character": 7})
    }));
    assert!(references
        .iter()
        .any(|location| location["uri"] == main_uri));
    assert!(response(&messages, 6)["result"]
        .as_array()
        .is_some_and(|locations| locations
            .iter()
            .all(|location| location["uri"] != domain_uri)));
    assert!(response(&messages, 4)["result"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item["label"] == "next")));

    let prepared = &response(&messages, 7)["result"];
    assert_eq!(prepared["placeholder"], "increment");
    assert_eq!(
        prepared["range"]["start"],
        json!({"line": 0, "character": 9})
    );

    let changes = response(&messages, 8)["result"]["documentChanges"]
        .as_array()
        .expect("atomic rename document changes");
    let main_changes = changes
        .iter()
        .find(|change| change["textDocument"]["uri"] == main_uri)
        .expect("consumer rename edits");
    assert_eq!(main_changes["textDocument"]["version"], 1);
    assert_eq!(
        main_changes["edits"].as_array().unwrap().len(),
        3,
        "{changes:#?}"
    );
    assert!(main_changes["edits"]
        .as_array()
        .unwrap()
        .iter()
        .all(|edit| edit["newText"] == "advance"));
    let domain_changes = changes
        .iter()
        .find(|change| change["textDocument"]["uri"] == domain_uri)
        .expect("definition rename edit");
    assert!(domain_changes["textDocument"]["version"].is_null());
    assert_eq!(domain_changes["edits"].as_array().unwrap().len(), 1);

    assert_eq!(response(&messages, 9)["error"]["code"], -32803);
    assert!(response(&messages, 9)["error"]["message"]
        .as_str()
        .is_some_and(|message| message.contains("conflicts with run")));

    let symbols = response(&messages, 10)["result"].as_array().unwrap();
    assert_eq!(symbols.len(), 1, "{symbols:#?}");
    assert_eq!(symbols[0]["name"], "increment");
    assert_eq!(symbols[0]["kind"], 12);
    assert_eq!(symbols[0]["location"]["uri"], domain_uri);
    assert!(symbols[0]["data"]["identity"]
        .as_str()
        .is_some_and(|identity| identity.ends_with("::increment")));
}

#[test]
fn workspace_operations_preserve_namespaces_reexports_scopes_traits_and_operators() {
    let workspace = TempWorkspace::new();
    let main = concat!(
        "import { Inspect, Ticket, score } from \"./domain\"\n",
        "import * as domain from \"./domain\"\n",
        "import { operator <+> } from \"./operators\"\n",
        "import * as evidence from \"./instances\"\n",
        "\n",
        "pub fn total ticket: Ticket -> Int =\n",
        "  domain.score ticket\n",
        "\n",
        "pub let combined: Int = 1 <+> 2\n",
    );
    let domain = concat!(
        "pub type Ticket =\n",
        "  | Ticket Int\n",
        "\n",
        "pub trait Inspect<A> {\n",
        "  fn inspect value: A -> String\n",
        "}\n",
        "\n",
        "pub fn score ticket: Ticket -> Int =\n",
        "  match ticket {\n",
        "    Ticket value -> value\n",
        "  }\n",
        "\n",
        "pub fn make -> Ticket = Ticket 1\n",
        "\n",
        "fn shadow score: Int -> Int = score\n",
    );
    let operators = concat!(
        "pub operator infixl 4 <+> left: Int -> right: Int -> Int =\n",
        "  left + right\n",
    );
    let instances = concat!(
        "import { Inspect, Ticket } from \"./domain\"\n",
        "type Envelope = | Envelope Ticket\n",
        "instance Inspect<Envelope> {\n",
        "  fn inspect value: Envelope -> String = \"ticket\"\n",
        "}\n",
    );
    workspace.write("main.ssrg", main);
    workspace.write("domain.ssrg", domain);
    workspace.write("operators.ssrg", operators);
    workspace.write("instances.ssrg", instances);

    let position = |source: &str, offset: usize| {
        let position = LineIndex::new(source)
            .try_locate_encoded(offset, PositionEncoding::Utf16)
            .unwrap();
        json!({"line": position.line, "character": position.character})
    };
    let root_uri = file_uri(workspace.path());
    let main_uri = file_uri(&workspace.path().join("main.ssrg"));
    let domain_uri = file_uri(&workspace.path().join("domain.ssrg"));
    let operators_uri = file_uri(&workspace.path().join("operators.ssrg"));
    let instances_uri = file_uri(&workspace.path().join("instances.ssrg"));
    let type_position = position(domain, domain.find("-> Ticket").unwrap() + 3);
    let constructor_position = position(domain, domain.rfind("Ticket 1").unwrap());
    let score_position = position(main, main.find("domain.score").unwrap() + 7);
    let operator_position = position(main, main.rfind("<+>").unwrap());
    let trait_position = position(domain, domain.find("trait Inspect").unwrap() + 6);
    let input = [
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {}, "workspaceFolders": [{
                "uri": root_uri, "name": "semantic-operations"
            }]}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": main_uri, "languageId": "seseragi", "version": 1, "text": main
            }}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": domain_uri, "languageId": "seseragi", "version": 7,
                "text": domain
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/references",
            "params": {"textDocument": {"uri": domain_uri}, "position": type_position,
                "context": {"includeDeclaration": true}}
        }),
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "textDocument/references",
            "params": {"textDocument": {"uri": domain_uri}, "position": constructor_position,
                "context": {"includeDeclaration": true}}
        }),
        json!({
            "jsonrpc": "2.0", "id": 4, "method": "textDocument/references",
            "params": {"textDocument": {"uri": main_uri}, "position": score_position,
                "context": {"includeDeclaration": true}}
        }),
        json!({
            "jsonrpc": "2.0", "id": 5, "method": "textDocument/references",
            "params": {"textDocument": {"uri": domain_uri}, "position": trait_position,
                "context": {"includeDeclaration": true}}
        }),
        json!({
            "jsonrpc": "2.0", "id": 6, "method": "textDocument/rename",
            "params": {"textDocument": {"uri": main_uri}, "position": operator_position,
                "newName": "<^>"}
        }),
        json!({
            "jsonrpc": "2.0", "id": 7, "method": "workspace/symbol",
            "params": {"query": "ticket"}
        }),
        json!({
            "jsonrpc": "2.0", "id": 8, "method": "textDocument/rename",
            "params": {"textDocument": {"uri": main_uri}, "position": score_position,
                "newName": "total"}
        }),
        json!({
            "jsonrpc": "2.0", "id": 9, "method": "workspace/symbol",
            "params": {"query": "shadow"}
        }),
        json!({
            "jsonrpc": "2.0", "id": 10, "method": "textDocument/rename",
            "params": {"textDocument": {"uri": main_uri}, "position": score_position,
                "newName": "points"}
        }),
        json!({"jsonrpc": "2.0", "id": 11, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ];

    let messages = run_server(&input);
    for uri in [&main_uri, &domain_uri, &operators_uri, &instances_uri] {
        let diagnostics = &published(&messages, uri)["params"]["diagnostics"];
        let facts = diagnostics.as_array().unwrap();
        if uri == &domain_uri {
            assert_eq!(facts.len(), 1, "{uri}: {diagnostics:#?}");
            assert_eq!(facts[0]["code"], "SES-L0303");
            assert!(facts[0]["relatedInformation"][0]["message"]
                .as_str()
                .unwrap()
                .contains("shadow"));
        } else if uri == &main_uri {
            // Nothing in main refers to `evidence` or selects its instance.
            assert_eq!(facts.len(), 1, "{uri}: {diagnostics:#?}");
            assert_eq!(facts[0]["code"], "SES-L0302");
            assert_eq!(
                facts[0]["range"]["start"],
                json!({"line": 3, "character": 12})
            );
        } else {
            assert!(facts.is_empty(), "{uri}: {diagnostics:#?}");
        }
    }

    let type_references = response(&messages, 2)["result"].as_array().unwrap();
    assert!(type_references.iter().any(|location| {
        location["uri"] == domain_uri
            && location["range"]["start"] == json!({"line": 12, "character": 15})
    }));
    let constructor_references = response(&messages, 3)["result"].as_array().unwrap();
    assert!(constructor_references.iter().any(|location| {
        location["uri"] == domain_uri
            && location["range"]["start"] == json!({"line": 12, "character": 24})
    }));
    assert!(!type_references.iter().any(|location| {
        location["uri"] == domain_uri
            && location["range"]["start"] == json!({"line": 12, "character": 24})
    }));
    assert!(!constructor_references.iter().any(|location| {
        location["uri"] == domain_uri
            && location["range"]["start"] == json!({"line": 12, "character": 15})
    }));

    let score_references = response(&messages, 4)["result"].as_array().unwrap();
    assert!(score_references
        .iter()
        .any(|location| location["uri"] == main_uri));
    assert!(!score_references.iter().any(|location| {
        location["uri"] == domain_uri
            && location["range"]["start"] == json!({"line": 14, "character": 10})
    }));

    let trait_references = response(&messages, 5)["result"].as_array().unwrap();
    assert!(trait_references.iter().any(|location| {
        location["uri"] == domain_uri
            && location["range"]["start"] == json!({"line": 3, "character": 10})
    }));
    assert!(trait_references.iter().any(|location| {
        location["uri"] == instances_uri
            && location["range"]["start"] == json!({"line": 2, "character": 9})
    }));

    let operator_changes = response(&messages, 6)["result"]["documentChanges"]
        .as_array()
        .unwrap_or_else(|| panic!("operator rename: {:#?}", response(&messages, 6)));
    assert_eq!(operator_changes.len(), 2, "{operator_changes:#?}");
    assert!(operator_changes
        .iter()
        .any(|change| change["textDocument"]["uri"] == operators_uri));
    assert!(operator_changes
        .iter()
        .any(|change| change["textDocument"]["uri"] == main_uri));

    let workspace_symbols = response(&messages, 7)["result"].as_array().unwrap();
    assert!(workspace_symbols
        .iter()
        .any(|symbol| { symbol["name"] == "Ticket" && symbol["data"]["namespace"] == "type" }));
    assert!(workspace_symbols
        .iter()
        .any(|symbol| { symbol["name"] == "Ticket" && symbol["data"]["namespace"] == "value" }));
    assert!(workspace_symbols.windows(2).all(|pair| {
        pair[0]["data"]["namespace"].as_str() <= pair[1]["data"]["namespace"].as_str()
    }));

    assert_eq!(response(&messages, 8)["error"]["code"], -32803);
    assert!(response(&messages, 8)["error"]["message"]
        .as_str()
        .is_some_and(|message| message.contains("conflicts with total")));

    let private_symbols = response(&messages, 9)["result"].as_array().unwrap();
    assert_eq!(private_symbols.len(), 1, "{private_symbols:#?}");
    assert_eq!(private_symbols[0]["name"], "shadow");
    assert_eq!(private_symbols[0]["location"]["uri"], domain_uri);

    let score_changes = response(&messages, 10)["result"]["documentChanges"]
        .as_array()
        .expect("namespace member rename edits");
    let main_score_edits = score_changes
        .iter()
        .find(|change| change["textDocument"]["uri"] == main_uri)
        .expect("consumer namespace member edit")["edits"]
        .as_array()
        .unwrap();
    assert!(
        main_score_edits.iter().any(|edit| {
            edit["range"]["start"] == json!({"line": 6, "character": 9})
                && edit["range"]["end"] == json!({"line": 6, "character": 14})
                && edit["newText"] == "points"
        }),
        "{main_score_edits:#?}"
    );
}

#[test]
fn workspace_orphan_instances_report_the_actual_owner_and_source_range() {
    let workspace = TempWorkspace::new();
    workspace.write(
        "domain.ssrg",
        "pub type Ticket = | Ticket Int\npub trait Inspect<A> { fn inspect value: A -> String }\n",
    );
    let source = concat!(
        "// 雫🙂\n",
        "import { Inspect, Ticket } from \"./domain\"\n",
        "instance Inspect<Ticket> { fn inspect value: Ticket -> String = \"ticket\" }\n",
    );
    workspace.write("main.ssrg", source);
    let uri = file_uri(&workspace.path().join("main.ssrg"));
    let messages = run_server(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "capabilities": {}, "workspaceFolders": [{
                "uri": file_uri(workspace.path()), "name": "orphan-instance"
            }]
        }}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": uri, "languageId": "seseragi", "version": 1, "text": source}
        }}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ]);
    let diagnostics = published(&messages, &uri)["params"]["diagnostics"]
        .as_array()
        .unwrap();
    let orphan = diagnostics
        .iter()
        .find(|diagnostic| diagnostic["data"]["messageKey"] == "trait.instance-orphan")
        .expect("orphan instance diagnostic");
    assert_eq!(orphan["code"], "SES-T0202");
    assert_eq!(orphan["range"]["start"], json!({"line": 2, "character": 0}));
    assert_eq!(
        orphan["relatedInformation"][0]["location"]["uri"],
        workspace
            .path()
            .join("main.ssrg")
            .canonicalize()
            .unwrap()
            .to_str()
            .unwrap()
    );
    assert!(orphan["relatedInformation"][0]["message"]
        .as_str()
        .unwrap()
        .contains("workspace/domain::Ticket"));
}

#[test]
fn binary_loads_the_canonical_playground_web_package() {
    let package = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("examples/samples/project-flow-app")
        .canonicalize()
        .unwrap();
    let main_path = package.join("src/main.ssrg");
    let app_path = package.join("src/app.ssrg");
    let main = fs::read_to_string(&main_path).unwrap();
    let imported = main.rfind("create ()").unwrap();
    let position = LineIndex::new(&main)
        .try_locate_encoded(imported, PositionEncoding::Utf16)
        .unwrap();
    let root_uri = file_uri(&package);
    let main_uri = file_uri(&main_path);
    let app_uri = file_uri(&app_path);
    let input = [
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {}, "workspaceFolders": [{
                "uri": root_uri, "name": "project-flow-app"
            }]}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": main_uri, "languageId": "seseragi", "version": 1, "text": main
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/definition",
            "params": {"textDocument": {"uri": main_uri}, "position": {
                "line": position.line, "character": position.character
            }}
        }),
        json!({"jsonrpc": "2.0", "id": 3, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ];

    let messages = run_server(&input);
    let diagnostics = published(&messages, &main_uri)["params"]["diagnostics"]
        .as_array()
        .unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(response(&messages, 2)["result"]["uri"], app_uri);
}

#[test]
fn workspace_references_and_rename_follow_reexported_symbols() {
    let workspace = TempWorkspace::new();
    workspace.write(
        "seseragi.toml",
        concat!(
            "[package]\n",
            "name = \"fixture/reexport\"\n",
            "version = \"0.0.0\"\n",
            "language = \">=0.1.0 <0.2.0\"\n\n",
            "[run]\n",
            "entry = \"main\"\n",
            "target = \"process\"\n",
        ),
    );
    let main = concat!(
        "import { userId } from \"./facade\"\n",
        "pub let current: Int = userId 42\n",
    );
    workspace.write("src/main.ssrg", main);
    workspace.write(
        "src/facade.ssrg",
        "pub import { userId } from \"./model/user\"\n",
    );
    workspace.write(
        "src/model/user.ssrg",
        "pub fn userId value: Int -> Int = value\n",
    );
    let package = workspace.path();
    let main_path = package.join("src/main.ssrg");
    let facade_path = package.join("src/facade.ssrg");
    let model_path = package.join("src/model/user.ssrg");
    let offset = main.rfind("userId 42").unwrap();
    let position = LineIndex::new(&main)
        .try_locate_encoded(offset, PositionEncoding::Utf16)
        .unwrap();
    let root_uri = file_uri(&package);
    let main_uri = file_uri(&main_path);
    let facade_uri = file_uri(&facade_path);
    let model_uri = file_uri(&model_path);
    let input = [
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {}, "workspaceFolders": [{
                "uri": root_uri, "name": "modules-reexport-run"
            }]}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": main_uri, "languageId": "seseragi", "version": 1, "text": main
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/references",
            "params": {
                "textDocument": {"uri": main_uri},
                "position": {"line": position.line, "character": position.character},
                "context": {"includeDeclaration": true}
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "textDocument/rename",
            "params": {
                "textDocument": {"uri": main_uri},
                "position": {"line": position.line, "character": position.character},
                "newName": "createUserId"
            }
        }),
        json!({"jsonrpc": "2.0", "id": 4, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ];

    let messages = run_server(&input);
    let references = response(&messages, 2)["result"].as_array().unwrap();
    for uri in [&main_uri, &facade_uri, &model_uri] {
        assert!(
            references.iter().any(|location| location["uri"] == *uri),
            "missing {uri}: {references:#?}"
        );
    }
    let changes = response(&messages, 3)["result"]["documentChanges"]
        .as_array()
        .unwrap();
    for uri in [&main_uri, &facade_uri, &model_uri] {
        assert!(
            changes
                .iter()
                .any(|change| change["textDocument"]["uri"] == *uri),
            "missing {uri}: {changes:#?}"
        );
    }
}

/// A package whose `main` uses `domain` through a namespace import, whose
/// `named` and `renamed` import names from it, and whose `both` does both.
struct RenamePackage {
    _workspace: TempWorkspace,
    files: Vec<(&'static str, String, String)>,
}

impl RenamePackage {
    const DOMAIN: &'static str = concat!(
        "pub struct Box { v: Int }\n",
        "pub type Color = | Red | Green Int\n",
        "pub trait Render<A> { fn render value: A -> String }\n",
        "instance Render<Box> { fn render value: Box -> String = \"b\" }\n",
        "pub fn shown x: Int -> String = \"x\"\n",
        "pub fn box v: Int -> Box = Box { v: v }\n",
        "pub newtype Tag = Int\n",
        "pub fn number tag: Tag -> Int = match tag { Tag value -> value }\n",
    );
    const MAIN: &'static str = concat!(
        "import * as domain from \"./domain\"\n",
        "import { b } from \"./renamed\"\n",
        "import { c } from \"./named\"\n",
        "import { e } from \"./both\"\n",
        "struct Local { n: Int }\n",
        "instance domain.Render<Local> { fn render value: Local -> String = \"l\" }\n",
        "pub fn a x: domain.Box -> String = domain.shown 1\n",
        "pub fn spaced x: domain . Box -> String = domain . shown 1\n",
        "pub fn size x: domain.Color -> Int = match x {\n",
        "  domain.Red -> 1\n",
        "  domain.Green n -> n\n",
        "}\n",
        "pub fn drawn x: domain.Box -> String = domain.Render.render x\n",
        "pub fn retag tag: domain.Tag -> domain.Tag = domain.Tag 1\n",
        "pub effect fn main = println `${a (domain.box 1)}${b 1}${c 1}${e 1}`\n",
    );
    const NAMED: &'static str = concat!(
        "import { shown } from \"./domain\"\n",
        "import { Tag } from \"./domain\"\n",
        "pub fn c x: Int -> String = shown x\n",
        "pub fn tag x: Int -> Tag = Tag x\n",
    );
    const RENAMED: &'static str = concat!(
        "import { shown as s } from \"./domain\"\n",
        "import { Tag as Mark } from \"./domain\"\n",
        "pub fn b x: Int -> String = s x\n",
        "pub fn mark x: Int -> Mark = Mark x\n",
    );

    const BOTH: &'static str = concat!(
        "import { shown, Render } from \"./domain\"\n",
        "import * as d from \"./domain\"\n",
        "pub fn e x: Int -> String = shown x\n",
        "pub fn f x: Int -> String = d.shown x\n",
        "pub fn g<A> x: A -> String where d.Render<A> = d.Render.render x\n",
        "pub fn h<A> x: A -> String where Render<A> = Render.render x\n",
    );

    fn new() -> Self {
        let workspace = TempWorkspace::new();
        workspace.write(
            "seseragi.toml",
            concat!(
                "[package]\n",
                "name = \"fixture/rename\"\n",
                "version = \"0.0.0\"\n",
                "language = \">=0.1.0 <0.2.0\"\n\n",
                "[run]\n",
                "entry = \"main\"\n",
                "target = \"process\"\n",
            ),
        );
        let files = [
            ("domain", Self::DOMAIN),
            ("main", Self::MAIN),
            ("named", Self::NAMED),
            ("renamed", Self::RENAMED),
            ("both", Self::BOTH),
        ]
        .map(|(name, source)| {
            let path = format!("src/{name}.ssrg");
            workspace.write(&path, source);
            let uri = file_uri(&workspace.path().join(path));
            (name, uri, source.to_owned())
        })
        .to_vec();
        Self {
            _workspace: workspace,
            files,
        }
    }

    fn file(&self, name: &str) -> &(&'static str, String, String) {
        self.files.iter().find(|file| file.0 == name).unwrap()
    }

    /// The result of `method` at `offset` bytes into `needle` in `file`.
    fn request(
        &self,
        method: &str,
        (file, needle, offset): (&str, &str, usize),
        extra: Value,
    ) -> Value {
        let (_, uri, source) = self.file(file);
        let mut params = json!({
            "textDocument": {"uri": uri}, "position": position_of(source, needle, offset)
        });
        for (key, value) in extra.as_object().unwrap() {
            params[key] = value.clone();
        }
        let mut input = vec![json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {}, "workspaceFolders": [{
                "uri": file_uri(self._workspace.path()), "name": "rename"
            }]}
        })];
        input.extend(self.files.iter().map(|(_, uri, source)| {
            json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
                "textDocument": {
                    "uri": uri, "languageId": "seseragi", "version": 1, "text": source
                }
            }})
        }));
        input.extend([
            json!({
                "jsonrpc": "2.0", "id": 2, "method": format!("textDocument/{method}"),
                "params": params
            }),
            json!({"jsonrpc": "2.0", "id": 3, "method": "shutdown"}),
            json!({"jsonrpc": "2.0", "method": "exit"}),
        ]);
        response(&run_server(&input), 2)["result"].clone()
    }

    /// The text at each range, with the file it is in.
    fn texts(&self, locations: &Value) -> Vec<String> {
        let mut texts = locations
            .as_array()
            .unwrap()
            .iter()
            .map(|location| {
                let (name, _, source) = self
                    .files
                    .iter()
                    .find(|file| location["uri"] == file.1)
                    .unwrap();
                let range = byte_range(source, &location["range"]);
                format!("{name}: {}", &source[range])
            })
            .collect::<Vec<_>>();
        texts.sort();
        texts
    }

    /// Renames at a position, and checks the whole text of every file: each
    /// pair in `changed` replaces text of one file, and the rest stays.
    fn assert_rename(
        &self,
        at: (&str, &str, usize),
        new_name: &str,
        changed: &[(&str, &str, &str)],
    ) {
        let result = self.request("rename", at, json!({"newName": new_name}));
        for (name, uri, source) in &self.files {
            let mut actual = source.clone();
            let changes = result["documentChanges"]
                .as_array()
                .unwrap_or_else(|| panic!("{at:?}: {result:#?}"));
            let mut edits = changes
                .iter()
                .filter(|change| change["textDocument"]["uri"] == *uri)
                .flat_map(|change| change["edits"].as_array().unwrap())
                .map(|edit| byte_range(source, &edit["range"]))
                .collect::<Vec<_>>();
            edits.sort_by_key(|range| std::cmp::Reverse(range.start));
            for range in edits {
                actual.replace_range(range, new_name);
            }
            let mut expected = source.clone();
            for (_, before, after) in changed.iter().filter(|change| change.0 == *name) {
                assert!(expected.contains(before), "{name}: {before}");
                expected = expected.replace(before, after);
            }
            assert_eq!(actual, expected, "{at:?} in {name}");
        }
    }
}

fn byte_range(source: &str, range: &Value) -> std::ops::Range<usize> {
    // The sources are ASCII, so a UTF-16 column is a byte column.
    let offset = |position: &Value| {
        let line = position["line"].as_u64().unwrap() as usize;
        let start = source.split_inclusive('\n').take(line).map(str::len);
        start.sum::<usize>() + position["character"].as_u64().unwrap() as usize
    };
    offset(&range["start"])..offset(&range["end"])
}

#[test]
fn rename_through_a_namespace_import_keeps_the_import() {
    let package = RenamePackage::new();
    let shown = [
        ("domain", "fn shown", "fn display"),
        ("main", "domain.shown", "domain.display"),
        ("main", "domain . shown", "domain . display"),
        ("named", "shown", "display"),
        ("renamed", "shown as s", "display as display"),
        ("renamed", "= s x", "= display x"),
        ("both", "shown", "display"),
    ];
    for at in [
        ("domain", "shown x", 0),
        ("main", "domain.shown", 7),
        ("main", ". shown", 2),
        ("named", "shown }", 0),
        ("both", "shown, ", 0),
        ("both", "d.shown", 2),
    ] {
        package.assert_rename(at, "display", &shown);
    }
    package.assert_rename(
        ("domain", "Box {", 0),
        "Crate",
        &[
            ("domain", "Box", "Crate"),
            ("main", "domain.Box", "domain.Crate"),
            ("main", "domain . Box", "domain . Crate"),
        ],
    );
    package.assert_rename(
        ("domain", "Green Int", 0),
        "Lime",
        &[
            ("domain", "Green Int", "Lime Int"),
            ("main", "domain.Green", "domain.Lime"),
        ],
    );
    package.assert_rename(
        ("domain", "Render<A>", 0),
        "Draw",
        &[
            ("domain", "Render<", "Draw<"),
            ("main", "domain.Render", "domain.Draw"),
            ("both", "Render", "Draw"),
        ],
    );
}

#[test]
fn rename_of_a_newtype_changes_its_type_and_its_constructor() {
    let package = RenamePackage::new();
    let tag = [
        ("domain", "Tag", "Label"),
        ("main", "domain.Tag", "domain.Label"),
        ("named", "Tag", "Label"),
        ("renamed", "Tag as Mark", "Label as Label"),
        ("renamed", "-> Mark = Mark", "-> Label = Label"),
    ];
    for at in [
        ("domain", "Tag = Int", 0),
        ("domain", "Tag -> Int", 0),
        ("domain", "Tag value", 0),
        ("main", "domain.Tag ->", 7),
        ("main", "domain.Tag 1", 7),
        ("named", "Tag }", 0),
        ("named", "Tag x", 0),
    ] {
        package.assert_rename(at, "Label", &tag);
    }
    let extra = json!({"context": {"includeDeclaration": true}});
    let of_type = package.request("references", ("main", "domain.Tag ->", 7), extra.clone());
    let of_constructor = package.request("references", ("domain", "Tag value", 0), extra);
    assert_eq!(package.texts(&of_type), package.texts(&of_constructor));
    assert_eq!(of_type.as_array().unwrap().len(), 13);
    let highlights = package.request("documentHighlight", ("main", "domain.Tag 1", 7), json!({}));
    assert_eq!(highlights.as_array().unwrap().len(), 3);
}

#[test]
fn rename_keeps_a_type_and_its_constructor_of_the_same_name_apart() {
    let source = "type Shape = | Shape Int\nfn size x: Shape -> Int = match x { Shape n -> n }\n";
    assert_eq!(
        renamed(source, "Shape =", "Form").as_deref(),
        Ok("type Form = | Shape Int\nfn size x: Form -> Int = match x { Shape n -> n }\n")
    );
    assert_eq!(
        renamed(source, "Shape n", "Form").as_deref(),
        Ok("type Shape = | Form Int\nfn size x: Shape -> Int = match x { Form n -> n }\n")
    );
}

#[test]
fn rename_of_a_newtype_stops_when_either_name_is_taken() {
    let source = "newtype Tag = Int\ntype Other = | Label Int\nlet made: Tag = Tag 1\n";
    assert!(renamed(source, "Tag =", "Label").is_err());
}

#[test]
fn rename_leaves_the_receiver_but_changes_a_usual_parameter_named_self() {
    let source = "struct Box { value: Int }\nimpl Box {\n  fn open self: Box -> Int = self.value\n  operator + self -> other: Int -> Int = self.value + other\n}\nlet twice: Int -> Int = \\self -> self * 2\nfn next self: Int -> Int = self + 1\n";
    let rename = |at| {
        session(
            source,
            json!({}),
            &[
                (
                    "textDocument/prepareRename",
                    json!({"position": position_of(source, at, 0)}),
                ),
                (
                    "textDocument/rename",
                    json!({"position": position_of(source, at, 0), "newName": "item"}),
                ),
            ],
        )
    };
    for at in [
        "self: Box",
        "self.value\n  op",
        "self -> other",
        "self.value + other",
    ] {
        for answer in rename(at) {
            assert_eq!(answer["result"], Value::Null, "{at}: {answer:#}");
        }
    }
    assert_eq!(
        renamed(source, "self * 2", "item").as_deref(),
        Ok(source
            .replace("self -> self * 2", "item -> item * 2")
            .as_str())
    );
    assert_eq!(
        renamed(source, "self + 1", "item").as_deref(),
        Ok(source
            .replace("self: Int -> Int = self", "item: Int -> Int = item")
            .as_str())
    );
}

#[test]
fn rename_of_a_trait_method_keeps_its_type_arguments() {
    let source = "trait Tag<A> {\n  fn tag value: A -> Int\n}\ninstance Tag<Int> {\n  fn tag value: Int -> Int = value\n}\nlet a = tag<Int> 1\nlet b = Tag.tag<Int> 1\nlet c = tag 1\n";
    let expected = source
        .replace("fn tag", "fn mark")
        .replace("= tag", "= mark")
        .replace("Tag.tag", "Tag.mark");
    for at in ["tag value: A", "tag<Int> 1\nlet b", "tag 1"] {
        assert_eq!(
            renamed(source, at, "mark").as_deref(),
            Ok(expected.as_str())
        );
    }
}

#[test]
fn rename_of_a_trait_method_follows_its_instances() {
    let package = RenamePackage::new();
    let render = [
        ("domain", "fn render", "fn draw"),
        ("main", "fn render", "fn draw"),
        ("main", "Render.render", "Render.draw"),
        ("both", "Render.render", "Render.draw"),
    ];
    for at in [
        ("domain", "render value: A", 0),
        ("domain", "render value: Box", 0),
        ("main", "render value: Local", 0),
        ("main", "Render.render", 7),
    ] {
        package.assert_rename(at, "draw", &render);
    }
    let definition = package.request("definition", ("main", "render value: Local", 0), json!({}));
    assert_eq!(definition["uri"], package.file("domain").1);
    assert_eq!(
        definition["range"]["start"],
        position_of(RenamePackage::DOMAIN, "render value: A", 0)
    );
}

#[test]
fn rename_starts_only_at_the_name_itself() {
    let package = RenamePackage::new();
    let prepared = package.request("prepareRename", ("main", "domain.shown", 9), json!({}));
    assert_eq!(prepared["placeholder"], "shown");
    assert_eq!(
        prepared["range"]["start"],
        position_of(RenamePackage::MAIN, "domain.shown", 7)
    );
    // The qualifier, the alias, and `*` do not name what the module exports.
    for at in [
        ("main", "domain.shown", 2),
        ("main", "domain from", 0),
        ("main", "* as", 0),
    ] {
        let prepared = package.request("prepareRename", at, json!({}));
        assert_eq!(prepared, Value::Null, "{at:?}");
        let renamed = package.request("rename", at, json!({"newName": "other"}));
        assert_eq!(renamed, Value::Null, "{at:?}");
    }
}

#[test]
fn references_through_a_namespace_import_are_the_names_alone() {
    let package = RenamePackage::new();
    let references = package.request(
        "references",
        ("domain", "shown x", 0),
        json!({"context": {"includeDeclaration": true}}),
    );
    assert_eq!(
        package.texts(&references),
        [
            "both: shown",
            "both: shown",
            "both: shown",
            "domain: shown",
            "main: shown",
            "main: shown",
            "named: shown",
            "named: shown",
            "renamed: s",
            "renamed: s",
            "renamed: shown",
        ]
    );
    let highlights = package.request("documentHighlight", ("main", "domain.Box", 7), json!({}));
    let starts = highlights
        .as_array()
        .unwrap()
        .iter()
        .map(|highlight| highlight["range"]["start"].clone())
        .collect::<Vec<_>>();
    assert_eq!(
        starts,
        [
            position_of(RenamePackage::MAIN, "x: domain.Box", 10),
            position_of(RenamePackage::MAIN, "domain . Box", 9),
            position_of(RenamePackage::MAIN, "drawn x: domain.Box", 16),
        ]
    );
}

/// The trait in a qualified constraint leads to its declaration, as the
/// trait in a plain constraint does.
#[test]
fn definition_follows_the_trait_in_a_qualified_constraint() {
    let workspace = TempWorkspace::new();
    workspace.write(
        "seseragi.toml",
        concat!(
            "[package]\n",
            "name = \"fixture/constraint\"\n",
            "version = \"0.0.0\"\n",
            "language = \">=0.1.0 <0.2.0\"\n\n",
            "[run]\n",
            "entry = \"main\"\n",
            "target = \"process\"\n",
        ),
    );
    let main = concat!(
        "import * as domain from \"./domain\"\n",
        "pub fn framed<A> value: A -> String where domain.Render<A> = domain.shown value\n",
    );
    let domain = concat!(
        "pub trait Render<A> { fn render value: A -> String }\n",
        "pub fn shown<A> value: A -> String where Render<A> = render value\n",
    );
    workspace.write("src/main.ssrg", main);
    workspace.write("src/domain.ssrg", domain);
    let package = workspace.path();
    let main_uri = file_uri(&package.join("src/main.ssrg"));
    let domain_uri = file_uri(&package.join("src/domain.ssrg"));
    let line = main.lines().nth(1).unwrap();
    let position = json!({"line": 1, "character": line.find("Render").unwrap()});
    let opened = |uri: &str, text: &str| {
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": uri, "languageId": "seseragi", "version": 1, "text": text
            }}
        })
    };
    let messages = run_server(&[
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {}, "workspaceFolders": [{
                "uri": file_uri(&package), "name": "constraint"
            }]}
        }),
        opened(&main_uri, main),
        opened(&domain_uri, domain),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/definition",
            "params": {"textDocument": {"uri": main_uri}, "position": position}
        }),
        json!({"jsonrpc": "2.0", "id": 3, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ]);

    let definition = &response(&messages, 2)["result"];
    let start = domain.find("Render").unwrap();
    assert_eq!(definition["uri"], domain_uri, "{definition:#?}");
    assert_eq!(
        definition["range"]["start"],
        json!({"line": 0, "character": start})
    );
}

#[test]
fn binary_exposes_portable_standard_metadata_from_the_parity_package() {
    let package = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("examples/spec/fixtures/projects/std-parity-portable")
        .canonicalize()
        .unwrap();
    let main_path = package.join("src/main.ssrg");
    let source = fs::read_to_string(&main_path).unwrap();
    let filter = source.find("arrays.filter").unwrap() + "arrays.".len();
    let filter_position = LineIndex::new(&source)
        .try_locate_encoded(filter, PositionEncoding::Utf16)
        .unwrap();
    let completion = source.rfind("lists.length").unwrap() + "lists.".len();
    let completion_position = LineIndex::new(&source)
        .try_locate_encoded(completion, PositionEncoding::Utf16)
        .unwrap();
    let iterator_position = LineIndex::new(&source)
        .try_locate_encoded(
            source.find("iterator.next").unwrap() + "iterator.".len(),
            PositionEncoding::Utf16,
        )
        .unwrap();
    let math_position = LineIndex::new(&source)
        .try_locate_encoded(
            source.find("math.pi").unwrap() + "math.".len(),
            PositionEncoding::Utf16,
        )
        .unwrap();
    let root_uri = file_uri(&package);
    let main_uri = file_uri(&main_path);
    let input = [
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {"textDocument": {
                "hover": {"contentFormat": ["plaintext"]},
                "completion": {"completionItem": {"documentationFormat": ["plaintext"]}}
            }}, "workspaceFolders": [{"uri": root_uri, "name": "std-parity-portable"}]}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": main_uri, "languageId": "seseragi", "version": 1, "text": source
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/hover",
            "params": {"textDocument": {"uri": main_uri}, "position": {
                "line": filter_position.line, "character": filter_position.character
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "textDocument/completion",
            "params": {"textDocument": {"uri": main_uri}, "position": {
                "line": completion_position.line, "character": completion_position.character
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 5, "method": "textDocument/hover",
            "params": {"textDocument": {"uri": main_uri}, "position": {
                "line": iterator_position.line, "character": iterator_position.character
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 6, "method": "textDocument/hover",
            "params": {"textDocument": {"uri": main_uri}, "position": {
                "line": math_position.line, "character": math_position.character
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 7, "method": "textDocument/completion",
            "params": {"textDocument": {"uri": main_uri}, "position": {
                "line": math_position.line, "character": math_position.character
            }}
        }),
        json!({"jsonrpc": "2.0", "id": 4, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ];

    let messages = run_server(&input);
    let diagnostics = published(&messages, &main_uri)["params"]["diagnostics"]
        .as_array()
        .unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let hover = response(&messages, 2)["result"]["contents"]["value"]
        .as_str()
        .unwrap();
    assert!(hover.contains("filter"), "{hover}");
    assert!(hover.contains("std/array::filter"), "{hover}");
    let iterator_hover = response(&messages, 5)["result"]["contents"]["value"]
        .as_str()
        .unwrap();
    assert!(
        iterator_hover.contains("std/iterator::next"),
        "{iterator_hover}"
    );
    assert!(iterator_hover.contains("Iterator"), "{iterator_hover}");
    let math_hover = response(&messages, 6)["result"]["contents"]["value"]
        .as_str()
        .unwrap();
    assert!(
        math_hover.contains("std/math::pi") && math_hover.contains("Float"),
        "{math_hover}"
    );
    let math_completions = response(&messages, 7)["result"].as_array().unwrap();
    assert!(math_completions.iter().any(|item| item["label"] == "atan2"));
    let completions = response(&messages, 3)["result"].as_array().unwrap();
    let length = completions
        .iter()
        .find(|item| item["label"] == "length")
        .expect("std/list length completion");
    assert!(length["detail"]
        .as_str()
        .is_some_and(|detail| detail.contains("List") && detail.contains("Int")));
}

#[test]
fn binary_reanalyzes_importers_when_an_open_dependency_changes_without_saving() {
    let workspace = TempWorkspace::new();
    let main = concat!(
        "import { increment } from \"./domain\"\n",
        "pub fn run value: Int -> Int = increment value\n",
    );
    let domain = "pub fn increment value: Int -> Int = value + 1\n";
    let changed_domain = "pub fn increment value: String -> String = value\n";
    workspace.write("main.ssrg", main);
    workspace.write("domain.ssrg", domain);

    let root_uri = file_uri(workspace.path());
    let main_uri = file_uri(&workspace.path().join("main.ssrg"));
    let domain_uri = file_uri(&workspace.path().join("domain.ssrg"));
    let input = [
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {}, "workspaceFolders": [{"uri": root_uri, "name": "fixture"}]}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": main_uri, "languageId": "seseragi", "version": 1, "text": main
            }}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": domain_uri, "languageId": "seseragi", "version": 1, "text": domain
            }}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didChange",
            "params": {
                "textDocument": {"uri": domain_uri, "version": 2},
                "contentChanges": [{"text": changed_domain}]
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "workspace/symbol",
            "params": {"query": "increment"}
        }),
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "textDocument/rename",
            "params": {
                "textDocument": {"uri": domain_uri},
                "position": {"line": 0, "character": 7},
                "newName": "advance"
            }
        }),
        json!({"jsonrpc": "2.0", "id": 4, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ];

    let messages = run_server(&input);
    let diagnostics = published(&messages, &main_uri)["params"]["diagnostics"]
        .as_array()
        .unwrap();
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic["code"] == "SES-T0101"),
        "{diagnostics:?}"
    );
    let symbols = response(&messages, 2)["result"].as_array().unwrap();
    assert_eq!(symbols.len(), 1, "{symbols:#?}");
    assert_eq!(symbols[0]["location"]["uri"], domain_uri);
    let changes = response(&messages, 3)["result"]["documentChanges"]
        .as_array()
        .unwrap();
    assert!(changes.iter().any(|change| {
        change["textDocument"]["uri"] == domain_uri && change["textDocument"]["version"] == 2
    }));
}

#[test]
fn binary_uses_the_local_package_graph_for_declared_package_imports() {
    let workspace = TempWorkspace::new();
    workspace.write(
        "seseragi.toml",
        concat!(
            "[package]\n",
            "name = \"fixture/editor-app\"\n",
            "version = \"1.0.0\"\n",
            "language = \">=0.1.0 <0.2.0\"\n\n",
            "[run]\n",
            "entry = \"main\"\n\n",
            "[dependencies]\n",
            "math = { package = \"fixture/editor-math\", path = \"vendor/math\" }\n",
        ),
    );
    workspace.write(
        "vendor/math/seseragi.toml",
        concat!(
            "[package]\n",
            "name = \"fixture/editor-math\"\n",
            "version = \"1.0.0\"\n",
            "language = \">=0.1.0 <0.2.0\"\n\n",
            "[exports]\n",
            "\".\" = \"lib\"\n",
        ),
    );
    let main = concat!(
        "import { increment } from \"math\"\n",
        "pub fn run value: Int -> Int = increment value\n",
    );
    workspace.write("src/main.ssrg", main);
    workspace.write(
        "vendor/math/src/lib.ssrg",
        "pub fn increment value: Int -> Int = value + 1\n",
    );

    let root_uri = file_uri(workspace.path());
    let main_uri = file_uri(&workspace.path().join("src/main.ssrg"));
    let library_uri = file_uri(&workspace.path().join("vendor/math/src/lib.ssrg"));
    let scratch_uri = "file:///outside-package.ssrg";
    let imported = main.rfind("increment value").unwrap();
    let position = LineIndex::new(main)
        .try_locate_encoded(imported, PositionEncoding::Utf16)
        .unwrap();
    let input = [
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {}, "workspaceFolders": [{"uri": root_uri, "name": "fixture"}]}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": scratch_uri, "languageId": "seseragi", "version": 1,
                "text": "pub let scratch: Int = 1\n"
            }}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": main_uri, "languageId": "seseragi", "version": 1, "text": main
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/definition",
            "params": {"textDocument": {"uri": main_uri}, "position": {
                "line": position.line, "character": position.character
            }}
        }),
        json!({"jsonrpc": "2.0", "id": 3, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ];

    let messages = run_server(&input);
    assert!(published(&messages, &main_uri)["params"]["diagnostics"]
        .as_array()
        .is_some_and(Vec::is_empty));
    assert_eq!(response(&messages, 2)["result"]["uri"], library_uri);
}

struct TempWorkspace {
    path: PathBuf,
}

impl TempWorkspace {
    fn new() -> Self {
        let path = temporary_support::temporary_directory("seseragi-lsp-workspace");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn write(&self, relative: &str, source: &str) {
        let path = self.path.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, source).unwrap();
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn comparison_hover_uses_the_canonical_ord_reference() {
    let uri = "file:///comparison-ord.ssrg";
    let source = "pub fn checks a: Int -> b: Int -> (Bool, Bool, Bool, Bool) = (a < b, a <= b, a > b, a >= b)\n";
    let index = LineIndex::new(source);
    let mut input = vec![
        json!({"jsonrpc":"2.0", "id":1, "method":"initialize", "params":{"capabilities":{"textDocument":{"hover":{"contentFormat":["plaintext"]}}}}}),
        json!({"jsonrpc":"2.0", "method":"textDocument/didOpen", "params":{"textDocument":{"uri":uri,"languageId":"seseragi","version":1,"text":source}}}),
    ];
    for (i, operator) in ["<", "<=", ">", ">="].iter().enumerate() {
        let offset = source.find(&format!("a {operator} b")).unwrap() + 2;
        let position = index
            .try_locate_encoded(offset, PositionEncoding::Utf16)
            .unwrap();
        input.push(json!({"jsonrpc":"2.0","id":i+2,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":{"line":position.line,"character":position.character}}}));
    }
    input.push(json!({"jsonrpc":"2.0","id":6,"method":"shutdown"}));
    input.push(json!({"jsonrpc":"2.0","method":"exit"}));
    let messages = run_server(&input);
    for (i, operator) in ["<", "<=", ">", ">="].iter().enumerate() {
        let hover = response(&messages, (i + 2) as i64)["result"]["contents"]["value"]
            .as_str()
            .expect("comparison hover");
        assert!(
            hover.contains(&format!("{operator} via Ord.compare")),
            "{hover}"
        );
    }
}

#[test]
fn binary_exposes_optional_checked_change_snapshot() {
    let workspace = TempWorkspace::new();
    let source = "import * as html from \"std/web/html\"\npub fn checked event: html.ChangeEvent -> Maybe<Bool> = event.checked\n";
    workspace.write("main.ssrg", source);
    let root_uri = file_uri(workspace.path());
    let main_uri = file_uri(&workspace.path().join("main.ssrg"));
    let position = LineIndex::new(source)
        .try_locate_encoded(source.rfind("checked").unwrap(), PositionEncoding::Utf16)
        .unwrap();
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"textDocument":{"hover":{"contentFormat":["plaintext"]}}},"workspaceFolders":[{"uri":root_uri,"name":"fixture"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":source}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":main_uri},"position":{"line":position.line,"character":position.character}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    assert!(published(&messages, &main_uri)["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .is_empty());
    let hover = response(&messages, 2)["result"]["contents"]["value"]
        .as_str()
        .unwrap();
    assert_eq!(hover, "Inferred type:\nMaybe<\n  Bool,\n>");
}

#[test]
fn binary_exposes_effect_until_iterable_and_control_contract() {
    let workspace = TempWorkspace::new();
    let source = "import * as effects from \"std/effect\"\nfn action value: Int -> Effect<{}, Never, effects.LoopControl> = effects.succeed effects.Break\npub let work: Effect<{}, Never, Unit> = effects.forEachUntil action [1, 2]\n";
    workspace.write("main.ssrg", source);
    let root_uri = file_uri(workspace.path());
    let main_uri = file_uri(&workspace.path().join("main.ssrg"));
    let position = LineIndex::new(source)
        .try_locate_encoded(
            source.find("forEachUntil").unwrap(),
            PositionEncoding::Utf16,
        )
        .unwrap();
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"textDocument":{"hover":{"contentFormat":["plaintext"]}}},"workspaceFolders":[{"uri":root_uri,"name":"fixture"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":source}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":main_uri},"position":{"line":position.line,"character":position.character}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    assert!(published(&messages, &main_uri)["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .is_empty());
    let hover = response(&messages, 2)["result"]["contents"]["value"]
        .as_str()
        .unwrap();
    assert!(
        hover.contains("LoopControl") && hover.contains("Iterable"),
        "{hover}"
    );
}

#[test]
fn binary_exposes_canonical_monoid_wrapper_result() {
    let workspace = TempWorkspace::new();
    let source = "pub let total: Sum<Int> = combine [Sum 1, Sum 2]\n";
    workspace.write("main.ssrg", source);
    let root_uri = file_uri(workspace.path());
    let main_uri = file_uri(&workspace.path().join("main.ssrg"));
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"textDocument":{"hover":{"contentFormat":["plaintext"]}}},"workspaceFolders":[{"uri":root_uri,"name":"fixture"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":source}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":main_uri},"position":{"line":0,"character":8}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    assert!(published(&messages, &main_uri)["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .is_empty());
    let hover = response(&messages, 2)["result"]["contents"]["value"]
        .as_str()
        .unwrap();
    assert!(hover.contains("Sum") && hover.contains("Int"), "{hover}");
}

#[test]
fn binary_exposes_canonical_transformer_result() {
    let workspace = TempWorkspace::new();
    let source = "import * as mt from \"std/transformer/maybe\"\npub let total: mt.MaybeT<Maybe, Int> = mt.fromMaybe (Just 3)\n";
    workspace.write("main.ssrg", source);
    let root_uri = file_uri(workspace.path());
    let main_uri = file_uri(&workspace.path().join("main.ssrg"));
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"textDocument":{"hover":{"contentFormat":["plaintext"]}}},"workspaceFolders":[{"uri":root_uri,"name":"fixture"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":source}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":main_uri},"position":{"line":1,"character":8}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    assert!(published(&messages, &main_uri)["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .is_empty());
    let hover = response(&messages, 2)["result"]["contents"]["value"]
        .as_str()
        .unwrap();
    assert!(hover.contains("MaybeT") && hover.contains("Int"), "{hover}");
}

#[test]
fn binary_exposes_canonical_array_index_result() {
    let workspace = TempWorkspace::new();
    let source = "let values = [10, 20]\npub let total: Maybe<Int> = values[1]\n";
    workspace.write("main.ssrg", source);
    let root_uri = file_uri(workspace.path());
    let main_uri = file_uri(&workspace.path().join("main.ssrg"));
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"textDocument":{"hover":{"contentFormat":["plaintext"]}}},"workspaceFolders":[{"uri":root_uri,"name":"fixture"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":source}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":main_uri},"position":{"line":1,"character":8}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    assert!(published(&messages, &main_uri)["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .is_empty());
    let hover = response(&messages, 2)["result"]["contents"]["value"]
        .as_str()
        .unwrap();
    assert!(hover.contains("Maybe") && hover.contains("Int"), "{hover}");
}

#[test]
fn binary_exposes_canonical_char_literal_result() {
    let workspace = TempWorkspace::new();
    let source = "let _values = ['a', '瀬']\npub let total: Char = 'λ'\n";
    workspace.write("main.ssrg", source);
    let root_uri = file_uri(workspace.path());
    let main_uri = file_uri(&workspace.path().join("main.ssrg"));
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"textDocument":{"hover":{"contentFormat":["plaintext"]}}},"workspaceFolders":[{"uri":root_uri,"name":"fixture"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":source}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":main_uri},"position":{"line":1,"character":8}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    assert!(published(&messages, &main_uri)["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .is_empty());
    let hover = response(&messages, 2)["result"]["contents"]["value"]
        .as_str()
        .unwrap();
    assert!(hover.contains("Char"), "{hover}");
}

#[test]
fn binary_exposes_canonical_maybe_fallback_result() {
    let workspace = TempWorkspace::new();
    let source = "let values = Just 7\npub let total: Int = values ?? 9\n";
    workspace.write("main.ssrg", source);
    let root_uri = file_uri(workspace.path());
    let main_uri = file_uri(&workspace.path().join("main.ssrg"));
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"textDocument":{"hover":{"contentFormat":["plaintext"]}}},"workspaceFolders":[{"uri":root_uri,"name":"fixture"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":source}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":main_uri},"position":{"line":1,"character":8}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    assert!(published(&messages, &main_uri)["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .is_empty());
    let hover = response(&messages, 2)["result"]["contents"]["value"]
        .as_str()
        .unwrap();
    assert!(hover.contains("Int") && !hover.contains("Maybe"), "{hover}");
}

#[test]
fn binary_exposes_canonical_list_cons_result() {
    let workspace = TempWorkspace::new();
    let source = "let values = `[7]\npub let total: List<Int> = 1 : values\n";
    workspace.write("main.ssrg", source);
    let root_uri = file_uri(workspace.path());
    let main_uri = file_uri(&workspace.path().join("main.ssrg"));
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"textDocument":{"hover":{"contentFormat":["plaintext"]}}},"workspaceFolders":[{"uri":root_uri,"name":"fixture"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":source}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":main_uri},"position":{"line":1,"character":8}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    assert!(published(&messages, &main_uri)["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .is_empty());
    let hover = response(&messages, 2)["result"]["contents"]["value"]
        .as_str()
        .unwrap();
    assert!(hover.contains("List<") && hover.contains("Int"), "{hover}");
}

#[test]
fn binary_exposes_local_effect_function_contract() {
    let workspace = TempWorkspace::new();
    let source = "pub fn task -> Effect<{}, Never, Int> = {\n  effect fn captured = pure 7\n  captured ()\n}\n";
    workspace.write("main.ssrg", source);
    let root_uri = file_uri(workspace.path());
    let main_uri = file_uri(&workspace.path().join("main.ssrg"));
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"textDocument":{"hover":{"contentFormat":["plaintext"]}}},"workspaceFolders":[{"uri":root_uri,"name":"fixture"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":source}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":main_uri},"position":{"line":1,"character":14}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    assert!(published(&messages, &main_uri)["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .is_empty());
    let hover = response(&messages, 2)["result"]["contents"]["value"]
        .as_str()
        .unwrap();
    assert!(hover.contains("Effect") && hover.contains("Int"), "{hover}");
}

#[test]
fn binary_resolves_recursive_group_references_and_rename() {
    let workspace = TempWorkspace::new();
    let source = "pub fn result -> Bool = {\n  rec {\n    fn even n: Int -> Bool = if n == 0 then True else odd (n - 1)\n    fn odd n: Int -> Bool = if n == 0 then False else even (n - 1)\n  }\n  even 4\n}\n";
    workspace.write("main.ssrg", source);
    let root_uri = file_uri(workspace.path());
    let main_uri = file_uri(&workspace.path().join("main.ssrg"));
    let position = LineIndex::new(source)
        .try_locate_encoded(source.find("odd (n").unwrap(), PositionEncoding::Utf16)
        .unwrap();
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{},"workspaceFolders":[{"uri":root_uri,"name":"fixture"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":source}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/references","params":{"textDocument":{"uri":main_uri},"position":{"line":position.line,"character":position.character},"context":{"includeDeclaration":true}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"textDocument/rename","params":{"textDocument":{"uri":main_uri},"position":{"line":position.line,"character":position.character},"newName":"isOdd"}}),
        json!({"jsonrpc":"2.0","id":4,"method":"textDocument/hover","params":{"textDocument":{"uri":main_uri},"position":{"line":position.line,"character":position.character}}}),
        json!({"jsonrpc":"2.0","id":5,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    assert!(published(&messages, &main_uri)["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(
        response(&messages, 2)["result"].as_array().unwrap().len(),
        2
    );
    let changes = response(&messages, 3)["result"]["documentChanges"]
        .as_array()
        .unwrap();
    assert_eq!(changes.len(), 1);
    let edits = changes[0]["edits"].as_array().unwrap();
    assert_eq!(edits.len(), 2);
    assert!(edits.iter().all(|edit| edit["newText"] == "isOdd"));
    assert!(response(&messages, 4)["result"]
        .to_string()
        .contains("Bool"));
}

#[test]
fn opaque_struct_hover_and_completion_hide_external_fields() {
    let workspace = TempWorkspace::new();
    workspace.write("seseragi.toml", "[package]\nname = \"fixture/opaque-lsp\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n[run]\nentry = \"main\"\ntarget = \"process\"\n");
    workspace.write("src/domain.ssrg", "pub opaque struct Secret { privateField: Int }\npub fn create -> Secret = Secret { privateField: 7 }\n");
    workspace.write(
        "src/facade.ssrg",
        "pub import { Secret, create } from \"./domain\"\n",
    );
    let source = "import { Secret, create } from \"./facade\"\nlet secret: Secret = create ()\n";
    workspace.write("src/main.ssrg", source);
    let root_uri = file_uri(workspace.path());
    let uri = file_uri(&workspace.path().join("src/main.ssrg"));
    let changed = format!("{source}let probe = secret.\n");
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"textDocument":{"hover":{"contentFormat":["plaintext"]}}},"workspaceFolders":[{"uri":root_uri,"name":"fixture"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"seseragi","version":1,"text":source}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":{"line":1,"character":5}}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":2},"contentChanges":[{"text":changed}]}}),
        json!({"jsonrpc":"2.0","id":3,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":{"line":2,"character":19}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    let hover = response(&messages, 2)["result"].to_string();
    assert!(hover.contains("Secret"), "{hover} {messages:#?}");
    assert!(!hover.contains("privateField"), "{hover}");
    let completions = response(&messages, 3)["result"].to_string();
    assert!(!completions.contains("privateField"), "{completions}");
}

#[test]
fn range_formatting_negotiates_positions_and_preserves_neighbors() {
    let uri = "file:///range.ssrg";
    let source = "let value=(\"😀\",1+2)\nlet untouched=3+4\n";
    for (name, encoding) in [
        ("utf-8", PositionEncoding::Utf8),
        ("utf-16", PositionEncoding::Utf16),
    ] {
        let offset = source.find("1+2").unwrap();
        let index = LineIndex::new(source);
        let start = index.try_locate_encoded(offset, encoding).unwrap();
        let end = index.try_locate_encoded(offset + 3, encoding).unwrap();
        let input = [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"general":{"positionEncodings":[name]}}}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"seseragi","version":1,"text":source}}}),
            json!({"jsonrpc":"2.0","id":2,"method":"textDocument/rangeFormatting","params":{"textDocument":{"uri":uri},"range":{"start":{"line":start.line,"character":start.character},"end":{"line":end.line,"character":end.character}},"options":{"tabSize":4,"insertSpaces":false}}}),
            json!({"jsonrpc":"2.0","id":3,"method":"shutdown"}),
            json!({"jsonrpc":"2.0","method":"exit"}),
        ];
        let messages = run_server(&input);
        assert_eq!(
            response(&messages, 1)["result"]["capabilities"]["documentRangeFormattingProvider"],
            true
        );
        let edits = response(&messages, 2)["result"].as_array().unwrap();
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0]["newText"], " + ");
        assert_eq!(
            edits[0]["range"],
            json!({"start":{"line":0,"character":start.character+1},"end":{"line":0,"character":start.character+2}})
        );
    }
}

#[test]
fn imported_hover_survives_an_incomplete_tail_in_the_open_workspace() {
    let workspace = TempWorkspace::new();
    let source =
        "import { double } from \"./domain\"\nlet answer = double 21\nlet unfinished = 1 +\n";
    workspace.write("main.ssrg", source);
    workspace.write(
        "domain.ssrg",
        "pub fn double value: Int -> Int = value + value\n",
    );
    let root = file_uri(workspace.path());
    let uri = file_uri(&workspace.path().join("main.ssrg"));
    let input = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{},"workspaceFolders":[{"uri":root,"name":"editing"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"seseragi","version":1,"text":source}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":{"line":1,"character":15}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"textDocument/definition","params":{"textDocument":{"uri":uri},"position":{"line":1,"character":15}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ];
    let messages = run_server(&input);
    let hover = response(&messages, 2)["result"]["contents"]["value"]
        .as_str()
        .unwrap();
    assert!(
        hover.contains("double") && hover.contains("Int") && hover.contains("workspace/domain"),
        "{hover}"
    );
    assert_eq!(
        response(&messages, 3)["result"]["uri"],
        file_uri(&workspace.path().join("domain.ssrg"))
    );
    assert!(!published(&messages, &uri)["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn an_unresolved_name_offers_the_close_name_as_a_quick_fix() {
    let uri = "file:///misspelled.ssrg";
    let source = concat!(
        "let ready = true\n",
        "\n",
        "pub effect fn main -> Unit with Console fails ConsoleError = prinln \"x\"\n",
    );
    let position = |line, character| json!({"line": line, "character": character});
    let input = [
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"capabilities": {"general": {"positionEncodings": ["utf-16"]}}}
        }),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": uri, "languageId": "seseragi", "version": 1, "text": source
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/codeAction",
            "params": {
                "textDocument": {"uri": uri},
                "range": {"start": position(0, 0), "end": position(3, 0)},
                "context": {"diagnostics": []}
            }
        }),
        json!({"jsonrpc": "2.0", "id": 3, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ];

    let messages = run_server(&input);
    let actions = response(&messages, 2)["result"].as_array().unwrap();
    let replacement = |title: &str| {
        actions
            .iter()
            .find(|action| action["title"] == title)
            .map(|action| action["edit"]["changes"][uri][0].clone())
            .unwrap_or_else(|| panic!("{title}: {actions:?}"))
    };
    assert_eq!(
        replacement("Replace with `True`"),
        json!({"range": {"start": position(0, 12), "end": position(0, 16)}, "newText": "True"})
    );
    assert_eq!(
        replacement("Replace with `println`"),
        json!({"range": {"start": position(2, 61), "end": position(2, 67)}, "newText": "println"})
    );
}

#[test]
fn a_module_level_rec_group_is_checked_navigated_and_formatted() {
    let uri = "file:///rec-group.ssrg";
    let source = "rec {\n  fn even n: Int -> Bool = if n == 0 then True else odd (n - 1)\n  fn odd n: Int -> Bool = if n == 0 then False else even (n - 1)\n}\n";
    let index = LineIndex::new(source);
    let use_position = index
        .try_locate_encoded(source.find("odd (n").unwrap(), PositionEncoding::Utf16)
        .unwrap();
    let definition = index
        .try_locate_encoded(source.find("fn odd").unwrap() + 3, PositionEncoding::Utf16)
        .unwrap();
    let input = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"seseragi","version":1,"text":source}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/documentSymbol","params":{"textDocument":{"uri":uri}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"textDocument/definition","params":{"textDocument":{"uri":uri},"position":{"line":use_position.line,"character":use_position.character}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"textDocument/formatting","params":{"textDocument":{"uri":uri},"options":{"tabSize":2,"insertSpaces":true}}}),
        json!({"jsonrpc":"2.0","id":5,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ];
    let messages = run_server(&input);
    assert_eq!(
        published(&messages, uri)["params"]["diagnostics"],
        json!([])
    );
    let names = response(&messages, 2)["result"]
        .as_array()
        .unwrap()
        .iter()
        .map(|symbol| symbol["name"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert!(names.contains(&"even".to_owned()), "{names:?}");
    assert!(names.contains(&"odd".to_owned()), "{names:?}");
    let target = &response(&messages, 3)["result"];
    let target = if target.is_array() {
        &target[0]
    } else {
        target
    };
    assert_eq!(target["range"]["start"]["line"], definition.line);
    assert_eq!(response(&messages, 4)["result"], json!([]));
}

const EDITOR_FEATURES: &str = "import * as clock from \"std/clock\"

pub struct User { name: String }

trait Describe<A> {
  fn describe self: A -> String
}

instance Describe<User> {
  fn describe self: User -> String = self.name
}

struct Team { size: Int }

instance Describe<Team> {
  fn describe self: Team -> String = \"team\"
}

pub fn make name: String -> User = {
  let user = User { name }
  user
}

pub fn twice -> (Int -> Int) = \\x -> x * 2

pub effect fn tick =
  do {
    now <- clock.now ()
    println \"tick\"
  }

pub fn label -> String = describe (Team { size: 2 })
";

fn position_of(source: &str, needle: &str, offset: usize) -> Value {
    let byte = source.find(needle).unwrap() + offset;
    let position = LineIndex::new(source)
        .try_locate_encoded(byte, PositionEncoding::Utf16)
        .unwrap();
    json!({"line": position.line, "character": position.character})
}

fn line_of(source: &str, needle: &str) -> u64 {
    position_of(source, needle, 0)["line"].as_u64().unwrap()
}

fn editor_session(settings: Option<Value>, requests: Vec<Value>) -> (String, Vec<Value>) {
    editor_session_with(EDITOR_FEATURES, settings, requests)
}

fn editor_session_with(
    source: &str,
    settings: Option<Value>,
    requests: Vec<Value>,
) -> (String, Vec<Value>) {
    let workspace = TempWorkspace::new();
    workspace.write("main.ssrg", source);
    let uri = file_uri(&workspace.path().join("main.ssrg"));
    let mut params = json!({"capabilities": {}, "workspaceFolders": [{"uri": file_uri(workspace.path()), "name": "fixture"}]});
    if let Some(settings) = settings {
        params["initializationOptions"] = json!({"inlayHints": settings});
    }
    let mut input = vec![
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": params}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri, "languageId": "seseragi", "version": 1, "text": source}}}),
    ];
    for mut request in requests {
        if request["params"]["textDocument"].is_object() {
            request["params"]["textDocument"]["uri"] = json!(uri);
        }
        input.push(request);
    }
    input.push(json!({"jsonrpc": "2.0", "id": 99, "method": "shutdown"}));
    input.push(json!({"jsonrpc": "2.0", "method": "exit"}));
    let messages = run_server(&input);
    // The unused `now` is only a lint warning.
    assert!(!published(&messages, &uri)["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|diagnostic| diagnostic["severity"] == 1));
    (uri, messages)
}

#[test]
fn binary_advertises_the_editor_navigation_and_structure_methods() {
    let messages = run_server(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ]);
    let capabilities = &response(&messages, 1)["result"]["capabilities"];
    for provider in [
        "inlayHintProvider",
        "documentHighlightProvider",
        "foldingRangeProvider",
        "selectionRangeProvider",
        "typeDefinitionProvider",
        "implementationProvider",
    ] {
        assert_eq!(capabilities[provider], true, "{provider}");
    }
}

#[test]
fn binary_rejects_invalid_inlay_hint_bounds_without_losing_the_next_request() {
    let source = "let x = \"😀\"\nlet y = 1\n";
    let uri = "file:///inlay-bounds.ssrg";
    for encoding in ["utf-8", "utf-16"] {
        let request = |id: i64, (sl, sc): (usize, usize), (el, ec): (usize, usize)| {
            json!({"jsonrpc":"2.0","id":id,"method":"textDocument/inlayHint","params":{
                "textDocument":{"uri":uri},
                "range":{"start":{"line":sl,"character":sc},"end":{"line":el,"character":ec}}
            }})
        };
        // The emoji starts at column 9 in both encodings. Clamping the start
        // to the first line's end would still return the hint for y.
        let messages = run_server(&[
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{"general":{"positionEncodings":[encoding]}}}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"seseragi","version":1,"text":source}}}),
            request(2, (0, 10), (2, 0)),
            request(3, (0, 0), (0, 10)),
            request(4, (0, 99), (2, 0)),
            request(5, (0, 0), (0, 99)),
            request(6, (1, 0), (40, 0)),
            request(7, (0, 0), (2, 0)),
            request(8, (0, 0), (40, 0)),
            json!({"jsonrpc":"2.0","id":99,"method":"shutdown"}),
            json!({"jsonrpc":"2.0","method":"exit"}),
        ]);
        for id in 2..=6 {
            assert_eq!(
                response(&messages, id)["result"],
                json!([]),
                "{encoding} request {id}"
            );
        }
        let hints = &response(&messages, 7)["result"];
        assert_eq!(hints[0]["position"]["line"], 0);
        assert_eq!(hints[1]["position"]["line"], 1);
        assert_eq!(response(&messages, 8)["result"], *hints);
    }
}

#[test]
fn binary_shows_inferred_binding_and_effect_row_inlay_hints() {
    let whole = json!({"start": {"line": 0, "character": 0}, "end": {"line": 40, "character": 0}});
    let request = |id: i64| json!({"jsonrpc": "2.0", "id": id, "method": "textDocument/inlayHint", "params": {"textDocument": {}, "range": whole}});
    let (_, messages) = editor_session(None, vec![request(2)]);
    let hints = response(&messages, 2)["result"].as_array().unwrap().clone();
    let labels = hints
        .iter()
        .map(|hint| {
            (
                hint["position"].clone(),
                hint["label"].as_str().unwrap().to_owned(),
            )
        })
        .collect::<Vec<_>>();
    let source = EDITOR_FEATURES;
    for (needle, offset, label) in [
        ("user = User", 4, ": User"),
        ("\\x ->", 2, ": Int"),
        ("now <-", 3, ": Instant"),
        ("tick =", 4, "with Clock, Console fails ConsoleError"),
    ] {
        assert!(
            labels.contains(&(position_of(source, needle, offset), label.to_owned())),
            "{label} at {needle}: {labels:#?}"
        );
    }
    // Annotated parameters and `self` get no hint.
    assert!(
        !labels.iter().any(|(_, label)| label == ": String"),
        "{labels:#?}"
    );

    let (_, messages) = editor_session(
        Some(json!({"bindingTypes": false, "effectRows": true})),
        vec![request(2)],
    );
    let hints = response(&messages, 2)["result"].as_array().unwrap();
    assert_eq!(hints.len(), 1, "{hints:#?}");
    assert_eq!(hints[0]["label"], "with Clock, Console fails ConsoleError");

    let (_, messages) = editor_session(
        None,
        vec![
            json!({"jsonrpc": "2.0", "method": "workspace/didChangeConfiguration", "params": {"settings": {"seseragi": {"inlayHints": {"bindingTypes": true, "effectRows": false}}}}}),
            request(2),
        ],
    );
    let hints = response(&messages, 2)["result"].as_array().unwrap();
    assert!(hints
        .iter()
        .all(|hint| hint["label"].as_str().unwrap().starts_with(": ")));
    assert!(!hints.is_empty());
}

#[test]
fn binary_highlights_folds_and_selects_within_a_document() {
    let source = EDITOR_FEATURES;
    let (_, messages) = editor_session(
        None,
        vec![
            json!({"jsonrpc": "2.0", "id": 2, "method": "textDocument/documentHighlight", "params": {"textDocument": {}, "position": position_of(source, "user\n", 1)}}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "textDocument/foldingRange", "params": {"textDocument": {}}}),
            json!({"jsonrpc": "2.0", "id": 4, "method": "textDocument/selectionRange", "params": {"textDocument": {}, "positions": [position_of(source, "x * 2", 0)]}}),
        ],
    );
    let highlights = response(&messages, 2)["result"].as_array().unwrap();
    assert_eq!(highlights.len(), 2, "{highlights:#?}");
    assert_eq!(
        highlights[0]["range"]["start"],
        position_of(source, "user = User", 0)
    );
    assert_eq!(highlights[0]["kind"], 3);
    assert_eq!(
        highlights[1]["range"]["start"],
        position_of(source, "user\n", 0)
    );
    assert_eq!(highlights[1]["kind"], 2);

    let folds = response(&messages, 3)["result"].as_array().unwrap();
    let make = line_of(source, "pub fn make");
    let tick = line_of(source, "pub effect fn tick");
    assert!(
        folds
            .iter()
            .any(|fold| fold["startLine"] == make && fold["endLine"] == make + 3),
        "{folds:#?}"
    );
    assert!(
        folds
            .iter()
            .any(|fold| fold["startLine"] == tick + 1 && fold["endLine"] == tick + 3),
        "{folds:#?}"
    );

    let mut selection = &response(&messages, 4)["result"][0];
    let mut widths = Vec::new();
    while !selection.is_null() {
        let range = &selection["range"];
        widths.push((range["start"].clone(), range["end"].clone()));
        selection = &selection["parent"];
    }
    assert_eq!(widths[0].0, position_of(source, "x * 2", 0));
    assert_eq!(widths[0].1, position_of(source, "x * 2", 1));
    assert!(widths.len() >= 3, "{widths:#?}");
}

#[test]
fn binary_jumps_from_values_to_types_and_from_traits_to_instances() {
    let source = EDITOR_FEATURES;
    let (uri, messages) = editor_session(
        None,
        vec![
            json!({"jsonrpc": "2.0", "id": 2, "method": "textDocument/typeDefinition", "params": {"textDocument": {}, "position": position_of(source, "user\n", 1)}}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "textDocument/implementation", "params": {"textDocument": {}, "position": position_of(source, "Describe<A>", 1)}}),
            json!({"jsonrpc": "2.0", "id": 4, "method": "textDocument/implementation", "params": {"textDocument": {}, "position": position_of(source, "describe (Team", 1)}}),
        ],
    );
    let types = response(&messages, 2)["result"].as_array().unwrap();
    assert_eq!(types.len(), 1, "{types:#?}");
    assert_eq!(types[0]["uri"], uri);
    assert_eq!(
        types[0]["range"]["start"],
        position_of(source, "User { name: String }", 0)
    );

    let instances = response(&messages, 3)["result"].as_array().unwrap();
    let starts = instances
        .iter()
        .map(|location| location["range"]["start"].clone())
        .collect::<Vec<_>>();
    assert_eq!(
        starts,
        vec![
            position_of(source, "instance Describe<User>", 0),
            position_of(source, "instance Describe<Team>", 0),
        ]
    );

    // The argument is a Team, so only that instance's method is offered.
    let methods = response(&messages, 4)["result"].as_array().unwrap();
    assert_eq!(methods.len(), 1, "{methods:#?}");
    assert_eq!(
        methods[0]["range"]["start"],
        position_of(source, "describe self: Team", 0)
    );
}

const SECOND_PARAMETER_DISPATCH: &str = "trait Convert<A, B> {
  fn convert value: B -> A
}

instance Convert<Int, String> {
  fn convert value: String -> Int = 1
}

instance Convert<String, Int> {
  fn convert value: Int -> String = \"one\"
}

pub fn number -> Int = convert \"x\"
";

#[test]
fn binary_selects_the_instance_by_the_trait_parameter_the_argument_fills() {
    let source = SECOND_PARAMETER_DISPATCH;
    let (_, messages) = editor_session_with(
        source,
        None,
        vec![
            json!({"jsonrpc": "2.0", "id": 2, "method": "textDocument/implementation", "params": {"textDocument": {}, "position": position_of(source, "convert \"x\"", 1)}}),
        ],
    );
    // A String argument fills `B`, the second trait parameter, so the
    // `Convert<Int, String>` instance is the one that applies.
    let methods = response(&messages, 2)["result"].as_array().unwrap();
    assert_eq!(methods.len(), 1, "{methods:#?}");
    assert_eq!(
        methods[0]["range"]["start"],
        position_of(source, "convert value: String", 0)
    );
}

fn assert_explanation_action(action: &Value) {
    assert_eq!(action["kind"], "quickfix");
    assert_eq!(action["command"]["command"], "seseragi.explainDiagnostic");
    assert!(action.get("edit").is_none(), "{action:#?}");
}

#[test]
fn binary_explains_a_missing_instance() {
    let uri = "untitled:explain.ssrg";
    let source = "let x = 1 + \"a\"\n";
    let messages = run_server(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri, "languageId": "seseragi", "version": 1, "text": source}}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "textDocument/codeAction", "params": {
            "textDocument": {"uri": uri},
            "range": {"start": {"line": 0, "character": 10}, "end": {"line": 0, "character": 10}},
            "context": {"diagnostics": []}
        }}),
        json!({"jsonrpc": "2.0", "id": 3, "method": "workspace/executeCommand", "params": {
            "command": "seseragi.explainDiagnostic", "arguments": [{"uri": uri, "id": "d1"}]
        }}),
        json!({"jsonrpc": "2.0", "id": 4, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ]);
    let actions = response(&messages, 2)["result"].as_array().unwrap();
    let action = actions
        .iter()
        .find(|action| action["title"] == "Explain the missing instance")
        .unwrap_or_else(|| panic!("{actions:#?}"));
    assert_explanation_action(action);
    let nodes = response(&messages, 3)["result"]["nodes"]
        .as_array()
        .unwrap();
    assert_eq!(nodes[0]["rule"], "constraint");
    assert_eq!(nodes[0]["inputTypes"], json!(["Int", "String"]));
    assert_eq!(nodes[0]["outputType"], "Add<Int, String, <unknown>>");
    assert!(
        nodes
            .iter()
            .any(|node| node["rule"] == "candidate Add<Int, Int, Int>"
                && node["outputType"] == "rejected, argument 2 must be Int, got String"),
        "{nodes:#?}"
    );
}

#[test]
fn binary_explains_a_type_mismatch_from_the_saved_constraints() {
    let uri = "untitled:explain.ssrg";
    let position = |line: u64, character: u64| json!({"line": line, "character": character});
    let source =
        "fn size text: String -> Int = 1\n\nfn f -> String = \"水\"\n\nlet n = (\"水\", size 1)\n";
    let changed = format!("// moved\n{source}");
    let action = |id: u64| {
        json!({"jsonrpc": "2.0", "id": id, "method": "textDocument/codeAction", "params": {
            "textDocument": {"uri": uri},
            "range": {"start": position(4, 19), "end": position(4, 19)},
            "context": {"diagnostics": []}
        }})
    };
    let explain = |id: u64, argument: Value| {
        json!({"jsonrpc": "2.0", "id": id, "method": "workspace/executeCommand", "params": {
            "command": "seseragi.explainDiagnostic", "arguments": [argument]
        }})
    };
    let messages = run_server(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri, "languageId": "seseragi", "version": 1, "text": source}}}),
        action(2),
        explain(3, json!({"uri": uri, "version": 1, "id": "d1"})),
        explain(4, json!({"uri": uri, "version": 1, "id": "d9"})),
        json!({"jsonrpc": "2.0", "method": "textDocument/didChange", "params": {
            "textDocument": {"uri": uri, "version": 2}, "contentChanges": [{"text": changed}]
        }}),
        explain(5, json!({"uri": uri, "version": 1, "id": "d1"})),
        explain(6, json!({"uri": uri, "id": "d1"})),
        explain(7, json!({"id": "d1"})),
        json!({"jsonrpc": "2.0", "id": 8, "method": "workspace/executeCommand", "params": {"command": "other"}}),
        json!({"jsonrpc": "2.0", "id": 9, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ]);
    assert_eq!(
        response(&messages, 1)["result"]["capabilities"]["executeCommandProvider"]["commands"],
        json!(["seseragi.explainDiagnostic"])
    );
    let actions = response(&messages, 2)["result"].as_array().unwrap();
    assert_eq!(actions.len(), 1, "{actions:#?}");
    assert_explanation_action(&actions[0]);
    assert_eq!(
        actions[0]["command"]["arguments"],
        json!([{"uri": uri, "version": 1, "id": "d1"}])
    );
    assert_eq!(
        response(&messages, 3)["result"],
        json!({
            "id": "d1",
            "uri": uri,
            "nodes": [
                {
                    "id": "d1.1",
                    "rule": "parameter 1",
                    "range": {"start": position(4, 14), "end": position(4, 18)},
                    "inputTypes": [],
                    "outputType": "String"
                },
                {
                    "id": "d1.2",
                    "rule": "argument 1",
                    "range": {"start": position(4, 19), "end": position(4, 20)},
                    "inputTypes": [],
                    "outputType": "Int"
                },
                {
                    "id": "d1.3",
                    "rule": "conflict(d1.1, d1.2)",
                    "range": {"start": position(4, 19), "end": position(4, 20)},
                    "inputTypes": ["String", "Int"],
                    "outputType": "<unknown>"
                }
            ],
            "text": "explain d1 (untitled:explain.ssrg)\n  d1.1 5:15 parameter 1: [] -> String\n  d1.2 5:20 argument 1: [] -> Int\n  d1.3 5:20 conflict(d1.1, d1.2): [String, Int] -> <unknown>\n"
        })
    );
    // After an edit the id can name another diagnostic, so an explanation for
    // the old version is refused. Without a version the current one is used.
    for (id, code) in [(4, -32803), (5, -32801), (7, -32602), (8, -32602)] {
        assert_eq!(response(&messages, id)["error"]["code"], code, "{id}");
    }
    assert_eq!(
        response(&messages, 6)["result"]["nodes"][1]["range"]["start"],
        position(5, 19)
    );
}

#[test]
fn stdio_adds_the_missing_arms_of_a_match() {
    let uri = "file:///match.ssrg";
    let source = "type Color = | Red | Green | Blue Int\n\npub fn name color: Color -> Int = match color {\n  Red -> 1\n}\n";
    let position = |line: usize, character: usize| json!({"line": line, "character": character});
    let messages = run_server(&[
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"processId": null, "rootUri": null, "capabilities": {}}
        }),
        json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}),
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": uri, "languageId": "seseragi", "version": 1, "text": source
            }}
        }),
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/codeAction",
            "params": {
                "textDocument": {"uri": uri},
                "range": {"start": position(2, 36), "end": position(2, 36)},
                "context": {"diagnostics": []}
            }
        }),
        json!({"jsonrpc": "2.0", "id": 3, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ]);
    let actions = response(&messages, 2)["result"].as_array().unwrap();
    let add = |title: &str| {
        let action = actions
            .iter()
            .find(|action| action["title"] == title)
            .unwrap_or_else(|| panic!("{title}: {actions:#?}"));
        action.to_string()
    };
    let arms = add("Add the missing arms");
    assert!(arms.contains("Green -> todo") && arms.contains("Blue _ -> todo"));
    // A catch-all hides the missing patterns, so it is not preferred.
    assert!(!add("Add a catch-all arm").contains("\"isPreferred\":true"));
}

fn session(source: &str, capabilities: Value, requests: &[(&str, Value)]) -> Vec<Value> {
    let uri = "file:///ranges.ssrg";
    let mut input = vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":capabilities}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"seseragi","version":1,"text":source}}}),
    ];
    for (index, (method, extra)) in requests.iter().enumerate() {
        let mut params = extra.clone();
        params["textDocument"] = json!({"uri":uri});
        input.push(json!({"jsonrpc":"2.0","id":index + 10,"method":method,"params":params}));
    }
    input.push(json!({"jsonrpc":"2.0","id":2,"method":"shutdown"}));
    input.push(json!({"jsonrpc":"2.0","method":"exit"}));
    let messages = run_server(&input);
    let facts = &published(&messages, uri)["params"]["diagnostics"];
    assert!(
        facts
            .as_array()
            .unwrap()
            .iter()
            .all(|fact| fact["severity"] != 1),
        "{source}\n{facts:#}"
    );
    (0..requests.len())
        .map(|index| response(&messages, index as i64 + 10).clone())
        .collect()
}

fn position_at(source: &str, byte: usize) -> Value {
    let line = source[..byte].matches('\n').count();
    let column = byte - source[..byte].rfind('\n').map_or(0, |newline| newline + 1);
    json!({"line":line,"character":column})
}

/// Renames the name at the start of `at` and returns the edited source, or the
/// error message.
fn renamed(source: &str, at: &str, new_name: &str) -> Result<String, String> {
    let byte = source.find(at).unwrap();
    let answer = session(
        source,
        json!({}),
        &[(
            "textDocument/rename",
            json!({"position":position_at(source, byte),"newName":new_name}),
        )],
    )
    .remove(0);
    if let Some(error) = answer.get("error") {
        assert_eq!(error["code"], -32803);
        return Err(error["message"].as_str().unwrap().to_owned());
    }
    let offset = |position: &Value| {
        source
            .split_inclusive('\n')
            .take(position["line"].as_u64().unwrap() as usize)
            .map(str::len)
            .sum::<usize>()
            + position["character"].as_u64().unwrap() as usize
    };
    let mut edits = answer["result"]["documentChanges"][0]["edits"]
        .as_array()
        .unwrap_or_else(|| panic!("{answer:#}"))
        .iter()
        .map(|edit| {
            (
                offset(&edit["range"]["start"]),
                offset(&edit["range"]["end"]),
                edit["newText"].as_str().unwrap(),
            )
        })
        .collect::<Vec<_>>();
    edits.sort_unstable();
    let mut text = source.to_owned();
    for (start, end, new_text) in edits.into_iter().rev() {
        text.replace_range(start..end, new_text);
    }
    Ok(text)
}

#[test]
fn renames_only_the_name_of_a_type_parameter() {
    for (source, at, expected) in [
        (
            "fn keep<A> x: A -> A = x\n",
            "A>",
            "fn keep<Item> x: Item -> Item = x\n",
        ),
        (
            "fn first<A, B> x: A -> y: B -> A = x\n",
            "B>",
            "fn first<A, Item> x: A -> y: Item -> A = x\n",
        ),
        (
            "struct Box<A> { value: A }\n",
            "A>",
            "struct Box<Item> { value: Item }\n",
        ),
        (
            "type Choice<A> = | Picked A | Empty\n",
            "A>",
            "type Choice<Item> = | Picked Item | Empty\n",
        ),
        (
            "trait Wrap<F<_>> {\n  fn wrap<A> value: A -> F<A>\n}\n",
            "F<_>",
            "trait Wrap<Item<_>> {\n  fn wrap<A> value: A -> Item<A>\n}\n",
        ),
        (
            "trait Wrap<F<_>> {\n  fn wrap<A> value: A -> F<A>\n}\n",
            "A> value",
            "trait Wrap<F<_>> {\n  fn wrap<Item> value: Item -> F<Item>\n}\n",
        ),
        (
            "fn outer n: Int -> Int = {\n  fn inner<A> x: A -> A = x\n  inner n\n}\n",
            "A>",
            "fn outer n: Int -> Int = {\n  fn inner<Item> x: Item -> Item = x\n  inner n\n}\n",
        ),
    ] {
        assert_eq!(renamed(source, at, "Item").as_deref(), Ok(expected));
    }
}

#[test]
fn renaming_a_generic_type_keeps_the_arguments_of_its_uses() {
    let source = "struct Box<A> { value: A }\nfn open box: Box<Int> -> Int = box.value\nfn all boxes: Maybe<Box<Maybe<Int>>> -> Int = 1\n";
    assert_eq!(
        renamed(source, "Box<A>", "Case").as_deref(),
        Ok("struct Case<A> { value: A }\nfn open box: Case<Int> -> Int = box.value\nfn all boxes: Maybe<Case<Maybe<Int>>> -> Int = 1\n")
    );
    assert_eq!(
        renamed(source, "Box<Maybe", "Case").as_deref(),
        renamed(source, "Box<A>", "Case").as_deref()
    );
}

#[test]
fn rename_follows_the_scopes_of_names_rather_than_their_positions() {
    // The element of a comprehension is written before the names it uses.
    let comprehension = "fn f a: Int -> Array<Int> = [a + b | b <- [1, 2]]\n";
    assert!(renamed(comprehension, "a: Int", "b").is_err());
    assert!(renamed(comprehension, "b <- ", "a").is_err());
    // The source of a generator does not see the name that it binds.
    let source = "fn f a: Int -> Array<Int> = [b | b <- [a]]\n";
    assert_eq!(
        renamed(source, "a: Int", "b").as_deref(),
        Ok("fn f b: Int -> Array<Int> = [b | b <- [b]]\n")
    );

    // A `let` does not see its own name either.
    let binding = "fn outer a: Int -> Int = {\n  fn helper x: Int -> Int = x + 1\n  let k = {\n    let b = helper a\n    b\n  }\n  k\n}\n";
    assert!(renamed(binding, "b = helper", "helper").is_ok());

    // An import is in scope under its alias only.
    let import = "import { length as len } from \"std/array\"\nfn f n: Int -> Int = n + len [1]\n";
    assert!(renamed(import, "n: Int", "len").is_err());
    assert_eq!(
        renamed(import, "n: Int", "length").as_deref(),
        Ok("import { length as len } from \"std/array\"\nfn f length: Int -> Int = length + len [1]\n")
    );
    let namespace =
        "import * as arrays from \"std/array\"\nfn f n: Int -> Int = n + arrays.length [1]\n";
    assert!(renamed(namespace, "n: Int", "length").is_ok());

    // A trait method is used by its bare name.
    let method = "trait Named<A> {\n  fn name self: A -> String\n}\nfn label<A> x: A -> String\nwhere Named<A> = name x\n";
    assert!(renamed(method, "x: A", "name").is_err());
    // So is a name of the prelude.
    let prelude = "fn label x: Int -> String = show x\nfn other y: Int -> Int = y\n";
    assert!(renamed(prelude, "x: Int", "show").is_err());
    assert!(renamed(prelude, "label", "show").is_err());
    assert!(renamed(prelude, "y: Int", "show").is_ok());
}

#[test]
fn rename_stops_when_a_name_would_bind_to_another_symbol() {
    let nested = "fn outer n: Int -> Int = {\n  let size = 3\n  fn inner k: Int -> Int = size + n\n  inner size\n}\n";
    // A nearer symbol would capture a use of the renamed one.
    for (at, new_name) in [("size = 3", "k"), ("n: Int -> Int = {", "k")] {
        assert!(renamed(nested, at, new_name)
            .unwrap_err()
            .contains(&format!("conflicts with {new_name}")));
    }
    // The renamed symbol would capture a use of an outer one.
    for new_name in ["size", "n"] {
        assert!(renamed(nested, "k: Int", new_name)
            .unwrap_err()
            .contains(&format!("conflicts with {new_name}")));
    }
    let module = "let total: Int = 1\nfn add amount: Int -> Int = total + amount\n";
    assert!(renamed(module, "total: Int", "amount").is_err());
    assert!(renamed(module, "amount: Int", "total").is_err());

    // Every name keeps its symbol, so the shadowing is allowed.
    let unused = "let total: Int = 1\nfn double amount: Int -> Int = amount + amount\n";
    assert_eq!(
        renamed(unused, "amount: Int", "total").as_deref(),
        Ok("let total: Int = 1\nfn double total: Int -> Int = total + total\n")
    );
    assert_eq!(
        renamed(unused, "total: Int", "amount").as_deref(),
        Ok("let amount: Int = 1\nfn double amount: Int -> Int = amount + amount\n")
    );
}

#[test]
fn renaming_a_variable_keeps_the_record_field_written_with_it() {
    for (source, at, expected) in [
        (
            "fn make size: Int -> { size: Int } = { size, }\n",
            "size: Int ->",
            "fn make width: Int -> { size: Int } = { size: width, }\n",
        ),
        (
            "struct Box { size: Int }\nfn make size: Int -> Box = Box { size, }\n",
            "size: Int ->",
            "struct Box { size: Int }\nfn make width: Int -> Box = Box { size: width, }\n",
        ),
        (
            "fn read r: { size: Int } -> Int = {\n  let { size } = r\n  size\n}\n",
            "size } =",
            "fn read r: { size: Int } -> Int = {\n  let { size: width } = r\n  width\n}\n",
        ),
        (
            "fn read r: { size?: Int } -> Maybe<Int> = match r {\n  { size? } -> size\n}\n",
            "size? }",
            "fn read r: { size?: Int } -> Maybe<Int> = match r {\n  { size?: width } -> width\n}\n",
        ),
        (
            "fn read r: { size: Int } -> Int = {\n  let { size: inner } = r\n  inner\n}\n",
            "inner }",
            "fn read r: { size: Int } -> Int = {\n  let { size: width } = r\n  width\n}\n",
        ),
    ] {
        assert_eq!(renamed(source, at, "width").as_deref(), Ok(expected));
    }
}

#[test]
fn outline_nests_local_functions_for_clients_that_accept_a_hierarchy() {
    let source = "fn outer n: Int -> Int = {\n  fn inner k: Int -> Int = {\n    fn deep j: Int -> Int = j\n    deep k\n  }\n  inner n\n}\nlet start: Int = {\n  fn local k: Int -> Int = k\n  local 1\n}\nfn last n: Int -> Int = n\n";
    let request = [("textDocument/documentSymbol", json!({}))];
    let nested = session(
        source,
        json!({"textDocument":{"documentSymbol":{"hierarchicalDocumentSymbolSupport":true}}}),
        &request,
    )
    .remove(0);
    fn names(items: &Value) -> Value {
        items
            .as_array()
            .unwrap()
            .iter()
            .map(|item| json!([item["name"], names(&item["children"])]))
            .collect()
    }
    assert_eq!(
        names(&nested["result"]),
        json!([
            ["outer", [["inner", [["deep", []]]]]],
            ["start", [["local", []]]],
            ["last", []]
        ])
    );
    let outer = &nested["result"][0];
    assert_eq!(outer["selectionRange"]["start"], position_at(source, 3));
    assert_eq!(outer["range"]["start"], position_at(source, 0));
    assert_eq!(outer["range"]["end"]["line"], 6);

    let flat = session(source, json!({}), &request).remove(0);
    let flat = flat["result"].as_array().unwrap();
    assert_eq!(flat.len(), 3);
    assert!(flat
        .iter()
        .all(|item| item["location"]["range"].is_object()));
}

#[test]
fn hover_signature_help_and_completion_follow_the_argument_at_the_cursor() {
    let uri = "file:///arguments.ssrg";
    // `|` marks the cursor of the request that the line is about.
    let lines = [
        "fn add a: Int -> b: Int -> c: Int -> Int = a + b + c",
        "fn apply f: (Int -> Int) -> value: Int -> Int = f value",
        "alias Opt = { first: Int, second?: String }",
        "fn use o: Opt -> Int = o.first",
        "let n = 3",
        "let text = show |n",
        "let literal = add |10 20 30",
        "let part = |add 10",
        "let first = add 1|0 200 3000",
        "let second = add 10 2|00 3000",
        "let third = add 10 200 300|0",
        "let blank = add |",
        "let next = add 10 |",
        "let done = add 10 20 30 |",
        "let nested = (add 1 |)",
        "let outer = apply (add 1 2) |5",
        "let named = apply part |",
        "let piped = 5 |> add 1 |",
        "let made = use { | }",
        "let open = \\unsolved -> |unsolved",
        "fn neg x: Int -> Int = 0 - x",
        "fn greet name: String -> times: Int -> String = name",
        "fn both o: Opt -> k: Int -> Int = o.first",
        "struct V { n: Int }",
        "impl V { fn plus self: V -> k: Int -> j: Int -> Int = self.n + k + j }",
        "let v = V { n: 1 }",
        "let binary = add (1 + |2) 200 3000",
        "let middle = add (n + n) (n * |n) 1",
        "let string = greet \"a |b\" 2",
        "let record = both { first: |1 } 2",
        "let lambda = apply (\\x -> |x + 1) 5",
        "let branch = add 1 (if True then |1 else 2) 3",
        "let closed = add (neg 1)| 200 3000",
        "let after = add (neg 1) |200 3000",
        "let inner = add (neg 1 |) 200 3000",
        "let method = v.plus |1 2",
        "let method2 = v.plus 1 |2",
        "let piped2 = 5 |> add |",
        "let operator = add (n |+ 2) 2 3",
    ];
    let mut text = Vec::new();
    let mut cursors = std::collections::BTreeMap::new();
    for (index, line) in lines.iter().enumerate() {
        // The pipe operator is not a cursor.
        let cursor = line
            .char_indices()
            .filter(|(at, _)| line[*at..].starts_with('|') && !line[*at..].starts_with("|>"))
            .map(|(at, _)| at)
            .last();
        let Some(cursor) = cursor else {
            text.push((*line).to_owned());
            continue;
        };
        let name = line.split(' ').nth(1).unwrap();
        cursors.insert(name, (index, cursor));
        text.push(format!("{}{}", &line[..cursor], &line[cursor + 1..]));
    }
    let requests = [
        ("text", "hover"),
        ("literal", "hover"),
        ("part", "hover"),
        ("first", "signatureHelp"),
        ("second", "signatureHelp"),
        ("third", "signatureHelp"),
        ("blank", "signatureHelp"),
        ("next", "signatureHelp"),
        ("done", "signatureHelp"),
        ("nested", "signatureHelp"),
        ("outer", "signatureHelp"),
        ("named", "signatureHelp"),
        ("piped", "signatureHelp"),
        ("binary", "signatureHelp"),
        ("middle", "signatureHelp"),
        ("string", "signatureHelp"),
        ("record", "signatureHelp"),
        ("lambda", "signatureHelp"),
        ("branch", "signatureHelp"),
        ("closed", "signatureHelp"),
        ("after", "signatureHelp"),
        ("inner", "signatureHelp"),
        ("method", "signatureHelp"),
        ("method2", "signatureHelp"),
        ("piped2", "signatureHelp"),
        ("operator", "hover"),
        ("made", "completion"),
        ("open", "completion"),
    ];
    let mut input = vec![
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "processId": null, "rootUri": null, "capabilities": {}
        }}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
            "textDocument": {
                "uri": uri, "languageId": "seseragi", "version": 1,
                "text": text.join("\n") + "\n",
            }
        }}),
    ];
    for (index, (name, method)) in requests.iter().enumerate() {
        let (line, character) = cursors[name];
        input.push(json!({
            "jsonrpc": "2.0", "id": 10 + index, "method": format!("textDocument/{method}"),
            "params": {
                "textDocument": {"uri": uri},
                "position": {"line": line, "character": character}
            }
        }));
    }
    input.push(json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}));
    input.push(json!({"jsonrpc": "2.0", "method": "exit"}));
    let messages = run_server(&input);
    let result = |name: &str| {
        let index = requests
            .iter()
            .position(|(other, _)| *other == name)
            .unwrap();
        &response(&messages, 10 + index as i64)["result"]
    };

    let hover = |name: &str| result(name)["contents"]["value"].as_str().unwrap();
    assert!(hover("text").starts_with("n:\nInt"), "{}", hover("text"));
    assert!(!hover("literal").contains("add"), "{}", hover("literal"));
    assert!(hover("literal").contains("Int"), "{}", hover("literal"));
    assert!(hover("part").contains("Remaining: b: Int → c: Int"));

    assert!(
        hover("operator").starts_with("+ via Add.add"),
        "{}",
        hover("operator")
    );

    for (name, callee, active) in [
        ("first", "add", 0),
        ("second", "add", 1),
        ("third", "add", 2),
        ("blank", "add", 0),
        ("next", "add", 1),
        ("nested", "add", 1),
        ("outer", "apply", 1),
        ("named", "apply", 1),
        ("piped", "add", 1),
        ("binary", "add", 0),
        ("middle", "add", 1),
        ("string", "greet", 0),
        ("record", "both", 0),
        ("lambda", "apply", 0),
        ("branch", "add", 1),
        ("closed", "add", 0),
        ("after", "add", 1),
        ("inner", "add", 0),
        ("method", "plus", 1),
        ("method2", "plus", 2),
        ("piped2", "add", 0),
    ] {
        let help = result(name);
        let signature = &help["signatures"][0];
        let label = signature["label"].as_str().unwrap_or_default();
        assert!(label.starts_with(&format!("{callee} ")), "{name}: {help}");
        assert_eq!(help["activeParameter"], active, "{name}: {help}");
        for parameter in signature["parameters"].as_array().unwrap() {
            assert!(
                label.contains(parameter["label"].as_str().unwrap()),
                "{help}"
            );
        }
    }
    assert!(result("done").is_null(), "{}", result("done"));

    let items = |name: &str| result(name).as_array().unwrap().clone();
    let fields = items("made")
        .iter()
        .map(|item| {
            let text = item["documentation"]["value"].as_str().unwrap();
            (item["label"].as_str().unwrap().to_owned(), text.to_owned())
        })
        .collect::<Vec<_>>();
    assert_eq!(fields.len(), 2);
    assert!(fields[0].1.contains("Required field of"), "{fields:?}");
    assert!(fields[1].1.contains("Optional field of"), "{fields:?}");
    let open = items("open");
    let unsolved = open
        .iter()
        .find(|item| item["label"] == "unsolved")
        .unwrap();
    assert_eq!(unsolved["detail"], "A");
}

/// Opens files of a package that has a library, a test and a benchmark, and
/// returns the messages of the diagnostics of each file, `None` for a file that
/// the server says nothing about, and whether `twice` has a definition there.
fn open_package_files(manifest: &str, files: &[&str]) -> Vec<(Option<Vec<String>>, bool)> {
    let workspace = TempWorkspace::new();
    workspace.write(
        "seseragi.toml",
        &format!("[package]\nname=\"fixture/roots\"\nversion=\"0.0.0\"\nlanguage=\">=0.1.0 <0.2.0\"\n{manifest}"),
    );
    workspace.write("src/lib.ssrg", "pub fn twice x: Int -> Int = x * 2\n");
    workspace.write(
        "src/main.ssrg",
        "import { twice } from \"./lib\"\npub let value: Int = twice 1\n",
    );
    workspace.write(
        "src/broken.ssrg",
        "import { twice } from \"./broken\"\npub let value: Int = twice 1\n",
    );
    for (path, specifier) in [
        ("src/other.ssrg", "./lib"),
        ("tests/unit.ssrg", "self/lib"),
        ("benchmarks/speed.ssrg", "self/lib"),
        ("scripts/tool.ssrg", "self/lib"),
        // The same path as a source module.
        ("tests/lib.ssrg", "self/lib"),
        ("benchmarks/lib.ssrg", "self/lib"),
    ] {
        workspace.write(
            path,
            &format!("import {{ twice }} from \"{specifier}\"\npub let wrong: Int = \"text\"\npub let value: Int = twice 1\n"),
        );
    }
    let mut input = vec![
        json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"capabilities":{},"workspaceFolders":[{"uri":file_uri(workspace.path()),"name":"roots"}]}}),
    ];
    for file in files {
        let path = workspace.path().join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        input.push(json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":file_uri(&path),"languageId":"seseragi","version":1,"text":text}}}));
    }
    for (index, file) in files.iter().enumerate() {
        let path = workspace.path().join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        let line = text.lines().count() - 1;
        let character = text.lines().last().unwrap().find("twice").unwrap();
        input.push(json!({"jsonrpc":"2.0","id":index + 1,"method":"textDocument/definition","params":{"textDocument":{"uri":file_uri(&path)},"position":{"line":line,"character":character}}}));
    }
    input.push(json!({"jsonrpc":"2.0","id":100,"method":"shutdown"}));
    input.push(json!({"jsonrpc":"2.0","method":"exit"}));
    let messages = run_server(&input);
    files
        .iter()
        .enumerate()
        .map(|(index, file)| {
            let uri = file_uri(&workspace.path().join(file));
            let published = messages.iter().rfind(|message| {
                message["method"] == "textDocument/publishDiagnostics"
                    && message["params"]["uri"] == uri
            });
            let texts = published.map(|message| {
                message["params"]["diagnostics"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|diagnostic| diagnostic["message"].as_str().unwrap().to_owned())
                    .collect()
            });
            let definition = &response(&messages, index as i64 + 1)["result"];
            (
                texts,
                definition["uri"]
                    .as_str()
                    .is_some_and(|uri| uri.ends_with("/src/lib.ssrg")),
            )
        })
        .collect()
}

#[test]
fn every_open_file_of_a_package_is_analyzed_with_its_imports() {
    let library = "[exports]\n\".\"=\"main\"\n";
    let program = "[run]\nentry=\"main\"\ntarget=\"process\"\n";
    let mismatch = || Some(vec!["Binding annotation type mismatch".to_owned()]);
    for manifest in [library, program, ""] {
        let files = [
            "src/main.ssrg",
            "src/other.ssrg",
            "tests/unit.ssrg",
            "benchmarks/speed.ssrg",
            "tests/lib.ssrg",
            "benchmarks/lib.ssrg",
        ];
        let expected = [
            (Some(Vec::new()), true),
            (mismatch(), true),
            (mismatch(), true),
            (mismatch(), true),
            (mismatch(), true),
            (mismatch(), true),
        ];
        assert_eq!(open_package_files(manifest, &files), expected, "{manifest}");
        for (file, expected) in files.iter().zip(expected) {
            assert_eq!(
                open_package_files(manifest, &[file]),
                [expected],
                "{manifest} {file}"
            );
        }
    }
}

#[test]
fn a_file_that_does_not_load_leaves_the_rest_of_its_package_alone() {
    let missing = "[run]\nentry=\"none\"\ntarget=\"process\"\n";
    let program = "[run]\nentry=\"main\"\ntarget=\"process\"\n";
    for manifest in [missing, program] {
        let found = open_package_files(
            manifest,
            &["src/other.ssrg", "src/broken.ssrg", "scripts/tool.ssrg"],
        );
        assert_eq!(
            found[0],
            (
                Some(vec!["Binding annotation type mismatch".to_owned()]),
                true
            ),
            "{manifest}"
        );
        // One imports itself, the other is outside the source directories.
        assert!(found[1].0.as_ref().is_some_and(|found| !found.is_empty()));
        assert!(found[2].0.as_ref().is_some_and(|found| !found.is_empty()));
    }
}

fn apply_lsp_edits(source: &str, edits: &[Value]) -> String {
    let offset = |position: &Value| {
        source
            .split_inclusive('\n')
            .take(position["line"].as_u64().unwrap() as usize)
            .map(str::len)
            .sum::<usize>()
            + position["character"].as_u64().unwrap() as usize
    };
    let mut mapped = edits
        .iter()
        .map(|edit| {
            (
                offset(&edit["range"]["start"]),
                offset(&edit["range"]["end"]),
                edit["newText"].as_str().unwrap(),
            )
        })
        .collect::<Vec<_>>();
    mapped.sort_unstable();
    let mut text = source.to_owned();
    for (start, end, new_text) in mapped.into_iter().rev() {
        text.replace_range(start..end, new_text);
    }
    text
}

#[test]
fn renaming_one_half_of_a_same_alias_import_preserves_the_other() {
    let model = "pub type Old = | Old Int\n";
    let main = "import { Old as Legacy } from \"./model\"\npub fn make -> Legacy = Legacy 1\n";
    for (rename_col, expected_model, expected_main) in [
        (
            15,
            "pub type Fresh = | Old Int\n",
            "import { Fresh, Old as Legacy } from \"./model\"\npub fn make -> Fresh = Legacy 1\n",
        ),
        (
            24,
            "pub type Old = | Fresh Int\n",
            "import { Fresh, Old as Legacy } from \"./model\"\npub fn make -> Legacy = Fresh 1\n",
        ),
    ] {
        let workspace = TempWorkspace::new();
        workspace.write("model.ssrg", model);
        workspace.write("main.ssrg", main);
        let model_uri = file_uri(&workspace.path().join("model.ssrg"));
        let main_uri = file_uri(&workspace.path().join("main.ssrg"));
        let messages = run_server(&[
            json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"capabilities":{},"workspaceFolders":[{"uri":file_uri(workspace.path()),"name":"same-alias"}]}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":model_uri,"languageId":"seseragi","version":1,"text":model}}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":main}}}),
            json!({"jsonrpc":"2.0","id":1,"method":"textDocument/rename","params":{"textDocument":{"uri":main_uri},"position":{"line":1,"character":rename_col},"newName":"Fresh"}}),
            json!({"jsonrpc":"2.0","id":2,"method":"shutdown"}),
            json!({"jsonrpc":"2.0","method":"exit"}),
        ]);
        let changes = response(&messages, 1)["result"]["documentChanges"]
            .as_array()
            .unwrap();
        for change in changes {
            let uri = change["textDocument"]["uri"].as_str().unwrap();
            let path = if uri == model_uri {
                workspace.path().join("model.ssrg")
            } else {
                workspace.path().join("main.ssrg")
            };
            let current = std::fs::read_to_string(&path).unwrap();
            let updated = apply_lsp_edits(&current, change["edits"].as_array().unwrap());
            std::fs::write(&path, updated).unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(workspace.path().join("model.ssrg")).unwrap(),
            expected_model
        );
        assert_eq!(
            std::fs::read_to_string(workspace.path().join("main.ssrg")).unwrap(),
            expected_main
        );
        let verify = run_server(&[
            json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"capabilities":{},"workspaceFolders":[{"uri":file_uri(workspace.path()),"name":"same-alias"}]}}),
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":expected_main}}}),
            json!({"jsonrpc":"2.0","id":1,"method":"shutdown"}),
            json!({"jsonrpc":"2.0","method":"exit"}),
        ]);
        let diags = verify
            .iter()
            .rfind(|m| {
                m["method"] == "textDocument/publishDiagnostics" && m["params"]["uri"] == main_uri
            })
            .unwrap()["params"]["diagnostics"]
            .as_array()
            .unwrap();
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
    }

    // Re-export through relay.ssrg
    let relay = "pub import { Old } from \"./model\"\n";
    let main_relay = "import { Old } from \"./relay\"\npub fn make -> Old = Old 1\n";
    let workspace = TempWorkspace::new();
    workspace.write("model.ssrg", model);
    workspace.write("relay.ssrg", relay);
    workspace.write("main.ssrg", main_relay);
    let model_uri = file_uri(&workspace.path().join("model.ssrg"));
    let relay_uri = file_uri(&workspace.path().join("relay.ssrg"));
    let main_uri = file_uri(&workspace.path().join("main.ssrg"));
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"capabilities":{},"workspaceFolders":[{"uri":file_uri(workspace.path()),"name":"reexport"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":model_uri,"languageId":"seseragi","version":1,"text":model}}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":relay_uri,"languageId":"seseragi","version":1,"text":relay}}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":main_relay}}}),
        json!({"jsonrpc":"2.0","id":1,"method":"textDocument/rename","params":{"textDocument":{"uri":main_uri},"position":{"line":1,"character":15},"newName":"Fresh"}}),
        json!({"jsonrpc":"2.0","id":2,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    let changes = response(&messages, 1)["result"]["documentChanges"]
        .as_array()
        .unwrap();
    for change in changes {
        let uri = change["textDocument"]["uri"].as_str().unwrap();
        let path = if uri == model_uri {
            workspace.path().join("model.ssrg")
        } else if uri == relay_uri {
            workspace.path().join("relay.ssrg")
        } else {
            workspace.path().join("main.ssrg")
        };
        let current = std::fs::read_to_string(&path).unwrap();
        let updated = apply_lsp_edits(&current, change["edits"].as_array().unwrap());
        std::fs::write(&path, updated).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(workspace.path().join("model.ssrg")).unwrap(),
        "pub type Fresh = | Old Int\n"
    );
    assert_eq!(
        std::fs::read_to_string(workspace.path().join("relay.ssrg")).unwrap(),
        "pub import { Fresh, Old } from \"./model\"\n"
    );
    assert_eq!(
        std::fs::read_to_string(workspace.path().join("main.ssrg")).unwrap(),
        "import { Fresh, Old } from \"./relay\"\npub fn make -> Fresh = Old 1\n"
    );
    let verify = run_server(&[
        json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"capabilities":{},"workspaceFolders":[{"uri":file_uri(workspace.path()),"name":"reexport"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":std::fs::read_to_string(workspace.path().join("main.ssrg")).unwrap()}}}),
        json!({"jsonrpc":"2.0","id":1,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    let diags = verify
        .iter()
        .rfind(|m| {
            m["method"] == "textDocument/publishDiagnostics" && m["params"]["uri"] == main_uri
        })
        .unwrap()["params"]["diagnostics"]
        .as_array()
        .unwrap();
    assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");

    // Type-only usage: sibling constructor is unused, so replace without leaving Old as Legacy
    let type_only =
        "import { Old as Legacy } from \"./model\"\npub fn id2 x: Legacy -> Legacy = x\n";
    let workspace = TempWorkspace::new();
    workspace.write("model.ssrg", model);
    workspace.write("main.ssrg", type_only);
    let model_uri = file_uri(&workspace.path().join("model.ssrg"));
    let main_uri = file_uri(&workspace.path().join("main.ssrg"));
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"capabilities":{},"workspaceFolders":[{"uri":file_uri(workspace.path()),"name":"type-only"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":model_uri,"languageId":"seseragi","version":1,"text":model}}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":type_only}}}),
        json!({"jsonrpc":"2.0","id":1,"method":"textDocument/rename","params":{"textDocument":{"uri":main_uri},"position":{"line":1,"character":24},"newName":"Fresh"}}),
        json!({"jsonrpc":"2.0","id":2,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    let changes = response(&messages, 1)["result"]["documentChanges"]
        .as_array()
        .unwrap();
    for change in changes {
        let uri = change["textDocument"]["uri"].as_str().unwrap();
        let path = if uri == model_uri {
            workspace.path().join("model.ssrg")
        } else {
            workspace.path().join("main.ssrg")
        };
        let current = std::fs::read_to_string(&path).unwrap();
        let updated = apply_lsp_edits(&current, change["edits"].as_array().unwrap());
        std::fs::write(&path, updated).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(workspace.path().join("model.ssrg")).unwrap(),
        "pub type Fresh = | Old Int\n"
    );
    let updated_main = std::fs::read_to_string(workspace.path().join("main.ssrg")).unwrap();
    assert_eq!(
        updated_main,
        "import { Fresh as Fresh } from \"./model\"\npub fn id2 x: Fresh -> Fresh = x\n"
    );
    let verify = run_server(&[
        json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"capabilities":{},"workspaceFolders":[{"uri":file_uri(workspace.path()),"name":"type-only"}]}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":updated_main}}}),
        json!({"jsonrpc":"2.0","id":1,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    let diags = verify
        .iter()
        .rfind(|m| {
            m["method"] == "textDocument/publishDiagnostics" && m["params"]["uri"] == main_uri
        })
        .unwrap()["params"]["diagnostics"]
        .as_array()
        .unwrap();
    assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
}

#[test]
fn an_edit_publishes_only_the_diagnostics_that_it_can_change() {
    let workspace = TempWorkspace::new();
    workspace.write("seseragi.toml", &target_manifest(None));
    let model =
        "pub deprecated \"Use modern\" since \"0.61.0\"\nfn old value: Int -> Int = value\n";
    let main = "import { old } from \"./model\"\npub let answer: Int = old 41\n";
    let other = "pub let other: Int = 1\n";
    let uris = [("model", model), ("main", main), ("other", other)].map(|(name, source)| {
        let path = format!("src/{name}.ssrg");
        workspace.write(&path, source);
        file_uri(&workspace.path().join(path))
    });
    let [model_uri, main_uri, other_uri] = &uris;
    let open = |uri: &str, text: &str| json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"seseragi","version":1,"text":text}}});
    let change = |uri: &str, version: i64, text: String| json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":version},"contentChanges":[{"text":text}]}});
    // Each request marks the end of the messages of the edit before it.
    let mark = |id: i64| json!({"jsonrpc":"2.0","id":id,"method":"textDocument/hover","params":{"textDocument":{"uri":main_uri},"position":{"line":0,"character":0}}});
    let messages = run_server(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"rootUri":file_uri(workspace.path()),"capabilities":{}}}),
        open(main_uri, main),
        open(model_uri, model),
        open(other_uri, other),
        mark(2),
        change(other_uri, 2, format!("{other}\n")),
        mark(3),
        change(model_uri, 2, format!("\n{model}")),
        mark(4),
        json!({"jsonrpc":"2.0","method":"textDocument/didClose","params":{"textDocument":{"uri":other_uri}}}),
        mark(5),
        json!({"jsonrpc":"2.0","id":6,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    let between = |before: i64, after: i64| {
        let at = |id: i64| messages.iter().position(|m| m["id"] == id).unwrap();
        messages[at(before)..at(after)]
            .iter()
            .filter(|message| message["method"] == "textDocument/publishDiagnostics")
            .collect::<Vec<_>>()
    };
    let published_uris = |messages: &[&Value]| {
        messages
            .iter()
            .map(|message| message["params"]["uri"].as_str().unwrap().to_owned())
            .collect::<BTreeSet<_>>()
    };

    // The first messages cover every document of the project.
    assert_eq!(
        published_uris(&between(1, 2)),
        uris.iter().cloned().collect()
    );
    assert_eq!(
        published_uris(&between(2, 3)),
        BTreeSet::from([other_uri.clone()])
    );
    // The notice in `main` points to a line of `model`, which moved.
    let moved = between(3, 4);
    assert_eq!(
        published_uris(&moved),
        BTreeSet::from([model_uri.clone(), main_uri.clone()])
    );
    let notice = moved
        .iter()
        .find(|message| message["params"]["uri"] == *main_uri)
        .unwrap();
    assert_eq!(
        notice["params"]["diagnostics"][0]["relatedInformation"][0]["location"]["range"]["start"]
            ["line"],
        1
    );
    // The file on the disk answers again, without a version.
    let closed = between(4, 5);
    assert_eq!(published_uris(&closed), BTreeSet::from([other_uri.clone()]));
    assert!(closed[0]["params"].get("version").is_none());
}
