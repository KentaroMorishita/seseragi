//! Entropy and Random providers with fixed answers, so a program's output
//! shows which provider answered.
use seseragi_provider_abi::{Completion, Outcome, Provider, ProviderError, Value};

fn done(value: Value) -> Completion {
    Completion::Done(Ok(Outcome::Success(value)))
}

fn fail(value: Value) -> Completion {
    Completion::Done(Ok(Outcome::Failure(value)))
}

fn count(input: &Value) -> Result<usize, ProviderError> {
    match input {
        Value::Int(count) if *count >= 0 => Ok(*count as usize),
        _ => Err(ProviderError::new("expected a count")),
    }
}

/// `secureBytes` answers with sevens; 13 bytes are unavailable.
pub fn entropy_provider() -> Provider {
    Provider::new().one_shot("secureBytes", |input, _| match count(&input) {
        Ok(13) => fail(Value::variant("EntropyUnavailable", Value::Unit)),
        Ok(size) => done(Value::Bytes(vec![7; size])),
        Err(error) => Completion::Done(Err(error)),
    })
}

pub fn random_provider() -> Provider {
    Provider::new()
        .one_shot("algorithmId", |_, _| done(Value::String("fixed-random-v1".into())))
        .one_shot("nextBool", |_, _| done(Value::Bool(true)))
        .one_shot("nextInt", |_, _| done(Value::Int(42)))
        .one_shot("unitFloat", |_, _| done(Value::Float(0.25)))
        .one_shot("intBetween", |input, _| {
            match (input.field("lower"), input.field("upperExclusive")) {
                (Some(Value::Int(lower)), Some(Value::Int(upper))) if lower < upper => {
                    done(Value::Int(*upper - 1))
                }
                (Some(Value::Int(lower)), Some(Value::Int(upper))) => fail(Value::variant(
                    "EmptyRandomIntRange",
                    Value::record([
                        ("lower", Value::Int(*lower)),
                        ("upperExclusive", Value::Int(*upper)),
                    ]),
                )),
                _ => Completion::Done(Err(ProviderError::new("expected a range"))),
            }
        })
        .one_shot("chance", |input, _| match input {
            Value::Float(probability) if (0.0..=1.0).contains(&probability) => {
                done(Value::Bool(probability >= 0.5))
            }
            Value::Float(probability) => {
                fail(Value::variant("InvalidProbability", Value::Float(probability)))
            }
            _ => Completion::Done(Err(ProviderError::new("expected a probability"))),
        })
        .one_shot("randomBytes", |input, _| match count(&input) {
            Ok(size) => done(Value::Bytes(vec![1; size])),
            Err(error) => Completion::Done(Err(error)),
        })
        .one_shot("chooseIndex", |input, _| match count(&input) {
            Ok(length) => done(Value::Int(length as i64 - 1)),
            Err(error) => Completion::Done(Err(error)),
        })
        .one_shot("shuffleIndices", |input, _| match count(&input) {
            Ok(length) => done(Value::Array(
                (0..length).rev().map(|index| Value::Int(index as i64)).collect(),
            )),
            Err(error) => Completion::Done(Err(error)),
        })
}
