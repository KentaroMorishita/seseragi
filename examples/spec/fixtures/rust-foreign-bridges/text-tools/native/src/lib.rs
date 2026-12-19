//! The native bridge of `./host.mjs`: one handler per host function, with
//! the same results as the TypeScript host.
use seseragi_provider_abi::{Completion, Outcome, Provider, ProviderError, Value};

fn done(value: Value) -> Completion {
    Completion::Done(Ok(Outcome::Success(value)))
}

fn wrong(input: &Value) -> Completion {
    Completion::Done(Err(ProviderError::new(format!("unexpected arguments {input:?}"))))
}

pub fn host() -> Provider {
    Provider::new()
        .one_shot("add", |input, _| match &input {
            Value::Array(arguments) => match arguments.as_slice() {
                [Value::Int(left), Value::Int(right)] => match Value::int(left + right) {
                    Ok(sum) => done(sum),
                    Err(error) => Completion::Done(Err(ProviderError::new(error.to_string()))),
                },
                _ => wrong(&input),
            },
            _ => wrong(&input),
        })
        .one_shot("shout", |input, _| match &input {
            Value::Array(arguments) => match arguments.as_slice() {
                [Value::String(text)] => done(Value::String(format!("{}!", text.to_uppercase()))),
                _ => wrong(&input),
            },
            _ => wrong(&input),
        })
        .one_shot("total", |input, _| match &input {
            Value::Array(arguments) => match arguments.as_slice() {
                [Value::Array(values)] => {
                    let mut sum = 0.0;
                    for value in values {
                        match value {
                            Value::Float(value) => sum += value,
                            _ => return wrong(&input),
                        }
                    }
                    done(Value::Float(sum))
                }
                _ => wrong(&input),
            },
            _ => wrong(&input),
        })
        .one_shot("words", |input, _| match &input {
            Value::Array(arguments) => match arguments.as_slice() {
                [Value::String(text)] => done(Value::Array(
                    text.split(' ').map(|word| Value::String(word.to_owned())).collect(),
                )),
                _ => wrong(&input),
            },
            _ => wrong(&input),
        })
        // A rest parameter arrives as one array after the other arguments.
        .one_shot("join", |input, _| match &input {
            Value::Array(arguments) => match arguments.as_slice() {
                [Value::String(separator), Value::Array(parts)] => {
                    let mut words = Vec::new();
                    for part in parts {
                        match part {
                            Value::String(word) => words.push(word.as_str()),
                            _ => return wrong(&input),
                        }
                    }
                    done(Value::String(words.join(separator)))
                }
                _ => wrong(&input),
            },
            _ => wrong(&input),
        })
        .one_shot("greeting", |_, _| done(Value::String("hello from the host".into())))
        .one_shot("lookup", |input, _| match &input {
            Value::Array(arguments) => match arguments.as_slice() {
                [Value::String(key)] if key == "missing" => Completion::Done(Ok(
                    Outcome::Failure(Value::String(format!("no entry for {key}"))),
                )),
                [Value::String(key)] => done(Value::String(format!("value of {key}"))),
                _ => wrong(&input),
            },
            _ => wrong(&input),
        })
}
