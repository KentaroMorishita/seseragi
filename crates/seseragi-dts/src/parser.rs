use crate::model::{
    Declaration, DeclarationDeprecation, Function, Interface, Namespace, OpaqueDeclaration,
    Parameter, Scope, Span, TypeAlias, TypeKind, TypeParameterRelation, TypeRef,
};
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::{Node, Parser};

pub fn parse_declarations(source: &str) -> Result<Scope, ParseError> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into())
        .map_err(|error| ParseError {
            message: format!("failed to load the TypeScript grammar: {error}"),
            span: Span { start: 0, end: 0 },
        })?;
    let tree = parser.parse(source, None).ok_or_else(|| ParseError {
        message: "TypeScript parser was cancelled".to_owned(),
        span: Span { start: 0, end: 0 },
    })?;
    if tree.root_node().has_error() {
        let error = first_error(tree.root_node()).unwrap_or(tree.root_node());
        return Err(ParseError {
            message: "invalid TypeScript declaration syntax".to_owned(),
            span: Span::from_node(error),
        });
    }
    parse_scope(tree.root_node(), source)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParseError {
    pub message: String,
    pub span: Span,
}

fn first_error(node: Node<'_>) -> Option<Node<'_>> {
    if node.is_error() || node.is_missing() {
        return Some(node);
    }
    let mut cursor = node.walk();
    let error = node.named_children(&mut cursor).find_map(first_error);
    error
}

fn parse_scope(container: Node<'_>, source: &str) -> Result<Scope, ParseError> {
    let mut local = BTreeMap::<String, Vec<Declaration>>::new();
    let mut exported = Vec::new();
    let mut aliases = Vec::<(String, String, Span)>::new();
    let mut explicit_export_list = false;
    let mut deprecations = Vec::new();
    let mut local_values = BTreeSet::new();
    let mut cursor = container.walk();
    for child in container.named_children(&mut cursor) {
        if child.kind() == "export_statement" {
            let default = (0..child.child_count())
                .filter_map(|index| child.child(index))
                .find(|token| token.kind() == "default");
            explicit_export_list |=
                default.is_some() || child.child_by_field_name("declaration").is_none();
            if let Some(declaration) = child.child_by_field_name("declaration") {
                for declaration in parse_declaration(declaration, source)? {
                    if let Some(notice) = attached_deprecation(child, source, declaration.span())? {
                        deprecations.push(notice);
                    }
                    local
                        .entry(declaration.original_name().to_owned())
                        .or_default()
                        .push(declaration.clone());
                    exported.push(if let Some(default) = default {
                        declaration
                            .with_export_alias("default".to_owned(), Span::from_node(default))
                    } else {
                        declaration
                    });
                }
            } else if let (Some(default), Some(value)) =
                (default, child.child_by_field_name("value"))
            {
                if value.kind() == "identifier" {
                    aliases.push((
                        node_text(value, source).to_owned(),
                        "default".to_owned(),
                        Span::from_node(default),
                    ));
                } else {
                    return Err(ParseError { message: "default export expression requires an explicit declaration/runtime interpretation".to_owned(), span: Span::from_node(value) });
                }
            } else {
                collect_export_aliases(child, source, &mut aliases);
            }
            continue;
        }
        local_values.extend(variable_names(child, source));
        for declaration in parse_declaration(child, source)? {
            if let Some(notice) = attached_deprecation(child, source, declaration.span())? {
                deprecations.push(notice);
            }
            local
                .entry(declaration.original_name().to_owned())
                .or_default()
                .push(declaration);
        }
    }
    for (target, public, span) in aliases {
        // An exported variable gets no binding; the converter reports it
        // under its public name (`unbound::unbound_exports`).
        if !local.contains_key(&target) && local_values.contains(&target) {
            continue;
        }
        let declarations = local.get(&target).ok_or_else(|| ParseError {
            message: format!("export alias `{public}` refers to missing symbol `{target}`"),
            span,
        })?;
        exported.extend(
            declarations
                .iter()
                .map(|declaration| declaration.with_export_alias(public.clone(), span)),
        );
    }
    // Ambient declaration scopes implicitly export their members unless an
    // explicit export list/default assignment supplies the public surface.
    if !explicit_export_list {
        exported.extend(
            local
                .iter()
                .filter(|(name, _)| {
                    !exported
                        .iter()
                        .any(|decl| decl.original_name() == name.as_str())
                })
                .flat_map(|(_, declarations)| declarations.clone())
                .collect::<Vec<_>>(),
        );
    }
    Ok(Scope {
        deprecations,
        private_declarations: local
            .into_iter()
            .filter(|(name, _)| !exported.iter().any(|decl| decl.original_name() == name))
            .flat_map(|(_, declarations)| declarations)
            .collect(),
        declarations: exported,
    })
}

/// Only the immediately preceding JSDoc CST node can annotate this declaration.
/// A tag in another declaration, ordinary comment, string or namespace owner
/// never supplies migration metadata for a sibling or child.
fn attached_deprecation(
    declaration: Node<'_>,
    source: &str,
    span: Span,
) -> Result<Option<DeclarationDeprecation>, ParseError> {
    let Some(comment) = declaration
        .prev_named_sibling()
        .filter(|node| node.kind() == "comment")
    else {
        return Ok(None);
    };
    if !source[comment.end_byte()..declaration.start_byte()]
        .trim()
        .is_empty()
    {
        return Ok(None);
    }
    let text = node_text(comment, source);
    let Some(body) = text
        .strip_prefix("/**")
        .and_then(|body| body.strip_suffix("*/"))
    else {
        return Ok(None);
    };
    let mut message = None::<Vec<String>>;
    let mut collecting = false;
    for line in body.lines() {
        let line = line
            .trim()
            .strip_prefix('*')
            .unwrap_or(line.trim())
            .trim_start();
        if let Some(rest) = line
            .strip_prefix("@deprecated")
            .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
        {
            if message.is_some() {
                return Err(ParseError {
                    message:
                        "multiple JSDoc @deprecated tags require one explicit migration message"
                            .to_owned(),
                    span: Span::from_node(comment),
                });
            }
            message = Some(vec![rest.trim().to_owned()]);
            collecting = true;
        } else if line.starts_with('@') {
            collecting = false;
        } else if collecting {
            message.as_mut().unwrap().push(line.trim_end().to_owned());
        }
    }
    let Some(lines) = message else {
        return Ok(None);
    };
    let message = lines.join("\n").trim().to_owned();
    if message.is_empty() {
        return Err(ParseError {
            message: "JSDoc @deprecated needs a nonempty migration message for a Seseragi clause"
                .to_owned(),
            span: Span::from_node(comment),
        });
    }
    Ok(Some(DeclarationDeprecation {
        declaration: span,
        origin: Span::from_node(comment),
        message,
    }))
}

fn collect_export_aliases(
    export: Node<'_>,
    source: &str,
    output: &mut Vec<(String, String, Span)>,
) {
    // `export { v } from "./m"` names a declaration of another file; the
    // converter reports it (`unbound`).
    if export.child_by_field_name("source").is_some() {
        return;
    }
    let Some(clause) = export.named_child(0) else {
        return;
    };
    let mut cursor = clause.walk();
    for specifier in clause.named_children(&mut cursor) {
        if specifier.kind() != "export_specifier" {
            continue;
        }
        let Some(name) = specifier.child_by_field_name("name") else {
            continue;
        };
        let alias = specifier.child_by_field_name("alias").unwrap_or(name);
        output.push((
            node_text(name, source).to_owned(),
            unquote(node_text(alias, source)),
            Span::from_node(alias),
        ));
    }
}

/// Names declared by a `const` / `let` / `var` statement, ambient or not.
fn variable_names(node: Node<'_>, source: &str) -> Vec<String> {
    let node = if node.kind() == "ambient_declaration" {
        node.named_child(0).unwrap_or(node)
    } else {
        node
    };
    if !matches!(node.kind(), "lexical_declaration" | "variable_declaration") {
        return Vec::new();
    }
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|declarator| declarator.kind() == "variable_declarator")
        .filter_map(|declarator| declarator.child_by_field_name("name"))
        .map(|name| node_text(name, source).to_owned())
        .collect()
}

fn parse_declaration(node: Node<'_>, source: &str) -> Result<Vec<Declaration>, ParseError> {
    // A namespace that is not exported is an expression to the grammar.
    let node = if matches!(node.kind(), "ambient_declaration" | "expression_statement") {
        node.named_child(0).unwrap_or(node)
    } else {
        node
    };
    let declaration = match node.kind() {
        "function_signature" => Some(Declaration::Function(parse_function(node, source)?)),
        "interface_declaration" => Some(Declaration::Interface(parse_interface(node, source)?)),
        "internal_module" => Some(Declaration::Namespace(parse_namespace(node, source)?)),
        // `declare module N {}` is the older spelling of `declare namespace N {}`.
        // A quoted name declares another module instead (`unbound`).
        "module"
            if node
                .child_by_field_name("name")
                .is_some_and(|name| name.kind() != "string") =>
        {
            Some(Declaration::Namespace(parse_namespace(node, source)?))
        }
        "class_declaration" | "abstract_class_declaration" => {
            Some(Declaration::Class(parse_opaque(node, source)?))
        }
        "enum_declaration" => Some(Declaration::Enum(parse_opaque(node, source)?)),
        "type_alias_declaration" => Some(Declaration::TypeAlias(parse_type_alias(node, source)?)),
        _ => None,
    };
    Ok(declaration.into_iter().collect())
}

fn parse_function(node: Node<'_>, source: &str) -> Result<Function, ParseError> {
    let name = required_field(node, "name")?;
    let parameters = required_field(node, "parameters")?;
    let result = required_field(node, "return_type")?;
    Ok(Function {
        original_name: unquote(node_text(name, source)),
        public_name: unquote(node_text(name, source)),
        name_span: Span::from_node(name),
        span: Span::from_node(node),
        type_parameters: node
            .child_by_field_name("type_parameters")
            .map(|parameters| parse_type_parameters(parameters, source))
            .unwrap_or_default(),
        type_parameter_relations: parse_generic_relations(node, source)?,
        parameters: parse_parameters(parameters, source)?,
        result: parse_type(result, source)?,
    })
}

fn parse_interface(node: Node<'_>, source: &str) -> Result<Interface, ParseError> {
    let name = required_field(node, "name")?;
    let name_text = node_text(name, source).to_owned();
    Ok(Interface {
        name: name_text.clone(),
        public_name: name_text,
        name_span: Span::from_node(name),
        span: Span::from_node(node),
        type_parameter_relations: parse_generic_relations(node, source)?,
        body: if (0..node.named_child_count()).any(|i| {
            node.named_child(i as u32)
                .is_some_and(|n| n.kind() == "extends_type_clause")
        }) {
            TypeRef {
                span: Span::from_node(node),
                kind: TypeKind::Unsupported(
                    "inherited structural fields require base relation resolution".to_owned(),
                ),
            }
        } else {
            parse_type(required_field(node, "body")?, source)?
        },
    })
}

fn parse_opaque(node: Node<'_>, source: &str) -> Result<OpaqueDeclaration, ParseError> {
    let name = required_field(node, "name")?;
    let name_text = node_text(name, source).to_owned();
    Ok(OpaqueDeclaration {
        name: name_text.clone(),
        public_name: name_text,
        name_span: Span::from_node(name),
        span: Span::from_node(node),
        type_parameters: node
            .child_by_field_name("type_parameters")
            .map(|parameters| parse_type_parameters(parameters, source))
            .unwrap_or_default(),
        type_parameter_relations: parse_generic_relations(node, source)?,
        surface: if node.kind() == "enum_declaration" {
            None
        } else {
            Some(parse_class_surface(node, source)?)
        },
    })
}

fn parse_class_surface(
    node: Node<'_>,
    source: &str,
) -> Result<crate::model::ClassSurface, ParseError> {
    let mut surface = crate::model::ClassSurface {
        constructible: node.kind() != "abstract_class_declaration",
        incomplete: false,
        constructors: vec![],
        fields: vec![],
        statics: vec![],
        inherited: (0..node.named_child_count()).any(|i| {
            node.named_child(i as u32)
                .is_some_and(|n| n.kind() == "class_heritage")
        }),
    };
    let body = required_field(node, "body")?;
    let mut cursor = body.walk();
    for member in body.named_children(&mut cursor) {
        let mut cursor = member.walk();
        if member.named_children(&mut cursor).any(|n| {
            n.kind() == "accessibility_modifier"
                && matches!(node_text(n, source), "private" | "protected")
        }) {
            if member
                .child_by_field_name("name")
                .is_some_and(|name| node_text(name, source) == "constructor")
            {
                surface.constructible = false;
            }
            continue;
        }
        let Some(name) = member.child_by_field_name("name") else {
            surface.incomplete = true;
            continue;
        };
        if !matches!(name.kind(), "property_identifier" | "string" | "number") {
            surface.incomplete = true;
            continue;
        }
        let name_text = unquote(node_text(name, source));
        let span = Span::from_node(member);
        let static_member = (0..member.child_count())
            .any(|i| member.child(i).is_some_and(|n| n.kind() == "static"));
        let accessor = (0..member.child_count()).any(|i| {
            member
                .child(i)
                .is_some_and(|n| matches!(n.kind(), "get" | "set"))
        });
        let mut kind = if accessor {
            TypeKind::Unsupported(
                "accessor value and descriptor semantics require explicit ABI interpretation"
                    .to_owned(),
            )
        } else if matches!(
            member.kind(),
            "method_signature" | "abstract_method_signature"
        ) {
            let parameters = parse_parameters(required_field(member, "parameters")?, source)?;
            let result = member
                .child_by_field_name("return_type")
                .map(|ty| parse_type(ty, source))
                .transpose()?
                .unwrap_or(TypeRef {
                    span,
                    kind: TypeKind::Unsupported("implicit method result is unresolved".to_owned()),
                });
            TypeKind::Function {
                generics: parse_generic_relations(member, source)?,
                parameters,
                result: Box::new(result),
            }
        } else if member.kind() == "public_field_definition" {
            member
                .child_by_field_name("type")
                .map(|ty| parse_type(ty, source).map(|ty| ty.kind))
                .transpose()?
                .unwrap_or(TypeKind::Unsupported(
                    "implicit field type is unresolved".to_owned(),
                ))
        } else {
            TypeKind::Unsupported(
                "class member kind requires explicit callable/property interpretation".to_owned(),
            )
        };
        if name_text == "constructor" {
            if let TypeKind::Function { result, .. } = &mut kind {
                *result = Box::new(TypeRef {
                    span,
                    kind: {
                        let name = node_text(required_field(node, "name")?, source).to_owned();
                        let arguments = node
                            .child_by_field_name("type_parameters")
                            .map(|parameters| parse_type_parameters(parameters, source))
                            .unwrap_or_default()
                            .into_iter()
                            .map(|name| TypeRef {
                                span,
                                kind: TypeKind::Named(name),
                            })
                            .collect::<Vec<_>>();
                        if arguments.is_empty() {
                            TypeKind::Named(name)
                        } else {
                            TypeKind::Generic { name, arguments }
                        }
                    },
                });
            }
            surface.constructors.push(TypeRef { kind, span });
            continue;
        }
        let property = crate::model::Property {
            name: name_text,
            readonly: (0..member.child_count())
                .any(|i| member.child(i).is_some_and(|n| n.kind() == "readonly")),
            optional: (0..member.child_count())
                .any(|i| member.child(i).is_some_and(|n| n.kind() == "?")),
            type_ref: TypeRef { kind, span },
        };
        if static_member {
            surface.statics.push(property);
        } else {
            surface.fields.push(property);
        }
    }
    Ok(surface)
}

fn parse_type_alias(node: Node<'_>, source: &str) -> Result<TypeAlias, ParseError> {
    let name = required_field(node, "name")?;
    let value = required_field(node, "value")?;
    let name_text = node_text(name, source).to_owned();
    Ok(TypeAlias {
        name: name_text.clone(),
        public_name: name_text,
        name_span: Span::from_node(name),
        span: Span::from_node(node),
        type_parameters: node
            .child_by_field_name("type_parameters")
            .map(|parameters| parse_type_parameters(parameters, source))
            .unwrap_or_default(),
        type_parameter_relations: parse_generic_relations(node, source)?,
        type_ref: parse_type(value, source)?,
    })
}

fn parse_namespace(node: Node<'_>, source: &str) -> Result<Namespace, ParseError> {
    let name = required_field(node, "name")?;
    let name_node = name;
    let body = required_field(node, "body")?;
    // `namespace A.B {}` is a namespace `B` that `A` exports.
    let name_text = unquote(node_text(name, source));
    let mut segments = name_text.split('.').map(str::trim).rev();
    let namespace = |name: &str, scope| Namespace {
        original_name: name.to_owned(),
        public_name: name.to_owned(),
        name_span: Span::from_node(name_node),
        span: Span::from_node(node),
        scope,
    };
    let mut result = namespace(
        segments.next().unwrap_or_default(),
        parse_scope(body, source)?,
    );
    for segment in segments {
        result = namespace(
            segment,
            Scope {
                deprecations: Vec::new(),
                private_declarations: Vec::new(),
                declarations: vec![Declaration::Namespace(result)],
            },
        );
    }
    Ok(result)
}

fn parse_type_parameters(node: Node<'_>, source: &str) -> Vec<String> {
    let mut output = Vec::new();
    let mut cursor = node.walk();
    for parameter in node.named_children(&mut cursor) {
        if let Some(name) = parameter.child_by_field_name("name") {
            output.push(node_text(name, source).to_owned());
        }
    }
    output
}

fn parse_generic_relations(
    node: Node<'_>,
    source: &str,
) -> Result<Vec<TypeParameterRelation>, ParseError> {
    let Some(parameters) = node.child_by_field_name("type_parameters") else {
        return Ok(Vec::new());
    };
    let mut cursor = parameters.walk();
    parameters
        .named_children(&mut cursor)
        .map(|parameter| {
            let name = required_field(parameter, "name")?;
            let constraint = parameter
                .child_by_field_name("constraint")
                .and_then(|node| node.named_child(0));
            let default = parameter
                .child_by_field_name("value")
                .and_then(|node| node.named_child(0));
            Ok(TypeParameterRelation {
                name: node_text(name, source).to_owned(),
                constraint: constraint
                    .map(|node| parse_type(node, source))
                    .transpose()?,
                default: default.map(|node| parse_type(node, source)).transpose()?,
            })
        })
        .collect()
}

fn parse_parameters(node: Node<'_>, source: &str) -> Result<Vec<Parameter>, ParseError> {
    let mut output = Vec::new();
    let mut cursor = node.walk();
    for parameter in node.named_children(&mut cursor) {
        if !matches!(
            parameter.kind(),
            "required_parameter" | "optional_parameter"
        ) {
            continue;
        }
        let pattern = parameter
            .child_by_field_name("pattern")
            .or_else(|| parameter.child_by_field_name("name"))
            .ok_or_else(|| ParseError {
                message: "function parameter must have a stable name".to_owned(),
                span: Span::from_node(parameter),
            })?;
        let type_node = parameter
            .child_by_field_name("type")
            .ok_or_else(|| ParseError {
                message: "function parameter must have an explicit type".to_owned(),
                span: Span::from_node(parameter),
            })?;
        // The grammar puts `...name` in the pattern of a required parameter.
        let rest = pattern.kind() == "rest_pattern";
        let name = pattern.named_child(0).filter(|_| rest).unwrap_or(pattern);
        output.push(Parameter {
            name: node_text(name, source).to_owned(),
            name_span: Span::from_node(name),
            optional: parameter.kind() == "optional_parameter",
            rest,
            type_ref: parse_type(type_node, source)?,
        });
    }
    Ok(output)
}

/// Applies `readonly` to the type that it is written before. It holds tighter
/// than `|` and `&`, so in `readonly A[] | null` it belongs to `A[]` alone,
/// though the syntax tree has the whole union below it.
fn make_readonly(node: Node<'_>, parsed: TypeRef) -> TypeRef {
    let span = parsed.span;
    let kind = match parsed.kind {
        TypeKind::MutableArray(element) => TypeKind::ReadonlyArray(element),
        // A readonly tuple is an immutable snapshot `(A, B)` (8.6).
        TypeKind::MutableTuple(elements) => TypeKind::ReadonlyTuple(elements),
        TypeKind::Union(members) if node.kind() == "union_type" => {
            TypeKind::Union(make_first_readonly(node, members))
        }
        TypeKind::Intersection(members) if node.kind() == "intersection_type" => {
            TypeKind::Intersection(make_first_readonly(node, members))
        }
        _ => TypeKind::Unsupported(
            "readonly qualifier on a non-array type requires an identity-preserving interpretation"
                .to_owned(),
        ),
    };
    TypeRef { kind, span }
}

fn make_first_readonly(node: Node<'_>, mut members: Vec<TypeRef>) -> Vec<TypeRef> {
    if let Some(child) = node.named_child(0).filter(|_| !members.is_empty()) {
        let first = members.remove(0);
        members.insert(0, make_readonly(child, first));
    }
    members
}

fn parse_type(node: Node<'_>, source: &str) -> Result<TypeRef, ParseError> {
    let node = if node.kind() == "type_annotation" {
        node.named_child(0).unwrap_or(node)
    } else {
        node
    };
    let span = Span::from_node(node);
    let kind = match node.kind() {
        "predefined_type" => TypeKind::Primitive(node_text(node, source).to_owned()),
        "type_identifier" | "nested_type_identifier" | "identifier" | "this_type" => {
            TypeKind::Named(node_text(node, source).to_owned())
        }
        "generic_type" => {
            let name = node
                .child_by_field_name("name")
                .map(|name| node_text(name, source).to_owned())
                .unwrap_or_else(|| node_text(node, source).to_owned());
            let mut arguments = Vec::new();
            if let Some(argument_list) = node.child_by_field_name("type_arguments") {
                let mut cursor = argument_list.walk();
                for argument in argument_list.named_children(&mut cursor) {
                    arguments.push(parse_type(argument, source)?);
                }
            }
            TypeKind::Generic { name, arguments }
        }
        "readonly_type" => {
            let child = node.named_child(0).unwrap_or(node);
            make_readonly(child, parse_type(child, source)?).kind
        }
        "array_type" => {
            let child = node.named_child(0).ok_or_else(|| ParseError {
                message: "array type is missing its element type".to_owned(),
                span,
            })?;
            TypeKind::MutableArray(Box::new(parse_type(child, source)?))
        }
        "union_type" | "intersection_type" => {
            let mut members = Vec::new();
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                members.push(parse_type(child, source)?);
            }
            if node.kind() == "union_type" {
                TypeKind::Union(members)
            } else {
                TypeKind::Intersection(members)
            }
        }
        "index_type_query" => {
            TypeKind::Keys(Box::new(parse_type(node.named_child(0).unwrap(), source)?))
        }
        "lookup_type" => TypeKind::Member {
            subject: Box::new(parse_type(node.named_child(0).unwrap(), source)?),
            key: Box::new(parse_type(node.named_child(1).unwrap(), source)?),
        },
        "infer_type" => TypeKind::Infer {
            name: node_text(node.named_child(0).unwrap(), source).to_owned(),
            constraint: node
                .named_child(1)
                .map(|n| parse_type(n, source).map(Box::new))
                .transpose()?,
        },
        "conditional_type" => TypeKind::Conditional {
            subject: Box::new(parse_type(required_field(node, "left")?, source)?),
            constraint: Box::new(parse_type(required_field(node, "right")?, source)?),
            matched: Box::new(parse_type(required_field(node, "consequence")?, source)?),
            unmatched: Box::new(parse_type(required_field(node, "alternative")?, source)?),
        },
        "object_type" | "interface_body" => {
            if node.named_child_count() == 1 {
                if let Some(index) = node
                    .named_child(0)
                    .filter(|n| n.kind() == "index_signature")
                {
                    let mut cursor = index.walk();
                    let clause = index
                        .named_children(&mut cursor)
                        .find(|n| n.kind() == "mapped_type_clause");
                    if let Some(clause) = clause {
                        if clause.child_by_field_name("alias").is_some() {
                            return Ok(TypeRef {
                                span,
                                kind: TypeKind::Unsupported(
                                    "mapped key remapping requires a key identity policy"
                                        .to_owned(),
                                ),
                            });
                        }
                        let annotation = required_field(index, "type")?;
                        let text = node_text(index, source).trim_start();
                        let readonly = if text.starts_with("-readonly") {
                            Some(false)
                        } else if text.starts_with("readonly") || text.starts_with("+readonly") {
                            Some(true)
                        } else {
                            None
                        };
                        let optional = match annotation.kind() {
                            "opting_type_annotation" | "adding_type_annotation" => Some(true),
                            "omitting_type_annotation" => Some(false),
                            _ => None,
                        };
                        return Ok(TypeRef {
                            span,
                            kind: TypeKind::Mapped {
                                parameter: node_text(required_field(clause, "name")?, source)
                                    .to_owned(),
                                domain: Box::new(parse_type(
                                    required_field(clause, "type")?,
                                    source,
                                )?),
                                value: Box::new(parse_type(
                                    annotation.named_child(0).unwrap_or(annotation),
                                    source,
                                )?),
                                readonly,
                                optional,
                            },
                        });
                    }
                }
            }
            let mut properties = Vec::new();
            let mut cursor = node.walk();
            for property in node.named_children(&mut cursor) {
                if property.kind() != "property_signature" {
                    return Ok(TypeRef { span, kind: TypeKind::Unsupported("object contains call/index/mapped members requiring explicit relation interpretation".to_owned()) });
                }
                let name = required_field(property, "name")?;
                if !matches!(name.kind(), "property_identifier" | "string" | "number") {
                    return Ok(TypeRef {
                        span,
                        kind: TypeKind::Unsupported(
                            "computed property identity requires resolution".to_owned(),
                        ),
                    });
                }
                let ty = match property.child_by_field_name("type") {
                    Some(ty) => parse_type(ty, source)?,
                    None => TypeRef {
                        span: Span::from_node(property),
                        kind: TypeKind::Unsupported(
                            "property has implicit dynamic type".to_owned(),
                        ),
                    },
                };
                properties.push(crate::model::Property {
                    name: unquote(node_text(name, source)),
                    readonly: (0..property.child_count())
                        .any(|i| property.child(i).is_some_and(|n| n.kind() == "readonly")),
                    optional: (0..property.child_count())
                        .any(|i| property.child(i).is_some_and(|n| n.kind() == "?")),
                    type_ref: ty,
                });
            }
            TypeKind::Shape(properties)
        }
        "template_literal_type" => {
            let mut parts = Vec::new();
            let mut cursor = node.walk();
            for part in node.named_children(&mut cursor) {
                match part.kind() {
                    "string_fragment" if !node_text(part, source).contains('\\') => parts.push(crate::model::TemplatePart::Text(node_text(part, source).to_owned())),
                    "template_type" => parts.push(crate::model::TemplatePart::Domain(parse_type(part.named_child(0).unwrap(), source)?)),
                    _ => return Ok(TypeRef { span, kind: TypeKind::Unsupported("template escape or interpolation cannot be normalized without additional domain evidence".to_owned()) }),
                }
            }
            TypeKind::Template(parts)
        }
        "literal_type" => TypeKind::Literal(node_text(node, source).to_owned()),
        "function_type" => {
            let parameters = required_field(node, "parameters")?;
            let result = required_field(node, "return_type")?;
            TypeKind::Function {
                generics: parse_generic_relations(node, source)?,
                parameters: parse_parameters(parameters, source)?,
                result: Box::new(parse_type(result, source)?),
            }
        }
        "tuple_type" => {
            let mut members = Vec::new();
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                members.push(parse_type(child, source)?);
            }
            TypeKind::MutableTuple(members)
        }
        "parenthesized_type" => {
            return parse_type(node.named_child(0).unwrap_or(node), source);
        }
        _ => TypeKind::Unsupported(node_text(node, source).to_owned()),
    };
    Ok(TypeRef { kind, span })
}

fn required_field<'a>(node: Node<'a>, field: &str) -> Result<Node<'a>, ParseError> {
    node.child_by_field_name(field).ok_or_else(|| ParseError {
        message: format!("TypeScript declaration is missing `{field}`"),
        span: Span::from_node(node),
    })
}

fn node_text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    &source[node.start_byte()..node.end_byte()]
}

fn unquote(value: &str) -> String {
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        value[1..value.len() - 1].to_owned()
    } else {
        value.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_export_aliases_and_nested_namespaces() {
        let scope = parse_declarations(
            r#"
declare function internal(): string;
export { internal as "type" };
export namespace Metrics {
  export function count(values: readonly number[]): number;
}
"#,
        )
        .unwrap();
        assert_eq!(scope.declarations.len(), 2);
        let function = scope
            .declarations
            .iter()
            .find_map(|declaration| match declaration {
                Declaration::Function(function) => Some(function),
                _ => None,
            })
            .unwrap();
        assert_eq!(function.original_name, "internal");
        assert_eq!(function.public_name, "type");
        let namespace = scope
            .declarations
            .iter()
            .find_map(|declaration| match declaration {
                Declaration::Namespace(namespace) => Some(namespace),
                _ => None,
            })
            .unwrap();
        assert_eq!(namespace.scope.declarations.len(), 1);
    }
}
