//! A type name that does not resolve is the only error to fix. A mismatch
//! that follows from it is not reported, also when both types look the same.
use seseragi_driver::{analyze_module, CompileInput};

fn errors(source: &str) -> Vec<(String, String)> {
    analyze_module(CompileInput::new(
        "annotation.ssrg",
        "fixture/unresolved-annotation",
        source,
    ))
    .diagnostics
    .diagnostics
    .iter()
    .map(|diagnostic| {
        (
            diagnostic.message_key.clone(),
            source[diagnostic.primary.start..diagnostic.primary.end].to_owned(),
        )
    })
    .collect()
}

#[test]
fn a_standard_type_that_is_not_imported_is_the_only_error() {
    let annotated = "Map<Int, Int> = maps.singleton 1 2";
    for declaration in [
        format!("let values: {annotated}"),
        format!("fn size _unit: Unit -> Int = {{\n  let values: {annotated}\n  1\n}}"),
        format!("fn size _unit: Unit -> Int = {{\n  fn values _unit: Unit -> {annotated}\n  1\n}}"),
        format!("effect fn run = do {{\n  let values: {annotated}\n  succeed ()\n}}"),
    ] {
        assert_eq!(
            errors(&format!(
                "import * as maps from \"std/map\"\n{declaration}\n"
            )),
            [("name.unresolved".to_owned(), "Map<Int, Int>".to_owned())],
            "{declaration}"
        );
        // The value still has to fit an annotation that resolves.
        let wrong = declaration.replace("maps.singleton 1 2", "1");
        let found = errors(&format!("import {{ Map }} from \"std/map\"\n{wrong}\n"));
        assert_eq!(found.len(), 1, "{wrong}: {found:?}");
        assert!(found[0].0.ends_with("type-mismatch"), "{found:?}");
    }
}
