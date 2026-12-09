//! The native bridge of `./host.mjs`: each counter is a handle to its state,
//! as the TypeScript host keeps an object.
use seseragi_provider_abi::{Completion, HandleToken, Outcome, Provider, ProviderError, Value};
use std::sync::Mutex;

struct Counter {
    name: String,
    count: Mutex<i64>,
}

impl Counter {
    fn new(name: String, start: i64) -> Self {
        Self {
            name,
            count: Mutex::new(start),
        }
    }
}

fn done(value: Value) -> Completion {
    Completion::Done(Ok(Outcome::Success(value)))
}

fn wrong(input: &Value) -> Completion {
    Completion::Done(Err(ProviderError::new(format!("unexpected arguments {input:?}"))))
}

fn counter(value: &Value) -> Option<&Counter> {
    match value {
        Value::Handle(token) => token.get::<Counter>(),
        _ => None,
    }
}

pub fn host() -> Provider {
    Provider::new()
        .one_shot("newCounter", |input, _| match &input {
            Value::Array(arguments) => match arguments.as_slice() {
                [Value::String(name), Value::Int(start)] => done(Value::Handle(HandleToken::new(
                    Counter::new(name.clone(), *start),
                ))),
                _ => wrong(&input),
            },
            _ => wrong(&input),
        })
        .one_shot("increment", |input, _| match &input {
            Value::Array(arguments) => match arguments.as_slice() {
                [receiver, Value::Int(by)] => match counter(receiver) {
                    Some(counter) => {
                        let mut count = counter.count.lock().unwrap();
                        *count += by;
                        done(Value::Int(*count))
                    }
                    None => wrong(&input),
                },
                _ => wrong(&input),
            },
            _ => wrong(&input),
        })
        .one_shot("counterName", |input, _| match &input {
            Value::Array(arguments) => match arguments.as_slice() {
                [receiver] => match counter(receiver) {
                    Some(counter) => done(Value::String(counter.name.clone())),
                    None => wrong(&input),
                },
                _ => wrong(&input),
            },
            _ => wrong(&input),
        })
        .one_shot("names", |input, _| match &input {
            Value::Array(arguments) => match arguments.as_slice() {
                [Value::Array(counters)] => {
                    let mut names = Vec::new();
                    for value in counters {
                        match counter(value) {
                            Some(counter) => names.push(counter.name.clone()),
                            None => return wrong(&input),
                        }
                    }
                    done(Value::String(names.join(",")))
                }
                _ => wrong(&input),
            },
            _ => wrong(&input),
        })
}
