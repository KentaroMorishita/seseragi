use crate::lexer::lex;
pub use crate::surface_model::{
    ByteSpan, CallbackLifetime, ForeignCallKind, ForeignCallMode, ForeignCallbackLifetime,
    ForeignRelease, ForeignReleaseHost, SurfaceBlockItem, SurfaceComprehensionClause,
    SurfaceConstraint, SurfaceDecl, SurfaceDoItem, SurfaceExpr, SurfaceForeignMember,
    SurfaceForeignModule, SurfaceImplMember, SurfaceImport, SurfaceImportItem, SurfaceInfixStep,
    SurfaceLambdaParameter, SurfaceMatchArm, SurfaceMethod, SurfaceModule, SurfaceParameter,
    SurfacePattern, SurfacePatternBinding, SurfaceRecordItem, SurfaceRecordPatternField,
    SurfaceRequirement, SurfaceTemplatePart, SurfaceVariant, TypeParameter, TypeRecordField,
    TypeRef, Visibility,
};
use crate::token::{Token, TokenKind};

#[cfg(test)]
mod clause_tests;
mod clauses;
mod constraints;
mod effects;
pub(crate) mod expression;
mod foreign;
mod functions;
#[cfg(test)]
mod impl_tests;
mod impls;
#[cfg(test)]
mod import_tests;
mod imports;
mod instances;
mod methods;
#[cfg(test)]
mod nominal_tests;
#[cfg(test)]
mod operator_tests;
mod operators;
mod pattern;
mod signatures;
mod traits;
mod type_refs;
mod types;
mod validation;

pub(crate) use validation::{declaration_diagnostics, is_reserved};

pub fn parse_surface_ast(source_name: impl Into<String>, source: &str) -> SurfaceModule {
    let _scope = crate::resource::ParseScope::new();
    let stream = lex(source_name, source);
    parse_surface_ast_from_tokens(&stream)
}

pub(crate) fn parse_surface_ast_from_tokens(stream: &crate::token::TokenStream) -> SurfaceModule {
    let _scope = crate::resource::ParseScope::new();
    let non_eof_token_count = stream
        .tokens
        .iter()
        .position(|token| token.kind == TokenKind::Eof)
        .unwrap_or(stream.tokens.len());
    let parser = SurfaceParser {
        tokens: &stream.tokens,
        non_eof_token_count,
    };

    let foreign_modules = parser.parse_foreign_modules();
    let mut declarations = parser.parse_declarations();
    declarations.extend(
        foreign_modules
            .iter()
            .flat_map(SurfaceForeignModule::declarations),
    );
    declarations.sort_by_key(|declaration| declaration.span().start);

    use crate::declaration::DeclarationContext;
    let mut deprecation_regions = Vec::new();
    for declaration in &declarations {
        if foreign_modules.iter().any(|foreign| {
            foreign.span.start <= declaration.span().start
                && declaration.span().end <= foreign.span.end
        }) {
            continue;
        }
        deprecation_regions.push((declaration.span(), DeclarationContext::TopLevel));
        match declaration {
            SurfaceDecl::Trait { methods, .. } => {
                deprecation_regions.extend(
                    methods
                        .iter()
                        .map(|method| (method.span, DeclarationContext::Member)),
                );
            }
            SurfaceDecl::Impl { members, .. } => {
                deprecation_regions.extend(
                    members
                        .iter()
                        .map(|member| (member.span(), DeclarationContext::Member)),
                );
            }
            _ => {}
        }
    }
    fn foreign_regions(
        members: &[SurfaceForeignMember],
        regions: &mut Vec<(ByteSpan, DeclarationContext)>,
    ) {
        for member in members {
            let span = match member {
                SurfaceForeignMember::Function { span, .. }
                | SurfaceForeignMember::Value { span, .. }
                | SurfaceForeignMember::OpaqueType { span, .. }
                | SurfaceForeignMember::Namespace { span, .. } => *span,
            };
            regions.push((span, DeclarationContext::Foreign));
            if let SurfaceForeignMember::Namespace { members, .. } = member {
                foreign_regions(members, regions);
            }
        }
    }
    for foreign in &foreign_modules {
        foreign_regions(&foreign.members, &mut deprecation_regions);
    }
    let deprecations = deprecation_regions
        .into_iter()
        .filter_map(|(declaration, context)| {
            let start = parser
                .tokens
                .partition_point(|token| token.start < declaration.start);
            let end = parser
                .tokens
                .partition_point(|token| token.start < declaration.end);
            let prefix =
                crate::declaration::declaration_prefix_in(parser.tokens, start, end, context)
                    .ok()?;
            let mut deprecation = prefix.deprecation?;
            deprecation.source.clone_from(&stream.source);
            Some(crate::DeclarationDeprecation {
                declaration,
                deprecation,
            })
        })
        .collect();

    SurfaceModule {
        schema: 1,
        source: stream.source.clone(),
        imports: parser.parse_imports(),
        foreign_modules,
        declarations,
        deprecations,
    }
}

/// Keep the same member boundaries as validation even when a malformed
/// signature prevents the method from appearing in the surface tree.
pub(crate) fn method_headers(tokens: &[Token], keyword: usize, end: usize) -> Vec<(usize, usize)> {
    let parser = SurfaceParser {
        tokens,
        non_eof_token_count: end,
    };
    let Some(first_fn) =
        parser.find_significant_token(keyword, end, |kind| kind == TokenKind::KeywordFn)
    else {
        return Vec::new();
    };
    // An instance argument may itself contain a record type.
    let Some(open) = (keyword..first_fn)
        .rev()
        .find(|&i| tokens[i].kind == TokenKind::PunctuationBraceLeft)
    else {
        return Vec::new();
    };
    let ranges = if parser.raw_at(keyword) == Some("trait") {
        parser.trait_method_ranges(open, end)
    } else {
        parser.method_ranges(open, end)
    };
    ranges
        .into_iter()
        .filter_map(|(start, end)| {
            let prefix = crate::declaration::declaration_prefix_in(
                tokens,
                start,
                end,
                crate::declaration::DeclarationContext::Member,
            )
            .ok()?;
            if parser.kind_at(prefix.keyword) != Some(TokenKind::KeywordFn) {
                return None;
            }
            let header_end = parser
                .find_top_level_token(prefix.keyword, end, TokenKind::OperatorEquals)
                .unwrap_or(end);
            Some((prefix.keyword, header_end))
        })
        .collect()
}

pub(crate) fn is_valid_type_ref(tokens: &[Token], range: crate::ByteRange) -> bool {
    let start = tokens.partition_point(|token| token.start < range.start);
    let end = tokens.partition_point(|token| token.start < range.end);
    if start >= end {
        return false;
    }
    let parser = SurfaceParser {
        tokens,
        non_eof_token_count: end,
    };
    let trimmed_end = parser.trim_trailing_semicolons(start, end);
    let Some((_, after)) = parser.parse_type_ref(start, trimmed_end) else {
        return false;
    };
    parser.next_significant_token(after, trimmed_end).is_none()
}

struct SurfaceParser<'tokens> {
    tokens: &'tokens [Token],
    non_eof_token_count: usize,
}

impl SurfaceParser<'_> {
    fn parse_declarations(&self) -> Vec<SurfaceDecl> {
        let declaration_starts = self.top_level_declaration_starts();
        declaration_starts
            .iter()
            .enumerate()
            .flat_map(|(position, start)| {
                let end = declaration_starts
                    .get(position + 1)
                    .copied()
                    .unwrap_or(self.non_eof_token_count);
                if self.kind_at(*start) == Some(TokenKind::KeywordRec) {
                    self.parse_rec_group(*start, end)
                } else {
                    self.parse_top_level_declaration(*start, end)
                        .into_iter()
                        .collect()
                }
            })
            .collect()
    }

    /// A module-level `rec { ... }` groups mutually recursive functions. Every
    /// module function is already in scope for the others, so each member is
    /// an ordinary private function declaration.
    fn parse_rec_group(&self, start: usize, end: usize) -> Vec<SurfaceDecl> {
        let Some(open) = self
            .next_significant_token(start + 1, end)
            .filter(|open| self.kind_at(*open) == Some(TokenKind::PunctuationBraceLeft))
        else {
            return Vec::new();
        };
        let Some(close) = self.find_matching_brace(open, end) else {
            return Vec::new();
        };
        expression::split_segments(self.tokens, open + 1, close)
            .into_iter()
            .filter_map(|(member_start, member_end)| {
                let first = self.next_significant_token(member_start, member_end)?;
                match self.kind_at(first)? {
                    TokenKind::KeywordFn => {
                        self.parse_fn_decl(Visibility::Private, first, first, member_end)
                    }
                    TokenKind::KeywordEffect => {
                        self.parse_effect_fn_decl(Visibility::Private, first, first, member_end)
                    }
                    _ => None,
                }
            })
            .collect()
    }

    fn top_level_declaration_starts(&self) -> Vec<usize> {
        crate::declaration::top_level_declaration_starts(self.tokens, self.non_eof_token_count)
    }

    fn is_declaration_boundary(&self, index: usize) -> bool {
        crate::declaration::declaration_boundary(self.tokens, index)
    }

    fn parse_top_level_declaration(&self, start: usize, end: usize) -> Option<SurfaceDecl> {
        let prefix = crate::declaration::declaration_prefix(self.tokens, start, end).ok()?;
        let visibility = if prefix.public {
            Visibility::Public
        } else {
            Visibility::Private
        };
        let decl_start = prefix.keyword;
        let opaque = prefix.opaque;

        match self.kind_at(decl_start) {
            Some(TokenKind::KeywordLet) => self.parse_let_decl(visibility, start, decl_start, end),
            Some(TokenKind::KeywordFn) => self.parse_fn_decl(visibility, start, decl_start, end),
            Some(TokenKind::KeywordEffect) => {
                self.parse_effect_fn_decl(visibility, start, decl_start, end)
            }
            Some(TokenKind::IdentifierLower | TokenKind::IdentifierUpper)
                if self.raw_at(decl_start) == Some("newtype") =>
            {
                self.parse_newtype_decl(visibility, opaque, start, decl_start, end)
            }
            Some(TokenKind::IdentifierLower | TokenKind::IdentifierUpper)
                if self.raw_at(decl_start) == Some("alias") =>
            {
                self.parse_alias_decl(visibility, start, decl_start, end)
            }
            Some(TokenKind::IdentifierLower | TokenKind::IdentifierUpper)
                if self.raw_at(decl_start) == Some("type") =>
            {
                self.parse_type_decl(visibility, opaque, start, decl_start, end)
            }
            Some(TokenKind::IdentifierLower | TokenKind::IdentifierUpper)
                if self.raw_at(decl_start) == Some("struct") =>
            {
                self.parse_struct_decl(visibility, opaque, start, decl_start, end)
            }
            Some(TokenKind::IdentifierLower | TokenKind::IdentifierUpper)
                if self.raw_at(decl_start) == Some("trait") =>
            {
                self.parse_trait_decl(visibility, start, decl_start, end)
            }
            Some(TokenKind::IdentifierLower | TokenKind::IdentifierUpper)
                if self.raw_at(decl_start) == Some("operator") =>
            {
                self.parse_operator_decl(visibility, start, decl_start, end)
            }
            Some(TokenKind::IdentifierLower | TokenKind::IdentifierUpper)
                if visibility == Visibility::Private && self.raw_at(decl_start) == Some("impl") =>
            {
                self.parse_impl_decl(start, decl_start, end)
            }
            Some(TokenKind::IdentifierLower | TokenKind::IdentifierUpper)
                if visibility == Visibility::Private
                    && self.raw_at(decl_start) == Some("instance") =>
            {
                self.parse_instance_decl(start, decl_start, end)
            }
            _ => None,
        }
    }

    fn parse_let_decl(
        &self,
        visibility: Visibility,
        top_start: usize,
        decl_start: usize,
        end: usize,
    ) -> Option<SurfaceDecl> {
        let pattern_start = self.next_significant_token(decl_start + 1, end)?;
        let equals = self.find_top_level_token(pattern_start, end, TokenKind::OperatorEquals);
        let pattern_limit = equals.unwrap_or(end);
        let (pattern, type_ref) =
            self.parse_pattern_with_optional_type(pattern_start, pattern_limit)?;
        let body = equals.and_then(|equals| self.parse_expression(equals + 1, end));

        Some(SurfaceDecl::Let {
            visibility,
            pattern,
            type_ref,
            body,
            span: self.declaration_span(top_start, end)?,
        })
    }

    fn parse_pattern_with_optional_type(
        &self,
        start: usize,
        end: usize,
    ) -> Option<(SurfacePattern, Option<TypeRef>)> {
        let colon = self.find_top_level_token(start, end, TokenKind::PunctuationColon);
        let pattern_end = colon.unwrap_or(end);
        let type_ref = match colon {
            Some(colon) => {
                let (type_ref, after_type) = self.parse_type_ref(colon + 1, end)?;
                if self.next_significant_token(after_type, end).is_some() {
                    return None;
                }
                Some(type_ref)
            }
            None => None,
        };
        Some((
            pattern::parse_pattern_range(self.tokens, start, pattern_end),
            type_ref,
        ))
    }

    fn parse_optional_type_parameters(
        &self,
        start: usize,
        end: usize,
    ) -> (Vec<TypeParameter>, usize) {
        let Some(open_angle) = self.next_significant_token(start, end) else {
            return (Vec::new(), start);
        };
        if !self.is_angle_left(open_angle) {
            return (Vec::new(), start);
        }

        let mut parameters = Vec::new();
        let mut cursor = open_angle + 1;
        loop {
            let Some(next) = self.next_significant_token(cursor, end) else {
                return (Vec::new(), start);
            };
            if self.is_angle_right(next) {
                return (parameters, next + 1);
            }
            let Some(name) = self.identifier_name_at(next) else {
                return (Vec::new(), start);
            };
            let mut after_parameter = next + 1;
            let arity = self
                .next_significant_token(after_parameter, end)
                .filter(|index| self.is_angle_left(*index))
                .and_then(|open| {
                    let mut cursor = open + 1;
                    let mut arity = 0_u32;
                    loop {
                        let token = self.next_significant_token(cursor, end)?;
                        if self.is_angle_right(token) {
                            after_parameter = token + 1;
                            return (arity > 0).then_some(arity);
                        }
                        if self.raw_at(token) != Some("_") {
                            return None;
                        }
                        arity += 1;
                        let separator = self.next_significant_token(token + 1, end)?;
                        if self.is_angle_right(separator) {
                            after_parameter = separator + 1;
                            return Some(arity);
                        }
                        if self.kind_at(separator) != Some(TokenKind::PunctuationComma) {
                            return None;
                        }
                        cursor = separator + 1;
                    }
                })
                .unwrap_or(0);
            parameters.push(if arity == 0 {
                TypeParameter::value(name)
            } else {
                TypeParameter::constructor(name, arity)
            });
            let Some(separator) = self.next_significant_token(after_parameter, end) else {
                return (Vec::new(), start);
            };
            if self.is_angle_right(separator) {
                return (parameters, separator + 1);
            }
            if self.kind_at(separator) != Some(TokenKind::PunctuationComma) {
                return (Vec::new(), start);
            }
            cursor = separator + 1;
        }
    }

    fn identifier_name_at(&self, index: usize) -> Option<String> {
        match self.kind_at(index) {
            Some(TokenKind::IdentifierLower | TokenKind::IdentifierUpper) => {
                Some(self.tokens.get(index)?.raw.clone())
            }
            _ => None,
        }
    }

    fn declaration_span(&self, start: usize, end: usize) -> Option<ByteSpan> {
        let start = self.tokens.get(start)?.start;
        let end = self
            .previous_significant_token(end)
            .and_then(|index| self.tokens.get(index))
            .map(|token| token.end)
            .unwrap_or(start);
        Some(ByteSpan { start, end })
    }

    fn byte_span(&self, index: usize) -> Option<ByteSpan> {
        let token = self.tokens.get(index)?;
        Some(ByteSpan {
            start: token.start,
            end: token.end,
        })
    }

    fn find_significant_token(
        &self,
        start: usize,
        end: usize,
        predicate: impl Fn(TokenKind) -> bool,
    ) -> Option<usize> {
        (start..end).find(|index| self.kind_at(*index).is_some_and(&predicate))
    }

    fn find_top_level_token(&self, start: usize, end: usize, expected: TokenKind) -> Option<usize> {
        let mut brace_depth = 0usize;
        let mut paren_depth = 0usize;
        let mut square_depth = 0usize;
        for index in start..end {
            let kind = self.kind_at(index)?;
            if kind == expected && brace_depth == 0 && paren_depth == 0 && square_depth == 0 {
                return Some(index);
            }
            match kind {
                TokenKind::PunctuationBraceLeft => brace_depth += 1,
                TokenKind::PunctuationBraceRight => brace_depth = brace_depth.saturating_sub(1),
                TokenKind::PunctuationParenLeft => paren_depth += 1,
                TokenKind::PunctuationParenRight => paren_depth = paren_depth.saturating_sub(1),
                TokenKind::PunctuationListLeft | TokenKind::PunctuationSquareLeft => {
                    square_depth += 1
                }
                TokenKind::PunctuationSquareRight => square_depth = square_depth.saturating_sub(1),
                _ => {}
            }
        }
        None
    }

    fn find_raw(&self, start: usize, end: usize, raw: &str) -> Option<usize> {
        self.find_significant_token(start, end, |_| true)
            .and_then(|first| {
                (first..end).find(|index| {
                    self.tokens
                        .get(*index)
                        .is_some_and(|token| token.raw == raw)
                })
            })
    }

    fn next_significant_token(&self, start: usize, end: usize) -> Option<usize> {
        (start..end).find(|index| {
            self.kind_at(*index).is_some_and(|kind| {
                !matches!(
                    kind,
                    TokenKind::TriviaComment | TokenKind::TriviaNewline | TokenKind::TriviaSpace
                )
            })
        })
    }

    fn previous_significant_token(&self, before: usize) -> Option<usize> {
        (0..before).rev().find(|index| {
            self.kind_at(*index).is_some_and(|kind| {
                !matches!(
                    kind,
                    TokenKind::TriviaComment | TokenKind::TriviaNewline | TokenKind::TriviaSpace
                )
            })
        })
    }

    pub(super) fn trim_trailing_semicolons(&self, start: usize, mut end: usize) -> usize {
        while let Some(last) = self.previous_significant_token(end) {
            if last < start || self.kind_at(last) != Some(TokenKind::PunctuationSemicolon) {
                break;
            }
            end = last;
        }
        end
    }

    fn kind_at(&self, index: usize) -> Option<TokenKind> {
        self.tokens.get(index).map(|token| token.kind)
    }

    fn raw_at(&self, index: usize) -> Option<&str> {
        self.tokens.get(index).map(|token| token.raw.as_str())
    }

    fn is_angle_left(&self, index: usize) -> bool {
        self.kind_at(index) == Some(TokenKind::OperatorComparison)
            && self.tokens.get(index).is_some_and(|token| token.raw == "<")
    }

    fn is_angle_right(&self, index: usize) -> bool {
        self.kind_at(index) == Some(TokenKind::OperatorComparison)
            && self.tokens.get(index).is_some_and(|token| token.raw == ">")
    }
}

fn unquote(raw: &str) -> String {
    crate::decode_string_literal(raw).unwrap_or_else(|_| raw.to_owned())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod type_ref_tests;
