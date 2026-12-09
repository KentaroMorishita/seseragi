use seseragi_syntax::SurfaceDecl;

use super::DerivedInstanceIssue;

pub(super) fn unknown_trait_issues(resolved: &crate::ResolvedModule) -> Vec<DerivedInstanceIssue> {
    // A trait that exists in scope but is outside the derivable set gets its
    // own diagnostic, so a defined trait never reads as unresolved.
    let defined = |name: &str| {
        crate::prelude::trait_by_name(name).is_some()
            || resolved.symbols.iter().any(|symbol| {
                symbol.namespace == crate::SymbolNamespace::Trait && symbol.spelling == name
            })
    };
    let mut issues = Vec::new();
    for declaration in &resolved.declarations {
        let (deriving, primary, declaration_span) = match declaration {
            SurfaceDecl::Type {
                deriving,
                name_span,
                span,
                ..
            }
            | SurfaceDecl::Newtype {
                deriving,
                name_span,
                span,
                ..
            }
            | SurfaceDecl::Struct {
                deriving,
                name_span,
                span,
                ..
            } => (deriving, *name_span, *span),
            _ => continue,
        };
        issues.extend(
            deriving
                .iter()
                .filter(|trait_name| {
                    !crate::prelude::trait_by_name(trait_name)
                        .is_some_and(|trait_spec| trait_spec.deriving)
                })
                .map(|trait_name| {
                    if defined(trait_name) {
                        DerivedInstanceIssue::NonDerivableTrait {
                            trait_name: trait_name.clone(),
                            primary,
                            declaration: declaration_span,
                        }
                    } else {
                        DerivedInstanceIssue::UnknownTrait {
                            trait_name: trait_name.clone(),
                            primary,
                            declaration: declaration_span,
                        }
                    }
                }),
        );
    }
    issues
}
