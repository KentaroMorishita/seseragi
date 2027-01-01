//! A record is copied only where a type parameter was fixed to another record.

use seseragi_driver::{compile_module, CompileInput};

const DECLARATIONS: &str = r#"
struct Plain { r: { y: Int } }
struct Boxed<A> { r: A, same: A -> Int }
fn nameOf r: { y: Int } -> Int = r.y
fn optional r: { a?: Int, y: Int } -> Int = r.y
fn tagged<A> tag: A -> r: { y: Int } -> Int = r.y
fn apply<A> f: (A -> Int) -> a: A -> Int = f a
"#;

fn body(expression: &str) -> String {
    let source =
        format!("{DECLARATIONS}\nfn go u: {{ a: Int, b: String, y: Int }} -> Int = {expression}\n");
    let generated = compile_module(CompileInput::new("m.ssrg", "fixture/copies", &source))
        .unwrap_or_else(|error| panic!("{expression}: {error:?}"))
        .generated
        .typescript;
    let start = generated.find("const go").expect("go is generated");
    let line = generated[start..].lines().next().unwrap();
    line.split_once(" => ").unwrap().1.to_owned()
}

#[test]
fn a_record_passed_to_a_declared_type_is_not_copied() {
    for (expression, call) in [
        ("nameOf u", "nameOf(u)"),
        ("optional u", "optional(u)"),
        ("u |> nameOf", "nameOf(u)"),
        ("tagged 1 u", "(1)(u)"),
        ("(Plain { r: u }).r.y", "u"),
    ] {
        let body = body(expression);
        assert!(body.contains(call), "{expression}: {body}");
        assert!(!body.contains("\"y\":"), "{expression}: {body}");
    }
}

#[test]
fn a_record_passed_for_a_type_parameter_takes_the_fixed_type() {
    for expression in ["apply nameOf u", "(Boxed { r: u, same: nameOf }).r.y"] {
        let body = body(expression);
        assert!(body.contains("\"y\":"), "{expression}: {body}");
    }
}
