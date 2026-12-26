use crate::token::{Token, TokenKind, TokenStream};
use unicode_ident::{is_xid_continue, is_xid_start};

pub fn lex(source_name: impl Into<String>, source: &str) -> TokenStream {
    lex_with_options(source_name, source, false)
}

pub(crate) fn lex_recovering_bracket_templates(
    source_name: impl Into<String>,
    source: &str,
) -> TokenStream {
    lex_with_options(source_name, source, true)
}

fn lex_with_options(
    source_name: impl Into<String>,
    source: &str,
    recover_bracket_templates: bool,
) -> TokenStream {
    let mut lexer = Lexer {
        source,
        cursor: 0,
        tokens: Vec::new(),
        recover_bracket_templates,
    };
    lexer.scan_all();
    TokenStream::new(source_name, lexer.tokens)
}

struct Lexer<'source> {
    source: &'source str,
    cursor: usize,
    tokens: Vec<Token>,
    recover_bracket_templates: bool,
}

impl Lexer<'_> {
    fn scan_all(&mut self) {
        while self.cursor < self.source.len() {
            let start = self.cursor;
            let Some(char) = self.peek_char() else {
                break;
            };
            match char {
                ' ' | '\t' => {
                    self.scan_run(TokenKind::TriviaSpace, |char| matches!(char, ' ' | '\t'))
                }
                '\r' if self.starts_with("\r\n") => self.scan_crlf(),
                '\n' => self.scan_newline(),
                '(' => self.bump_fixed(TokenKind::PunctuationParenLeft, start, char),
                ')' => self.bump_fixed(TokenKind::PunctuationParenRight, start, char),
                '{' => self.bump_fixed(TokenKind::PunctuationBraceLeft, start, char),
                '}' => self.bump_fixed(TokenKind::PunctuationBraceRight, start, char),
                '[' => self.bump_fixed(TokenKind::PunctuationSquareLeft, start, char),
                ']' => self.bump_fixed(TokenKind::PunctuationSquareRight, start, char),
                ',' => self.bump_fixed(TokenKind::PunctuationComma, start, char),
                ';' => self.bump_fixed(TokenKind::PunctuationSemicolon, start, char),
                '.' if self.starts_with("...") => {
                    self.bump_fixed_raw(TokenKind::PunctuationEllipsis, start, "...")
                }
                '.' if self.starts_with("..=") => {
                    self.bump_fixed_raw(TokenKind::OperatorRangeInclusive, start, "..=")
                }
                '.' if self.starts_with("..") => {
                    self.bump_fixed_raw(TokenKind::OperatorRangeExclusive, start, "..")
                }
                '.' if self
                    .source
                    .get(start + 1..)
                    .and_then(|rest| rest.chars().next())
                    .is_some_and(|next| next.is_ascii_digit()) =>
                {
                    self.scan_number()
                }
                // `=` alone ends a header, so `.=` has to be one token.
                '.' if self.starts_with(".=") => self.scan_operator_run(),
                '.' => self.bump_fixed(TokenKind::PunctuationDot, start, char),
                '<' if self.starts_with("<-")
                    || self.starts_with("<=")
                    || self.starts_with("<<")
                    || self.starts_with("<$>")
                    || self.starts_with("<*>") =>
                {
                    self.scan_operator_run()
                }
                '<' => self.bump_fixed(TokenKind::OperatorComparison, start, char),
                '>' if self.starts_with(">=") || self.starts_with(">>=") => {
                    self.scan_operator_run()
                }
                '>' => self.bump_fixed(TokenKind::OperatorComparison, start, char),
                '\'' => self.scan_quoted(TokenKind::LiteralChar, '\''),
                '"' => self.scan_quoted(TokenKind::LiteralString, '"'),
                '`' if self.starts_with("`[") => {
                    if self.recover_bracket_templates {
                        if let Some(end) =
                            crate::template::single_line_bracket_template_end(self.source, start)
                        {
                            self.cursor = end;
                            self.push(TokenKind::Unknown, start, end);
                        } else {
                            self.bump_fixed_raw(TokenKind::PunctuationListLeft, start, "`[");
                        }
                    } else {
                        self.bump_fixed_raw(TokenKind::PunctuationListLeft, start, "`[");
                    }
                }
                '`' => self.scan_template(),
                '\\' => self.bump_fixed(TokenKind::OperatorLambda, start, char),
                '0'..='9' => self.scan_number(),
                char if char == '_' || is_xid_start(char) => self.scan_identifier(),
                '/' if self.starts_with("//") => self.scan_line_comment(),
                char if is_operator_char(char) => self.scan_operator_run(),
                _ => self.bump_fixed(TokenKind::Unknown, start, char),
            }
        }
        self.tokens
            .push(Token::new(TokenKind::Eof, self.cursor, self.cursor, ""));
    }

    fn scan_newline(&mut self) {
        let start = self.cursor;
        self.cursor += 1;
        self.push(TokenKind::TriviaNewline, start, self.cursor);
    }

    fn scan_crlf(&mut self) {
        let start = self.cursor;
        self.cursor += 2;
        self.push(TokenKind::TriviaNewline, start, self.cursor);
    }

    fn scan_identifier(&mut self) {
        // Keep in step with `is_identifier_spelling`.
        let start = self.cursor;
        self.take_char();
        while self
            .peek_char()
            .is_some_and(|char| char == '\'' || is_xid_continue(char))
        {
            self.take_char();
        }
        let raw = &self.source[start..self.cursor];
        let kind = match raw {
            "do" => TokenKind::KeywordDo,
            "effect" => TokenKind::KeywordEffect,
            "else" => TokenKind::KeywordElse,
            "fails" => TokenKind::KeywordFails,
            "fn" => TokenKind::KeywordFn,
            "rec" => TokenKind::KeywordRec,
            "for" => TokenKind::KeywordFor,
            "if" => TokenKind::KeywordIf,
            "pub" => TokenKind::KeywordPub,
            "let" => TokenKind::KeywordLet,
            "match" => TokenKind::KeywordMatch,
            "then" => TokenKind::KeywordThen,
            "when" => TokenKind::KeywordWhen,
            "with" => TokenKind::KeywordWith,
            "True" | "False" => TokenKind::LiteralBoolean,
            "_" => TokenKind::Wildcard,
            _ if raw.chars().next().is_some_and(crate::unicode::is_uppercase) => {
                TokenKind::IdentifierUpper
            }
            _ => TokenKind::IdentifierLower,
        };
        self.push(kind, start, self.cursor);
    }

    fn scan_line_comment(&mut self) {
        let start = self.cursor;
        while let Some(char) = self.peek_char() {
            if char == '\n' || (char == '\r' && self.starts_with("\r\n")) {
                break;
            }
            self.take_char();
        }
        self.push(TokenKind::TriviaComment, start, self.cursor);
    }

    fn scan_quoted(&mut self, kind: TokenKind, delimiter: char) {
        let start = self.cursor;
        self.take_char();
        let mut escaped = false;
        while let Some(char) = self.peek_char() {
            if char == '\n' || (char == '\r' && self.starts_with("\r\n")) {
                break;
            }
            self.take_char();
            if escaped {
                escaped = false;
                continue;
            }
            if char == '\\' {
                escaped = true;
                continue;
            }
            if char == delimiter {
                break;
            }
        }
        self.push(kind, start, self.cursor);
    }

    fn scan_template(&mut self) {
        let start = self.cursor;
        self.cursor = crate::template::template_end(self.source, start);
        self.push(TokenKind::LiteralTemplate, start, self.cursor);
    }

    fn scan_operator_run(&mut self) {
        let start = self.cursor;
        // `//` starts a comment also right after an operator.
        while self.peek_char().is_some_and(is_operator_char) && !self.starts_with("//") {
            self.take_char();
        }
        let raw = &self.source[start..self.cursor];
        let kind = match raw {
            ":" => TokenKind::PunctuationColon,
            "=" => TokenKind::OperatorEquals,
            "->" => TokenKind::OperatorArrow,
            "<-" => TokenKind::OperatorBind,
            "|>" => TokenKind::OperatorPipeline,
            "$" => TokenKind::OperatorApply,
            ":=" => TokenKind::OperatorAssignment,
            ".." => TokenKind::OperatorRangeExclusive,
            "..=" => TokenKind::OperatorRangeInclusive,
            "..." => TokenKind::PunctuationEllipsis,
            "<=" | ">=" | "==" | "!=" => TokenKind::OperatorComparison,
            "&&" | "||" => TokenKind::OperatorLogical,
            "+" | "-" | "*" | "/" | "%" | "**" => TokenKind::OperatorArithmetic,
            _ => TokenKind::OperatorCustom,
        };
        self.push(kind, start, self.cursor);
    }

    fn scan_number(&mut self) {
        let start = self.cursor;
        if matches!(
            self.source.get(start..start + 2),
            Some("0b" | "0B" | "0o" | "0O" | "0x" | "0X")
        ) {
            self.cursor += 2;
            self.scan_numeric_suffix();
            // Invalid prefixed fractions/exponents must not become applications
            // of several shorter, individually valid numeric tokens.
            if self.number_has_decimal_point() || self.has_hex_float_fraction() {
                self.take_char();
                self.scan_numeric_suffix();
            }
            if self.source[start..self.cursor].ends_with(['p', 'P'])
                && matches!(self.peek_char(), Some('+' | '-'))
            {
                self.take_char();
                self.scan_numeric_suffix();
            }
            self.push(TokenKind::LiteralInteger, start, self.cursor);
            return;
        }
        let mut is_float = false;

        if self.peek_char() == Some('.') {
            is_float = true;
            self.take_char();
        } else {
            self.scan_decimal_digits();
            if self.number_has_decimal_point() {
                is_float = true;
                self.take_char();
            }
        }

        if is_float {
            self.scan_decimal_digits();
        }
        if matches!(self.peek_char(), Some('e' | 'E')) {
            is_float = true;
            self.take_char();
            if matches!(self.peek_char(), Some('+' | '-')) {
                self.take_char();
            }
            self.scan_decimal_digits();
        }
        self.scan_numeric_suffix();

        self.push(
            if is_float {
                TokenKind::LiteralFloat
            } else {
                TokenKind::LiteralInteger
            },
            start,
            self.cursor,
        );
    }

    fn number_has_decimal_point(&self) -> bool {
        let Some(rest) = self.source[self.cursor..].strip_prefix('.') else {
            return false;
        };
        // `1._0` is one misspelled Float, not a member of `1`.
        let digits = rest.trim_start_matches('_');
        if digits.len() < rest.len() {
            return digits.starts_with(|next: char| next.is_ascii_digit());
        }
        !rest.starts_with('.') && !rest.starts_with(is_xid_start)
    }

    fn has_hex_float_fraction(&self) -> bool {
        let Some(fraction) = self.source[self.cursor..].strip_prefix('.') else {
            return false;
        };
        // Keep ordinary member access (including .face) separate. A hex
        // fraction followed by p/P is an unsupported hexadecimal Float.
        let exponent =
            fraction.trim_start_matches(|char: char| char.is_ascii_hexdigit() || char == '_');
        fraction.len() > exponent.len()
            && exponent.starts_with(['p', 'P'])
            && exponent[1..]
                .chars()
                .next()
                .is_some_and(|char| char.is_ascii_digit() || matches!(char, '+' | '-'))
    }

    fn scan_numeric_suffix(&mut self) {
        while self
            .peek_char()
            .is_some_and(|char| is_xid_continue(char) || char == '\'')
        {
            self.take_char();
        }
    }

    fn scan_decimal_digits(&mut self) {
        while self
            .peek_char()
            .is_some_and(|char| char.is_ascii_digit() || char == '_')
        {
            self.take_char();
        }
    }

    fn scan_run(&mut self, kind: TokenKind, predicate: impl Fn(char) -> bool) {
        let start = self.cursor;
        while let Some(char) = self.peek_char() {
            if !predicate(char) {
                break;
            }
            self.take_char();
        }
        self.push(kind, start, self.cursor);
    }

    fn bump_fixed(&mut self, kind: TokenKind, start: usize, char: char) {
        self.cursor += char.len_utf8();
        self.push(kind, start, self.cursor);
    }

    fn bump_fixed_raw(&mut self, kind: TokenKind, start: usize, raw: &str) {
        self.cursor += raw.len();
        self.push(kind, start, self.cursor);
    }

    fn push(&mut self, kind: TokenKind, start: usize, end: usize) {
        self.tokens
            .push(Token::new(kind, start, end, &self.source[start..end]));
    }

    fn peek_char(&self) -> Option<char> {
        self.source[self.cursor..].chars().next()
    }

    fn starts_with(&self, pattern: &str) -> bool {
        self.source[self.cursor..].starts_with(pattern)
    }

    fn take_char(&mut self) -> Option<char> {
        let char = self.peek_char()?;
        self.cursor += char.len_utf8();
        Some(char)
    }
}

fn is_operator_char(char: char) -> bool {
    matches!(
        char,
        '!' | '$'
            | '%'
            | '&'
            | '*'
            | '+'
            | '-'
            | '.'
            | '/'
            | ':'
            | '<'
            | '='
            | '>'
            | '?'
            | '@'
            | '^'
            | '|'
            | '~'
    )
}

/// Returns whether a raw spelling satisfies the lexical shape shared by
/// custom-operator declarations, imports, and semantic fixity resolution.
/// Reserved language operators are filtered separately by the caller.
pub fn is_custom_operator_candidate(spelling: &str) -> bool {
    spelling.len() >= 2
        && spelling.chars().all(is_operator_char)
        && !spelling.contains("//")
        && !spelling.starts_with("...")
        && !spelling
            .chars()
            .all(|character| matches!(character, '<' | '>'))
}

/// Whether `spelling` is spelled like one identifier token: `_` or a
/// Unicode identifier start, then identifier continue characters or `'`.
/// Keywords pass too; this checks only the characters.
pub fn is_identifier_spelling(spelling: &str) -> bool {
    let mut chars = spelling.chars();
    chars
        .next()
        .is_some_and(|first| first == '_' || is_xid_start(first))
        && chars.all(|char| char == '\'' || is_xid_continue(char))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token::TokenKind;

    #[test]
    fn validates_custom_operator_candidate_shapes() {
        assert!(is_custom_operator_candidate("<.>"));
        assert!(!is_custom_operator_candidate("^"));
        assert!(!is_custom_operator_candidate("<<"));
        assert!(!is_custom_operator_candidate("<lambda>"));
    }

    #[test]
    fn lexes_basic_answer_fixture() {
        let stream = lex("main.ssrg", "pub let answer: Int = 42\n");
        let actual = stream
            .tokens
            .iter()
            .map(|token| (token.kind, token.start, token.end, token.raw.as_str()))
            .collect::<Vec<_>>();

        assert_eq!(
            actual,
            vec![
                (TokenKind::KeywordPub, 0, 3, "pub"),
                (TokenKind::TriviaSpace, 3, 4, " "),
                (TokenKind::KeywordLet, 4, 7, "let"),
                (TokenKind::TriviaSpace, 7, 8, " "),
                (TokenKind::IdentifierLower, 8, 14, "answer"),
                (TokenKind::PunctuationColon, 14, 15, ":"),
                (TokenKind::TriviaSpace, 15, 16, " "),
                (TokenKind::IdentifierUpper, 16, 19, "Int"),
                (TokenKind::TriviaSpace, 19, 20, " "),
                (TokenKind::OperatorEquals, 20, 21, "="),
                (TokenKind::TriviaSpace, 21, 22, " "),
                (TokenKind::LiteralInteger, 22, 24, "42"),
                (TokenKind::TriviaNewline, 24, 25, "\n"),
                (TokenKind::Eof, 25, 25, ""),
            ]
        );
        assert_eq!(stream.reconstructed_text(), "pub let answer: Int = 42\n");
    }

    #[test]
    fn keeps_type_class_operators_as_single_tokens() {
        let stream = lex("main.ssrg", "value >>= next <$> mapped <*> applied");
        let operators = stream
            .tokens
            .iter()
            .filter(|token| token.kind == TokenKind::OperatorCustom)
            .map(|token| token.raw.as_str())
            .collect::<Vec<_>>();

        assert_eq!(operators, vec![">>=", "<$>", "<*>"]);
    }

    #[test]
    fn classifies_short_circuit_operators_as_language_logical_tokens() {
        let stream = lex("main.ssrg", "left && middle || right");
        let operators = stream
            .tokens
            .iter()
            .filter(|token| token.kind == TokenKind::OperatorLogical)
            .map(|token| token.raw.as_str())
            .collect::<Vec<_>>();

        assert_eq!(operators, vec!["&&", "||"]);
    }

    #[test]
    fn preserves_crlf_as_one_lossless_newline_token() {
        let source = "pub let answer: Int = 42\r\n";
        let stream = lex("main.ssrg", source);
        let newline = stream
            .tokens
            .iter()
            .find(|token| token.kind == TokenKind::TriviaNewline)
            .expect("newline token");

        assert_eq!(newline.raw, "\r\n");
        assert_eq!(stream.reconstructed_text(), source);
    }

    #[test]
    fn preserves_horizontal_tabs_as_space_trivia() {
        let source = "\tpub let answer: Int = 42\n";
        let stream = lex("main.ssrg", source);

        assert_eq!(stream.tokens[0].kind, TokenKind::TriviaSpace);
        assert_eq!(stream.tokens[0].raw, "\t");
        assert_eq!(stream.reconstructed_text(), source);
    }

    #[test]
    fn lexes_semicolon_as_a_statement_terminator() {
        let stream = lex("main.ssrg", "let first = 1; let second = 2\n");

        let semicolon = stream
            .tokens
            .iter()
            .find(|token| token.kind == TokenKind::PunctuationSemicolon)
            .expect("semicolon token");
        assert_eq!(semicolon.raw, ";");
        assert_eq!(
            stream.reconstructed_text(),
            "let first = 1; let second = 2\n"
        );
    }

    #[test]
    fn lexes_match_and_guard_as_reserved_keywords() {
        let stream = lex(
            "main.ssrg",
            "match value { Present item when ready -> item }",
        );

        assert!(stream
            .tokens
            .iter()
            .any(|token| token.kind == TokenKind::KeywordMatch));
        assert!(stream
            .tokens
            .iter()
            .any(|token| token.kind == TokenKind::KeywordWhen));
        assert_eq!(
            stream.reconstructed_text(),
            "match value { Present item when ready -> item }"
        );
    }

    #[test]
    fn lexes_recovery_answer_fixture_without_missing_expression() {
        let stream = lex("main.ssrg", "pub let answer: Int =\n");
        let actual = stream
            .tokens
            .iter()
            .map(|token| (token.kind, token.start, token.end, token.raw.as_str()))
            .collect::<Vec<_>>();

        assert_eq!(
            actual,
            vec![
                (TokenKind::KeywordPub, 0, 3, "pub"),
                (TokenKind::TriviaSpace, 3, 4, " "),
                (TokenKind::KeywordLet, 4, 7, "let"),
                (TokenKind::TriviaSpace, 7, 8, " "),
                (TokenKind::IdentifierLower, 8, 14, "answer"),
                (TokenKind::PunctuationColon, 14, 15, ":"),
                (TokenKind::TriviaSpace, 15, 16, " "),
                (TokenKind::IdentifierUpper, 16, 19, "Int"),
                (TokenKind::TriviaSpace, 19, 20, " "),
                (TokenKind::OperatorEquals, 20, 21, "="),
                (TokenKind::TriviaNewline, 21, 22, "\n"),
                (TokenKind::Eof, 22, 22, ""),
            ]
        );
        assert_eq!(stream.reconstructed_text(), "pub let answer: Int =\n");
    }

    #[test]
    fn lexes_operator_and_comment_fixture() {
        let stream = lex(
            "main.ssrg",
            "pub fn add x: Int -> Int = x + 1\nlet result = values |> map (\\value -> value + 1)\n// ok\n",
        );
        let actual = stream
            .tokens
            .iter()
            .map(|token| (token.kind, token.start, token.end, token.raw.as_str()))
            .collect::<Vec<_>>();

        assert_eq!(
            actual,
            vec![
                (TokenKind::KeywordPub, 0, 3, "pub"),
                (TokenKind::TriviaSpace, 3, 4, " "),
                (TokenKind::KeywordFn, 4, 6, "fn"),
                (TokenKind::TriviaSpace, 6, 7, " "),
                (TokenKind::IdentifierLower, 7, 10, "add"),
                (TokenKind::TriviaSpace, 10, 11, " "),
                (TokenKind::IdentifierLower, 11, 12, "x"),
                (TokenKind::PunctuationColon, 12, 13, ":"),
                (TokenKind::TriviaSpace, 13, 14, " "),
                (TokenKind::IdentifierUpper, 14, 17, "Int"),
                (TokenKind::TriviaSpace, 17, 18, " "),
                (TokenKind::OperatorArrow, 18, 20, "->"),
                (TokenKind::TriviaSpace, 20, 21, " "),
                (TokenKind::IdentifierUpper, 21, 24, "Int"),
                (TokenKind::TriviaSpace, 24, 25, " "),
                (TokenKind::OperatorEquals, 25, 26, "="),
                (TokenKind::TriviaSpace, 26, 27, " "),
                (TokenKind::IdentifierLower, 27, 28, "x"),
                (TokenKind::TriviaSpace, 28, 29, " "),
                (TokenKind::OperatorArithmetic, 29, 30, "+"),
                (TokenKind::TriviaSpace, 30, 31, " "),
                (TokenKind::LiteralInteger, 31, 32, "1"),
                (TokenKind::TriviaNewline, 32, 33, "\n"),
                (TokenKind::KeywordLet, 33, 36, "let"),
                (TokenKind::TriviaSpace, 36, 37, " "),
                (TokenKind::IdentifierLower, 37, 43, "result"),
                (TokenKind::TriviaSpace, 43, 44, " "),
                (TokenKind::OperatorEquals, 44, 45, "="),
                (TokenKind::TriviaSpace, 45, 46, " "),
                (TokenKind::IdentifierLower, 46, 52, "values"),
                (TokenKind::TriviaSpace, 52, 53, " "),
                (TokenKind::OperatorPipeline, 53, 55, "|>"),
                (TokenKind::TriviaSpace, 55, 56, " "),
                (TokenKind::IdentifierLower, 56, 59, "map"),
                (TokenKind::TriviaSpace, 59, 60, " "),
                (TokenKind::PunctuationParenLeft, 60, 61, "("),
                (TokenKind::OperatorLambda, 61, 62, "\\"),
                (TokenKind::IdentifierLower, 62, 67, "value"),
                (TokenKind::TriviaSpace, 67, 68, " "),
                (TokenKind::OperatorArrow, 68, 70, "->"),
                (TokenKind::TriviaSpace, 70, 71, " "),
                (TokenKind::IdentifierLower, 71, 76, "value"),
                (TokenKind::TriviaSpace, 76, 77, " "),
                (TokenKind::OperatorArithmetic, 77, 78, "+"),
                (TokenKind::TriviaSpace, 78, 79, " "),
                (TokenKind::LiteralInteger, 79, 80, "1"),
                (TokenKind::PunctuationParenRight, 80, 81, ")"),
                (TokenKind::TriviaNewline, 81, 82, "\n"),
                (TokenKind::TriviaComment, 82, 87, "// ok"),
                (TokenKind::TriviaNewline, 87, 88, "\n"),
                (TokenKind::Eof, 88, 88, ""),
            ]
        );
        assert_eq!(
            stream.reconstructed_text(),
            "pub fn add x: Int -> Int = x + 1\nlet result = values |> map (\\value -> value + 1)\n// ok\n"
        );
    }

    #[test]
    fn lexes_record_spread_as_ellipsis() {
        let stream = lex("main.ssrg", "{ ...base, value: 1 }");

        assert!(stream
            .tokens
            .iter()
            .any(|token| { token.kind == TokenKind::PunctuationEllipsis && token.raw == "..." }));
        assert!(!stream
            .tokens
            .iter()
            .any(|token| token.kind == TokenKind::OperatorRangeExclusive));
    }

    #[test]
    fn identifier_spelling_follows_the_lexer() {
        for spelling in ["A", "_value", "次の値'", "A\u{35C}", "account''"] {
            assert!(super::is_identifier_spelling(spelling), "{spelling}");
            let stream = lex("main.ssrg", spelling);
            assert!(
                stream.tokens.iter().any(|token| matches!(
                    token.kind,
                    TokenKind::IdentifierLower | TokenKind::IdentifierUpper
                ) && token.raw == spelling),
                "{spelling}"
            );
        }
        for spelling in ["", "'A", "std/prelude::Unit", "Js.Promise", "?let1_0", "1A"] {
            assert!(!super::is_identifier_spelling(spelling), "{spelling}");
        }
    }

    #[test]
    fn lexes_unicode_and_apostrophe_identifier_spelling() {
        let stream = lex("main.ssrg", "let 次の値' = account''\n");
        let identifiers = stream
            .tokens
            .iter()
            .filter(|token| token.kind == TokenKind::IdentifierLower)
            .map(|token| token.raw.as_str())
            .collect::<Vec<_>>();

        assert_eq!(identifiers, vec!["次の値'", "account''"]);
        assert_eq!(stream.reconstructed_text(), "let 次の値' = account''\n");
    }

    #[test]
    fn lexes_ranges_and_member_paths() {
        let stream = lex(
            "main.ssrg",
            "let inclusive = 1..=100\nlet exclusive = 1..10\nlet mapped = arrays.map values\nlet empty = maps.empty\n// ranges and members\n",
        );
        let actual = stream
            .tokens
            .iter()
            .map(|token| (token.kind, token.start, token.end, token.raw.as_str()))
            .collect::<Vec<_>>();

        assert_eq!(
            actual,
            vec![
                (TokenKind::KeywordLet, 0, 3, "let"),
                (TokenKind::TriviaSpace, 3, 4, " "),
                (TokenKind::IdentifierLower, 4, 13, "inclusive"),
                (TokenKind::TriviaSpace, 13, 14, " "),
                (TokenKind::OperatorEquals, 14, 15, "="),
                (TokenKind::TriviaSpace, 15, 16, " "),
                (TokenKind::LiteralInteger, 16, 17, "1"),
                (TokenKind::OperatorRangeInclusive, 17, 20, "..="),
                (TokenKind::LiteralInteger, 20, 23, "100"),
                (TokenKind::TriviaNewline, 23, 24, "\n"),
                (TokenKind::KeywordLet, 24, 27, "let"),
                (TokenKind::TriviaSpace, 27, 28, " "),
                (TokenKind::IdentifierLower, 28, 37, "exclusive"),
                (TokenKind::TriviaSpace, 37, 38, " "),
                (TokenKind::OperatorEquals, 38, 39, "="),
                (TokenKind::TriviaSpace, 39, 40, " "),
                (TokenKind::LiteralInteger, 40, 41, "1"),
                (TokenKind::OperatorRangeExclusive, 41, 43, ".."),
                (TokenKind::LiteralInteger, 43, 45, "10"),
                (TokenKind::TriviaNewline, 45, 46, "\n"),
                (TokenKind::KeywordLet, 46, 49, "let"),
                (TokenKind::TriviaSpace, 49, 50, " "),
                (TokenKind::IdentifierLower, 50, 56, "mapped"),
                (TokenKind::TriviaSpace, 56, 57, " "),
                (TokenKind::OperatorEquals, 57, 58, "="),
                (TokenKind::TriviaSpace, 58, 59, " "),
                (TokenKind::IdentifierLower, 59, 65, "arrays"),
                (TokenKind::PunctuationDot, 65, 66, "."),
                (TokenKind::IdentifierLower, 66, 69, "map"),
                (TokenKind::TriviaSpace, 69, 70, " "),
                (TokenKind::IdentifierLower, 70, 76, "values"),
                (TokenKind::TriviaNewline, 76, 77, "\n"),
                (TokenKind::KeywordLet, 77, 80, "let"),
                (TokenKind::TriviaSpace, 80, 81, " "),
                (TokenKind::IdentifierLower, 81, 86, "empty"),
                (TokenKind::TriviaSpace, 86, 87, " "),
                (TokenKind::OperatorEquals, 87, 88, "="),
                (TokenKind::TriviaSpace, 88, 89, " "),
                (TokenKind::IdentifierLower, 89, 93, "maps"),
                (TokenKind::PunctuationDot, 93, 94, "."),
                (TokenKind::IdentifierLower, 94, 99, "empty"),
                (TokenKind::TriviaNewline, 99, 100, "\n"),
                (TokenKind::TriviaComment, 100, 121, "// ranges and members"),
                (TokenKind::TriviaNewline, 121, 122, "\n"),
                (TokenKind::Eof, 122, 122, ""),
            ]
        );
        assert_eq!(
            stream.reconstructed_text(),
            "let inclusive = 1..=100\nlet exclusive = 1..10\nlet mapped = arrays.map values\nlet empty = maps.empty\n// ranges and members\n"
        );
    }

    #[test]
    fn lexes_decimal_exponent_and_malformed_float_literals_as_single_tokens() {
        let stream = lex(
            "main.ssrg",
            "1.0 6.022e23 1e9 1.0e-9 -0.0 1_000.25_0 1. .5 1e 1..3 1._0 1.__2",
        );
        let numbers = stream
            .tokens
            .iter()
            .filter(|token| {
                matches!(
                    token.kind,
                    TokenKind::LiteralInteger | TokenKind::LiteralFloat
                )
            })
            .map(|token| (token.kind, token.raw.as_str()))
            .collect::<Vec<_>>();

        assert_eq!(
            numbers,
            vec![
                (TokenKind::LiteralFloat, "1.0"),
                (TokenKind::LiteralFloat, "6.022e23"),
                (TokenKind::LiteralFloat, "1e9"),
                (TokenKind::LiteralFloat, "1.0e-9"),
                (TokenKind::LiteralFloat, "0.0"),
                (TokenKind::LiteralFloat, "1_000.25_0"),
                (TokenKind::LiteralFloat, "1."),
                (TokenKind::LiteralFloat, ".5"),
                (TokenKind::LiteralFloat, "1e"),
                (TokenKind::LiteralInteger, "1"),
                (TokenKind::LiteralInteger, "3"),
                (TokenKind::LiteralFloat, "1._0"),
                (TokenKind::LiteralFloat, "1.__2"),
            ]
        );
    }

    #[test]
    fn keeps_crlf_out_of_comments_and_unterminated_quoted_literals() {
        let commented = lex("crlf.ssrg", "// hello\r\nlet x = 1\r\n");
        let kinds = commented
            .tokens
            .iter()
            .take(4)
            .map(|token| (token.kind, token.raw.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            kinds,
            vec![
                (TokenKind::TriviaComment, "// hello"),
                (TokenKind::TriviaNewline, "\r\n"),
                (TokenKind::KeywordLet, "let"),
                (TokenKind::TriviaSpace, " "),
            ]
        );

        let unterminated = lex("crlf.ssrg", "\"hello\r\n'a\r\nlet x = 1");
        let kinds = unterminated
            .tokens
            .iter()
            .take(5)
            .map(|token| (token.kind, token.raw.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            kinds,
            vec![
                (TokenKind::LiteralString, "\"hello"),
                (TokenKind::TriviaNewline, "\r\n"),
                (TokenKind::LiteralChar, "'a"),
                (TokenKind::TriviaNewline, "\r\n"),
                (TokenKind::KeywordLet, "let"),
            ]
        );

        for (kind, raw, newline) in [
            (TokenKind::LiteralString, "\"hello\\", "\n"),
            (TokenKind::LiteralString, "\"hello\\", "\r\n"),
            (TokenKind::LiteralChar, "'a\\", "\n"),
            (TokenKind::LiteralChar, "'a\\", "\r\n"),
        ] {
            let source = format!("{raw}{newline}let x = 1");
            let lexed = lex("escaped-eol.ssrg", &source);
            let kinds = lexed
                .tokens
                .iter()
                .take(3)
                .map(|token| (token.kind, token.raw.as_str()))
                .collect::<Vec<_>>();
            assert_eq!(
                kinds,
                vec![
                    (kind, raw),
                    (TokenKind::TriviaNewline, newline),
                    (TokenKind::KeywordLet, "let"),
                ]
            );
        }
    }
}
