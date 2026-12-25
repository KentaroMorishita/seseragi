//! A public declaration cannot name a private type or trait in the part that
//! other modules see (spec 6.4).

use super::{error, local_aliases, type_target, walk_requirement, walk_type, LocalAlias};
use crate::{ResolvedModule, SymbolId, SymbolNamespace};
use seseragi_syntax::{
    ByteRange, ByteSpan, Diagnostic, RelatedDiagnostic, SurfaceConstraint, SurfaceDecl,
    SurfaceForeignMember, SurfaceImplMember, SurfaceMethod, SurfaceParameter, TypeRef, Visibility,
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn collect(resolved: &ResolvedModule, diagnostics: &mut Vec<Diagnostic>) {
    let module = Module {
        resolved,
        aliases: local_aliases(resolved),
        private_types: private_types(resolved),
        private_traits: private_traits(resolved),
    };
    for declaration in &resolved.declarations {
        module.declaration(declaration, diagnostics);
    }
    for foreign in &resolved.foreign_modules {
        if foreign.visibility == Visibility::Public {
            for member in &foreign.members {
                module.foreign_member(member, diagnostics);
            }
        }
    }
}

/// The name and the declaration of each of `types` that is private.
pub(crate) fn private_type_origins(
    resolved: &ResolvedModule,
    types: &BTreeSet<SymbolId>,
) -> Vec<(String, ByteSpan)> {
    if types.is_empty() {
        return Vec::new();
    }
    let private = private_types(resolved);
    resolved
        .symbols
        .iter()
        .filter(|symbol| types.contains(&symbol.id))
        .filter(|symbol| private.contains(&(symbol.origin.start, symbol.origin.end)))
        .map(|symbol| (symbol.spelling.clone(), symbol.origin))
        .collect()
}

struct Module<'a> {
    resolved: &'a ResolvedModule,
    aliases: BTreeMap<SymbolId, LocalAlias<'a>>,
    private_types: BTreeSet<(usize, usize)>,
    private_traits: BTreeSet<(usize, usize)>,
}

/// The names of private types and traits that one declaration shows, each
/// reported where it is written first.
struct Exposure<'m, 'a> {
    module: &'m Module<'a>,
    reported: BTreeSet<SymbolId>,
    message_key: &'static str,
    /// The name of an `effect fn`.
    name: Option<ByteRange>,
    diagnostics: &'m mut Vec<Diagnostic>,
}

impl<'a> Module<'a> {
    fn declaration(&self, declaration: &SurfaceDecl, diagnostics: &mut Vec<Diagnostic>) {
        let mut shown = Exposure {
            module: self,
            reported: BTreeSet::new(),
            message_key: "visibility.private-type-exposure",
            name: None,
            diagnostics,
        };
        match declaration {
            SurfaceDecl::Let {
                visibility: Visibility::Public,
                type_ref,
                ..
            } => shown.types(type_ref),
            SurfaceDecl::Fn {
                visibility: Visibility::Public,
                parameters,
                return_type,
                constraints,
                ..
            }
            | SurfaceDecl::Operator {
                visibility: Visibility::Public,
                parameters,
                return_type,
                constraints,
                ..
            } => shown.signature(parameters, return_type, constraints),
            SurfaceDecl::EffectFn {
                visibility: Visibility::Public,
                name_span,
                parameters,
                return_type,
                requirements,
                failure,
                constraints,
                ..
            } => {
                shown.name = Some(ByteRange {
                    start: name_span.start,
                    end: name_span.end,
                });
                shown.types(parameters.iter().map(|parameter| &parameter.type_ref));
                shown.types(return_type);
                for requirement in requirements {
                    walk_requirement(requirement, &mut |type_ref: &TypeRef| {
                        shown.named(type_ref);
                    });
                }
                shown.types(failure);
                shown.constraints(constraints);
            }
            SurfaceDecl::Alias {
                visibility: Visibility::Public,
                target,
                ..
            } => {
                shown.message_key = "alias.private-type-exposure";
                shown.types([target]);
            }
            SurfaceDecl::Newtype {
                visibility: Visibility::Public,
                opaque: false,
                representation,
                ..
            } => shown.types([representation]),
            SurfaceDecl::Type {
                visibility: Visibility::Public,
                opaque: false,
                variants,
                ..
            } => shown.types(
                variants
                    .iter()
                    .filter_map(|variant| variant.payload.as_ref()),
            ),
            SurfaceDecl::Struct {
                visibility: Visibility::Public,
                opaque: false,
                fields,
                ..
            } => shown.types(fields.iter().map(|field| &field.type_ref)),
            SurfaceDecl::Trait {
                visibility: Visibility::Public,
                constraints,
                methods,
                ..
            } => {
                shown.constraints(constraints);
                for method in methods {
                    shown.method(method);
                }
            }
            // Other modules cannot reach the methods of a private type.
            SurfaceDecl::Impl {
                target,
                constraints,
                members,
                ..
            } if !self.shows_private_type(target) => {
                let mut public = members
                    .iter()
                    .filter(|member| member_visibility(member) == Visibility::Public)
                    .peekable();
                if public.peek().is_some() {
                    shown.constraints(constraints);
                }
                for member in public {
                    match member {
                        SurfaceImplMember::Method { method, .. } => shown.method(method),
                        SurfaceImplMember::Operator {
                            parameters,
                            return_type,
                            ..
                        } => shown.signature(parameters, return_type, &[]),
                    }
                }
            }
            _ => {}
        }
    }

    fn foreign_member(&self, member: &SurfaceForeignMember, diagnostics: &mut Vec<Diagnostic>) {
        let mut shown = Exposure {
            module: self,
            reported: BTreeSet::new(),
            message_key: "visibility.private-type-exposure",
            name: None,
            diagnostics,
        };
        match member {
            SurfaceForeignMember::Function {
                parameters,
                return_type,
                ..
            } => shown.signature(parameters, return_type, &[]),
            SurfaceForeignMember::Value { type_ref, .. } => shown.types([type_ref]),
            SurfaceForeignMember::OpaqueType { .. } => {}
            SurfaceForeignMember::Namespace { members, .. } => {
                for member in members {
                    self.foreign_member(member, shown.diagnostics);
                }
            }
        }
    }

    fn shows_private_type(&self, type_ref: &TypeRef) -> bool {
        let mut found = false;
        walk_type(type_ref, &mut |type_ref: &TypeRef| {
            found |= self.private_type(type_ref, &mut BTreeSet::new()).is_some();
        });
        found
    }

    /// The private type that the name of `type_ref` stands for. A private
    /// alias is transparent, so the type it stands for counts instead. A
    /// public alias has an error of its own.
    fn private_type(
        &self,
        type_ref: &TypeRef,
        visited: &mut BTreeSet<SymbolId>,
    ) -> Option<(SymbolId, ByteSpan)> {
        let TypeRef::Named { span, .. } = type_ref else {
            return None;
        };
        let target = type_target(self.resolved, *span)?;
        if let Some(alias) = self.aliases.get(&target) {
            if alias.visibility == Visibility::Public || !visited.insert(target) {
                return None;
            }
            let mut found = None;
            walk_type(alias.target, &mut |type_ref: &TypeRef| {
                if found.is_none() {
                    found = self.private_type(type_ref, visited);
                }
            });
            visited.remove(&target);
            return found;
        }
        let origin = self.origin(target)?;
        self.private_types
            .contains(&(origin.start, origin.end))
            .then_some((target, origin))
    }

    fn private_trait(&self, constraint: &SurfaceConstraint) -> Option<(SymbolId, ByteSpan)> {
        let target = self
            .resolved
            .references
            .iter()
            .find(|reference| {
                reference.namespace == SymbolNamespace::Trait
                    && reference.origin == constraint.name_span
            })?
            .target?;
        let origin = self.origin(target)?;
        self.private_traits
            .contains(&(origin.start, origin.end))
            .then_some((target, origin))
    }

    fn origin(&self, symbol: SymbolId) -> Option<ByteSpan> {
        self.resolved
            .symbols
            .iter()
            .find(|candidate| candidate.id == symbol)
            .map(|symbol| symbol.origin)
    }
}

impl Exposure<'_, '_> {
    fn types<'t>(&mut self, types: impl IntoIterator<Item = &'t TypeRef>) {
        for type_ref in types {
            walk_type(type_ref, &mut |type_ref: &TypeRef| self.named(type_ref));
        }
    }

    fn named(&mut self, type_ref: &TypeRef) {
        let TypeRef::Named { span, .. } = type_ref else {
            return;
        };
        if let Some((symbol, origin)) = self.module.private_type(type_ref, &mut BTreeSet::new()) {
            self.report(self.message_key, *span, symbol, origin);
        }
    }

    fn constraints(&mut self, constraints: &[SurfaceConstraint]) {
        for constraint in constraints {
            if let Some((symbol, origin)) = self.module.private_trait(constraint) {
                self.report(
                    "visibility.private-trait-exposure",
                    constraint.name_span,
                    symbol,
                    origin,
                );
            }
            self.types(&constraint.arguments);
        }
    }

    fn signature(
        &mut self,
        parameters: &[SurfaceParameter],
        return_type: &TypeRef,
        constraints: &[SurfaceConstraint],
    ) {
        self.types(parameters.iter().map(|parameter| &parameter.type_ref));
        self.types([return_type]);
        self.constraints(constraints);
    }

    fn method(&mut self, method: &SurfaceMethod) {
        self.signature(&method.parameters, &method.return_type, &method.constraints);
    }

    fn report(&mut self, message_key: &str, span: ByteSpan, symbol: SymbolId, declared: ByteSpan) {
        if !self.reported.insert(symbol) {
            return;
        }
        let mut diagnostic = error("SES-T0603", message_key, span);
        diagnostic.related.push(RelatedDiagnostic {
            source: None,
            message: "declared without `pub` here".to_owned(),
            primary: ByteRange {
                start: declared.start,
                end: declared.end,
            },
        });
        // The check of an inferred contract reports the type at the name of the
        // function. The place where the type is written says more.
        let declared = diagnostic.related[0].primary;
        self.diagnostics.retain(|other| {
            Some(other.primary) != self.name
                || other.message_key != message_key
                || other
                    .related
                    .iter()
                    .all(|related| related.primary != declared)
        });
        self.diagnostics.push(diagnostic);
    }
}

fn member_visibility(member: &SurfaceImplMember) -> Visibility {
    match member {
        SurfaceImplMember::Method { visibility, .. }
        | SurfaceImplMember::Operator { visibility, .. } => *visibility,
    }
}

fn private_types(resolved: &ResolvedModule) -> BTreeSet<(usize, usize)> {
    let mut names = resolved
        .declarations
        .iter()
        .filter_map(|declaration| match declaration {
            SurfaceDecl::Type {
                visibility: Visibility::Private,
                name_span,
                ..
            }
            | SurfaceDecl::Newtype {
                visibility: Visibility::Private,
                name_span,
                ..
            }
            | SurfaceDecl::Struct {
                visibility: Visibility::Private,
                name_span,
                ..
            } => Some((name_span.start, name_span.end)),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    for foreign in &resolved.foreign_modules {
        if foreign.visibility == Visibility::Private {
            foreign_types(&foreign.members, &mut names);
        }
    }
    names
}

fn foreign_types(members: &[SurfaceForeignMember], names: &mut BTreeSet<(usize, usize)>) {
    for member in members {
        match member {
            SurfaceForeignMember::OpaqueType { name_span, .. } => {
                names.insert((name_span.start, name_span.end));
            }
            SurfaceForeignMember::Namespace { members, .. } => foreign_types(members, names),
            _ => {}
        }
    }
}

fn private_traits(resolved: &ResolvedModule) -> BTreeSet<(usize, usize)> {
    resolved
        .declarations
        .iter()
        .filter_map(|declaration| match declaration {
            SurfaceDecl::Trait {
                visibility: Visibility::Private,
                name_span,
                ..
            } => Some((name_span.start, name_span.end)),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    const PRELUDE: &str = "struct Pr { a: Int }\nalias Al = Pr\nalias Plain = Int\n\
        trait Pt<X> { fn m x: X -> Int }\npub struct St { n: Int }\n";

    fn exposed(line: &str) -> Vec<(String, String)> {
        let source = format!("{PRELUDE}{line}\n");
        crate::semantic_diagnostics("artifact/exposure/main.ssrg", &source)
            .diagnostics
            .into_iter()
            .filter(|diagnostic| diagnostic.code == "SES-T0603")
            .map(|diagnostic| {
                (
                    diagnostic.message_key,
                    source[diagnostic.primary.start..diagnostic.primary.end].to_owned(),
                )
            })
            .collect()
    }

    #[test]
    fn a_contract_that_is_left_out_cannot_show_a_private_type() {
        let key = "visibility.private-type-exposure".to_owned();
        for (line, name) in [
            ("pub effect fn e = succeed $ Pr { a: 1 }", "e"),
            ("pub effect fn e = fail $ Pr { a: 1 }", "e"),
            ("pub effect fn e = succeed [Just (Pr { a: 1 })]", "e"),
            ("pub effect fn e = do { _ <- println \"a\" |> mapError (\\_ -> Pr { a: 1 })\n  succeed () }", "e"),
            ("effect fn raw -> Int fails Pr = succeed 1\npub effect fn e = raw ()", "e"),
            ("pub effect fn e p: Pr = succeed p", "Pr"),
        ] {
            assert_eq!(exposed(line), [(key.clone(), name.to_owned())], "{line}");
        }
        for line in [
            "effect fn e = succeed $ Pr { a: 1 }",
            "pub effect fn e = succeed $ (Pr { a: 1 }).a",
            "pub effect fn e = succeed $ St { n: 1 }",
            "pub effect fn e = do { let p = Pr { a: 1 }\n  succeed p.a }",
        ] {
            assert_eq!(exposed(line), [], "{line}");
        }
    }

    #[test]
    fn a_public_declaration_cannot_show_a_private_type() {
        for (line, name) in [
            ("pub fn f p: Pr -> Int = 1", "Pr"),
            ("pub fn f x: Int -> Pr = Pr { a: x }", "Pr"),
            ("pub fn f x: Pr -> Pr = x", "Pr"),
            ("pub let l: Array<Pr> = []", "Pr"),
            ("pub struct Sh { p: Pr }", "Pr"),
            ("pub type Ty = | V Pr", "Pr"),
            ("pub newtype Nt = Pr", "Pr"),
            ("pub trait Tr<X> { fn t x: X -> Pr }", "Pr"),
            ("impl St { pub fn g self: St -> Pr = Pr { a: 1 } }", "Pr"),
            ("pub effect fn e -> Unit fails Pr = succeed ()", "Pr"),
            ("pub effect fn e -> Unit with thing: Pr = succeed ()", "Pr"),
            ("pub fn h x: Al -> Int = 1", "Al"),
        ] {
            assert_eq!(
                exposed(line),
                [(
                    "visibility.private-type-exposure".to_owned(),
                    name.to_owned()
                )],
                "{line}"
            );
        }
        assert_eq!(
            exposed("pub alias Shown = Al"),
            [("alias.private-type-exposure".to_owned(), "Al".to_owned())]
        );
    }

    #[test]
    fn a_public_declaration_cannot_show_a_private_trait() {
        for line in [
            "pub fn f<X> x: X -> Int where Pt<X> = 1",
            "pub trait Tr<X> where Pt<X> { fn t x: X -> Int }",
        ] {
            assert_eq!(
                exposed(line),
                [(
                    "visibility.private-trait-exposure".to_owned(),
                    "Pt".to_owned()
                )],
                "{line}"
            );
        }
    }

    #[test]
    fn a_foreign_type_follows_the_visibility_of_its_block() {
        let source = |types: &str, function: &str| {
            format!(
                "{types}foreign \"typescript\" from \"./host\" {{\n  opaque type Handle\n}}\n\
                 {function}fn same x: Handle -> Handle = x\n"
            )
        };
        assert_eq!(
            exposed(&source("", "pub ")),
            [(
                "visibility.private-type-exposure".to_owned(),
                "Handle".to_owned()
            )]
        );
        assert_eq!(exposed(&source("pub ", "pub ")), []);
        assert_eq!(exposed(&source("", "")), []);
    }

    #[test]
    fn hidden_and_private_parts_may_use_a_private_type() {
        for line in [
            "fn f p: Pr -> Int = 1",
            "pub fn f x: Plain -> Int = x",
            "pub fn f x: Int -> Int = { let p = Pr { a: x }\n p.a }",
            "pub opaque struct Sh { p: Pr }",
            "pub opaque type Ty = | V Pr",
            "pub opaque newtype Nt = Pr",
            "impl St { fn g self: St -> Pr = Pr { a: 1 } }",
            "impl Pr { pub fn g self: Pr -> Pr = self }",
            "instance Pt<Pr> { fn m x: Pr -> Int = x.a }",
        ] {
            assert_eq!(exposed(line), [], "{line}");
        }
    }
}
