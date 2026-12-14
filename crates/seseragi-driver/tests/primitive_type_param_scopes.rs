//! A type parameter may reuse the name of a builtin type. Every program then
//! means what it means with the parameter renamed to `T`: `@` stands for the
//! parameter, `PRIM` for the builtin type and `LIT` for a value of it.

use seseragi_driver::{
    compile_linked_module, compile_module, plan_typescript_outputs, CompileInput,
    TypeScriptInstanceOutput, TypeScriptModuleOutput,
};
use seseragi_project::{link_module, ModuleLinkTarget};
use seseragi_syntax::parse_unlinked_module_interface;
use std::collections::BTreeMap;

const PRIMITIVES: [(&str, &str); 6] = [
    ("Unit", "()"),
    ("Bool", "True"),
    ("Int", "1"),
    ("Float", "1.5"),
    ("Char", "'a'"),
    ("String", "\"a\""),
];

/// Programs that use the parameter in its own scope.
const PARAMETERS: &[&str] = &[
    "effect fn f<@> x: @ -> @ = succeed x",
    "effect fn f<@> x: @ -> @ = do {\n  y <- succeed x\n  succeed y\n}",
    "effect fn f<@> x: @ -> Array<@> = succeed [x]",
    "effect fn f<@> x: @ -> (@, { v: @ }) = succeed (x, { v: x })",
    "effect fn f<@> x: @ -> @ = succeed x >>= \\y -> succeed y",
    "effect fn f<@> x: @ -> @ = (\\y -> y) <$> succeed x",
    "effect fn f<@> x: @ -> xs: Array<@> -> @ = succeed (reduce x (\\a -> \\b -> b) xs)",
    "fn f<@> x: @ -> Effect<{}, Never, @> = succeed x",
    "fn f<@> x: @ -> Effect<{}, Never, @> = {\n  effect fn inner y: @ -> @ = succeed y\n  inner x\n}",
    "fn f<@> x: @ -> @ = {\n  fn inner y: @ -> @ = y\n  inner x\n}",
    "import * as effects from \"std/effect\"\neffect fn f<@> x: @ -> @\nfails @\n= effects.fail x",
    "import * as effects from \"std/effect\"\neffect fn f<@> x: @ -> @\nfails Either<@, @>\n= effects.fail (Left x)",
    "import * as effects from \"std/effect\"\neffect fn f<@> x: @ -> @\nfails @\n= do {\n  _ <- effects.fail x\n  succeed x\n}",
    "effect fn f<@> xs: Array<@> -> x: @ -> @ = do {\n  for y <- xs {\n    succeed ()\n  }\n  succeed x\n}",
];

/// Declarations that use the builtin type next to an unrelated parameter.
const BUILTINS: &[&str] = &[
    "struct Point deriving Show { n: PRIM }",
    "type Point deriving Show, Debug = | Point PRIM | Pair (PRIM, PRIM)",
    "newtype Point deriving Show = PRIM",
    "alias Name = PRIM\nstruct Point deriving Show { n: Name, m: Array<Name> }",
    "struct In<A> deriving Show { n: A }\nstruct Point deriving Show { n: In<PRIM> }",
    "struct Point { n: PRIM }\nimpl Point {\n  fn get self: Point -> PRIM = self.n\n}\nlet shown = show ((Point { n: LIT }).get)",
    "trait Size<A> {\n  fn size x: A -> Int\n}\ntrait Sized<A>\nwhere Size<A>\n{\n  fn sized x: A -> Int\n}\ninstance Size<PRIM> {\n  fn size x: PRIM -> Int = 1\n}\ninstance Sized<PRIM> {\n  fn sized x: PRIM -> Int = size x\n}\nlet total = sized LIT",
    "let shown = show [(LIT, LIT)]",
    "let pairs = (\\x -> (x, LIT)) <$> Just LIT",
];

/// Where the unrelated parameter is declared.
const BINDERS: &[&str] = &[
    "fn over<@> x: @ -> @ = x",
    "effect fn over<@> x: @ = succeed x",
    "type Over<@> = | Over @",
    "struct Over<@> { o: @ }",
    "trait Over<@> {\n  fn over x: @ -> @\n}",
    "alias Over<@> = Array<@>",
];

/// Programs that take a builtin value for the parameter.
const CONFUSIONS: &[&str] = &[
    "effect fn f<@> x: @ -> @ = succeed LIT",
    "effect fn f<@> x: @ -> @ = do {\n  _ <- succeed x\n  succeed LIT\n}",
    "effect fn f<@> x: @ -> Array<@> = succeed [LIT]",
    "effect fn f<@> x: @ -> @ = if 1 == 1 then succeed x else succeed LIT",
    "effect fn f<@> xs: Array<@> -> Array<@> = succeed [LIT]",
    "fn f<@> x: @ -> @ = if 1 == 1 then x else LIT",
    "fn f<@> x: Maybe<@> -> y: @ -> @ = match x {\n  Just z -> z\n  Nothing -> LIT\n}",
    "fn f<@> x: @ -> @ = {\n  fn inner y: @ -> @ = LIT\n  inner x\n}",
    "import * as effects from \"std/effect\"\neffect fn f<@> x: @ -> @\nfails @\n= effects.fail LIT",
    "import * as effects from \"std/effect\"\neffect fn f<@> x: @ -> Either<@, @> =\n  effects.attempt (do {\n    _ <- effects.fail LIT\n    succeed x\n  })",
    "struct Box { v: PRIM }\nimpl Box {\n  fn get self: Box -> PRIM = self.v\n}\nfn f<@> x: @ -> box: Box -> @ = box.get",
    "trait Same<A> {\n  fn same x: A -> A\n}\ninstance Same<PRIM> {\n  fn same x: PRIM -> PRIM = x\n}\nfn f<@> x: @ -> @ = same x",
    "fn f<@> x: @ -> { v: String } = { v: show x }",
];

fn compiles(source: &str) -> Result<(), String> {
    compile_module(CompileInput::new("scopes.ssrg", "fixture/scopes", source))
        .map(|_| ())
        .map_err(|error| format!("{source}\n{error:#?}"))
}

fn fill(template: &str, parameter: &str, (primitive, literal): (&str, &str)) -> String {
    format!(
        "{}\n",
        template
            .replace("PRIM", primitive)
            .replace("LIT", literal)
            .replace('@', parameter)
    )
}

#[test]
fn a_parameter_named_after_a_builtin_type_is_a_type_of_its_own() {
    for template in PARAMETERS {
        for primitive in PRIMITIVES {
            for parameter in ["T", primitive.0] {
                compiles(&fill(template, parameter, primitive)).unwrap();
            }
        }
    }
}

#[test]
fn a_builtin_type_keeps_its_meaning_outside_the_scope_of_such_a_parameter() {
    for binder in BINDERS {
        for template in BUILTINS {
            for primitive in PRIMITIVES {
                for parameter in ["T", primitive.0] {
                    let source = format!("{binder}\n{template}");
                    compiles(&fill(&source, parameter, primitive)).unwrap();
                }
            }
        }
    }
}

#[test]
fn a_builtin_value_is_not_a_value_of_such_a_parameter() {
    for template in CONFUSIONS {
        for primitive in PRIMITIVES {
            for parameter in ["T", primitive.0] {
                let source = fill(template, parameter, primitive);
                assert!(compiles(&source).is_err(), "accepted:\n{source}");
            }
        }
    }
}

#[test]
fn imports_mean_the_same_whatever_the_parameters_of_either_module_are_called() {
    for (exporter, importer) in [("T", "T"), ("T", "Int"), ("Int", "T"), ("Int", "Int")] {
        let provided = format!(
            r#"
pub struct Box deriving Show, Eq {{ v: Int }}
pub trait Size<A> {{ fn size x: A -> Int }}
instance Size<Int> {{ fn size x: Int -> Int = x }}
pub fn sized<A> x: A -> Int where Size<A> = size x
pub fn over<{exporter}> x: {exporter} -> {exporter} = x
pub effect fn give<{exporter}> x: {exporter} -> {exporter} = succeed x
"#
        );
        let dependency =
            compile_module(CompileInput::new("lib.ssrg", "scopes/lib", &provided)).unwrap();
        let header = parse_unlinked_module_interface("lib.ssrg", "scopes/lib", &provided).header;
        let target = ModuleLinkTarget::same_package(
            header,
            dependency.typed_interface.into_link_interface(),
        )
        .unwrap();
        let instances = dependency
            .generated
            .metadata
            .instances
            .iter()
            .map(|instance| {
                TypeScriptInstanceOutput::new(&instance.identity, &instance.dictionary_export)
            });
        let plan =
            plan_typescript_outputs(
                "main.js",
                [TypeScriptModuleOutput::new("scopes/lib", "lib.js")
                    .with_instance_exports(instances)],
            )
            .unwrap();
        let compile = |result: &str| {
            let source = format!(
                r#"
import {{ Box, Size, sized, over, give }} from "./lib"
fn mine<{importer}> x: {importer} -> Array<{importer}> = [over x]
effect fn eff<{importer}> x: {importer} -> {importer} = give x
struct Own deriving Show {{ b: Box, n: Int }}
fn last<{importer}> x: {importer} -> {importer} = {result}
let total = Size.size 1 + sized (Box {{ v: 2 }}).v
let shown = show (Own {{ b: Box {{ v: 3 }}, n: 4 }})
"#
            );
            let linked = link_module(
                parse_unlinked_module_interface("main.ssrg", "scopes/main", &source),
                &BTreeMap::from([("./lib".to_owned(), target.clone())]),
            )
            .unwrap();
            compile_linked_module(linked, &source, &plan).map(|_| ())
        };
        compile("x").unwrap_or_else(|error| panic!("{exporter} {importer}\n{error:#?}"));
        assert!(compile("sized x").is_err(), "{exporter} {importer}");
        assert!(compile("over 1").is_err(), "{exporter} {importer}");
    }
}
