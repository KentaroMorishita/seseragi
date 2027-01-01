//! Keeps the analyses of expressions that the checker reaches more than once.
use seseragi_syntax::ByteSpan;
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
};

use super::{
    scope::ScopedMap, PureExpressionContext, SemanticValueType, SurfaceExpressionAnalysis,
};
use crate::{typed::functions::TopLevelPureFunction, SymbolId};

/// The comparisons, the `do` blocks and the open `let` values inside an
/// expression that is typed again: an outer comparison with an open operand, a
/// `do` block that first looks for the Effect its actions join, an outer `let`
/// value with an open part, or a branch that a sibling fixes. The second time
/// the names it uses have the same types, and so it has the same result. Without this, every level of nesting
/// would double the work.
#[derive(Clone, Default)]
pub(super) struct RetypedExpressions(Rc<RefCell<HashMap<(usize, usize), Vec<RetypedExpression>>>>);

struct RetypedExpression {
    reader: Reader,
    locals: BTreeMap<SymbolId, SemanticValueType>,
    callables: BTreeMap<SymbolId, TopLevelPureFunction>,
    mode: Mode,
    /// Kept for a conditional only, which siblings check at several types.
    expected: Option<SemanticValueType>,
    analysis: SurfaceExpressionAnalysis,
}

/// What types an expression. Each one may give it another result.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Reader {
    Comparison,
    Conditional,
    MonadDo,
    /// A `let` value in an ordinary expression.
    Let,
    /// A `let` value in an Effect body, which reports its problems apart.
    EffectLet,
    /// An expression that the solver of `let` values leaves to the checker.
    Solver,
}

/// How the context treats a value that is being generalized, and whether its
/// expected type may still change.
type Mode = (
    bool,
    Option<ByteSpan>,
    bool,
    usize,
    bool,
    Option<std::rc::Rc<crate::TypedType>>,
);

fn mode(context: &PureExpressionContext<'_>) -> Mode {
    (
        context.deferred_let_evidence,
        context.generalized_value_origin,
        context.deferred_method_value,
        context.recursive_groups.len(),
        context.expected_may_change,
        context.declared.clone(),
    )
}

fn expected(reader: Reader, context: &PureExpressionContext<'_>) -> Option<SemanticValueType> {
    (reader == Reader::Conditional)
        .then(|| context.expected().cloned())
        .flatten()
}

/// The names that the expression at `span` uses, wherever they are declared.
pub(super) fn used_symbols(
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> BTreeSet<SymbolId> {
    context
        .resolution
        .resolved()
        .references_within(span)
        .flat_map(|reference| {
            reference
                .target
                .into_iter()
                .chain(reference.candidates.iter().copied())
        })
        .collect()
}

/// The names in scope that the expression at `span` uses. Another one, such as
/// the parameter of a lambda around it whose type a call has not fixed yet,
/// does not change its analysis.
fn used_names(
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> (
    BTreeMap<SymbolId, SemanticValueType>,
    BTreeMap<SymbolId, TopLevelPureFunction>,
) {
    let used = used_symbols(span, context);
    (
        used_only(&context.parameters, &used),
        used_only(&context.inferred_callables, &used),
    )
}

fn used_only<T: Clone>(names: &ScopedMap<T>, used: &BTreeSet<SymbolId>) -> BTreeMap<SymbolId, T> {
    used.iter()
        .filter_map(|symbol| Some((*symbol, names.get(symbol)?.clone())))
        .collect()
}

impl RetypedExpressions {
    fn position(
        &self,
        reader: Reader,
        span: ByteSpan,
        context: &PureExpressionContext<'_>,
    ) -> Option<usize> {
        let known = self.0.borrow();
        let known = known.get(&(span.start, span.end))?;
        if !known.iter().any(|known| known.reader == reader) {
            return None;
        }
        let (locals, callables) = used_names(span, context);
        let expected = expected(reader, context);
        known.iter().position(|known| {
            known.reader == reader
                && known.locals == locals
                && known.callables == callables
                && known.mode == mode(context)
                && known.expected == expected
        })
    }

    pub(super) fn holds(
        &self,
        reader: Reader,
        span: ByteSpan,
        context: &PureExpressionContext<'_>,
    ) -> bool {
        self.position(reader, span, context).is_some()
    }

    #[inline(never)]
    pub(super) fn analysis(
        &self,
        reader: Reader,
        span: ByteSpan,
        context: &PureExpressionContext<'_>,
    ) -> SurfaceExpressionAnalysis {
        let index = self
            .position(reader, span, context)
            .expect("a held expression");
        self.0.borrow()[&(span.start, span.end)][index]
            .analysis
            .clone()
    }

    #[inline(never)]
    pub(super) fn record(
        &self,
        reader: Reader,
        span: ByteSpan,
        context: &PureExpressionContext<'_>,
        analysis: &SurfaceExpressionAnalysis,
    ) {
        let (locals, callables) = used_names(span, context);
        self.0
            .borrow_mut()
            .entry((span.start, span.end))
            .or_default()
            .push(RetypedExpression {
                reader,
                locals,
                callables,
                mode: mode(context),
                expected: expected(reader, context),
                analysis: analysis.clone(),
            });
    }
}
