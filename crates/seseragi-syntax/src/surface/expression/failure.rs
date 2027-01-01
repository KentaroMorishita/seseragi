//! Where a parse of an expression gave up. The surface tree marks a broken
//! expression as a whole, so an error message looks for the exact place here.
use super::{parse_expression_range, token_span};
use crate::surface_model::ByteSpan;
use crate::token::{Token, TokenKind};
use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    pub(crate) span: ByteSpan,
    /// The place asks for the name of a lambda parameter.
    pub(crate) in_lambda_parameters: bool,
}

#[derive(Clone, Copy)]
enum Search {
    Off,
    /// The last place so far. Nested ranges are parsed on their own, and the
    /// one that fails knows the place better than those around it.
    On(Option<Failure>),
}

thread_local! { static SEARCH: Cell<Search> = const { Cell::new(Search::Off) }; }

/// Parses `start..end`, which holds an error, again and tells where it stops.
pub(crate) fn find(tokens: &[Token], start: usize, end: usize) -> Option<Failure> {
    SEARCH.set(Search::On(None));
    let _ = parse_expression_range(tokens, start, end);
    match SEARCH.replace(Search::Off) {
        Search::On(failure) => failure,
        Search::Off => None,
    }
}

/// Whether [`find`] is at work. It needs every range to be read anew.
pub(super) fn is_searching() -> bool {
    matches!(SEARCH.get(), Search::On(_))
}

/// Called with the index of the token that a range could not go on from.
pub(super) fn record(tokens: &[Token], start: usize, end: usize, at: usize) {
    let Search::On(last) = SEARCH.get() else {
        return;
    };
    let Some(failure) = locate(tokens, start, end, at) else {
        return;
    };
    if last.is_none_or(|last| last.span.start < failure.span.start) {
        SEARCH.set(Search::On(Some(failure)));
    }
}

fn locate(tokens: &[Token], start: usize, end: usize, at: usize) -> Option<Failure> {
    let at = at.min(end);
    let previous = (start..at).rev().find(|index| !is_trivia(&tokens[*index]));
    let stopped = previous.map_or(at, |previous| previous + 1);
    let stopped = (stopped..tokens.len()).find(|index| !is_space(&tokens[*index]))?;
    let ends_here = matches!(
        tokens[stopped].kind,
        TokenKind::TriviaNewline | TokenKind::Eof | TokenKind::PunctuationSemicolon
    );
    let span = match previous {
        // Nothing follows on this line, so the end of the line lacks it.
        Some(previous) if ends_here => ByteSpan {
            start: tokens[previous].end,
            end: tokens[previous].end,
        },
        _ => token_span(&tokens[stopped]),
    };
    let in_lambda_parameters = (start..at)
        .rev()
        .map(|index| tokens[index].kind)
        .find(|kind| {
            !matches!(
                kind,
                TokenKind::IdentifierLower
                    | TokenKind::Wildcard
                    | TokenKind::TriviaSpace
                    | TokenKind::TriviaNewline
                    | TokenKind::TriviaComment
            )
        })
        == Some(TokenKind::OperatorLambda);
    Some(Failure {
        span,
        in_lambda_parameters,
    })
}

fn is_space(token: &Token) -> bool {
    matches!(
        token.kind,
        TokenKind::TriviaSpace | TokenKind::TriviaComment
    )
}

fn is_trivia(token: &Token) -> bool {
    is_space(token) || token.kind == TokenKind::TriviaNewline
}
