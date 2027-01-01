use super::SurfaceParser;
use crate::surface_model::{ByteSpan, SurfaceExpr, SurfaceInfixStep, SurfaceLambdaParameter};
use crate::token::{Token, TokenKind};

mod array;
mod block;
mod do_block;
mod effectful_for;
pub(crate) mod failure;
mod match_expression;
mod parenthesized;
mod record;
mod template;
pub(super) use do_block::split_segments;
#[cfg(test)]
mod resource_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
thread_local! { static PREFIX_PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

impl SurfaceParser<'_> {
    pub(super) fn parse_expression(&self, start: usize, end: usize) -> Option<SurfaceExpr> {
        parse_expression_range(self.tokens, start, end).or_else(|| {
            let offset = self
                .tokens
                .get(start)
                .map(|token| token.start)
                .or_else(|| self.tokens.last().map(|token| token.end))
                .unwrap_or(0);
            Some(error_over(self.tokens, start, end, offset))
        })
    }
}

/// The error for a range that is no expression: all that it holds, or the
/// empty place `at` when it holds nothing.
fn error_over(tokens: &[Token], start: usize, end: usize, at: usize) -> SurfaceExpr {
    let mut significant = tokens
        .get(start..end)
        .unwrap_or(&[])
        .iter()
        .filter(|token| {
            !matches!(
                token.kind,
                TokenKind::TriviaSpace | TokenKind::TriviaNewline | TokenKind::TriviaComment
            )
        });
    let first = significant.next();
    let last = significant.next_back().or(first);
    SurfaceExpr::Error {
        span: ByteSpan {
            start: first.map_or(at, |token| token.start),
            end: last.map_or(at, |token| token.end),
        },
    }
}

/// Whether the range is an expression. Keeps the expression for
/// [`parse_expression_range`], which usually reads the same range next.
fn is_expression_range(tokens: &[Token], start: usize, end: usize) -> bool {
    let Some(range) = probe_range(tokens, start, end) else {
        return parse_expression_range(tokens, start, end).is_some();
    };
    if let Some(found) = crate::resource::probed(range) {
        return found;
    }
    if lacks_else(&tokens[start..end]) {
        return false;
    }
    let expression = read_expression_range(tokens, start, end);
    let found = expression.is_some();
    crate::resource::keep_probe(range, expression);
    found
}

/// Whether an `if` still waits for its `else`, which may begin a later line.
/// Reading such a range would read the `then` branch in vain, and again with
/// each `if` around it.
fn lacks_else(tokens: &[Token]) -> bool {
    let mut depth = 0usize;
    let mut waiting = 0usize;
    for token in tokens {
        match token.kind {
            TokenKind::PunctuationBraceLeft
            | TokenKind::PunctuationParenLeft
            | TokenKind::PunctuationListLeft
            | TokenKind::PunctuationSquareLeft => depth += 1,
            TokenKind::PunctuationBraceRight
            | TokenKind::PunctuationParenRight
            | TokenKind::PunctuationSquareRight => depth = depth.saturating_sub(1),
            TokenKind::KeywordIf if depth == 0 => waiting += 1,
            TokenKind::KeywordElse if depth == 0 => waiting = waiting.saturating_sub(1),
            _ => {}
        }
    }
    waiting > 0
}

/// The bytes from the first to the last significant token. Positions are those
/// of the file, also inside a template, so they name the expression.
fn probe_range(tokens: &[Token], start: usize, end: usize) -> Option<(usize, usize)> {
    if failure::is_searching() {
        return None;
    }
    let mut significant = tokens
        .get(start..end)?
        .iter()
        .filter(|token| !crate::line_continuation::is_trivia(token.kind));
    let first = significant.next()?;
    let last = significant.next_back().unwrap_or(first);
    Some((first.start, last.end))
}

pub(super) fn parse_expression_range(
    tokens: &[Token],
    start: usize,
    end: usize,
) -> Option<SurfaceExpr> {
    if let Some(expression) = probe_range(tokens, start, end).and_then(crate::resource::take_probe)
    {
        return expression;
    }
    read_expression_range(tokens, start, end)
}

fn read_expression_range(tokens: &[Token], start: usize, end: usize) -> Option<SurfaceExpr> {
    let mut parser = ExpressionParser {
        tokens,
        cursor: start,
        end,
    };
    let Some(expression) = parser.parse_expr_bp(0, &[]) else {
        failure::record(tokens, start, end, parser.cursor);
        return None;
    };
    parser.skip_trivia();
    if parser.cursor < end
        && parser
            .tokens
            .get(parser.cursor)
            .is_some_and(|token| token.kind != TokenKind::PunctuationSemicolon)
    {
        failure::record(tokens, start, end, parser.cursor);
        return None;
    }
    Some(expression)
}

struct ExpressionParser<'tokens> {
    tokens: &'tokens [Token],
    cursor: usize,
    end: usize,
}

impl ExpressionParser<'_> {
    fn parse_expr_bp(&mut self, min_bp: u8, stops: &[TokenKind]) -> Option<SurfaceExpr> {
        self.skip_trivia();
        let at = self
            .tokens
            .get(self.cursor)
            .map(token_span)
            .unwrap_or(ByteSpan { start: 0, end: 0 });
        let _frame = crate::resource::enter(at)?;
        let expression = self.parse_expr_bp_inner(min_bp, stops)?;
        crate::resource::check_expression(&expression).then_some(expression)
    }

    fn parse_expr_bp_inner(&mut self, min_bp: u8, stops: &[TokenKind]) -> Option<SurfaceExpr> {
        if min_bp == 0 {
            return self.parse_infix_chain(stops);
        }

        self.skip_trivia();
        if self.at_stop(stops) {
            return None;
        }
        let mut left = self.parse_prefix(stops)?;
        let mut postfix_steps = 0;

        loop {
            self.skip_trivia();
            if self.cursor >= self.end || self.at_stop(stops) {
                break;
            }

            postfix_steps += 1;
            if postfix_steps > crate::resource::EXPRESSION_DEPTH_LIMIT {
                crate::resource::exhaust(token_span(&self.tokens[self.cursor]));
                return None;
            }
            // Adjacency distinguishes indexing from applying a function to an Array.
            if self.kind_at_cursor() == Some(TokenKind::PunctuationSquareLeft)
                && self.tokens[self.cursor].start == left.span().end
            {
                const INDEX_BP: u8 = 90;
                if INDEX_BP < min_bp {
                    break;
                }
                self.cursor += 1;
                let index = self.parse_expr_bp(0, &[TokenKind::PunctuationSquareRight])?;
                let close = self.consume(TokenKind::PunctuationSquareRight)?;
                let span = ByteSpan {
                    start: left.span().start,
                    end: close.end,
                };
                left = SurfaceExpr::Index {
                    receiver: Box::new(left),
                    index: Box::new(index),
                    span,
                };
                continue;
            }

            if self.kind_at_cursor() == Some(TokenKind::PunctuationDot) {
                const MEMBER_BP: u8 = 90;
                if MEMBER_BP < min_bp {
                    break;
                }
                let saved = self.cursor;
                self.cursor += 1;
                self.skip_trivia();
                let Some(field) = self.tokens.get(self.cursor).cloned() else {
                    self.cursor = saved;
                    break;
                };
                if field.kind != TokenKind::IdentifierLower
                    && field.kind != TokenKind::IdentifierUpper
                {
                    self.cursor = saved;
                    break;
                }
                self.cursor += 1;
                let span = ByteSpan {
                    start: left.span().start,
                    end: field.end,
                };
                let field_span = token_span(&field);
                left = SurfaceExpr::Member {
                    receiver: Box::new(left),
                    field: field.raw,
                    field_span,
                    type_arguments: None,
                    span,
                };
                continue;
            }

            if self.consume_explicit_type_arguments(&mut left) {
                continue;
            }

            if self.can_start_application_argument() {
                const APPLICATION_BP: u8 = 80;
                if APPLICATION_BP < min_bp {
                    break;
                }
                let argument = self.parse_expr_bp(APPLICATION_BP + 1, stops)?;
                let span = ByteSpan {
                    start: left.span().start,
                    end: argument.span().end,
                };
                left = SurfaceExpr::Application {
                    function: Box::new(left),
                    argument: Box::new(argument),
                    span,
                };
                continue;
            }

            let operator_index = self.cursor;
            let operator = self.tokens.get(operator_index)?;
            let Some((left_bp, right_bp, operator_kind)) = binary_binding_power(operator) else {
                break;
            };
            if left_bp < min_bp {
                break;
            }
            self.cursor = operator_index + 1;
            let right = self.parse_expr_bp(right_bp, stops)?;
            left = apply_operator(operator, operator_kind, left, right);
        }

        Some(left)
    }

    /// Retains a complete infix sequence whenever it contains an operator
    /// whose fixity must be supplied by module semantics. Known operators are
    /// kept in the same flat sequence so a later stage can reassociate the
    /// whole expression rather than inheriting an arbitrary parser choice.
    /// Known-only sequences are associated from these same parsed operands;
    /// retrying Pratt parsing would recursively parse grouped operands twice.
    fn parse_infix_chain(&mut self, stops: &[TokenKind]) -> Option<SurfaceExpr> {
        const INFIX_OPERAND_BP: u8 = 70;

        self.skip_trivia();
        if self.at_stop(stops) {
            return None;
        }
        let first = self.parse_expr_bp(INFIX_OPERAND_BP, stops)?;
        let mut steps = Vec::new();
        let mut contains_unresolved = false;

        loop {
            self.skip_trivia();
            if self.cursor >= self.end || self.at_stop(stops) {
                break;
            }
            let Some(operator) = self.infix_operator_occurrence() else {
                break;
            };
            if !is_infix_operator(&operator.token) {
                break;
            }
            contains_unresolved |= is_unresolved_infix_operator(&operator.token);
            self.cursor = operator.next;
            let operand = self.parse_expr_bp(INFIX_OPERAND_BP, stops)?;
            let operator_span = token_span(&operator.token);
            if steps.len() >= crate::resource::EXPRESSION_DEPTH_LIMIT {
                crate::resource::exhaust(operator_span);
                return None;
            }
            steps.push((operator.token, operand, operator_span));
        }

        if !contains_unresolved && !chains_non_associative_operators(&steps) {
            return associate_known_infix(first, steps);
        }
        let steps = steps
            .into_iter()
            .map(|(operator, operand, operator_span)| SurfaceInfixStep {
                operator: operator.raw,
                operator_span,
                operand,
            })
            .collect::<Vec<_>>();
        let end = steps.last()?.operand.span().end;
        Some(SurfaceExpr::InfixChain {
            span: ByteSpan {
                start: first.span().start,
                end,
            },
            first: Box::new(first),
            steps,
        })
    }

    fn infix_operator_occurrence(&self) -> Option<InfixOperatorOccurrence> {
        let first = self.tokens.get(self.cursor)?;
        if first.kind != TokenKind::PunctuationColon
            && !super::operators::is_operator_spelling_token(first.kind)
        {
            return None;
        }

        let mut next = self.cursor + 1;
        let mut end = first.end;
        let mut spelling = first.raw.clone();
        while next < self.end {
            let token = self.tokens.get(next)?;
            if token.start != end || !super::operators::continues_operator_spelling(token.kind) {
                break;
            }
            spelling.push_str(&token.raw);
            end = token.end;
            next += 1;
        }

        Some(InfixOperatorOccurrence {
            token: Token {
                kind: if next == self.cursor + 1 {
                    first.kind
                } else {
                    TokenKind::OperatorCustom
                },
                start: first.start,
                end,
                raw: spelling,
            },
            next,
        })
    }

    fn parse_prefix(&mut self, stops: &[TokenKind]) -> Option<SurfaceExpr> {
        #[cfg(test)]
        PREFIX_PARSES.with(|count| count.set(count.get() + 1));
        self.skip_trivia();
        let index = self.cursor;
        let token = self.tokens.get(index)?;
        if index >= self.end || stops.contains(&token.kind) {
            return None;
        }
        self.cursor += 1;

        match token.kind {
            TokenKind::OperatorArithmetic if token.raw == "*" || token.raw == "-" => {
                let operand = self.parse_expr_bp(70, stops)?;
                Some(SurfaceExpr::Prefix {
                    operator: token.raw.clone(),
                    operator_span: token_span(token),
                    span: ByteSpan {
                        start: token.start,
                        end: operand.span().end,
                    },
                    operand: Box::new(operand),
                })
            }
            TokenKind::OperatorCustom if token.raw == "!" => {
                let operand = self.parse_expr_bp(70, stops)?;
                Some(SurfaceExpr::Prefix {
                    operator: token.raw.clone(),
                    operator_span: token_span(token),
                    span: ByteSpan {
                        start: token.start,
                        end: operand.span().end,
                    },
                    operand: Box::new(operand),
                })
            }
            TokenKind::LiteralInteger => Some(SurfaceExpr::Integer {
                raw: token.raw.clone(),
                span: token_span(token),
            }),
            TokenKind::LiteralFloat => Some(SurfaceExpr::Float {
                raw: token.raw.clone(),
                span: token_span(token),
            }),
            TokenKind::LiteralChar => Some(SurfaceExpr::Char {
                raw: token.raw.clone(),
                span: token_span(token),
            }),
            TokenKind::LiteralString => Some(SurfaceExpr::String {
                raw: token.raw.clone(),
                span: token_span(token),
            }),
            TokenKind::LiteralTemplate => template::parse(token),
            TokenKind::LiteralBoolean => Some(SurfaceExpr::Boolean {
                value: token.raw == "True",
                span: token_span(token),
            }),
            TokenKind::IdentifierUpper => {
                if let Some((type_arguments, open)) = self.consume_struct_head() {
                    record::parse_struct(self, token, &open, type_arguments)
                } else {
                    Some(SurfaceExpr::Name {
                        name: token.raw.clone(),
                        type_arguments: None,
                        span: token_span(token),
                    })
                }
            }
            TokenKind::IdentifierLower => Some(SurfaceExpr::Name {
                name: token.raw.clone(),
                type_arguments: None,
                span: token_span(token),
            }),
            TokenKind::OperatorLambda => self.parse_lambda(token, stops),
            TokenKind::KeywordIf => self.parse_if(token, stops),
            TokenKind::KeywordFor => effectful_for::parse(self, token),
            TokenKind::KeywordMatch => match_expression::parse(self, token),
            TokenKind::KeywordDo => self.parse_do(token),
            TokenKind::PunctuationParenLeft => parenthesized::parse(self, token),
            TokenKind::PunctuationBraceLeft => {
                let contents = self.cursor;
                if let Some(record) = record::parse(self, token) {
                    Some(record)
                } else {
                    failure::record(self.tokens, contents, self.end, self.cursor);
                    self.cursor = contents;
                    block::parse(self, token)
                }
            }
            TokenKind::PunctuationListLeft | TokenKind::PunctuationSquareLeft => {
                array::parse(self, token)
            }
            TokenKind::Unknown => Some(SurfaceExpr::Error {
                span: token_span(token),
            }),
            _ => {
                self.cursor = index;
                None
            }
        }
    }

    fn consume_explicit_type_arguments(&mut self, expression: &mut SurfaceExpr) -> bool {
        let Some(open) = self.tokens.get(self.cursor) else {
            return false;
        };
        if open.kind != TokenKind::OperatorComparison
            || open.raw != "<"
            || open.start != expression.span().end
        {
            return false;
        }
        let parser = SurfaceParser {
            tokens: self.tokens,
            non_eof_token_count: self.end,
        };
        let Some((arguments, closing)) = parser.parse_type_arguments(self.cursor + 1, self.end)
        else {
            return false;
        };
        let Some(close) = self.tokens.get(closing) else {
            return false;
        };
        match expression {
            SurfaceExpr::Name {
                type_arguments,
                span,
                ..
            }
            | SurfaceExpr::Member {
                type_arguments,
                span,
                ..
            } if type_arguments.is_none() => {
                *type_arguments = Some(arguments);
                span.end = close.end;
                self.cursor = closing + 1;
                true
            }
            _ => false,
        }
    }

    fn consume_struct_head(&mut self) -> Option<(Option<Vec<crate::TypeRef>>, Token)> {
        self.skip_trivia();
        if self.kind_at_cursor() == Some(TokenKind::PunctuationBraceLeft) {
            let open = self.tokens.get(self.cursor)?.clone();
            self.cursor += 1;
            return Some((None, open));
        }

        let open_angle = self.cursor;
        if self
            .tokens
            .get(open_angle)
            .is_none_or(|token| token.kind != TokenKind::OperatorComparison || token.raw != "<")
        {
            return None;
        }
        let parser = SurfaceParser {
            tokens: self.tokens,
            non_eof_token_count: self.end,
        };
        let (type_arguments, closing_angle) =
            parser.parse_type_arguments(open_angle + 1, self.end)?;
        let open_brace = parser.next_significant_token(closing_angle + 1, self.end)?;
        if parser.kind_at(open_brace) != Some(TokenKind::PunctuationBraceLeft) {
            return None;
        }

        let open = self.tokens.get(open_brace)?.clone();
        self.cursor = open_brace + 1;
        Some((Some(type_arguments), open))
    }

    fn parse_if(&mut self, if_token: &Token, inherited_stops: &[TokenKind]) -> Option<SurfaceExpr> {
        let condition = self.parse_expr_bp(0, &[TokenKind::KeywordThen])?;
        self.consume(TokenKind::KeywordThen)?;
        let then_branch = self.parse_expr_bp(0, &[TokenKind::KeywordElse])?;
        self.consume(TokenKind::KeywordElse)?;
        let else_branch = self.parse_expr_bp(0, inherited_stops)?;
        Some(SurfaceExpr::If {
            condition: Box::new(condition),
            then_branch: Box::new(then_branch),
            span: ByteSpan {
                start: if_token.start,
                end: else_branch.span().end,
            },
            else_branch: Box::new(else_branch),
        })
    }

    fn parse_do(&mut self, do_token: &Token) -> Option<SurfaceExpr> {
        self.skip_trivia();
        let open = self.cursor;
        if self.kind_at_cursor() != Some(TokenKind::PunctuationBraceLeft) {
            return None;
        }
        let close = find_matching_brace(self.tokens, open, self.end)?;
        let (items, result) = do_block::parse_do_contents(self.tokens, open, close);
        self.cursor = close + 1;
        Some(SurfaceExpr::Do {
            items,
            result: result.map(Box::new),
            span: ByteSpan {
                start: do_token.start,
                end: self.tokens[close].end,
            },
        })
    }

    fn can_start_application_argument(&self) -> bool {
        matches!(
            self.kind_at_cursor(),
            Some(
                TokenKind::LiteralInteger
                    | TokenKind::LiteralFloat
                    | TokenKind::LiteralChar
                    | TokenKind::LiteralString
                    | TokenKind::LiteralTemplate
                    | TokenKind::LiteralBoolean
                    | TokenKind::IdentifierLower
                    | TokenKind::IdentifierUpper
                    | TokenKind::OperatorLambda
                    | TokenKind::KeywordIf
                    | TokenKind::KeywordFor
                    | TokenKind::KeywordMatch
                    | TokenKind::KeywordDo
                    | TokenKind::PunctuationParenLeft
                    | TokenKind::PunctuationBraceLeft
                    | TokenKind::PunctuationListLeft
                    | TokenKind::PunctuationSquareLeft
            )
        )
    }

    fn parse_lambda(
        &mut self,
        lambda_token: &Token,
        inherited_stops: &[TokenKind],
    ) -> Option<SurfaceExpr> {
        let mut parameters = Vec::new();
        loop {
            self.skip_trivia();
            if self.kind_at_cursor() == Some(TokenKind::OperatorArrow) {
                break;
            }
            let parameter = self.tokens.get(self.cursor)?.clone();
            if !matches!(
                parameter.kind,
                TokenKind::IdentifierLower | TokenKind::Wildcard
            ) {
                return None;
            }
            self.cursor += 1;
            self.skip_trivia();
            let type_ref = if self.kind_at_cursor() == Some(TokenKind::PunctuationColon) {
                self.cursor += 1;
                let parser = SurfaceParser {
                    tokens: self.tokens,
                    non_eof_token_count: self.end,
                };
                let (type_ref, after_type) = parser.parse_type_atom(self.cursor, self.end)?;
                self.cursor = after_type;
                Some(type_ref)
            } else {
                None
            };
            let name_span = token_span(&parameter);
            if parameters.len() >= crate::resource::EXPRESSION_DEPTH_LIMIT {
                crate::resource::exhaust(name_span);
                return None;
            }
            parameters.push(SurfaceLambdaParameter {
                name: parameter.raw,
                name_span,
                type_ref,
            });
        }
        if parameters.is_empty() {
            return None;
        }
        self.consume(TokenKind::OperatorArrow)?;
        let body = self.parse_expr_bp(0, inherited_stops)?;
        let body_end = body.span().end;
        let parameter_count = parameters.len();
        Some(
            parameters
                .into_iter()
                .rev()
                .enumerate()
                .fold(body, |body, (index, parameter)| SurfaceExpr::Lambda {
                    span: ByteSpan {
                        start: if index + 1 == parameter_count {
                            lambda_token.start
                        } else {
                            parameter.name_span.start
                        },
                        end: body_end,
                    },
                    parameter,
                    body: Box::new(body),
                }),
        )
    }

    fn consume(&mut self, expected: TokenKind) -> Option<&Token> {
        self.skip_trivia();
        let token = self.tokens.get(self.cursor)?;
        if self.cursor >= self.end || token.kind != expected {
            return None;
        }
        self.cursor += 1;
        Some(token)
    }

    fn at_stop(&self, stops: &[TokenKind]) -> bool {
        self.kind_at_cursor()
            .is_some_and(|kind| stops.contains(&kind))
    }

    fn kind_at_cursor(&self) -> Option<TokenKind> {
        (self.cursor < self.end)
            .then(|| self.tokens.get(self.cursor).map(|token| token.kind))
            .flatten()
    }

    fn skip_trivia(&mut self) {
        while self.cursor < self.end
            && self.tokens.get(self.cursor).is_some_and(|token| {
                matches!(
                    token.kind,
                    TokenKind::TriviaComment | TokenKind::TriviaNewline | TokenKind::TriviaSpace
                )
            })
        {
            self.cursor += 1;
        }
    }
}

/// Iterative precedence reduction preserves Pratt's associativity without
/// reparsing an operand or recursively descending a right-associative chain.
fn associate_known_infix(
    first: SurfaceExpr,
    steps: Vec<(Token, SurfaceExpr, ByteSpan)>,
) -> Option<SurfaceExpr> {
    let mut operands = vec![first];
    let mut operators: Vec<Token> = Vec::new();
    for (operator, operand, _) in steps {
        let (left_bp, _, _) = binary_binding_power(&operator)?;
        while operators.last().is_some_and(|previous| {
            let (_, right_bp, _) = binary_binding_power(previous).unwrap();
            left_bp < right_bp
        }) {
            reduce_operator(&mut operands, operators.pop()?)?;
        }
        operators.push(operator);
        operands.push(operand);
    }
    while let Some(operator) = operators.pop() {
        reduce_operator(&mut operands, operator)?;
    }
    operands.pop()
}

/// Reports whether two comparison operators meet at the same precedence
/// level, as in `a < b < c` or `a == b == c`. Comparisons do not associate,
/// so such a chain stays a flat infix chain and module semantics rejects it
/// with the diagnostic it uses for any non-associative operator.
fn chains_non_associative_operators(steps: &[(Token, SurfaceExpr, ByteSpan)]) -> bool {
    let mut pending: Vec<&Token> = Vec::new();
    for (operator, _, _) in steps {
        let Some((left_bp, _, _)) = binary_binding_power(operator) else {
            return false;
        };
        while let Some(previous) = pending.last() {
            if is_comparison_operator(previous) && is_comparison_operator(operator) {
                return true;
            }
            let Some((_, right_bp, _)) = binary_binding_power(previous) else {
                return false;
            };
            if left_bp >= right_bp {
                break;
            }
            pending.pop();
        }
        pending.push(operator);
    }
    false
}

fn is_comparison_operator(token: &Token) -> bool {
    token.kind == TokenKind::OperatorComparison
}

fn reduce_operator(operands: &mut Vec<SurfaceExpr>, operator: Token) -> Option<()> {
    let right = operands.pop()?;
    let left = operands.pop()?;
    let (_, _, kind) = binary_binding_power(&operator)?;
    operands.push(apply_operator(&operator, kind, left, right));
    Some(())
}

fn apply_operator(
    operator: &Token,
    kind: ParsedOperator,
    left: SurfaceExpr,
    right: SurfaceExpr,
) -> SurfaceExpr {
    let span = ByteSpan {
        start: left.span().start,
        end: right.span().end,
    };
    match kind {
        ParsedOperator::Apply => SurfaceExpr::Application {
            function: Box::new(left),
            argument: Box::new(right),
            span,
        },
        ParsedOperator::Pipeline => SurfaceExpr::Application {
            function: Box::new(right),
            argument: Box::new(left),
            span,
        },
        ParsedOperator::Assignment => SurfaceExpr::Assignment {
            target: Box::new(left),
            value: Box::new(right),
            operator_span: token_span(operator),
            span,
        },
        ParsedOperator::TraitMethod {
            method,
            method_operand_sources,
        } => trait_method_application(
            method,
            &operator.raw,
            token_span(operator),
            left,
            right,
            method_operand_sources,
            span,
        ),
        ParsedOperator::Binary => SurfaceExpr::Binary {
            operator: operator.raw.clone(),
            operator_span: token_span(operator),
            left: Box::new(left),
            right: Box::new(right),
            span,
        },
    }
}

struct InfixOperatorOccurrence {
    token: Token,
    next: usize,
}

#[derive(Clone, Copy)]
enum ParsedOperator {
    Apply,
    Pipeline,
    Assignment,
    TraitMethod {
        method: &'static str,
        method_operand_sources: [usize; 2],
    },
    Binary,
}

fn binary_binding_power(token: &Token) -> Option<(u8, u8, ParsedOperator)> {
    let (precedence, right_associative, kind) = match (token.kind, token.raw.as_str()) {
        (TokenKind::OperatorAssignment, ":=") => (1, true, ParsedOperator::Assignment),
        (TokenKind::OperatorApply, "$") => (5, true, ParsedOperator::Apply),
        (TokenKind::OperatorPipeline, "|>") => (10, false, ParsedOperator::Pipeline),
        (TokenKind::OperatorCustom, spelling)
            if crate::standard_trait_operator(spelling).is_some() =>
        {
            let operator = crate::standard_trait_operator(spelling)
                .expect("matched standard trait operator must remain registered");
            (
                operator.parser_precedence,
                operator.associativity == crate::OperatorAssociativity::Right,
                ParsedOperator::TraitMethod {
                    method: operator.method_name,
                    method_operand_sources: operator.method_operand_sources,
                },
            )
        }
        (TokenKind::OperatorComparison, _) => (30, false, ParsedOperator::Binary),
        (TokenKind::OperatorLogical, "&&") => (20, false, ParsedOperator::Binary),
        (TokenKind::OperatorLogical, "||") => (15, false, ParsedOperator::Binary),
        (TokenKind::OperatorRangeExclusive | TokenKind::OperatorRangeInclusive, _) => {
            (35, false, ParsedOperator::Binary)
        }
        (TokenKind::PunctuationColon, ":") => (40, true, ParsedOperator::Binary),
        (TokenKind::OperatorArithmetic, "+" | "-") => (40, false, ParsedOperator::Binary),
        (TokenKind::OperatorArithmetic, "*" | "/" | "%") => (50, false, ParsedOperator::Binary),
        (TokenKind::OperatorArithmetic, "**") => (60, true, ParsedOperator::Binary),
        _ => return None,
    };
    Some((
        precedence,
        if right_associative {
            precedence
        } else {
            precedence + 1
        },
        kind,
    ))
}

fn is_infix_operator(token: &Token) -> bool {
    binary_binding_power(token).is_some() || is_unresolved_infix_operator(token)
}

fn is_unresolved_infix_operator(token: &Token) -> bool {
    token.kind == TokenKind::OperatorCustom
        && token.raw != "|"
        && binary_binding_power(token).is_none()
}

fn trait_method_application(
    method: &str,
    spelling: &str,
    operator_span: ByteSpan,
    left: SurfaceExpr,
    right: SurfaceExpr,
    method_operand_sources: [usize; 2],
    span: ByteSpan,
) -> SurfaceExpr {
    // Reordering the AST would also reorder evaluation. Retain the checked
    // operator callable when its method ABI differs from source order.
    let callee = if method_operand_sources == [0, 1] {
        method
    } else {
        spelling
    };
    let first_span = ByteSpan {
        start: operator_span.start.min(left.span().start),
        end: operator_span.end.max(left.span().end),
    };
    SurfaceExpr::Application {
        function: Box::new(SurfaceExpr::Application {
            function: Box::new(SurfaceExpr::Name {
                name: callee.to_owned(),
                type_arguments: None,
                span: operator_span,
            }),
            argument: Box::new(left),
            span: first_span,
        }),
        argument: Box::new(right),
        span,
    }
}

pub(super) fn find_matching_brace(tokens: &[Token], open: usize, end: usize) -> Option<usize> {
    let mut depth = 0usize;
    for index in open..end {
        match tokens.get(index)?.kind {
            TokenKind::PunctuationBraceLeft => depth += 1,
            TokenKind::PunctuationBraceRight => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

fn token_span(token: &Token) -> ByteSpan {
    ByteSpan {
        start: token.start,
        end: token.end,
    }
}
