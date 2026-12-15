use seseragi_driver::{compile_project, ProjectCompileError, ProjectModuleInput};
use seseragi_project::ModuleGraph;

const ALIASES: &str = r#"
pub alias Count = Int
alias Label = String
pub alias Tagged<A> = (A, Int)
pub type Entry deriving Show =
  | Plain Count
  | Pair (Count, Label)
  | Many (Array<Count>)
  | Marked (Tagged<String>)
pub newtype Total deriving Show = Count
pub let made: Entry = Plain 1
"#;

/// `Hidden` is private, but public declarations name it.
const PRIVATE: &str = r#"
struct Hidden deriving Show { value: Int }
alias Alias = Hidden
pub type Entry deriving Show = | Direct Hidden | Aliased Alias
pub newtype Wrapped deriving Show = Hidden
pub struct Holder deriving Show { held: Hidden }
pub fn read hidden: Hidden -> Int = hidden.value
pub let stored: Hidden -> Int = \hidden -> hidden.value
pub let one: Hidden = Hidden { value: 1 }
"#;

fn compile(model: &str, main: &str) -> Result<(), ProjectCompileError> {
    let mut graph = ModuleGraph::new();
    graph
        .add_module("fixture/model@1.0.0::lib".to_owned(), [])
        .unwrap();
    graph
        .add_module(
            "fixture/app@1.0.0::main".to_owned(),
            [("model".to_owned(), "fixture/model@1.0.0::lib".to_owned())],
        )
        .unwrap();
    compile_project(
        graph,
        [
            ProjectModuleInput::new(
                "model/src/lib.ssrg",
                "fixture/model@1.0.0::lib",
                model,
                "dist/model/lib.js",
            )
            .with_package_scope("fixture/model@1.0.0"),
            ProjectModuleInput::new(
                "app/src/main.ssrg",
                "fixture/app@1.0.0::main",
                main,
                "dist/app/main.js",
            )
            .with_package_scope("fixture/app@1.0.0"),
        ],
    )
    .map(|_| ())
}

fn accepts(model: &str, main: &str) {
    compile(model, main).unwrap_or_else(|error| panic!("{main}\n{error:#?}"));
}

fn rejects(model: &str, main: &str) {
    let error = compile(model, main)
        .err()
        .unwrap_or_else(|| panic!("compiled:\n{main}"));
    assert!(
        matches!(&error, ProjectCompileError::Diagnostics { modules }
            if modules.iter().any(|module| module.diagnostics.diagnostics.iter()
                .any(|diagnostic| diagnostic.code == "SES-T0101"))),
        "{main}\n{error:#?}"
    );
}

#[test]
fn aliases_in_constructor_payloads_mean_their_target_in_another_package() {
    const IMPORT: &str =
        "import { Entry, Plain, Pair, Many, Marked, Total, made } from \"model\"\n";
    for value in [
        "Plain 1",
        "Pair (1, \"a\")",
        "Many [1, 2]",
        "Marked (\"a\", 1)",
        "Total 1",
        "match made { Plain n -> n + 1; _ -> 0 }",
        "match Total 1 { Total n -> n + 1 }",
    ] {
        accepts(
            ALIASES,
            &format!("{IMPORT}pub effect fn main = println (show ({value}))\n"),
        );
    }
    for value in [
        "Plain \"a\"",
        "Pair (1, 2)",
        "Many [\"a\"]",
        "Marked (1, 1)",
        "Total True",
    ] {
        rejects(
            ALIASES,
            &format!("{IMPORT}pub effect fn main = println (show ({value}))\n"),
        );
    }
}

#[test]
fn an_alias_keeps_its_builtin_target_beside_a_parameter_of_the_same_name() {
    const IMPORT: &str = "import { Entry, Plain } from \"model\"\n";
    accepts(
        ALIASES,
        &format!("{IMPORT}fn over<Int> x: Int -> (Int, Entry) = (x, Plain 1)\n"),
    );
    rejects(
        ALIASES,
        &format!("{IMPORT}fn over<Int> x: Int -> Entry = Plain x\n"),
    );
}

#[test]
fn private_types_in_public_declarations_keep_their_owner() {
    const IMPORT: &str =
        "import { Direct, Aliased, Wrapped, Holder, read, stored, one } from \"model\"\n";
    const LOCAL: &str = "struct Hidden deriving Show { text: String }\n";
    let uses = |value: &str| {
        [
            format!("Direct {value}"),
            format!("Aliased {value}"),
            format!("Wrapped {value}"),
            format!("Holder {{ held: {value} }}"),
            format!("read {value}"),
            format!("stored {value}"),
        ]
    };
    for local in ["", LOCAL] {
        for value in uses("one") {
            accepts(
                PRIVATE,
                &format!("{IMPORT}{local}pub effect fn main = println (show ({value}))\n"),
            );
        }
    }
    for value in uses("(Hidden { text: \"a\" })") {
        rejects(
            PRIVATE,
            &format!("{IMPORT}{LOCAL}pub effect fn main = println (show ({value}))\n"),
        );
    }
}
