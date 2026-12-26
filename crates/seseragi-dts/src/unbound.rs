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
    /// `export * from "./m"` or `export { v } from "./m"`.
    Reexport,
    /// `export = value`.
    ExportAssignment,
    /// `declare module "m" {}`.
    AmbientModule,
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
    let mut local = Vec::new();
    let mut aliases = Vec::new();
    for child in children {
        if child.kind() == "export_statement" {
            let default = (0..child.child_count())
                .filter_map(|index| child.child(index))
                .any(|token| token.kind() == "default");
            match (default, child.child_by_field_name("declaration")) {
                (false, Some(declaration)) => {
                    collect_declaration(declaration, source, prefix, output)
                }
                (false, None) => {
                    collect_unsupported_export(child, source, prefix, output);
                    collect_aliases(child, source, &mut aliases)
                }
                (true, None) => {
                    if let Some(value) = child
                        .child_by_field_name("value")
                        .filter(|value| value.kind() == "identifier")
                    {
                        aliases.push((text(value, source).to_owned(), "default".to_owned()));
                    }
                }
                _ => {}
            }
        } else if let Some(name) = ambient_module(child) {
            let path = format!("{prefix}module {}", text(name, source));
            output.push(UnboundExport {
                owner: path.clone(),
                path,
                kind: UnboundKind::AmbientModule,
                span: Span::from_node(name),
            });
        } else if explicit_export_list {
            collect_declaration(child, source, "", &mut local);
        } else {
            collect_declaration(child, source, prefix, output);
        }
    }
    // `declare const v: T; export { v as w };` exports the local item as `w`.
    for (name, alias) in aliases {
        for item in local.iter().filter(|item| item.owner == name) {
            let owner = format!("{prefix}{alias}");
            output.push(UnboundExport {
                path: format!("{owner}{}", &item.path[name.len()..]),
                owner,
                kind: item.kind,
                span: item.span,
            });
        }
    }
}

/// The quoted name of `declare module "m" {}`.
fn ambient_module(node: Node<'_>) -> Option<Node<'_>> {
    let node = if node.kind() == "ambient_declaration" {
        node.named_child(0)?
    } else {
        node
    };
    (node.kind() == "module")
        .then(|| node.child_by_field_name("name"))
        .flatten()
        .filter(|name| name.kind() == "string")
}

/// Exports that name no declaration of this file.
fn collect_unsupported_export(
    export: Node<'_>,
    source: &str,
    prefix: &str,
    output: &mut Vec<UnboundExport>,
) {
    let assignment = (0..export.child_count())
        .filter_map(|index| export.child(index))
        .any(|token| token.kind() == "=");
    let kind = if export.child_by_field_name("source").is_some() {
        UnboundKind::Reexport
    } else if assignment {
        UnboundKind::ExportAssignment
    } else {
        return;
    };
    let statement = text(export, source)
        .trim_end_matches(';')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let path = format!("{prefix}{statement}");
    output.push(UnboundExport {
        owner: path.clone(),
        path,
        kind,
        span: Span::from_node(export),
    });
}

fn collect_aliases(export: Node<'_>, source: &str, output: &mut Vec<(String, String)>) {
    // A re-export from another module (`export { v } from "./m"`) names that
    // module's declarations, not the local ones.
    if export.child_by_field_name("source").is_some() {
        return;
    }
    let Some(clause) = export.named_child(0) else {
        return;
    };
    if clause.kind() != "export_clause" {
        return;
    }
    let mut cursor = clause.walk();
    for specifier in clause.named_children(&mut cursor) {
        if specifier.kind() != "export_specifier" {
            continue;
        }
        let Some(name) = specifier.child_by_field_name("name") else {
            continue;
        };
        let alias = specifier.child_by_field_name("alias").unwrap_or(name);
        output.push((text(name, source).to_owned(), unquote(text(alias, source))));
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
        "internal_module" | "module" => {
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
