//! A FileSystem provider over an in-memory map of files. It reads in small
//! chunks so that a read takes several calls, and it reports each handle it
//! closes on stderr, so a test can see that every handle is released.
use seseragi_provider_abi::{Completion, HandleToken, Outcome, Provider, ProviderError, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

type Files = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// An open file: its path, its read offset, and for a write its content.
struct Open {
    path: String,
    offset: Mutex<usize>,
    written: Mutex<Option<Vec<u8>>>,
}

fn done(value: Value) -> Completion {
    Completion::Done(Ok(Outcome::Success(value)))
}

fn fail(operation: &str, code: &str) -> Completion {
    Completion::Done(Ok(Outcome::Failure(Value::variant(
        "FileAccessFailed",
        Value::record([
            ("operation", Value::String(operation.into())),
            ("code", Value::String(code.into())),
            ("message", Value::String(format!("{operation}: {code}"))),
        ]),
    ))))
}

fn defect(message: &str) -> Completion {
    Completion::Done(Err(ProviderError::new(message)))
}

fn text(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) => Some(text.clone()),
        _ => None,
    }
}

fn open(value: Option<&Value>) -> Option<&Open> {
    match value {
        Some(Value::Handle(token)) => token.get::<Open>(),
        _ => None,
    }
}

pub fn filesystem_provider() -> Provider {
    let files: Files = Arc::new(Mutex::new(BTreeMap::from([
        ("data/hello.txt".to_owned(), b"hello from memory".to_vec()),
        ("data/latin1.bin".to_owned(), vec![0xff, 0xfe]),
    ])));
    let reading = Arc::clone(&files);
    let reader = Arc::clone(&files);
    let writing = Arc::clone(&files);
    let closing = Arc::clone(&files);
    let checking = Arc::clone(&files);
    let describing = Arc::clone(&files);
    Provider::new()
        .resource("openRead", move |input, _| match text(input.field("path")) {
            Some(path) if reading.lock().unwrap().contains_key(&path) => done(Value::Handle(
                HandleToken::new(Open { path, offset: Mutex::new(0), written: Mutex::new(None) }),
            )),
            Some(_) => fail("openRead", "ENOENT"),
            None => defect("expected a path"),
        })
        .one_shot("read", move |input, _| {
            let (Some(file), Some(Value::Int(limit))) = (open(input.field("handle")), input.field("limit")) else {
                return defect("expected a handle and a limit");
            };
            let files = reader.lock().unwrap();
            let content = &files[&file.path];
            let mut offset = file.offset.lock().unwrap();
            // Four bytes at a time, never more than the limit.
            let end = (*offset + 4.min(*limit as usize)).min(content.len());
            let chunk = content[*offset..end].to_vec();
            *offset = end;
            done(Value::Bytes(chunk))
        })
        .resource("openWrite", move |input, _| {
            let (Some(path), Some(mode)) = (text(input.field("path")), text(input.field("mode"))) else {
                return defect("expected a path and a mode");
            };
            let exists = writing.lock().unwrap().contains_key(&path);
            if mode == "create-new" && exists {
                return fail("openWrite", "EEXIST");
            }
            let start = if mode == "append" {
                writing.lock().unwrap().get(&path).cloned().unwrap_or_default()
            } else {
                Vec::new()
            };
            done(Value::Handle(HandleToken::new(Open {
                path,
                offset: Mutex::new(0),
                written: Mutex::new(Some(start)),
            })))
        })
        .one_shot("write", |input, _| {
            let (Some(file), Some(Value::Bytes(content))) = (open(input.field("handle")), input.field("content")) else {
                return defect("expected a handle and content");
            };
            match file.written.lock().unwrap().as_mut() {
                Some(written) => {
                    written.extend_from_slice(content);
                    done(Value::Unit)
                }
                None => fail("write", "EBADF"),
            }
        })
        .one_shot("flush", |input, _| match open(Some(&input)) {
            Some(_) => done(Value::Unit),
            None => defect("expected a handle"),
        })
        .one_shot("close", move |input, _| {
            let Some(file) = open(Some(&input)) else {
                return defect("expected a handle");
            };
            if let Some(content) = file.written.lock().unwrap().take() {
                closing.lock().unwrap().insert(file.path.clone(), content);
            }
            eprintln!("memory-fs: closed {}", file.path);
            done(Value::Unit)
        })
        .one_shot("exists", move |input, _| match input {
            Value::String(path) => done(Value::Bool(checking.lock().unwrap().contains_key(&path))),
            _ => defect("expected a path"),
        })
        .one_shot("metadata", move |input, _| match input {
            Value::String(path) => match describing.lock().unwrap().get(&path) {
                Some(content) => done(Value::record([
                    ("fileType", Value::String("regular-file".into())),
                    ("sizeBytes", Value::Int(content.len() as i64)),
                    ("modifiedNanoseconds", Value::variant("Just", Value::String("1700000000000000000".into()))),
                    ("createdNanoseconds", Value::variant("Nothing", Value::Unit)),
                ])),
                None => fail("metadata", "ENOENT"),
            },
            _ => defect("expected a path"),
        })
        .one_shot("canonicalize", |input, _| match input {
            Value::String(path) => done(Value::String(format!("/memory/{path}"))),
            _ => defect("expected a path"),
        })
}
