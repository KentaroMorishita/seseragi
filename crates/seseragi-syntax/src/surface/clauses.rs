//! Parts of a declaration header that the grammar does not have but that
//! recovery would otherwise read as absent (Appendix A).
use super::SurfaceParser;
use crate::{Diagnostic, TokenKind};

/// What reports a whole header that did not parse. A finding inside the header
/// says more, so it replaces these.
const WHOLE_HEADER: [&str; 6] = [
    "parser.invalid-effect-function-header",
    "parser.function-annotations-required",
    "parser.operator-signature-required",
    "parser.custom-operator-signature-required",
    "parser.invalid-type-declaration",
    "parser.invalid-declaration-header",
];

impl SurfaceParser<'_> {
    pub(super) fn report_header_parts(&self, diagnostics: &mut Vec<Diagnostic>) {
        let end = self.non_eof_token_count;
        let mut found = Vec::new();
        let starts = self.top_level_declaration_starts();
        let mut braces = 0usize;
        for keyword in 0..end {
            match self.kind_at(keyword) {
                Some(TokenKind::PunctuationBraceLeft) => braces += 1,
                Some(TokenKind::PunctuationBraceRight) => braces = braces.saturating_sub(1),
                _ => {}
            }
            let top_level = braces == 0;
            match self.raw_at(keyword) {
                Some(
                    raw @ ("fn" | "type" | "alias" | "newtype" | "struct" | "trait" | "operator"
                    | "impl" | "instance"),
                ) if self.starts_header(keyword, top_level) => {
                    let limit = starts
                        .get(starts.partition_point(|&start| start <= keyword))
                        .copied()
                        .unwrap_or(end);
                    self.header_parts(keyword, raw, top_level, limit, &mut found);
                }
                _ => {}
            }
        }
        diagnostics.retain(|diagnostic| {
            !WHOLE_HEADER.contains(&diagnostic.message_key.as_str())
                || !found.iter().any(|part: &Diagnostic| {
                    diagnostic.primary.start <= part.primary.start
                        && part.primary.end <= diagnostic.primary.end
                })
        });
        diagnostics.append(&mut found);
    }

    /// Whether the word at `keyword` starts a header. Except for `fn`, the
    /// words that do are names elsewhere, as in `let type = 1` (1.9).
    fn starts_header(&self, keyword: usize, top_level: bool) -> bool {
        if self.kind_at(keyword) == Some(TokenKind::KeywordFn) {
            return true;
        }
        let names_a_part = self
            .next_significant_token(keyword + 1, self.non_eof_token_count)
            .is_some_and(|next| match self.raw_at(keyword) {
                Some("operator") => {
                    self.operator_spelling(next).is_some()
                        || matches!(self.raw_at(next), Some("infix" | "infixl" | "infixr"))
                }
                Some("impl" | "instance") => {
                    self.is_angle_left(next)
                        || self.kind_at(next) == Some(TokenKind::IdentifierUpper)
                }
                _ => self.kind_at(next) == Some(TokenKind::IdentifierUpper),
            });
        let previous = (0..keyword).rev().find(|index| {
            !matches!(
                self.kind_at(*index),
                Some(TokenKind::TriviaSpace | TokenKind::TriviaComment)
            )
        });
        let opaque = previous.is_some_and(|previous| self.raw_at(previous) == Some("opaque"));
        // Inside braces, the declarations of these are the `operator` of an
        // `impl` and the `opaque type` of a `foreign` block.
        names_a_part
            && (top_level || opaque || self.raw_at(keyword) == Some("operator"))
            && previous.is_none_or(|previous| {
                matches!(
                    self.kind_at(previous),
                    Some(
                        TokenKind::TriviaNewline
                            | TokenKind::PunctuationSemicolon
                            | TokenKind::PunctuationBraceLeft
                            | TokenKind::PunctuationBraceRight
                            | TokenKind::KeywordPub
                            | TokenKind::LiteralString
                    )
                ) || opaque
            })
    }

    fn header_parts(
        &self,
        keyword: usize,
        raw: &str,
        top_level: bool,
        limit: usize,
        found: &mut Vec<Diagnostic>,
    ) {
        let end = self.non_eof_token_count;
        let next = |index: usize| self.next_significant_token(index + 1, end);
        let named = !matches!(raw, "operator" | "impl" | "instance");
        let before_parameters = if named {
            match next(keyword).filter(|name| self.identifier_name_at(*name).is_some()) {
                Some(name) => name,
                None => return,
            }
        } else {
            keyword
        };
        let open = next(before_parameters).filter(|open| self.is_angle_left(*open));
        match open.and_then(|open| Some((open, next(open)?))) {
            // `operator <> a: ...` names an operator `<>`, which its own check
            // refuses; only a fixity after it makes this a parameter list.
            Some((_, close))
                if raw == "operator"
                    && self.raw_at(close) == Some(">")
                    && !next(close).is_some_and(|fixity| {
                        matches!(
                            self.raw_at(fixity),
                            Some("infix" | "infixl" | "infixr" | "prefix")
                        )
                    }) => {}
            Some((open, close)) if self.raw_at(close) == Some(">") => {
                found.extend(self.part("parser.empty-type-parameters", open, close));
            }
            // After `operator`, `<` can also start the name of the operator.
            Some((_, first))
                if raw == "operator" && self.kind_at(first) != Some(TokenKind::IdentifierUpper) => {
            }
            Some((open, _)) => found.extend(self.type_parameter_list(open, limit)),
            None if raw == "trait" => found.extend(self.part(
                "parser.trait-type-parameter-required",
                before_parameters,
                before_parameters,
            )),
            _ => {}
        }

        let mut seen: Vec<&str> = Vec::new();
        let mut depth = 0usize;
        let mut cursor = before_parameters;
        while let Some(index) = next(cursor) {
            cursor = index;
            match self.kind_at(index) {
                _ if matches!(self.raw_at(index), Some("(" | "[" | "`[" | "{")) => {
                    depth += 1;
                    continue;
                }
                _ if matches!(self.raw_at(index), Some(")" | "]" | "}")) => {
                    if depth == 0 {
                        return;
                    }
                    depth -= 1;
                    continue;
                }
                _ if depth > 0 => continue,
                Some(TokenKind::OperatorEquals | TokenKind::PunctuationSemicolon) => return,
                _ => {}
            }
            let Some(word) = self.raw_at(index) else {
                return;
            };
            match word {
                "fn" | "let" | "effect" | "rec" | "pub" => return,
                word if crate::declaration::is_contextual_declaration_start(word)
                    && self.starts_header(index, top_level) =>
                {
                    return
                }
                "with" | "fails" | "where" | "deriving" => {}
                _ => continue,
            }
            if seen.contains(&word) {
                found.extend(self.part("parser.duplicate-clause", index, index));
                return;
            }
            seen.push(word);
            let empty = match next(index) {
                None => true,
                Some(after) => {
                    matches!(
                        self.kind_at(after),
                        Some(TokenKind::OperatorEquals | TokenKind::PunctuationSemicolon)
                    ) || matches!(
                        self.raw_at(after),
                        Some("with" | "fails" | "where" | "deriving")
                    ) || (self.kind_at(after) == Some(TokenKind::PunctuationBraceLeft)
                        && matches!(word, "where" | "deriving"))
                }
            };
            if empty {
                found.extend(self.part("parser.empty-clause", index, index));
                return;
            }
        }
    }

    /// Checks `type-params` of Appendix A from its `<`, and reports the first
    /// token that does not belong there. A parameter with its own list takes a
    /// type constructor: `F<_>`, or `F<_, _>` for two type arguments.
    fn type_parameter_list(&self, open: usize, end: usize) -> Option<Diagnostic> {
        let next = |index: usize| self.next_significant_token(index + 1, end);
        let invalid = |key: &str, index: Option<usize>| {
            let index = index.unwrap_or(open);
            self.part(key, index, index)
        };
        let list = "parser.invalid-type-parameters";
        let holes = "parser.invalid-constructor-parameter";
        let mut last = open;
        loop {
            let item = next(last);
            if last != open && item.is_some_and(|close| self.is_angle_right(close)) {
                return None;
            }
            let Some(name) = item.filter(|name| self.identifier_name_at(*name).is_some()) else {
                return invalid(list, item);
            };
            let mut separator = next(name);
            if let Some(inner) = separator.filter(|inner| self.is_angle_left(*inner)) {
                let mut last_hole = inner;
                separator = loop {
                    let hole = next(last_hole);
                    if let Some(close) = hole.filter(|close| self.is_angle_right(*close)) {
                        if last_hole == inner {
                            return self.part(holes, inner, close);
                        }
                        break next(close);
                    }
                    let Some(hole) = hole.filter(|hole| self.raw_at(*hole) == Some("_")) else {
                        return invalid(holes, hole);
                    };
                    match next(hole) {
                        Some(comma) if self.is_comma(comma) => last_hole = comma,
                        Some(close) if self.is_angle_right(close) => break next(close),
                        other => return invalid(holes, other),
                    }
                };
            }
            match separator {
                Some(comma) if self.is_comma(comma) => last = comma,
                Some(close) if self.is_angle_right(close) => return None,
                other => return invalid(list, other),
            }
        }
    }

    fn is_comma(&self, index: usize) -> bool {
        self.kind_at(index) == Some(TokenKind::PunctuationComma)
    }

    fn part(&self, message_key: &str, first: usize, last: usize) -> Option<Diagnostic> {
        let span = self.declaration_span(first, last + 1)?;
        Some(super::validation::error(message_key, span))
    }
}
