//! A ChildProcesses provider that starts no process: it describes the
//! command it received, so a program's output shows what crossed the ABI.
use seseragi_provider_abi::{
    Attachment, AttachmentItem, Completion, Outcome, Provider, ProviderError, Registration, Sink,
    Value,
};
use std::sync::{Arc, Condvar, Mutex};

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

/// The events the consumer asked for, and whether it unsubscribed.
#[derive(Default)]
struct Demand {
    state: Mutex<(u64, bool)>,
    changed: Condvar,
}

impl Demand {
    /// Waits for demand; `false` once the consumer unsubscribed.
    fn take(&self) -> bool {
        let mut state = self.state.lock().unwrap();
        while state.0 == 0 && !state.1 {
            state = self.changed.wait(state).unwrap();
        }
        state.0 = state.0.saturating_sub(1);
        !state.1
    }

    fn add(&self, count: u64) {
        self.state.lock().unwrap().0 += count;
        self.changed.notify_all();
    }

    fn stop(&self) {
        self.state.lock().unwrap().1 = true;
        self.changed.notify_all();
    }
}

fn child_failure(error: Value) -> Value {
    Value::variant("child", error)
}

/// Answers each input with a line about it, until the input ends.
fn stream(name: &str, input: &Attachment, sink: &Sink, demand: &Demand) {
    let emit = |event: Value| demand.take() && sink.next(event);
    let exit = |status: Value| {
        if emit(Value::variant("ChildExitedWith", status)) {
            sink.complete();
        }
    };
    let mut closed = false;
    if name == "early" {
        // The child exits before its input ends, which cancels the input.
        input.next();
        let waiting = {
            let input = input.clone();
            std::thread::spawn(move || input.next())
        };
        std::thread::sleep(std::time::Duration::from_millis(500));
        input.close();
        let _ = waiting.join();
        return exit(Value::variant("ChildExited", Value::Int(4)));
    }
    loop {
        let item = match input.next() {
            AttachmentItem::Value(item) => item,
            AttachmentItem::Failure(error) => {
                sink.failure(Value::variant("input", error));
                return;
            }
            AttachmentItem::End => return exit(Value::variant("ChildExited", Value::Int(0))),
        };
        let Value::Variant { tag, value } = item else {
            sink.defect(ProviderError::new("expected a ChildInput"));
            return;
        };
        let more = match (tag.as_str(), *value) {
            ("WriteChildStdin", Value::Bytes(_)) if closed => {
                sink.failure(child_failure(Value::variant("ChildInputAfterClose", Value::Unit)));
                false
            }
            ("WriteChildStdin", Value::Bytes(bytes)) => {
                emit(Value::variant("ChildStdoutChunk", Value::Bytes(bytes)))
            }
            ("CloseChildStdin", Value::Unit) => {
                closed = true;
                emit(Value::variant("ChildStderrChunk", Value::Bytes(b"closed".to_vec())))
            }
            ("SignalChild", signal @ Value::Variant { .. }) => {
                exit(Value::variant("ChildSignaled", signal));
                false
            }
            ("KillChild", Value::Unit) => {
                exit(Value::variant("ChildHostTerminated", Value::String("killed".into())));
                false
            }
            _ => {
                sink.defect(ProviderError::new("unknown ChildInput"));
                false
            }
        };
        if !more {
            return;
        }
    }
}

fn run_streaming(command: Value, input: Attachment, sink: Sink) -> Result<Registration, ProviderError> {
    let (_, name) = describe(&command);
    let demand = Arc::new(Demand::default());
    let worker = {
        let demand = Arc::clone(&demand);
        std::thread::spawn(move || stream(&name, &input, &sink, &demand))
    };
    let asked = Arc::clone(&demand);
    Ok(Registration::new(
        move |count| asked.add(count),
        // The bridge closed the input, so the worker ends.
        move || {
            demand.stop();
            let _ = worker.join();
            eprintln!("child stopped");
        },
    ))
}

pub fn child_processes_provider() -> Provider {
    Provider::new()
        .subscription_with_attachment("runStreaming", run_streaming)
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
