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
    "import * as arrays from \"std/array\"\nfn f<@> items: Array<@> -> Iterator<@> = unfold (\\index -> match arrays.get index items {\n  Nothing -> Nothing\n  Just value -> Just (value, index + 1)\n}) 0",
    "newtype Items<A> = Array<A>\ninstance<@> Iterable<Items<@>, @> {\n  fn iterate source: Items<@> -> Iterator<@> = match source {\n    Items items -> iterate items\n  }\n}",
    "operator<@> infixr 5 <+>\n  left: @ -> right: @ -> @\nwhere Semigroup<@> =\n  left",
    "import * as json from \"std/json\"\nfn f<@> value: json.Json -> Either<json.DecodeError, @> where JsonDecode<@> = {\n  let decode: json.Json -> Either<json.DecodeError, @> = decodeJson\n  decode value\n}",
    "fn f<A> left: A -> A where Eq<A> = {\n  fn inner<@> value: @ -> @ where Eq<@> = {\n    let same = eq value\n    let chosen: @ -> @ = \\x -> if same x then x else value\n    chosen value\n  }\n  inner left\n}",
    "import * as either from \"std/transformer/either\"\nimport { EitherT } from \"std/transformer/either\"\nalias Stack<E, M<_>, A> = EitherT<E, M, A>\nfn f<E, M<_>, @> value: Either<E, @> -> Stack<E, M, @> where Monad<M> =\n  either.fromEither value",
    "fn twice<@> g: (@ -> @ -> @) -> a: @ -> @ = g a a\nfn f<@> a: @ -> @ where Add<@, @, @> = twice (+) a",
    "alias Items<A> = Array<A>\nfn f<@> items: Items<@> -> Items<@> where Eq<Items<@>> = if items == items then items else items",
    "alias Wrap<F<_>, A> = F<A>\nfn f<@> value: Array<@> -> Wrap<Array, @> = value",
    "fn mapped<@<_>, A, B> callback: (A -> B) -> values: @<A> -> @<B> where Functor<@> = map callback values\nfn inc value: Int -> Int = value + 1\nfn f -> Maybe<Int> = {\n  let saved = mapped\n  saved inc (Just 1)\n}\nfn g -> Maybe<Int> = {\n  let saved = mapped\n  let later: Maybe<Int> -> Maybe<Int> = saved inc\n  later (Just 1)\n}",
    "type Opt<@> =\n  | None\n  | Some @\nfn f b: Bool -> Opt<PRIM> = {\n  let found = if b then None else Some LIT\n  found\n}\neffect fn g b: Bool = if b then succeed (None, 1) else succeed (Some LIT, 2)",
    "type Opt<A> =\n  | None\n  | Some A\nfn f<@> x: @ -> b: Bool2 -> Opt<@> = {\n  let found = [None, Some x]\n  let chosen = if b then None else Some x\n  chosen\n}\nalias Bool2 = Bool",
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
    "effect fn act b: Bool -> Unit = if b then succeed () else for x <- [1] {\n  succeed ()\n}",
    "fn pick b: Bool -> xs: Array<Int> -> Maybe<Int> = match b {\n  True -> xs[0]\n  False -> Nothing\n}",
    "let pairs = (\\x -> (x, LIT)) <$> Just LIT",
    "fn f<A> a: A -> b: A -> Bool where Eq<A> = {\n  let op: A -> A -> Bool = (==)\n  op a b\n}",
    "fn apply<A> g: (A -> A -> Bool) -> a: A -> Bool = g a a\nlet same = apply (==) (1, True)",
    "import * as signals from \"std/signal\"\neffect fn act = do {\n  a <- signals.make LIT\n  b <- signals.make LIT\n  s <- signals.subscribe (\\value: PRIM -> b := value) a\n  signals.unsubscribe s\n}",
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

/// Expressions over builtin types, to evaluate where the parameter is in scope.
const OPERATIONS: &[&str] = &[
    "any (\\n -> n > 1) [1, 2]",
    "map (\\n -> n > 1) [1]",
    "Just 1 >>= \\n -> Just (n > 1)",
    "reduce 0 (\\a -> \\b -> a + b) [1, 2]",
    "reduce 0 (+) [1, 2]",
    "Just (\\n -> n + 1) <*> Just 1",
    "!(1 == 2) && 1 < 2",
    "[n | n <- 1..3, n % 2 == 0]",
    "join \",\" [\"a\", show 1]",
    "(1, \"a\", True, (), 'c') == (1, \"a\", True, (), 'c')",
    "map (\\n -> [n, 1][0]) [1]",
    "`[1, 2] >>= \\n -> `[n * 2]",
    "match 1 > 2 {\n    True -> \"a\"\n    False -> \"b\"\n  }",
    "(LIT, [LIT], Just LIT)",
    "map (\\n -> LIT) [1]",
    "arrays.filter (\\n -> n > 1) [1, 2]",
];

/// Programs that take a builtin value for the parameter.
const CONFUSIONS: &[&str] = &[
    "effect fn f<@> x: @ -> @ = succeed LIT",
    "effect fn f<@> x: @ -> @ = do {\n  _ <- succeed x\n  succeed LIT\n}",
    "effect fn f<@> x: @ -> Array<@> = succeed [LIT]",
    "effect fn f<@> x: @ -> @ = if 1 == 1 then succeed x else succeed LIT",
    "effect fn f<@> xs: Array<@> -> Array<@> = succeed [LIT]",
    "fn f<@> x: @ -> Array<@> = [n | n <- x..x]",
    "fn f<@> x: @ -> @ = x + x",
    "fn f<@> x: @ -> @ = if x then x else x",
    "fn f<@> x: @ -> xs: Array<@> -> Maybe<@> = xs[x]",
    "fn f<@> x: @ -> Array<@> = map (\\n -> LIT) [x]",
    "fn f<@> x: @ -> @ = if 1 == 1 then x else LIT",
    "fn f<@> x: Maybe<@> -> y: @ -> @ = match x {\n  Just z -> z\n  Nothing -> LIT\n}",
    "fn f<@> x: @ -> @ = {\n  fn inner y: @ -> @ = LIT\n  inner x\n}",
    "import * as effects from \"std/effect\"\neffect fn f<@> x: @ -> @\nfails @\n= effects.fail LIT",
    "import * as effects from \"std/effect\"\neffect fn f<@> x: @ -> Either<@, @> =\n  effects.attempt (do {\n    _ <- effects.fail LIT\n    succeed x\n  })",
    "struct Box { v: PRIM }\nimpl Box {\n  fn get self: Box -> PRIM = self.v\n}\nfn f<@> x: @ -> box: Box -> @ = box.get",
    "trait Same<A> {\n  fn same x: A -> A\n}\ninstance Same<PRIM> {\n  fn same x: PRIM -> PRIM = x\n}\nfn f<@> x: @ -> @ = same x",
    "fn f<@> x: @ -> { v: String } = { v: show x }",
    "operator<@> infixr 5 <+>\n  left: @ -> right: @ -> @ = LIT",
    "fn f<A> a: A -> A = {\n  fn inner<@> y: @ -> @ = {\n    let z: @ = LIT\n    z\n  }\n  inner a\n}",
    "fn apply<@> g: (@ -> @) -> a: @ -> @ = g a\nfn f<@> x: @ -> @ = apply (\\y -> y) LIT",
    "newtype Items<A> = Array<A>\ninstance<@> Iterable<Items<@>, @> {\n  fn iterate source: Items<@> -> Iterator<@> = iterate [LIT]\n}",
    "fn f<@> x: @ -> Iterator<@> = iterate [LIT]",
    "alias Items<A> = Array<A>\nfn f<@> x: @ -> Items<@> = [LIT]",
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
fn builtin_operations_keep_their_types_in_the_scope_of_such_a_parameter() {
    for operation in OPERATIONS {
        for primitive in PRIMITIVES {
            for parameter in ["T", primitive.0] {
                let source = format!(
                    "import * as arrays from \"std/array\"\nfn f<@> x: @ -> @ = {{\n  let value = {operation}\n  x\n}}"
                );
                compiles(&fill(&source, parameter, primitive)).unwrap();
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
                    let source = format!("{template}\n{binder}");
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
pub let one: Int = 1
pub fn need x: Int -> Int = x
pub effect fn act x: Int = succeed x
pub alias Whole = Int
pub alias Pair<A> = (A, Int)
pub alias Many<{exporter}> = Array<{exporter}>
pub let pair: Pair<String> = ("a", 1)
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
        let compile = |result: &str, action: &str| {
            let source = format!(
                r#"
import {{ Box, Size, sized, over, give, one, need, act, Whole, Pair, Many, pair }} from "./lib"
fn mine<{importer}> x: {importer} -> Array<{importer}> = [over x]
effect fn eff<{importer}> x: {importer} -> {importer} = give x
struct Own deriving Show {{ b: Box, n: Int }}
alias Count = Int
fn last<{importer}> x: {importer} -> {importer} = {result}
fn count<{importer}> x: {importer} -> Count = need one
effect fn run<{importer}> x: {importer} = {action}
alias Mine = Whole
fn whole<{importer}> x: {importer} -> Whole = one
fn second<{importer}> x: {importer} -> Mine = {{
  let paired: Pair<String> = pair
  let (_, number) = paired
  number
}}
fn kept<{importer}> x: {importer} -> Many<{importer}> = [x]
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
        compile("x", "act one").unwrap_or_else(|error| panic!("{exporter} {importer}\n{error:#?}"));
        for (result, action) in [
            ("sized x", "act 1"),
            ("over 1", "act 1"),
            ("one", "act 1"),
            ("need 1", "act 1"),
            ("(Box { v: 1 }).v", "act 1"),
            ("{ let y: Whole = x\n  x }", "act 1"),
            ("{ let y: Mine = x\n  x }", "act 1"),
            ("{ let y: Pair<Bool> = (True, x)\n  x }", "act 1"),
            ("{ let y: Many<Bool> = [x]\n  x }", "act 1"),
            ("{ let y: Whole = 1\n  y }", "act 1"),
            ("x", "act x"),
            ("x", "succeed (need x)"),
            ("x", "succeed (Box { v: x })"),
        ] {
            assert!(
                compile(result, action).is_err(),
                "{exporter} {importer}: {result}, {action}"
            );
        }
    }
}
