use super::SurfaceParser;
use crate::surface_model::{ByteSpan, SurfaceDecl, Visibility};
use crate::token::TokenKind;

impl SurfaceParser<'_> {
    pub(super) fn parse_operator_decl(
        &self,
        visibility: Visibility,
        top_start: usize,
        decl_start: usize,
        end: usize,
    ) -> Option<SurfaceDecl> {
        let (type_parameters, after_type_parameters) =
            self.parse_optional_type_parameters(decl_start + 1, end);
        let fixity_index = self.next_significant_token(after_type_parameters, end)?;
        let precedence_index = self.next_significant_token(fixity_index + 1, end)?;
        let precedence = self.tokens.get(precedence_index)?.raw.parse::<u32>().ok()?;
        let spelling_start = self.next_significant_token(precedence_index + 1, end)?;
        let (spelling, after_spelling) = self.operator_spelling(spelling_start)?;
        let spelling_end = after_spelling.checked_sub(1)?;
        let spelling_span = ByteSpan {
            start: self.tokens.get(spelling_start)?.start,
            end: self.tokens.get(spelling_end)?.end,
        };
        let equals = self.find_significant_token(after_spelling, end, |kind| {
            kind == TokenKind::OperatorEquals
        })?;
        let where_index = self.find_raw(after_spelling, equals, "where");
        let signature_end = where_index.unwrap_or(equals);
        let constraints = match where_index {
            Some(where_index) => self.parse_constraints(where_index + 1, equals)?,
            None => Vec::new(),
        };
        let (parameters, return_type) =
            self.parse_curried_signature(after_spelling, signature_end)?;

        Some(SurfaceDecl::Operator {
            visibility,
            type_parameters,
            fixity: self.tokens.get(fixity_index)?.raw.clone(),
            precedence,
            spelling,
            spelling_span,
            parameters,
            return_type,
            constraints,
            body: self.parse_expression(equals + 1, end),
            span: self.declaration_span(top_start, end)?,
        })
    }

    pub(super) fn operator_spelling(&self, start: usize) -> Option<(String, usize)> {
        let first = self.tokens.get(start)?;
        // An operator cannot start with `...`, but reading it here lets the
        // declaration say so.
        if !matches!(
            first.kind,
            TokenKind::PunctuationColon | TokenKind::PunctuationEllipsis
        ) && !is_operator_spelling_token(first.kind)
        {
            return None;
        }
        let mut spelling = first.raw.clone();
        let mut cursor = start + 1;
        let mut previous_end = first.end;
        while let Some(token) = self.tokens.get(cursor) {
            if token.start != previous_end || !continues_operator_spelling(token.kind) {
                break;
            }
            spelling.push_str(&token.raw);
            previous_end = token.end;
            cursor += 1;
        }
        Some((spelling, cursor))
    }
}

/// Whether a token right after an operator belongs to its symbol. The lexer
/// splits a symbol after a leading `<`, `>` or `.`, so the rest can be a token
/// that means something else on its own, as in `>:` and `>->`.
pub(super) fn continues_operator_spelling(kind: TokenKind) -> bool {
    is_operator_spelling_token(kind)
        || matches!(kind, TokenKind::PunctuationColon | TokenKind::OperatorArrow)
}

pub(super) fn is_operator_spelling_token(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::OperatorArithmetic
            | TokenKind::OperatorAssignment
            | TokenKind::OperatorComparison
            | TokenKind::OperatorLogical
            | TokenKind::OperatorCustom
            | TokenKind::OperatorPipeline
            | TokenKind::OperatorBind
            | TokenKind::OperatorApply
            | TokenKind::OperatorRangeExclusive
            | TokenKind::OperatorRangeInclusive
            | TokenKind::PunctuationDot
    )
}
