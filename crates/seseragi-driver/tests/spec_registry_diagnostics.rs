//! Diagnostics that the spec's code registry (12.13) assigns to a particular
//! mistake: `SES-T0502` for a trait instance written with `impl` (3.12),
//! `SES-T0401` for an instance that is both derived and written out (4.9), and
//! `SES-F0001` for a foreign member whose type cannot cross the TypeScript
//! boundary (7.7).
use seseragi_driver::{compile_module, CompileInput};

fn codes(source: &str) -> Vec<String> {
    let input = CompileInput::new("main.ssrg", "fixture/registry", source);
    match compile_module(input) {
        Ok(_) => Vec::new(),
        Err(errors) => errors
            .diagnostics
            .into_iter()
            .map(|diagnostic| diagnostic.code)
            .collect(),
    }
}

const MAIN: &str = "pub effect fn main = println \"ok\"\n";

#[test]
fn a_trait_instance_written_with_impl_is_t0502_alone() {
    for declarations in [
        "trait Marker<A> { fn mark value: A -> Bool }\n\
         impl Marker<Int> { fn mark value: Int -> Bool = True }\n",
        "struct User { name: String }\n\
         impl Show<User> { fn show user: User -> String = user.name }\n",
    ] {
        assert_eq!(codes(&format!("{declarations}{MAIN}")), ["SES-T0502"]);
    }
    // A type that is not a trait keeps the inherent-impl error.
    assert_eq!(
        codes(&format!(
            "impl Int {{ fn twice self: Int -> Int = self }}\n{MAIN}"
        )),
        ["SES-T0503"]
    );
}

#[test]
fn an_instance_both_derived_and_written_is_t0401() {
    let derived = "type Color deriving Show = | Red\n";
    let written = "instance Show<Color> { fn show value: Color -> String = \"red\" }\n";
    assert_eq!(codes(&format!("{derived}{written}{MAIN}")), ["SES-T0401"]);
    assert_eq!(codes(&format!("{written}{derived}{MAIN}")), ["SES-T0401"]);
    // Two written instances, or an operator and an instance, stay duplicates.
    assert_eq!(
        codes(&format!("type Color = | Red\n{written}{written}{MAIN}")),
        ["SES-T0202"]
    );
    assert_eq!(
        codes(&format!(
            "newtype Score = Int\n\
             impl Score {{ operator + self -> other: Score -> Score = other }}\n\
             instance Add<Score, Score, Score> {{ fn add left: Score -> right: Score -> Score = right }}\n\
             {MAIN}"
        )),
        ["SES-T0202"]
    );
}

fn foreign(member: &str) -> String {
    format!(
        "import * as map from \"std/map\"\n\
         import * as bytes from \"std/bytes\"\n\
         import {{ BigInt }} from \"std/big-int\"\n\
         import {{ Decimal }} from \"std/decimal\"\n\
         pub type Shape = | Circle Int\n\
         pub struct Point {{ x: Int }}\n\
         pub newtype Id = Int\n\
         alias Props = {{ id?: String, size: Int }}\n\
         pub foreign \"typescript\" from \"./host.js\" {{\n\
         \x20 opaque type Handle\n\
         \x20 opaque type Schema<A>\n\
         \x20 {member}\n\
         }}\n\
         {MAIN}"
    )
}

#[test]
fn a_foreign_type_that_cannot_cross_the_boundary_is_f0001() {
    for member in [
        "pure fn f shape: Shape -> Int",
        "pure fn f point: Point -> Int",
        "pure fn f id: Id -> Int",
        "pure fn f value: Int -> Maybe<Int>",
        "pure fn f values: List<Int> -> Int",
        "pure fn f entries: map.Map<String, Int> -> Int",
        "pure fn f values: Array<{ shape: Shape }> -> Int",
        "pure fn f callback: (Int -> Effect<{}, Never, Unit>) -> Unit",
        "task fn f value: Int -> Either<String, Int>",
        "pure value v: Shape",
        "namespace inner { pure fn f shape: Shape -> Int }",
    ] {
        assert_eq!(codes(&foreign(member)), ["SES-F0001"], "{member}");
    }
}

#[test]
fn a_foreign_type_that_crosses_the_boundary_compiles_with_a_codec() {
    for member in [
        "pure fn f a: Int -> b: Float -> c: String -> d: Bool -> e: Char -> Unit",
        "pure fn f values: Array<(Int, String)> -> record: { x: Int } -> Array<Int>",
        "pure fn f props: Props -> Int",
        "pure fn f value: Js.Unknown -> nullable: Js.Nullable<String> -> Array<Js.Promise<Int>>",
        "pure fn f callback: (String -> String) -> values: Array<String> -> Array<String>",
        "pure fn f data: bytes.Bytes -> amount: Decimal -> BigInt",
        "task fn f u: Unit -> Handle",
        "task fn f<A> handle: Handle -> A",
        "pure fn f schema: Schema<Shape> -> Schema<Maybe<Int>>",
        "pure value v: String",
    ] {
        let source = foreign(member);
        let input = CompileInput::new("main.ssrg", "fixture/registry", &source);
        let compiled =
            compile_module(input).unwrap_or_else(|errors| panic!("{member}: {errors:#?}"));
        assert!(
            !compiled.generated.typescript.contains("\"unsupported\""),
            "{member} has no foreign codec"
        );
    }
}

/// `Never` is a boundary type (spec 7.6). No value of it reaches the host, and
/// a host that returns from a `Never` function is a binding defect.
#[test]
fn a_never_result_is_not_f0001() {
    assert!(codes(&foreign("pure fn f value: Int -> Never")).is_empty());
}

#[test]
fn a_foreign_function_does_not_give_a_promise() {
    for (member, key) in [
        (
            "pure fn f key: String -> Js.Promise<Int>",
            "foreign.pure-result-promise",
        ),
        (
            "task fn f key: String -> Js.Promise<Int>",
            "foreign.task-result-promise",
        ),
        (
            "task fn f key: String -> Js.Nullable<Js.Promise<Int>>",
            "foreign.task-result-promise",
        ),
    ] {
        let source = foreign(member);
        let input = CompileInput::new("main.ssrg", "fixture/registry", &source);
        let errors = compile_module(input).expect_err(member);
        let shown = format!("{errors:?}");
        assert!(
            shown.contains("SES-F0001") && shown.contains(key),
            "{member}: {shown}"
        );
    }
    let callback = foreign("task fn f callback: until-settled (Int -> Js.Promise<Int>) -> Int");
    let input = CompileInput::new("main.ssrg", "fixture/registry", &callback);
    compile_module(input).unwrap_or_else(|errors| panic!("{errors:#?}"));
}
