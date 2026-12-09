//! The native bridge of `./host.mjs`. A callback parameter holds its number
//! among the call's callbacks; the bridge calls it through the call's lent
//! callback with that number and the arguments.
use seseragi_provider_abi::{
    Call, Callback, Completion, Outcome, Provider, ProviderError, Reply, Value,
};
use std::sync::Mutex;

/// The callback of the last `mapWords` call, kept past its return.
static KEPT: Mutex<Option<Callback>> = Mutex::new(None);

fn done(value: Value) -> Completion {
    Completion::Done(Ok(Outcome::Success(value)))
}

fn wrong(input: &Value) -> Completion {
    Completion::Done(Err(ProviderError::new(format!(
        "unexpected arguments {input:?}"
    ))))
}

fn invoke(callback: &Callback, number: i64, arguments: Vec<Value>) -> Option<Value> {
    let input = Value::Array(vec![Value::Int(number), Value::Array(arguments)]);
    match callback.invoke(input).reply() {
        Reply::Value(value) => Some(value),
        Reply::Aborted => None,
    }
}

fn aborted() -> Completion {
    Completion::Done(Err(ProviderError::new("a callback was aborted")))
}

fn arguments(input: &Value) -> &[Value] {
    match input {
        Value::Array(arguments) => arguments,
        _ => &[],
    }
}

pub fn host() -> Provider {
    Provider::new()
        .one_shot("mapWords", |input, call: Call| {
            let (Some(callback), [Value::Int(number), Value::String(text)]) =
                (call.callback(), arguments(&input))
            else {
                return wrong(&input);
            };
            *KEPT.lock().unwrap() = Some(callback.clone());
            let mut words = Vec::new();
            for word in text.split(' ') {
                match invoke(&callback, *number, vec![Value::String(word.to_owned())]) {
                    Some(Value::String(word)) => words.push(word),
                    _ => return aborted(),
                }
            }
            done(Value::String(words.join(" ")))
        })
        .one_shot("fold", |input, call: Call| {
            let (Some(callback), [Value::Int(number), Value::Int(initial), Value::Array(values)]) =
                (call.callback(), arguments(&input))
            else {
                return wrong(&input);
            };
            let mut total = Value::Int(*initial);
            for value in values {
                let Value::Int(value) = value else {
                    return wrong(&input);
                };
                match invoke(&callback, *number, vec![total, Value::Int(*value)]) {
                    Some(next) => total = next,
                    None => return aborted(),
                }
            }
            done(total)
        })
        .one_shot("both", |input, call: Call| {
            let (Some(callback), [Value::Int(first), Value::Int(second), Value::Int(value)]) =
                (call.callback(), arguments(&input))
            else {
                return wrong(&input);
            };
            match (
                invoke(&callback, *first, vec![Value::Int(*value)]),
                invoke(&callback, *second, vec![Value::Int(*value)]),
            ) {
                (Some(Value::String(first)), Some(Value::String(second))) => {
                    done(Value::String(format!("{first}/{second}")))
                }
                _ => aborted(),
            }
        })
        .one_shot("shout", |input, _| match arguments(&input) {
            [Value::String(text)] => done(Value::String(format!("{}!", text.to_uppercase()))),
            _ => wrong(&input),
        })
        .one_shot("later", |_, _| {
            let kept = KEPT.lock().unwrap().clone();
            let answer = match kept {
                Some(callback) => invoke(&callback, 0, vec![Value::String("late".into())]),
                None => None,
            };
            done(Value::String(match answer {
                Some(Value::String(text)) => text,
                _ => "aborted".into(),
            }))
        })
        // The handler of a task function runs on a worker thread; the
        // program answers the callback on its own thread.
        .one_shot("mapTask", |input, call: Call| {
            let (Some(callback), [Value::Int(number), Value::String(text)]) =
                (call.callback(), arguments(&input))
            else {
                return wrong(&input);
            };
            let mut words = Vec::new();
            for word in text.split(' ') {
                match invoke(&callback, *number, vec![Value::String(word.to_owned())]) {
                    Some(Value::String(word)) => words.push(word),
                    _ => return aborted(),
                }
            }
            done(Value::String(words.join("-")))
        })
        .one_shot("fromThread", |input, call: Call| {
            let (Some(callback), [Value::Int(number)]) = (call.callback(), arguments(&input))
            else {
                return wrong(&input);
            };
            let number = *number;
            let answer = std::thread::spawn(move || {
                invoke(&callback, number, vec![Value::String("thread".into())])
            })
            .join()
            .unwrap();
            done(Value::String(match answer {
                Some(Value::String(text)) => text,
                _ => "aborted".into(),
            }))
        })
}
