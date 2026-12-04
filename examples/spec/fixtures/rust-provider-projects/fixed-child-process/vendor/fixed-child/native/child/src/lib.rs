//! A ChildProcesses provider that starts no process: it describes the
//! command it received, so a program's output shows what crossed the ABI.
use seseragi_provider_abi::{Completion, Outcome, Provider, ProviderError, Value};

fn done(value: Value) -> Completion {
    Completion::Done(Ok(Outcome::Success(value)))
}

fn fail(value: Value) -> Completion {
    Completion::Done(Ok(Outcome::Failure(value)))
}

fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Int(number)) => number.to_string(),
        _ => "?".into(),
    }
}

/// The command as one line, and its executable name.
fn describe(command: &Value) -> (String, String) {
    let (kind, name) = match command.field("executable") {
        Some(Value::Variant { tag, value }) => (tag.clone(), text(Some(value))),
        _ => ("?".into(), "?".into()),
    };
    let arguments = match command.field("arguments") {
        Some(Value::Array(values)) => values.iter().map(|value| text(Some(value))).collect(),
        _ => Vec::new(),
    };
    let environment = match command.field("environment") {
        Some(Value::Array(entries)) => entries
            .iter()
            .map(|entry| match entry.field("unset") {
                Some(Value::Bool(true)) => format!("-{}", text(entry.field("name"))),
                _ => format!("{}={}", text(entry.field("name")), text(entry.field("value"))),
            })
            .collect(),
        _ => Vec::new(),
    };
    let directory = match command.field("hasDirectory") {
        Some(Value::Bool(true)) => text(command.field("directory")),
        _ => "-".into(),
    };
    (
        format!(
            "{kind}:{name} [{}] dir={directory} clear={} env=[{}] grace={} buffer={}",
            arguments.join(","),
            text(command.field("clearEnvironment")),
            environment.join(","),
            text(command.field("terminationGraceMilliseconds")),
            text(command.field("outputBufferChunks")),
        ),
        name,
    )
}

/// A copy of the command's executable; `Value` holds handles and is not
/// `Clone`.
fn executable(command: &Value) -> Value {
    match command.field("executable") {
        Some(Value::Variant { tag, value }) => Value::variant(tag.clone(), Value::String(text(Some(value)))),
        _ => Value::Unit,
    }
}

pub fn child_processes_provider() -> Provider {
    Provider::new()
        .one_shot("runCaptured", |input, _| {
            let Some(command) = input.field("command") else {
                return Completion::Done(Err(ProviderError::new("expected a command")));
            };
            let (line, name) = describe(command);
            let limit = text(input.field("limitBytes"));
            let received = match input.field("input") {
                Some(Value::Bytes(bytes)) => String::from_utf8_lossy(bytes).into_owned(),
                _ => "?".into(),
            };
            match name.as_str() {
                "missing" => fail(Value::variant(
                    "ChildSpawnFailed",
                    Value::record([
                        ("executable", executable(command)),
                        ("detail", Value::String("not found".into())),
                    ]),
                )),
                "noisy" => fail(Value::variant(
                    "ChildOutputLimitExceeded",
                    Value::record([
                        ("channel", Value::variant("ChildStderr", Value::Unit)),
                        ("limitBytes", Value::Int(limit.parse().unwrap_or(0))),
                    ]),
                )),
                _ => done(Value::record([
                    ("status", Value::variant("ChildExited", Value::Int(0))),
                    ("stdout", Value::Bytes(format!("{line} input={received} limit={limit}").into_bytes())),
                    ("stderr", Value::Bytes(Vec::new())),
                ])),
            }
        })
        .one_shot("runInherited", |input, _| {
            let (_, name) = describe(&input);
            done(if name == "stop" {
                Value::variant("ChildSignaled", Value::variant("Terminate", Value::Unit))
            } else {
                Value::variant("ChildExited", Value::Int(3))
            })
        })
}
