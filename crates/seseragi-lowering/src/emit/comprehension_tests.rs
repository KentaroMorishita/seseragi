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
