//! An expression that does not parse is an error for all of it. The errors
//! that no guidance explains point at the token where the parser stopped.
use super::{ByteRange, Diagnostic};
use crate::surface::expression::failure;
use crate::{Token, TokenKind};

pub(super) fn point_at(diagnostics: &mut [Diagnostic], tokens: &[Token]) {
    for index in 0..diagnostics.len() {
        let general = &diagnostics[index];
        if general.message_key != "parser.expected-expression" {
            continue;
        }
        let Some(found) = find(general.primary, tokens) else {
            continue;
        };
        let primary = ByteRange {
            start: found.span.start,
            end: found.span.end,
        };
        if diagnostics
            .iter()
            .enumerate()
            .any(|(other, diagnostic)| other != index && diagnostic.primary == primary)
        {
            continue;
        }
        let diagnostic = &mut diagnostics[index];
        diagnostic.primary = primary;
        if found.in_lambda_parameters && is_not_a_name(tokens, primary) {
            diagnostic.message_key = "parser.lambda-parameter".to_owned();
        }
    }
}

fn find(general: ByteRange, tokens: &[Token]) -> Option<failure::Failure> {
    let start = tokens.partition_point(|token| token.start < general.start);
    if let Some(template) = start.checked_sub(1).map(|index| &tokens[index]) {
        if template.kind == TokenKind::LiteralTemplate && general.end < template.end {
            return find_in_template(general, template);
        }
    }
    let end = tokens.partition_point(|token| token.end <= general.end);
    let first = first_significant(tokens, start, end)?;
    // A range of one token already is the place.
    if first_significant(tokens, first + 1, end).is_none() {
        return None;
    }
    let (first, end) = around_fields(tokens, first, end);
    failure::find(tokens, first, end)
}

/// Braces that do not hold a record are read as a block, so an error in a
/// field is one for all fields. Only with the braces do they read as fields.
fn around_fields(tokens: &[Token], first: usize, end: usize) -> (usize, usize) {
    let is = |index: Option<usize>, kind| index.is_some_and(|index| tokens[index].kind == kind);
    let open = (0..first)
        .rev()
        .find(|index| is_significant(&tokens[*index]));
    let close = first_significant(tokens, end, tokens.len());
    let after_name = first_significant(tokens, first + 1, end);
    match (open, close) {
        (Some(open), Some(close))
            if is(Some(open), TokenKind::PunctuationBraceLeft)
                && is(Some(close), TokenKind::PunctuationBraceRight)
                && is(Some(first), TokenKind::IdentifierLower)
                && is(after_name, TokenKind::PunctuationColon) =>
        {
            (open, close + 1)
        }
        _ => (first, end),
    }
}

fn find_in_template(general: ByteRange, template: &Token) -> Option<failure::Failure> {
    let raw = template
        .raw
        .get(general.start - template.start..general.end - template.start)?;
    let mut tokens = crate::lex("<template>", raw).tokens;
    for token in &mut tokens {
        token.start += general.start;
        token.end += general.start;
    }
    let end = tokens
        .iter()
        .position(|token| token.kind == TokenKind::Eof)
        .unwrap_or(tokens.len());
    let first = first_significant(&tokens, 0, end)?;
    failure::find(&tokens, first, end)
}

fn first_significant(tokens: &[Token], start: usize, end: usize) -> Option<usize> {
    (start..end).find(|index| is_significant(&tokens[*index]))
}

fn is_significant(token: &Token) -> bool {
    !matches!(
        token.kind,
        TokenKind::TriviaSpace | TokenKind::TriviaNewline | TokenKind::TriviaComment
    )
}

/// `\(x, y) -> x` writes a pattern, and `\-> x` nothing.
fn is_not_a_name(tokens: &[Token], primary: ByteRange) -> bool {
    tokens
        .binary_search_by_key(&primary.start, |token| token.start)
        .is_ok_and(|index| {
            tokens[index].kind == TokenKind::OperatorArrow || super::guidance::opens(&tokens[index])
        })
}
