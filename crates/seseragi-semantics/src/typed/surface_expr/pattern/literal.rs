use crate::typed::semantic_types::{
    semantic_values_have_same_identity, SemanticTypeKey, SemanticValueType,
};
use crate::{TypedPattern, TypedType};
use seseragi_syntax::{decode_string_literal, ByteSpan};
use std::collections::BTreeMap;

use super::{invalid, mismatch, CoveragePattern, PatternAnalysis};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(in crate::typed::surface_expr) enum LiteralPattern {
    Integer(String),
    String(String),
    Char(String),
    Boolean(bool),
}

pub(super) fn type_integer_pattern(
    raw: &str,
    span: ByteSpan,
    expected: &SemanticValueType,
) -> PatternAnalysis {
    let unsigned = raw.strip_prefix('-').unwrap_or(raw);
    let Ok(value) = seseragi_syntax::decode_integer_literal(unsigned) else {
        return invalid(span, "Integer pattern requires a valid Int literal");
    };
    let value = if raw.starts_with('-') { -value } else { value }.to_string();
    type_literal_pattern(
        TypedPattern::Integer {
            value: value.clone(),
            type_ref: expected.type_ref.clone(),
            origin: span,
        },
        LiteralPattern::Integer(value),
        "Int",
        span,
        expected,
    )
}

pub(super) fn type_string_pattern(
    raw: &str,
    span: ByteSpan,
    expected: &SemanticValueType,
) -> PatternAnalysis {
    let value = unquote_string(raw);
    type_literal_pattern(
        TypedPattern::String {
            value: value.clone(),
            type_ref: expected.type_ref.clone(),
            origin: span,
        },
        LiteralPattern::String(value),
        "String",
        span,
        expected,
    )
}

pub(super) fn type_char_pattern(
    raw: &str,
    span: ByteSpan,
    expected: &SemanticValueType,
) -> PatternAnalysis {
    let value = seseragi_syntax::decode_char_literal(raw).unwrap_or_default();
    type_literal_pattern(
        TypedPattern::Char {
            value: value.clone(),
            type_ref: expected.type_ref.clone(),
            origin: span,
        },
        LiteralPattern::Char(value),
        "Char",
        span,
        expected,
    )
}

pub(super) fn type_unit_pattern(span: ByteSpan, expected: &SemanticValueType) -> PatternAnalysis {
    let unit = SemanticValueType {
        type_ref: TypedType::Named {
            name: "Unit".to_owned(),
            arguments: Vec::new(),
        },
        key: SemanticTypeKey::Other,
    };
    if !semantic_values_have_same_identity(expected, &unit) {
        return mismatch(
            span,
            "Unit literal pattern does not match the scrutinee type",
            &unit,
            expected,
        );
    }
    PatternAnalysis {
        typed: TypedPattern::Wildcard {
            type_ref: expected.type_ref.clone(),
            origin: span,
        },
        // `()` is the only value of `Unit`, so this pattern is irrefutable.
        coverage: CoveragePattern::Any,
        locals: BTreeMap::new(),
        issues: Vec::new(),
        invalid: false,
    }
}

pub(super) fn type_boolean_pattern(
    value: bool,
    span: ByteSpan,
    expected: &SemanticValueType,
) -> PatternAnalysis {
    type_literal_pattern(
        TypedPattern::Boolean {
            value,
            type_ref: expected.type_ref.clone(),
            origin: span,
        },
        LiteralPattern::Boolean(value),
        "Bool",
        span,
        expected,
    )
}

fn type_literal_pattern(
    typed: TypedPattern,
    literal: LiteralPattern,
    expected_name: &str,
    span: ByteSpan,
    expected: &SemanticValueType,
) -> PatternAnalysis {
    let primitive = SemanticValueType {
        type_ref: TypedType::Named {
            name: expected_name.to_owned(),
            arguments: Vec::new(),
        },
        key: SemanticTypeKey::Other,
    };
    if !semantic_values_have_same_identity(expected, &primitive) {
        return mismatch(
            span,
            format!("{expected_name} literal pattern does not match the scrutinee type"),
            &primitive,
            expected,
        );
    }
    PatternAnalysis {
        typed,
        coverage: CoveragePattern::Literal(literal),
        locals: BTreeMap::new(),
        issues: Vec::new(),
        invalid: false,
    }
}

fn unquote_string(raw: &str) -> String {
    decode_string_literal(raw).unwrap_or_else(|_| raw.to_owned())
}
