use crate::lexer::lex;
use crate::line_continuation::{ends_after_operator, starts_with_operator};
use crate::token::{Token, TokenKind, TokenStream};
use serde::Serialize;

mod adt;
mod complete;
mod incomplete;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CstNode {
    pub kind: String,
    pub start_token: usize,
    pub end_token: usize,
    pub children: Vec<CstNode>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CstMissing {
    pub expected: String,
    pub at_token: usize,
    pub at_byte: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CstError {
    pub code: String,
    pub start_token: usize,
    pub end_token: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CstArtifact {
    pub schema: u32,
    pub source: String,
    pub tokens: String,
    pub root: CstNode,
    pub missing: Vec<CstMissing>,
    pub errors: Vec<CstError>,
    /// Indices into `errors` produced by `record_bracket_errors`, which are
    /// kept in the CST for tooling without adding duplicate diagnostics.
    #[serde(skip)]
    pub(crate) bracket_error_indices: Vec<usize>,
}

pub fn parse_cst(source_name: impl Into<String>, source: &str) -> CstArtifact {
    parse_cst_from_tokens(lex(source_name, source))
}

pub fn parse_cst_from_tokens(stream: TokenStream) -> CstArtifact {
    let _scope = crate::resource::ParseScope::new();
    let non_eof_token_count = stream
        .tokens
        .iter()
        .position(|token| token.kind == TokenKind::Eof)
        .unwrap_or(stream.tokens.len());
    let mut parser = CstParser {
        tokens: &stream.tokens,
        non_eof_token_count,
        missing: Vec::new(),
        errors: Vec::new(),
        bracket_error_indices: Vec::new(),
    };
    let mut root = parser.parse_module();
    complete::enrich(&mut root, &stream);
    parser.record_bracket_errors(&root);
    for (index, token) in stream.tokens.iter().take(non_eof_token_count).enumerate() {
        if token.kind == TokenKind::LiteralString
            && token.raw.starts_with('"')
            && crate::diagnostics::is_unterminated(&token.raw, '"')
        {
            parser.missing.push(CstMissing {
                expected: "\"".to_owned(),
                at_token: index + 1,
                at_byte: token.end,
            });
            parser.errors.push(CstError {
                code: "SES-P0001".to_owned(),
                start_token: index,
                end_token: index + 1,
            });
        }
    }
    if let Some(span) = crate::resource::exceeded() {
        let start_token = stream
            .tokens
            .partition_point(|token| token.end <= span.start)
            .min(non_eof_token_count);
        let end_token = stream
            .tokens
            .partition_point(|token| token.start < span.end)
            .max(start_token)
            .min(non_eof_token_count);
        parser.errors.push(CstError {
            code: "SES-P0002".to_owned(),
            start_token,
            end_token,
        });
    }
    CstArtifact {
        schema: 1,
        source: stream.source,
        tokens: "tokens.json".to_owned(),
        root,
        missing: parser.missing,
        errors: parser.errors,
        bracket_error_indices: parser.bracket_error_indices,
    }
}

struct CstParser<'tokens> {
    tokens: &'tokens [Token],
    non_eof_token_count: usize,
    missing: Vec<CstMissing>,
    errors: Vec<CstError>,
    bracket_error_indices: Vec<usize>,
}

impl CstParser<'_> {
    fn parse_module(&mut self) -> CstNode {
        let mut children = Vec::new();
        let declaration_starts = self.top_level_declaration_starts();
        for (position, start) in declaration_starts.iter().enumerate() {
            let end = declaration_starts
                .get(position + 1)
                .copied()
                .unwrap_or(self.non_eof_token_count);
            children.push(self.parse_top_decl(*start, end));
        }
        CstNode::new("module", 0, self.non_eof_token_count, children)
    }

    fn top_level_declaration_starts(&self) -> Vec<usize> {
        crate::declaration::top_level_declaration_starts(self.tokens, self.non_eof_token_count)
    }

    fn parse_top_decl(&mut self, start: usize, end: usize) -> CstNode {
        let mut children = Vec::new();
        let Ok(prefix) = crate::declaration::declaration_prefix(self.tokens, start, end) else {
            self.errors.push(CstError {
                code: "SES-P0001".into(),
                start_token: start,
                end_token: end,
            });
            return CstNode::new("top-decl", start, end, children);
        };
        let decl_start = prefix.keyword;
        if prefix.public {
            children.push(CstNode::new("decl-modifiers", start, start + 1, vec![]));
        }
        if let Some(deprecation) = prefix.deprecation {
            let first = self
                .tokens
                .partition_point(|token| token.end <= deprecation.origin.start);
            let last = self
                .tokens
                .partition_point(|token| token.end <= deprecation.origin.end);
            children.push(CstNode::new("deprecation-clause", first, last, vec![]));
        }
        if prefix.opaque {
            let opaque = self
                .previous_significant_token(decl_start)
                .expect("opaque modifier");
            children.push(CstNode::new("decl-modifiers", opaque, opaque + 1, vec![]));
        }

        if self.kind_at(decl_start) == Some(TokenKind::KeywordRec) {
            children.push(self.parse_rec_group(decl_start, end));
        } else if self.kind_at(decl_start) == Some(TokenKind::KeywordLet) {
            children.push(self.parse_let_decl(decl_start, end));
        } else if self.kind_at(decl_start) == Some(TokenKind::KeywordFn) {
            children.push(self.parse_fn_decl(decl_start, end));
        } else if self.kind_at(decl_start) == Some(TokenKind::KeywordEffect) {
            children.push(self.parse_effect_fn_decl(decl_start, end));
        } else if self.raw_at(decl_start) == Some("type") {
            children.push(adt::parse_type_decl(self, decl_start, end));
        } else if matches!(self.raw_at(decl_start), Some("trait" | "instance")) {
            for (method, header_end) in crate::surface::method_headers(self.tokens, decl_start, end)
            {
                self.record_signature_gaps(method, header_end, &mut children);
            }
        } else if self.raw_at(decl_start) == Some("impl") {
            let missing_before = self.missing.len();
            let errors_before = self.errors.len();
            let impl_node = self.parse_impl_decl(decl_start, end);
            if self.missing.len() > missing_before || self.errors.len() > errors_before {
                children.push(impl_node);
            }
        } else if let Some(gap) = incomplete::gap_node(self, decl_start, end) {
            children.push(gap);
        }

        CstNode::new("top-decl", start, end, children)
    }

    fn parse_rec_group(&mut self, start: usize, end: usize) -> CstNode {
        let mut children = Vec::new();
        let mut member_start = None;
        let mut depth = 0usize;
        for index in start + 1..end {
            match self.kind_at(index) {
                Some(TokenKind::PunctuationBraceLeft) => depth += 1,
                Some(TokenKind::PunctuationBraceRight) => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        if let Some(member) = member_start.take() {
                            children.push(self.parse_rec_member(member, index));
                        }
                        break;
                    }
                }
                Some(TokenKind::KeywordFn | TokenKind::KeywordEffect)
                    if depth == 1
                        && (member_start.is_none()
                            || crate::declaration::declaration_boundary(self.tokens, index)) =>
                {
                    if let Some(member) = member_start.replace(index) {
                        children.push(self.parse_rec_member(member, index));
                    }
                }
                _ => {}
            }
        }
        CstNode::new("rec-group", start, end, children)
    }

    fn parse_rec_member(&mut self, start: usize, end: usize) -> CstNode {
        if self.kind_at(start) == Some(TokenKind::KeywordFn) {
            self.parse_fn_decl(start, end)
        } else {
            self.parse_effect_fn_decl(start, end)
        }
    }

    // The surface parser reports the malformed annotation. Only retain
    // insertion points here, stopping before the initializer or body.
    fn record_field_gaps(&mut self, start: usize, end: usize, children: &mut Vec<CstNode>) {
        let mut braces = 0usize;
        let mut annotated = false;
        for index in start..end {
            match self.kind_at(index) {
                Some(TokenKind::PunctuationBraceLeft) => braces += 1,
                Some(TokenKind::PunctuationBraceRight) => braces = braces.saturating_sub(1),
                Some(TokenKind::PunctuationColon | TokenKind::OperatorArrow) if braces == 0 => {
                    annotated = true;
                }
                Some(TokenKind::PunctuationColon) if annotated && braces > 0 => {
                    let at_token = index + 1;
                    let next = self.next_significant_token(at_token, end);
                    if matches!(
                        next.and_then(|i| self.kind_at(i)),
                        Some(TokenKind::PunctuationComma | TokenKind::PunctuationBraceRight)
                    ) {
                        children.push(CstNode::new("error-type", at_token, at_token, vec![]));
                        self.missing.push(CstMissing {
                            expected: "field type".to_owned(),
                            at_token,
                            at_byte: self.tokens[index].end,
                        });
                    }
                }
                _ => {}
            }
        }
    }

    fn parse_let_decl(&mut self, start: usize, end: usize) -> CstNode {
        let mut children = Vec::new();
        if let Some(equals) =
            self.find_significant_token(start, end, |kind| kind == TokenKind::OperatorEquals)
        {
            self.record_field_gaps(start, equals, &mut children);
            let expression_start = self.next_significant_token(equals + 1, end);
            if expression_start.is_none() {
                let at_token = equals + 1;
                let at_byte = self
                    .tokens
                    .get(at_token)
                    .map(|token| token.start)
                    .unwrap_or_else(|| self.tokens.last().map(|token| token.end).unwrap_or(0));
                children.push(CstNode::new("error-expr", at_token, at_token, vec![]));
                self.missing.push(CstMissing {
                    expected: "expression".to_owned(),
                    at_token,
                    at_byte,
                });
                self.errors.push(CstError {
                    code: "SES-P0001".to_owned(),
                    start_token: at_token,
                    end_token: at_token,
                });
            }
        }
        CstNode::new("let-decl", start, end, children)
    }

    fn parse_impl_decl(&mut self, start: usize, end: usize) -> CstNode {
        let mut children = Vec::new();
        let mut member_start = None;
        let mut depth = 0usize;
        for index in start + 1..end {
            match self.kind_at(index) {
                Some(TokenKind::PunctuationBraceLeft) => depth += 1,
                Some(TokenKind::PunctuationBraceRight) => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        if let Some(member) = member_start.take() {
                            children.push(self.parse_impl_member(member, index));
                        }
                        break;
                    }
                }
                Some(TokenKind::KeywordFn)
                    if depth == 1
                        && self.previous_significant_token(index).is_none_or(|prev| {
                            self.kind_at(prev) != Some(TokenKind::KeywordEffect)
                        }) =>
                {
                    if let Some(member) = member_start.replace(index) {
                        children.push(self.parse_impl_member(member, index));
                    }
                }
                _ if depth == 1 && self.raw_at(index) == Some("operator") => {
                    if let Some(member) = member_start.replace(index) {
                        children.push(self.parse_impl_member(member, index));
                    }
                }
                _ => {}
            }
        }
        if let Some(member) = member_start {
            children.push(self.parse_impl_member(member, end));
        }
        CstNode::new("impl-decl", start, end, children)
    }

    fn parse_impl_member(&mut self, start: usize, end: usize) -> CstNode {
        if self.kind_at(start) == Some(TokenKind::KeywordFn) {
            return self.parse_fn_decl(start, end);
        }
        let mut children = Vec::new();
        let equals =
            self.find_significant_token(start, end, |kind| kind == TokenKind::OperatorEquals);
        let sig_end = equals.unwrap_or(end);
        let signature_gap = self.incomplete_signature_types(start + 1, sig_end);
        self.record_field_and_signature_gaps(start, sig_end, signature_gap, &mut children);
        CstNode::new("impl-operator-decl", start, end, children)
    }

    fn incomplete_signature_types(
        &self,
        cursor: usize,
        end: usize,
    ) -> Option<(usize, &'static str)> {
        let mut depth = 0usize;
        let mut index = cursor;
        while let Some(current) = self.next_significant_token(index, end) {
            match self.kind_at(current)? {
                TokenKind::PunctuationParenLeft
                | TokenKind::PunctuationBraceLeft
                | TokenKind::PunctuationListLeft
                | TokenKind::PunctuationSquareLeft => depth += 1,
                TokenKind::PunctuationParenRight
                | TokenKind::PunctuationBraceRight
                | TokenKind::PunctuationSquareRight => depth = depth.saturating_sub(1),
                TokenKind::PunctuationColon if depth == 0 => {
                    if self
                        .next_significant_token(current + 1, end)
                        .is_some_and(|next| self.kind_at(next) == Some(TokenKind::OperatorArrow))
                    {
                        return Some((current, "parameter type"));
                    }
                }
                TokenKind::OperatorArrow if depth == 0 => {
                    if self
                        .next_significant_token(current + 1, end)
                        .is_some_and(|next| self.raw_at(next) == Some("where"))
                    {
                        return Some((current, "result type"));
                    }
                }
                _ => {}
            }
            index = current + 1;
        }
        let last = self.previous_significant_token(end)?;
        match self.kind_at(last)? {
            TokenKind::PunctuationColon => Some((last, "parameter type")),
            TokenKind::OperatorArrow => Some((last, "result type")),
            _ => None,
        }
    }

    fn incomplete_fn_header(&self, start: usize, end: usize) -> Option<(usize, &'static str)> {
        let name = self.next_significant_token(start + 1, end)?;
        let first = self.next_significant_token(name + 1, end)?;
        let mut cursor = first;
        if self.raw_at(first) == Some("<") {
            // Constructor parameters can themselves contain angle brackets.
            let mut depth = 1;
            let mut last = first;
            while let Some(i) = self.next_significant_token(last + 1, end) {
                match self.raw_at(i)? {
                    "<" => depth += 1,
                    ">" => {
                        depth -= 1;
                        if depth == 0 {
                            cursor = i + 1;
                            break;
                        }
                    }
                    ":" | "->" => break,
                    _ => {
                        // A parameter name followed by ':' starts the signature.
                        if self.next_significant_token(i + 1, end).is_some_and(|next| {
                            self.kind_at(next) == Some(TokenKind::PunctuationColon)
                        }) {
                            break;
                        }
                    }
                }
                last = i;
            }
            if depth > 0 {
                return Some((last, ">"));
            }
        }
        self.incomplete_signature_types(cursor, end)
    }

    fn record_signature_gaps(&mut self, start: usize, end: usize, children: &mut Vec<CstNode>) {
        let signature_gap = self.incomplete_fn_header(start, end);
        self.record_field_and_signature_gaps(start, end, signature_gap, children);
    }

    fn record_field_and_signature_gaps(
        &mut self,
        start: usize,
        end: usize,
        signature_gap: Option<(usize, &'static str)>,
        children: &mut Vec<CstNode>,
    ) {
        let missing_start = self.missing.len();
        let child_start = children.len();
        self.record_field_gaps(start, end, children);
        if let Some((last, expected)) = signature_gap {
            let at_token = last + 1;
            self.missing.push(CstMissing {
                expected: expected.to_owned(),
                at_token,
                at_byte: self.tokens[last].end,
            });
            children.push(CstNode::new("error-signature", at_token, at_token, vec![]));
        }
        self.missing[missing_start..].sort_by_key(|item| (item.at_token, item.at_byte));
        children[child_start..].sort_by_key(|node| node.start_token);
    }

    fn parse_fn_decl(&mut self, start: usize, end: usize) -> CstNode {
        let mut children = Vec::new();
        let equals =
            self.find_significant_token(start, end, |kind| kind == TokenKind::OperatorEquals);
        self.record_signature_gaps(start, equals.unwrap_or(end), &mut children);
        if let Some(equals) = equals {
            let expression_start = self.next_significant_token(equals + 1, end);
            if expression_start.is_none() {
                let at_token = equals + 1;
                let at_byte = self
                    .tokens
                    .get(at_token)
                    .map(|token| token.start)
                    .unwrap_or_else(|| self.tokens.last().map(|token| token.end).unwrap_or(0));
                children.push(CstNode::new("error-expr", at_token, at_token, vec![]));
                self.missing.push(CstMissing {
                    expected: "expression".to_owned(),
                    at_token,
                    at_byte,
                });
                self.errors.push(CstError {
                    code: "SES-P0001".to_owned(),
                    start_token: at_token,
                    end_token: at_token,
                });
            }
        }
        CstNode::new("fn-decl", start, end, children)
    }

    fn parse_effect_fn_decl(&mut self, start: usize, end: usize) -> CstNode {
        let mut children = Vec::new();
        let header_end = self
            .find_significant_token(start, end, |kind| kind == TokenKind::KeywordWith)
            .unwrap_or(end);
        if header_end > start {
            children.push(CstNode::new("effect-signature", start, header_end, vec![]));
        }
        if let Some(fn_keyword) = self
            .next_significant_token(start + 1, end)
            .filter(|&index| self.kind_at(index) == Some(TokenKind::KeywordFn))
        {
            let sig_end = self
                .find_significant_token(fn_keyword + 1, end, |kind| {
                    matches!(
                        kind,
                        TokenKind::KeywordWith
                            | TokenKind::KeywordFails
                            | TokenKind::OperatorEquals
                            | TokenKind::KeywordDo
                    )
                })
                .unwrap_or(end);
            self.record_signature_gaps(fn_keyword, sig_end, &mut children);
        }

        let requirements_start = self.find_significant_token(start, end, |kind| {
            kind == TokenKind::KeywordWith || kind == TokenKind::KeywordFails
        });
        let do_start = self.find_significant_token(start, end, |kind| kind == TokenKind::KeywordDo);
        if let (Some(requirements_start), Some(do_start)) = (requirements_start, do_start) {
            children.push(CstNode::new(
                "effect-requirements",
                requirements_start,
                do_start,
                vec![],
            ));
        }

        if let Some(do_start) = do_start {
            let do_end = self
                .find_last_significant_token(do_start, end, |kind| {
                    kind == TokenKind::PunctuationBraceRight
                })
                .map_or(end, |index| index + 1);
            children.push(self.parse_do_block(do_start, do_end));
        }

        CstNode::new("effect-fn-decl", start, end, children)
    }

    fn parse_do_block(&self, start: usize, end: usize) -> CstNode {
        let left_brace =
            self.find_significant_token(start, end, |kind| kind == TokenKind::PunctuationBraceLeft);
        let children = left_brace
            .map(|left_brace| self.parse_do_statements(left_brace + 1, end.saturating_sub(1)))
            .unwrap_or_default();
        CstNode::new("do-block", start, end, children)
    }

    fn parse_do_statements(&self, start: usize, end: usize) -> Vec<CstNode> {
        let mut statements = Vec::new();
        let mut statement_start = None;
        let mut statement_end = None;
        let mut has_bind = false;

        for index in start..end {
            match self.kind_at(index) {
                Some(TokenKind::TriviaNewline)
                    if !ends_after_operator(
                        self.tokens,
                        statement_start.unwrap_or(start),
                        index,
                    ) && !starts_with_operator(self.tokens, index + 1, end) =>
                {
                    push_do_statement(
                        &mut statements,
                        statement_start.take(),
                        statement_end.take(),
                        has_bind,
                    );
                    has_bind = false;
                }
                Some(TokenKind::PunctuationSemicolon) => {
                    push_do_statement(
                        &mut statements,
                        statement_start.take(),
                        statement_end.take(),
                        has_bind,
                    );
                    has_bind = false;
                }
                Some(kind) if is_significant_kind(kind) => {
                    statement_start.get_or_insert(index);
                    statement_end = Some(index + 1);
                    has_bind |= kind == TokenKind::OperatorBind;
                }
                _ => {}
            }
        }
        push_do_statement(&mut statements, statement_start, statement_end, has_bind);
        statements
    }

    fn record_bracket_errors(&mut self, root: &CstNode) {
        let mut cursor = 0usize;
        for decl in &root.children {
            if cursor < decl.start_token {
                self.record_bracket_errors_in(cursor, decl.start_token);
            }
            self.record_bracket_errors_in(decl.start_token, decl.end_token);
            cursor = decl.end_token;
        }
        if cursor < self.non_eof_token_count {
            self.record_bracket_errors_in(cursor, self.non_eof_token_count);
        }
    }

    fn record_bracket_errors_in(&mut self, start: usize, end: usize) {
        let mut open = Vec::new();
        for index in start..end {
            let kind = self.tokens[index].kind;
            match kind {
                TokenKind::PunctuationParenLeft
                | TokenKind::PunctuationBraceLeft
                | TokenKind::PunctuationListLeft
                | TokenKind::PunctuationSquareLeft => open.push(index),
                TokenKind::PunctuationParenRight
                | TokenKind::PunctuationBraceRight
                | TokenKind::PunctuationSquareRight => {
                    let expected = match open.last().map(|&idx| self.tokens[idx].kind) {
                        Some(TokenKind::PunctuationParenLeft) => TokenKind::PunctuationParenRight,
                        Some(TokenKind::PunctuationBraceLeft) => TokenKind::PunctuationBraceRight,
                        Some(TokenKind::PunctuationListLeft | TokenKind::PunctuationSquareLeft) => {
                            TokenKind::PunctuationSquareRight
                        }
                        _ => TokenKind::Eof,
                    };
                    if expected == kind {
                        open.pop();
                    } else {
                        self.bracket_error_indices.push(self.errors.len());
                        self.errors.push(CstError {
                            code: "SES-P0001".to_owned(),
                            start_token: index,
                            end_token: index + 1,
                        });
                    }
                }
                _ => {}
            }
        }
        if open.is_empty() {
            return;
        }
        // Place missing closing brackets after the last significant token of
        // this range rather than past a trailing newline or into the next decl.
        let (at_token, at_byte) = self
            .previous_significant_token(end)
            .filter(|&index| index >= start)
            .map_or_else(
                || {
                    let at_byte = self
                        .tokens
                        .get(end)
                        .map(|token| token.start)
                        .unwrap_or_else(|| self.tokens.last().map(|token| token.end).unwrap_or(0));
                    (end, at_byte)
                },
                |index| (index + 1, self.tokens[index].end),
            );
        let mut prior_missing = [0usize; 3];
        for existing in &self.missing {
            if start < existing.at_token && existing.at_token <= end {
                match existing.expected.as_str() {
                    ")" => prior_missing[0] += 1,
                    "}" => prior_missing[1] += 1,
                    "]" => prior_missing[2] += 1,
                    _ => {}
                }
            }
        }
        for opener in open {
            let (slot, expected) = match self.tokens[opener].kind {
                TokenKind::PunctuationParenLeft => (0, ")"),
                TokenKind::PunctuationBraceLeft => (1, "}"),
                _ => (2, "]"),
            };
            // `incomplete::gap_node` already records the missing `}` for an
            // unfinished `import { ...` declaration; skip only what was
            // already recorded before this loop.
            if prior_missing[slot] > 0 {
                prior_missing[slot] -= 1;
                continue;
            }
            self.missing.push(CstMissing {
                expected: expected.to_owned(),
                at_token,
                at_byte,
            });
            self.bracket_error_indices.push(self.errors.len());
            self.errors.push(CstError {
                code: "SES-P0001".to_owned(),
                start_token: opener,
                end_token: opener + 1,
            });
        }
    }

    fn find_significant_token(
        &self,
        start: usize,
        end: usize,
        predicate: impl Fn(TokenKind) -> bool,
    ) -> Option<usize> {
        (start..end).find(|index| self.kind_at(*index).is_some_and(&predicate))
    }

    fn find_last_significant_token(
        &self,
        start: usize,
        end: usize,
        predicate: impl Fn(TokenKind) -> bool,
    ) -> Option<usize> {
        (start..end)
            .rev()
            .find(|index| self.kind_at(*index).is_some_and(&predicate))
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

    fn kind_at(&self, index: usize) -> Option<TokenKind> {
        self.tokens.get(index).map(|token| token.kind)
    }

    fn raw_at(&self, index: usize) -> Option<&str> {
        self.tokens.get(index).map(|token| token.raw.as_str())
    }
}

fn push_do_statement(
    statements: &mut Vec<CstNode>,
    start: Option<usize>,
    end: Option<usize>,
    has_bind: bool,
) {
    let (Some(start), Some(end)) = (start, end) else {
        return;
    };
    let kind = if has_bind {
        "do-bind-item"
    } else {
        "do-expression-item"
    };
    statements.push(CstNode::new(kind, start, end, vec![]));
}

fn is_significant_kind(kind: TokenKind) -> bool {
    !matches!(
        kind,
        TokenKind::TriviaComment
            | TokenKind::TriviaNewline
            | TokenKind::TriviaSpace
            | TokenKind::Eof
    )
}

impl CstNode {
    fn new(
        kind: impl Into<String>,
        start_token: usize,
        end_token: usize,
        children: Vec<CstNode>,
    ) -> Self {
        Self {
            kind: kind.into(),
            start_token,
            end_token,
            children,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_basic_public_let_cst() {
        let cst = parse_cst("main.ssrg", "pub let answer: Int = 42\n");

        assert_eq!(cst.schema, 1);
        assert_eq!(cst.source, "main.ssrg");
        assert_eq!(cst.root.kind, "module");
        assert_eq!(cst.root.start_token, 0);
        assert_eq!(cst.root.end_token, 13);
        assert!(cst.missing.is_empty());
        assert!(cst.errors.is_empty());
        assert_eq!(cst.root.children[0].children[0].kind, "decl-modifiers");
        assert_eq!(cst.root.children[0].children[1].kind, "let-decl");
    }

    #[test]
    fn parses_public_fn_cst() {
        let cst = parse_cst("main.ssrg", "pub fn identity value: Int -> Int = value\n");

        assert!(cst.missing.is_empty());
        assert!(cst.errors.is_empty());
        assert_eq!(cst.root.children[0].children[0].kind, "decl-modifiers");
        assert_eq!(cst.root.children[0].children[1].kind, "fn-decl");
    }

    #[test]
    fn recovers_missing_fn_expression() {
        let cst = parse_cst("main.ssrg", "pub fn identity value: Int -> Int =\n");

        assert_eq!(cst.missing.len(), 1);
        assert_eq!(cst.missing[0].expected, "expression");
        assert_eq!(cst.errors[0].code, "SES-P0001");
        assert_eq!(
            cst.root.children[0].children[1].children[0].kind,
            "error-expr"
        );
    }

    #[test]
    fn parses_missing_let_expression_recovery_cst() {
        let cst = parse_cst("main.ssrg", "pub let answer: Int =\n");

        assert_eq!(cst.root.end_token, 11);
        assert_eq!(
            cst.root.children[0].children[1].children[0].kind,
            "error-expr"
        );
        assert_eq!(cst.missing[0].expected, "expression");
        assert_eq!(cst.missing[0].at_token, 10);
        assert_eq!(cst.missing[0].at_byte, 21);
        assert_eq!(cst.errors[0].code, "SES-P0001");
    }

    #[test]
    fn parses_effect_function_cst_skeleton() {
        let cst = parse_cst(
            "main.ssrg",
            "pub effect fn main -> Unit\nwith Console\nfails ConsoleError =\n  do {\n    value <- console.readLine ()\n    println $ value\n  }\n",
        );

        assert_eq!(cst.root.end_token, 49);
        assert!(cst.missing.is_empty());
        assert!(cst.errors.is_empty());

        let top_decl = &cst.root.children[0];
        assert_eq!(top_decl.kind, "top-decl");
        assert_eq!(top_decl.start_token, 0);
        assert_eq!(top_decl.end_token, 49);
        assert_eq!(top_decl.children[0].kind, "decl-modifiers");

        let effect_decl = &top_decl.children[1];
        assert_eq!(effect_decl.kind, "effect-fn-decl");
        assert_eq!(effect_decl.start_token, 2);
        assert_eq!(effect_decl.end_token, 49);

        assert_eq!(effect_decl.children[0].kind, "effect-signature");
        assert_eq!(effect_decl.children[0].start_token, 2);
        assert_eq!(effect_decl.children[0].end_token, 12);

        assert_eq!(effect_decl.children[1].kind, "effect-requirements");
        assert_eq!(effect_decl.children[1].start_token, 12);
        assert_eq!(effect_decl.children[1].end_token, 23);

        assert_eq!(effect_decl.children[2].kind, "do-block");
        assert_eq!(effect_decl.children[2].start_token, 23);
        assert_eq!(effect_decl.children[2].end_token, 48);
        assert_eq!(effect_decl.children[2].children.len(), 2);
        assert_eq!(effect_decl.children[2].children[0].kind, "do-bind-item");
        assert_eq!(
            effect_decl.children[2].children[1].kind,
            "do-expression-item"
        );
    }

    #[test]
    fn keeps_operator_leading_lines_in_the_same_do_item() {
        let cst = parse_cst(
            "main.ssrg",
            "effect fn main =\n  do {\n    input <-\n      readLine ()\n      |> mapError StdinFailure\n    input\n    |> parseInput\n    |> fromEither\n  }\n",
        );

        let effect_decl = &cst.root.children[0].children[0];
        let do_block = effect_decl
            .children
            .iter()
            .find(|child| child.kind == "do-block")
            .expect("effect declaration contains a do block");

        assert_eq!(do_block.children.len(), 2);
        assert_eq!(do_block.children[0].kind, "do-bind-item");
        assert_eq!(do_block.children[1].kind, "do-expression-item");
    }

    #[test]
    fn separates_do_items_with_semicolons_without_assigning_effect_semantics() {
        let cst = parse_cst(
            "main.ssrg",
            "effect fn main = do { print \"loading\"; println \"done\" }\n",
        );

        let effect_decl = &cst.root.children[0].children[0];
        let do_block = effect_decl
            .children
            .iter()
            .find(|child| child.kind == "do-block")
            .expect("effect declaration contains a do block");
        assert_eq!(do_block.children.len(), 2);
        assert!(do_block
            .children
            .iter()
            .all(|child| child.kind == "do-expression-item"));
    }

    #[test]
    fn parses_multiple_top_level_declarations() {
        let cst = parse_cst("main.ssrg", "let first = 1\npub let second: Int = 2\n");

        assert_eq!(cst.root.children.len(), 2);
        assert_eq!(cst.root.children[0].kind, "top-decl");
        assert_eq!(cst.root.children[0].start_token, 0);
        assert_eq!(cst.root.children[0].end_token, 8);
        assert_eq!(cst.root.children[0].children[0].kind, "let-decl");

        assert_eq!(cst.root.children[1].kind, "top-decl");
        assert_eq!(cst.root.children[1].start_token, 8);
        assert_eq!(cst.root.children[1].end_token, 21);
        assert_eq!(cst.root.children[1].children[0].kind, "decl-modifiers");
        assert_eq!(cst.root.children[1].children[1].kind, "let-decl");
    }

    #[test]
    fn records_unclosed_and_unmatched_brackets_without_duplicate_diagnostics() {
        for (source, expected_missing) in [
            ("pub let x: Int = (1 + 2", Some(")")),
            ("pub effect fn main = do { println \"hi\"", Some("}")),
            ("pub let x: Array<Int> = [1, 2", Some("]")),
            ("pub let x: List<Int> = #[1, 2", Some("]")),
            ("pub let x: Int = 1 + 2)", None),
            ("pub let x: Int = 1 + 2}", None),
            ("pub let x: Int = 1 + 2]", None),
        ] {
            let cst = parse_cst("probe.ssrg", source);
            assert_eq!(cst.errors.len(), 1, "{source:?}: {:?}", cst.errors);
            assert_eq!(cst.errors[0].code, "SES-P0001", "{source:?}");
            match expected_missing {
                Some(closer) => {
                    assert_eq!(cst.missing.len(), 1, "{source:?}");
                    assert_eq!(cst.missing[0].expected, closer, "{source:?}");
                    assert_eq!(cst.missing[0].at_byte, source.len(), "{source:?}");
                }
                None => assert!(cst.missing.is_empty(), "{source:?}: {:?}", cst.missing),
            }
            let diagnostics = crate::parse_diagnostics("probe.ssrg", source).diagnostics;
            assert_eq!(diagnostics.len(), 1, "{source:?}: {diagnostics:?}");
            assert_eq!(
                diagnostics[0].message_key,
                if expected_missing.is_some() {
                    "parser.bracket-not-closed"
                } else {
                    "parser.bracket-without-opening"
                },
                "{source:?}"
            );
        }

        for balanced in [
            "pub let x: Int = (1 + 2)\n",
            "pub effect fn main = do { println \"hi\" }\n",
            "pub let x: Array<Int> = [1, 2]\n",
            "pub let x: List<Int> = #[1, 2]\n",
        ] {
            let cst = parse_cst("probe.ssrg", balanced);
            assert!(cst.missing.is_empty(), "{balanced:?}");
            assert!(cst.errors.is_empty(), "{balanced:?}");
        }

        // Declaration-header diagnostics must not gain a duplicate bracket diagnostic.
        for source in [
            "import { a from \"std/map\"",
            "struct P {\npub fn f x: Int -> Int = x",
            "fn f x: (Int -> Int = 1",
        ] {
            let cst = parse_cst("probe.ssrg", source);
            assert!(!cst.missing.is_empty(), "{source:?}");
            assert!(!cst.errors.is_empty(), "{source:?}");
            let diagnostics = crate::parse_diagnostics("probe.ssrg", source).diagnostics;
            assert_eq!(diagnostics.len(), 1, "{source:?}: {diagnostics:?}");
            assert_ne!(
                diagnostics[0].message_key, "parser.bracket-not-closed",
                "{source:?}: {diagnostics:?}"
            );
        }

        // Stray closing brackets at top level keep their module-statement message.
        for source in [")", "}"] {
            let cst = parse_cst("probe.ssrg", source);
            assert_eq!(cst.errors.len(), 1, "{source:?}: {:?}", cst.errors);
            let diagnostics = crate::parse_diagnostics("probe.ssrg", source).diagnostics;
            assert_eq!(diagnostics.len(), 1, "{source:?}: {diagnostics:?}");
            assert_eq!(
                diagnostics[0].message_key, "parser.module-expression-statement",
                "{source:?}: {diagnostics:?}"
            );
        }

        // Bracket matching does not cross top-level declaration boundaries.
        let mismatch = "let x = (1 + 2]\nlet y = 3)";
        let mismatch_cst = parse_cst("probe.ssrg", mismatch);
        assert_eq!(mismatch_cst.missing.len(), 1, "{:?}", mismatch_cst.missing);
        assert_eq!(mismatch_cst.missing[0].expected, ")");
        assert_eq!(mismatch_cst.missing[0].at_byte, "let x = (1 + 2]".len());
        assert_eq!(mismatch_cst.errors.len(), 3, "{:?}", mismatch_cst.errors);

        let unclosed_before_next = "let x = f (\nlet y = 2";
        let unclosed_cst = parse_cst("probe.ssrg", unclosed_before_next);
        assert_eq!(unclosed_cst.missing.len(), 1, "{:?}", unclosed_cst.missing);
        assert_eq!(unclosed_cst.missing[0].expected, ")");
        assert_eq!(unclosed_cst.missing[0].at_byte, "let x = f (".len());

        let double_unclosed = parse_cst("probe.ssrg", "let x = f ((1");
        assert_eq!(
            double_unclosed.missing.len(),
            2,
            "{:?}",
            double_unclosed.missing
        );
        assert!(double_unclosed.missing.iter().all(|m| m.expected == ")"));
        assert_eq!(
            double_unclosed.errors.len(),
            2,
            "{:?}",
            double_unclosed.errors
        );

        let adjacent_unclosed = parse_cst("probe.ssrg", "let x = f (;let y = g (");
        assert_eq!(
            adjacent_unclosed.missing.len(),
            2,
            "{:?}",
            adjacent_unclosed.missing
        );
        assert!(adjacent_unclosed.missing.iter().all(|m| m.expected == ")"));
        assert_eq!(
            adjacent_unclosed.errors.len(),
            2,
            "{:?}",
            adjacent_unclosed.errors
        );

        // `adt.rs` errors that happen to sit on a bracket token keep their diagnostics.
        for (source, expected_key) in [
            ("type T = | { x: Int }", "parser.expected-expression"),
            ("type T = | )A Int", "parser.bracket-without-opening"),
            ("type) T = | A", "parser.bracket-without-opening"),
        ] {
            let diagnostics = crate::parse_diagnostics("probe.ssrg", source).diagnostics;
            assert_eq!(diagnostics.len(), 1, "{source:?}: {diagnostics:?}");
            assert_eq!(
                diagnostics[0].message_key, expected_key,
                "{source:?}: {diagnostics:?}"
            );
        }
    }

    #[test]
    fn records_unterminated_string_at_line_end_and_eof() {
        fn has_complete_error(node: &CstNode, start_token: usize, end_token: usize) -> bool {
            (node.kind == "complete-error"
                && node.start_token == start_token
                && node.end_token == end_token)
                || node
                    .children
                    .iter()
                    .any(|child| has_complete_error(child, start_token, end_token))
        }

        let two_lines = "pub let x: String = \"a\npub let y: Int = 1";
        let cst = parse_cst("probe.ssrg", two_lines);
        assert_eq!(cst.root.end_token, 25);
        assert_eq!(cst.root.children.len(), 2);
        assert_eq!(cst.missing.len(), 1);
        assert_eq!(cst.missing[0].expected, "\"");
        assert_eq!(cst.missing[0].at_token, 12);
        assert_eq!(cst.missing[0].at_byte, 22);
        assert_eq!(cst.errors.len(), 1);
        assert_eq!(cst.errors[0].code, "SES-P0001");
        assert_eq!(cst.errors[0].start_token, 11);
        assert_eq!(cst.errors[0].end_token, 12);
        assert!(has_complete_error(&cst.root.children[0], 11, 12));

        let diagnostics = crate::parse_diagnostics("probe.ssrg", two_lines);
        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-P0001");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "literal.unterminated"
        );
        assert_eq!(diagnostics.diagnostics[0].primary.start, 20);
        assert_eq!(diagnostics.diagnostics[0].primary.end, 22);

        let eof_source = "pub let x: String = \"a";
        let eof_cst = parse_cst("probe.ssrg", eof_source);
        assert_eq!(eof_cst.root.end_token, 12);
        assert_eq!(eof_cst.root.children.len(), 1);
        assert_eq!(eof_cst.missing.len(), 1);
        assert_eq!(eof_cst.missing[0].expected, "\"");
        assert_eq!(eof_cst.missing[0].at_token, 12);
        assert_eq!(eof_cst.missing[0].at_byte, 22);
        assert_eq!(eof_cst.errors.len(), 1);
        assert_eq!(eof_cst.errors[0].code, "SES-P0001");
        assert_eq!(eof_cst.errors[0].start_token, 11);
        assert_eq!(eof_cst.errors[0].end_token, 12);
        assert!(has_complete_error(&eof_cst.root.children[0], 11, 12));

        let eof_diagnostics = crate::parse_diagnostics("probe.ssrg", eof_source);
        assert_eq!(eof_diagnostics.diagnostics.len(), 1);
        assert_eq!(eof_diagnostics.diagnostics[0].code, "SES-P0001");
        assert_eq!(
            eof_diagnostics.diagnostics[0].message_key,
            "literal.unterminated"
        );

        let closed = "pub let x: String = \"a\"\npub let y: Int = 1";
        let closed_cst = parse_cst("probe.ssrg", closed);
        assert!(closed_cst.missing.is_empty());
        assert!(closed_cst.errors.is_empty());
        assert!(!has_complete_error(&closed_cst.root, 11, 12));
        assert!(crate::parse_diagnostics("probe.ssrg", closed)
            .diagnostics
            .is_empty());
    }

    #[test]
    fn records_missing_return_type_before_where_and_impl_parameter_types() {
        let cases = [
            (
                "fn f<A> x: A -> where Show<A> = x",
                "result type",
                "fn f<A> x: A ->".len(),
            ),
            (
                "impl P { fn f x: -> Int = 1 }",
                "parameter type",
                "impl P { fn f x:".len(),
            ),
            (
                "impl P {\n  operator == self -> other: -> Bool = True\n}",
                "parameter type",
                "impl P {\n  operator == self -> other:".len(),
            ),
        ];

        for (source, expected, at_byte) in cases {
            let cst = parse_cst("probe.ssrg", source);
            let missing: Vec<_> = cst
                .missing
                .iter()
                .map(|item| (item.expected.as_str(), item.at_byte))
                .collect();
            assert_eq!(missing, [(expected, at_byte)], "{source}");
            assert!(cst.errors.is_empty(), "{source}: {:?}", cst.errors);

            let diagnostics = crate::parse_diagnostics("probe.ssrg", source).diagnostics;
            assert!(!diagnostics.is_empty(), "{source}");
            assert!(
                diagnostics
                    .iter()
                    .all(|diagnostic| diagnostic.message_key != "parser.expected-expression"),
                "{source}: {diagnostics:?}"
            );
        }

        let with_followers =
            "impl P {\n  fn f x: -> Int = 1\n  fn ok self: P -> Int = 2\n}\npub let next: Int = 3";
        let followers_cst = parse_cst("probe.ssrg", with_followers);
        assert_eq!(followers_cst.root.children.len(), 2);
        assert_eq!(followers_cst.missing.len(), 1);
        assert_eq!(followers_cst.missing[0].expected, "parameter type");
        assert_eq!(followers_cst.root.children[0].children[0].children.len(), 2);
        assert_eq!(
            followers_cst.root.children[0].children[0].children[1].kind,
            "fn-decl"
        );

        for valid in [
            "fn f<A> x: A -> A where Show<A> = x",
            "impl P { fn f x: Int -> Int = 1 }",
            "impl P {\n  operator == self -> other: P -> Bool = True\n}",
        ] {
            let cst = parse_cst("probe.ssrg", valid);
            assert!(cst.missing.is_empty(), "{valid}: {:?}", cst.missing);
            assert!(cst.errors.is_empty(), "{valid}: {:?}", cst.errors);
            let diagnostics = crate::parse_diagnostics("probe.ssrg", valid).diagnostics;
            assert!(diagnostics.is_empty(), "{valid}: {diagnostics:?}");
        }

        let effect_in_impl = "impl P { effect fn f self: P -> Unit = }";
        let effect_cst = parse_cst("probe.ssrg", effect_in_impl);
        assert!(effect_cst.errors.is_empty(), "{:?}", effect_cst.errors);
        let effect_diagnostics = crate::parse_diagnostics("probe.ssrg", effect_in_impl).diagnostics;
        assert_eq!(effect_diagnostics.len(), 1, "{effect_diagnostics:?}");
        assert_ne!(
            effect_diagnostics[0].message_key,
            "parser.expected-expression"
        );
    }

    #[test]
    fn records_missing_record_field_types_in_trait_instance_and_impl_operator_in_order() {
        for source in [
            "trait T<A> {\n  fn f x: { a: } -> Int\n}",
            "instance T<P> {\n  fn f x: { a: } -> Int = 1\n}",
            "impl P {\n  operator + x: { a: } -> Int = 1\n}",
        ] {
            let cst = parse_cst("probe.ssrg", source);
            let at_byte = source.find("a:").unwrap() + 2;
            let missing: Vec<_> = cst
                .missing
                .iter()
                .map(|item| (item.expected.as_str(), item.at_byte))
                .collect();
            assert_eq!(missing, [("field type", at_byte)], "{source}");
            assert!(cst.errors.is_empty(), "{source}: {:?}", cst.errors);
        }

        let ordered_source = "fn f x: -> y: { a: } -> Int = 1";
        let ordered = parse_cst("probe.ssrg", ordered_source);
        let param_byte = ordered_source.find("x:").unwrap() + 2;
        let field_byte = ordered_source.find("a:").unwrap() + 2;
        let missing: Vec<_> = ordered
            .missing
            .iter()
            .map(|item| (item.expected.as_str(), item.at_byte))
            .collect();
        assert_eq!(
            missing,
            [("parameter type", param_byte), ("field type", field_byte)]
        );
        let fn_children = &ordered.root.children[0].children[0].children;
        assert_eq!(fn_children.len(), 2);
        assert!(fn_children[0].start_token < fn_children[1].start_token);
        assert_eq!(fn_children[0].kind, "error-signature");
        assert_eq!(fn_children[1].kind, "error-type");

        for valid in [
            "trait T<A> {\n  fn f x: { a: Int } -> Int\n}",
            "instance T<P> {\n  fn f x: { a: Int } -> Int = 1\n}",
            "impl P {\n  operator + self -> other: { a: Int } -> Int = 1\n}",
            "fn f x: Int -> y: { a: Int } -> Int = 1",
        ] {
            let cst = parse_cst("probe.ssrg", valid);
            assert!(cst.missing.is_empty(), "{valid}: {:?}", cst.missing);
            assert!(cst.errors.is_empty(), "{valid}: {:?}", cst.errors);
            let diagnostics = crate::parse_diagnostics("probe.ssrg", valid).diagnostics;
            assert!(diagnostics.is_empty(), "{valid}: {diagnostics:?}");
        }
    }
}
