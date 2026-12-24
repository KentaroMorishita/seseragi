use super::{contains, span_length, AnalysisDocument, AnalysisSymbol};
use crate::{ScopeId, ScopeKind};
use seseragi_syntax::ByteSpan;

/// A declaration with the declarations written inside it.
pub struct AnalysisOutlineItem<'a> {
    pub symbol: &'a AnalysisSymbol,
    /// The whole declaration when its extent is known, otherwise its name and
    /// the children.
    pub range: ByteSpan,
    pub children: Vec<AnalysisOutlineItem<'a>>,
}

impl AnalysisDocument {
    /// The module's declarations and local functions, nested as written.
    pub fn outline(&self) -> Vec<AnalysisOutlineItem<'_>> {
        let mut symbols = self.workspace_symbols();
        symbols.extend(self.symbols.iter().filter(|symbol| {
            symbol.scope != ScopeId(0)
                && symbol.definition.end > symbol.definition.start
                && symbol.member_owner.is_none()
                && matches!(symbol.kind.as_str(), "function" | "effect-function")
        }));
        symbols.sort_by_key(|symbol| (symbol.definition.start, symbol.id));

        let mut roots: Vec<AnalysisOutlineItem<'_>> = Vec::new();
        for symbol in &symbols {
            let item = AnalysisOutlineItem {
                symbol,
                range: self.declaration_range(symbol, &symbols),
                children: Vec::new(),
            };
            let start = symbol.definition.start;
            // The body of a top-level `let` has no scope of its own.
            let in_let = symbol.scope != ScopeId(0) && !self.in_scoped_declaration(start);
            match roots.last_mut() {
                Some(parent) if in_let || encloses(parent, symbol) => insert(parent, item),
                _ => roots.push(item),
            }
        }
        roots
    }

    /// A declaration's scope covers the whole declaration, and the declaration's
    /// own name is the first one in it.
    fn declaration_range(&self, symbol: &AnalysisSymbol, symbols: &[&AnalysisSymbol]) -> ByteSpan {
        self.scopes
            .iter()
            .filter(|scope| {
                matches!(scope.kind, ScopeKind::Function | ScopeKind::Declaration)
                    && contains(scope.origin, symbol.definition.start)
            })
            .map(|scope| scope.origin)
            .min_by_key(|origin| span_length(*origin))
            .filter(|origin| {
                symbols
                    .iter()
                    .find(|other| contains(*origin, other.definition.start))
                    .is_some_and(|first| first.definition == symbol.definition)
            })
            .unwrap_or(symbol.definition)
    }

    fn in_scoped_declaration(&self, position: usize) -> bool {
        self.scopes.iter().any(|scope| {
            scope.parent == Some(ScopeId(0))
                && matches!(scope.kind, ScopeKind::Function | ScopeKind::Declaration)
                && contains(scope.origin, position)
        })
    }
}

fn encloses(parent: &AnalysisOutlineItem<'_>, symbol: &AnalysisSymbol) -> bool {
    parent.symbol.definition != symbol.definition && contains(parent.range, symbol.definition.start)
}

fn insert<'a>(parent: &mut AnalysisOutlineItem<'a>, item: AnalysisOutlineItem<'a>) {
    parent.range.end = parent.range.end.max(item.range.end);
    match parent.children.last_mut() {
        Some(child) if encloses(child, item.symbol) => insert(child, item),
        _ => parent.children.push(item),
    }
}
