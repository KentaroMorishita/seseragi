//! A type that reuses a builtin name hides only the name written in source.
//! Literals and standard functions keep their builtin types (spec chapter 9).

use seseragi_driver::{compile_module, CompileInput};
use seseragi_semantics::{
    TypedDecl, TypedInstanceEvidence, TypedInstanceImplementation, TypedShowPayloadEvidence,
    TypedType,
};

const DECLARATIONS: &[&str] = &[
    "type Array<A> = | LocalArray A",
    "type List<A> = | LocalList A",
    "type Maybe<A> = | LocalMaybe A",
    "type Either<E, A> = | LocalLeft E | LocalRight A",
    "type Effect<R, E, A> = | LocalEffect A",
    "type Range<A> = | LocalRange A",
    "type Int = | LocalInt",
    "type Float = | LocalFloat",
    "type Bool = | LocalBool",
    "type String = | LocalString",
    "type Char = | LocalChar",
    "type Unit = | LocalUnit",
    "type Ordering = | LocalOrdering",
    "struct Int { value: Float }",
    "struct Maybe<A> { value: A }",
    "struct Effect<R, E, A> { value: A }",
];

const EXPRESSIONS: &[&str] = &[
    r"println (show ([1, 2] >>= \x -> [x, x]))",
    r"println (show (reduce 0 (\a -> \b -> a + b) [1, 2, 3]))",
    r"println (show (reduce 0 (\a -> \b -> a + b) (1..3)))",
    r"println (show (map (\x -> x + 1) [1, 2]))",
    r"println (show (arrays.filter (\x -> x > 1) [1, 2]))",
    r"println (show (arrays.get 0 [1, 2]))",
    r"println (show [x + 1 | x <- [1, 2]])",
    r"println (show (`[1, 2] >>= \x -> `[x, x]))",
    r"println (show (reduce 0 (\a -> \b -> a + b) `[1, 2, 3]))",
    r"println (show (Just 1 >>= \x -> Just (x + 1)))",
    r"println (show (map (\x -> x + 1) (Just 1)))",
    r"println (show ((\x y -> x + y) <$> Just 2 <*> Just 3))",
    r#"println (show ((if True then Right 1 else Left "a") >>= \x -> Right (x + 1)))"#,
    r#"println (show (map (\s -> s + "b") ["a"]))"#,
    r"println (show (map (\b -> !b) [True]))",
    r"println (show (map (\x -> x + 1.5) [1.0]))",
    r"println (show (traverse (\x -> Just (x + 1)) [1, 2]))",
    r"map (\x -> x + 1) (succeed 1) >>= \x -> println (show x)",
    r"flatMap (\x -> println (show (x + 1))) (succeed 1)",
    "do {\n  x <- succeed 1\n  y <- succeed 2\n  println (show (x + y))\n}",
];

fn compiles(source: &str) -> Result<(), Vec<String>> {
    compile_module(CompileInput::new("shadow.ssrg", "fixture/shadow", source))
        .map(|_| ())
        .map_err(|error| {
            error
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic.code.to_string())
                .collect()
        })
}

#[test]
fn builtin_values_compile_next_to_a_type_with_a_builtin_name() {
    for declaration in DECLARATIONS {
        for expression in EXPRESSIONS {
            let source = format!(
                "import * as arrays from \"std/array\"\n{declaration}\npub effect fn main = {expression}\n"
            );
            compiles(&source).unwrap_or_else(|codes| panic!("{codes:?}\n{source}"));
        }
    }
}

#[test]
fn a_local_type_never_matches_the_builtin_type_of_the_same_name() {
    for (declaration, expression) in [
        (
            "type Maybe<A> = | LocalMaybe A\nfn take x: Maybe<Int> -> Int = 1",
            "take (Just 1)",
        ),
        (
            "type Maybe<A> = | LocalMaybe A",
            r"Just 1 >>= \x -> LocalMaybe x",
        ),
        (
            "type Maybe<A> = | LocalMaybe A\nfn same<A> x: A -> y: A -> Int = 1",
            "same (Just 1) (LocalMaybe 1)",
        ),
        (
            "type List<A> = | LocalList A\nfn same<A> x: A -> y: A -> Int = 1",
            "same (LocalList 1) `[1]",
        ),
        (
            "type Array<A> = | LocalArray A",
            r"map (\x -> x + 1) (LocalArray 1)",
        ),
        (
            "type Either<E, A> = | LocalLeft E | LocalRight A\nfn take x: Either<String, Int> -> Int = 1",
            "take (Right 1)",
        ),
        (
            "type Int = | LocalInt\nfn take x: Int -> String = \"x\"",
            "take 1",
        ),
        ("type Int = | LocalInt", r"map (\x: Int -> x) [1]"),
        ("type Int = | LocalInt", r"map (\x -> x + 1) [LocalInt]"),
        ("type Bool = | LocalBool", "if LocalBool then 1 else 2"),
        // The method's types are the local ones, as written.
        (
            "type Int = | LocalInt\nimpl Int {\n  fn second self: Int -> other: Int -> Int = other\n}\ninstance Show<Int> {\n  fn show value: Int -> String = \"x\"\n}",
            "LocalInt.second 1",
        ),
    ] {
        let source = format!("{declaration}\npub effect fn main = println (show ({expression}))\n");
        let codes = compiles(&source).expect_err(&source);
        assert!(
            codes
                .iter()
                .any(|code| code == "SES-T0101" || code == "SES-T0201"),
            "{codes:?}\n{source}"
        );
    }
}

/// `show` on a literal takes the builtin instance even when the local type
/// of that name has its own.
#[test]
fn a_local_instance_is_not_selected_for_a_builtin_value() {
    for (declaration, value) in [
        ("type Maybe<A> deriving Show = | LocalMaybe A", "(Just 1)"),
        ("struct Array<A> deriving Show { value: A }", "[1]"),
        ("struct Bool deriving Show { value: String }", "True"),
        ("type Int = | LocalInt\ninstance Show<Int> {\n  fn show value: Int -> String = \"x\"\n}", "1"),
    ] {
        let source = format!("{declaration}\npub effect fn main = println (show {value})\n");
        let compiled =
            compile_module(CompileInput::new("shadow.ssrg", "fixture/shadow", &source))
                .unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        let body = compiled
            .typed_hir
            .declarations
            .iter()
            .find_map(|declaration| match declaration {
                TypedDecl::EffectFn { symbol, body, .. } if symbol.ends_with("::main") => {
                    Some(serde_json::to_string(body).unwrap())
                }
                _ => None,
            })
            .expect("main body");
        assert!(body.contains("\"identity\":\""), "{source}\n{body}");
        assert!(!body.contains("Show<fixture/shadow::"), "{source}\n{body}");
    }
}

fn payloads(implementation: &TypedInstanceImplementation) -> &[TypedShowPayloadEvidence] {
    match implementation {
        TypedInstanceImplementation::DerivedShow {
            payload_evidence, ..
        }
        | TypedInstanceImplementation::DerivedStructural {
            payload_evidence, ..
        } => payload_evidence,
        _ => &[],
    }
}

/// A field written with the local name uses the instance of the local type,
/// also through an alias and for the `Eq` that `Ord` and `Hash` require.
#[test]
fn a_derived_instance_uses_the_instances_of_local_member_types() {
    const DERIVING: &str = "deriving Show, Debug, Eq, Ord, Hash";
    for name in [
        "Int", "Float", "Bool", "String", "Char", "Unit", "Ordering", "Never", "Range", "Maybe",
        "List", "Array", "Either", "Effect", "Signal", "Task", "Console",
    ] {
        for (local, holder, member) in [
            (format!("type {name}"), "Out".to_owned(), name.to_owned()),
            (
                format!("type {name}<A>"),
                "Out<A>".to_owned(),
                format!("{name}<A>"),
            ),
        ] {
            let source = format!(
                "{local} {DERIVING} = | Empty\nalias {} = {member}\nstruct {holder} {DERIVING} {{ direct: {member}, aliased: {} }}\n",
                holder.replace("Out", "Alias"),
                holder.replace("Out", "Alias"),
            );
            let compiled =
                compile_module(CompileInput::new("shadow.ssrg", "fixture/shadow", &source))
                    .unwrap_or_else(|error| panic!("{source}\n{error:?}"));
            let local = format!("fixture/shadow::{name}");
            let mut checked = 0;
            for instance in &compiled.typed_hir.instances {
                for payload in payloads(&instance.implementation) {
                    assert!(
                        matches!(&payload.evidence, TypedInstanceEvidence::Local { identity, .. }
                            if identity.contains(&local)),
                        "{source}\n{:?}",
                        payload.evidence
                    );
                    checked += 1;
                }
                for required in &instance.constraints[..instance.supertrait_count] {
                    assert!(
                        matches!(&required.arguments[..], [TypedType::ExternalNamed { canonical, .. }]
                            if *canonical == local)
                            || matches!(&required.arguments[..], [TypedType::Named { name, .. }]
                                if name == "Out"),
                        "{source}\n{required:?}"
                    );
                }
            }
            // Two fields for each of the five derived instances of `Out`.
            assert_eq!(checked, 10, "{source}");
        }
    }
}
