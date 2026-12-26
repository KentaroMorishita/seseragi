//! Parts of a declaration header that the grammar does not have but that
//! recovery would otherwise read as absent (Appendix A).
use super::SurfaceParser;
use crate::{Diagnostic, TokenKind};

/// What reports a whole header that did not parse. A finding inside the header
/// says more, so it replaces these.
const WHOLE_HEADER: [&str; 5] = [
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
        for keyword in 0..end {
            match self.raw_at(keyword) {
                Some(
                    raw @ ("fn" | "type" | "alias" | "newtype" | "struct" | "trait" | "operator"
                    | "impl" | "instance"),
                ) => self.header_parts(keyword, raw, &mut found),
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

    fn header_parts(&self, keyword: usize, raw: &str, found: &mut Vec<Diagnostic>) {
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
                    && !next(close).is_some_and(|fixity| {
                        matches!(
                            self.raw_at(fixity),
                            Some("infix" | "infixl" | "infixr" | "prefix")
                        )
                    }) => {}
            Some((open, close)) if self.raw_at(close) == Some(">") => {
                found.extend(self.part("parser.empty-type-parameters", open, close));
            }
            Some((open, _)) => self.constructor_parameters(open, found),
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
                "fn" | "type" | "alias" | "newtype" | "struct" | "trait" | "operator" | "impl"
                | "instance" | "let" | "effect" | "rec" | "foreign" | "import" | "pub" => return,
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

    /// A parameter with its own list takes a type constructor, and that list
    /// holds one `_` for each type argument: `F<_>` or `F<_, _>`.
    fn constructor_parameters(&self, open: usize, found: &mut Vec<Diagnostic>) {
        let end = self.non_eof_token_count;
        let next = |index: usize| self.next_significant_token(index + 1, end);
        let mut cursor = open;
        while let Some(name) = next(cursor).filter(|name| self.identifier_name_at(*name).is_some())
        {
            let mut separator = next(name);
            if let Some(inner) = separator.filter(|inner| self.is_angle_left(*inner)) {
                let mut slot = next(inner);
                if let Some(close) = slot.filter(|close| self.is_angle_right(*close)) {
                    found.extend(self.part("parser.invalid-constructor-parameter", inner, close));
                    return;
                }
                while let Some(index) = slot.filter(|index| !self.is_angle_right(*index)) {
                    if self.raw_at(index) != Some("_") {
                        found.extend(self.part(
                            "parser.invalid-constructor-parameter",
                            index,
                            index,
                        ));
                        return;
                    }
                    slot = next(index);
                    if slot.is_some_and(|comma| self.is_comma(comma)) {
                        slot = slot.and_then(next);
                    }
                }
                separator = slot.and_then(next);
            }
            match separator.filter(|comma| self.is_comma(*comma)) {
                Some(comma) => cursor = comma,
                None => return,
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
