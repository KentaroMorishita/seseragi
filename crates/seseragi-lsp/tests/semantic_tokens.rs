//! The kinds of the semantic tokens and the uses of a module alias.

use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

const URI: &str = "file:///semantic-tokens/main.ssrg";

const SOURCE: &str = "import * as arrays from \"std/array\"
import * as nonEmpty from \"std/non-empty-list\"
import * as json from \"std/json\"

struct Point { x: Int }

newtype Id = Int

impl Point {
  operator + self -> other: Point -> Point =
    Point { x: self.x + other.x }
}

fn size xs: nonEmpty.NonEmptyList<Int> -> Int = 1

fn kind value: json.Json -> Int = match value {
  json.JsonNull -> 0
  _ -> 1
}

let n = arrays.length [1, 2]
let t = `${arrays.length [1]}`
let j = (\\v -> v + 1) <$> Just 1
let d = Id 3
";

/// The results of `requests`, in order.
fn ask(requests: &[(&str, Value)]) -> Vec<Value> {
    let mut messages = vec![
        json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"capabilities":{"general":{"positionEncodings":["utf-8"]}}}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":URI,"languageId":"seseragi","version":1,"text":SOURCE}}}),
    ];
    for (index, (method, params)) in requests.iter().enumerate() {
        messages.push(json!({"jsonrpc":"2.0","id":index + 1,"method":method,"params":params}));
    }
    messages.push(json!({"jsonrpc":"2.0","id":requests.len() + 1,"method":"shutdown"}));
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
    let mut results = vec![Value::Null; requests.len()];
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
        let body = &rest[header + 4..header + 4 + length];
        rest = &rest[header + 4 + length..];
        let message: Value = serde_json::from_slice(body).unwrap();
        if let Some(id) = message["id"].as_u64() {
            if (1..=requests.len() as u64).contains(&id) {
                results[id as usize - 1] = message["result"].clone();
            }
        }
    }
    results
}

fn document() -> Value {
    json!({"textDocument":{"uri":URI}})
}

/// The position of `needle` in the first line that holds `line`.
fn at(line: &str, needle: &str) -> Value {
    let (number, text) = SOURCE
        .lines()
        .enumerate()
        .find(|(_, text)| text.contains(line))
        .unwrap();
    json!({
        "textDocument": {"uri": URI},
        "position": {"line": number, "character": text.find(needle).unwrap()},
        "context": {"includeDeclaration": true},
    })
}

/// The kinds of the tokens that read `spelling` in the first line that holds
/// `line`.
fn kinds(tokens: &Value, line: &str, spelling: &str) -> Vec<&'static str> {
    const KINDS: [(u64, &str); 6] = [
        (0, "namespace"),
        (1, "type"),
        (4, "interface"),
        (10, "enumMember"),
        (13, "method"),
        (21, "operator"),
    ];
    let wanted = SOURCE.lines().position(|text| text.contains(line)).unwrap();
    let data = tokens["data"].as_array().unwrap();
    let (mut number, mut character) = (0, 0);
    let mut found = Vec::new();
    for token in data.chunks(5) {
        let field = |index: usize| token[index].as_u64().unwrap() as usize;
        if field(0) > 0 {
            number += field(0);
            character = 0;
        }
        character += field(1);
        let text = SOURCE.lines().nth(number).unwrap();
        if number == wanted && &text[character..character + field(2)] == spelling {
            found.push(
                KINDS
                    .iter()
                    .find(|(kind, _)| *kind == field(3) as u64)
                    .map_or("other", |(_, name)| name),
            );
        }
    }
    found
}

#[test]
fn a_symbol_reads_as_an_operator() {
    let tokens = &ask(&[("textDocument/semanticTokens/full", document())])[0];
    assert_eq!(kinds(tokens, "<$>", "<$>"), ["operator"]);
    assert_eq!(kinds(tokens, "operator +", "+"), ["operator"]);
}

#[test]
fn a_newtype_declares_a_type() {
    let tokens = &ask(&[("textDocument/semanticTokens/full", document())])[0];
    assert_eq!(kinds(tokens, "newtype Id", "Id"), ["type"]);
    assert_eq!(kinds(tokens, "Id 3", "Id"), ["enumMember"]);
}

#[test]
fn a_module_alias_is_a_namespace_where_it_is_used() {
    let tokens = &ask(&[("textDocument/semanticTokens/full", document())])[0];
    for (line, alias) in [
        ("as arrays", "arrays"),
        ("let n", "arrays"),
        ("let t", "arrays"),
        ("fn size", "nonEmpty"),
        ("fn kind", "json"),
        ("json.JsonNull", "json"),
    ] {
        assert_eq!(kinds(tokens, line, alias), ["namespace"], "{line}");
    }
}

#[test]
fn a_module_alias_finds_its_uses() {
    let results = ask(&[
        ("textDocument/references", at("as arrays", "arrays")),
        ("textDocument/references", at("let n", "arrays")),
        ("textDocument/documentHighlight", at("as arrays", "arrays")),
        ("textDocument/references", at("let n", "length")),
    ]);
    for result in &results[..3] {
        assert_eq!(result.as_array().unwrap().len(), 3, "{result}");
    }
    assert_eq!(results[3].as_array().unwrap().len(), 2, "{}", results[3]);
}

#[test]
fn a_module_alias_hovers_as_its_module() {
    let results = ask(&[
        ("textDocument/hover", at("as arrays", "arrays")),
        ("textDocument/hover", at("let n", "arrays")),
        ("textDocument/hover", at("let n", "length")),
    ]);
    assert_eq!(results[0]["contents"], results[1]["contents"]);
    let member = results[2]["contents"]["value"].as_str().unwrap();
    assert!(member.contains("std/array::length"), "{member}");
}
