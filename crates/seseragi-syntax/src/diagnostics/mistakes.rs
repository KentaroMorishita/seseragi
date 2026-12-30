//! Mistakes inside a declaration that a general parse error only points near.
//! The parser gives up on a whole expression, so `if a = 1 then 2 else 3` is
//! "Expected an expression here" for all of it. The tokens of these mistakes
//! have no valid reading wherever they stand. A general error becomes one of
//! them only when both belong to the same statement, so an error about
//! something else stays.
use super::guidance::{closes, opens, range, Guided};
use super::{ByteRange, Diagnostic, DiagnosticEdit, DiagnosticFix};
use crate::{Token, TokenKind};

/// Replaces the general errors that a mistake explains.
pub(super) fn explain(
    diagnostics: &mut Vec<Diagnostic>,
    tokens: &[&Token],
    declarations: &[ByteRange],
) {
    if !diagnostics.iter().any(is_general) {
        return;
    }
    let fat_arrow_is_operator = names_fat_arrow(tokens);
    let mut reported = Vec::new();
    for declaration in declarations {
        let inside = |primary: ByteRange| {
            declaration.start <= primary.start && primary.start <= declaration.end
        };
        if !diagnostics
            .iter()
            .any(|diagnostic| is_general(diagnostic) && inside(diagnostic.primary))
        {
            continue;
        }
        let start = tokens.partition_point(|token| token.start < declaration.start);
        let end = tokens.partition_point(|token| token.end <= declaration.end);
        let mistakes = Scan::new(&tokens[start..end.max(start)], fat_arrow_is_operator).mistakes();
        diagnostics.retain_mut(|diagnostic| {
            if !is_general(diagnostic) || !inside(diagnostic.primary) {
                return true;
            }
            let Some(mistake) = mistakes
                .iter()
                .find(|mistake| mistake.explains(diagnostic.primary))
            else {
                return true;
            };
            let primary = mistake.guided.primary;
            if reported.contains(&primary) {
                return false;
            }
            reported.push(primary);
            diagnostic.message_key = mistake.guided.message_key.to_owned();
            diagnostic.primary = primary;
            diagnostic.fixes = mistake.guided.fix.iter().cloned().collect();
            true
        });
    }
}

fn is_general(diagnostic: &Diagnostic) -> bool {
    matches!(
        diagnostic.message_key.as_str(),
        "parser.expected-expression" | "parser.expected-pattern"
    )
}

/// Whether the module defines `=>` as an operator, imports it, or names it.
fn names_fat_arrow(tokens: &[&Token]) -> bool {
    tokens.windows(3).any(|around| {
        around[1].raw == "=>"
            && (around[0].raw == "operator"
                || is_fixity_of(tokens, around[0])
                || (around[0].kind == TokenKind::PunctuationParenLeft
                    && around[2].kind == TokenKind::PunctuationParenRight))
    })
}

struct Mistake {
    guided: Guided,
    /// The statement or bracketed part that holds the mistake.
    part: ByteRange,
    /// The statements around it, each up to the bracket that leads to it.
    around: Vec<ByteRange>,
}

impl Mistake {
    fn explains(&self, general: ByteRange) -> bool {
        // A general error can reach over the statements after its own, so only
        // its start tells which statement it is about.
        std::iter::once(&self.part)
            .chain(&self.around)
            .any(|statement| statement.start <= general.start && general.start <= statement.end)
    }
}

/// An `if` that still waits for the rest of its form.
struct OpenIf {
    keyword: usize,
    has_then: bool,
    /// The last `{` at the level of the `if`, after its condition.
    brace: Option<usize>,
}

/// The tokens between two brackets, or of the whole declaration.
struct Level {
    open: Option<usize>,
    statement: usize,
    ifs: Vec<OpenIf>,
    /// A `for` whose `<-` has not come yet.
    open_for: bool,
    /// A `match` whose `{` has not come yet.
    open_match: bool,
}

struct Scan<'a> {
    tokens: &'a [&'a Token],
    levels: Vec<Level>,
    mistakes: Vec<Mistake>,
    /// `=>` is an operator that this module defines or imports.
    fat_arrow_is_operator: bool,
}

impl<'a> Scan<'a> {
    fn new(tokens: &'a [&'a Token], fat_arrow_is_operator: bool) -> Self {
        let mut scan = Self {
            tokens,
            levels: Vec::new(),
            mistakes: Vec::new(),
            fat_arrow_is_operator,
        };
        scan.enter(None);
        scan
    }

    fn enter(&mut self, open: Option<usize>) {
        self.levels.push(Level {
            open,
            statement: open.map_or(0, |open| open + 1),
            ifs: Vec::new(),
            open_for: false,
            open_match: false,
        });
    }

    fn mistakes(mut self) -> Vec<Mistake> {
        if let Some(bracket) = self.broken_bracket() {
            return vec![bracket];
        }
        for index in 0..self.tokens.len() {
            self.visit(index);
        }
        self.close_ifs();
        self.mistakes
            .sort_by_key(|mistake| mistake.guided.primary.start);
        self.mistakes
    }

    /// A bracket without its partner leaves nothing else to trust.
    fn broken_bracket(&self) -> Option<Mistake> {
        let mut open = Vec::new();
        for (index, token) in self.tokens.iter().enumerate() {
            if opens(token) {
                open.push(index);
            } else if closes(token) {
                let matches = open
                    .last()
                    .is_some_and(|open| closing(self.tokens[*open]) == token.raw);
                if !matches {
                    return Some(self.whole("parser.bracket-without-opening", index));
                }
                open.pop();
            }
        }
        open.pop()
            .map(|open| self.whole("parser.bracket-not-closed", open))
    }

    fn whole(&self, message_key: &'static str, index: usize) -> Mistake {
        Mistake {
            guided: Guided {
                message_key,
                primary: range(self.tokens[index]),
                fix: None,
            },
            part: ByteRange {
                start: self.tokens[0].start,
                end: self.tokens[self.tokens.len() - 1].end,
            },
            around: Vec::new(),
        }
    }

    fn visit(&mut self, index: usize) {
        let token = self.tokens[index];
        if opens(token) {
            let level = self.level();
            if token.kind == TokenKind::PunctuationBraceLeft {
                level.open_match = false;
                level.open_for = false;
                if let Some(open_if) = level.ifs.last_mut().filter(|open| !open.has_then) {
                    open_if.brace = Some(index);
                }
            }
            self.enter(Some(index));
            return;
        }
        if closes(token) {
            self.close_ifs();
            self.levels.pop();
            return;
        }
        if let Some((message_key, last)) = self.misplaced_declaration(index) {
            self.add(message_key, index, None);
            // The head can take several lines.
            let end = self.part(last).end;
            if let Some(mistake) = self.mistakes.last_mut() {
                mistake.part.end = mistake.part.end.max(end);
            }
        }
        match token.kind {
            TokenKind::TriviaNewline => {
                if !self.goes_on(index) {
                    self.level().statement = index + 1;
                }
            }
            TokenKind::PunctuationSemicolon => {
                self.close_ifs();
                self.level().statement = index + 1;
            }
            TokenKind::KeywordIf => self.level().ifs.push(OpenIf {
                keyword: index,
                has_then: false,
                brace: None,
            }),
            TokenKind::KeywordThen => {
                if let Some(open) = self.level().ifs.last_mut() {
                    open.has_then = true;
                }
            }
            TokenKind::KeywordElse => {
                if let Some(open) = self.level().ifs.pop() {
                    if !open.has_then {
                        self.missing_then(&open);
                    }
                }
            }
            TokenKind::KeywordFor => self.level().open_for = true,
            TokenKind::OperatorBind => self.level().open_for = false,
            TokenKind::KeywordMatch => self.level().open_match = true,
            TokenKind::KeywordWith => {
                let before_body = self
                    .next(index)
                    .is_some_and(|next| self.tokens[next].kind == TokenKind::PunctuationBraceLeft);
                if before_body && self.level().open_match {
                    self.add("parser.match-with", index, Some(("Remove `with`", "")));
                }
            }
            TokenKind::IdentifierLower if token.raw == "in" && self.level().open_for => {
                self.level().open_for = false;
                self.add(
                    "parser.for-in",
                    index,
                    Some(("Replace `in` with `<-`", "<-")),
                );
            }
            TokenKind::OperatorEquals => self.equals(index),
            _ if token.raw == "=>" && !self.fat_arrow_is_operator => {
                self.add(
                    "parser.fat-arrow",
                    index,
                    Some(("Replace `=>` with `->`", "->")),
                );
            }
            _ => {}
        }
    }

    /// A `do` block takes no functions, and no body takes other declarations.
    /// Also returns the last token of the head.
    fn misplaced_declaration(&self, index: usize) -> Option<(&'static str, usize)> {
        let level = self.levels.last()?;
        let open = level.open?;
        if self.tokens[open].kind != TokenKind::PunctuationBraceLeft
            || (level.statement..index)
                .any(|before| self.tokens[before].kind != TokenKind::TriviaNewline)
        {
            return None;
        }
        let keyword = if self.tokens[index].raw == "pub" {
            index + 1
        } else {
            index
        };
        let token = self.tokens.get(keyword)?;
        match token.kind {
            TokenKind::KeywordFn | TokenKind::KeywordEffect | TokenKind::KeywordRec => {
                let block = self.previous(open)?;
                (self.tokens[block].kind == TokenKind::KeywordDo)
                    .then_some(("parser.function-in-do", keyword))
            }
            // These words are names too, so the whole head has to be there.
            // `struct T { a: Int }` and `trait T {}` are left out, since they
            // are applications.
            _ => {
                let end = self.declaration_head_end(keyword + 1)?;
                let declares = match token.raw.as_str() {
                    "type" | "alias" | "newtype" => {
                        self.tokens[end].kind == TokenKind::OperatorEquals
                    }
                    "trait" | "instance" | "impl" => {
                        self.tokens[end].kind == TokenKind::PunctuationBraceLeft
                            && self.next(end).is_some_and(|first| {
                                matches!(
                                    self.tokens[first].raw.as_str(),
                                    "fn" | "effect" | "operator" | "pub" | "deprecated"
                                )
                            })
                    }
                    _ => false,
                };
                declares.then_some(("parser.declaration-in-body", end))
            }
        }
    }

    /// The `=` or `{` after a type, its arguments and its clauses.
    fn declaration_head_end(&self, start: usize) -> Option<usize> {
        let first = self.tokens.get(start)?;
        if first.kind != TokenKind::IdentifierUpper && first.raw != "<" {
            return None;
        }
        let mut depth = 0usize;
        let mut in_clause = false;
        for index in start..self.tokens.len() {
            let token = self.tokens[index];
            if opens(token) && (depth > 0 || token.kind != TokenKind::PunctuationBraceLeft) {
                depth += 1;
            } else if closes(token) {
                depth = depth.checked_sub(1)?;
            } else if token.raw == "<" {
                depth += 1;
            } else if token.raw.bytes().all(|byte| byte == b'>') {
                depth = depth.checked_sub(token.raw.len())?;
            } else if depth == 0 {
                match token.kind {
                    TokenKind::OperatorEquals | TokenKind::PunctuationBraceLeft => {
                        return Some(index)
                    }
                    TokenKind::IdentifierUpper
                    | TokenKind::PunctuationDot
                    | TokenKind::TriviaNewline => {}
                    TokenKind::PunctuationComma if in_clause => {}
                    _ if matches!(token.raw.as_str(), "where" | "deriving") => in_clause = true,
                    // The module of a qualified name.
                    TokenKind::IdentifierLower
                        if self
                            .tokens
                            .get(index + 1)
                            .is_some_and(|next| next.kind == TokenKind::PunctuationDot) => {}
                    _ => return None,
                }
            }
        }
        None
    }

    /// `=` defines a name. It compares nothing, and gives no field its value.
    fn equals(&mut self, index: usize) {
        if self
            .level()
            .ifs
            .last()
            .is_some_and(|open| !open.has_then && open.brace.is_none())
        {
            self.add(
                "parser.condition-equals",
                index,
                Some(("Replace `=` with `==`", "==")),
            );
            return;
        }
        let Some(open) = self.level().open else {
            return;
        };
        if self.tokens[open].kind != TokenKind::PunctuationBraceLeft {
            return;
        }
        let Some(name) = self
            .previous(index)
            .filter(|name| self.tokens[*name].kind == TokenKind::IdentifierLower)
        else {
            return;
        };
        let Some(before) = self.previous(name) else {
            return;
        };
        let starts_item = before == open || self.tokens[before].kind == TokenKind::PunctuationComma;
        let new_line = self.tokens[before + 1..name]
            .iter()
            .any(|token| token.kind == TokenKind::TriviaNewline);
        let starts_statement = before == open
            || self.tokens[before].kind == TokenKind::PunctuationSemicolon
            || (new_line && !continues(self.tokens[before]));
        if starts_item && self.in_record(open, index) {
            self.add(
                "parser.record-equals",
                index,
                Some(("Replace `=` with `:`", ":")),
            );
        } else if starts_statement {
            let name = self.tokens[name];
            self.add_at(
                "parser.binding-without-let",
                index,
                range(name),
                Some(DiagnosticFix {
                    title: "Add `let`".to_owned(),
                    edits: vec![DiagnosticEdit {
                        range: ByteRange {
                            start: name.start,
                            end: name.start,
                        },
                        replacement: "let ".to_owned(),
                    }],
                }),
            );
        }
    }

    /// Whether the braces at `open` hold fields and not statements: they
    /// follow the name of a struct, or the item at `index` ends with them or
    /// with a `,`.
    fn in_record(&self, open: usize, index: usize) -> bool {
        match self.previous(open).map(|before| self.tokens[before].kind) {
            Some(TokenKind::KeywordDo) => return false,
            Some(TokenKind::IdentifierUpper) => return true,
            _ => {}
        }
        let mut depth = 0usize;
        for (offset, token) in self.tokens[index + 1..].iter().enumerate() {
            if closes(token) {
                if depth == 0 {
                    return true;
                }
                depth -= 1;
            } else if opens(token) {
                depth += 1;
            } else if depth == 0 {
                match token.kind {
                    TokenKind::PunctuationComma => return true,
                    TokenKind::PunctuationSemicolon => return false,
                    TokenKind::TriviaNewline if self.starts_line(index + 1 + offset) => {
                        return false;
                    }
                    _ => {}
                }
            }
        }
        false
    }

    /// Whether the line after the line end at `index` starts something new,
    /// and does not go on with the expression or close the bracket.
    fn starts_line(&self, index: usize) -> bool {
        let is_operand = |index: usize| {
            matches!(
                self.tokens[index].kind,
                TokenKind::IdentifierLower
                    | TokenKind::IdentifierUpper
                    | TokenKind::LiteralBoolean
                    | TokenKind::LiteralFloat
                    | TokenKind::LiteralInteger
                    | TokenKind::LiteralChar
                    | TokenKind::LiteralString
                    | TokenKind::LiteralTemplate
            )
        };
        let ends = self
            .previous(index)
            .is_some_and(|before| is_operand(before) || closes(self.tokens[before]));
        let next = self.next(index);
        ends && next.is_some_and(|next| {
            is_operand(next)
                || opens(self.tokens[next])
                || matches!(
                    self.tokens[next].kind,
                    TokenKind::KeywordIf
                        | TokenKind::KeywordMatch
                        | TokenKind::KeywordLet
                        | TokenKind::KeywordDo
                )
        })
    }

    /// Whether the line after the line end at `index` goes on with the same
    /// statement.
    fn goes_on(&self, index: usize) -> bool {
        let before = self
            .previous(index)
            .is_some_and(|before| continues(self.tokens[before]));
        before
            || self.next(index).is_some_and(|next| {
                matches!(
                    self.tokens[next].kind,
                    TokenKind::KeywordThen
                        | TokenKind::KeywordElse
                        | TokenKind::OperatorPipeline
                        | TokenKind::PunctuationDot
                )
            })
    }

    fn close_ifs(&mut self) {
        for open in std::mem::take(&mut self.level().ifs) {
            if open.has_then {
                self.add("parser.if-without-else", open.keyword, None);
            } else {
                self.missing_then(&open);
            }
        }
    }

    fn missing_then(&mut self, open: &OpenIf) {
        let index = open.brace.unwrap_or(open.keyword);
        self.add("parser.if-without-then", index, None);
    }

    fn add(&mut self, message_key: &'static str, index: usize, replacement: Option<(&str, &str)>) {
        let primary = range(self.tokens[index]);
        let fix = replacement.map(|(title, text)| DiagnosticFix {
            title: title.to_owned(),
            edits: vec![DiagnosticEdit {
                range: primary,
                replacement: text.to_owned(),
            }],
        });
        self.add_at(message_key, index, primary, fix);
    }

    fn add_at(
        &mut self,
        message_key: &'static str,
        index: usize,
        primary: ByteRange,
        fix: Option<DiagnosticFix>,
    ) {
        let part = self.part(index);
        let mut end = index;
        let mut around = Vec::new();
        for level in self.levels.iter().rev() {
            if let Some(first) = (level.statement..=end)
                .find(|index| self.tokens[*index].kind != TokenKind::TriviaNewline)
            {
                around.push(ByteRange {
                    start: self.tokens[first].start,
                    end: self.tokens[end].start,
                });
            }
            let Some(open) = level.open else { break };
            end = open;
        }
        self.mistakes.push(Mistake {
            guided: Guided {
                message_key,
                primary,
                fix,
            },
            part,
            around,
        });
    }

    /// The statement around `index`, up to the line end or the bracket that
    /// ends it.
    fn part(&self, index: usize) -> ByteRange {
        let mut depth = 0usize;
        let mut start = self.tokens[index].start;
        for token in self.tokens[..index].iter().rev() {
            if closes(token) {
                depth += 1;
            } else if opens(token) {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            } else if depth == 0 && ends_statement(token) {
                break;
            }
            start = token.start;
        }
        let mut depth = 0usize;
        let mut end = self.tokens[index].end;
        for token in &self.tokens[index..] {
            if opens(token) {
                depth += 1;
            } else if closes(token) {
                if depth == 0 {
                    end = token.start;
                    break;
                }
                depth -= 1;
            } else if depth == 0 && ends_statement(token) {
                end = token.start;
                break;
            }
            end = token.end;
        }
        ByteRange { start, end }
    }

    fn level(&mut self) -> &mut Level {
        self.levels.last_mut().expect("the declaration is a level")
    }

    fn previous(&self, index: usize) -> Option<usize> {
        (0..index)
            .rev()
            .find(|index| self.tokens[*index].kind != TokenKind::TriviaNewline)
    }

    fn next(&self, index: usize) -> Option<usize> {
        (index + 1..self.tokens.len())
            .find(|index| self.tokens[*index].kind != TokenKind::TriviaNewline)
    }
}

/// Whether `precedence` follows `infix`, `infixl`, or `infixr`.
fn is_fixity_of(tokens: &[&Token], precedence: &Token) -> bool {
    let at = tokens.partition_point(|token| token.start < precedence.start);
    at.checked_sub(1)
        .is_some_and(|before| matches!(tokens[before].raw.as_str(), "infix" | "infixl" | "infixr"))
}

fn ends_statement(token: &Token) -> bool {
    matches!(
        token.kind,
        TokenKind::TriviaNewline | TokenKind::PunctuationSemicolon
    )
}

/// Whether a line that ends with this token goes on with the next one.
fn continues(token: &Token) -> bool {
    matches!(
        token.kind,
        TokenKind::KeywordLet
            | TokenKind::PunctuationComma
            | TokenKind::PunctuationColon
            | TokenKind::PunctuationDot
            | TokenKind::OperatorArrow
            | TokenKind::OperatorEquals
            | TokenKind::OperatorLambda
    )
}

fn closing(open: &Token) -> &'static str {
    match open.kind {
        TokenKind::PunctuationParenLeft => ")",
        TokenKind::PunctuationBraceLeft => "}",
        _ => "]",
    }
}
