use crate::HandleToken;
use std::collections::BTreeMap;

/// The smallest `Int` (spec 2.2): the TypeScript safe integer range.
pub const MIN_SAFE_INT: i64 = -9_007_199_254_740_991;
/// The largest `Int` (spec 2.2).
pub const MAX_SAFE_INT: i64 = 9_007_199_254_740_991;

/// A value at the provider boundary (spec 15.57).
///
/// Each logical type of a Contract has one variant. `Variant` and `Handle`
/// appear only through a named codec. The enum is closed: adding a variant is
/// a breaking change of the ABI major. There is no "no value": a missing,
/// extra, or mistyped record field is a boundary violation.
#[derive(Debug)]
pub enum Value {
    Unit,
    Bool(bool),
    /// An `Int`, within [`MIN_SAFE_INT`]..=[`MAX_SAFE_INT`].
    Int(i64),
    /// A `Float`, whose NaN payload, infinities, and signed zero are kept.
    Float(f64),
    String(String),
    /// Owned bytes, copied in both directions.
    Bytes(Vec<u8>),
    Array(Vec<Value>),
    /// A closed record: exactly the declared fields, each once.
    Record(BTreeMap<String, Value>),
    /// A constructor of a public ADT, produced by a named codec.
    Variant {
        tag: String,
        value: Box<Value>,
    },
    /// An opaque handle (spec 15.59).
    Handle(HandleToken),
}

/// Why a value cannot cross the boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ValueError {
    IntOutOfRange(i64),
}

impl std::fmt::Display for ValueError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::IntOutOfRange(value) => {
                write!(formatter, "Int {value} is outside the safe integer range")
            }
        }
    }
}

impl std::error::Error for ValueError {}

impl Value {
    /// An `Int`, rejecting a value outside the safe integer range.
    pub fn int(value: i64) -> Result<Self, ValueError> {
        if (MIN_SAFE_INT..=MAX_SAFE_INT).contains(&value) {
            Ok(Self::Int(value))
        } else {
            Err(ValueError::IntOutOfRange(value))
        }
    }

    /// A record from its fields. A field named twice keeps the last value;
    /// the bridge rejects a record whose fields differ from the declaration.
    pub fn record<K: Into<String>>(fields: impl IntoIterator<Item = (K, Value)>) -> Self {
        Self::Record(
            fields
                .into_iter()
                .map(|(name, value)| (name.into(), value))
                .collect(),
        )
    }

    /// A constructor of a public ADT.
    pub fn variant(tag: impl Into<String>, value: Value) -> Self {
        Self::Variant {
            tag: tag.into(),
            value: Box::new(value),
        }
    }

    /// The value as `Int`, if it is one within range.
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(value) if (MIN_SAFE_INT..=MAX_SAFE_INT).contains(value) => Some(*value),
            _ => None,
        }
    }

    /// The field of a record.
    pub fn field(&self, name: &str) -> Option<&Value> {
        match self {
            Self::Record(fields) => fields.get(name),
            _ => None,
        }
    }
}

/// Values are equal when they have the same shape and contents. Floats
/// compare by their bits, so a NaN equals the same NaN and `0.0` differs from
/// `-0.0`. A handle equals only itself.
impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Unit, Self::Unit) => true,
            (Self::Bool(left), Self::Bool(right)) => left == right,
            (Self::Int(left), Self::Int(right)) => left == right,
            (Self::Float(left), Self::Float(right)) => left.to_bits() == right.to_bits(),
            (Self::String(left), Self::String(right)) => left == right,
            (Self::Bytes(left), Self::Bytes(right)) => left == right,
            (Self::Array(left), Self::Array(right)) => left == right,
            (Self::Record(left), Self::Record(right)) => left == right,
            (
                Self::Variant {
                    tag: left_tag,
                    value: left,
                },
                Self::Variant {
                    tag: right_tag,
                    value: right,
                },
            ) => left_tag == right_tag && left == right,
            (Self::Handle(left), Self::Handle(right)) => left.same(right),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn int_stays_in_the_safe_range() {
        assert_eq!(
            Value::int(MAX_SAFE_INT).unwrap().as_int(),
            Some(MAX_SAFE_INT)
        );
        assert_eq!(
            Value::int(MAX_SAFE_INT + 1).unwrap_err(),
            ValueError::IntOutOfRange(MAX_SAFE_INT + 1)
        );
        assert!(Value::int(MIN_SAFE_INT - 1).is_err());
        assert_eq!(Value::Int(MAX_SAFE_INT + 1).as_int(), None);
    }

    #[test]
    fn floats_compare_by_bits() {
        assert_eq!(Value::Float(f64::NAN), Value::Float(f64::NAN));
        assert_ne!(Value::Float(0.0), Value::Float(-0.0));
    }

    #[test]
    fn records_are_closed_maps() {
        let record = Value::record([("b", Value::Bool(true)), ("a", Value::Unit)]);
        assert_eq!(record.field("a"), Some(&Value::Unit));
        assert_eq!(record.field("c"), None);
        assert_eq!(
            record,
            Value::record([("a", Value::Unit), ("b", Value::Bool(true))])
        );
    }

    #[test]
    fn handles_equal_only_themselves() {
        let left = Value::Handle(HandleToken::new(1_u8));
        let right = Value::Handle(HandleToken::new(1_u8));
        assert_eq!(left, left);
        assert_ne!(left, right);
    }
}
