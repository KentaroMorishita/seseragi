use crate::{lex, parse_surface_ast, ByteSpan, SurfaceDecl, TokenKind, TypeRef};

#[derive(Clone, Debug)]
struct DocLine {
    text: String,
    content_start: usize,
    line_start: usize,
    line_end: usize,
    module: bool,
}

/// What a document comment is written on.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DocumentSubject {
    Module,
    Declaration,
    /// An `impl` block of the named type.
    Impl {
        target: String,
    },
    /// An operator of an `impl` block, which declares an instance.
    ImplOperator,
    Instance,
    InstanceMember {
        instance: ByteSpan,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DocumentComment {
    pub subject: DocumentSubject,
    /// None denotes a module comment. Other ranges are exact declaration
    /// regions, shared with interface/member metadata rather than name joins.
    pub declaration: Option<ByteSpan>,
    pub declaration_name: String,
    pub markdown: String,
    pub comment_range: ByteSpan,
    line_origins: Vec<usize>,
}

impl DocumentComment {
    pub fn original_offset(&self, offset: usize) -> usize {
        let before = &self.markdown.as_bytes()[..offset.min(self.markdown.len())];
        let line = before.iter().filter(|byte| **byte == b'\n').count();
        let column = before.len()
            - before
                .iter()
                .rposition(|byte| *byte == b'\n')
                .map_or(0, |index| index + 1);
        self.line_origins
            .get(line)
            .copied()
            .unwrap_or(self.comment_range.start)
            + column
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DocumentComments {
    pub comments: Vec<DocumentComment>,
    pub unattached: Vec<ByteSpan>,
}

pub fn extract_document_comments(source_name: impl Into<String>, source: &str) -> DocumentComments {
    let source_name = source_name.into();
    let surface = parse_surface_ast(source_name.clone(), source);
    let first_significant = lex(source_name.clone(), source)
        .tokens
        .into_iter()
        .find(|token| {
            !matches!(
                token.kind,
                TokenKind::TriviaSpace
                    | TokenKind::TriviaNewline
                    | TokenKind::TriviaComment
                    | TokenKind::Eof
            )
        })
        .map_or(source.len(), |token| token.start);
    let mut regions = surface
        .declarations
        .iter()
        .map(|declaration| {
            let subject = match declaration {
                SurfaceDecl::Impl { target, .. } => DocumentSubject::Impl {
                    target: match target {
                        TypeRef::Named { name, .. } => name.clone(),
                        _ => type_text(source, target),
                    },
                },
                SurfaceDecl::Instance { .. } => DocumentSubject::Instance,
                _ => DocumentSubject::Declaration,
            };
            (
                declaration.span(),
                declaration_name(source, declaration),
                subject,
            )
        })
        .collect::<Vec<_>>();
    for declaration in &surface.declarations {
        match declaration {
            SurfaceDecl::Trait { name, methods, .. } => {
                regions.extend(methods.iter().map(|method| {
                    (
                        method.span,
                        format!("{name}.{}", method.name),
                        DocumentSubject::Declaration,
                    )
                }))
            }
            SurfaceDecl::Impl {
                target, members, ..
            } => {
                let owner = match target {
                    TypeRef::Named { name, .. } => name.clone(),
                    _ => declaration_name(source, declaration),
                };
                regions.extend(members.iter().map(|member| match member {
                    crate::SurfaceImplMember::Method { method, .. } => (
                        method.span,
                        format!("{owner}.{}", method.name),
                        DocumentSubject::Declaration,
                    ),
                    crate::SurfaceImplMember::Operator { span, spelling, .. } => (
                        *span,
                        format!("{owner}.({spelling})"),
                        DocumentSubject::ImplOperator,
                    ),
                }));
            }
            SurfaceDecl::Instance { methods, span, .. } => {
                let owner = declaration_name(source, declaration);
                regions.extend(methods.iter().map(|method| {
                    (
                        method.span,
                        format!("{owner}.{}", method.name),
                        DocumentSubject::InstanceMember { instance: *span },
                    )
                }));
            }
            _ => {}
        }
    }
    fn foreign(
        members: &[crate::SurfaceForeignMember],
        owner: &str,
        regions: &mut Vec<(ByteSpan, String, DocumentSubject)>,
    ) {
        for member in members {
            let (span, name) = match member {
                crate::SurfaceForeignMember::Function { span, name, .. }
                | crate::SurfaceForeignMember::Value { span, name, .. }
                | crate::SurfaceForeignMember::OpaqueType { span, name, .. }
                | crate::SurfaceForeignMember::Namespace { span, name, .. } => (*span, name),
            };
            let name = if owner.is_empty() {
                name.clone()
            } else {
                format!("{owner}.{name}")
            };
            regions.push((span, name.clone(), DocumentSubject::Declaration));
            if let crate::SurfaceForeignMember::Namespace { members, .. } = member {
                foreign(members, &name, regions);
            }
        }
    }
    for module in &surface.foreign_modules {
        foreign(&module.members, "", &mut regions);
    }
    regions.sort_by_key(|(span, ..)| (span.start, span.end));
    let mut result = DocumentComments::default();
    for group in document_groups(source_name.clone(), source) {
        let first = &group[0];
        let last = group.last().unwrap();
        let range = ByteSpan {
            start: first.line_start,
            end: last.line_end,
        };
        let (declaration, declaration_name, subject) = if first.module {
            if first.line_start > first_significant {
                result.unattached.push(range);
                continue;
            }
            (None, "<module>".to_owned(), DocumentSubject::Module)
        } else {
            let attached = regions.iter().find(|(span, ..)| {
                span.start >= last.line_end
                    && source[last.line_end..span.start]
                        .chars()
                        .all(crate::unicode::is_whitespace)
                    && source[last.line_end..span.start].matches('\n').count() <= 1
            });
            let Some((span, name, subject)) = attached else {
                result.unattached.push(range);
                continue;
            };
            (Some(*span), name.clone(), subject.clone())
        };
        result.comments.push(DocumentComment {
            subject,
            declaration,
            declaration_name,
            markdown: group
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            comment_range: range,
            line_origins: group.iter().map(|line| line.content_start).collect(),
        });
    }
    result
}

fn document_groups(source_name: String, source: &str) -> Vec<Vec<DocLine>> {
    let tokens = lex(source_name.clone(), source);
    let mut lines = Vec::new();
    for token in tokens
        .tokens
        .iter()
        .filter(|token| token.kind == TokenKind::TriviaComment)
    {
        let (prefix, module) = if token.raw.starts_with("///") {
            ("///", false)
        } else if token.raw.starts_with("//!") {
            ("//!", true)
        } else {
            continue;
        };
        let mut content_start = token.start + prefix.len();
        if source.as_bytes().get(content_start) == Some(&b' ') {
            content_start += 1;
        }
        lines.push(DocLine {
            text: source[content_start..token.end].to_owned(),
            content_start,
            line_start: token.start,
            line_end: token.end,
            module,
        });
    }

    let mut groups: Vec<Vec<DocLine>> = Vec::new();
    for line in lines {
        let continues = groups
            .last()
            .and_then(|group| group.last())
            .is_some_and(|previous| {
                previous.module == line.module
                    && source[previous.line_end..line.line_start]
                        .bytes()
                        .filter(|byte| *byte == b'\n')
                        .count()
                        == 1
                    && source[previous.line_end..line.line_start]
                        .chars()
                        .all(crate::unicode::is_whitespace)
            });
        if continues {
            groups.last_mut().unwrap().push(line);
        } else {
            groups.push(vec![line]);
        }
    }

    groups
}

fn declaration_name(source: &str, declaration: &SurfaceDecl) -> String {
    match declaration {
        SurfaceDecl::Let { pattern, .. } => pattern
            .bindings()
            .first()
            .map(|binding| binding.name.clone())
            .unwrap_or_else(|| "<pattern>".to_owned()),
        SurfaceDecl::EffectFn { name, .. }
        | SurfaceDecl::Fn { name, .. }
        | SurfaceDecl::Newtype { name, .. }
        | SurfaceDecl::Alias { name, .. }
        | SurfaceDecl::Type { name, .. }
        | SurfaceDecl::Struct { name, .. }
        | SurfaceDecl::Trait { name, .. } => name.clone(),
        SurfaceDecl::Operator { spelling, .. } => spelling.clone(),
        SurfaceDecl::Impl { target, .. } => format!("<impl {}>", type_text(source, target)),
        SurfaceDecl::Instance {
            trait_name,
            arguments,
            ..
        } => {
            let arguments = arguments
                .iter()
                .map(|argument| type_text(source, argument))
                .collect::<Vec<_>>();
            format!("<instance {trait_name}<{}>>", arguments.join(", "))
        }
    }
}

/// The type as it is written, on one line.
fn type_text(source: &str, type_ref: &TypeRef) -> String {
    let span = match type_ref {
        TypeRef::Named { span, .. }
        | TypeRef::Hole { span }
        | TypeRef::Record { span, .. }
        | TypeRef::Tuple { span, .. }
        | TypeRef::Function { span, .. }
        | TypeRef::RequirementMerge { span, .. } => span,
    };
    source[span.start..span.end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_impl_and_instance_comments_after_what_they_implement() {
        let source = concat!(
            "pub struct Box<A> { value: A }\n",
            "/// Methods.\nimpl<A> Box<A> {\n",
            "  /// Adds.\n  pub operator + self -> other: Box<A> -> Box<A> = other\n}\n",
            "/// Shown.\ninstance<A> Show<Box<A>> where Show<A> {\n",
            "  /// Member.\n  fn show self: Box<A> -> String = \"box\"\n}\n",
        );
        let comments = extract_document_comments("api.ssrg", source);
        assert_eq!(comments.unattached, []);
        let found = comments
            .comments
            .iter()
            .map(|comment| (comment.declaration_name.as_str(), &comment.subject))
            .collect::<Vec<_>>();
        let instance = comments.comments[2].declaration.unwrap();
        assert_eq!(
            found,
            [
                (
                    "<impl Box<A>>",
                    &DocumentSubject::Impl {
                        target: "Box".to_owned()
                    }
                ),
                ("Box.(+)", &DocumentSubject::ImplOperator),
                ("<instance Show<Box<A>>>", &DocumentSubject::Instance),
                (
                    "<instance Show<Box<A>>>.show",
                    &DocumentSubject::InstanceMember { instance }
                ),
            ]
        );
    }

    #[test]
    fn keeps_document_comment_regions_and_utf8_link_offsets_for_members() {
        let source = concat!(
            "//! Module 🙂\n",
            "/// Function [current].\n",
            "pub deprecated \"Use current\" fn old -> Int = 1\n",
            "pub trait Render<A> {\n",
            "  /// Trait member.\n",
            "  deprecated \"Use render\" fn old value: A -> String\n",
            "}\n",
            "pub struct Box { value: Int }\n",
            "impl Box {\n",
            "  /// Inherent member.\n",
            "  pub deprecated \"Use read\" fn old self: Box -> Int = self.value\n",
            "}\n",
            "pub foreign \"typescript\" from \"./host.js\" {\n",
            "  /// Foreign member.\n",
            "  deprecated \"Use fresh\" pure fn oldHost -> String\n",
            "}\n",
            "/// Detached.\n\nfn current -> Int = 2\n",
            "//! Misplaced module.\n",
        );
        let comments = extract_document_comments("λ/api.ssrg", source);
        assert_eq!(comments.comments.len(), 5, "{comments:#?}");
        assert_eq!(comments.unattached.len(), 2);
        assert!(comments.comments[0].declaration.is_none());
        for comment in comments.comments.iter().skip(1) {
            let region = comment.declaration.unwrap();
            assert!(source[region.start..region.end].contains("deprecated"));
            assert!(!source[region.start..region.end].starts_with("///"));
        }
        let function = &comments.comments[1];
        let label = function.markdown.find("[current]").unwrap();
        assert_eq!(
            &source[function.original_offset(label)
                ..function.original_offset(label + "[current]".len())],
            "[current]"
        );
    }
}
