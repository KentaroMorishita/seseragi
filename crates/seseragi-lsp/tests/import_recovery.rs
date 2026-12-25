//! An import that does not resolve leaves the rest of the project usable
//! (spec 12.7).

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MAIN: &str = "import { twice } from \"./facade\"
import * as arrays from \"std/array\"

fn local v: Int -> Int = twice v

pub let n: Int = local (arrays.length [1])
";
const FACADE: &str = "pub import { twice } from \"./util\"

pub fn one a: Int -> Int = twice a
";
const UTIL: &str = "pub fn twice value: Int -> Int = value * 2
";

struct Directory(PathBuf);

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn project(name: &str, package: bool) -> Directory {
    let root = std::env::temp_dir().join(format!("seseragi-import-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src")).unwrap();
    if package {
        fs::write(
            root.join("seseragi.toml"),
            "[package]\nname = \"fixture/imports\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n\n[run]\nentry = \"main\"\n",
        )
        .unwrap();
    }
    for (file, source) in [("main", MAIN), ("facade", FACADE), ("util", UTIL)] {
        fs::write(root.join(format!("src/{file}.ssrg")), source).unwrap();
    }
    Directory(fs::canonicalize(&root).unwrap())
}

fn uri(root: &Path, file: &str) -> String {
    format!("file://{}/src/{file}.ssrg", root.display())
}

struct Answers {
    /// The messages of the last diagnostics, with their file and line.
    diagnostics: Vec<String>,
    /// Whether the file still has colors, a hover, a definition and symbols.
    usable: BTreeMap<&'static str, bool>,
}

/// Opens every file, one of them with `source` in place of what is on disk.
fn ask(root: &Path, changed: &str, source: &str) -> Answers {
    let files = [("main", MAIN), ("facade", FACADE), ("util", UTIL)];
    let mut messages = vec![
        json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{
            "rootUri": format!("file://{}", root.display()),
            "capabilities":{"general":{"positionEncodings":["utf-8"]}}}}),
    ];
    let text = |file: &str, original: &'static str| {
        if file == changed {
            source.to_owned()
        } else {
            original.to_owned()
        }
    };
    for (file, original) in files {
        messages.push(json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{
            "uri": uri(root, file), "languageId":"seseragi","version":1,"text":text(file, original)}}}));
    }
    for (index, (file, original)) in files.into_iter().enumerate() {
        let text = text(file, original);
        let line = text.lines().position(|line| line.contains("fn ")).unwrap();
        let character = text.lines().nth(line).unwrap().find("fn ").unwrap() + 3;
        let document = json!({"uri": uri(root, file)});
        let position = json!({"line": line, "character": character});
        for (offset, method) in [
            "semanticTokens/full",
            "hover",
            "definition",
            "documentSymbol",
        ]
        .into_iter()
        .enumerate()
        {
            messages.push(json!({"jsonrpc":"2.0","id":10 * (index + 1) + offset,
                "method":format!("textDocument/{method}"),
                "params":{"textDocument":document,"position":position}}));
        }
    }
    messages.push(json!({"jsonrpc":"2.0","id":99,"method":"shutdown"}));
    messages.push(json!({"jsonrpc":"2.0","method":"exit"}));

    let mut child = Command::new(env!("CARGO_BIN_EXE_seseragi-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for message in messages {
        let body = message.to_string();
        write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());

    let mut rest = output.stdout.as_slice();
    let mut published = BTreeMap::new();
    let mut results = BTreeMap::new();
    while !rest.is_empty() {
        let header = rest
            .windows(4)
            .position(|bytes| bytes == b"\r\n\r\n")
            .unwrap();
        let length: usize = std::str::from_utf8(&rest[..header])
            .unwrap()
            .trim_start_matches("Content-Length: ")
            .parse()
            .unwrap();
        let message: Value =
            serde_json::from_slice(&rest[header + 4..header + 4 + length]).unwrap();
        rest = &rest[header + 4 + length..];
        if message["method"] == "textDocument/publishDiagnostics" {
            published.insert(
                message["params"]["uri"].as_str().unwrap().to_owned(),
                message["params"]["diagnostics"].clone(),
            );
        } else if let Some(id) = message["id"].as_u64() {
            results.insert(id as usize, message["result"].clone());
        }
    }
    let mut diagnostics = Vec::new();
    let mut usable = BTreeMap::new();
    for (index, (file, _)) in files.into_iter().enumerate() {
        for diagnostic in published
            .get(&uri(root, file))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            diagnostics.push(format!(
                "{file}:{} {}",
                diagnostic["range"]["start"]["line"],
                diagnostic["message"]
                    .as_str()
                    .unwrap()
                    .lines()
                    .next()
                    .unwrap()
            ));
        }
        let result = |offset: usize| &results[&(10 * (index + 1) + offset)];
        let filled = |value: &Value| value.as_array().is_some_and(|items| !items.is_empty());
        usable.insert(
            file,
            filled(&result(0)["data"])
                && !result(1).is_null()
                && !result(2).is_null()
                && filled(result(3)),
        );
    }
    Answers {
        diagnostics,
        usable,
    }
}

#[test]
fn only_the_import_that_does_not_resolve_reports_an_error() {
    let module = "Module specifier unresolved";
    let export = "Module export unresolved";
    let cases = [
        (
            "main",
            MAIN.replace("std/array", "std/arr"),
            format!("main:1 {module}"),
        ),
        (
            "main",
            MAIN.replace("std/array\"", "std/arr"),
            String::new(),
        ),
        (
            "main",
            MAIN.replace("{ twice }", "{ twice, nope }"),
            format!("main:0 {export}"),
        ),
        (
            "main",
            format!("import {{ q }} from \"./missing\"\n{MAIN}"),
            format!("main:0 {module}"),
        ),
        (
            "facade",
            FACADE.replace("{ twice }", "{ twise }"),
            format!("facade:0 {export}"),
        ),
        (
            "util",
            format!("import * as m from \"std/m\"\n{UTIL}"),
            format!("util:0 {module}"),
        ),
    ];
    for package in [true, false] {
        let root = project(if package { "package" } else { "files" }, package);
        for (file, source, expected) in &cases {
            let answers = ask(&root.0, file, source);
            assert!(
                answers.usable.values().all(|usable| *usable),
                "package {package}, {file}:\n{source}\n{:?}",
                answers.usable
            );
            if !expected.is_empty() {
                assert_eq!(
                    answers.diagnostics,
                    std::slice::from_ref(expected),
                    "package {package}"
                );
            }
        }
    }
}

#[test]
fn a_cycle_keeps_the_files_that_did_not_change() {
    let root = project("cycle", true);
    let answers = ask(
        &root.0,
        "util",
        &format!("import {{ one }} from \"./facade\"\n{UTIL}"),
    );
    assert!(
        answers.usable.values().all(|usable| *usable),
        "{:?}",
        answers.usable
    );
}
