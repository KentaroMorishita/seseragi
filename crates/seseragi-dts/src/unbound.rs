//! Exported declarations that the converter does not bind.
//!
//! Exported values, class members and enum members get no generated binding.
//! Spec 8.1 and 8.15 still require each of them in the conversion report as
//! "hand adapter required", so they are listed here instead of being dropped.

use crate::model::Span;
use tree_sitter::{Node, Parser};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnboundKind {
    /// `export declare const` / `let` / `var`.
    Value,
    /// A public constructor, method or property of an exported class.
    ClassMember,
    /// A member of an exported enum.
    EnumMember,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnboundExport {
    /// Dotted export path, such as `v`, `util.v` or `Counter.increment`.
    pub path: String,
    /// Path of the exported declaration that owns this item.
    pub owner: String,
    pub kind: UnboundKind,
    pub span: Span,
}

/// Lists the exported declarations of `source` that get no generated binding.
/// Syntax errors yield an empty list; the declaration parser reports them.
pub fn unbound_exports(source: &str) -> Vec<UnboundExport> {
    let mut parser = Parser::new();
    if parser
        .set_language(&tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into())
        .is_err()
    {
        return Vec::new();
    }
    let Some(tree) = parser.parse(source, None) else {
        return Vec::new();
    };
    if tree.root_node().has_error() {
        return Vec::new();
    }
    let mut output = Vec::new();
    collect_scope(tree.root_node(), source, "", &mut output);
    output.sort_by(|left, right| left.path.cmp(&right.path));
    output.dedup_by(|left, right| left.path == right.path);
    output
}

fn collect_scope(container: Node<'_>, source: &str, prefix: &str, output: &mut Vec<UnboundExport>) {
    // Mirrors `parser::parse_scope`: without an explicit export list or
    // default export, an ambient scope exports every declaration.
    let mut cursor = container.walk();
    let children = container.named_children(&mut cursor).collect::<Vec<_>>();
    let explicit_export_list = children.iter().any(|child| {
        child.kind() == "export_statement"
            && (child.child_by_field_name("declaration").is_none()
                || (0..child.child_count())
                    .filter_map(|index| child.child(index))
                    .any(|token| token.kind() == "default"))
    });
    for child in children {
        if child.kind() == "export_statement" {
            let default = (0..child.child_count())
                .filter_map(|index| child.child(index))
                .any(|token| token.kind() == "default");
            if let (false, Some(declaration)) = (default, child.child_by_field_name("declaration"))
            {
                collect_declaration(declaration, source, prefix, output);
            }
        } else if !explicit_export_list {
            collect_declaration(child, source, prefix, output);
        }
    }
}

fn collect_declaration(
    node: Node<'_>,
    source: &str,
    prefix: &str,
    output: &mut Vec<UnboundExport>,
) {
    let node = if node.kind() == "ambient_declaration" {
        match node.named_child(0) {
            Some(inner) => inner,
            None => return,
        }
    } else {
        node
    };
    match node.kind() {
        "lexical_declaration" | "variable_declaration" => {
            let mut cursor = node.walk();
            for declarator in node.named_children(&mut cursor) {
                if declarator.kind() != "variable_declarator" {
                    continue;
                }
                let Some(name) = declarator.child_by_field_name("name") else {
                    continue;
                };
                if name.kind() != "identifier" {
                    continue;
                }
                let path = format!("{prefix}{}", text(name, source));
                output.push(UnboundExport {
                    owner: path.clone(),
                    path,
                    kind: UnboundKind::Value,
                    span: Span::from_node(declarator),
                });
            }
        }
        "class_declaration" | "abstract_class_declaration" => {
            let (Some(name), Some(body)) = (
                node.child_by_field_name("name"),
                node.child_by_field_name("body"),
            ) else {
                return;
            };
            let owner = format!("{prefix}{}", text(name, source));
            let mut cursor = body.walk();
            for member in body.named_children(&mut cursor) {
                let mut modifiers = member.walk();
                let hidden = member.named_children(&mut modifiers).any(|modifier| {
                    modifier.kind() == "accessibility_modifier"
                        && matches!(text(modifier, source), "private" | "protected")
                });
                let Some(member_name) = member.child_by_field_name("name") else {
                    continue;
                };
                if hidden || member_name.kind() == "private_property_identifier" {
                    continue;
                }
                output.push(UnboundExport {
                    path: format!("{owner}.{}", unquote(text(member_name, source))),
                    owner: owner.clone(),
                    kind: UnboundKind::ClassMember,
                    span: Span::from_node(member),
                });
            }
        }
        "enum_declaration" => {
            let (Some(name), Some(body)) = (
                node.child_by_field_name("name"),
                node.child_by_field_name("body"),
            ) else {
                return;
            };
            let owner = format!("{prefix}{}", text(name, source));
            let mut cursor = body.walk();
            for member in body.named_children(&mut cursor) {
                let member_name = match member.kind() {
                    "enum_assignment" => match member.child_by_field_name("name") {
                        Some(name) => name,
                        None => continue,
                    },
                    "property_identifier" | "string" => member,
                    _ => continue,
                };
                output.push(UnboundExport {
                    path: format!("{owner}.{}", unquote(text(member_name, source))),
                    owner: owner.clone(),
                    kind: UnboundKind::EnumMember,
                    span: Span::from_node(member),
                });
            }
        }
        "internal_module" => {
            let (Some(name), Some(body)) = (
                node.child_by_field_name("name"),
                node.child_by_field_name("body"),
            ) else {
                return;
            };
            let prefix = format!("{prefix}{}.", unquote(text(name, source)));
            collect_scope(body, source, &prefix, output);
        }
        _ => {}
    }
}

fn text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    &source[node.byte_range()]
}

fn unquote(value: &str) -> String {
    value
        .strip_prefix(['"', '\''])
        .and_then(|inner| inner.strip_suffix(['"', '\'']))
        .unwrap_or(value)
        .to_owned()
}
