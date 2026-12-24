use crate::{
    TypeScriptDecisionBinding, TypeScriptDecisionBranch, TypeScriptDecisionProjection,
    TypeScriptDecisionTest, TypeScriptExpr, TypeScriptType,
};

use super::render_typescript_expr;
use crate::typescript::types::render_typescript_type;

const SCRUTINEE_NAME: &str = "$ssrg_match";

pub(super) fn render_decision(
    scrutinee: &TypeScriptExpr,
    scrutinee_type: &TypeScriptType,
    branches: &[TypeScriptDecisionBranch],
    type_ref: &TypeScriptType,
) -> String {
    render_decision_with_branch_renderer(scrutinee, scrutinee_type, branches, type_ref, &|branch| {
        render_typescript_expr(&branch.value)
    })
}

pub(super) fn render_decision_with_branch_renderer(
    scrutinee: &TypeScriptExpr,
    scrutinee_type: &TypeScriptType,
    branches: &[TypeScriptDecisionBranch],
    type_ref: &TypeScriptType,
    render_value: &dyn Fn(&TypeScriptDecisionBranch) -> String,
) -> String {
    let body = if branches.iter().any(|branch| branch.list_prefix.is_some()) {
        render_prefix_branches(branches, type_ref, render_value)
    } else {
        render_branches(branches, type_ref, render_value)
    };
    format!(
        "(({SCRUTINEE_NAME}: {}): {} => {body})({})",
        render_typescript_type(scrutinee_type),
        render_typescript_type(type_ref),
        render_typescript_expr(scrutinee)
    )
}

fn render_prefix_branches(
    branches: &[TypeScriptDecisionBranch],
    result: &TypeScriptType,
    render_value: &dyn Fn(&TypeScriptDecisionBranch) -> String,
) -> String {
    // The caller selects this path only after finding a list-prefix plan.
    let length = branches
        .iter()
        .filter_map(|branch| branch.list_prefix.as_ref().map(|plan| plan.length))
        .max()
        .unwrap();
    let mut body = format!("{{ const $ssrg_prefix0 = {SCRUTINEE_NAME};");
    for index in 1..=length {
        body.push_str(&format!("let $ssrg_prefix{index} = {SCRUTINEE_NAME};"));
    }
    body.push_str(&format!(
        "return {}; }}",
        render_prefix_branch_expression(branches, result, render_value)
    ));
    body
}

fn render_prefix_branch_expression(
    branches: &[TypeScriptDecisionBranch],
    result: &TypeScriptType,
    render_value: &dyn Fn(&TypeScriptDecisionBranch) -> String,
) -> String {
    let Some((branch, rest)) = branches.split_first() else {
        return "((): never => { throw new globalThis.Error(\"non-exhaustive Seseragi match\"); })()"
            .to_owned();
    };
    let Some(plan) = &branch.list_prefix else {
        let value = render_with_bindings(&branch.bindings, &render_value(branch), result);
        return match render_condition(branch) {
            Some(condition) => format!(
                "{condition} ? {value} : {}",
                render_prefix_branch_expression(rest, result, render_value)
            ),
            None => value,
        };
    };
    let mut parts = vec!["$ssrg_prefix0.tag === \"Cons\"".to_owned()];
    for index in 1..=plan.length {
        let test = if index < plan.length {
            format!("$ssrg_prefix{index}.tag === \"Cons\"")
        } else if !plan.minimum {
            format!("$ssrg_prefix{index}.tag === \"Empty\"")
        } else {
            "true".to_owned()
        };
        parts.push(format!(
            "($ssrg_prefix{index} = $ssrg_prefix{}.tail, {test})",
            index - 1
        ));
    }
    parts.extend(
        branch.tests[1..]
            .iter()
            .map(|test| render_test_with_prefix(test, true)),
    );
    if let Some(guard) = &branch.guard {
        parts.push(render_with_bindings_and_prefix(
            &branch.bindings,
            &render_typescript_expr(guard),
            &TypeScriptType::Boolean,
            true,
        ));
    }
    let value =
        render_with_bindings_and_prefix(&branch.bindings, &render_value(branch), result, true);
    format!(
        "{} ? {value} : {}",
        parts.join(" && "),
        render_prefix_branch_expression(rest, result, render_value)
    )
}

fn render_branches(
    branches: &[TypeScriptDecisionBranch],
    result: &TypeScriptType,
    render_value: &dyn Fn(&TypeScriptDecisionBranch) -> String,
) -> String {
    let Some((branch, rest)) = branches.split_first() else {
        return "((): never => { throw new globalThis.Error(\"non-exhaustive Seseragi match\"); })()"
            .to_owned();
    };
    let value = render_with_bindings(&branch.bindings, &render_value(branch), result);
    let Some(condition) = render_condition(branch) else {
        return value;
    };
    format!(
        "{condition} ? {value} : {}",
        render_branches(rest, result, render_value)
    )
}

fn render_condition(branch: &TypeScriptDecisionBranch) -> Option<String> {
    let mut parts = branch.tests.iter().map(render_test).collect::<Vec<_>>();
    if let Some(guard) = &branch.guard {
        parts.push(render_with_bindings(
            &branch.bindings,
            &render_typescript_expr(guard),
            &TypeScriptType::Boolean,
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" && "))
}

fn render_test(test: &TypeScriptDecisionTest) -> String {
    render_test_with_prefix(test, false)
}

fn render_test_with_prefix(test: &TypeScriptDecisionTest, prefix: bool) -> String {
    let project = |path: &[TypeScriptDecisionProjection]| render_prefix_path(path, prefix);
    match test {
        TypeScriptDecisionTest::NumberEquals { path, value } => {
            format!("{} === {value}", project(path))
        }
        TypeScriptDecisionTest::StringEquals { path, value } => {
            format!("{} === {}", project(path), super::render_string(value))
        }
        TypeScriptDecisionTest::BooleanEquals { path, value } => {
            format!("{} === {value}", project(path))
        }
        TypeScriptDecisionTest::TagEquals { path, tag } => {
            format!("{}.tag === {tag:?}", project(path))
        }
        TypeScriptDecisionTest::ArrayLength {
            path,
            length,
            minimum,
        } => format!(
            "{}.length {} {length}",
            project(path),
            if *minimum { ">=" } else { "===" }
        ),
        TypeScriptDecisionTest::ListLength {
            path,
            length,
            minimum,
        } => render_list_length_test(&project(path), *length, *minimum),
        TypeScriptDecisionTest::Invalid => "false".to_owned(),
    }
}

fn render_with_bindings(
    bindings: &[TypeScriptDecisionBinding],
    expression: &str,
    result: &TypeScriptType,
) -> String {
    render_with_bindings_and_prefix(bindings, expression, result, false)
}

fn render_with_bindings_and_prefix(
    bindings: &[TypeScriptDecisionBinding],
    expression: &str,
    result: &TypeScriptType,
    prefix: bool,
) -> String {
    if bindings.is_empty() {
        return expression.to_owned();
    }
    let parameters = bindings
        .iter()
        .map(|binding| {
            format!(
                "{}: {}",
                binding.name,
                render_typescript_type(&binding.type_ref)
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let arguments = bindings
        .iter()
        .map(|binding| render_prefix_path(&binding.path, prefix))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "(({parameters}): {} => {expression})({arguments})",
        render_typescript_type(result)
    )
}

fn render_prefix_path(path: &[TypeScriptDecisionProjection], prefix: bool) -> String {
    if prefix {
        match path.first() {
            Some(TypeScriptDecisionProjection::ListElement { index }) => {
                return render_projection_path(&format!("$ssrg_prefix{index}.head"), &path[1..]);
            }
            Some(TypeScriptDecisionProjection::ListRest { start }) => {
                return render_projection_path(&format!("$ssrg_prefix{start}"), &path[1..]);
            }
            _ => {}
        }
    }
    render_projection_path(SCRUTINEE_NAME, path)
}

fn render_projection_path(root: &str, path: &[TypeScriptDecisionProjection]) -> String {
    let mut value = root.to_owned();
    let mut query_payload = None;
    for projection in path {
        let previous_query_payload = query_payload.take();
        value = match projection {
            TypeScriptDecisionProjection::TupleElement { index } => {
                format!("{value}[{index}]")
            }
            TypeScriptDecisionProjection::ArrayElement { index } => {
                format!("{value}[{index}]")
            }
            TypeScriptDecisionProjection::ArrayRest { start } => {
                format!("{value}.slice({start})")
            }
            TypeScriptDecisionProjection::ListElement { index } => {
                format!("{}.head", render_list_tail(&value, *index))
            }
            TypeScriptDecisionProjection::ListRest { start } => render_list_tail(&value, *start),
            TypeScriptDecisionProjection::RecordField { name } => {
                format!("{value}[{name:?}]")
            }
            TypeScriptDecisionProjection::OptionalRecordField { name } => {
                let payload = format!("{value}[{name:?}]!");
                query_payload = Some(payload);
                format!(
                    "(($ssrg_record) => Object.prototype.hasOwnProperty.call($ssrg_record, {name:?}) ? ({{ tag: \"Just\", value: $ssrg_record[{name:?}] as Required<typeof $ssrg_record>[{name:?}] }} as const) : ({{ tag: \"Nothing\" }} as const))({value})"
                )
            }
            TypeScriptDecisionProjection::AdtPayload => {
                previous_query_payload.unwrap_or_else(|| format!("{value}.value"))
            }
        };
    }
    value
}

fn render_list_length_test(value: &str, length: usize, minimum: bool) -> String {
    let mut parts = (0..length)
        .map(|index| format!("{}.tag === \"Cons\"", render_list_tail(value, index)))
        .collect::<Vec<_>>();
    if !minimum {
        parts.push(format!(
            "{}.tag === \"Empty\"",
            render_list_tail(value, length)
        ));
    }
    if parts.is_empty() {
        "true".to_owned()
    } else {
        parts.join(" && ")
    }
}

fn render_list_tail(value: &str, count: usize) -> String {
    (0..count).fold(value.to_owned(), |value, _| format!("{value}.tail"))
}

#[cfg(test)]
mod tests {
    use super::{render_list_length_test, render_projection_path};
    use crate::TypeScriptDecisionProjection;

    #[test]
    fn renders_nested_tuple_payload_projection() {
        assert_eq!(
            render_projection_path(
                "$value",
                &[
                    TypeScriptDecisionProjection::TupleElement { index: 1 },
                    TypeScriptDecisionProjection::AdtPayload,
                ],
            ),
            "$value[1].value"
        );
    }

    #[test]
    fn renders_array_and_list_rest_projections() {
        assert_eq!(
            render_projection_path(
                "$value",
                &[TypeScriptDecisionProjection::ArrayRest { start: 2 }],
            ),
            "$value.slice(2)"
        );
        assert_eq!(
            render_projection_path(
                "$value",
                &[TypeScriptDecisionProjection::ListElement { index: 2 }],
            ),
            "$value.tail.tail.head"
        );
        assert_eq!(
            render_projection_path(
                "$value",
                &[TypeScriptDecisionProjection::ListRest { start: 2 }],
            ),
            "$value.tail.tail"
        );
    }

    #[test]
    fn renders_list_length_tests_without_measuring_the_list() {
        assert_eq!(
            render_list_length_test("$value", 0, false),
            "$value.tag === \"Empty\""
        );
        assert_eq!(
            render_list_length_test("$value", 2, true),
            "$value.tag === \"Cons\" && $value.tail.tag === \"Cons\""
        );
    }
}
