use super::{block, find_matching_brace, parse_expression_range, ExpressionParser};
use crate::line_continuation::{ends_after_operator, starts_with_operator};
use crate::surface::pattern::parse_pattern_range;
use crate::surface_model::{ByteSpan, SurfaceExpr};
use crate::token::{Token, TokenKind};

pub(super) fn parse(parser: &mut ExpressionParser<'_>, for_token: &Token) -> Option<SurfaceExpr> {
    parser.skip_trivia();
    let pattern_start = parser.cursor;
    let bind = top_level_token(
        parser.tokens,
        pattern_start,
        parser.end,
        TokenKind::OperatorBind,
    )?;
    let pattern = parse_pattern_range(parser.tokens, pattern_start, bind);
    let body_open = top_level_token(
        parser.tokens,
        bind + 1,
        parser.end,
        TokenKind::PunctuationBraceLeft,
    )?;
    let source = parse_expression_range(parser.tokens, bind + 1, body_open)?;
    let body_close = find_matching_brace(parser.tokens, body_open, parser.end)?;
    // The body is a block. A body on one logical line keeps its plain
    // expression shape. A body with several lines parses as a block, so a
    // second expression statement reports the block error instead of joining
    // the lines into one application. The line check only scans tokens:
    // parsing the body to count its statements would parse nested `for`
    // bodies again at every level.
    let body = if starts_several_lines(parser.tokens, body_open + 1, body_close) {
        let open = parser.tokens[body_open].clone();
        parser.cursor = body_open + 1;
        match block::parse(parser, &open)? {
            SurfaceExpr::Block { items, result, .. } if items.is_empty() => *result,
            body => body,
        }
    } else {
        parse_expression_range(parser.tokens, body_open + 1, body_close)?
    };
    parser.cursor = body_close + 1;

    let end = parser.tokens[body_close].end;
    Some(SurfaceExpr::EffectfulFor {
        pattern,
        source: Box::new(source),
        body: Box::new(body),
        span: ByteSpan {
            start: for_token.start,
            end,
        },
    })
}

/// Whether `tokens[start..end]` has more than one line or `;`-separated
/// statement at its top nesting level. A line that continues the one before
/// it with an operator does not count.
fn starts_several_lines(tokens: &[Token], start: usize, end: usize) -> bool {
    let mut depth = 0usize;
    let mut lines = 0usize;
    let mut line_start = None::<usize>;
    let mut after_newline = true;
    for index in start..end {
        let token = &tokens[index];
        match token.kind {
            TokenKind::TriviaNewline | TokenKind::PunctuationSemicolon if depth == 0 => {
                after_newline = true;
                continue;
            }
            TokenKind::TriviaNewline | TokenKind::TriviaSpace | TokenKind::TriviaComment => {
                continue
            }
            _ => {}
        }
        if depth == 0 && after_newline {
            let continues = line_start.is_some_and(|previous| {
                ends_after_operator(tokens, previous, index)
                    || starts_with_operator(tokens, index, end)
            });
            if !continues {
                lines += 1;
                if lines > 1 {
                    return true;
                }
                line_start = Some(index);
            }
        }
        after_newline = false;
        match token.kind {
            TokenKind::PunctuationParenLeft
            | TokenKind::PunctuationBraceLeft
            | TokenKind::PunctuationSquareLeft
            | TokenKind::PunctuationListLeft => depth += 1,
            TokenKind::PunctuationParenRight
            | TokenKind::PunctuationBraceRight
            | TokenKind::PunctuationSquareRight => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    false
}

fn top_level_token(
    tokens: &[Token],
    start: usize,
    end: usize,
    expected: TokenKind,
) -> Option<usize> {
    let mut parens = 0usize;
    let mut squares = 0usize;
    let mut braces = 0usize;
    for (index, token) in tokens.iter().enumerate().take(end).skip(start) {
        if token.kind == expected && parens == 0 && squares == 0 && braces == 0 {
            return Some(index);
        }
        match token.kind {
            TokenKind::PunctuationParenLeft => parens += 1,
            TokenKind::PunctuationParenRight => parens = parens.saturating_sub(1),
            TokenKind::PunctuationListLeft | TokenKind::PunctuationSquareLeft => squares += 1,
            TokenKind::PunctuationSquareRight => squares = squares.saturating_sub(1),
            TokenKind::PunctuationBraceLeft => braces += 1,
            TokenKind::PunctuationBraceRight => braces = braces.saturating_sub(1),
            _ => {}
        }
    }
    None
}
