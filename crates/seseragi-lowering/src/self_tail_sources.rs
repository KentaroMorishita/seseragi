//! A pure self-tail-recursive function runs as a loop. Each direct self call
//! in tail position becomes a loop step whose arguments keep their own source
//! frames, so the frame around the call itself never runs. Dropping that frame
//! here, in the IR, keeps `runtime_sources` equal to the frames that are
//! emitted: a frame left only in `runtime_sources` would be an unused
//! `$ssrg$source` declaration.

use crate::emit::{contains_direct_self_tail_call, source_action, statements_bind_name};
use crate::{
    TypeScriptBinding, TypeScriptExpr, TypeScriptFunction, TypeScriptModule, TypeScriptParameter,
};

/// Removes the source frame around each direct self call in tail position.
/// `arity` counts the parameters the emitter renders, evidence included.
/// Does nothing unless the emitter will run the function as a loop.
pub(crate) fn elide_self_tail_step_sources(
    body: &mut TypeScriptExpr,
    self_name: &str,
    parameters: &[TypeScriptParameter],
    arity: usize,
) {
    if parameters
        .iter()
        .any(|parameter| parameter.name == self_name)
        || !contains_direct_self_tail_call(body, self_name, arity, false)
    {
        return;
    }
    elide_tail_positions(body, self_name, arity);
}

/// Follows the tail positions the emitter's loop rendering follows.
fn elide_tail_positions(expr: &mut TypeScriptExpr, self_name: &str, arity: usize) {
    if let Some((_, _, value, _)) = source_action(expr) {
        if is_self_call(value, self_name, arity) {
            *expr = value.clone();
            return;
        }
        if let TypeScriptExpr::RuntimeCall { arguments, .. } = expr {
            if let Some(TypeScriptExpr::Lambda { body, .. }) = arguments.get_mut(1) {
                elide_tail_positions(body, self_name, arity);
            }
        }
        return;
    }
    match expr {
        TypeScriptExpr::CheckedResult { value, .. } => {
            elide_tail_positions(value, self_name, arity)
        }
        TypeScriptExpr::Conditional {
            then_branch,
            else_branch,
            ..
        } => {
            elide_tail_positions(then_branch, self_name, arity);
            elide_tail_positions(else_branch, self_name, arity);
        }
        TypeScriptExpr::Decision { branches, .. } => {
            for branch in branches {
                if !branch
                    .bindings
                    .iter()
                    .any(|binding| binding.name == self_name)
                {
                    elide_tail_positions(&mut branch.value, self_name, arity);
                }
            }
        }
        TypeScriptExpr::Sequence { statements, result } => {
            if !statements_bind_name(statements, self_name) {
                elide_tail_positions(result, self_name, arity);
            }
        }
        _ => {}
    }
}

fn is_self_call(expr: &TypeScriptExpr, self_name: &str, arity: usize) -> bool {
    matches!(
        expr,
        TypeScriptExpr::Call { callee, arguments, .. }
            if callee == self_name && arguments.len() == arity
    )
}

/// Keeps only the source frames that some emitted expression still names.
pub(crate) fn retain_referenced_runtime_sources(module: &mut TypeScriptModule) {
    if module.runtime_sources.is_empty() {
        return;
    }
    let names = referenced_names(module);
    module
        .runtime_sources
        .retain(|origin| names.contains(&format!("$ssrg$source{}", origin.start)));
}

pub(crate) fn referenced_names(module: &TypeScriptModule) -> std::collections::BTreeSet<String> {
    let mut names = std::collections::BTreeSet::new();
    for dictionary in &module.closed_display_dictionaries {
        names.extend(crate::reachability::expression(&dictionary.factory));
    }
    for TypeScriptBinding::Const { initializer, .. } in &module.bindings {
        names.extend(crate::reachability::expression(initializer));
    }
    for TypeScriptFunction::ConstFunction { body, .. } in &module.functions {
        names.extend(crate::reachability::expression(body));
    }
    for instance in &module.instances {
        names.extend(crate::reachability::instance_refs(instance));
    }
    names
}
