//! Keeps the analyses of expressions that the checker reaches more than once.
use seseragi_syntax::ByteSpan;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use super::{PureExpressionContext, SemanticValueType, SurfaceExpressionAnalysis};
use crate::{typed::functions::TopLevelPureFunction, SymbolId};

/// The comparisons and the `do` blocks inside an expression that is typed
/// again: an outer comparison with an open operand, or a `do` block that first
/// looks for the Effect its actions join. The second time has the same names
/// in scope and so the same result. Without this, every level of nesting
/// would double the work.
#[derive(Clone, Default)]
pub(super) struct RetypedExpressions(Rc<RefCell<Vec<RetypedExpression>>>);

struct RetypedExpression {
    span: ByteSpan,
    locals: BTreeMap<SymbolId, SemanticValueType>,
    callables: BTreeMap<SymbolId, TopLevelPureFunction>,
    analysis: SurfaceExpressionAnalysis,
}

impl RetypedExpressions {
    fn position(&self, span: ByteSpan, context: &PureExpressionContext<'_>) -> Option<usize> {
        self.0.borrow().iter().position(|known| {
            known.span == span
                && known.locals == context.parameters
                && known.callables == context.inferred_callables
        })
    }

    pub(super) fn holds(&self, span: ByteSpan, context: &PureExpressionContext<'_>) -> bool {
        self.position(span, context).is_some()
    }

    #[inline(never)]
    pub(super) fn analysis(
        &self,
        span: ByteSpan,
        context: &PureExpressionContext<'_>,
    ) -> SurfaceExpressionAnalysis {
        let index = self.position(span, context).expect("a held expression");
        self.0.borrow()[index].analysis.clone()
    }

    #[inline(never)]
    pub(super) fn record(
        &self,
        span: ByteSpan,
        context: &PureExpressionContext<'_>,
        analysis: &SurfaceExpressionAnalysis,
    ) {
        self.0.borrow_mut().push(RetypedExpression {
            span,
            locals: context.parameters.clone(),
            callables: context.inferred_callables.clone(),
            analysis: analysis.clone(),
        });
    }
}
