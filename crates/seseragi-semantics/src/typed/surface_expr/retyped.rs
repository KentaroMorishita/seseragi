//! Keeps the analyses of expressions that the checker reaches more than once.
use seseragi_syntax::ByteSpan;
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use super::{PureExpressionContext, SemanticValueType, SurfaceExpressionAnalysis};
use crate::{typed::functions::TopLevelPureFunction, SymbolId};

/// The comparisons, the `do` blocks and the open `let` values inside an
/// expression that is typed again: an outer comparison with an open operand, a
/// `do` block that first looks for the Effect its actions join, or an outer
/// `let` value with an open part. The second time the names
/// it uses have the same types, and so it has the same result. Without this, every level of nesting
/// would double the work.
#[derive(Clone, Default)]
pub(super) struct RetypedExpressions(Rc<RefCell<Vec<RetypedExpression>>>);

struct RetypedExpression {
    reader: Reader,
    span: ByteSpan,
    locals: BTreeMap<SymbolId, SemanticValueType>,
    callables: BTreeMap<SymbolId, TopLevelPureFunction>,
    mode: Mode,
    analysis: SurfaceExpressionAnalysis,
}

/// What types an expression. Each one may give it another result.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Reader {
    Comparison,
    MonadDo,
    /// A `let` value in an ordinary expression.
    Let,
    /// A `let` value in an Effect body, which reports its problems apart.
    EffectLet,
    /// An expression that the solver of `let` values leaves to the checker.
    Solver,
}

/// How the context treats a value that is being generalized.
type Mode = (bool, Option<ByteSpan>, bool, usize);

fn mode(context: &PureExpressionContext<'_>) -> Mode {
    (
        context.deferred_let_evidence,
        context.generalized_value_origin,
        context.deferred_method_value,
        context.recursive_groups.len(),
    )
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
    let used = context
        .resolution
        .resolved()
        .references
        .iter()
        .filter(|reference| {
            span.start <= reference.origin.start && reference.origin.end <= span.end
        })
        .flat_map(|reference| {
            reference
                .target
                .into_iter()
                .chain(reference.candidates.clone())
        })
        .collect::<BTreeSet<_>>();
    (
        used_only(&context.parameters, &used),
        used_only(&context.inferred_callables, &used),
    )
}

fn used_only<T: Clone>(
    names: &BTreeMap<SymbolId, T>,
    used: &BTreeSet<SymbolId>,
) -> BTreeMap<SymbolId, T> {
    names
        .iter()
        .filter(|(symbol, _)| used.contains(symbol))
        .map(|(symbol, value)| (*symbol, value.clone()))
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
        if !known
            .iter()
            .any(|known| known.span == span && known.reader == reader)
        {
            return None;
        }
        let (locals, callables) = used_names(span, context);
        known.iter().position(|known| {
            known.span == span
                && known.reader == reader
                && known.locals == locals
                && known.callables == callables
                && known.mode == mode(context)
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
        self.0.borrow()[index].analysis.clone()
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
        self.0.borrow_mut().push(RetypedExpression {
            reader,
            span,
            locals,
            callables,
            mode: mode(context),
            analysis: analysis.clone(),
        });
    }
}
