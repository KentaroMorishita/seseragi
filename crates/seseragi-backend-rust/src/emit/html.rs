use super::*;

fn operation(name: &str) -> Option<&str> {
    if svg::operation(name).is_some() {
        // SVG scene nodes keep their module, so the runtime cannot mistake
        // `svg.text` for `html.text`.
        return Some(name);
    }
    let name = name.strip_prefix("std/web/html::")?;
    (seseragi_project::standard_html_tag(name).is_some()
        || matches!(
            name,
            "style"
                | "text"
                | "fragment"
                | "renderToString"
                | "renderDocument"
                | "parseWebUrl"
                | "attribute"
                | "customTag"
                | "custom"
        ))
    .then_some(name)
}

fn named(name: &str, arguments: Vec<CoreType>) -> CoreType {
    CoreType::Named {
        name: name.into(),
        arguments,
    }
}

fn html_action(ty: &CoreType) -> Result<&CoreType> {
    match ty {
        CoreType::Named { name, arguments }
            if name == "std/web/html::Html" && arguments.len() == 1 =>
        {
            Ok(&arguments[0])
        }
        _ => Err("Rust backend: unproven canonical Html type".into()),
    }
}

fn children(ty: &CoreType, action: &CoreType) -> bool {
    if *ty == named("std/prelude::String", vec![]) || html_action(ty).is_ok_and(|a| a == action) {
        return true;
    }
    matches!(ty, CoreType::Named { name, arguments }
        if matches!(name.as_str(), "std/prelude::Array" | "std/prelude::List")
        && matches!(arguments.as_slice(), [html] if html_action(html).is_ok_and(|a| a == action)))
}

// A let that aliases an element function keeps its children or style record
// type generic, as the let's own binder.
fn scoped_binder(ty: &CoreType) -> bool {
    matches!(ty, CoreType::Named { name, arguments }
        if arguments.is_empty() && name.starts_with("\0type_parameter::"))
}

fn style_record(ty: &CoreType, variables: bool) -> bool {
    let CoreType::Record {
        closed: true,
        fields,
    } = ty
    else {
        return false;
    };
    let mut names = BTreeSet::new();
    fields.iter().all(|f| {
        names.insert(&f.name)
            && if f.name == "variables" && !variables {
                style_record(&f.type_ref, true)
            } else {
                f.type_ref == named("std/prelude::String", vec![])
            }
    })
}

fn substitute(ty: CoreType, action: &CoreType) -> CoreType {
    match ty {
        CoreType::Named { name, arguments } if name == "Action" && arguments.is_empty() => {
            action.clone()
        }
        CoreType::Named { name, arguments } => named(
            &name,
            arguments
                .into_iter()
                .map(|a| substitute(a, action))
                .collect(),
        ),
        CoreType::Function { parameter, result } => CoreType::Function {
            parameter: Box::new(substitute(*parameter, action)),
            result: Box::new(substitute(*result, action)),
        },
        ty => ty,
    }
}

impl Backend<'_> {
    fn validate_html_function(
        &mut self,
        name: &str,
        ty: &CoreType,
        evidence: &[CoreCallEvidence],
        scope: &Scope,
    ) -> Result<()> {
        if self.program_wasm_library {
            return Err("program WASM: native HTML requires a target-specific ABI proof".into());
        }
        let ty = self.local_canonical_type(ty, scope)?;
        let CoreType::Function { parameter, result } = &ty else {
            return Err("Rust backend: HTML callable contract".into());
        };
        // `html.custom tag props` takes its Tag first, then the props of an
        // ordinary element.
        let (parameter, result) = if name == "custom" {
            let CoreType::Function {
                parameter: props,
                result: html,
            } = &**result
            else {
                return Err("Rust backend: html.custom requires props".into());
            };
            if **parameter != named("std/web/html::Tag", vec![]) {
                return Err("Rust backend: html.custom requires a Tag".into());
            }
            (props, html)
        } else {
            (parameter, result)
        };
        if let Some(operation) = svg::operation(name) {
            if !evidence.is_empty() || !svg::valid(operation, parameter, result) {
                return Err("Rust backend: unproven SVG argument/result type".into());
            }
            return Ok(());
        }
        let string = named("std/prelude::String", vec![]);
        // Such a binder is admitted only with the let's own dictionary, which
        // is checked against the expected instance below.
        let generic = matches!(
            evidence,
            [CoreCallEvidence {
                evidence: CoreInstanceEvidence::Parameter { .. },
                ..
            }]
        );
        let valid = match name {
            "style" => {
                (style_record(parameter, false) || (generic && scoped_binder(parameter)))
                    && **result == named("std/web/html::Style", vec![])
            }
            "attribute" => {
                **parameter == string
                    && **result
                        == CoreType::Function {
                            parameter: Box::new(string.clone()),
                            result: Box::new(named(
                                "std/prelude::Either",
                                vec![
                                    named("std/web/html::HtmlBuildError", vec![]),
                                    named("std/web/html::Attribute", vec![]),
                                ],
                            )),
                        }
            }
            "parseWebUrl" => {
                **parameter == string
                    && **result
                        == named(
                            "std/prelude::Either",
                            vec![
                                named("std/web/html::HtmlBuildError", vec![]),
                                named("std/web/html::WebUrl", vec![]),
                            ],
                        )
            }
            "renderToString" | "renderDocument" => {
                html_action(parameter).is_ok() && **result == string
            }
            "text" => **parameter == string && html_action(result).is_ok(),
            "customTag" => {
                **parameter == string
                    && **result
                        == named(
                            "std/prelude::Either",
                            vec![
                                named("std/web/html::HtmlBuildError", vec![]),
                                named("std/web/html::Tag", vec![]),
                            ],
                        )
            }
            "fragment" => html_action(result).is_ok_and(|action| {
                children(parameter, action) || (generic && scoped_binder(parameter))
            }),
            tag => {
                let action = html_action(result)?;
                let CoreType::Record {
                    closed: true,
                    fields,
                } = &**parameter
                else {
                    return Err("Rust backend: HTML props must be a closed record".into());
                };
                let allowed = if tag == "custom" {
                    seseragi_project::standard_html_custom_props()
                } else {
                    seseragi_project::standard_html_tag_props(tag)
                        .ok_or("Rust backend: unknown HTML tag")?
                        .1
                };
                let mut names = BTreeSet::new();
                let fields_valid = fields.iter().all(|field| {
                    if !names.insert(&field.name) {
                        return false;
                    }
                    let Some(expected) = allowed.iter().find(|f| f.name == field.name) else {
                        return false;
                    };
                    if !expected.optional && field.optional {
                        return false;
                    }
                    if field.name == "children" {
                        return children(&field.type_ref, action)
                            || (generic && scoped_binder(&field.type_ref));
                    }
                    let Some(expected) = standard_errors::interface_type(
                        &expected.type_ref,
                        "std/web/html",
                        &BTreeSet::from(["Action".into()]),
                    ) else {
                        return false;
                    };
                    field.type_ref == substitute(expected, action)
                });
                fields_valid
                    && allowed.iter().filter(|f| !f.optional).all(|required| {
                        fields
                            .iter()
                            .any(|f| f.name == required.name && !f.optional)
                    })
            }
        };
        if !valid {
            return Err("Rust backend: unproven HTML argument/result type".into());
        }
        let child_type = if name == "fragment" {
            Some(&**parameter)
        } else if let CoreType::Record { fields, .. } = &**parameter {
            if name == "style" {
                None
            } else {
                fields
                    .iter()
                    .find(|f| f.name == "children")
                    .map(|f| &f.type_ref)
            }
        } else {
            None
        };
        let expected = if name == "style" {
            Some((
                "StyleRecord",
                "std/web/html::StyleRecord<Record>",
                vec![(**parameter).clone()],
            ))
        } else if let Some(child) = child_type {
            let identity = if *child == string {
                "std/web/html::IntoChildren<String>"
            } else if html_action(child).is_ok() {
                "std/web/html::IntoChildren<Html>"
            } else if matches!(child, CoreType::Named { name, .. } if name == "std/prelude::Array")
            {
                "std/web/html::IntoChildren<Array>"
            } else {
                "std/web/html::IntoChildren<List>"
            };
            Some((
                "IntoChildren",
                identity,
                vec![child.clone(), html_action(result)?.clone()],
            ))
        } else {
            None
        };
        match (expected, evidence) {
            (None, []) => {}
            (
                Some((class, _, arguments)),
                [selected @ CoreCallEvidence {
                    evidence: CoreInstanceEvidence::Parameter { .. },
                    ..
                }],
            ) => {
                if selected.constraint.name != class
                    || selected.constraint.trait_identity.as_deref()
                        != Some(format!("std/web/html::trait({class})").as_str())
                    || selected
                        .constraint
                        .arguments
                        .iter()
                        .map(|a| self.local_canonical_type(a, scope))
                        .collect::<Result<Vec<_>>>()?
                        != arguments
                {
                    return Err("Rust backend: HTML dictionary parameter mismatch".into());
                }
                self.validate_parameter_evidence(selected, scope)?;
            }
            (Some((class, identity, arguments)), [selected]) => {
                let CoreInstanceEvidence::Standard {
                    identity: actual_identity,
                    type_arguments,
                    evidence_arguments,
                } = &selected.evidence
                else {
                    return Err("Rust backend: unproven HTML instance".into());
                };
                if selected.constraint.name != class
                    || selected.constraint.trait_identity.as_deref()
                        != Some(format!("std/web/html::trait({class})").as_str())
                    || *actual_identity != identity
                    || !type_arguments.is_empty()
                    || !evidence_arguments.is_empty()
                    || selected
                        .constraint
                        .arguments
                        .iter()
                        .map(|a| self.local_canonical_type(a, scope))
                        .collect::<Result<Vec<_>>>()?
                        != arguments
                {
                    return Err("Rust backend: HTML instance identity/type mismatch".into());
                }
            }
            _ => return Err("Rust backend: HTML evidence arity mismatch".into()),
        }
        Ok(())
    }

    /// The dictionary a let that aliases an element function receives. The
    /// HTML runtime reads children and style records by value, so the
    /// dictionary carries no methods; its instance is checked as a direct
    /// call checks it.
    pub(super) fn html_dictionary(
        &self,
        selected: &CoreCallEvidence,
        scope: &Scope,
    ) -> Result<Option<String>> {
        let CoreInstanceEvidence::Standard {
            identity,
            type_arguments,
            evidence_arguments,
        } = &selected.evidence
        else {
            return Ok(None);
        };
        let class = match identity.as_str() {
            "std/web/html::StyleRecord<Record>" => "StyleRecord",
            "std/web/html::IntoChildren<String>"
            | "std/web/html::IntoChildren<Html>"
            | "std/web/html::IntoChildren<Array>"
            | "std/web/html::IntoChildren<List>" => "IntoChildren",
            _ => return Ok(None),
        };
        if self.program_wasm_library {
            return Err("program WASM: native HTML requires a target-specific ABI proof".into());
        }
        let arguments = selected
            .constraint
            .arguments
            .iter()
            .map(|a| self.local_canonical_type(a, scope))
            .collect::<Result<Vec<_>>>()?;
        // The traits declare no methods; TS passes the same instances as `{}`.
        let valid = seseragi_semantics::standard_instance_has_empty_dictionary(identity)
            && selected.constraint.name == class
            && selected.constraint.trait_identity.as_deref()
                == Some(format!("std/web/html::trait({class})").as_str())
            && type_arguments.is_empty()
            && evidence_arguments.is_empty()
            && match (class, arguments.as_slice()) {
                ("StyleRecord", [record]) => style_record(record, false),
                ("IntoChildren", [child, action]) => {
                    let kind = identity.trim_start_matches("std/web/html::IntoChildren<");
                    children(child, action)
                        && match kind {
                            "String>" => *child == named("std/prelude::String", vec![]),
                            "Html>" => html_action(child).is_ok(),
                            "Array>" => matches!(child, CoreType::Named { name, .. }
                                if name == "std/prelude::Array"),
                            _ => matches!(child, CoreType::Named { name, .. }
                                if name == "std/prelude::List"),
                        }
                }
                _ => false,
            };
        if !valid {
            return Err("Rust backend: unproven HTML dictionary".into());
        }
        Ok(Some("V::dict(vec![])".into()))
    }

    pub(super) fn html_reference(
        &mut self,
        name: &str,
        evidence: &[CoreCallEvidence],
        ty: &CoreType,
        scope: &Scope,
    ) -> Result<Option<String>> {
        let Some(operation) = operation(name) else {
            return Ok(None);
        };
        if scope.contains(name) {
            return Ok(None);
        }

        self.validate_html_function(operation, ty, evidence, scope)?;
        self.capabilities.insert("html".into());
        if operation == "attribute" {
            return Ok(Some(
                "V::fun(vec![], |_, name| V::fun([name], |c, value| native_html_custom_attribute(c[0].clone(), value)))".into(),
            ));
        }
        if operation == "custom" {
            return Ok(Some(
                "V::fun(vec![], |_, tag| V::fun([tag], |c, props| native_html_custom(c[0].clone(), props)))".into(),
            ));
        }
        let void = seseragi_project::is_standard_void_html_tag(operation);
        Ok(Some(format!(
            "V::fun(vec![], |_, value| native_html_operation({}, value, {void}))",
            quoted(operation)
        )))
    }

    pub(super) fn html_call(&mut self, expr: &CoreExpr, scope: &Scope) -> Result<Option<String>> {
        let CoreExpr::Call {
            callee,
            arguments,
            type_ref,
            evidence,
            trait_dispatch,
            deferred_evidence_parameters,
            deferred_evidence_type_constructor_parameters,
            evidence_argument_index,
            ..
        } = expr
        else {
            return Ok(None);
        };
        let Some(name) = operation(callee) else {
            return Ok(None);
        };
        if scope.contains(callee) {
            return Ok(None);
        }
        // `html.attribute` and `html.custom` are the curried operations with
        // two arguments.
        let arity = if matches!(name, "attribute" | "custom") {
            2
        } else {
            1
        };
        // A partial such as `html.custom tag` defers its evidence after the
        // remaining source parameters. Native HTML evidence carries no
        // methods, so that placement is accepted only when the deferred
        // parameters are exactly the parameters still to come.
        let mut remaining = Vec::new();
        let mut stage = type_ref;
        while let CoreType::Function { parameter, result } = stage {
            remaining.push(parameter.as_ref().clone());
            stage = result;
        }
        let deferred_in_order = deferred_evidence_parameters.is_empty()
            || (arguments.len() + remaining.len() == arity
                && *deferred_evidence_parameters == remaining);
        if arguments.len() > arity
            || trait_dispatch.is_some()
            || !deferred_in_order
            || !deferred_evidence_type_constructor_parameters.is_empty()
            || evidence_argument_index.is_some()
        {
            return Err("Rust backend: unproven HTML source application".into());
        }
        if arguments.is_empty() {
            return self.html_reference(callee, evidence, type_ref, scope);
        }
        if name == "attribute" {
            return self
                .attribute_call(arguments, type_ref, evidence, scope)
                .map(Some);
        }
        if name == "custom" {
            return self
                .custom_call(arguments, type_ref, evidence, scope)
                .map(Some);
        }
        let mut argument = local::method_argument_type(&arguments[0])
            .ok_or("Rust backend: missing HTML argument type")?;
        let renders = matches!(name, "renderToString" | "renderDocument");
        let converts = name == "std/web/svg::toHtml";
        if renders || converts {
            if let CoreExpr::Variable { name, evidence, .. } = &arguments[0] {
                if evidence.is_empty() && !scope.contains(name) {
                    let symbol = if name.contains("::") {
                        name.clone()
                    } else {
                        format!("{}::{name}", self.owner)
                    };
                    if let Some(binding) = self
                        .module
                        .bindings
                        .iter()
                        .find(|b| b.symbol == symbol && b.type_parameters.is_empty())
                    {
                        let ty = local::method_argument_type(&binding.value)
                            .ok_or("Rust backend: missing global Html initializer type")?;
                        let owner = symbol.rsplit_once("::").unwrap().0;
                        // Recover or verify the global binding's checked initializer type
                        // rather than trusting only the call-site annotation.
                        let initializer = display::canonical_type(
                            &ty,
                            owner,
                            &BTreeMap::new(),
                            self.type_names,
                            false,
                        )
                        .ok_or("Rust backend: unproven global Html initializer type")?;
                        if converts {
                            if !matches!(&initializer, CoreType::Named { name, .. } if name == "std/web/svg::Svg")
                            {
                                return Err(
                                    "Rust backend: unproven global Svg initializer type".into()
                                );
                            }
                        } else {
                            html_action(&initializer)?;
                        }
                        if argument == CoreType::Hole {
                            argument = initializer;
                        }
                    }
                }
            }
        }
        self.validate_html_function(
            name,
            &CoreType::Function {
                parameter: Box::new(argument),
                result: Box::new(type_ref.clone()),
            },
            evidence,
            scope,
        )?;
        self.capabilities.insert("html".into());
        self.direct_calls += 1;
        Ok(Some(format!(
            "native_html_operation({}, {}, {})",
            quoted(name),
            self.expr(&arguments[0], scope)?,
            seseragi_project::is_standard_void_html_tag(name)
        )))
    }

    /// `html.attribute name value`, applied to one or both arguments in order.
    fn attribute_call(
        &mut self,
        arguments: &[CoreExpr],
        result: &CoreType,
        evidence: &[CoreCallEvidence],
        scope: &Scope,
    ) -> Result<String> {
        let mut ty = result.clone();
        for argument in arguments.iter().rev() {
            ty = CoreType::Function {
                parameter: Box::new(
                    local::method_argument_type(argument)
                        .ok_or("Rust backend: missing HTML argument type")?,
                ),
                result: Box::new(ty),
            };
        }
        self.validate_html_function("attribute", &ty, evidence, scope)?;
        self.capabilities.insert("html".into());
        self.direct_calls += 1;
        let name = self.expr(&arguments[0], scope)?;
        Ok(match arguments.get(1) {
            Some(value) => format!(
                "{{ let name = {name}; native_html_custom_attribute(name, {}) }}",
                self.expr(value, scope)?
            ),
            None => format!(
                "V::fun([{name}], |c, value| native_html_custom_attribute(c[0].clone(), value))"
            ),
        })
    }

    /// `html.custom tag props`, applied to one or both arguments in order.
    fn custom_call(
        &mut self,
        arguments: &[CoreExpr],
        result: &CoreType,
        evidence: &[CoreCallEvidence],
        scope: &Scope,
    ) -> Result<String> {
        let mut ty = result.clone();
        for argument in arguments.iter().rev() {
            ty = CoreType::Function {
                parameter: Box::new(
                    local::method_argument_type(argument)
                        .ok_or("Rust backend: missing HTML argument type")?,
                ),
                result: Box::new(ty),
            };
        }
        self.validate_html_function("custom", &ty, evidence, scope)?;
        self.capabilities.insert("html".into());
        self.direct_calls += 1;
        let tag = self.expr(&arguments[0], scope)?;
        Ok(match arguments.get(1) {
            Some(props) => format!(
                "{{ let tag = {tag}; native_html_custom(tag, {}) }}",
                self.expr(props, scope)?
            ),
            None => format!("V::fun([{tag}], |c, props| native_html_custom(c[0].clone(), props))"),
        })
    }
}
