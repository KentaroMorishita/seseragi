use seseragi_semantics::type_module;

use crate::{emit_typescript_module, lower_core_module_to_typescript_ir, lower_typed_module};

#[test]
fn filters_refutable_comprehension_patterns_before_transforming() {
    let source = r#"pub fn presentValues values: Array<Maybe<Int>> -> Array<Int> =
  [value | Just value <- values, value > 1]

pub fn matchingValues values: Array<(Int, Int)> -> Array<Int> =
  [value | (1, value) <- values]
"#;
    let typed = type_module("artifact/comprehension-pattern-filter/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");

    assert!(
        bundle.typescript.contains("$ssrg_match.tag === \"Just\""),
        "{}",
        bundle.typescript
    );
    assert!(
        bundle.typescript.contains("$ssrg_match[0] === 1"),
        "{}",
        bundle.typescript
    );
    assert!(
        bundle
            .typescript
            .contains("(value: number): boolean => value > 1"),
        "{}",
        bundle.typescript
    );
}

#[test]
fn match_erases_unbound_let_type_params_but_keeps_declared_function_params() {
    let source = r#"pub fn block_match u: Unit -> String = {
  let b = Just Nothing
  match b {
    Just Nothing -> "nothing"
    Just _ -> "just"
    Nothing -> "none"
  }
}

pub fn none_match u: Unit -> String = {
  let none = Nothing
  match none {
    Nothing -> "none"
    Just _ -> "just"
  }
}

pub fn generic_match<A> value: Maybe<A> -> Bool = match value {
  Just _ -> True
  Nothing -> False
}

pub effect fn main = do {
  let b = Just Nothing
  match b {
    Just Nothing -> println "nothing"
    _ -> println "other"
  }
}
"#;
    let typed = type_module("artifact/match-unbound-let/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");

    assert!(
        bundle.typescript.contains(
            "$ssrg_match: { readonly tag: \"Nothing\" } | { readonly tag: \"Just\"; readonly value: { readonly tag: \"Nothing\" } | { readonly tag: \"Just\"; readonly value: unknown } }"
        ),
        "expected erased scrutinee type for `Just Nothing`:\n{}",
        bundle.typescript
    );
    assert!(
        bundle.typescript.contains(
            "$ssrg_match: { readonly tag: \"Nothing\" } | { readonly tag: \"Just\"; readonly value: unknown }"
        ),
        "expected erased scrutinee type for `Nothing`:\n{}",
        bundle.typescript
    );
    assert!(
        bundle.typescript.contains(
            "$ssrg_match: { readonly tag: \"Nothing\" } | { readonly tag: \"Just\"; readonly value: A }"
        ),
        "declared generic type parameter `A` should stay `A`:\n{}",
        bundle.typescript
    );
    for segment in bundle.typescript.split("$ssrg_match:").skip(1) {
        let param_type = segment.split("):").next().unwrap_or(segment);
        assert!(
            !param_type.contains("Let"),
            "unbound let type parameter leaked into $ssrg_match type:\n{param_type}"
        );
    }
}

#[test]
fn trait_method_calls_erase_an_unfixed_failure_name() {
    let source = r#"fn inGeneric<T> label: T -> Int = match map (\n -> n + 1) (Right 1) {
  Right n -> n
  Left _ -> 0
}

fn keep<E> value: Either<E, Int> -> Either<E, Int> = map (\n -> n + 1) value

pub effect fn main = do {
  println $ show (inGeneric "a")
  println $ match Right 1 >>= (\n -> Right (n + 1)) { Right n -> show n; Left _ -> "left" }
  println $ match keep (Right 1) { Right n -> show n; Left _ -> "left" }
}
"#;
    let typed = type_module("artifact/unfixed-failure/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");

    // Only `keep` declares an `E`.
    for line in bundle
        .typescript
        .lines()
        .filter(|line| line.contains("value: E }"))
    {
        assert!(line.contains("const keep"), "unbound `E` in:\n{line}");
    }
    assert!(
        bundle
            .typescript
            .lines()
            .any(|line| line.contains("const keep") && line.contains("value: E }")),
        "expected `keep` to keep its declared `E`:\n{}",
        bundle.typescript
    );
}

#[test]
fn struct_literal_erases_unbound_type_params_but_keeps_declared_function_params() {
    let source = r#"struct Cell<A> { v: Maybe<A>, n: Int }

pub fn wrap<A> x: A -> Cell<A> = Cell { v: Just x, n: 1 }

pub fn empty_cell<A> u: Unit -> Cell<A> = {
  let c = Cell { v: Nothing, n: 3 }
  c
}

pub effect fn main = do {
  let c = Cell { v: Nothing, n: 1 }
  let d = Cell { v: Just Nothing, n: 2 }
  println (show (c.n + d.n))
}
"#;
    let typed = type_module("artifact/struct-unbound/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");
    let line = |name: &str| {
        bundle
            .typescript
            .lines()
            .find(|line| line.starts_with(&format!("export const {name} ")))
            .unwrap_or_else(|| panic!("missing `{name}`:\n{}", bundle.typescript))
    };

    // A `let` whose type is still open is generic, so its own type parameter is
    // declared where the literal names it.
    for literal in ["\"n\": 1 }", "\"n\": 2 }"] {
        let before = line("main")
            .split(literal)
            .next()
            .expect("the literal is emitted in `main`");
        let declared = before
            .rsplit("= (<Let")
            .next()
            .and_then(|rest| rest.split(",>").next())
            .expect("the `let` declares its type parameter");
        let literal_type = line("main")
            .split(literal)
            .nth(1)
            .and_then(|rest| rest.split("as unknown as ").nth(1))
            .expect("the literal is cast to its struct type");
        assert!(
            literal_type.contains(&format!("Let{declared}>"))
                || literal_type.contains(&format!("Let{declared} }}>")),
            "`Let{declared}` should be the type argument of the literal:\n{literal_type}"
        );
    }
    // Reading a field leaves nothing that decides the type argument.
    for erased in [
        "(c) as unknown)) as Cell<unknown>",
        "(d) as unknown)) as Cell<{ readonly tag: \"Nothing\" } | { readonly tag: \"Just\"; readonly value: unknown }>",
    ] {
        assert!(
            line("main").contains(erased),
            "expected the erased struct type `{erased}`:\n{}",
            line("main")
        );
    }
    assert!(
        line("wrap").contains("as unknown as Cell<A>)"),
        "{}",
        line("wrap")
    );
    assert!(
        line("empty_cell").contains("(c) as unknown)) as Cell<A>"),
        "{}",
        line("empty_cell")
    );
    for name in ["wrap", "empty_cell"] {
        assert!(
            !line(name).contains("Cell<unknown>"),
            "declared generic type parameter `A` should stay `A`:\n{}",
            line(name)
        );
    }
}

#[test]
fn dispatches_user_iterable_comprehension_through_its_dictionary() {
    let source = r#"pub type Bucket =
  | Bucket Int

fn advance limit: Int -> current: Int -> Maybe<(Int, Int)> =
  if current <= limit then Just (current, current + 1) else Nothing

instance Iterable<Bucket, Int> {
  fn iterate values: Bucket -> Iterator<Int> =
    match values { Bucket limit -> unfold (advance limit) 1 }
}

pub fn values bucket: Bucket -> Array<Int> =
  [value | value <- bucket]
"#;
    let typed = type_module("artifact/user-iterable/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");

    assert!(
        bundle
            .typescript
            .contains("_ssrg_iterator_comprehend(__ssrg$instance$Iterable$0[\"iterate\"](bucket)"),
        "{}",
        bundle.typescript
    );
    assert!(
        bundle.typescript.contains("type Iterator as Iterator"),
        "{}",
        bundle.typescript
    );
}
