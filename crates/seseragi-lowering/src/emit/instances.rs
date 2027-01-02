use crate::failure::{emission_evidence_error, Lowered};
use crate::typescript::types::render_typescript_type;
use crate::{
    TypeScriptDerivedShowField, TypeScriptDerivedShowVariant, TypeScriptInstance,
    TypeScriptInstanceImplementation, TypeScriptInstanceMethod, TypeScriptShowDictionaryReference,
    TypeScriptTypeImport,
};

const SHOW_DICTIONARY_FEATURE: &str = "core.show.dictionary";
const DEBUG_DICTIONARY_FEATURE: &str = "core.debug.dictionary";

/// Emits one compiler-private exported dictionary per TypeScript IR instance.
///
/// Each dictionary occupies exactly one generated line so source-map accounting
/// can advance by `instances.len()` without inspecting rendered text.
pub(super) fn render_typescript_instances(
    output: &mut String,
    instances: &[TypeScriptInstance],
    type_imports: &[TypeScriptTypeImport],
    structures: &[crate::TypeScriptStruct],
    adts: &[crate::TypeScriptAdt],
) -> Lowered<()> {
    for instance in instances {
        let dictionary_feature = match instance.trait_name.as_str() {
            "Show" => SHOW_DICTIONARY_FEATURE,
            "Debug" => DEBUG_DICTIONARY_FEATURE,
            _ => "",
        };
        let display_type_local = type_imports
            .iter()
            .find(|import| import.feature == dictionary_feature)
            .map(|import| import.local.as_str());
        output.push_str(
            &render_instance(instance, display_type_local, structures, adts)
                .map_err(|error| error.at(&instance.origin))?,
        );
        output.push('\n');
    }
    Ok(())
}

fn render_instance(
    instance: &TypeScriptInstance,
    display_type_local: Option<&str>,
    structures: &[crate::TypeScriptStruct],
    adts: &[crate::TypeScriptAdt],
) -> Lowered<String> {
    let head = render_instance_head(instance)?;
    let erased = adts
        .iter()
        .any(|adt| adt.erased_newtype && head.split('<').next() == Some(adt.name.as_str()));
    let private_head = structures
        .iter()
        .any(|structure| {
            structure.opaque && head.split('<').next() == Some(structure.name.as_str())
        })
        .then(|| crate::typescript::types::private_representation_name(&head));
    Ok(match &instance.implementation {
        TypeScriptInstanceImplementation::DerivedShow { adt_name, variants } => {
            let _ = adt_name;
            render_derived_display_instance(instance, display_type_local, |head, method| {
                render_derived_adt_body(head, method, variants, erased)
            })?
        }
        TypeScriptInstanceImplementation::DerivedStructShow {
            struct_name,
            fields,
        } => {
            let _ = struct_name;
            render_derived_display_instance(instance, display_type_local, |head, method| {
                Ok(render_derived_struct_body(
                    head,
                    method,
                    fields,
                    private_head.as_deref(),
                ))
            })?
        }
        TypeScriptInstanceImplementation::DerivedJson {
            variants,
            transparent_newtype,
            ..
        } => render_derived_json_adt_instance(instance, variants, *transparent_newtype, erased)?,
        TypeScriptInstanceImplementation::DerivedStructJson { fields, .. } => {
            render_derived_json_struct_instance(instance, fields)?
        }
        TypeScriptInstanceImplementation::DerivedStructural {
            variants,
            transparent_newtype,
            ..
        } => render_structural_instance(
            instance,
            Some((variants, *transparent_newtype)),
            &[],
            None,
            erased,
        )?,
        TypeScriptInstanceImplementation::DerivedStructStructural { fields, .. } => {
            render_structural_instance(instance, None, fields, private_head.as_deref(), false)?
        }
        TypeScriptInstanceImplementation::UserDefined { methods } => {
            render_user_defined_instance(instance, methods)
        }
    })
}

fn render_structural_instance(
    instance: &TypeScriptInstance,
    adt: Option<(&[TypeScriptDerivedShowVariant], bool)>,
    fields: &[TypeScriptDerivedShowField],
    private_head: Option<&str>,
    erased: bool,
) -> Lowered<String> {
    let head = render_instance_head(instance)?;
    let method = match instance.trait_name.as_str() {
        "Eq" => "eq",
        "Ord" => "compare",
        "Hash" => "hash",
        _ => {
            return Err(emission_evidence_error(
                "structural instance must derive Eq, Ord or Hash",
            ))
        }
    };
    let result = match method {
        "eq" => "boolean",
        "compare" => "{ readonly tag: \"Less\" | \"Equal\" | \"Greater\" }",
        _ => "number",
    };
    let body = if let Some((variants, transparent)) = adt {
        if erased {
            let payload = variants
                .first()
                .and_then(|variant| variant.payload.as_ref())
                .ok_or_else(|| emission_evidence_error("erased newtype must retain its payload"))?;
            structural_body(
                method,
                &[("left".to_owned(), "right".to_owned(), &payload.dictionary)],
                None,
            )?
        } else {
            let mut body = String::new();
            if method == "eq" {
                body.push_str("if (left.tag !== right.tag) return false; ");
            }
            if method == "compare" && !transparent {
                let tags = render_string_array(variants.iter().map(|variant| variant.tag.as_str()));
                body.push_str(&format!("if (left.tag !== right.tag) return {{ tag: {tags}.indexOf(left.tag) < {tags}.indexOf(right.tag) ? \"Less\" : \"Greater\" }}; "));
            }
            body.push_str("switch (left.tag) { ");
            for (index, variant) in variants.iter().enumerate() {
                body.push_str(&format!("case {:?}: {{ ", variant.tag));
                if method != "hash" {
                    body.push_str(&format!(
                        "if (right.tag !== {:?}) throw new globalThis.Error(\"invalid derived comparison\"); ",
                        variant.tag
                    ));
                }
                let members = variant
                    .payload
                    .as_ref()
                    .map(|payload| {
                        vec![(
                            "left.value".to_owned(),
                            "right.value".to_owned(),
                            &payload.dictionary,
                        )]
                    })
                    .unwrap_or_default();
                body.push_str(&structural_body(
                    method,
                    &members,
                    if transparent { None } else { Some(index) },
                )?);
                body.push_str(" } ");
            }
            body.push_str("} throw new globalThis.Error(\"invalid derived value\");");
            body
        }
    } else {
        let members = fields
            .iter()
            .map(|field| {
                (
                    format!("{}[{:?}]", private_value("left", private_head), field.name),
                    format!("{}[{:?}]", private_value("right", private_head), field.name),
                    &field.dictionary,
                )
            })
            .collect::<Vec<_>>();
        structural_body(method, &members, Some(0))?
    };
    let function = if method == "hash" {
        format!("(left: {head}): {result} => {{ {body} }}")
    } else {
        format!("(left: {head}) => (right: {head}): {result} => {{ {body} }}")
    };
    let inherited = if instance.supertrait_count > 0 {
        format!("...{}, ", crate::typescript::evidence_parameter_name(0))
    } else {
        String::new()
    };
    let dictionary = format!("{{ {inherited}{method}: {function} }}");
    let annotation = render_structural_constraint_type(&instance.trait_name, &head)?;
    Ok(
        if instance.type_parameters.is_empty() && instance.constraints.is_empty() {
            format!(
                "export const {}: {annotation} = {dictionary};",
                instance.dictionary_export
            )
        } else {
            let generics = super::render_arrow_type_parameters(&instance.type_parameters);
            let evidence = instance
                .constraints
                .iter()
                .enumerate()
                .map(|(index, _)| format!("__ssrg$input${index}: {}", super::ERASED_EVIDENCE_TYPE))
                .collect::<Vec<_>>()
                .join(", ");
            let bindings = instance
                .constraints
                .iter()
                .enumerate()
                .map(|(index, constraint)| {
                    let dictionary_type = render_structural_constraint_type(
                        &constraint.name,
                        &render_typescript_type(constraint.arguments.first().ok_or_else(|| {
                            emission_evidence_error(
                                "structural constraint must retain its head argument",
                            )
                        })?),
                    )?;
                    Ok(format!(
                        "const {} = __ssrg$input${index} as {dictionary_type};",
                        crate::typescript::evidence_parameter_name(index)
                    ))
                })
                .collect::<Lowered<Vec<_>>>()?
                .join(" ");
            format!(
            "export const {} = {generics}({evidence}): {annotation} => {{ {bindings} return {dictionary}; }};",
            instance.dictionary_export
        )
        },
    )
}

fn render_structural_constraint_type(trait_name: &str, head: &str) -> Lowered<String> {
    let eq = format!("eq: (left: {head}) => (right: {head}) => boolean");
    Ok(match trait_name {
        "Eq" => format!("{{ {eq} }}"),
        "Ord" => format!("{{ {eq}; compare: (left: {head}) => (right: {head}) => {{ readonly tag: \"Less\" | \"Equal\" | \"Greater\" }} }}"),
        "Hash" => format!("{{ hash: (value: {head}) => number }}"),
        _ => return Err(emission_evidence_error("structural constraint must be Eq, Ord or Hash")),
    })
}

fn structural_body(
    method: &str,
    members: &[(String, String, &TypeScriptShowDictionaryReference)],
    seed: Option<usize>,
) -> Lowered<String> {
    let calls = members
        .iter()
        .map(|(left, right, dictionary)| {
            let dictionary = render_dictionary_reference(dictionary);
            if method == "hash" {
                format!("{dictionary}.hash({left})")
            } else {
                format!("{dictionary}.{method}({left})({right})")
            }
        })
        .collect::<Vec<_>>();
    Ok(match method {
        "eq" => format!("return {};", if calls.is_empty() { "true".to_owned() } else { calls.join(" && ") }),
        "compare" => format!("{} return {{ tag: \"Equal\" }};", calls.iter().enumerate().map(|(index, call)| format!("const order{index} = {call}; if (order{index}.tag !== \"Equal\") return order{index};")).collect::<Vec<_>>().join(" ")),
        "hash" => match seed {
            Some(seed) => format!("let state = {seed}; {} return state | 0;", calls.iter().enumerate().map(|(index, call)| format!("const hash{index} = {call}; state = Math.imul(Math.imul(state ^ hash{index}, 16777619) ^ Math.floor(hash{index} / 4294967296), 16777619);")).collect::<Vec<_>>().join(" ")),
            None => {
                let [call] = calls.as_slice() else { return Err(emission_evidence_error("transparent Hash instance must retain exactly one payload")); };
                format!("return {call};")
            }
        },
        _ => return Err(emission_evidence_error("structural method must be eq, compare or hash")),
    })
}

fn render_derived_json_struct_instance(
    instance: &TypeScriptInstance,
    fields: &[TypeScriptDerivedShowField],
) -> Lowered<String> {
    let head = render_instance_head(instance)?;
    let names = render_string_array(fields.iter().map(|field| field.name.as_str()));
    let dictionaries = render_dictionary_thunk_array(fields.iter().map(|field| &field.dictionary));
    let direction = json_direction(instance)?;
    let helper = format!("_ssrg_json_derivedstruct_{direction}");
    Ok(render_derived_json_factory(
        instance,
        &head,
        format!("{helper}<{head}>({names}, {dictionaries})"),
    )?)
}

fn render_derived_json_adt_instance(
    instance: &TypeScriptInstance,
    variants: &[TypeScriptDerivedShowVariant],
    transparent_newtype: bool,
    erased: bool,
) -> Lowered<String> {
    let head = render_instance_head(instance)?;
    let direction = json_direction(instance)?;
    let body = if transparent_newtype {
        let variant = variants.first().ok_or_else(|| {
            emission_evidence_error("derived newtype JSON codec must retain its constructor")
        })?;
        let payload = variant.payload.as_ref().ok_or_else(|| {
            emission_evidence_error("derived newtype JSON codec must retain its representation")
        })?;
        let thunk = render_dictionary_thunk(&payload.dictionary);
        let helper = format!("_ssrg_json_derivednewtype_{direction}");
        if erased {
            let dictionary_type = if direction == "decode" {
                "_ssrg_json_JsonDecode"
            } else {
                "_ssrg_json_JsonEncode"
            };
            format!("{{ {direction}Json: value => (({thunk})() as unknown as {dictionary_type}<{head}>).{direction}Json(value) }}")
        } else if direction == "decode" {
            format!("{helper}<{head}>({:?}, {thunk})", variant.tag)
        } else {
            format!("{helper}<{head}>({thunk})")
        }
    } else {
        let cases = variants
            .iter()
            .map(|variant| {
                let dictionary = variant.payload.as_ref().map_or_else(
                    || "undefined".to_owned(),
                    |payload| render_dictionary_thunk(&payload.dictionary),
                );
                format!("[{:?}, {dictionary}]", variant.tag)
            })
            .collect::<Vec<_>>()
            .join(", ");
        let helper = format!("_ssrg_json_derivedadt_{direction}");
        format!("{helper}<{head}>([{cases}])")
    };
    Ok(render_derived_json_factory(instance, &head, body)?)
}

fn render_derived_json_factory(
    instance: &TypeScriptInstance,
    head: &str,
    dictionary: String,
) -> Lowered<String> {
    let dictionary_type = match instance.trait_name.as_str() {
        "JsonEncode" => "_ssrg_json_JsonEncode",
        "JsonDecode" => "_ssrg_json_JsonDecode",
        _ => {
            return Err(emission_evidence_error(
                "derived JSON trait must be JsonEncode or JsonDecode",
            ))
        }
    };
    if instance.type_parameters.is_empty() && instance.constraints.is_empty() {
        return Ok(format!(
            "export const {}: {dictionary_type}<{head}> = {dictionary};",
            instance.dictionary_export
        ));
    }
    let generics = super::render_arrow_type_parameters(&instance.type_parameters);
    let evidence = instance
        .constraints
        .iter()
        .enumerate()
        .map(|(index, constraint)| {
            format!(
                "{}: {}",
                crate::typescript::evidence_parameter_name(index),
                super::evidence_type(constraint),
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    Ok(format!(
        "export const {} = {generics}({evidence}): {dictionary_type}<{head}> => ({dictionary});",
        instance.dictionary_export
    ))
}

fn render_instance_head(instance: &TypeScriptInstance) -> Lowered<String> {
    Ok(render_typescript_type(
        instance.arguments.first().ok_or_else(|| {
            emission_evidence_error("derived instance must retain one head argument")
        })?,
    ))
}

fn json_direction(instance: &TypeScriptInstance) -> Lowered<&'static str> {
    Ok(match instance.trait_name.as_str() {
        "JsonEncode" => "encode",
        "JsonDecode" => "decode",
        _ => {
            return Err(emission_evidence_error(
                "derived JSON trait must be JsonEncode or JsonDecode",
            ))
        }
    })
}

fn render_string_array<'a>(values: impl IntoIterator<Item = &'a str>) -> String {
    format!(
        "[{}]",
        values
            .into_iter()
            .map(|value| format!("{value:?}"))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn render_dictionary_thunk_array<'a>(
    dictionaries: impl IntoIterator<Item = &'a TypeScriptShowDictionaryReference>,
) -> String {
    format!(
        "[{}]",
        dictionaries
            .into_iter()
            .map(render_dictionary_thunk)
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn render_dictionary_thunk(reference: &TypeScriptShowDictionaryReference) -> String {
    format!("() => ({})", render_dictionary_reference(reference))
}

fn render_derived_display_instance(
    instance: &TypeScriptInstance,
    display_type_local: Option<&str>,
    render_body: impl FnOnce(&str, &str) -> Lowered<String>,
) -> Lowered<String> {
    let display_type_local = display_type_local.ok_or_else(|| {
        emission_evidence_error("derived display instance must retain its dictionary type import")
    })?;
    let head = render_typescript_type(instance.arguments.first().ok_or_else(|| {
        emission_evidence_error("derived display instance must retain one head argument")
    })?);
    let method = match instance.trait_name.as_str() {
        "Show" => "show",
        "Debug" => "debug",
        _ => {
            return Err(emission_evidence_error(
                "derived display trait must be Show or Debug",
            ))
        }
    };
    let body = render_body(&head, method)?;
    let bounded = match instance.trait_name.as_str() {
        "Show" => "_ssrg_show_boundedShow",
        "Debug" => "_ssrg_debug_boundedDebug",
        _ => {
            return Err(emission_evidence_error(
                "derived display trait must be Show or Debug",
            ))
        }
    };
    let dictionary = format!("{bounded}({body})");
    if instance.type_parameters.is_empty() && instance.constraints.is_empty() {
        return Ok(format!(
            "export const {}: {display_type_local}<{head}> = {dictionary};",
            instance.dictionary_export
        ));
    }
    let generics = super::render_arrow_type_parameters(&instance.type_parameters);
    let evidence = instance
        .constraints
        .iter()
        .enumerate()
        .map(|(index, constraint)| {
            format!(
                "{}: {}",
                crate::typescript::evidence_parameter_name(index),
                super::evidence_type(constraint),
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    Ok(format!(
        "export const {} = {generics}({evidence}): {display_type_local}<{head}> => ({dictionary});",
        instance.dictionary_export
    ))
}

fn render_user_defined_instance(
    instance: &TypeScriptInstance,
    methods: &[TypeScriptInstanceMethod],
) -> String {
    let inherited = (0..instance.supertrait_count)
        .map(|index| format!("...{}", crate::typescript::evidence_parameter_name(index)));
    let body = inherited
        .chain(methods.iter().flat_map(|method| {
            let parameters = super::evidence_parameters(
                &method.parameters,
                instance.constraints.len(),
                &method.constraints,
            );
            let ordinary = format!(
                "{:?}: {}",
                method.name,
                super::render_function_body_with_return(
                    &method.type_parameters,
                    &parameters,
                    &method.body,
                    method.is_async,
                    false,
                    None,
                    method.return_type.as_ref(),
                    false,
                )
            );
            let mut entries = vec![ordinary];
            if !method.constraints.is_empty() && !method.parameters.is_empty() {
                let mut parameters = parameters;
                parameters.rotate_right(method.constraints.len());
                entries.push(format!(
                    "{:?}: {}",
                    crate::method_value_factory_name(&method.name),
                    super::render_function_body_with_return(
                        &method.type_parameters,
                        &parameters,
                        &method.body,
                        method.is_async,
                        false,
                        None,
                        method.return_type.as_ref(),
                        false,
                    )
                ));
            }
            entries
        }))
        .collect::<Vec<_>>()
        .join(", ");
    let dictionary = format!("{{ {body} }}");
    if instance.type_parameters.is_empty() && instance.constraints.is_empty() {
        return format!(
            "export const {} = {dictionary} as const;",
            instance.dictionary_export
        );
    }

    let generics = super::render_arrow_type_parameters(&instance.type_parameters);
    let evidence = instance
        .constraints
        .iter()
        .enumerate()
        .map(|(index, constraint)| {
            format!(
                "{}: {}",
                crate::typescript::evidence_parameter_name(index),
                super::evidence_type(constraint),
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "export const {} = {generics}({evidence}) => ({dictionary}) as const;",
        instance.dictionary_export
    )
}

fn render_derived_adt_body(
    head: &str,
    method: &str,
    variants: &[TypeScriptDerivedShowVariant],
    erased: bool,
) -> Lowered<String> {
    if erased {
        let variant = variants
            .first()
            .ok_or_else(|| emission_evidence_error("erased newtype constructor"))?;
        let payload = variant
            .payload
            .as_ref()
            .ok_or_else(|| emission_evidence_error("erased newtype must retain its payload"))?;
        return Ok(format!(
            r#"(value: {head}, payload): string => {:?} + " " + payload({}, value), (): boolean => true"#,
            variant.tag,
            render_dictionary_reference(&payload.dictionary)
        ));
    }
    if variants.is_empty() {
        return Ok(format!("(value: {head}): string => value"));
    }
    let cases = variants
        .iter()
        .map(render_derived_adt_variant)
        .collect::<Vec<_>>()
        .join(" ");
    let _ = method;
    // A variant with a payload is an application, so it needs parentheses
    // when it is itself another constructor's payload.
    let applications = variants
        .iter()
        .filter(|variant| variant.payload.is_some())
        .map(|variant| format!("value.tag === {:?}", variant.tag))
        .collect::<Vec<_>>();
    let grouped = if applications.is_empty() {
        String::new()
    } else {
        format!(
            ", (value: {head}): boolean => {}",
            applications.join(" || ")
        )
    };
    Ok(format!(
        "(value: {head}, payload): string => {{ switch (value.tag) {{ {cases} }} }}{grouped}"
    ))
}

fn render_derived_adt_variant(variant: &TypeScriptDerivedShowVariant) -> String {
    let tag = format!("{:?}", variant.tag);
    let result = match &variant.payload {
        None => tag.clone(),
        Some(payload) => format!(
            "{tag} + \" \" + payload({}, value.value)",
            render_dictionary_reference(&payload.dictionary),
        ),
    };
    format!("case {tag}: return {result};")
}

fn render_derived_struct_body(
    head: &str,
    method: &str,
    fields: &[TypeScriptDerivedShowField],
    private_head: Option<&str>,
) -> String {
    let rendered_fields = fields
        .iter()
        .map(|field| {
            format!(
                "{:?} + {}.{method}({}[{:?}])",
                format!("{}: ", field.name),
                render_dictionary_reference(&field.dictionary),
                private_value("value", private_head),
                field.name,
            )
        })
        .collect::<Vec<_>>()
        .join(" + \", \" + ");
    let type_name = head.split('<').next().unwrap_or(head);
    let body = if rendered_fields.is_empty() {
        format!("{:?}", format!("{type_name} {{}}"))
    } else {
        format!(
            "{:?} + {rendered_fields} + {:?}",
            format!("{type_name} {{ "),
            " }"
        )
    };
    format!("(value: {head}): string => {body}")
}

fn render_dictionary_reference(reference: &TypeScriptShowDictionaryReference) -> String {
    match reference {
        TypeScriptShowDictionaryReference::Runtime { local, .. } => local.clone(),
        TypeScriptShowDictionaryReference::Local {
            dictionary_export, ..
        } => dictionary_export.clone(),
        TypeScriptShowDictionaryReference::Imported { local, .. } => local.clone(),
        TypeScriptShowDictionaryReference::Expression { expression } => {
            format!("({})", super::render_typescript_expr(expression))
        }
    }
}

#[cfg(test)]
mod tests;

fn private_value(value: &str, private_head: Option<&str>) -> String {
    private_head.map_or_else(
        || value.to_owned(),
        |head| format!("({value} as unknown as {head})"),
    )
}
