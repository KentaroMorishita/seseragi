//! A type of the module can have the name that a standard function or
//! constructor gives a type parameter. The two have nothing to do with each
//! other, so a program compiles alike whatever it calls its types.

use seseragi_driver::{compile_module, CompileInput};

const CURRIED_ARMS: &str = "import * as json from \"std/json\"
fn read value: json.Json -> Either<json.DecodeError, Int> =
  json.flatMap (\\tag: String -> match tag {
    \"x\" -> \\_: json.Json -> Right 1
    other -> \\_: json.Json -> Right 2
  }) (json.field \"t\" decodeJson) value
";

const OPEN_FAILURE: &str = "import * as json from \"std/json\"
fn read value: json.Json -> Either<json.DecodeError, Maybe<Int>> =
  json.flatMap (\\tag: String -> match tag {
    \"x\" -> \\_: json.Json -> Right Nothing
    other -> \\_: json.Json ->
      Left (json.DecodeError { path: [], kind: json.UnknownJsonTag other })
  }) (json.field \"t\" decodeJson) value
";

const UNFIXED_BIND: &str = "fn stop -> Maybe<Int> = do {
  n <- Nothing
  pure (n + 1)
}
";

/// Names that the standard library gives type parameters, and one it does not.
const NAMES: [&str; 9] = ["A", "B", "C", "E", "F", "K", "M", "R", "Unrelated"];

fn messages(source: &str) -> Vec<String> {
    match compile_module(CompileInput::new("main.ssrg", "fixture/main", source)) {
        Ok(_) => Vec::new(),
        Err(error) => error
            .diagnostics
            .iter()
            .map(|diagnostic| format!("{diagnostic:?}"))
            .collect(),
    }
}

#[test]
fn a_module_type_does_not_stand_for_a_standard_type_parameter() {
    for source in [CURRIED_ARMS, OPEN_FAILURE, UNFIXED_BIND] {
        for name in NAMES {
            for declaration in [
                format!("type {name} = | Only"),
                format!("struct {name} {{ only: Int }}"),
                format!("alias {name} = Int"),
            ] {
                let source = format!("{source}{declaration}\n");
                assert_eq!(messages(&source), Vec::<String>::new(), "{source}");
            }
        }
    }
}

#[test]
fn a_mismatch_still_shows_the_name_that_the_standard_library_declares() {
    let found = messages("type E = | Only\nlet wrong: Int = Right 1\n");

    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("Either<E, Int>"), "{found:#?}");
    assert!(!found[0].contains("Open1"), "{found:#?}");
}

#[test]
fn a_value_of_the_module_type_still_does_not_fit_another_type() {
    let found = messages(
        "type E = | Only\n\
         fn failed value: Unit -> Either<E, Int> = Left Only\n\
         fn wrong value: Unit -> Either<String, Int> = Left Only\n",
    );

    assert_eq!(found.len(), 1, "{found:#?}");
}
