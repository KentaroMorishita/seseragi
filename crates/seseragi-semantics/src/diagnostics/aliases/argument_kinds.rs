//! Check explicit nominal type arguments even when no value uses the annotation.
use super::{
    error, type_ref_span, type_target, walk_module_types, walk_type, TypeAnnotationVisitor,
};
use crate::{ResolvedModule, SymbolId, SymbolKind};
use seseragi_syntax::{ByteSpan, Diagnostic, SurfaceDecl, TypeParameter, TypeRef};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn collect_nominal_argument_kind_diagnostics(
    resolved: &ResolvedModule,
    declarations: &[SurfaceDecl],
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut binders = BinderKinds {
        resolved,
        arities: BTreeMap::new(),
    };
    walk_module_types(declarations, &mut binders);
    walk_module_types(declarations, &mut |type_ref: &TypeRef| {
        let TypeRef::Named {
            arguments, span, ..
        } = type_ref
        else {
            return;
        };
        let Some(owner) = type_target(resolved, *span) else {
            return;
        };
        let Some(parameters) = nominal_parameters(resolved, owner) else {
            return;
        };
        for (argument, parameter) in arguments.iter().zip(parameters) {
            let mismatch = match remaining_kind(resolved, &binders.arities, argument) {
                RemainingKind::Known(kinds) => {
                    kinds.len() != parameter.arity as usize || kinds.iter().any(|kind| *kind != 0)
                }
                RemainingKind::Invalid => true,
                RemainingKind::Unknown => false,
            };
            if mismatch {
                diagnostics.push(error(
                    "SES-T0604",
                    "type.argument-kind-mismatch",
                    type_ref_span(argument),
                ));
            }
        }
    });
}

/// Spec 2.10: a value type applies every type argument its constructor
/// declares, so `Array`, `Either<Int>` and `Array<Int, Int>` are errors there.
/// Only a position that takes a type constructor (an `F<_>` argument, a
/// constraint argument) may leave arguments out. Aliases keep
/// their own `alias.arity-mismatch` check.
///
/// An alias is not an error here, but `open_aliases` gets each one that is
/// written with a `_` where a value type belongs, such as `Constant<_>`.
pub(super) fn collect_type_arity_diagnostics(
    resolved: &ResolvedModule,
    declarations: &[SurfaceDecl],
    diagnostics: &mut Vec<Diagnostic>,
    open_aliases: &mut BTreeSet<(usize, usize)>,
) {
    let mut binders = BinderKinds {
        resolved,
        arities: BTreeMap::new(),
    };
    walk_module_types(declarations, &mut binders);
    let mut positions = Positions {
        resolved,
        binders: &binders.arities,
        constructor: BTreeSet::new(),
        kind_checked: BTreeSet::new(),
    };
    walk_module_types(declarations, &mut positions);
    let Positions {
        constructor,
        kind_checked,
        ..
    } = positions;
    walk_module_types(declarations, &mut |type_ref: &TypeRef| {
        let TypeRef::Named {
            name,
            arguments,
            span,
        } = type_ref
        else {
            return;
        };
        let key = (span.start, span.end);
        if kind_checked.contains(&key) {
            return;
        }
        let holed = arguments
            .iter()
            .any(|argument| matches!(argument, TypeRef::Hole { .. }));
        let alias = type_target(resolved, *span)
            .and_then(|target| super::alias_parameters(resolved, target));
        if alias.is_some() {
            // `alias.arity-mismatch` reports a wrong number of arguments.
            if holed && !constructor.contains(&key) {
                open_aliases.insert(key);
            }
            return;
        }
        let Some(declared) = declared_arity(resolved, &binders.arities, name, *span) else {
            return;
        };
        let over_applied = arguments.len() > declared;
        let partial = arguments.len() < declared || holed;
        if over_applied || (partial && !constructor.contains(&key)) {
            diagnostics.push(error("SES-T0601", "type.arity-mismatch", *span));
        }
    });
}

/// Spec 2.10: the hole `_` only declares a type constructor parameter
/// (`M<_>`) or partly applies a type constructor (`Either<String, _>`, a
/// struct literal's explicit type argument). A `_` written where a value type
/// belongs, as in `let n: _ = 1` or `(Int, _)`, is an error at the `_`.
/// A `_` that is a type argument is left to `SES-T0601`.
pub(super) fn collect_value_type_hole_diagnostics(
    declarations: &[SurfaceDecl],
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut holes = ValueTypeHoles {
        allowed: BTreeSet::new(),
        found: Vec::new(),
    };
    walk_module_types(declarations, &mut holes);
    // An instance head names the types the instance is for, so a `_` there,
    // as in `instance Add<Box, Box, _>`, is a value type left out. Inside a
    // head argument, `Box<_>` still partly applies a constructor. The heads
    // that an `impl` writes for its `operator`s repeat the operator's
    // signature, which the walk above already checks.
    let operators = declarations
        .iter()
        .filter_map(|declaration| match declaration {
            SurfaceDecl::Impl { members, .. } => Some(members),
            _ => None,
        })
        .flatten()
        .map(|member| {
            let span = member.span();
            (span.start, span.end)
        })
        .collect::<BTreeSet<_>>();
    for declaration in declarations {
        if let SurfaceDecl::Instance {
            arguments, span, ..
        } = declaration
        {
            if !operators.contains(&(span.start, span.end)) {
                for argument in arguments {
                    walk_type(argument, &mut holes);
                }
            }
        }
    }
    diagnostics.extend(
        holes
            .found
            .into_iter()
            .map(|span| error("SES-T0606", "type.hole-in-value-type", span)),
    );
}

/// `walk_type` visits a node before its children, so a type argument or a
/// constructor position is marked allowed before it is visited itself.
struct ValueTypeHoles {
    allowed: BTreeSet<(usize, usize)>,
    found: Vec<ByteSpan>,
}

impl TypeAnnotationVisitor for ValueTypeHoles {
    fn visit_constructor_position(&mut self, type_ref: &TypeRef) {
        if let TypeRef::Hole { span } = type_ref {
            self.allowed.insert((span.start, span.end));
        }
    }

    fn visit_type(&mut self, type_ref: &TypeRef) {
        match type_ref {
            TypeRef::Named { arguments, .. } => {
                for argument in arguments {
                    if let TypeRef::Hole { span } = argument {
                        self.allowed.insert((span.start, span.end));
                    }
                }
            }
            TypeRef::Hole { span } if !self.allowed.contains(&(span.start, span.end)) => {
                self.found.push(*span);
            }
            _ => {}
        }
    }
}

/// Sorts named type arguments by what their position accepts.
struct Positions<'a> {
    resolved: &'a ResolvedModule,
    binders: &'a BTreeMap<SymbolId, u32>,
    /// Positions that accept a partly applied type constructor.
    constructor: BTreeSet<(usize, usize)>,
    /// Arguments of a nominal type or alias. Their kind check already reports
    /// a wrong number of arguments, so this check skips them.
    kind_checked: BTreeSet<(usize, usize)>,
}

impl TypeAnnotationVisitor for Positions<'_> {
    fn visit_constructor_position(&mut self, type_ref: &TypeRef) {
        if let TypeRef::Named { span, .. } = type_ref {
            self.constructor.insert((span.start, span.end));
        }
    }

    fn visit_type(&mut self, type_ref: &TypeRef) {
        let TypeRef::Named {
            arguments, span, ..
        } = type_ref
        else {
            return;
        };
        if arguments.is_empty() {
            return;
        }
        let target = type_target(self.resolved, *span);
        let already_checked = target.is_some_and(|target| {
            nominal_parameters(self.resolved, target).is_some()
                || super::alias_parameters(self.resolved, target).is_some()
        });
        let kinds = target
            .filter(|_| !already_checked)
            .and_then(|target| parameter_kinds(self.resolved, self.binders, target))
            .filter(|kinds| kinds.len() >= arguments.len());
        for (index, argument) in arguments.iter().enumerate() {
            let TypeRef::Named { span, .. } = argument else {
                continue;
            };
            let key = (span.start, span.end);
            if already_checked {
                self.kind_checked.insert(key);
            } else if kinds.as_ref().is_none_or(|kinds| kinds[index] > 0) {
                // An unknown owner may take a type constructor here.
                self.constructor.insert(key);
            }
        }
    }
}

fn declared_arity(
    resolved: &ResolvedModule,
    binders: &BTreeMap<SymbolId, u32>,
    name: &str,
    span: ByteSpan,
) -> Option<usize> {
    let target = type_target(resolved, span)?;
    let symbol = resolved.symbols.iter().find(|symbol| symbol.id == target)?;
    if symbol.kind == SymbolKind::TypeParameter {
        return binders.get(&target).map(|arity| *arity as usize);
    }
    super::named_type_arity(resolved, name, span).map(|arity| arity as usize)
}

struct BinderKinds<'a> {
    resolved: &'a ResolvedModule,
    arities: BTreeMap<SymbolId, u32>,
}

impl TypeAnnotationVisitor for BinderKinds<'_> {
    fn visit_type_parameters(&mut self, parameters: &[TypeParameter], origin: ByteSpan) {
        for symbol in
            self.resolved.symbols.iter().filter(|symbol| {
                symbol.kind == SymbolKind::TypeParameter && symbol.origin == origin
            })
        {
            if let Some(parameter) = parameters.iter().find(|p| p.name == symbol.spelling) {
                // Only the declaration that introduced this resolved binder
                // supplies its kind. Sibling and same-named nominal owners
                // retain separate SymbolIds.
                self.arities.insert(symbol.id, parameter.arity);
            }
        }
    }
}

enum RemainingKind {
    Known(Vec<u32>),
    Invalid,
    Unknown,
}

fn remaining_kind(
    resolved: &ResolvedModule,
    binders: &BTreeMap<SymbolId, u32>,
    type_ref: &TypeRef,
) -> RemainingKind {
    let TypeRef::Named {
        arguments, span, ..
    } = type_ref
    else {
        return match type_ref {
            TypeRef::Hole { .. } => RemainingKind::Unknown,
            _ => RemainingKind::Known(Vec::new()),
        };
    };
    let Some(target) = type_target(resolved, *span) else {
        return RemainingKind::Unknown;
    };
    let Some(parameters) = parameter_kinds(resolved, binders, target) else {
        return RemainingKind::Unknown;
    };
    if arguments.len() > parameters.len() {
        return RemainingKind::Invalid;
    }
    let remaining = arguments
        .iter()
        .zip(&parameters)
        .filter_map(|(argument, kind)| matches!(argument, TypeRef::Hole { .. }).then_some(*kind))
        .chain(parameters[arguments.len()..].iter().copied())
        .collect();
    RemainingKind::Known(remaining)
}

fn parameter_kinds(
    resolved: &ResolvedModule,
    binders: &BTreeMap<SymbolId, u32>,
    target: SymbolId,
) -> Option<Vec<u32>> {
    let symbol = resolved.symbols.iter().find(|symbol| symbol.id == target)?;
    if symbol.kind == SymbolKind::TypeParameter {
        // F<_, _> accepts two value types; it is not an arbitrary higher-kind
        // constructor merely because another declaration has the same arity.
        return binders.get(&target).map(|arity| vec![0; *arity as usize]);
    }
    if let Some(parameters) = nominal_parameters(resolved, target) {
        return Some(parameters.iter().map(|p| p.arity).collect());
    }
    if let Some(parameters) = super::alias_parameters(resolved, target) {
        return Some(parameters.iter().map(|p| p.arity).collect());
    }
    if let Some(name) = symbol.canonical.as_deref()?.strip_prefix("std/prelude::") {
        return crate::prelude::type_constructor_arity(name).map(|arity| vec![0; arity as usize]);
    }
    // Newtype constructors can be supplied as arguments, without broadening
    // this annotation check into newtype representation validation.
    resolved.declarations.iter().find_map(|declaration| {
        let SurfaceDecl::Newtype {
            name_span,
            type_parameters,
            ..
        } = declaration
        else {
            return None;
        };
        (*name_span == symbol.origin).then(|| type_parameters.iter().map(|p| p.arity).collect())
    })
}

fn nominal_parameters(resolved: &ResolvedModule, owner: SymbolId) -> Option<&[TypeParameter]> {
    let symbol = resolved.symbols.iter().find(|symbol| symbol.id == owner)?;
    if let Some(parameters) = resolved.declarations.iter().find_map(|declaration| {
        let (name_span, type_parameters) = match declaration {
            SurfaceDecl::Type {
                name_span,
                type_parameters,
                ..
            }
            | SurfaceDecl::Struct {
                name_span,
                type_parameters,
                ..
            } => (name_span, type_parameters),
            _ => return None,
        };
        (*name_span == symbol.origin).then_some(type_parameters.as_slice())
    }) {
        return Some(parameters);
    }
    resolved
        .imports
        .iter()
        .find(|import| {
            import.symbol == owner
                && import.export.namespace == "type"
                && matches!(
                    import.export.declaration_kind.as_deref(),
                    Some("type" | "opaque-type" | "struct" | "opaque-struct" | "newtype")
                )
        })
        .map(|import| import.export.scheme.type_parameters.as_slice())
}
