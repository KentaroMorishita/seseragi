use super::aliases::{walk_module_types, TypeAnnotationVisitor};
use crate::{ResolvedModule, SymbolId, SymbolNamespace};
use seseragi_syntax::{
    ByteRange, ByteSpan, Diagnostic, DiagnosticSeverity, RelatedDiagnostic, SurfaceBlockItem,
    SurfaceDecl,
};
use std::collections::{BTreeMap, BTreeSet};

/// An `effect fn` without a result type, whose type comes from its body.
struct Inferred {
    name: ByteSpan,
    body: ByteSpan,
}

#[derive(Default)]
struct LocalFunctions(Vec<Inferred>);

impl TypeAnnotationVisitor for LocalFunctions {
    fn visit_block_function(&mut self, function: &SurfaceBlockItem) {
        if let SurfaceBlockItem::Function {
            name_span,
            effect: Some(effect),
            value,
            ..
        } = function
        {
            if effect.inferred {
                self.0.push(Inferred {
                    name: *name_span,
                    body: value.span(),
                });
            }
        }
    }
}

/// A recursive function writes its result type (spec 2.9). An `effect fn`
/// without one cannot get it from a body that calls the function again, so the
/// errors at such a call become one that says so.
pub(super) fn explain_missing_results(
    resolved: &ResolvedModule,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let functions = inferred_functions(resolved);
    if functions.is_empty() {
        return;
    }
    let contains =
        |outer: ByteSpan, inner: ByteSpan| outer.start <= inner.start && inner.end <= outer.end;
    // The calls of these functions, by the function whose body has them.
    let mut calls = BTreeMap::<SymbolId, Vec<(SymbolId, ByteSpan)>>::new();
    for reference in &resolved.references {
        let Some(target) = reference
            .target
            .filter(|target| functions.contains_key(target))
            .filter(|_| reference.namespace == SymbolNamespace::Value)
        else {
            continue;
        };
        for (caller, function) in &functions {
            if contains(function.body, reference.origin) {
                calls
                    .entry(*caller)
                    .or_default()
                    .push((target, reference.origin));
            }
        }
    }
    let reaches = |from: SymbolId, to: SymbolId| {
        let mut open = vec![from];
        let mut seen = BTreeSet::new();
        while let Some(function) = open.pop() {
            if function == to {
                return true;
            }
            if seen.insert(function) {
                open.extend(
                    calls
                        .get(&function)
                        .into_iter()
                        .flatten()
                        .map(|call| call.0),
                );
            }
        }
        false
    };
    let covers = |diagnostic: &Diagnostic, call: ByteSpan| {
        diagnostic.severity == DiagnosticSeverity::Error
            && diagnostic.primary.start <= call.start
            && call.end <= diagnostic.primary.end
    };

    let mut found = Vec::new();
    let mut recursive = BTreeSet::new();
    for (caller, function) in &functions {
        let fails = diagnostics.iter().any(|error| {
            error.severity == DiagnosticSeverity::Error
                && error.primary.start <= function.body.end
                && function.body.start <= error.primary.end
        });
        let call = calls
            .get(caller)
            .into_iter()
            .flatten()
            .filter(|_| fails)
            .find(|(target, _)| reaches(*target, *caller));
        if let Some((target, call)) = call {
            recursive.insert(*caller);
            found.push(missing_result(functions[target].name, *call));
        }
    }
    // Without the type, any use of the function fails as well. An error of
    // another kind is the user's own.
    let uses: Vec<_> = resolved
        .references
        .iter()
        .filter(|reference| {
            reference
                .target
                .is_some_and(|target| recursive.contains(&target))
        })
        .map(|reference| reference.origin)
        .collect();
    diagnostics.retain(|diagnostic| {
        !matches!(
            diagnostic.message_key.as_str(),
            "expression.invalid"
                | "effect.compact-body-not-effect"
                | "effect.do-statement-not-effect"
                | "effect.bind-value-not-effect"
        ) || !uses.iter().any(|call| covers(diagnostic, *call))
    });
    diagnostics.append(&mut found);
}

fn inferred_functions(resolved: &ResolvedModule) -> BTreeMap<SymbolId, Inferred> {
    let mut local = LocalFunctions::default();
    walk_module_types(&resolved.declarations, &mut local);
    let top_level = resolved.declarations.iter().filter_map(|declaration| {
        let SurfaceDecl::EffectFn {
            name_span,
            inferred_contract: true,
            body: Some(body),
            ..
        } = declaration
        else {
            return None;
        };
        Some(Inferred {
            name: *name_span,
            body: body.span(),
        })
    });
    top_level
        .chain(local.0)
        .filter_map(|function| {
            let symbol = resolved.symbols.iter().find(|symbol| {
                symbol.namespace == SymbolNamespace::Value && symbol.origin == function.name
            })?;
            Some((symbol.id, function))
        })
        .collect()
}

fn missing_result(name: ByteSpan, call: ByteSpan) -> Diagnostic {
    Diagnostic {
        type_difference: None,
        inference_conflict: None,
        id: String::new(),
        code: "SES-T0101".to_owned(),
        severity: DiagnosticSeverity::Error,
        message_key: "effect.recursive-result-required".to_owned(),
        primary: ByteRange {
            start: call.start,
            end: call.end,
        },
        related: vec![RelatedDiagnostic {
            source: None,
            message: "this function leaves out its result type".to_owned(),
            primary: ByteRange {
                start: name.start,
                end: name.end,
            },
        }],
        fixes: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use crate::semantic_diagnostics;

    /// The errors, each with the source text it points at.
    fn errors(source: &str) -> Vec<(String, &str)> {
        semantic_diagnostics("main.ssrg", source)
            .diagnostics
            .into_iter()
            .map(|diagnostic| {
                let range = diagnostic.primary;
                (diagnostic.message_key, &source[range.start..range.end])
            })
            .collect()
    }

    fn missing_result(call: &str) -> (String, &str) {
        ("effect.recursive-result-required".to_owned(), call)
    }

    #[test]
    fn a_recursive_effect_function_without_a_result_type_says_so_once() {
        for source in [
            "pub effect fn loop n: Int = if n == 0 then succeed 1 else loop (n - 1)\n",
            "pub fn g x: Int -> Effect<{}, Never, Int> = {\n  effect fn loop n: Int = if n == 0 then succeed 1 else loop (n - 1)\n  loop x\n}\n",
            "effect fn loop n: Int = do {\n  x <- loop (n - 1)\n  println (show x)\n}\npub effect fn main = loop 3\n",
            "effect fn loop n: Int = if n == 0 then succeed 1 else loop (n - 1)\neffect fn use = do {\n  x <- loop 1\n  println (show x)\n}\n",
        ] {
            assert_eq!(errors(source), [missing_result("loop")], "{source}");
        }
    }

    #[test]
    fn each_function_that_calls_another_back_is_reported() {
        assert_eq!(
            errors("rec {\n  effect fn a n: Int = if n == 0 then succeed 1 else b (n - 1)\n  effect fn b n: Int = a n\n}\n"),
            [missing_result("b"), missing_result("a")]
        );
    }

    #[test]
    fn recursion_through_another_name_is_reported_too() {
        let source = "effect fn loop n: Int = do {\n  let next = loop\n  next (n - 1)\n}\n";
        assert!(errors(source).contains(&missing_result("loop")));
    }

    #[test]
    fn an_error_apart_from_the_recursion_stays() {
        let source = "effect fn loop n: Int = loop n\nfn bad -> Int = \"s\"\n";
        let errors = errors(source);
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert_eq!(errors[1].1, "\"s\"");
    }

    #[test]
    fn one_result_type_in_the_cycle_is_enough() {
        for source in [
            "effect fn loop n: Int -> Int = if n == 0 then succeed 1 else loop (n - 1)\n",
            "effect fn a n: Int = if n == 0 then succeed 1 else b (n - 1)\neffect fn b n: Int -> Int = a n\n",
            "effect fn loop loop: Int = succeed loop\n",
        ] {
            assert_eq!(errors(source), [], "{source}");
        }
    }
}
