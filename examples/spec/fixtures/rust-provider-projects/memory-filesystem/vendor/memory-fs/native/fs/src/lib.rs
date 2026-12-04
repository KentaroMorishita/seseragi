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

/// An open directory: the entries left to read.
struct Listing {
    path: String,
    entries: Mutex<std::collections::VecDeque<(String, String)>>,
}

/// A temporary file or directory's path.
struct Temporary(String);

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
    let directories: Arc<Mutex<std::collections::BTreeSet<String>>> =
        Arc::new(Mutex::new(std::collections::BTreeSet::from(["data".to_owned()])));
    let (made, nested) = (Arc::clone(&directories), Arc::clone(&directories));
    let (removing, emptied, emptying) = (Arc::clone(&files), Arc::clone(&directories), Arc::clone(&files));
    let (moving, atomic) = (Arc::clone(&files), Arc::clone(&files));
    let (listing, listed) = (Arc::clone(&files), Arc::clone(&directories));
    let (temporary, cleaning, cleaned) = (Arc::clone(&directories), Arc::clone(&files), Arc::clone(&directories));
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
        .one_shot("createDirectory", move |input, _| match input {
            Value::String(path) => match made.lock().unwrap().insert(path) {
                true => done(Value::Unit),
                false => fail("createDirectory", "EEXIST"),
            },
            _ => defect("expected a path"),
        })
        .one_shot("createDirectories", move |input, _| match input {
            Value::String(path) => {
                let mut directories = nested.lock().unwrap();
                let mut prefix = String::new();
                for part in path.split('/') {
                    if !prefix.is_empty() {
                        prefix.push('/');
                    }
                    prefix.push_str(part);
                    directories.insert(prefix.clone());
                }
                done(Value::Unit)
            }
            _ => defect("expected a path"),
        })
        .one_shot("removeFile", move |input, _| match input {
            Value::String(path) => match removing.lock().unwrap().remove(&path) {
                Some(_) => done(Value::Unit),
                None => fail("removeFile", "ENOENT"),
            },
            _ => defect("expected a path"),
        })
        .one_shot("removeDirectory", move |input, _| match input {
            Value::String(path) => {
                let prefix = format!("{path}/");
                if emptying.lock().unwrap().keys().any(|file| file.starts_with(&prefix)) {
                    return fail("removeDirectory", "ENOTEMPTY");
                }
                match emptied.lock().unwrap().remove(&path) {
                    true => done(Value::Unit),
                    false => fail("removeDirectory", "ENOENT"),
                }
            }
            _ => defect("expected a path"),
        })
        .one_shot("move", move |input, _| {
            let (Some(destination), Some(source)) = (text(input.field("destination")), text(input.field("source"))) else {
                return defect("expected a destination and a source");
            };
            let mut files = moving.lock().unwrap();
            match files.remove(&source) {
                Some(content) => {
                    files.insert(destination, content);
                    done(Value::Unit)
                }
                None => fail("move", "ENOENT"),
            }
        })
        .resource("openDirectory", move |input, _| {
            let Some(path) = text(input.field("path")) else {
                return defect("expected a path");
            };
            if !listed.lock().unwrap().contains(&path) {
                return fail("openDirectory", "ENOENT");
            }
            let prefix = format!("{path}/");
            let entries = listing
                .lock()
                .unwrap()
                .keys()
                .filter(|file| file.starts_with(&prefix) && !file[prefix.len()..].contains('/'))
                .map(|file| (file[prefix.len()..].to_owned(), file.clone()))
                .collect::<std::collections::VecDeque<_>>();
            done(Value::Handle(HandleToken::new(Listing { path, entries: Mutex::new(entries) })))
        })
        .one_shot("readDirectory", |input, _| {
            let Value::Handle(token) = &input else {
                return defect("expected a handle");
            };
            let Some(listing) = token.get::<Listing>() else {
                return defect("expected a directory handle");
            };
            done(match listing.entries.lock().unwrap().pop_front() {
                None => Value::variant("done", Value::Unit),
                Some((name, path)) => Value::variant(
                    "entry",
                    Value::record([
                        ("name", Value::String(name)),
                        ("path", Value::String(path)),
                        ("fileType", Value::variant("Just", Value::String("regular-file".into()))),
                    ]),
                ),
            })
        })
        .one_shot("closeDirectory", |input, _| {
            let Value::Handle(token) = &input else {
                return defect("expected a handle");
            };
            match token.get::<Listing>() {
                Some(listing) => {
                    eprintln!("memory-fs: closed directory {}", listing.path);
                    done(Value::Unit)
                }
                None => defect("expected a directory handle"),
            }
        })
        .resource("createTemporary", move |input, _| {
            let (Some(prefix), Some(kind)) = (text(input.field("prefix")), text(input.field("kind"))) else {
                return defect("expected a prefix and a kind");
            };
            let path = format!("tmp/{prefix}-{kind}");
            if kind == "directory" {
                temporary.lock().unwrap().insert(path.clone());
            }
            done(Value::Handle(HandleToken::new(Temporary(path))))
        })
        .one_shot("temporaryPath", |input, _| match &input {
            Value::Handle(token) => match token.get::<Temporary>() {
                Some(Temporary(path)) => done(Value::String(path.clone())),
                None => defect("expected a temporary handle"),
            },
            _ => defect("expected a handle"),
        })
        .one_shot("cleanupTemporary", move |input, _| match &input {
            Value::Handle(token) => match token.get::<Temporary>() {
                Some(Temporary(path)) => {
                    let prefix = format!("{path}/");
                    cleaning.lock().unwrap().retain(|file, _| file != path && !file.starts_with(&prefix));
                    cleaned.lock().unwrap().remove(path);
                    eprintln!("memory-fs: cleaned {path}");
                    done(Value::Unit)
                }
                None => defect("expected a temporary handle"),
            },
            _ => defect("expected a handle"),
        })
        .one_shot("writeAtomic", move |input, _| {
            let (Some(Value::Bytes(content)), Some(path)) = (input.field("content"), text(input.field("path"))) else {
                return defect("expected content and a path");
            };
            atomic.lock().unwrap().insert(path, content.clone());
            done(Value::Unit)
        })
}
