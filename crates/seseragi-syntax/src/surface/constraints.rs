use super::{SurfaceConstraint, SurfaceParser, TypeRef};
use crate::token::TokenKind;
use crate::ByteSpan;

impl SurfaceParser<'_> {
    pub(super) fn parse_constraints(&self, start: usize, end: usize) -> Vec<SurfaceConstraint> {
        let mut constraints = Vec::new();
        let mut cursor = start;
        while let Some(next) = self.next_significant_token(cursor, end) {
            let Some((constraint, after_constraint)) = self.parse_type_ref(next, end) else {
                break;
            };
            if let TypeRef::Named {
                name,
                arguments,
                span,
            } = constraint
            {
                let Some(name_span) = self.constraint_name_span(next, after_constraint, span)
                else {
                    break;
                };
                constraints.push(SurfaceConstraint {
                    name,
                    name_span,
                    arguments,
                    span,
                });
            }
            let Some(separator) = self.next_significant_token(after_constraint, end) else {
                break;
            };
            if self.kind_at(separator) != Some(TokenKind::PunctuationComma) {
                break;
            }
            cursor = separator + 1;
        }
        constraints
    }

    /// The whole constraint name, including the parts that qualify it but not
    /// its type arguments. The constraint may be written in parentheses, so
    /// the name starts where the parsed type does, not at the first token.
    fn constraint_name_span(&self, start: usize, end: usize, span: ByteSpan) -> Option<ByteSpan> {
        let name = (start..end).find(|index| {
            self.byte_span(*index)
                .is_some_and(|token| token.start == span.start)
        })?;
        self.parse_qualified_type_name(name, end)
            .map(|(_, name_span, _)| name_span)
    }
}
