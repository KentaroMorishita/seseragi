//! `{ x: 1 y: 2 }` lacks a `,`, but it parses: `:` is the List cons operator,
//! so the value of `x` is `1 y` in front of `2`. An unresolved name that
//! stands where the next field would start is reported as that field, unless
//! it can also be a misspelled name in a List: `{ xs: f nme : rest }`.
use seseragi_syntax::{
    lex, ByteRange, Diagnostic, DiagnosticEdit, DiagnosticFix, Token, TokenKind,
};

pub(super) fn guide_field_separators(diagnostics: &mut Vec<Diagnostic>, source: &str) {
    if !diagnostics
        .iter()
        .any(|diagnostic| is_before_colon(diagnostic, source))
    {
        return;
    }
    let tokens = lex("", source)
        .tokens
        .into_iter()
        .filter(|token| {
            !matches!(
                token.kind,
                TokenKind::TriviaComment
                    | TokenKind::TriviaSpace
                    | TokenKind::TriviaNewline
                    | TokenKind::Eof
            )
        })
        .collect::<Vec<_>>();
    let mut values = Vec::new();
    for diagnostic in diagnostics.iter_mut() {
        if !is_before_colon(diagnostic, source) {
            continue;
        }
        let Some((value, previous_end)) = field_after_value(&tokens, source, diagnostic.primary)
        else {
            continue;
        };
        values.push(value);
        diagnostic.message_key = "record.field-separator".to_owned();
        diagnostic.related.clear();
        diagnostic.fixes = vec![DiagnosticFix {
            title: "Add `,`".to_owned(),
            edits: vec![DiagnosticEdit {
                range: ByteRange {
                    start: previous_end,
                    end: previous_end,
                },
                replacement: ",".to_owned(),
            }],
        }];
    }
    // The value was read together with the field after it, so its type is wrong.
    diagnostics.retain(|diagnostic| {
        diagnostic.code != "SES-T0101"
            || !values.iter().any(|value| {
                value.start <= diagnostic.primary.start && diagnostic.primary.end <= value.end
            })
    });
}

fn is_before_colon(diagnostic: &Diagnostic, source: &str) -> bool {
    diagnostic.message_key == "name.unresolved"
        && source
            .get(diagnostic.primary.end..)
            .is_some_and(|rest| rest.trim_start().starts_with(':'))
}

/// The value that the field name at `name` was read into, and the end of the
/// token before that name.
fn field_after_value(
    tokens: &[Token],
    source: &str,
    name: ByteRange,
) -> Option<(ByteRange, usize)> {
    let at = tokens.iter().position(|token| token.start == name.start)?;
    if tokens[at].kind != TokenKind::IdentifierLower || tokens[at].end != name.end {
        return None;
    }
    let previous = tokens.get(at.checked_sub(1)?)?;
    let ends_value = closes(previous) || is_operand(previous);
    if !ends_value {
        return None;
    }
    let mut depth = 0usize;
    let mut item = None;
    let open = (0..at).rev().find(|index| {
        let token = &tokens[*index];
        if closes(token) {
            depth += 1;
        } else if opens(token) {
            if depth == 0 {
                return true;
            }
            depth -= 1;
        } else if depth == 0 && token.kind == TokenKind::PunctuationComma && item.is_none() {
            item = Some(*index);
        }
        false
    })?;
    if tokens[open].kind != TokenKind::PunctuationBraceLeft {
        return None;
    }
    // The item around the name is a field too, so the braces hold a record.
    let item = item.unwrap_or(open);
    if tokens.get(item + 1)?.kind != TokenKind::IdentifierLower
        || tokens.get(item + 2)?.kind != TokenKind::PunctuationColon
    {
        return None;
    }
    let mut depth = 0usize;
    let end = at
        + tokens[at..].iter().position(|token| {
            if closes(token) {
                if depth == 0 {
                    return true;
                }
                depth -= 1;
            } else if opens(token) {
                depth += 1;
            }
            depth == 0 && token.kind == TokenKind::PunctuationComma
        })?;
    let on_new_line = source.get(previous.end..name.start)?.contains('\n');
    if !on_new_line && is_applied(tokens, item + 3, at) && can_be_list(&tokens[at + 2..end]) {
        return None;
    }
    Some((
        ByteRange {
            start: tokens[item + 2].end,
            end: tokens[end].start,
        },
        previous.end,
    ))
}

/// Whether the token at `at` can be the argument of a function in the value
/// that starts at `value`. A literal or a collection takes no argument.
fn is_applied(tokens: &[Token], value: usize, at: usize) -> bool {
    let mut depth = 0usize;
    let mut head = at;
    for index in (value..at).rev() {
        let token = &tokens[index];
        if closes(token) {
            depth += 1;
        } else if opens(token) {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && !is_operand(token) && token.kind != TokenKind::PunctuationDot {
            break;
        }
        head = index;
    }
    matches!(
        tokens[head].kind,
        TokenKind::IdentifierLower | TokenKind::IdentifierUpper | TokenKind::PunctuationParenLeft
    )
}

/// Whether the tokens after a `:` can end in a List, as its right side must.
fn can_be_list(tokens: &[Token]) -> bool {
    let mut depth = 0usize;
    let mut last = 0;
    for (index, token) in tokens.iter().enumerate() {
        if opens(token) {
            depth += 1;
        } else if closes(token) {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && token.kind == TokenKind::PunctuationColon {
            last = index + 1;
        }
    }
    tokens.get(last).is_some_and(|first| {
        !is_literal(first)
            && !matches!(
                first.kind,
                TokenKind::PunctuationBraceLeft | TokenKind::PunctuationSquareLeft
            )
    })
}

fn is_operand(token: &Token) -> bool {
    is_literal(token)
        || matches!(
            token.kind,
            TokenKind::IdentifierLower | TokenKind::IdentifierUpper
        )
}

fn is_literal(token: &Token) -> bool {
    matches!(
        token.kind,
        TokenKind::LiteralBoolean
            | TokenKind::LiteralFloat
            | TokenKind::LiteralInteger
            | TokenKind::LiteralChar
            | TokenKind::LiteralString
            | TokenKind::LiteralTemplate
    )
}

fn opens(token: &Token) -> bool {
    matches!(
        token.kind,
        TokenKind::PunctuationParenLeft
            | TokenKind::PunctuationBraceLeft
            | TokenKind::PunctuationSquareLeft
            | TokenKind::PunctuationListLeft
    )
}

fn closes(token: &Token) -> bool {
    matches!(
        token.kind,
        TokenKind::PunctuationParenRight
            | TokenKind::PunctuationBraceRight
            | TokenKind::PunctuationSquareRight
    )
}
