//! A TimeZones provider that names its own tzdb version and answers a few
//! IDs, so a program's output shows which provider answered.
use seseragi_provider_abi::{Completion, Outcome, Provider, ProviderError, Value};

const VERSION: &str = "provider-2099a";

fn done(value: Value) -> Completion {
    Completion::Done(Ok(Outcome::Success(value)))
}

fn fail(value: Value) -> Completion {
    Completion::Done(Ok(Outcome::Failure(value)))
}

pub fn timezones_provider() -> Provider {
    Provider::new()
        .one_shot("databaseVersion", |_, _| done(Value::String(VERSION.into())))
        .one_shot("loadTimeZone", |input, _| match input {
            Value::String(id) if id == "Old/Zone" => fail(Value::variant(
                "TimeZoneDatabaseVersionMismatch",
                Value::record([
                    ("required", Value::String("2099a".into())),
                    ("actual", Value::String("1999a".into())),
                ]),
            )),
            Value::String(id) if id.contains('/') && !id.starts_with("Mars/") => done(Value::record([
                ("id", Value::String(id)),
                ("version", Value::String(VERSION.into())),
            ])),
            Value::String(id) => fail(Value::variant("UnknownTimeZone", Value::String(id))),
            _ => Completion::Done(Err(ProviderError::new("expected an ID"))),
        })
}
