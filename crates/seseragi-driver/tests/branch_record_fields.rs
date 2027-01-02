//! Spec 2.6: a record of a branch may lack optional fields of the written type.

use seseragi_driver::{analyze_module, CompileInput};

const DECLARATIONS: &str = r#"
alias O = { f?: Int, y: Int }
fn hidden y: Int -> { y: Int } = { y: y }
fn full y: Int -> { f: Int, y: Int } = { f: y, y: y }
fn take o: O -> Int = o.y
"#;

fn errors(declaration: &str) -> Vec<String> {
    let source = format!("{DECLARATIONS}\n{declaration}\n");
    analyze_module(CompileInput::new("m.ssrg", "fixture/branches", &source))
        .diagnostics
        .diagnostics
        .into_iter()
        .filter(|diagnostic| !diagnostic.code.starts_with("SES-L"))
        .map(|diagnostic| diagnostic.code)
        .collect()
}

#[test]
fn branches_with_different_fields_take_the_written_type() {
    for declaration in [
        "fn go b: Bool -> O = if b then { y: 1 } else { f: 1, y: 1 }",
        "fn go b: Bool -> O = if b then { f: 1, y: 1 } else { y: 1 }",
        "fn go b: Bool -> O = if b then hidden 1 else full 1",
        "fn go b: Bool -> O = if b then { f: 1, y: 1 } else { f: 1, y: 1, z: 1 }",
        "fn go n: Int -> O = match n {\n  0 -> { y: 1 }\n  1 -> full 1\n  _ -> hidden 1\n}",
        "fn go b: Bool -> { y: Int } = if b then { y: 1 } else full 1",
        "fn go b: Bool -> Maybe<O> = if b then Just ({ y: 1 }) else Just (full 1)",
        "fn go b: Bool -> Int = take (if b then { y: 1 } else { f: 1, y: 1 })",
        "fn go b: Bool -> Int = {\n  let o: O = if b then { y: 1 } else { f: 1, y: 1 }\n  o.y\n}",
    ] {
        assert_eq!(errors(declaration), [] as [&str; 0], "{declaration}");
    }
}

#[test]
fn branches_that_do_not_fit_the_written_type_are_rejected() {
    for declaration in [
        "fn go b: Bool -> O = if b then { y: 1 } else { f: \"s\", y: 1 }",
        "fn go b: Bool -> O = if b then { f: 1 } else { y: 1 }",
        "fn go n: Int -> O = match n {\n  0 -> { y: 1 }\n  _ -> { f: \"s\", y: 1 }\n}",
        "fn go b: Bool -> Int = {\n  let o = if b then { y: 1 } else { f: 1, y: 1 }\n  o.y\n}",
    ] {
        assert!(!errors(declaration).is_empty(), "{declaration}");
    }
}
