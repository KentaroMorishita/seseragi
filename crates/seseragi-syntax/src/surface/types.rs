use super::SurfaceParser;
use crate::surface_model::{SurfaceDecl, SurfaceField, SurfaceVariant, Visibility};
use crate::token::TokenKind;

impl SurfaceParser<'_> {
    pub(super) fn parse_newtype_decl(
        &self,
        visibility: Visibility,
        opaque: bool,
        top_start: usize,
        decl_start: usize,
        end: usize,
    ) -> Option<SurfaceDecl> {
        let end = self.trim_trailing_semicolons(decl_start, end);
        let name_index = self.next_significant_token(decl_start + 1, end)?;
        if self.kind_at(name_index) != Some(TokenKind::IdentifierUpper) {
            return None;
        }
        let name = self.identifier_name_at(name_index)?;
        let (type_parameters, after_type_parameters) =
            self.parse_optional_type_parameters(name_index + 1, end);
        let (deriving, after_deriving) =
            self.parse_optional_deriving(after_type_parameters, end)?;
        let equals = self.next_significant_token(after_deriving, end)?;
        if self.kind_at(equals) != Some(TokenKind::OperatorEquals) {
            return None;
        }
        let (representation, after_type) = self.parse_type_ref(equals + 1, end)?;
        if self.next_significant_token(after_type, end).is_some() {
            return None;
        }

        Some(SurfaceDecl::Newtype {
            visibility,
            opaque,
            name,
            name_span: self.byte_span(name_index)?,
            type_parameters,
            deriving,
            representation,
            span: self.declaration_span(top_start, end)?,
        })
    }

    pub(super) fn parse_alias_decl(
        &self,
        visibility: Visibility,
        top_start: usize,
        decl_start: usize,
        end: usize,
    ) -> Option<SurfaceDecl> {
        let end = self.trim_trailing_semicolons(decl_start, end);
        let name_index = self.next_significant_token(decl_start + 1, end)?;
        let name = self.identifier_name_at(name_index)?;
        let (type_parameters, after_type_parameters) =
            self.parse_optional_type_parameters(name_index + 1, end);
        let equals = self.next_significant_token(after_type_parameters, end)?;
        if self.kind_at(equals) != Some(TokenKind::OperatorEquals) {
            return None;
        }
        let (target, after_type) = self.parse_type_ref(equals + 1, end)?;
        if self.next_significant_token(after_type, end).is_some() {
            return None;
        }

        Some(SurfaceDecl::Alias {
            visibility,
            name,
            name_span: self.byte_span(name_index)?,
            type_parameters,
            target,
            span: self.declaration_span(top_start, end)?,
        })
    }

    pub(super) fn parse_type_decl(
        &self,
        visibility: Visibility,
        opaque: bool,
        top_start: usize,
        decl_start: usize,
        end: usize,
    ) -> Option<SurfaceDecl> {
        let end = self.trim_trailing_semicolons(decl_start, end);
        let name_index = self.next_significant_token(decl_start + 1, end)?;
        if self.kind_at(name_index) != Some(TokenKind::IdentifierUpper) {
            return None;
        }
        let name = self.identifier_name_at(name_index)?;
        let (type_parameters, after_type_parameters) =
            self.parse_optional_type_parameters(name_index + 1, end);
        let (deriving, after_deriving) =
            self.parse_optional_deriving(after_type_parameters, end)?;
        let equals = self.next_significant_token(after_deriving, end)?;
        if self.kind_at(equals) != Some(TokenKind::OperatorEquals) {
            return None;
        }

        Some(SurfaceDecl::Type {
            visibility,
            opaque,
            name,
            name_span: self.byte_span(name_index)?,
            type_parameters,
            deriving,
            variants: self.parse_type_variants(equals + 1, end)?,
            span: self.declaration_span(top_start, end)?,
        })
    }

    fn parse_type_variants(&self, start: usize, end: usize) -> Option<Vec<SurfaceVariant>> {
        let first = self.next_significant_token(start, end)?;
        if self.raw_at(first) != Some("|") {
            return None;
        }
        let mut variants = Vec::new();
        let mut cursor = first;
        while let Some(pipe) = self.find_raw(cursor, end, "|") {
            let variant_end = self.find_raw(pipe + 1, end, "|").unwrap_or(end);
            let name_index = self.next_significant_token(pipe + 1, end)?;
            if name_index >= variant_end
                || self.kind_at(name_index) != Some(TokenKind::IdentifierUpper)
            {
                return None;
            }
            let name = self.identifier_name_at(name_index)?;
            let name_span = self.byte_span(name_index)?;
            let after_name = name_index + 1;
            let next = self.next_significant_token(after_name, variant_end);
            let payload = if let Some(index) = next {
                let (type_ref, after_type) = self.parse_type_ref(index, variant_end)?;
                if self
                    .next_significant_token(after_type, variant_end)
                    .is_some()
                {
                    return None;
                }
                Some(type_ref)
            } else {
                None
            };
            let variant_last = self.previous_significant_token(variant_end)?;
            variants.push(SurfaceVariant {
                name,
                name_span,
                payload,
                span: crate::surface_model::ByteSpan {
                    start: self.tokens.get(pipe)?.start,
                    end: self.tokens.get(variant_last)?.end,
                },
            });
            cursor = variant_end;
        }
        (!variants.is_empty()).then_some(variants)
    }

    pub(super) fn parse_struct_decl(
        &self,
        visibility: Visibility,
        opaque: bool,
        top_start: usize,
        decl_start: usize,
        end: usize,
    ) -> Option<SurfaceDecl> {
        let end = self.trim_trailing_semicolons(decl_start, end);
        let name_index = self.next_significant_token(decl_start + 1, end)?;
        let name = self.identifier_name_at(name_index)?;
        let (type_parameters, after_type_parameters) =
            self.parse_optional_type_parameters(name_index + 1, end);
        let (deriving, after_deriving) =
            self.parse_optional_deriving(after_type_parameters, end)?;
        let body_start = self.next_significant_token(after_deriving, end)?;
        if self.kind_at(body_start) != Some(TokenKind::PunctuationBraceLeft) {
            return None;
        }
        let body_end = self.find_matching_brace(body_start, end)?;
        if self.next_significant_token(body_end + 1, end).is_some() {
            return None;
        }

        Some(SurfaceDecl::Struct {
            visibility,
            opaque,
            name,
            name_span: self.byte_span(name_index)?,
            type_parameters,
            deriving,
            fields: self.parse_struct_fields(body_start + 1, body_end)?,
            span: self.declaration_span(top_start, end)?,
        })
    }

    fn parse_struct_fields(&self, start: usize, end: usize) -> Option<Vec<SurfaceField>> {
        let mut fields = Vec::new();
        let mut cursor = start;
        while let Some(name_index) = self.next_significant_token(cursor, end) {
            let name = self.identifier_name_at(name_index)?;
            let colon = self.next_significant_token(name_index + 1, end)?;
            if self.kind_at(colon) != Some(TokenKind::PunctuationColon) {
                return None;
            }
            let (type_ref, after_type) = self.parse_type_ref(colon + 1, end)?;
            let name_span = self.byte_span(name_index)?;
            fields.push(SurfaceField {
                name,
                name_span,
                type_ref,
            });
            let Some(separator) = self.next_significant_token(after_type, end) else {
                break;
            };
            if self.kind_at(separator) != Some(TokenKind::PunctuationComma) {
                return None;
            }
            cursor = separator + 1;
        }
        Some(fields)
    }

    fn parse_optional_deriving(&self, start: usize, end: usize) -> Option<(Vec<String>, usize)> {
        let Some(deriving_keyword) = self.next_significant_token(start, end) else {
            return Some((Vec::new(), start));
        };
        if self.raw_at(deriving_keyword) != Some("deriving") {
            return Some((Vec::new(), start));
        }

        let mut deriving = Vec::new();
        let mut cursor = deriving_keyword + 1;
        loop {
            let name_index = self.next_significant_token(cursor, end)?;
            let name = self.identifier_name_at(name_index)?;
            deriving.push(name);

            let Some(separator) = self.next_significant_token(name_index + 1, end) else {
                return Some((deriving, name_index + 1));
            };
            if self.kind_at(separator) != Some(TokenKind::PunctuationComma) {
                return Some((deriving, separator));
            }
            cursor = separator + 1;
        }
    }
}
