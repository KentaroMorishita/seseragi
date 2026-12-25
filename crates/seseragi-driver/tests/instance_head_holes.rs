use seseragi_driver::{compile_module, CompileInput};

const TAGGED: &str = "pub type Tagged<T, A> = | Tagged (T, A)
alias Named<A> = Tagged<String, A>
";

fn functor(head: &str, value: &str) -> String {
    format!(
        "instance Functor<{head}> {{
  fn map<A, B> f: (A -> B) -> value: {value}<A> -> {value}<B> = match value {{
    Tagged (tag, item) -> Tagged (tag, f item)
  }}
}}
"
    )
}

fn applicative(head: &str) -> String {
    format!(
        "instance Applicative<{head}> {{
  fn pure<A> value: A -> Named<A> = Tagged (\"\", value)
  fn apply<A, B> f: Named<A -> B> -> value: Named<A> -> Named<B> = match (f, value) {{
    (Tagged (left, g), Tagged (_, item)) -> Tagged (left, g item)
  }}
}}
"
    )
}

/// The message key and every detail of each diagnostic.
fn diagnostics(source: &str) -> Vec<(String, String)> {
    match compile_module(CompileInput::new("heads.ssrg", "fixture/heads", source)) {
        Ok(_) => Vec::new(),
        Err(error) => error
            .diagnostics
            .iter()
            .map(|diagnostic| (diagnostic.message_key.clone(), format!("{diagnostic:?}")))
            .collect(),
    }
}

#[test]
fn every_spelling_of_a_head_finds_the_parent_instance() {
    let spellings = ["Named", "Tagged<String>", "Tagged<String, _>"];
    for parent in spellings {
        for child in spellings {
            let source = format!(
                "{TAGGED}{}{}pub fn total u: Unit -> Named<Int> = (\\x y -> x + y) <$> Tagged (\"a\", 1) <*> Tagged (\"b\", 2)\n",
                functor(parent, "Named"),
                applicative(child),
            );
            assert_eq!(diagnostics(&source), [], "{parent} then {child}");
        }
    }
}

#[test]
fn a_missing_parent_is_reported_with_the_head_as_written() {
    for (head, shown) in [
        ("Named", "Functor<Named>"),
        ("Tagged<String>", "Functor<Tagged<String>>"),
    ] {
        let found = diagnostics(&format!("{TAGGED}{}", applicative(head)));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].1.contains(shown), "{found:?}");
    }
}

#[test]
fn two_spellings_of_one_head_conflict() {
    for (first, second) in [
        ("Named", "Tagged<String, _>"),
        ("Tagged<String>", "Tagged<String, _>"),
        ("Named", "Tagged<String>"),
    ] {
        let source = format!(
            "{TAGGED}{}{}",
            functor(first, "Named"),
            functor(second, "Named")
        );
        let found = diagnostics(&source);
        assert!(!found.is_empty(), "{first} and {second}");
    }
}

#[test]
fn a_fixed_argument_still_has_to_match() {
    let source = format!(
        "{TAGGED}{}pub fn next value: Tagged<Int, Int> -> Tagged<Int, Int> = map (\\x -> x + 1) value\n",
        functor("Tagged<String, _>", "Named"),
    );
    let found = diagnostics(&source);
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
fn a_hole_inside_another_constructor_is_matched_the_same_way() {
    for head in [
        "Lift<Either<E, _>, _>",
        "Lift<Either<E, _>>",
        "Lift<Either<E>>",
    ] {
        let source = format!(
            "pub newtype Lift<F<_>, A> = F<A>
instance<E> Functor<{head}> {{
  fn map<A, B> f: (A -> B) -> value: Lift<Either<E, _>, A> -> Lift<Either<E, _>, B> = match value {{
    Lift inner -> Lift (map f inner)
  }}
}}
instance<E> Applicative<Lift<Either<E, _>, _>> {{
  fn pure<A> value: A -> Lift<Either<E, _>, A> = Lift (Right value)
  fn apply<A, B> f: Lift<Either<E, _>, A -> B> -> value: Lift<Either<E, _>, A> -> Lift<Either<E, _>, B> = match (f, value) {{
    (Lift g, Lift inner) -> Lift (g <*> inner)
  }}
}}
pub fn total u: Unit -> Lift<Either<String, _>, Int> = (\\x y -> x + y) <$> Lift (Right 1) <*> pure 2
"
        );
        assert_eq!(diagnostics(&source), [], "{head}");
    }
}
