//! The native bridge of `./host.mjs`. A callback parameter holds its number
//! among the call's callbacks, so the bridge keeps the call's lent callback
//! together with that number. Each release Task is an operation that takes
//! the handle its registering function returned.
use seseragi_provider_abi::{
    Call, Callback, Completion, HandleToken, Outcome, Provider, ProviderError, Reply, Value,
};
use std::{collections::BTreeMap, sync::Mutex, time::Duration};

struct Listener {
    callback: Callback,
    number: i64,
}

impl Listener {
    fn of(input: &Value, call: &Call) -> Option<Self> {
        match (call.callback(), input) {
            (Some(callback), Value::Array(arguments)) => match arguments.as_slice() {
                [Value::Int(number)] => Some(Self {
                    callback,
                    number: *number,
                }),
                _ => None,
            },
            _ => None,
        }
    }

    fn call(&self, text: &str) -> String {
        let input = Value::Array(vec![
            Value::Int(self.number),
            Value::Array(vec![Value::String(text.to_owned())]),
        ]);
        match self.callback.invoke(input).reply() {
            Reply::Value(Value::String(answer)) => answer,
            _ => "closed".to_owned(),
        }
    }
}

impl Clone for Listener {
    fn clone(&self) -> Self {
        Self {
            callback: self.callback.clone(),
            number: self.number,
        }
    }
}

/// What a registration handle holds.
struct Id(i64);

static LISTENERS: Mutex<(i64, BTreeMap<i64, Listener>)> = Mutex::new((0, BTreeMap::new()));
static VISITOR: Mutex<Option<Listener>> = Mutex::new(None);
static RELEASED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn done(value: Value) -> Completion {
    Completion::Done(Ok(Outcome::Success(value)))
}

fn wrong(input: &Value) -> Completion {
    Completion::Done(Err(ProviderError::new(format!(
        "unexpected arguments {input:?}"
    ))))
}

fn register(input: Value, call: Call) -> Completion {
    let Some(listener) = Listener::of(&input, &call) else {
        return wrong(&input);
    };
    let mut listeners = LISTENERS.lock().unwrap();
    listeners.0 += 1;
    let id = listeners.0;
    listeners.1.insert(id, listener);
    done(Value::Handle(HandleToken::new(Id(id))))
}

fn release(input: Value, _: Call) -> Completion {
    let id = match &input {
        Value::Array(arguments) => match arguments.as_slice() {
            [Value::Handle(token)] => token.get::<Id>(),
            _ => None,
        },
        _ => None,
    };
    let Some(Id(id)) = id else {
        return wrong(&input);
    };
    // The lock is not held while the program runs a callback.
    let listener = LISTENERS.lock().unwrap().1.remove(id);
    if let Some(listener) = listener {
        let last = listener.call("last");
        RELEASED.lock().unwrap().push(last);
    }
    done(Value::Unit)
}

fn emit(input: Value, _: Call) -> Completion {
    let text = match &input {
        Value::Array(arguments) => match arguments.as_slice() {
            [Value::String(text)] => text.clone(),
            _ => return wrong(&input),
        },
        _ => return wrong(&input),
    };
    let listeners: Vec<_> = LISTENERS.lock().unwrap().1.values().cloned().collect();
    let answers: Vec<_> = listeners
        .iter()
        .map(|listener| listener.call(&text))
        .collect();
    done(Value::String(answers.join(" ")))
}

pub fn host() -> Provider {
    Provider::new()
        .one_shot("on", register)
        .one_shot("off", release)
        .one_shot("onSlowly", |input, call| {
            std::thread::sleep(Duration::from_millis(150));
            register(input, call)
        })
        .one_shot("offSlowly", release)
        // Calls its first callback at once and keeps the second.
        .one_shot("onMixed", |input, call| {
            let (Some(callback), Value::Array(arguments)) = (call.callback(), &input) else {
                return wrong(&input);
            };
            let [Value::Int(now), Value::Int(listener)] = arguments.as_slice() else {
                return wrong(&input);
            };
            let now = Listener {
                callback,
                number: *now,
            };
            now.call("start");
            register(Value::Array(vec![Value::Int(*listener)]), call)
        })
        .one_shot("offMixed", release)
        .one_shot("onRefused", |_, _| {
            Completion::Done(Ok(Outcome::Failure(Value::String(
                "no more listeners".into(),
            ))))
        })
        .one_shot("offRefused", release)
        .one_shot("emit", emit)
        .one_shot("emitNow", emit)
        // The handler returns first; another thread calls the callback and
        // completes the task.
        .one_shot("each", |input, call| {
            let (Some(visit), Some(completer)) = (Listener::of(&input, &call), call.completer())
            else {
                return wrong(&input);
            };
            *VISITOR.lock().unwrap() = Some(visit.clone());
            std::thread::spawn(move || {
                let first = visit.call("a");
                std::thread::sleep(Duration::from_millis(5));
                let second = visit.call("b");
                completer.complete(Ok(Outcome::Success(Value::String(format!(
                    "{first} {second}"
                )))));
            });
            Completion::Pending
        })
        .one_shot("visitLater", |_, _| {
            let visitor = VISITOR.lock().unwrap().clone();
            done(Value::String(match visitor {
                Some(visit) => visit.call("c"),
                None => "missing".into(),
            }))
        })
        .one_shot("count", |_, _| {
            done(Value::Int(LISTENERS.lock().unwrap().1.len() as i64))
        })
        .one_shot("released", |_, _| {
            done(Value::String(RELEASED.lock().unwrap().join(" ")))
        })
}
