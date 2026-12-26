use super::*;
use crate::surface::parse_surface_ast;
use crate::surface_model::{
    SurfaceBlockItem, SurfaceDecl, SurfaceDoItem, SurfacePattern, SurfaceRecordItem,
    SurfaceRecordPatternField,
};

fn first_body(source: &str) -> SurfaceExpr {
    let module = parse_surface_ast("main.ssrg", source);
    match &module.declarations[0] {
        SurfaceDecl::Let { body, .. }
        | SurfaceDecl::Fn { body, .. }
        | SurfaceDecl::EffectFn { body, .. } => body.clone().expect("valid declaration body"),
        declaration => panic!("declaration has no expression body: {declaration:?}"),
    }
}

#[test]
fn parses_curried_application_left_associatively_before_binary_operators() {
    let body = first_body("pub fn use value: Int -> Int = add value 1 + 2\n");

    let SurfaceExpr::Binary { left, right, .. } = body else {
        panic!("expected binary expression");
    };
    assert!(matches!(*right, SurfaceExpr::Integer { ref raw, .. } if raw == "2"));
    let SurfaceExpr::Application {
        function, argument, ..
    } = *left
    else {
        panic!("expected outer application");
    };
    assert!(matches!(*argument, SurfaceExpr::Integer { ref raw, .. } if raw == "1"));
    let SurfaceExpr::Application {
        function, argument, ..
    } = *function
    else {
        panic!("expected inner application");
    };
    assert!(matches!(*function, SurfaceExpr::Name { ref name, .. } if name == "add"));
    assert!(matches!(*argument, SurfaceExpr::Name { ref name, .. } if name == "value"));
}

#[test]
fn parses_logical_precedence_and_left_associativity() {
    let body = first_body(
        "pub fn decide a: Int -> b: Int -> c: Int -> fallback: Bool -> Bool = a < b && b < c || fallback\n",
    );

    let SurfaceExpr::Binary {
        operator,
        left,
        right,
        ..
    } = body
    else {
        panic!("expected outer logical expression");
    };
    assert_eq!(operator, "||");
    assert!(matches!(*right, SurfaceExpr::Name { ref name, .. } if name == "fallback"));
    assert!(matches!(
        *left,
        SurfaceExpr::Binary {
            ref operator,
            ref left,
            ref right,
            ..
        } if operator == "&&"
            && matches!(left.as_ref(), SurfaceExpr::Binary { operator, .. } if operator == "<")
            && matches!(right.as_ref(), SurfaceExpr::Binary { operator, .. } if operator == "<")
    ));

    let left_associative = first_body(
        "pub fn all first: Bool -> second: Bool -> third: Bool -> Bool = first && second && third\n",
    );
    assert!(matches!(
        left_associative,
        SurfaceExpr::Binary {
            operator,
            left,
            ..
        } if operator == "&&"
            && matches!(*left, SurfaceExpr::Binary { ref operator, .. } if operator == "&&")
    ));
}

#[test]
fn parses_template_text_and_interpolated_expressions() {
    let source = "pub fn greet name: String -> String = `Hello, ${name |> identity}!`\n";
    let body = first_body(source);

    let SurfaceExpr::Template { parts, .. } = body else {
        panic!("expected template expression");
    };
    assert!(matches!(
        &parts[0],
        crate::SurfaceTemplatePart::Text { value, .. } if value == "Hello, "
    ));
    assert!(matches!(
        &parts[1],
        crate::SurfaceTemplatePart::Interpolation { value, .. }
            if matches!(value.as_ref(), SurfaceExpr::Application { .. })
    ));
    assert!(matches!(
        &parts[2],
        crate::SurfaceTemplatePart::Text { value, .. } if value == "!"
    ));
}

#[test]
fn parses_multiline_templates_and_literal_interpolation_markers() {
    let body = first_body("pub let message: String = `first\\${value}\r\nsecond ${\"ok\"}`\n");

    let SurfaceExpr::Template { parts, .. } = body else {
        panic!("expected template expression");
    };
    assert!(matches!(
        &parts[0],
        crate::SurfaceTemplatePart::Text { value, .. }
            if value == "first${value}\nsecond "
    ));
    assert!(matches!(
        &parts[1],
        crate::SurfaceTemplatePart::Interpolation { value, .. }
            if matches!(value.as_ref(), SurfaceExpr::String { raw, .. } if raw == "\"ok\"")
    ));
}

#[test]
fn parses_record_literals_with_explicit_and_shorthand_fields() {
    let body = first_body(
        "pub fn profile name: String -> score: Int -> { name: String, score: Int } = { name, score: score }\n",
    );

    let SurfaceExpr::Record { items, .. } = body else {
        panic!("expected record expression");
    };
    assert_eq!(items.len(), 2);
    assert!(matches!(
        &items[0],
        SurfaceRecordItem::Field { name, value: SurfaceExpr::Name { name: value, .. }, .. }
            if name == "name" && value == "name"
    ));
    assert!(matches!(
        &items[1],
        SurfaceRecordItem::Field { name, value: SurfaceExpr::Name { name: value, .. }, .. }
            if name == "score" && value == "score"
    ));
}

#[test]
fn parses_pure_blocks_with_sequential_local_declarations() {
    let body = first_body(
        "fn calculate base: Int -> Int = {\n\
           let offset: Int = 2\n\
           fn add value: Int -> Int = value + offset\n\
           add base\n\
         }\n",
    );

    let SurfaceExpr::Block { items, result, .. } = body else {
        panic!("expected pure block");
    };
    assert!(matches!(
        items.as_slice(),
        [
            SurfaceBlockItem::Let {
                pattern: SurfacePattern::Name { name: offset, .. },
                ..
            },
            SurfaceBlockItem::Function { name: add, .. }
        ] if offset == "offset" && add == "add"
    ));
    assert!(matches!(
        result.as_ref(),
        SurfaceExpr::Application { function, argument, .. }
            if matches!(function.as_ref(), SurfaceExpr::Name { name, .. } if name == "add")
                && matches!(argument.as_ref(), SurfaceExpr::Name { name, .. } if name == "base")
    ));
}

#[test]
fn keeps_record_literals_distinct_from_pure_blocks() {
    let record = first_body("fn profile name: String -> { name: String } = { name: name }\n");
    assert!(matches!(record, SurfaceExpr::Record { .. }));

    let block = first_body("fn identity value: Int -> Int = { value }\n");
    assert!(matches!(block, SurfaceExpr::Block { items, .. } if items.is_empty()));
}

#[test]
fn parses_record_spread_in_source_order() {
    let body = first_body(
        "pub fn relabel base: { label: String } -> { label: String } = { ...base, label: \"next\" }\n",
    );

    let SurfaceExpr::Record { items, .. } = body else {
        panic!("expected record expression");
    };
    assert!(matches!(
        &items[0],
        SurfaceRecordItem::Spread { value, .. }
            if matches!(value, SurfaceExpr::Name { name, .. } if name == "base")
    ));
    assert!(matches!(
        &items[1],
        SurfaceRecordItem::Field { name, .. } if name == "label"
    ));
}

#[test]
fn parses_nominal_struct_values_and_patterns() {
    let module = parse_surface_ast(
        "main.ssrg",
        "fn rename user: User -> User = User { ...user, name: \"Mio\" }\n\
         fn display user: User -> String = match user { User { name } -> name }\n",
    );
    let SurfaceDecl::Fn { body, .. } = &module.declarations[0] else {
        panic!("expected rename function");
    };
    assert!(matches!(
        body,
        Some(SurfaceExpr::Struct { name, items, .. })
            if name == "User" && items.len() == 2
    ));
    let SurfaceDecl::Fn { body, .. } = &module.declarations[1] else {
        panic!("expected display function");
    };
    let Some(SurfaceExpr::Match { arms, .. }) = body else {
        panic!("expected match");
    };
    assert!(matches!(
        &arms[0].pattern,
        SurfacePattern::Struct { name, fields, .. }
            if name == "User" && fields.len() == 1
    ));
}

#[test]
fn parses_explicit_struct_type_arguments() {
    let body = first_body("pub let boxed = Box<String> { value: \"hello\" }\n");

    let SurfaceExpr::Struct {
        name,
        type_arguments: Some(type_arguments),
        items,
        ..
    } = body
    else {
        panic!("expected explicitly typed struct expression");
    };
    assert_eq!(name, "Box");
    assert_eq!(items.len(), 1);
    assert!(matches!(
        type_arguments.as_slice(),
        [crate::TypeRef::Named { name, arguments, .. }]
            if name == "String" && arguments.is_empty()
    ));
}

#[test]
fn keeps_qualified_construction_syntax_available_for_name_resolution() {
    for expression in [
        "domain.Box { value }",
        "domain.Box<Int> { value }",
        "domain.Box { ...base, value: 1 }",
        "domain.Empty {}",
    ] {
        let source = format!("pub let boxed = {expression}\n");
        let SurfaceExpr::Application {
            function,
            argument,
            span,
        } = first_body(&source)
        else {
            panic!("expected a qualified construction: {expression}");
        };
        let SurfaceExpr::Member {
            receiver,
            field,
            field_span,
            type_arguments,
            ..
        } = *function
        else {
            panic!("expected a qualified head");
        };
        assert!(matches!(*receiver, SurfaceExpr::Name { ref name, .. } if name == "domain"));
        assert_eq!(&source[field_span.start..field_span.end], field);
        assert_eq!(type_arguments.is_some(), expression.contains("<Int>"));
        if expression.contains("{ value }") {
            assert!(
                matches!(*argument, SurfaceExpr::Block { ref items, ref result, .. }
                if items.is_empty() && matches!(result.as_ref(), SurfaceExpr::Name { name, .. } if name == "value"))
            );
        } else {
            assert!(matches!(*argument, SurfaceExpr::Record { .. }));
        }
        assert_eq!(&source[span.start..span.end], expression);
    }
}

#[test]
fn keeps_qualified_comparisons_and_match_braces_out_of_struct_heads() {
    let compared = first_body("pub let value = domain.First < domain.Last\n");
    assert!(matches!(compared, SurfaceExpr::Binary { operator, .. } if operator == "<"));
    let matched = first_body("pub let value = match domain.Empty { _ -> 1 }\n");
    assert!(matches!(
        matched,
        SurfaceExpr::Match { scrutinee, .. }
            if matches!(*scrutinee, SurfaceExpr::Member { ref field, .. } if field == "Empty")
    ));
}

#[test]
fn parses_explicit_call_site_type_arguments_on_names_and_members() {
    let name_call = first_body("pub let value = choose<Int, String> 1\n");
    assert!(matches!(
        name_call,
        SurfaceExpr::Application { function, .. }
            if matches!(
                function.as_ref(),
                SurfaceExpr::Name {
                    name,
                    type_arguments: Some(arguments),
                    ..
                } if name == "choose" && arguments.len() == 2
            )
    ));

    let member_call = first_body("pub let value = effects.recurs<Int> 2\n");
    assert!(matches!(
        member_call,
        SurfaceExpr::Application { function, .. }
            if matches!(
                function.as_ref(),
                SurfaceExpr::Member {
                    field,
                    type_arguments: Some(arguments),
                    ..
                } if field == "recurs" && arguments.len() == 1
            )
    ));
}

#[test]
fn keeps_uppercase_comparisons_when_type_arguments_are_not_followed_by_a_struct_body() {
    let body = first_body("pub let compared = Left < Right > Value\n");

    // Chained comparisons stay an unassociated chain; name resolution reports
    // them as `operator.comparison-chain`.
    assert!(
        matches!(
            &body,
            SurfaceExpr::InfixChain { first, steps, .. }
                if matches!(first.as_ref(), SurfaceExpr::Name { name, .. } if name == "Left")
                    && steps.iter().map(|step| step.operator.as_str()).eq(["<", ">"])
                    && matches!(&steps[1].operand, SurfaceExpr::Name { name, .. } if name == "Value")
        ),
        "{body:#?}"
    );
}

#[test]
fn parses_required_record_field_access_without_baking_in_namespace_resolution() {
    let body = first_body("pub fn name user: { name: String } -> String = user.name\n");

    assert!(matches!(
        body,
        SurfaceExpr::Member { receiver, field, .. }
            if field == "name"
                && matches!(receiver.as_ref(), SurfaceExpr::Name { name, .. } if name == "user")
    ));
}

#[test]
fn rejects_invalid_template_escapes_instead_of_erasing_text() {
    let body = first_body(
        r#"pub let message: String = `bad\qescape`
"#,
    );

    assert!(matches!(body, SurfaceExpr::Error { .. }));
}

#[test]
fn preserves_grouped_expression_boundaries() {
    let body = first_body("pub fn grouped value: Int -> Int = add (value + 1) 2\n");

    let SurfaceExpr::Application { function, .. } = body else {
        panic!("expected outer application");
    };
    let SurfaceExpr::Application { argument, .. } = *function else {
        panic!("expected application containing grouped argument");
    };
    assert!(matches!(
        *argument,
        SurfaceExpr::Grouped { value, .. }
            if matches!(*value, SurfaceExpr::Binary { ref operator, .. } if operator == "+")
    ));
}

#[test]
fn parses_an_arithmetic_operator_as_a_grouped_function_value() {
    for operator in ["+", "-", "*", "/", "%", "**"] {
        let source = format!("pub let operation: (Int -> Int -> Int) = ({operator})\n");
        let body = first_body(&source);

        assert!(matches!(
            body,
            SurfaceExpr::Grouped { value, .. }
                if matches!(*value, SurfaceExpr::Name { ref name, .. } if name == operator)
        ));
    }
}

#[test]
fn parses_equality_operators_as_grouped_function_values() {
    for operator in ["==", "!="] {
        let source = format!("pub let compare: (Int -> Int -> Bool) = ({operator})\n");
        let body = first_body(&source);
        let operator_start = source.find(operator).unwrap();

        assert!(matches!(
            body,
            SurfaceExpr::Grouped { value, .. }
                if matches!(
                    *value,
                    SurfaceExpr::Name {
                        ref name,
                        span: ByteSpan { start, end },
                        ..
                    } if name == operator
                        && start == operator_start
                        && end == operator_start + operator.len()
                )
        ));
    }
}

#[test]
fn parses_a_custom_operator_run_as_a_grouped_function_value() {
    let source = "pub let compose: (Int -> Int -> Int) = (<.>)\n";
    let body = first_body(source);
    let operator_start = source.find("<.>").unwrap();

    assert!(matches!(
        body,
        SurfaceExpr::Grouped { value, .. }
            if matches!(
                *value,
                SurfaceExpr::Name {
                    ref name,
                    span: ByteSpan { start, end },
                    ..
                } if name == "<.>"
                    && start == operator_start
                    && end == operator_start + 3
            )
    ));
}

#[test]
fn parses_annotated_and_curried_lambdas_as_nested_expressions() {
    let body = first_body("fn answer -> Int = combine (\\first: Int second -> first + second)\n");
    let SurfaceExpr::Application { argument, .. } = body else {
        panic!("expected lambda argument")
    };
    let SurfaceExpr::Grouped { value, .. } = argument.as_ref() else {
        panic!("expected grouped lambda")
    };
    let SurfaceExpr::Lambda {
        parameter: first,
        body,
        ..
    } = value.as_ref()
    else {
        panic!("expected outer lambda")
    };
    assert_eq!(first.name, "first");
    assert!(matches!(
        first.type_ref,
        Some(crate::TypeRef::Named { ref name, .. }) if name == "Int"
    ));
    let SurfaceExpr::Lambda {
        parameter: second,
        body,
        ..
    } = body.as_ref()
    else {
        panic!("expected inner lambda")
    };
    assert_eq!(second.name, "second");
    assert!(second.type_ref.is_none());
    assert!(matches!(body.as_ref(), SurfaceExpr::Binary { operator, .. } if operator == "+"));
}

#[test]
fn parses_a_lambda_discard_parameter() {
    let body = first_body("pub let keep: (Int -> String) = \\_ -> \"ok\"\n");
    let SurfaceExpr::Lambda {
        parameter, body, ..
    } = body
    else {
        panic!("expected lambda")
    };
    assert_eq!(parameter.name, "_");
    assert!(parameter.type_ref.is_none());
    assert!(matches!(body.as_ref(), SurfaceExpr::String { .. }));
}

#[test]
fn parses_tuple_values_without_losing_grouped_expressions() {
    let body = first_body("pub fn pair left: Int -> right: Bool -> (Int, Bool) = (left, right)\n");

    assert!(matches!(
        body,
        SurfaceExpr::Tuple { elements, .. }
            if elements.len() == 2
                && matches!(&elements[0], SurfaceExpr::Name { name, .. } if name == "left")
                && matches!(&elements[1], SurfaceExpr::Name { name, .. } if name == "right")
    ));
}

#[test]
fn parses_signal_read_and_assignment_with_fixed_precedence() {
    let read = first_body("pub fn snapshot source: Signal<Int> -> Task<Int> = *source\n");
    assert!(matches!(
        read,
        SurfaceExpr::Prefix {
            operator,
            operand,
            ..
        } if operator == "*"
            && matches!(*operand, SurfaceExpr::Name { ref name, .. } if name == "source")
    ));

    let assignment =
        first_body("pub fn replace target: MutableSignal<Int> -> Task<Unit> = target := 1 + 2\n");
    assert!(matches!(
        assignment,
        SurfaceExpr::Assignment { target, value, .. }
            if matches!(*target, SurfaceExpr::Name { ref name, .. } if name == "target")
                && matches!(*value, SurfaceExpr::Binary { ref operator, .. } if operator == "+")
    ));
}

#[test]
fn parses_trait_operators_as_grouped_function_values() {
    for operator in [":", "<$>", "<*>", ">>=", "<", "<=", ">", ">="] {
        let source = format!("pub let operation = ({operator})\n");
        let body = first_body(&source);
        let operator_start = source.find(operator).unwrap();

        assert!(matches!(
            body,
            SurfaceExpr::Grouped { value, .. }
                if matches!(
                    *value,
                    SurfaceExpr::Name {
                        ref name,
                        span: ByteSpan { start, end },
                        ..
                    } if name == operator
                        && start == operator_start
                        && end == operator_start + operator.len()
                )
        ));
    }
}

#[test]
fn rejects_non_referenceable_and_pending_operator_sections_as_expressions() {
    for operator in ["&&", "||", "??", "|>", "$", ":=", "!", "..", "..=", "^"] {
        let source = format!("pub let operation = ({operator})\n");
        let body = first_body(&source);
        let operator_start = source.find(operator).unwrap();

        assert!(matches!(
            body,
            SurfaceExpr::Grouped { value, .. }
                if matches!(
                    *value,
                    SurfaceExpr::Error {
                        span: ByteSpan { start, end },
                    } if start == operator_start && end == operator_start + operator.len()
                )
        ));
    }
}

#[test]
fn keeps_a_tuple_as_one_application_argument() {
    let body =
        first_body("pub fn usePair left: Int -> right: Bool -> Int = consume (left, right)\n");

    assert!(matches!(
        body,
        SurfaceExpr::Application { argument, .. }
            if matches!(*argument, SurfaceExpr::Tuple { ref elements, .. } if elements.len() == 2)
    ));
}

#[test]
fn rejects_one_element_and_trailing_comma_tuples() {
    for source in ["pub let singleton = (1,)\n", "pub let trailing = (1, 2,)\n"] {
        let module = parse_surface_ast("main.ssrg", source);
        assert!(matches!(
            &module.declarations[0],
            SurfaceDecl::Let {
                body: Some(SurfaceExpr::Error { .. }),
                ..
            }
        ));
    }
}

#[test]
fn parses_nested_tuple_patterns_in_do_bindings() {
    let body =
        first_body("effect fn main = do { (first, (_, second)) <- readPair (); succeed second }\n");

    let SurfaceExpr::Do { items, .. } = body else {
        panic!("expected do expression");
    };
    assert!(matches!(
        &items[0],
        SurfaceDoItem::Bind {
            pattern: SurfacePattern::Tuple { elements, .. },
            ..
        } if elements.len() == 2
            && matches!(&elements[0], SurfacePattern::Name { name, .. } if name == "first")
            && matches!(
                &elements[1],
                SurfacePattern::Tuple { elements, .. }
                    if matches!(&elements[0], SurfacePattern::Wildcard { .. })
                        && matches!(&elements[1], SurfacePattern::Name { name, .. } if name == "second")
            )
    ));
}

#[test]
fn parses_array_and_list_rest_patterns() {
    let array = first_body(
        "fn sum values: Array<Int> -> Int = match values { [] -> 0; [head, ...tail] -> head }\n",
    );
    let SurfaceExpr::Match { arms, .. } = array else {
        panic!("expected array match");
    };
    assert!(matches!(
        &arms[0].pattern,
        SurfacePattern::Array { elements, rest: None, .. } if elements.is_empty()
    ));
    assert!(matches!(
        &arms[1].pattern,
        SurfacePattern::Array {
            elements,
            rest: Some(rest),
            ..
        } if matches!(&elements[0], SurfacePattern::Name { name, .. } if name == "head")
            && matches!(rest.as_ref(), SurfacePattern::Name { name, .. } if name == "tail")
    ));

    let list = first_body(
        "fn sum values: List<Int> -> Int = match values { `[] -> 0; `[head, ...tail] -> head }\n",
    );
    let SurfaceExpr::Match { arms, .. } = list else {
        panic!("expected list match");
    };
    assert!(matches!(
        &arms[0].pattern,
        SurfacePattern::List { elements, rest: None, .. } if elements.is_empty()
    ));
    assert!(matches!(
        &arms[1].pattern,
        SurfacePattern::List {
            elements,
            rest: Some(rest),
            ..
        } if matches!(&elements[0], SurfacePattern::Name { name, .. } if name == "head")
            && matches!(rest.as_ref(), SurfacePattern::Name { name, .. } if name == "tail")
    ));
}

#[test]
fn rejects_non_final_or_non_binding_collection_rest_patterns() {
    let body = first_body(
        "fn invalid values: Array<Int> -> Int = match values { [...tail, value] -> 1; [...42] -> 2; _ -> 0 }\n",
    );
    let SurfaceExpr::Match { arms, .. } = body else {
        panic!("expected array match");
    };
    assert!(matches!(arms[0].pattern, SurfacePattern::Error { .. }));
    assert!(matches!(arms[1].pattern, SurfacePattern::Error { .. }));
}

#[test]
fn distinguishes_constructor_patterns_from_bindings() {
    let body = first_body(
        "effect fn main = do { (Present value, Missing) <- readPair (); succeed value }\n",
    );

    let SurfaceExpr::Do { items, .. } = body else {
        panic!("expected do expression");
    };
    assert!(matches!(
        &items[0],
        SurfaceDoItem::Bind {
            pattern: SurfacePattern::Tuple { elements, .. },
            ..
        } if matches!(
            &elements[0],
            SurfacePattern::Constructor {
                name,
                argument: Some(argument),
                ..
            } if name == "Present"
                && matches!(argument.as_ref(), SurfacePattern::Name { name, .. } if name == "value")
        ) && matches!(
            &elements[1],
            SurfacePattern::Constructor {
                name,
                argument: None,
                ..
            } if name == "Missing"
        )
    ));
}

#[test]
fn parses_namespace_qualified_constructor_patterns() {
    let source = "fn render value: Label -> String = match value {\n  domain.Rock -> \"rock\"\n  domain.Just item -> item\n  (domain.Rock, domain.Just value) -> value\n}\n";
    let body = first_body(source);

    let SurfaceExpr::Match { arms, .. } = body else {
        panic!("expected match expression");
    };
    let SurfacePattern::Constructor {
        name,
        name_span,
        argument,
        ..
    } = &arms[0].pattern
    else {
        panic!("expected qualified constructor pattern");
    };
    assert_eq!(name, "domain.Rock");
    assert_eq!(&source[name_span.start..name_span.end], "domain.Rock");
    assert!(argument.is_none());
    assert!(matches!(
        &arms[1].pattern,
        SurfacePattern::Constructor {
            name,
            argument: Some(argument),
            ..
        } if name == "domain.Just"
            && matches!(argument.as_ref(), SurfacePattern::Name { name, .. } if name == "item")
    ));
    assert!(matches!(
        &arms[2].pattern,
        SurfacePattern::Tuple { elements, .. }
            if matches!(
                &elements[0],
                SurfacePattern::Constructor { name, argument: None, .. }
                    if name == "domain.Rock"
            ) && matches!(
                &elements[1],
                SurfacePattern::Constructor {
                    name,
                    argument: Some(argument),
                    ..
                } if name == "domain.Just"
                    && matches!(
                        argument.as_ref(),
                        SurfacePattern::Name { name, .. } if name == "value"
                    )
            )
    ));
}

#[test]
fn recovers_malformed_qualified_constructor_patterns() {
    let body = first_body(
        "fn recover value: Label -> String = match value {\n  domain. -> \"missing\"\n  domain.rock -> \"lower\"\n  domain.Rock.More -> \"nested\"\n  Domain.Rock -> \"upper alias\"\n  domain.Rock -> \"ok\"\n}\n",
    );

    let SurfaceExpr::Match { arms, .. } = body else {
        panic!("expected match expression");
    };
    assert_eq!(arms.len(), 5);
    assert!(arms[..4]
        .iter()
        .all(|arm| matches!(arm.pattern, SurfacePattern::Error { .. })));
    assert!(matches!(
        &arms[4].pattern,
        SurfacePattern::Constructor {
            name,
            argument: None,
            ..
        } if name == "domain.Rock"
    ));
}

#[test]
fn permits_a_line_break_after_low_precedence_application() {
    let body = first_body("effect fn greet = println $\n  \"hello\"\n");

    assert!(matches!(
        body,
        SurfaceExpr::Application { function, argument, .. }
            if matches!(*function, SurfaceExpr::Name { ref name, .. } if name == "println")
                && matches!(*argument, SurfaceExpr::String { ref raw, .. } if raw == "\"hello\"")
    ));
}

#[test]
fn separates_do_items_from_the_final_result_with_semicolons() {
    let body = first_body("effect fn main = do { print \"loading\"; println \"done\" }\n");

    let SurfaceExpr::Do { items, result, .. } = body else {
        panic!("expected do expression");
    };
    assert_eq!(items.len(), 1);
    assert!(matches!(items[0], SurfaceDoItem::Expression { .. }));
    assert!(matches!(
        result.as_deref(),
        Some(SurfaceExpr::Application { function, .. })
            if matches!(function.as_ref(), SurfaceExpr::Name { name, .. } if name == "println")
    ));
}

#[test]
fn distinguishes_do_bind_let_and_final_result() {
    let body = first_body(
        "effect fn main =\n  do {\n    line <- readLine ()\n    let kept = line\n    succeed kept\n  }\n",
    );

    let SurfaceExpr::Do { items, result, .. } = body else {
        panic!("expected do expression");
    };
    assert_eq!(items.len(), 2);
    assert!(matches!(
        &items[0],
        SurfaceDoItem::Bind {
            pattern: SurfacePattern::Name { name, .. },
            ..
        } if name == "line"
    ));
    assert!(matches!(
        &items[1],
        SurfaceDoItem::Let {
            pattern: SurfacePattern::Name { name, .. },
            ..
        } if name == "kept"
    ));
    assert!(result.is_some());
}

#[test]
fn preserves_type_annotations_on_do_let_patterns() {
    let body = first_body(
        "effect fn main =\n  do {\n    let (left, right): (Int, Int) = (1, 2)\n    succeed $ left + right\n  }\n",
    );

    let SurfaceExpr::Do { items, .. } = body else {
        panic!("expected do expression");
    };
    assert!(matches!(
        &items[0],
        SurfaceDoItem::Let {
            pattern: SurfacePattern::Tuple { elements, .. },
            type_ref: Some(crate::TypeRef::Tuple { elements: types, .. }),
            ..
        } if elements.len() == 2 && types.len() == 2
    ));
}

#[test]
fn groups_nested_constructor_patterns_without_inventing_a_tuple() {
    let body = first_body(
        "fn render result: Maybe<User> -> String =\n  match result {\n    Just (User (name, age)) -> name\n    Nothing -> \"missing\"\n  }\n",
    );

    let SurfaceExpr::Match { arms, .. } = body else {
        panic!("expected match expression");
    };
    assert!(matches!(
        &arms[0].pattern,
        SurfacePattern::Constructor {
            name,
            argument: Some(user),
            ..
        } if name == "Just" && matches!(
            user.as_ref(),
            SurfacePattern::Constructor {
                name,
                argument: Some(payload),
                ..
            } if name == "User" && matches!(
                payload.as_ref(),
                SurfacePattern::Tuple { elements, .. } if elements.len() == 2
            )
        )
    ));
}

#[test]
fn continues_multiline_pipelines_in_do_bind_let_and_result() {
    let body = first_body(
        "effect fn main =\n  do {\n    input <-\n      readLine ()\n      |> mapError StdinFailure\n    let parsed =\n      input\n      |> parseInput\n    parsed\n    |> fromEither\n  }\n",
    );

    let SurfaceExpr::Do { items, result, .. } = body else {
        panic!("expected do expression");
    };
    assert_eq!(items.len(), 2);

    let SurfaceDoItem::Bind { value, .. } = &items[0] else {
        panic!("expected bind item");
    };
    assert!(matches!(
        value,
        SurfaceExpr::Application { function, .. }
            if matches!(
                function.as_ref(),
                SurfaceExpr::Application { function, .. }
                    if matches!(function.as_ref(), SurfaceExpr::Name { name, .. } if name == "mapError")
            )
    ));

    let SurfaceDoItem::Let { value, .. } = &items[1] else {
        panic!("expected pure let item");
    };
    assert!(matches!(
        value,
        SurfaceExpr::Application { function, .. }
            if matches!(function.as_ref(), SurfaceExpr::Name { name, .. } if name == "parseInput")
    ));
    assert!(matches!(
        result.as_deref(),
        Some(SurfaceExpr::Application { function, .. })
            if matches!(function.as_ref(), SurfaceExpr::Name { name, .. } if name == "fromEither")
    ));
}

#[test]
fn keeps_a_negative_operand_after_a_trailing_plus() {
    let body = first_body("effect fn main = do {\n  let n = total +\n    -1\n  -n\n}\n");
    let SurfaceExpr::Do { items, result, .. } = body else {
        panic!("expected do expression");
    };
    let [SurfaceDoItem::Let {
        value: SurfaceExpr::Binary {
            operator, right, ..
        },
        ..
    }] = items.as_slice()
    else {
        panic!("expected one let binding with a binary expression");
    };
    assert_eq!(operator, "+");
    for expr in [right.as_ref(), result.as_deref().unwrap()] {
        assert!(matches!(expr, SurfaceExpr::Prefix { operator, .. } if operator == "-"));
    }
}

#[test]
fn distinguishes_prefix_results_from_continued_do_let_values() {
    for (prefix, operand) in [("-", "1"), ("*", "signal"), ("!", "True")] {
        let source = format!(
            "effect fn main = do {{\n  let total = 10\n    + 2\n  let n =\n    {prefix}{operand}\n  // result\n  {prefix}{operand}\n}}\n"
        );
        let SurfaceExpr::Do { items, result, .. } = first_body(&source) else {
            panic!("expected do expression for {prefix}");
        };
        let [SurfaceDoItem::Let { value: total, .. }, SurfaceDoItem::Let { value: n, .. }] =
            items.as_slice()
        else {
            panic!("expected two let bindings for {prefix}");
        };
        assert!(matches!(total, SurfaceExpr::Binary { operator, .. } if operator == "+"));
        assert!(matches!(n, SurfaceExpr::Prefix { operator, .. } if operator == prefix));
        assert!(
            matches!(result.as_deref(), Some(SurfaceExpr::Prefix { operator, .. }) if operator == prefix)
        );
    }
}

#[test]
fn starts_new_do_items_for_line_leading_prefix_expressions() {
    let body = first_body(
        "effect fn main = do {\n\
           println \"first\"\n\
           -1\n\
           |> debug\n\
           |> println\n\
           !True\n\
           |> show\n\
           |> println\n\
           -0.0\n\
           |> debug\n\
           |> println\n\
         }\n",
    );

    let SurfaceExpr::Do { items, result, .. } = body else {
        panic!("expected do expression");
    };
    assert_eq!(items.len(), 3);
    assert!(matches!(
        &items[1],
        SurfaceDoItem::Expression {
            value: SurfaceExpr::Application { argument, .. },
            ..
        } if matches!(
            argument.as_ref(),
            SurfaceExpr::Application { argument, .. }
                if matches!(
                    argument.as_ref(),
                    SurfaceExpr::Prefix { operator, .. } if operator == "-"
                )
        )
    ));
    assert!(matches!(
        &items[2],
        SurfaceDoItem::Expression {
            value: SurfaceExpr::Application { argument, .. },
            ..
        } if matches!(
            argument.as_ref(),
            SurfaceExpr::Application { argument, .. }
                if matches!(
                    argument.as_ref(),
                    SurfaceExpr::Prefix { operator, .. } if operator == "!"
                )
        )
    ));
    assert!(matches!(
        result.as_deref(),
        Some(SurfaceExpr::Application { argument, .. })
            if matches!(
                argument.as_ref(),
                SurfaceExpr::Application { argument, .. }
                    if matches!(
                        argument.as_ref(),
                        SurfaceExpr::Prefix { operator, .. } if operator == "-"
                    )
            )
    ));
}

#[test]
fn parses_rps_match_with_tuple_constructor_patterns_and_wildcard() {
    let body = first_body(
        "fn decide first: Hand -> second: Hand -> Outcome =\n  match (first, second) {\n    (Rock, Rock) -> Draw\n    (Rock, Scissors) -> Player1Wins\n    (Paper, Rock) -> Player1Wins\n    _ -> Player2Wins\n  }\n",
    );

    let SurfaceExpr::Match {
        scrutinee, arms, ..
    } = body
    else {
        panic!("expected match expression");
    };
    assert!(matches!(*scrutinee, SurfaceExpr::Tuple { ref elements, .. } if elements.len() == 2));
    assert_eq!(arms.len(), 4);
    assert!(matches!(
        &arms[0].pattern,
        SurfacePattern::Tuple { elements, .. }
            if matches!(&elements[0], SurfacePattern::Constructor { name, argument: None, .. } if name == "Rock")
                && matches!(&elements[1], SurfacePattern::Constructor { name, argument: None, .. } if name == "Rock")
    ));
    assert!(matches!(arms[3].pattern, SurfacePattern::Wildcard { .. }));
    assert!(matches!(arms[3].body, SurfaceExpr::Name { ref name, .. } if name == "Player2Wins"));
}

#[test]
fn parses_optional_query_patterns_with_attached_and_separated_colons() {
    for field in [
        "note?: Just value",
        "note? : Just value",
        "note ? : Just value",
    ] {
        let source = format!("fn inspect row: {{ note?: Int }} -> Int = match row {{ {{ {field} }} -> value; _ -> 0 }}\n");
        let SurfaceExpr::Match { arms, .. } = first_body(&source) else {
            panic!("expected match");
        };
        let SurfacePattern::Record { fields, .. } = &arms[0].pattern else {
            panic!("expected record");
        };
        assert!(fields[0].optional);
        assert!(
            matches!(&fields[0].pattern, SurfacePattern::Constructor { name, argument: Some(argument), .. }
            if name == "Just" && matches!(argument.as_ref(), SurfacePattern::Name { name, .. } if name == "value"))
        );
    }
}

#[test]
fn parses_record_patterns_with_shorthand_explicit_and_optional_fields() {
    let body = first_body(
        "fn describe value: { status: String, name: String, score?: Int } -> String =\n  match value {\n    { status: \"ok\", name, score? } -> name\n    _ -> \"missing\"\n  }\n",
    );

    let SurfaceExpr::Match { arms, .. } = body else {
        panic!("expected match expression");
    };
    let SurfacePattern::Record { fields, .. } = &arms[0].pattern else {
        panic!("expected record pattern");
    };
    assert_eq!(fields.len(), 3);
    assert!(matches!(
        &fields[0],
        SurfaceRecordPatternField {
            name,
            optional: false,
            pattern: SurfacePattern::String { raw, .. },
            ..
        } if name == "status" && raw == "\"ok\""
    ));
    assert!(matches!(
        &fields[1],
        SurfaceRecordPatternField {
            name,
            optional: false,
            pattern: SurfacePattern::Name { name: binding, .. },
            ..
        } if name == "name" && binding == "name"
    ));
    assert!(matches!(
        &fields[2],
        SurfaceRecordPatternField {
            name,
            optional: true,
            pattern: SurfacePattern::Name { name: binding, .. },
            ..
        } if name == "score" && binding == "score"
    ));
}

#[test]
fn preserves_literal_patterns_and_nested_tuple_positions() {
    let body = first_body(
        "fn accepts value: (Int, String, Bool) -> Bool =\n  match value {\n    (42, \"go\", True) -> True\n    (0, \"stop\", False) -> False\n    _ -> False\n  }\n",
    );

    let SurfaceExpr::Match { arms, .. } = body else {
        panic!("expected match expression");
    };
    assert!(matches!(
        &arms[0].pattern,
        SurfacePattern::Tuple { elements, .. }
            if matches!(&elements[0], SurfacePattern::Integer { raw, .. } if raw == "42")
                && matches!(&elements[1], SurfacePattern::String { raw, .. } if raw == "\"go\"")
                && matches!(&elements[2], SurfacePattern::Boolean { value: true, .. })
    ));
    assert!(matches!(
        &arms[1].pattern,
        SurfacePattern::Tuple { elements, .. }
            if matches!(&elements[0], SurfacePattern::Integer { raw, .. } if raw == "0")
                && matches!(&elements[1], SurfacePattern::String { raw, .. } if raw == "\"stop\"")
                && matches!(&elements[2], SurfacePattern::Boolean { value: false, .. })
    ));
}

#[test]
fn preserves_match_payload_binding_and_guard() {
    let body = first_body(
        "fn render value: Label -> String =\n  match value {\n    Present item when ready -> item\n    Missing -> \"missing\"\n  }\n",
    );

    let SurfaceExpr::Match { arms, .. } = body else {
        panic!("expected match expression");
    };
    assert!(matches!(
        &arms[0].pattern,
        SurfacePattern::Constructor {
            name,
            argument: Some(argument),
            ..
        } if name == "Present"
            && matches!(argument.as_ref(), SurfacePattern::Name { name, .. } if name == "item")
    ));
    assert!(matches!(
        arms[0].guard,
        Some(SurfaceExpr::Name { ref name, .. }) if name == "ready"
    ));
    assert!(matches!(arms[0].body, SurfaceExpr::Name { ref name, .. } if name == "item"));
}

#[test]
fn keeps_malformed_match_arms_as_explicit_error_nodes() {
    let body = first_body(
        "fn recover value: Label -> String = match value {\n  Missing\n  Present item -> item\n  Missing ->;\n  _ -> \"ok\"\n}\n",
    );

    let SurfaceExpr::Match { arms, .. } = body else {
        panic!("expected match expression");
    };
    assert_eq!(arms.len(), 4);
    assert!(matches!(arms[0].body, SurfaceExpr::Error { .. }));
    assert!(matches!(arms[1].body, SurfaceExpr::Name { .. }));
    assert!(matches!(arms[2].body, SurfaceExpr::Error { .. }));
    assert!(matches!(arms[3].body, SurfaceExpr::String { .. }));
}

#[test]
fn recovers_a_missing_match_arm_body_before_following_arms() {
    let body = first_body(
        "fn recover value: Label -> String = match value {\n  Missing ->\n  Present item -> item\n  Missing -> \"missing\"\n}\n",
    );

    let SurfaceExpr::Match { arms, .. } = body else {
        panic!("expected match expression");
    };
    assert_eq!(arms.len(), 3);
    assert!(matches!(arms[0].body, SurfaceExpr::Error { .. }));
    assert!(matches!(arms[1].body, SurfaceExpr::Name { ref name, .. } if name == "item"));
    assert!(matches!(arms[2].body, SurfaceExpr::String { .. }));
}

#[test]
fn a_function_literal_on_the_next_line_continues_the_match_arm() {
    for arm in [
        "None ->\n    \\input -> input",
        "None ->\n    if ok then same else \\input -> input",
        "None -> if ok then same\n    else \\input -> input",
        "None -> if ok then same else\n    \\input -> input",
        "None ->\n    if ok then \\input -> input else same",
    ] {
        let body = first_body(&format!(
            "fn choose value: Label -> (Int -> Int) = match value {{\n  {arm}\n  _ -> same\n}}\n"
        ));
        let SurfaceExpr::Match { arms, .. } = body else {
            panic!("expected match expression");
        };
        assert_eq!(arms.len(), 2, "{arm}");
        assert!(!matches!(arms[0].body, SurfaceExpr::Error { .. }), "{arm}");
    }
}

#[test]
fn keeps_a_leading_pipeline_in_the_previous_match_arm_body() {
    let body = first_body(
        "fn render value: Label -> String = match value {\n  Present item -> item\n    |> normalize\n  Missing -> \"missing\"\n}\n",
    );

    let SurfaceExpr::Match { arms, .. } = body else {
        panic!("expected match expression");
    };
    assert_eq!(arms.len(), 2);
    assert!(matches!(
        arms[0].body,
        SurfaceExpr::Application { ref function, ref argument, .. }
            if matches!(function.as_ref(), SurfaceExpr::Name { name, .. } if name == "normalize")
                && matches!(argument.as_ref(), SurfaceExpr::Name { name, .. } if name == "item")
    ));
}

#[test]
fn desugars_pipeline_chains_into_left_associative_application() {
    let body = first_body("fn calculate value: Int -> Int = value |> add 5 |> double\n");

    assert!(matches!(
        body,
        SurfaceExpr::Application { function, argument, .. }
            if matches!(function.as_ref(), SurfaceExpr::Name { name, .. } if name == "double")
                && matches!(
                    argument.as_ref(),
                    SurfaceExpr::Application { function, argument, .. }
                        if matches!(
                            function.as_ref(),
                            SurfaceExpr::Application { function, argument, .. }
                                if matches!(function.as_ref(), SurfaceExpr::Name { name, .. } if name == "add")
                                    && matches!(argument.as_ref(), SurfaceExpr::Integer { raw, .. } if raw == "5")
                        ) && matches!(argument.as_ref(), SurfaceExpr::Name { name, .. } if name == "value")
                )
    ));
}

#[test]
fn keeps_source_order_when_trait_method_operands_are_permuted() {
    let mapped = first_body("fn mapped value: Maybe<Int> -> Maybe<Int> = increment <$> value\n");
    assert_trait_operator_application(&mapped, "map", "increment", "value");

    let applied = first_body("fn applied value: Maybe<Int> -> Maybe<Int> = wrapped <*> value\n");
    assert_trait_operator_application(&applied, "apply", "wrapped", "value");

    let bound = first_body("fn bound value: Maybe<Int> -> Maybe<Int> = value >>= incrementMaybe\n");
    assert_trait_operator_application(&bound, ">>=", "value", "incrementMaybe");
}

#[test]
fn retains_custom_infix_sequences_as_one_flat_chain() {
    let source = "fn combine left: Int -> middle: Int -> right: Int -> tail: Int -> Int = left + middle <+> right * 2 <**> tail\n";
    let body = first_body(source);
    let SurfaceExpr::InfixChain { first, steps, span } = body else {
        panic!("expected unresolved infix chain");
    };

    assert!(matches!(
        first.as_ref(),
        SurfaceExpr::Name { name, .. } if name == "left"
    ));
    assert_eq!(
        steps
            .iter()
            .map(|step| step.operator.as_str())
            .collect::<Vec<_>>(),
        ["+", "<+>", "*", "<**>"]
    );
    assert!(matches!(
        &steps[0].operand,
        SurfaceExpr::Name { name, .. } if name == "middle"
    ));
    assert!(matches!(
        &steps[2].operand,
        SurfaceExpr::Integer { raw, .. } if raw == "2"
    ));
    let custom_start = source.find("<+>").unwrap();
    assert_eq!(
        steps[1].operator_span,
        ByteSpan {
            start: custom_start,
            end: custom_start + 3,
        }
    );
    assert_eq!(span.start, source.find("left +").unwrap());
    assert_eq!(span.end, source.rfind("tail").unwrap() + "tail".len());
}

#[test]
fn rejoins_dot_inside_a_custom_infix_chain() {
    let body = first_body("fn compose left: Int -> right: Int -> Int = left <.> right\n");
    let SurfaceExpr::InfixChain { steps, .. } = body else {
        panic!("expected unresolved infix chain");
    };

    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].operator, "<.>");
}

#[test]
fn keeps_multiline_monad_bind_in_one_expression() {
    let body =
        first_body("fn bound value: Maybe<Int> -> Maybe<Int> =\n  value\n  >>= incrementMaybe\n");

    assert_trait_operator_application(&body, ">>=", "value", "incrementMaybe");
}

fn assert_trait_operator_application(
    expression: &SurfaceExpr,
    method: &str,
    first: &str,
    second: &str,
) {
    assert!(matches!(
        expression,
        SurfaceExpr::Application { function, argument, .. }
            if matches!(argument.as_ref(), SurfaceExpr::Name { name, .. } if name == second)
                && matches!(
                    function.as_ref(),
                    SurfaceExpr::Application { function, argument, .. }
                        if matches!(function.as_ref(), SurfaceExpr::Name { name, .. } if name == method)
                            && matches!(argument.as_ref(), SurfaceExpr::Name { name, .. } if name == first)
                )
    ));
}

#[test]
fn low_precedence_application_wraps_a_pipeline_chain() {
    let body = first_body("fn renderAnswer value: Int -> String = render $ value |> double\n");

    assert!(matches!(
        body,
        SurfaceExpr::Application { function, argument, .. }
            if matches!(function.as_ref(), SurfaceExpr::Name { name, .. } if name == "render")
                && matches!(
                    argument.as_ref(),
                    SurfaceExpr::Application { function, argument, .. }
                        if matches!(function.as_ref(), SurfaceExpr::Name { name, .. } if name == "double")
                            && matches!(argument.as_ref(), SurfaceExpr::Name { name, .. } if name == "value")
                )
    ));
}

#[test]
fn parses_empty_nested_and_trailing_comma_array_literals() {
    let body = first_body("fn arrays -> Array<Array<Int>> = [[], [1, 2,],]\n");

    let SurfaceExpr::Array { elements, .. } = body else {
        panic!("expected array expression");
    };
    assert_eq!(elements.len(), 2);
    assert!(matches!(&elements[0], SurfaceExpr::Array { elements, .. } if elements.is_empty()));
    assert!(matches!(&elements[1], SurfaceExpr::Array { elements, .. } if elements.len() == 2));

    let mixed = first_body("fn mixed -> Array<Int> = [1, \"bad\"]\n");
    assert!(matches!(mixed, SurfaceExpr::Array { elements, .. } if elements.len() == 2));
}

#[test]
fn parses_persistent_list_literals_without_confusing_templates() {
    let body = first_body("fn values -> List<Int> = `[1, 2, 3]\n");

    assert!(matches!(
        body,
        SurfaceExpr::List { elements, .. } if elements.len() == 3
    ));
}

#[test]
fn parses_array_comprehension_generators_and_guards() {
    let body =
        first_body("fn squares limit: Int -> Array<Int> = [n * n | n <- 1..=limit, n % 2 == 0]\n");

    let SurfaceExpr::ArrayComprehension {
        element, clauses, ..
    } = body
    else {
        panic!("expected array comprehension");
    };
    assert!(matches!(
        element.as_ref(),
        SurfaceExpr::Binary { operator, .. } if operator == "*"
    ));
    assert!(matches!(
        &clauses[0],
        crate::SurfaceComprehensionClause::Generator { pattern, source, .. }
            if matches!(pattern, SurfacePattern::Name { name, .. } if name == "n")
                && matches!(source, SurfaceExpr::Binary { operator, .. } if operator == "..=")
    ));
    assert!(matches!(
        &clauses[1],
        crate::SurfaceComprehensionClause::Guard { condition, .. }
            if matches!(condition, SurfaceExpr::Binary { operator, .. } if operator == "==")
    ));
}

#[test]
fn parses_list_comprehensions_with_the_same_clause_grammar() {
    let body = first_body(
        "fn squares values: List<Int> -> List<Int> = `[value * value | value <- values, value % 2 == 1]\n",
    );

    let SurfaceExpr::ListComprehension {
        element, clauses, ..
    } = body
    else {
        panic!("expected list comprehension");
    };
    assert!(matches!(
        element.as_ref(),
        SurfaceExpr::Binary { operator, .. } if operator == "*"
    ));
    assert_eq!(clauses.len(), 2);
}

#[test]
fn preserves_effectful_for_until_semantic_typing() {
    let body = first_body("pub effect fn main = for value <- [1, 2] { println $ `${value}` }\n");

    let SurfaceExpr::EffectfulFor {
        pattern,
        source,
        body,
        ..
    } = body
    else {
        panic!("expected effectful for expression");
    };
    assert!(matches!(pattern, SurfacePattern::Name { name, .. } if name == "value"));
    assert!(matches!(
        source.as_ref(),
        SurfaceExpr::Array { elements, .. } if elements.len() == 2
    ));
    assert!(matches!(body.as_ref(), SurfaceExpr::Application { .. }));
}

#[test]
fn keeps_effectful_for_bind_syntax_out_of_do_bind_parsing() {
    let body = first_body(
        "pub effect fn main = do {\n  for value <- [1, 2] {\n    println $ `${value}`\n  }\n  println \"done\"\n}\n",
    );

    let SurfaceExpr::Do { items, result, .. } = body else {
        panic!("expected do block");
    };
    assert!(matches!(
        &items[0],
        crate::SurfaceDoItem::Expression {
            value: SurfaceExpr::EffectfulFor { .. },
            ..
        }
    ));
    assert!(matches!(
        result.as_deref(),
        Some(SurfaceExpr::Application { .. })
    ));
}

#[test]
fn parses_multiline_comprehension_with_multiple_generators() {
    let body = first_body(
        "fn pairs limit: Int -> Array<(Int, Int)> = [\n  (left, right)\n  | left <- 1..=limit,\n    right <- [left, limit],\n    left < right\n]\n",
    );

    let SurfaceExpr::ArrayComprehension { clauses, .. } = body else {
        panic!("expected array comprehension");
    };
    assert_eq!(clauses.len(), 3);
    assert!(matches!(
        &clauses[1],
        crate::SurfaceComprehensionClause::Generator { source, .. }
            if matches!(source, SurfaceExpr::Array { elements, .. } if elements.len() == 2)
    ));
}

#[test]
fn parses_exclusive_and_inclusive_range_operators() {
    for (source, expected) in [
        ("fn values -> Range<Int> = 1..10\n", ".."),
        ("fn values -> Range<Int> = 1..=10\n", "..="),
    ] {
        let body = first_body(source);
        assert!(matches!(
            body,
            SurfaceExpr::Binary { operator, left, right, .. }
                if operator == expected
                    && matches!(left.as_ref(), SurfaceExpr::Integer { raw, .. } if raw == "1")
                    && matches!(right.as_ref(), SurfaceExpr::Integer { raw, .. } if raw == "10")
        ));
    }
}

#[test]
fn range_binds_between_comparison_and_arithmetic() {
    let body = first_body("fn contains -> Bool = 1 + 1..=10 == 2..=10\n");

    assert!(matches!(
        body,
        SurfaceExpr::Binary { operator, left, right, .. }
            if operator == "=="
                && matches!(
                    left.as_ref(),
                    SurfaceExpr::Binary { operator, left, .. }
                        if operator == "..="
                            && matches!(
                                left.as_ref(),
                                SurfaceExpr::Binary { operator, .. } if operator == "+"
                            )
                )
                && matches!(
                    right.as_ref(),
                    SurfaceExpr::Binary { operator, .. } if operator == "..="
                )
    ));
}

#[test]
fn parses_float_literals_and_negative_zero() {
    let body = first_body("let values: Array<Float> = [1.0, 6.022e23, -0.0]\n");
    let SurfaceExpr::Array { elements, .. } = body else {
        panic!("expected array literal");
    };

    assert!(matches!(
        &elements[0],
        SurfaceExpr::Float { raw, .. } if raw == "1.0"
    ));
    assert!(matches!(
        &elements[1],
        SurfaceExpr::Float { raw, .. } if raw == "6.022e23"
    ));
    assert!(matches!(
        &elements[2],
        SurfaceExpr::Prefix { operator, operand, .. }
            if operator == "-"
                && matches!(operand.as_ref(), SurfaceExpr::Float { raw, .. } if raw == "0.0")
    ));
}

#[test]
fn parses_boolean_inversion_as_a_prefix_expression() {
    let body = first_body("let flags: Array<Bool> = [!True, !False]\n");
    let SurfaceExpr::Array { elements, .. } = body else {
        panic!("expected array literal");
    };

    assert!(matches!(
        &elements[0],
        SurfaceExpr::Prefix { operator, operand, .. }
            if operator == "!"
                && matches!(operand.as_ref(), SurfaceExpr::Boolean { value: true, .. })
    ));
    assert!(matches!(
        &elements[1],
        SurfaceExpr::Prefix { operator, operand, .. }
            if operator == "!"
                && matches!(operand.as_ref(), SurfaceExpr::Boolean { value: false, .. })
    ));
}

#[test]
fn parses_grouped_unary_values_without_confusing_operator_sections() {
    let negative = first_body("let value: Int = (-2)\n");
    assert!(matches!(
        negative,
        SurfaceExpr::Grouped { value, .. }
            if matches!(
                value.as_ref(),
                SurfaceExpr::Prefix { operator, operand, .. }
                    if operator == "-"
                        && matches!(
                            operand.as_ref(),
                            SurfaceExpr::Integer { raw, .. } if raw == "2"
                        )
            )
    ));

    let inverted = first_body("let value: Bool = (!True)\n");
    assert!(matches!(
        inverted,
        SurfaceExpr::Grouped { value, .. }
            if matches!(
                value.as_ref(),
                SurfaceExpr::Prefix { operator, operand, .. }
                    if operator == "!"
                        && matches!(
                            operand.as_ref(),
                            SurfaceExpr::Boolean { value: true, .. }
                        )
            )
    ));
}
