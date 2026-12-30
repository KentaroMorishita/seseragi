//! A parse error written the way another language spells it is reported at
//! the token that gives it away, with the Seseragi spelling. Each rule fires
//! only when the tokens leave no other reading.
use super::{ByteRange, Diagnostic, DiagnosticEdit, DiagnosticFix};
use crate::{SurfaceDecl, Token, TokenKind};

pub(super) fn has_variant_payloads(tokens: &[Token], primary: ByteRange) -> bool {
    let tokens = tokens
        .iter()
        .filter(|token| {
            !matches!(
                token.kind,
                TokenKind::TriviaComment | TokenKind::TriviaSpace | TokenKind::Eof
            )
        })
        .collect::<Vec<_>>();
    variant_payloads(&tokens, primary).is_some()
}

pub(super) fn guide(
    diagnostics: &mut Vec<Diagnostic>,
    tokens: &[Token],
    declarations: &[SurfaceDecl],
    declaration_ranges: &[ByteRange],
) {
    let tokens = tokens
        .iter()
        .filter(|token| {
            !matches!(
                token.kind,
                TokenKind::TriviaComment | TokenKind::TriviaSpace | TokenKind::Eof
            )
        })
        .collect::<Vec<_>>();
    for diagnostic in diagnostics.iter_mut() {
        let guided = match diagnostic.message_key.as_str() {
            "parser.expected-pattern" => match_arm_pattern(&tokens, diagnostic.primary),
            "parser.invalid-type-declaration" => variant_payloads(&tokens, diagnostic.primary),
            "parser.expected-expression" => match_arm_separator(&tokens, diagnostic.primary)
                .or_else(|| block_sequence(&tokens, diagnostic.primary, declarations)),
            _ => None,
        };
        if let Some(guided) = guided {
            diagnostic.message_key = guided.message_key.to_owned();
            diagnostic.primary = guided.primary;
            diagnostic.fixes = guided.fix.into_iter().collect();
        }
    }
    super::mistakes::explain(diagnostics, &tokens, declaration_ranges);
}

pub(super) struct Guided {
    pub(super) message_key: &'static str,
    pub(super) primary: ByteRange,
    pub(super) fix: Option<DiagnosticFix>,
}

pub(super) fn range(token: &Token) -> ByteRange {
    ByteRange {
        start: token.start,
        end: token.end,
    }
}

pub(super) fn opens(token: &Token) -> bool {
    matches!(
        token.kind,
        TokenKind::PunctuationParenLeft
            | TokenKind::PunctuationBraceLeft
            | TokenKind::PunctuationSquareLeft
            | TokenKind::PunctuationListLeft
    )
}

pub(super) fn closes(token: &Token) -> bool {
    matches!(
        token.kind,
        TokenKind::PunctuationParenRight
            | TokenKind::PunctuationBraceRight
            | TokenKind::PunctuationSquareRight
    )
}

/// The significant tokens inside `primary` with their bracket depth.
fn within<'a>(tokens: &'a [&'a Token], primary: ByteRange) -> Vec<(usize, &'a Token)> {
    let mut depth = 0usize;
    tokens
        .iter()
        .filter(|token| primary.start <= token.start && token.end <= primary.end)
        .filter(|token| token.kind != TokenKind::TriviaNewline)
        .map(|token| {
            if closes(token) {
                depth = depth.saturating_sub(1);
            }
            let at = depth;
            if opens(token) {
                depth += 1;
            }
            (at, *token)
        })
        .collect()
}

/// `x if x < 0 -> ...` guards with `when`; `1 | 2 -> ...` is two arms.
fn match_arm_pattern(tokens: &[&Token], primary: ByteRange) -> Option<Guided> {
    let pattern = within(tokens, primary);
    if let [(_, first), (_, second), ..] = pattern.as_slice() {
        let removed = |message_key, title: &str| {
            Some(Guided {
                message_key,
                primary: range(first),
                fix: Some(DiagnosticFix {
                    title: title.to_owned(),
                    edits: vec![DiagnosticEdit {
                        range: ByteRange {
                            start: first.start,
                            end: second.start,
                        },
                        replacement: String::new(),
                    }],
                }),
            })
        };
        if first.kind == TokenKind::IdentifierLower && first.raw == "case" {
            return removed("parser.match-case", "Remove `case`");
        }
        if first.kind == TokenKind::KeywordLet {
            return removed("parser.bind-with-let", "Remove `let`");
        }
    }
    if let Some((_, keyword)) = pattern
        .iter()
        .skip(1)
        .find(|(depth, token)| *depth == 0 && token.kind == TokenKind::KeywordIf)
    {
        return Some(Guided {
            message_key: "parser.match-guard-if",
            primary: range(keyword),
            fix: Some(DiagnosticFix {
                title: "Replace `if` with `when`".to_owned(),
                edits: vec![DiagnosticEdit {
                    range: range(keyword),
                    replacement: "when".to_owned(),
                }],
            }),
        });
    }
    pattern
        .iter()
        .skip(1)
        .find(|(depth, token)| *depth == 0 && token.raw == "|")
        .map(|(_, bar)| Guided {
            message_key: "parser.match-or-pattern",
            primary: range(bar),
            fix: None,
        })
}

/// `Just x -> x, Nothing -> 0` separates arms the way another language does.
fn match_arm_separator(tokens: &[&Token], primary: ByteRange) -> Option<Guided> {
    let body = tokens.partition_point(|token| token.end <= primary.start);
    if tokens[..body].last()?.kind != TokenKind::OperatorArrow {
        return None;
    }
    let mut depth = 0usize;
    let mut comma = None;
    for token in &tokens[body..] {
        if closes(token) {
            if depth == 0 {
                return None;
            }
            depth -= 1;
        } else if opens(token) {
            depth += 1;
        } else if depth == 0 {
            match token.kind {
                TokenKind::PunctuationComma if comma.is_none() => comma = Some(*token),
                TokenKind::OperatorArrow => break,
                // `,` also ends a field whose value is a lambda.
                TokenKind::PunctuationColon
                | TokenKind::OperatorLambda
                | TokenKind::PunctuationSemicolon => return None,
                TokenKind::TriviaNewline if comma.is_none() => return None,
                _ => {}
            }
        }
    }
    let comma = comma?;
    Some(Guided {
        message_key: "parser.match-arm-separator",
        primary: range(comma),
        fix: Some(DiagnosticFix {
            title: "Replace `,` with `;`".to_owned(),
            edits: vec![DiagnosticEdit {
                range: range(comma),
                replacement: ";".to_owned(),
            }],
        }),
    })
}

/// `| Rect Float Float` gives a variant two payload types; it takes one.
fn variant_payloads(tokens: &[&Token], primary: ByteRange) -> Option<Guided> {
    let declaration = within(tokens, primary);
    let mut index = 0;
    while index < declaration.len() {
        let (depth, token) = declaration[index];
        index += 1;
        if depth != 0 || token.raw != "|" {
            continue;
        }
        let Some((_, constructor)) = declaration.get(index) else {
            break;
        };
        if constructor.kind != TokenKind::IdentifierUpper {
            continue;
        }
        index += 1;
        let mut payloads = Vec::new();
        while let Some(end) = type_atom(&declaration, index) {
            payloads.push((declaration[index].1, declaration[end - 1].1));
            index = end;
        }
        if payloads.len() >= 2 {
            let (second, _) = payloads[1];
            let (first, _) = payloads[0];
            let (_, last) = payloads[payloads.len() - 1];
            let written = payloads
                .iter()
                .map(|(start, end)| source_between(tokens, start.start, end.end))
                .collect::<Vec<_>>();
            return Some(Guided {
                message_key: "parser.variant-payloads",
                primary: ByteRange {
                    start: second.start,
                    end: last.end,
                },
                fix: Some(DiagnosticFix {
                    title: "Wrap the payloads in a tuple".to_owned(),
                    edits: vec![DiagnosticEdit {
                        range: ByteRange {
                            start: first.start,
                            end: last.end,
                        },
                        replacement: format!("({})", written.join(", ")),
                    }],
                }),
            });
        }
    }
    None
}

/// One payload type from `start`: a qualified upper name with optional
/// `<...>` arguments, or a bracketed group. Returns the index after it.
fn type_atom(tokens: &[(usize, &Token)], start: usize) -> Option<usize> {
    let (depth, first) = *tokens.get(start)?;
    if depth != 0 {
        return None;
    }
    let mut index = start + 1;
    if opens(first) {
        while let Some((inner, token)) = tokens.get(index) {
            index += 1;
            if *inner == depth && closes(token) {
                return Some(index);
            }
        }
        return None;
    }
    if first.kind != TokenKind::IdentifierUpper {
        return None;
    }
    while tokens
        .get(index)
        .is_some_and(|(_, token)| token.kind == TokenKind::PunctuationDot)
        && tokens
            .get(index + 1)
            .is_some_and(|(_, token)| token.kind == TokenKind::IdentifierUpper)
    {
        index += 2;
    }
    if tokens.get(index).is_some_and(|(_, token)| token.raw == "<") {
        let mut angles = 0usize;
        while let Some((_, token)) = tokens.get(index) {
            index += 1;
            match token.raw.as_str() {
                "<" => angles += 1,
                ">" => angles = angles.saturating_sub(1),
                ">>" => angles = angles.saturating_sub(2),
                _ => {}
            }
            if angles == 0 {
                break;
            }
        }
    }
    Some(index)
}

/// Whether the brace at `open` starts the body of `for pattern <- source`.
fn is_for_body(tokens: &[&Token], open: usize) -> bool {
    let mut depth = 0usize;
    for token in tokens[..open].iter().rev() {
        if closes(token) {
            depth += 1;
            continue;
        }
        if opens(token) {
            if depth == 0 {
                return false;
            }
            depth -= 1;
            continue;
        }
        if depth > 0 {
            continue;
        }
        match token.kind {
            TokenKind::KeywordFor => return true,
            TokenKind::OperatorEquals
            | TokenKind::PunctuationSemicolon
            | TokenKind::KeywordDo
            | TokenKind::KeywordLet
            | TokenKind::KeywordThen
            | TokenKind::KeywordElse => return false,
            _ => {}
        }
    }
    false
}

fn source_between(tokens: &[&Token], start: usize, end: usize) -> String {
    let mut text = String::new();
    let mut previous_end = None;
    for token in tokens
        .iter()
        .filter(|token| start <= token.start && token.end <= end)
    {
        if previous_end.is_some_and(|previous| previous < token.start) {
            text.push(' ');
        }
        text.push_str(&token.raw);
        previous_end = Some(token.end);
    }
    text
}

/// An `effect fn` body `= { a \n b }`, an `if` branch, or a `for` body
/// sequences statements, which `do` does; a `{ }` block ends with one
/// expression.
fn block_sequence(
    tokens: &[&Token],
    primary: ByteRange,
    declarations: &[SurfaceDecl],
) -> Option<Guided> {
    let in_effect_fn = declarations.iter().any(|declaration| {
        let span = declaration.span();
        matches!(declaration, SurfaceDecl::EffectFn { .. })
            && span.start <= primary.start
            && primary.end <= span.end
    });
    if !in_effect_fn {
        return None;
    }
    let at = tokens
        .iter()
        .position(|token| token.start == primary.start)?;
    let mut depth = 0usize;
    let open = (0..at).rev().find(|index| {
        let token = tokens[*index];
        if closes(token) {
            depth += 1;
        } else if opens(token) {
            if depth == 0 {
                return true;
            }
            depth -= 1;
        }
        false
    })?;
    let brace = tokens[open];
    let before = tokens[..open]
        .iter()
        .rev()
        .find(|token| token.kind != TokenKind::TriviaNewline)?;
    if brace.kind != TokenKind::PunctuationBraceLeft {
        return None;
    }
    // `= {`, `then {` and `else {` can take `do` in front of the brace. A
    // `for` body is a block too, but `do` there would read as part of the
    // source, so it gets the message without an edit.
    let prefixable = matches!(
        before.kind,
        TokenKind::OperatorEquals | TokenKind::KeywordThen | TokenKind::KeywordElse
    );
    if !prefixable && !is_for_body(tokens, open) {
        return None;
    }
    // Count the lines inside the braces that start a statement at their top.
    let mut depth = 0usize;
    let mut lines = 0usize;
    let mut line_started = false;
    for token in &tokens[open + 1..] {
        if token.kind == TokenKind::TriviaNewline {
            line_started = false;
            continue;
        }
        if closes(token) {
            if depth == 0 {
                break;
            }
            depth -= 1;
        }
        if depth == 0 && !line_started {
            if token.kind == TokenKind::KeywordLet {
                return None;
            }
            lines += 1;
            line_started = true;
        }
        if opens(token) {
            depth += 1;
        }
    }
    (lines >= 2).then(|| Guided {
        message_key: "parser.block-sequence",
        primary,
        fix: prefixable.then(|| DiagnosticFix {
            title: "Write the body as `do { ... }`".to_owned(),
            edits: vec![DiagnosticEdit {
                range: ByteRange {
                    start: brace.start,
                    end: brace.start,
                },
                replacement: "do ".to_owned(),
            }],
        }),
    })
}
