//! Validate declaration regions even when recovery cannot produce a surface
//! declaration. Otherwise an unused malformed header can disappear before
//! semantic analysis, leaving an apparently valid module.
use super::{expression::split_segments, SurfaceParser};
use crate::{
    ByteRange, ByteSpan, Diagnostic, DiagnosticSeverity, SurfaceDecl, SurfaceModule,
    SurfacePattern, Token, TokenKind, TypeRef, Visibility,
};

pub(crate) fn declaration_diagnostics(tokens: &[Token], module: &SurfaceModule) -> Vec<Diagnostic> {
    debug_assert!(module
        .declarations
        .is_sorted_by_key(|declaration| declaration.span().start));
    let end = tokens
        .iter()
        .position(|token| token.kind == TokenKind::Eof)
        .unwrap_or(tokens.len());
    let parser = SurfaceParser {
        tokens,
        non_eof_token_count: end,
    };
    let starts = parser.top_level_declaration_starts();
    let mut diagnostics = Vec::new();
    parser.unexpected_statements(0, starts.first().copied().unwrap_or(end), &mut diagnostics);
    for (position, start) in starts.iter().copied().enumerate() {
        let end = starts.get(position + 1).copied().unwrap_or(end);
        parser.validate_declaration(start, end, module, &mut diagnostics);
    }
    late_imports(module, &mut diagnostics);
    let misspelled = field_name_spans(&module.declarations)
        .into_iter()
        .filter(|span| {
            let token = tokens.partition_point(|token| token.start < span.start);
            tokens[token].kind == TokenKind::IdentifierUpper
        })
        .chain(parser.lowercase_type_parameters());
    diagnostics.extend(misspelled.map(|span| error("parser.invalid-declaration-name", span)));
    parser.report_header_parts(&mut diagnostics);
    diagnostics
}

/// The names of the struct fields and of the record type fields that the
/// declarations write, also in their bodies.
fn field_name_spans(declarations: &[SurfaceDecl]) -> Vec<ByteSpan> {
    let mut types = crate::diagnostics::written_types(declarations);
    let mut spans = Vec::new();
    for declaration in declarations {
        if let SurfaceDecl::Struct { fields, .. } = declaration {
            spans.extend(fields.iter().map(|field| field.name_span));
        }
    }
    while let Some(type_ref) = types.pop() {
        match type_ref {
            TypeRef::Named { arguments, .. } => types.extend(arguments),
            TypeRef::Record { fields, .. } => {
                spans.extend(fields.iter().map(|field| field.name_span));
                types.extend(fields.iter().map(|field| &field.type_ref));
            }
            TypeRef::Tuple { elements, .. } => types.extend(elements),
            TypeRef::Function {
                parameter, result, ..
            } => types.extend([parameter.as_ref(), result.as_ref()]),
            TypeRef::RequirementMerge { operands, .. } => types.extend(operands),
            TypeRef::Hole { .. } => {}
        }
    }
    spans.sort_by_key(|span| span.start);
    spans
}

/// Imports stand above every declaration of the module (spec 6.5).
fn late_imports(module: &SurfaceModule, diagnostics: &mut Vec<Diagnostic>) {
    let first = module
        .declarations
        .iter()
        .map(SurfaceDecl::span)
        .chain(module.foreign_modules.iter().map(|foreign| foreign.span))
        .map(|span| span.start)
        .min();
    for import in &module.imports {
        if first.is_some_and(|first| first < import.span.start) {
            diagnostics.push(error("parser.import-after-declaration", import.span));
        }
    }
}

impl SurfaceParser<'_> {
    /// The names in the `<...>` after a declared name, or after `operator`,
    /// `impl` or `instance`, that start with a lowercase letter.
    fn lowercase_type_parameters(&self) -> Vec<ByteSpan> {
        let end = self.non_eof_token_count;
        let mut spans = Vec::new();
        for keyword in 0..end {
            let open = match self.raw_at(keyword) {
                Some("fn" | "type" | "alias" | "newtype" | "struct" | "trait") => self
                    .next_significant_token(keyword + 1, end)
                    .filter(|name| self.identifier_name_at(*name).is_some())
                    .map(|name| name + 1),
                Some("operator" | "impl" | "instance") => Some(keyword + 1),
                _ => None,
            };
            let Some(open) = open.filter(|open| self.raw_at(*open) == Some("<")) else {
                continue;
            };
            let mut starts_parameter = true;
            let mut depth = 1usize;
            let mut cursor = open + 1;
            while let Some(index) = self.next_significant_token(cursor, end) {
                match self.raw_at(index) {
                    Some("<") => depth += 1,
                    Some(">") => depth -= 1,
                    Some(",") => starts_parameter = depth == 1,
                    _ if self.identifier_name_at(index).is_none()
                        && self.raw_at(index) != Some("_") =>
                    {
                        break;
                    }
                    _ => {
                        if starts_parameter
                            && self.kind_at(index) == Some(TokenKind::IdentifierLower)
                        {
                            spans.extend(self.byte_span(index));
                        }
                        starts_parameter = false;
                    }
                }
                if depth == 0 {
                    break;
                }
                cursor = index + 1;
            }
        }
        spans
    }

    fn validate_declaration(
        &self,
        start: usize,
        end: usize,
        module: &SurfaceModule,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let prefix = match crate::declaration::declaration_prefix(self.tokens, start, end) {
            Ok(prefix) => prefix,
            Err(span) => {
                diagnostics.push(error("parser.invalid-declaration-modifiers", span));
                return;
            }
        };
        let keyword = prefix.keyword;
        if self.kind_at(keyword) == Some(TokenKind::KeywordRec) {
            self.validate_rec_group(start, keyword, end, module, diagnostics);
            return;
        }
        // The parser adds the declarations in the order of the source.
        let origin = self.tokens[start].start;
        let declaration = module
            .declarations
            .get(
                module
                    .declarations
                    .partition_point(|declaration| declaration.span().start < origin),
            )
            .filter(|declaration| declaration.span().start == origin);
        if let Some(deprecation) = prefix.deprecation.as_ref().filter(|_| {
            matches!(
                declaration,
                Some(SurfaceDecl::Let { pattern, .. })
                    if !matches!(pattern, SurfacePattern::Name { .. })
            )
        }) {
            diagnostics.push(error(
                "parser.invalid-declaration-modifiers",
                deprecation.origin,
            ));
        }
        let callable = matches!(
            self.kind_at(keyword),
            Some(TokenKind::KeywordLet | TokenKind::KeywordFn | TokenKind::KeywordEffect)
        ) || self.raw_at(keyword) == Some("operator");
        let equals = self.find_top_level_token(keyword, end, TokenKind::OperatorEquals);
        let header_end = equals.unwrap_or(end);
        let reported = diagnostics.len();

        if let Some(SurfaceDecl::Fn { parameters, .. } | SurfaceDecl::EffectFn { parameters, .. }) =
            declaration
        {
            for parameter in parameters {
                let token = self
                    .tokens
                    .binary_search_by_key(&parameter.name_span.start, |token| token.start)
                    .ok()
                    .map(|index| &self.tokens[index]);
                if token.is_some_and(|token| {
                    token.kind != TokenKind::IdentifierLower || is_reserved(&token.raw)
                }) {
                    diagnostics.push(error(
                        "parser.invalid-declaration-name",
                        parameter.name_span,
                    ));
                }
            }
        }

        if callable && self.kind_at(keyword) != Some(TokenKind::KeywordLet) {
            if let Some(open) = self.block_body_without_equals(start, end, |parser, start, end| {
                parser.parse_top_level_declaration(start, end).is_some()
            }) {
                diagnostics.push(self.body_equals_error(open));
                return;
            }
        }

        if self.kind_at(keyword) == Some(TokenKind::KeywordLet) {
            if let Some(SurfaceDecl::Let {
                visibility,
                pattern,
                type_ref,
                ..
            }) = declaration
            {
                validate_pattern(pattern, diagnostics);
                if equals.is_none() {
                    if let Some(span) = self.declaration_span(start, end) {
                        diagnostics.push(error("parser.incomplete-declaration", span));
                    }
                } else if *visibility == Visibility::Public && type_ref.is_none() {
                    diagnostics.push(error(
                        "parser.public-let-annotation-required",
                        pattern.span(),
                    ));
                }
            } else if let Some(colon) =
                self.find_top_level_token(keyword + 1, header_end, TokenKind::PunctuationColon)
            {
                let span = self
                    .declaration_span(colon, header_end)
                    .or_else(|| self.byte_span(colon))
                    .expect("let type annotation");
                diagnostics.push(error("parser.invalid-type-declaration", span));
            }
        } else {
            let name_keyword = if self.kind_at(keyword) == Some(TokenKind::KeywordEffect) {
                self.next_significant_token(keyword + 1, header_end)
                    .filter(|index| self.kind_at(*index) == Some(TokenKind::KeywordFn))
            } else if matches!(
                self.raw_at(keyword),
                Some("fn" | "type" | "alias" | "newtype" | "struct" | "trait")
            ) {
                Some(keyword)
            } else {
                None
            };
            if let Some(name_keyword) = name_keyword {
                let name_index = self.next_significant_token(name_keyword + 1, header_end);
                let expected = if self.kind_at(name_keyword) == Some(TokenKind::KeywordFn) {
                    TokenKind::IdentifierLower
                } else {
                    TokenKind::IdentifierUpper
                };
                if let Some(name_index) = name_index {
                    if self.kind_at(name_index) != Some(expected)
                        || self.raw_at(name_index).is_some_and(is_reserved)
                    {
                        let mut span = self.byte_span(name_index).expect("name token");
                        // Include adjacent recovery tokens in the name range.
                        let mut next = name_index + 1;
                        while next < header_end
                            && self.tokens[next].start == span.end
                            && matches!(
                                self.tokens[next].kind,
                                TokenKind::IdentifierLower | TokenKind::IdentifierUpper
                            )
                        {
                            span.end = self.tokens[next].end;
                            next += 1;
                        }
                        diagnostics.push(error("parser.invalid-declaration-name", span));
                    } else if self.kind_at(keyword) == Some(TokenKind::KeywordFn)
                        && !matches!(declaration, Some(SurfaceDecl::Fn { .. }))
                    {
                        let message_key = if equals.is_none()
                            && self.parse_trait_method(keyword, end).is_some()
                        {
                            "parser.function-body-required"
                        } else {
                            "parser.function-annotations-required"
                        };
                        diagnostics.push(error(
                            message_key,
                            self.declaration_span(keyword, header_end)
                                .expect("function header"),
                        ));
                    } else if self.kind_at(keyword) == Some(TokenKind::KeywordEffect)
                        && !matches!(declaration, Some(SurfaceDecl::EffectFn { .. }))
                    {
                        diagnostics.push(error(
                            "parser.invalid-effect-function-header",
                            self.declaration_span(keyword, header_end)
                                .expect("effect function header"),
                        ));
                    } else if self.raw_at(keyword) == Some("trait")
                        && !matches!(declaration, Some(SurfaceDecl::Trait { .. }))
                    {
                        diagnostics.push(error(
                            "parser.invalid-declaration-header",
                            self.declaration_span(keyword, header_end)
                                .expect("trait header"),
                        ));
                    }
                } else {
                    diagnostics.push(error(
                        "parser.invalid-declaration-name",
                        self.byte_span(name_keyword).expect("declaration keyword"),
                    ));
                }
            } else if self.raw_at(keyword) == Some("operator")
                && !matches!(declaration, Some(SurfaceDecl::Operator { .. }))
            {
                diagnostics.push(error(
                    self.custom_operator_error(keyword, header_end),
                    self.declaration_span(keyword, header_end)
                        .expect("operator header"),
                ));
            } else if matches!(self.raw_at(keyword), Some("impl" | "instance"))
                && declaration.is_none()
            {
                diagnostics.push(error(
                    "parser.invalid-declaration-header",
                    self.declaration_span(keyword, header_end)
                        .expect("impl or instance header"),
                ));
            }
        }

        if callable {
            if let Some(equals) = equals {
                // Reuse the block-expression boundary parser: a completed RHS
                // followed by a newline or semicolon ends the declaration,
                // while incomplete expressions and operator continuations stay
                // inside it. The later segments are forbidden module statements.
                for (start, end) in split_segments(self.tokens, equals + 1, end)
                    .into_iter()
                    .skip(1)
                {
                    self.unexpected_statement(start, end, diagnostics);
                }
            }
            let message_key = match declaration {
                None => Some("parser.incomplete-declaration"),
                Some(
                    SurfaceDecl::Fn { body: None, .. } | SurfaceDecl::EffectFn { body: None, .. },
                ) if equals.is_none() => Some("parser.function-body-required"),
                _ => None,
            };
            if let Some(message_key) = message_key.filter(|_| diagnostics.len() == reported) {
                if let Some(span) = self.declaration_span(start, end) {
                    diagnostics.push(error(message_key, span));
                }
            }
        } else if let Some(import) = module
            .imports
            .iter()
            .find(|import| import.span.start == self.tokens[start].start)
        {
            self.validate_import(start, end, diagnostics);
            let tail = self
                .tokens
                .partition_point(|token| token.end <= import.span.end);
            self.unexpected_statements(tail, end, diagnostics);
        } else if let Some(foreign) = module
            .foreign_modules
            .iter()
            .find(|foreign| foreign.span.start == self.tokens[start].start)
        {
            if let Some(open) = self
                .find_significant_token(start, end, |kind| kind == TokenKind::PunctuationBraceLeft)
            {
                if let Some(close) = self.find_matching_brace(open, end) {
                    self.validate_foreign_members(open + 1, close, diagnostics);
                }
            }
            if foreign.language != "typescript" {
                if let Some(language) = self
                    .next_significant_token(keyword + 1, end)
                    .and_then(|language| self.byte_span(language))
                {
                    diagnostics.push(error("parser.unknown-foreign-language", language));
                }
            }
            let tail = self
                .tokens
                .partition_point(|token| token.end <= foreign.span.end);
            self.unexpected_statements(tail, end, diagnostics);
        } else if let Some(message_key) = match self.raw_at(keyword) {
            Some("import") => Some("parser.invalid-import-declaration"),
            Some("foreign") => Some("parser.invalid-foreign-declaration"),
            _ => None,
        } {
            if let Some(span) = self.declaration_span(start, end) {
                diagnostics.push(error(message_key, span));
            }
        } else if matches!(
            self.raw_at(keyword),
            Some("struct" | "trait" | "impl" | "instance")
        ) {
            // A header can itself contain record types. Start after the
            // parsed target/arguments and constraints, not at their first brace.
            let head_end = match declaration {
                Some(SurfaceDecl::Instance {
                    trait_name_span,
                    arguments,
                    constraints,
                    ..
                }) => arguments
                    .iter()
                    .filter_map(|argument| self.type_ref_span(argument).map(|span| span.end))
                    .chain(constraints.iter().map(|constraint| constraint.span.end))
                    .fold(trait_name_span.end, usize::max),
                Some(SurfaceDecl::Impl {
                    target,
                    constraints,
                    ..
                }) => constraints
                    .iter()
                    .map(|constraint| constraint.span.end)
                    .fold(
                        self.type_ref_span(target).expect("type origin").end,
                        usize::max,
                    ),
                Some(SurfaceDecl::Trait {
                    name_span,
                    constraints,
                    ..
                }) => constraints
                    .iter()
                    .map(|constraint| constraint.span.end)
                    .fold(name_span.end, usize::max),
                _ => self.tokens[keyword].end,
            };
            let body_start = self.tokens.partition_point(|token| token.end <= head_end);
            if let Some(open) = self.find_significant_token(body_start, end, |kind| {
                kind == TokenKind::PunctuationBraceLeft
            }) {
                if let Some(close) = self.find_matching_brace(open, end) {
                    if self.raw_at(keyword) != Some("struct") {
                        let first = self
                            .method_ranges(open, close + 1)
                            .first()
                            .map_or(close, |(first, _)| *first);
                        self.unexpected_members(open + 1, first, diagnostics);
                    }
                    if matches!(self.raw_at(keyword), Some("trait" | "instance")) {
                        let methods = if self.raw_at(keyword) == Some("trait") {
                            self.trait_method_ranges(open, close + 1)
                        } else {
                            self.method_ranges(open, close + 1)
                        };
                        for (method, method_end) in methods {
                            match crate::declaration::declaration_prefix_in(
                                self.tokens,
                                method,
                                method_end,
                                crate::declaration::DeclarationContext::Member,
                            ) {
                                Err(span) => {
                                    diagnostics
                                        .push(error("parser.invalid-declaration-modifiers", span));
                                    continue;
                                }
                                Ok(prefix)
                                    if self.raw_at(keyword) == Some("instance")
                                        && prefix.deprecation.is_some() =>
                                {
                                    diagnostics.push(error(
                                        "parser.invalid-declaration-modifiers",
                                        prefix.deprecation.unwrap().origin,
                                    ));
                                    continue;
                                }
                                _ => {}
                            }
                            let equals = self.find_top_level_token(
                                method,
                                method_end,
                                TokenKind::OperatorEquals,
                            );
                            let header_end = equals.unwrap_or(method_end);
                            if self.raw_at(keyword) == Some("instance") {
                                if let Some(open) = self.block_body_without_equals(
                                    method,
                                    method_end,
                                    |parser, start, end| {
                                        crate::declaration::declaration_prefix_in(
                                            parser.tokens,
                                            start,
                                            end,
                                            crate::declaration::DeclarationContext::Member,
                                        )
                                        .ok()
                                        .and_then(|prefix| {
                                            parser.parse_fn_decl(
                                                Visibility::Private,
                                                start,
                                                prefix.keyword,
                                                end,
                                            )
                                        })
                                        .is_some()
                                    },
                                ) {
                                    diagnostics.push(self.body_equals_error(open));
                                    continue;
                                }
                                self.unexpected_after_body(method, method_end, diagnostics);
                            }
                            if self.parse_trait_method(method, header_end).is_none() {
                                diagnostics.push(error(
                                    "parser.function-annotations-required",
                                    self.declaration_span(method, header_end)
                                        .expect("method header"),
                                ));
                            } else if self.raw_at(keyword) == Some("trait") && equals.is_some() {
                                diagnostics.push(error(
                                    "parser.trait-method-body-forbidden",
                                    self.declaration_span(method, method_end)
                                        .expect("trait method"),
                                ));
                            }
                        }
                    } else if self.raw_at(keyword) == Some("impl") {
                        for (member, member_end) in self.method_ranges(open, close + 1) {
                            if let Some(open) = self.block_body_without_equals(
                                member,
                                member_end,
                                |parser, start, end| parser.parse_impl_member(start, end).is_some(),
                            ) {
                                diagnostics.push(self.body_equals_error(open));
                                continue;
                            }
                            self.unexpected_after_body(member, member_end, diagnostics);
                            match crate::declaration::declaration_prefix_in(
                                self.tokens,
                                member,
                                member_end,
                                crate::declaration::DeclarationContext::Member,
                            ) {
                                Err(span) => diagnostics
                                    .push(error("parser.invalid-declaration-modifiers", span)),
                                // A method whose signature does not parse, such
                                // as one with an unannotated self, is reported
                                // here rather than dropped from the impl.
                                Ok(prefix)
                                    if self.kind_at(prefix.keyword)
                                        == Some(TokenKind::KeywordFn)
                                        && self.parse_impl_member(member, member_end).is_none() =>
                                {
                                    let header_end = self
                                        .find_top_level_token(
                                            member,
                                            member_end,
                                            TokenKind::OperatorEquals,
                                        )
                                        .unwrap_or(member_end);
                                    diagnostics.push(error(
                                        "parser.function-annotations-required",
                                        self.declaration_span(member, header_end)
                                            .expect("method header"),
                                    ));
                                }
                                Ok(prefix)
                                    if self.raw_at(prefix.keyword) == Some("operator")
                                        && self.parse_impl_member(member, member_end).is_none() =>
                                {
                                    diagnostics
                                        .push(self.impl_operator_error(prefix.keyword, member_end));
                                }
                                Ok(_) => {}
                            }
                        }
                    }
                    self.unexpected_statements(close + 1, end, diagnostics);
                }
            } else if declaration.is_some() && self.raw_at(keyword) != Some("struct") {
                if let Some(span) = self.declaration_span(start, end) {
                    diagnostics.push(error("parser.declaration-body-required", span));
                }
            }
            if self.raw_at(keyword) == Some("struct")
                && declaration.is_none()
                && diagnostics.len() == reported
            {
                diagnostics.extend(self.struct_error(start, keyword, end));
            }
        } else if matches!(self.raw_at(keyword), Some("alias" | "newtype")) {
            if let Some(equals) = equals {
                if let Some((_, after_type)) = self.parse_type_ref(equals + 1, end) {
                    let mut rest = after_type;
                    // Code on the line of the type is part of a broken type. On
                    // a line of its own it is a statement.
                    let continues_type =
                        self.next_significant_token(after_type, end)
                            .is_some_and(|next| {
                                self.kind_at(next) != Some(TokenKind::PunctuationSemicolon)
                                    && !self.is_declaration_boundary(next)
                            });
                    if continues_type {
                        rest = split_segments(self.tokens, after_type, end)
                            .first()
                            .map_or(end, |(_, segment_end)| *segment_end);
                        let target = self.next_significant_token(equals + 1, end);
                        if let Some(span) =
                            target.and_then(|target| self.declaration_span(target, rest))
                        {
                            diagnostics.push(error("parser.invalid-type", span));
                        }
                    }
                    self.unexpected_statements(rest, end, diagnostics);
                }
            }
            if declaration.is_none() && diagnostics.len() == reported {
                let target = equals.and_then(|equals| self.next_significant_token(equals + 1, end));
                let (message_key, span) = match target {
                    Some(target) => ("parser.invalid-type", self.declaration_span(target, end)),
                    None => (
                        "parser.type-target-required",
                        self.declaration_span(start, end),
                    ),
                };
                if let Some(span) = span {
                    diagnostics.push(error(message_key, span));
                }
            }
        } else if self.raw_at(keyword) == Some("type") && equals.is_none() {
            if diagnostics.len() == reported {
                if let Some(span) = self.declaration_span(start, end) {
                    diagnostics.push(error("parser.type-variants-required", span));
                }
            }
        } else if self.raw_at(keyword) == Some("type") {
            // ADT payloads can contain multiline types. Ask the declaration
            // parser whether each complete delimiter-free line forms a type,
            // and keep a following variant pipe inside the same declaration.
            let mut depth = 0usize;
            for index in keyword..end {
                match self.tokens[index].kind {
                    TokenKind::PunctuationBraceLeft
                    | TokenKind::PunctuationParenLeft
                    | TokenKind::PunctuationSquareLeft
                    | TokenKind::PunctuationListLeft => depth += 1,
                    TokenKind::PunctuationBraceRight
                    | TokenKind::PunctuationParenRight
                    | TokenKind::PunctuationSquareRight => depth = depth.saturating_sub(1),
                    TokenKind::TriviaNewline | TokenKind::PunctuationSemicolon if depth == 0 => {
                        let next = self.next_significant_token(index + 1, end);
                        if self.tokens[index].kind == TokenKind::TriviaNewline
                            && next.is_some_and(|next| self.raw_at(next) == Some("|"))
                        {
                            continue;
                        }
                        if self.parse_top_level_declaration(start, index).is_some() {
                            self.unexpected_statements(index + 1, end, diagnostics);
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Why a `struct` with a valid name does not parse.
    fn struct_error(&self, start: usize, keyword: usize, end: usize) -> Option<Diagnostic> {
        let body = self
            .find_significant_token(keyword, end, |kind| kind == TokenKind::PunctuationBraceLeft)
            .and_then(|open| Some((open + 1, self.find_matching_brace(open, end)?)));
        let Some((mut cursor, close)) = body else {
            let span = self.declaration_span(start, end)?;
            return Some(error("parser.struct-fields-required", span));
        };
        while let Some(name) = self.next_significant_token(cursor, close) {
            let field = self
                .next_significant_token(name + 1, close)
                .filter(|_| self.starts_struct_field(name, close))
                .and_then(|colon| self.parse_type_ref(colon + 1, close));
            let Some((_, after_type)) = field else {
                return Some(error("parser.invalid-struct-field", self.byte_span(name)?));
            };
            let Some(separator) = self.next_significant_token(after_type, close) else {
                break;
            };
            if self.kind_at(separator) != Some(TokenKind::PunctuationComma) {
                if self.starts_struct_field(separator, close) {
                    let span = self.byte_span(separator)?;
                    return Some(error("parser.struct-field-separator", span));
                }
                // The type goes on in a way that no type does. It ends where
                // the next field starts.
                let type_end = (separator..close)
                    .find(|comma| {
                        self.kind_at(*comma) == Some(TokenKind::PunctuationComma)
                            && self
                                .next_significant_token(comma + 1, close)
                                .is_some_and(|next| self.starts_struct_field(next, close))
                    })
                    .unwrap_or(close);
                let colon = self.next_significant_token(name + 1, close)?;
                let type_start = self.next_significant_token(colon + 1, close)?;
                let span = self.declaration_span(type_start, type_end)?;
                return Some(error("parser.invalid-type", span));
            }
            cursor = separator + 1;
        }
        let span = self.declaration_span(start, end)?;
        Some(error("parser.invalid-type-declaration", span))
    }

    /// Whether `name` starts a field, as in `name: Type`.
    fn starts_struct_field(&self, name: usize, end: usize) -> bool {
        self.identifier_name_at(name).is_some()
            && self
                .next_significant_token(name + 1, end)
                .is_some_and(|colon| self.kind_at(colon) == Some(TokenKind::PunctuationColon))
    }

    /// Why a top-level `operator` does not parse. The lexer reads `//` as a
    /// comment and `->` as an arrow, so neither reaches the check of the
    /// symbol.
    fn custom_operator_error(&self, keyword: usize, header_end: usize) -> &'static str {
        let symbol = (keyword + 1..header_end).find(|index| {
            !matches!(self.kind_at(*index), Some(TokenKind::TriviaSpace))
                && !matches!(self.raw_at(*index), Some("infixl" | "infixr" | "infix"))
                && self.kind_at(*index) != Some(TokenKind::LiteralInteger)
        });
        let Some(symbol) = symbol else {
            return "parser.custom-operator-signature-required";
        };
        if self.kind_at(symbol) == Some(TokenKind::OperatorArrow) {
            return "operator.reserved-spelling";
        }
        let after = self
            .operator_spelling(symbol)
            .map_or(symbol, |(_, after)| after);
        if self.kind_at(after) == Some(TokenKind::TriviaComment) {
            "operator.invalid-spelling"
        } else {
            "parser.custom-operator-signature-required"
        }
    }

    /// Why an `operator` in an `impl` does not parse. The impl target gives
    /// `self` its type, so `self: Box` is the mistake to point at; any other
    /// one is reported for the whole header.
    fn impl_operator_error(&self, keyword: usize, end: usize) -> Diagnostic {
        let header_end = self
            .find_top_level_token(keyword, end, TokenKind::OperatorEquals)
            .unwrap_or(end);
        let annotated_self = self
            .next_significant_token(keyword + 1, header_end)
            .and_then(|spelling| self.operator_spelling(spelling))
            .and_then(|(_, after)| self.next_significant_token(after, header_end))
            .filter(|index| self.raw_at(*index) == Some("self"))
            .and_then(|index| {
                let colon = self.next_significant_token(index + 1, header_end)?;
                (self.kind_at(colon) == Some(TokenKind::PunctuationColon)).then_some(())?;
                let arrow = self
                    .find_top_level_token(colon, header_end, TokenKind::OperatorArrow)
                    .unwrap_or(header_end);
                self.declaration_span(index, arrow)
            });
        match annotated_self {
            Some(span) => error("parser.operator-self-annotation", span),
            None => error(
                "parser.operator-signature-required",
                self.declaration_span(keyword, header_end)
                    .expect("operator header"),
            ),
        }
    }

    fn validate_foreign_members(
        &self,
        start: usize,
        end: usize,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let starts = self.declaration_member_starts(
            start,
            end,
            crate::declaration::DeclarationContext::Foreign,
        );
        self.unexpected_members(start, starts.first().copied().unwrap_or(end), diagnostics);
        for (position, member_start) in starts.iter().copied().enumerate() {
            let member_end = starts.get(position + 1).copied().unwrap_or(end);
            let prefix = match crate::declaration::declaration_prefix_in(
                self.tokens,
                member_start,
                member_end,
                crate::declaration::DeclarationContext::Foreign,
            ) {
                Ok(prefix) => prefix,
                Err(span) => {
                    diagnostics.push(error("parser.invalid-declaration-modifiers", span));
                    continue;
                }
            };
            let member = self.parse_foreign_member(member_start, member_end);
            if member.is_none() {
                if let Some(deprecation) = prefix.deprecation {
                    diagnostics.push(error(
                        "parser.invalid-declaration-modifiers",
                        deprecation.origin,
                    ));
                } else if let Some(rest) = self.code_after_foreign_member(member_start, member_end)
                {
                    self.unexpected_members(rest, member_end, diagnostics);
                } else {
                    let span = self
                        .declaration_span(member_start, member_end)
                        .or_else(|| self.byte_span(member_start))
                        .expect("foreign member");
                    diagnostics.push(error("parser.invalid-foreign-member", span));
                }
            }
            if let Some(member) = &member {
                self.validate_foreign_names(member, diagnostics);
            }
            if matches!(member, Some(crate::SurfaceForeignMember::Namespace { .. })) {
                if let Some(open) =
                    self.find_significant_token(prefix.keyword, member_end, |kind| {
                        kind == TokenKind::PunctuationBraceLeft
                    })
                {
                    if let Some(close) = self.find_matching_brace(open, member_end) {
                        self.validate_foreign_members(open + 1, close, diagnostics);
                    }
                }
            }
        }
    }

    /// `opaque type` takes an `upper-name` of Appendix A, and every other name
    /// is a `lower-name`.
    fn validate_foreign_names(
        &self,
        member: &crate::SurfaceForeignMember,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        use crate::SurfaceForeignMember as Member;
        let (name, parameters) = match member {
            Member::OpaqueType { name_span, .. } => {
                if self.kind_starting_at(*name_span) != Some(TokenKind::IdentifierUpper) {
                    diagnostics.push(error("parser.invalid-declaration-name", *name_span));
                }
                return;
            }
            Member::Function {
                name_span,
                parameters,
                ..
            } => (name_span, parameters.as_slice()),
            Member::Value { name_span, .. } | Member::Namespace { name_span, .. } => {
                (name_span, [].as_slice())
            }
        };
        for span in std::iter::once(name).chain(parameters.iter().map(|p| &p.name_span)) {
            if self.kind_starting_at(*span) != Some(TokenKind::IdentifierLower) {
                diagnostics.push(error("parser.invalid-declaration-name", *span));
            }
        }
    }

    fn kind_starting_at(&self, span: ByteSpan) -> Option<TokenKind> {
        let index = self
            .tokens
            .binary_search_by_key(&span.start, |token| token.start)
            .ok()?;
        self.kind_at(index)
    }

    /// Checks everything between `import` and `from` against `import-items` of
    /// Appendix A. Parsing keeps only the names it finds there.
    fn validate_import(&self, start: usize, end: usize, diagnostics: &mut Vec<Diagnostic>) {
        let Some(import_index) = (start..end).find(|index| self.raw_at(*index) == Some("import"))
        else {
            return;
        };
        let Some((from_index, _)) = self.find_import_from(import_index + 1, end) else {
            return;
        };
        let next = |index: usize| self.next_significant_token(index + 1, from_index);
        let invalid = |first: usize, last: usize| {
            let span = ByteSpan {
                start: self.tokens[first].start,
                end: self.tokens[last].end,
            };
            error("parser.invalid-import-declaration", span)
        };
        let Some(clause) = next(import_index) else {
            diagnostics.push(invalid(import_index, from_index));
            return;
        };
        if self.raw_at(clause) == Some("*") {
            match next(clause) {
                Some(as_index) if self.raw_at(as_index) == Some("as") => {
                    self.validate_import_alias(as_index, from_index, true, diagnostics);
                }
                Some(other) => diagnostics.push(invalid(other, other)),
                None => diagnostics.push(invalid(clause, clause)),
            }
            return;
        }
        let close = (self.kind_at(clause) == Some(TokenKind::PunctuationBraceLeft))
            .then(|| self.find_matching_brace(clause, from_index))
            .flatten();
        let Some(close) = close else {
            diagnostics.push(invalid(clause, clause));
            return;
        };
        let mut cursor = clause + 1;
        while let Some(item) = self.next_significant_token(cursor, close) {
            // Without a symbol, `operator` is the name of a value.
            let after_symbol = (self.raw_at(item) == Some("operator"))
                .then(|| self.next_significant_token(item + 1, close))
                .flatten()
                .and_then(|symbol| self.operator_spelling(symbol))
                .map(|(_, after)| after);
            let after_name =
                after_symbol.or_else(|| self.identifier_name_at(item).map(|_| item + 1));
            let Some(after_name) = after_name else {
                diagnostics.push(invalid(item, item));
                return;
            };
            let mut separator = self.next_significant_token(after_name, close);
            if let Some(as_index) = separator
                .filter(|index| self.raw_at(*index) == Some("as") && after_symbol.is_none())
            {
                let after_alias = self.validate_import_alias(as_index, close, false, diagnostics);
                separator = self.next_significant_token(after_alias, close);
            }
            match separator {
                None => break,
                Some(comma) if self.kind_at(comma) == Some(TokenKind::PunctuationComma) => {
                    cursor = comma + 1;
                }
                Some(as_index) if after_symbol.is_some() && self.raw_at(as_index) == Some("as") => {
                    let last = self
                        .next_significant_token(as_index + 1, close)
                        .and_then(|operator| self.operator_spelling(operator))
                        .map_or(as_index, |(_, after)| after - 1);
                    let span = ByteSpan {
                        start: self.tokens[as_index].start,
                        end: self.tokens[last].end,
                    };
                    diagnostics.push(error("parser.operator-import-alias", span));
                    return;
                }
                Some(other) => {
                    diagnostics.push(invalid(other, other));
                    return;
                }
            }
        }
        if let Some(extra) = next(close) {
            diagnostics.push(invalid(extra, extra));
        }
    }

    /// Checks the one name after `as`, and returns the index after the alias.
    fn validate_import_alias(
        &self,
        as_index: usize,
        end: usize,
        namespace: bool,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> usize {
        let mut alias_tokens = Vec::new();
        let mut cursor = as_index + 1;
        while let Some(index) = self.next_significant_token(cursor, end) {
            if !namespace && self.kind_at(index) == Some(TokenKind::PunctuationComma) {
                break;
            }
            alias_tokens.push(index);
            cursor = index + 1;
        }
        let valid = alias_tokens.len() == 1 && {
            let token = &self.tokens[alias_tokens[0]];
            let kind = token.kind == TokenKind::IdentifierLower
                || (!namespace && token.kind == TokenKind::IdentifierUpper);
            kind && !is_reserved(&token.raw)
        };
        if !valid {
            let first = alias_tokens.first().copied().unwrap_or(as_index);
            let last = alias_tokens.last().copied().unwrap_or(as_index);
            let span = ByteSpan {
                start: self.tokens[first].start,
                end: self.tokens[last].end,
            };
            diagnostics.push(error("parser.invalid-declaration-name", span));
        }
        cursor
    }

    /// The `{` of a block body written without the `=` before it, as in
    /// `fn twice x: Int -> Int { x + x }`. The block must be the last thing in
    /// the declaration, and the declaration must parse once `=` is put before
    /// it. A record type, as in `-> { x: Int }`, comes where a type is still
    /// to come, so it is never taken for a body.
    fn block_body_without_equals(
        &self,
        start: usize,
        end: usize,
        parses: impl Fn(&SurfaceParser<'_>, usize, usize) -> bool,
    ) -> Option<usize> {
        if self
            .find_top_level_token(start, end, TokenKind::OperatorEquals)
            .is_some()
        {
            return None;
        }
        let end = self.trim_trailing_semicolons(start, end);
        let close = self
            .previous_significant_token(end)
            .filter(|close| *close >= start)?;
        // The last block outside any bracket, which must close the declaration.
        let mut open = None;
        let mut cursor = start;
        while let Some(candidate) =
            self.find_top_level_token(cursor, close + 1, TokenKind::PunctuationBraceLeft)
        {
            open = Some(candidate);
            cursor = self.find_matching_brace(candidate, end)? + 1;
        }
        let open = open.filter(|open| self.find_matching_brace(*open, end) == Some(close))?;
        // After these a type is still to come, so the block is a record type,
        // as in `with { console: Console }`.
        let expects_type = self.previous_significant_token(open).is_some_and(|before| {
            matches!(
                self.kind_at(before),
                Some(
                    TokenKind::OperatorArrow
                        | TokenKind::PunctuationColon
                        | TokenKind::PunctuationComma
                        | TokenKind::KeywordWith
                        | TokenKind::KeywordFails
                )
            ) || matches!(self.raw_at(before), Some("where" | "<"))
        });
        if expects_type {
            return None;
        }
        // Copy only the declaration, so that the time grows with its length
        // and not with the file.
        let at = self.tokens[open].start;
        let mut tokens = Vec::with_capacity(end - start + 2);
        tokens.extend_from_slice(&self.tokens[start..open]);
        tokens.push(Token {
            kind: TokenKind::OperatorEquals,
            start: at,
            end: at,
            raw: "=".to_owned(),
        });
        tokens.extend_from_slice(&self.tokens[open..end]);
        let length = tokens.len();
        let eof_at = self.tokens[end - 1].end;
        tokens.push(Token {
            kind: TokenKind::Eof,
            start: eof_at,
            end: eof_at,
            raw: String::new(),
        });
        let parser = SurfaceParser {
            tokens: &tokens,
            non_eof_token_count: length,
        };
        parses(&parser, 0, length).then_some(open)
    }

    fn body_equals_error(&self, open: usize) -> Diagnostic {
        error(
            "parser.body-equals-required",
            self.byte_span(open).expect("block body"),
        )
    }

    /// `rec { fn ...; effect fn ... }` takes no modifiers and holds only
    /// function declarations, each checked as a module function.
    fn validate_rec_group(
        &self,
        start: usize,
        keyword: usize,
        end: usize,
        module: &SurfaceModule,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        if keyword != start {
            if let Some(span) = self.declaration_span(start, keyword) {
                diagnostics.push(error("parser.invalid-declaration-modifiers", span));
            }
        }
        let group = self
            .next_significant_token(keyword + 1, end)
            .filter(|open| self.kind_at(*open) == Some(TokenKind::PunctuationBraceLeft))
            .and_then(|open| Some((open, self.find_matching_brace(open, end)?)));
        let Some((open, close)) = group else {
            self.unexpected_statement(keyword, end, diagnostics);
            return;
        };
        let members = split_segments(self.tokens, open + 1, close);
        if members.is_empty() {
            self.unexpected_statement(keyword, close + 1, diagnostics);
        }
        for (member_start, member_end) in members {
            let Some(first) = self.next_significant_token(member_start, member_end) else {
                continue;
            };
            let function = match self.kind_at(first) {
                Some(TokenKind::KeywordFn) => true,
                Some(TokenKind::KeywordEffect) => self
                    .next_significant_token(first + 1, member_end)
                    .is_some_and(|next| self.kind_at(next) == Some(TokenKind::KeywordFn)),
                _ => false,
            };
            let modifier = matches!(self.raw_at(first), Some("pub" | "deprecated"));
            if modifier {
                diagnostics.extend(
                    self.byte_span(first)
                        .map(|span| error("parser.rec-member-modifier", span)),
                );
            } else if function {
                self.validate_declaration(first, member_end, module, diagnostics);
            } else {
                self.unexpected_statement(first, member_end, diagnostics);
            }
        }
        self.unexpected_statements(close + 1, end, diagnostics);
    }

    /// Where the code after a complete member starts, when what comes before a
    /// line end, a `;`, or the end of a namespace body forms a member.
    fn code_after_foreign_member(&self, start: usize, end: usize) -> Option<usize> {
        (start..end)
            .filter(|index| {
                matches!(
                    self.kind_at(*index),
                    Some(
                        TokenKind::TriviaNewline
                            | TokenKind::PunctuationSemicolon
                            | TokenKind::PunctuationBraceRight
                    )
                )
            })
            .map(|index| index + 1)
            .find(|after| self.parse_foreign_member(start, *after).is_some())
    }

    /// Code in a body that no member claims, so that it would otherwise
    /// disappear.
    fn unexpected_members(&self, start: usize, end: usize, diagnostics: &mut Vec<Diagnostic>) {
        for (start, end) in split_segments(self.tokens, start, end) {
            let Some(first) = self.next_significant_token(start, end) else {
                continue;
            };
            let is_effect_fn = self.kind_at(first) == Some(TokenKind::KeywordEffect)
                && self
                    .next_significant_token(first + 1, end)
                    .is_some_and(|next| self.kind_at(next) == Some(TokenKind::KeywordFn));
            let message_key = if is_effect_fn {
                "parser.effect-fn-member"
            } else {
                "parser.unexpected-member"
            };
            if let Some(span) = self.declaration_span(first, end) {
                diagnostics.push(error(message_key, span));
            }
        }
    }

    /// Code after the body of a method, as a declaration at the top level
    /// reports it.
    fn unexpected_after_body(&self, start: usize, end: usize, diagnostics: &mut Vec<Diagnostic>) {
        let Some(equals) = self.find_top_level_token(start, end, TokenKind::OperatorEquals) else {
            return;
        };
        if let Some((rest, _)) = split_segments(self.tokens, equals + 1, end).get(1) {
            self.unexpected_members(*rest, end, diagnostics);
        }
    }

    fn unexpected_statements(&self, start: usize, end: usize, diagnostics: &mut Vec<Diagnostic>) {
        for (start, end) in split_segments(self.tokens, start, end) {
            self.unexpected_statement(start, end, diagnostics);
        }
    }

    fn unexpected_statement(&self, start: usize, end: usize, diagnostics: &mut Vec<Diagnostic>) {
        let Some(first) = self.next_significant_token(start, end) else {
            return;
        };
        if let Some(span) = self.declaration_span(first, end) {
            diagnostics.push(error("parser.module-expression-statement", span));
        }
    }
}

fn validate_pattern(pattern: &SurfacePattern, diagnostics: &mut Vec<Diagnostic>) {
    if matches!(pattern, SurfacePattern::Error { .. })
        || matches!(pattern, SurfacePattern::Integer { raw, .. } if crate::decode_integer_literal(raw.strip_prefix('-').unwrap_or(raw)) == Err(crate::IntegerLiteralError::InvalidSpelling))
    {
        diagnostics.push(error("parser.invalid-declaration-name", pattern.span()));
        return;
    }
    for binding in pattern.bindings() {
        if is_reserved(&binding.name) {
            diagnostics.push(error("parser.invalid-declaration-name", binding.name_span));
        }
    }
}

pub(crate) fn is_reserved(name: &str) -> bool {
    matches!(
        name,
        "do" | "effect"
            | "else"
            | "fails"
            | "False"
            | "fn"
            | "for"
            | "if"
            | "let"
            | "match"
            | "pub"
            | "rec"
            | "then"
            | "True"
            | "when"
            | "where"
            | "with"
    )
}

pub(super) fn error(message_key: &str, span: ByteSpan) -> Diagnostic {
    Diagnostic {
        id: String::new(),
        code: "SES-P0001".to_owned(),
        severity: DiagnosticSeverity::Error,
        message_key: message_key.to_owned(),
        primary: ByteRange {
            start: span.start,
            end: span.end,
        },
        related: Vec::new(),
        fixes: Vec::new(),
        type_difference: None,
        inference_conflict: None,
    }
}
