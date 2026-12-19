fn native_float_parse_error(tag: &'static str, value: V) -> V {
    V::adt(tag, value)
}

fn native_float_invalid(offset: usize) -> V {
    let offset = checked_int_value(i64::try_from(offset).expect("Float parse offset overflow"));
    native_float_parse_error(
        "std/float::InvalidFloat",
        V::Record(Shared::new(Fields::from([(
            "offset".into(),
            V::Int(offset),
        )]))),
    )
}

fn native_float_syntax_error(bytes: &[u8]) -> Option<usize> {
    let digit = |index: usize| bytes.get(index).is_some_and(u8::is_ascii_digit);
    let mut index = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    if !digit(index) {
        return Some(index);
    }
    // A Float literal has no leading zero, so a digit after one is an error.
    let leading_zero = bytes[index] == b'0';
    index += 1;
    while !leading_zero && digit(index) {
        index += 1;
    }
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        if !digit(index) {
            return Some(index);
        }
        while digit(index) {
            index += 1;
        }
    }
    if matches!(bytes.get(index), Some(b'e' | b'E')) {
        index += 1;
        if matches!(bytes.get(index), Some(b'+' | b'-')) {
            index += 1;
        }
        if !digit(index) {
            return Some(index);
        }
        while digit(index) {
            index += 1;
        }
    }
    // All accepted prefix bytes are ASCII. A rejected non-ASCII byte starts
    // its UTF-8 scalar, so this is also the standard parser's UTF-8 offset.
    (index != bytes.len()).then_some(index)
}

fn native_parse_float(text: &str) -> V {
    if text.is_empty() {
        return native_left(native_float_parse_error("std/float::EmptyFloat", V::Unit));
    }
    let special = match text.as_bytes() {
        [b'N', ..] => Some(("NaN", f64::NAN)),
        [b'I', ..] => Some(("Infinity", f64::INFINITY)),
        [b'-', b'I', ..] => Some(("-Infinity", f64::NEG_INFINITY)),
        _ => None,
    };
    if let Some((spelling, value)) = special {
        if text == spelling {
            return native_right(V::Float(value));
        }
        let offset = text
            .bytes()
            .zip(spelling.bytes())
            .take_while(|(actual, expected)| actual == expected)
            .count();
        return native_left(native_float_invalid(offset));
    }
    if let Some(offset) = native_float_syntax_error(text.as_bytes()) {
        // Syntax is checked before conversion, including after an overflowing
        // exponent. This preserves the TS parser's first syntax error.
        return native_left(native_float_invalid(offset));
    }
    let value = text.parse::<f64>().expect("validated decimal Float syntax");
    if value.is_finite() {
        native_right(V::Float(value))
    } else {
        native_left(native_float_parse_error(
            "std/float::FloatParseOverflow",
            V::Unit,
        ))
    }
}

pub fn native_number_parse_operation(name: &'static str, arguments: Vec<V>) -> V {
    if let Some(value) = native_float_conversion_operation(name, &arguments) {
        return value;
    }
    match (name, arguments.as_slice()) {
        ("std/float::parse", [text]) => native_parse_float(native_text(text)),
        ("std/float::EmptyFloat", []) => native_float_parse_error("std/float::EmptyFloat", V::Unit),
        ("std/float::FloatParseOverflow", []) => {
            native_float_parse_error("std/float::FloatParseOverflow", V::Unit)
        }
        ("std/float::InvalidFloat", [value]) => {
            native_float_parse_error("std/float::InvalidFloat", value.clone())
        }
        _ => native_int_parse_operation(name, arguments),
    }
}

#[cfg(test)]
mod float_parse_tests {
    use super::*;

    #[test]
    fn decimal_exponents_special_values_and_signed_underflow_keep_float_bits() {
        clear_dictionaries();
        for (text, expected) in [
            ("0", 0.0_f64),
            ("-0", -0.0),
            ("+0", 0.0),
            ("0.5", 0.5),
            ("10", 10.0),
            ("2.5", 2.5),
            ("+1.5", 1.5),
            ("1.0e2", 100.0),
            ("0e5", 0.0),
            ("0.1E-2", 0.001),
            ("5e-324", f64::from_bits(1)),
            ("-1e-999", -0.0),
            ("1.7976931348623157e308", f64::MAX),
            ("Infinity", f64::INFINITY),
            ("-Infinity", f64::NEG_INFINITY),
        ] {
            let parsed = native_parse_float(text);
            assert!(parsed.tagged("std/prelude::Right"), "{text}");
            let V::Float(value) = parsed.payload() else {
                panic!("Float value for {text}")
            };
            assert_eq!(value.to_bits(), expected.to_bits(), "{text}");
        }
        let parsed = native_parse_float("NaN");
        assert!(parsed.tagged("std/prelude::Right"));
        assert!(matches!(parsed.payload(), V::Float(value) if value.is_nan()));
        drop(parsed);
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn syntax_failure_precedes_overflow_and_keeps_canonical_byte_offsets() {
        clear_dictionaries();
        for (text, name, offset) in [
            ("", "EmptyFloat", None),
            ("+", "InvalidFloat", Some(1)),
            (".", "InvalidFloat", Some(0)),
            (".5", "InvalidFloat", Some(0)),
            ("+.5", "InvalidFloat", Some(1)),
            ("1.", "InvalidFloat", Some(2)),
            ("1.e2", "InvalidFloat", Some(2)),
            ("00", "InvalidFloat", Some(1)),
            ("-01.5", "InvalidFloat", Some(2)),
            ("1e+", "InvalidFloat", Some(3)),
            ("2.5🙂", "InvalidFloat", Some(3)),
            ("🙂", "InvalidFloat", Some(0)),
            ("-雫", "InvalidFloat", Some(1)),
            ("1_0", "InvalidFloat", Some(1)),
            ("0x10", "InvalidFloat", Some(1)),
            (" 1", "InvalidFloat", Some(0)),
            ("1 ", "InvalidFloat", Some(1)),
            ("nan", "InvalidFloat", Some(0)),
            ("N", "InvalidFloat", Some(1)),
            ("NAN", "InvalidFloat", Some(1)),
            ("NaN!", "InvalidFloat", Some(3)),
            ("Inf", "InvalidFloat", Some(3)),
            ("InfinitY", "InvalidFloat", Some(7)),
            ("Infinity ", "InvalidFloat", Some(8)),
            ("-Infi", "InvalidFloat", Some(5)),
            ("-In🙂", "InvalidFloat", Some(3)),
            ("-Infinity🙂", "InvalidFloat", Some(9)),
            ("+Infinity", "InvalidFloat", Some(1)),
            ("-NaN", "InvalidFloat", Some(1)),
            ("1e999x", "InvalidFloat", Some(5)),
            ("1e309", "FloatParseOverflow", None),
            ("-1e309", "FloatParseOverflow", None),
        ] {
            let parsed = native_parse_float(text);
            assert!(parsed.tagged("std/prelude::Left"), "{text}");
            let error = parsed.payload();
            assert!(error.tagged(&format!("std/float::{name}")), "{text}");
            if let Some(offset) = offset {
                assert!(
                    matches!(error.payload().field("offset"), V::Int(value) if value == offset)
                );
            }
        }
        assert_eq!(LIVE.with(Cell::get), 0);
    }
}
