use crate::{ResolvedModule, ResolvedReference, SymbolId, SymbolKind, SymbolNamespace};
use seseragi_syntax::{lex, ByteSpan, Token, TokenKind};
use std::collections::BTreeMap;

/// Narrows the ranges that resolution keeps for diagnostics to the names in
/// them. An editor replaces the range it gets when it renames a symbol.
pub(super) struct NameRanges<'a> {
    file: &'a str,
    source: Option<&'a str>,
    tokens: Vec<Token>,
}

impl<'a> NameRanges<'a> {
    pub(super) fn new(resolved: &'a ResolvedModule, source: Option<&'a str>) -> Self {
        let whole = |source: &str| ByteSpan {
            start: 0,
            end: source.len(),
        };
        Self {
            file: &resolved.source,
            source,
            tokens: source.map_or_else(Vec::new, |source| {
                code_tokens(&resolved.source, source, whole(source))
            }),
        }
    }

    /// The names of the type parameters that this source declares. Their origin
    /// is the whole declaration. A name that the source does not show gets an
    /// empty range, so that no query offers the declaration in its place.
    pub(super) fn type_parameters(
        &self,
        resolved: &ResolvedModule,
    ) -> BTreeMap<SymbolId, ByteSpan> {
        if self.tokens.is_empty() {
            return BTreeMap::new();
        }
        resolved
            .symbols
            .iter()
            .filter(|symbol| {
                symbol.kind == SymbolKind::TypeParameter && symbol.origin.end > symbol.origin.start
            })
            .map(|symbol| {
                let name = declared_name(self.within(symbol.origin), &symbol.spelling).unwrap_or(
                    ByteSpan {
                        start: symbol.origin.start,
                        end: symbol.origin.start,
                    },
                );
                (symbol.id, name)
            })
            .collect()
    }

    /// `Box` in the reference `Box<Int>`. A qualifier stays in the range.
    pub(super) fn reference(&self, namespace: SymbolNamespace, origin: ByteSpan) -> ByteSpan {
        if namespace == SymbolNamespace::Operator {
            return origin;
        }
        let tokens = self.written(origin);
        match tokens.iter().position(|token| token.raw == "<") {
            Some(open) if open > 0 => ByteSpan {
                start: origin.start,
                end: tokens[open - 1].end,
            },
            _ => origin,
        }
    }

    /// `arrays` in the reference `arrays.length`.
    pub(super) fn qualifier(&self, reference: &ResolvedReference) -> Option<ByteSpan> {
        let (qualifier, _) = reference.spelling.split_once('.')?;
        let tokens = self.written(reference.origin);
        let [name, dot, ..] = tokens.as_slice() else {
            return None;
        };
        (name.raw == qualifier && dot.kind == TokenKind::PunctuationDot).then_some(ByteSpan {
            start: name.start,
            end: name.end,
        })
    }

    fn written(&self, range: ByteSpan) -> Vec<Token> {
        self.source
            .map_or_else(Vec::new, |source| code_tokens(self.file, source, range))
    }

    fn within(&self, range: ByteSpan) -> &[Token] {
        let first = self
            .tokens
            .partition_point(|token| token.start < range.start);
        let end = self.tokens.partition_point(|token| token.start < range.end);
        &self.tokens[first..end.max(first)]
    }
}

/// The tokens that `range` holds, without spaces and comments. A template is one
/// token of the whole source, so a reference inside `${}` is only found by
/// reading its own range.
pub(super) fn code_tokens(file: &str, source: &str, range: ByteSpan) -> Vec<Token> {
    let Some(text) = source.get(range.start..range.end) else {
        return Vec::new();
    };
    lex(file, text)
        .tokens
        .into_iter()
        .filter(|token| {
            !matches!(
                token.kind,
                TokenKind::TriviaSpace
                    | TokenKind::TriviaNewline
                    | TokenKind::TriviaComment
                    | TokenKind::Eof
            )
        })
        .map(|mut token| {
            token.start += range.start;
            token.end += range.start;
            token
        })
        .collect()
}

/// Finds `name` in the first type parameter list of a declaration. In
/// `<F<_>, A>` only `F` and `A` are parameters.
fn declared_name(declaration: &[Token], name: &str) -> Option<ByteSpan> {
    let open = declaration.iter().position(|token| token.raw == "<")?;
    let mut depth = 0usize;
    for (index, token) in declaration.iter().enumerate().skip(open) {
        match token.raw.as_str() {
            "<" => depth += 1,
            ">" => depth -= 1,
            ">>" => depth = depth.saturating_sub(2),
            text if text == name && depth == 1 => {
                let previous = declaration[index - 1].raw.as_str();
                if previous == "<" || previous == "," {
                    return Some(ByteSpan {
                        start: token.start,
                        end: token.end,
                    });
                }
            }
            _ => {}
        }
        if depth == 0 {
            return None;
        }
    }
    None
}
