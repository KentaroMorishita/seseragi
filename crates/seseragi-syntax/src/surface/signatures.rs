use super::{SurfaceParser, TypeRef};
use crate::surface_model::SurfaceParameter;
use crate::token::TokenKind;

impl SurfaceParser<'_> {
    pub(super) fn parse_curried_signature(
        &self,
        start: usize,
        end: usize,
    ) -> Option<(Vec<SurfaceParameter>, TypeRef)> {
        let (parameters, return_type, rest) = self.parse_signature(start, end, false)?;
        (!rest).then_some((parameters, return_type))
    }

    /// A foreign call's signature, whose last parameter may be a rest
    /// parameter `...name: Type` (spec 7.8). The flag says whether it has
    /// one.
    pub(super) fn parse_foreign_signature(
        &self,
        start: usize,
        end: usize,
    ) -> Option<(Vec<SurfaceParameter>, TypeRef, bool)> {
        self.parse_signature(start, end, true)
    }

    fn parse_signature(
        &self,
        start: usize,
        end: usize,
        allow_rest: bool,
    ) -> Option<(Vec<SurfaceParameter>, TypeRef, bool)> {
        let mut parameters = Vec::new();
        let mut cursor = start;

        let first = self.next_significant_token(cursor, end)?;
        if self.kind_at(first) == Some(TokenKind::OperatorArrow) {
            let (return_type, after_return_type) = self.parse_type_ref(first + 1, end)?;
            return self
                .next_significant_token(after_return_type, end)
                .is_none()
                .then_some((parameters, return_type, false));
        }

        loop {
            let mut name_index = self.next_significant_token(cursor, end)?;
            let rest = self.kind_at(name_index) == Some(TokenKind::PunctuationEllipsis);
            if rest {
                if !allow_rest {
                    return None;
                }
                name_index = self.next_significant_token(name_index + 1, end)?;
            }
            let name = self.identifier_name_at(name_index)?;
            let colon = self.next_significant_token(name_index + 1, end)?;
            if self.kind_at(colon) != Some(TokenKind::PunctuationColon) {
                return None;
            }
            let (type_ref, after_type) = self.parse_type_atom(colon + 1, end)?;
            let arrow = self.next_significant_token(after_type, end)?;
            if self.kind_at(arrow) != Some(TokenKind::OperatorArrow) {
                return None;
            }
            parameters.push(SurfaceParameter {
                name,
                name_span: self.byte_span(name_index)?,
                type_ref,
            });
            cursor = arrow + 1;

            let next = self.next_significant_token(cursor, end)?;
            let next_after_type = self.parse_type_ref(next, end);
            let Some((return_type, after_return_type)) = next_after_type else {
                if rest {
                    return None;
                }
                continue;
            };
            if self
                .next_significant_token(after_return_type, end)
                .is_none()
            {
                return Some((parameters, return_type, rest));
            }
            if rest {
                // Nothing but the return type follows a rest parameter.
                return None;
            }
        }
    }
}
