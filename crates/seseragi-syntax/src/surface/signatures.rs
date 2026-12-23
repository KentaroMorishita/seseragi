use super::{SurfaceParser, TypeRef};
use crate::surface_model::{CallbackLifetime, ForeignCallbackLifetime, SurfaceParameter};
use crate::token::TokenKind;
use crate::ByteSpan;

/// The parts of a parsed signature.
pub(super) struct Signature {
    pub(super) parameters: Vec<SurfaceParameter>,
    pub(super) return_type: TypeRef,
    /// The last parameter is a rest parameter.
    pub(super) rest_parameter: bool,
    pub(super) callback_lifetimes: Vec<ForeignCallbackLifetime>,
}

impl SurfaceParser<'_> {
    pub(super) fn parse_curried_signature(
        &self,
        start: usize,
        end: usize,
    ) -> Option<(Vec<SurfaceParameter>, TypeRef)> {
        let signature = self.parse_signature(start, end, false)?;
        Some((signature.parameters, signature.return_type))
    }

    /// A foreign call's signature, whose last parameter may be a rest
    /// parameter `...name: Type` (spec 7.8), and whose callbacks may have a
    /// lifetime (spec 7.11).
    pub(super) fn parse_foreign_signature(&self, start: usize, end: usize) -> Option<Signature> {
        self.parse_signature(start, end, true)
    }

    fn parse_signature(&self, start: usize, end: usize, foreign: bool) -> Option<Signature> {
        let mut parameters = Vec::new();
        let mut callback_lifetimes = Vec::new();
        let mut cursor = start;

        let first = self.next_significant_token(cursor, end)?;
        if self.kind_at(first) == Some(TokenKind::OperatorArrow) {
            let (return_type, after_return_type) = self.parse_type_ref(first + 1, end)?;
            return self
                .next_significant_token(after_return_type, end)
                .is_none()
                .then_some(Signature {
                    parameters,
                    return_type,
                    rest_parameter: false,
                    callback_lifetimes,
                });
        }

        loop {
            let mut name_index = self.next_significant_token(cursor, end)?;
            let rest = self.kind_at(name_index) == Some(TokenKind::PunctuationEllipsis);
            if rest {
                if !foreign {
                    return None;
                }
                name_index = self.next_significant_token(name_index + 1, end)?;
            }
            let name = self.identifier_name_at(name_index)?;
            let colon = self.next_significant_token(name_index + 1, end)?;
            if self.kind_at(colon) != Some(TokenKind::PunctuationColon) {
                return None;
            }
            let mut type_start = colon + 1;
            if foreign {
                if let Some((lifetime, span, after)) = self.callback_lifetime(type_start, end) {
                    callback_lifetimes.push(ForeignCallbackLifetime {
                        parameter: parameters.len(),
                        lifetime,
                        span,
                    });
                    type_start = after;
                }
            }
            let (type_ref, after_type) = self.parse_type_atom(type_start, end)?;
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
                return Some(Signature {
                    parameters,
                    return_type,
                    rest_parameter: rest,
                    callback_lifetimes,
                });
            }
            if rest {
                // Nothing but the return type follows a rest parameter.
                return None;
            }
        }
    }

    /// The lifetime keyword at `start`, its span and the token after it. The
    /// words are not reserved: a type never starts with a lowercase name.
    fn callback_lifetime(
        &self,
        start: usize,
        end: usize,
    ) -> Option<(CallbackLifetime, ByteSpan, usize)> {
        let first = self.next_significant_token(start, end)?;
        let (lifetime, last) = match self.raw_at(first)? {
            "retained" => (CallbackLifetime::Retained, first),
            word @ ("during" | "until") => {
                // The keyword is written without spaces.
                if first + 2 >= end || self.raw_at(first + 1) != Some("-") {
                    return None;
                }
                let lifetime = match (word, self.raw_at(first + 2)?) {
                    ("during", "call") => CallbackLifetime::DuringCall,
                    ("until", "settled") => CallbackLifetime::UntilSettled,
                    _ => return None,
                };
                (lifetime, first + 2)
            }
            _ => return None,
        };
        let span = ByteSpan {
            start: self.byte_span(first)?.start,
            end: self.byte_span(last)?.end,
        };
        Some((lifetime, span, last + 1))
    }
}
