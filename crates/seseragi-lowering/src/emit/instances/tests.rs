use super::render_typescript_instances;
use crate::{emit_typescript_module, lower_core_module_to_typescript_ir, lower_typed_module};
use seseragi_semantics::type_module;

#[test]
fn emits_source_like_show_dictionaries_from_resolved_render_plans() {
    let source = "\
pub type Detail deriving Show =
  | Detail String

pub type AppError deriving Show =
  | Wrapped Detail
  | EndOfInput
";
    let typed = type_module("artifact/derived-show/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let mut typescript =
        lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let show_import = typescript
        .type_imports
        .iter_mut()
        .find(|import| import.feature == "core.show.dictionary")
        .unwrap();
    show_import.local = "ResolvedShow".to_owned();

    let mut output = String::new();
    render_typescript_instances(
        &mut output,
        &typescript.instances,
        &typescript.type_imports,
        &typescript.structs,
        &typescript.adts,
    )
    .expect("valid test lowering input");

    assert_eq!(output.lines().count(), typescript.instances.len());
    assert_eq!(
        output,
        "\
export const __ssrg$instance$Show$0: ResolvedShow<Detail> = _ssrg_show_boundedShow((value: Detail, payload): string => { switch (value.tag) { case \"Detail\": return \"Detail\" + \" \" + payload(_ssrg_show_stringShow, value.value); } }, (value: Detail): boolean => value.tag === \"Detail\");
export const __ssrg$instance$Show$1: ResolvedShow<AppError> = _ssrg_show_boundedShow((value: AppError, payload): string => { switch (value.tag) { case \"Wrapped\": return \"Wrapped\" + \" \" + payload(__ssrg$instance$Show$0, value.value); case \"EndOfInput\": return \"EndOfInput\"; } }, (value: AppError): boolean => value.tag === \"Wrapped\");
"
    );
}

#[test]
fn emits_recursive_dictionary_references_inside_lazy_show_bodies() {
    let source = "\
pub type Chain deriving Show =
  | End
  | Link Chain
";
    let typed = type_module("artifact/recursive-show/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");

    let mut output = String::new();
    render_typescript_instances(
        &mut output,
        &typescript.instances,
        &typescript.type_imports,
        &typescript.structs,
        &typescript.adts,
    )
    .expect("valid test lowering input");

    assert!(output.contains(
        "case \"Link\": return \"Link\" + \" \" + payload(__ssrg$instance$Show$0, value.value);"
    ));
    assert_eq!(output.lines().count(), 1);
}

#[test]
fn emits_generic_adt_struct_and_newtype_show_debug_factories() {
    let source = "\
pub type Box<A> deriving Show, Debug =
  | Box Array<A>

pub struct Profile<A> deriving Show, Debug {
  name: String,
  value: A,
}

pub newtype UserId deriving Show, Debug = Int
";
    let typed = type_module("artifact/derived-display/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");

    assert!(bundle
        .typescript
        .contains("export const __ssrg$instance$Show$0 = <A,>(__ssrg$evidence$0:"));
    assert!(
        bundle
            .typescript
            .contains("payload((_ssrg_show_arrayShow<A>(__ssrg$evidence$0)), value.value)"),
        "{}",
        bundle.typescript
    );
    assert!(bundle
        .typescript
        .contains("payload((_ssrg_debug_arrayDebug<A>(__ssrg$evidence$0)), value.value)"));
    assert!(bundle
        .typescript
        .contains("\"Profile { \" + \"name: \" + _ssrg_show_stringShow.show(value[\"name\"])"));
    assert!(bundle.typescript.contains(
        "case \"UserId\": return \"UserId\" + \" \" + payload(_ssrg_show_intShow, value.value);"
    ));
    assert!(bundle
        .typescript
        .contains("type Debug as _ssrg_debug_Debug"));
}

#[test]
fn emits_struct_newtype_and_recursive_adt_json_factories() {
    let source = "\
pub struct Profile<A> deriving JsonEncode, JsonDecode {
  name: String,
  value: A,
}

pub newtype UserId deriving JsonEncode, JsonDecode = Int

pub type Tree<A> deriving JsonEncode, JsonDecode =
  | Leaf A
  | Branch (Tree<A>, Tree<A>)
";
    let typed = type_module("artifact/derived-json/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");

    assert!(bundle.typescript.contains(
        "_ssrg_json_derivedstruct_encode<Profile<A>>([\"name\", \"value\"], [() => (_ssrg_string_json_encode), () => ((__ssrg$evidence$0))])"
    ));
    assert!(bundle.typescript.contains(
        "_ssrg_json_derivedstruct_decode<Profile<A>>([\"name\", \"value\"], [() => (_ssrg_string_json_decode), () => ((__ssrg$evidence$0))])"
    ));
    assert!(bundle
        .typescript
        .contains("_ssrg_json_derivednewtype_encode<UserId>(() => (_ssrg_int_json_encode))"));
    assert!(bundle.typescript.contains(
        "_ssrg_json_derivednewtype_decode<UserId>(\"UserId\", () => (_ssrg_int_json_decode))"
    ));
    assert!(bundle.typescript.contains(
        "[\"Branch\", () => ((_ssrg_tuple_json_encode<readonly [Tree<A>, Tree<A>]>(__ssrg$instance$JsonEncode$4<A>(__ssrg$evidence$0), __ssrg$instance$JsonEncode$4<A>(__ssrg$evidence$0))))]"
    ));
    assert!(bundle.typescript.contains(
        "[\"Branch\", () => ((_ssrg_tuple_json_decode<readonly [Tree<A>, Tree<A>]>(__ssrg$instance$JsonDecode$5<A>(__ssrg$evidence$0), __ssrg$instance$JsonDecode$5<A>(__ssrg$evidence$0))))]"
    ));
}

#[test]
fn emits_nothing_without_selected_instances_or_show_import() {
    let mut output = String::new();

    render_typescript_instances(&mut output, &[], &[], &[], &[])
        .expect("valid test lowering input");

    assert!(output.is_empty());
}

#[test]
fn emits_runtime_imports_and_keeps_dictionary_exports_out_of_source_exports() {
    let source = "pub type AppError deriving Show =\n  | UnknownHand String\n";
    let typed = type_module("artifact/emitted-show/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");

    assert!(bundle
        .typescript
        .contains("boundedShow as _ssrg_show_boundedShow"));
    assert!(bundle
        .typescript
        .contains("stringShow as _ssrg_show_stringShow"));
    assert!(bundle.typescript.contains("type Show as _ssrg_show_Show"));
    assert!(bundle
        .typescript
        .contains("export const __ssrg$instance$Show$0: _ssrg_show_Show<AppError>"));
    assert_eq!(bundle.metadata.exports, vec!["UnknownHand"]);
    assert_eq!(bundle.metadata.instances.len(), 1);
    assert_eq!(
        bundle.metadata.instances[0].dictionary_export,
        "__ssrg$instance$Show$0"
    );
}

#[test]
fn emits_user_defined_dictionary_without_show_runtime_support() {
    let source = "\
pub type Badge = | Active
pub trait Render<A> { fn render value: A -> String }
instance Render<Badge> { fn render value: Badge -> String = \"active\" }
";
    let typed = type_module("artifact/user-instance/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");

    assert!(!typescript
        .runtime_requirements
        .iter()
        .any(|requirement| requirement.starts_with("core.show")));
    assert!(typescript.type_imports.is_empty());
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");
    assert!(bundle.typescript.contains(
        "export const __ssrg$instance$Render$0 = { \"render\": (value: Badge) => \"active\" } as const;"
    ));
}

#[test]
fn preserves_eq_in_standard_ord_dictionary_types_and_generic_evidence() {
    let source = r#"
pub type Key = | Key Int
instance Eq<Key> { fn eq left: Key -> right: Key -> Bool = True }
instance Ord<Key> { fn compare left: Key -> right: Key -> Ordering = Equal }
pub fn same<A> left: A -> right: A -> Bool where Ord<A> = left == right
"#;
    let core = lower_typed_module(type_module("artifact/ord-parent/main.ssrg", source))
        .expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");
    assert!(
        bundle.typescript.contains(
            "__ssrg$instance$Ord$1 = (__ssrg$evidence$0: import(\"@seseragi/runtime/equality\").Eq<Key>) => ({ ...__ssrg$evidence$0,"
        ),
        "{}",
        bundle.typescript
    );
    assert!(
        bundle.typescript.contains(
            "__ssrg$evidence$0: import(\"@seseragi/runtime/equality\").Ord<A> & import(\"@seseragi/runtime/equality\").Eq<A>"
        ),
        "{}",
        bundle.typescript
    );
}

#[test]
fn keeps_shadowed_eq_and_ord_evidence_separate_from_standard_dictionary_types() {
    let source = r#"
pub trait Eq<A> { fn eq left: A -> right: A -> Bool }
pub trait Ord<A> where Eq<A> { fn compare left: A -> right: A -> Ordering }
pub type Key = | Key Int
instance Eq<Key> { fn eq left: Key -> right: Key -> Bool = True }
instance Ord<Key> { fn compare left: Key -> right: Key -> Ordering = Equal }
pub fn same<A> left: A -> right: A -> Bool where Ord<A> = eq left right
"#;
    let core = lower_typed_module(type_module("artifact/custom-ord/main.ssrg", source))
        .expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");
    assert!(
        bundle.typescript.contains(
            "__ssrg$instance$Ord$1 = (__ssrg$evidence$0: Readonly<Record<string, (...args: any[]) => any>>) => ({ ...__ssrg$evidence$0,"
        ),
        "{}",
        bundle.typescript
    );
    assert!(!bundle
        .typescript
        .contains("import(\"@seseragi/runtime/equality\").Eq"));
    assert!(!bundle
        .typescript
        .contains("import(\"@seseragi/runtime/equality\").Ord"));
}

#[test]
fn dispatches_a_trait_method_call_through_selected_local_evidence() {
    let source = "\
pub type Badge = | Active
pub trait Render<A> { fn render value: A -> String }
instance Render<Badge> { fn render value: Badge -> String = \"active\" }
pub fn label value: Badge -> String = render value
";
    let typed = type_module("artifact/trait-dispatch/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");

    assert!(bundle.typescript.contains(
        "export const label = (value: Badge) => ((__ssrg$instance$Render$0[\"render\"](value)) as string)"
    ));
}

#[test]
fn invokes_an_unconstrained_generic_instance_dictionary_factory() {
    let source = "\
pub trait Tag<A> { fn tag value: A -> String }
instance<T> Tag<Maybe<T>> { fn tag value: Maybe<T> -> String = \"maybe\" }
pub fn label value: Maybe<Int> -> String = tag value
";
    let typed = type_module("artifact/generic-instance-dispatch/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");

    assert!(bundle.typescript.contains(
        "export const __ssrg$instance$Tag$0 = <T,>() => ({ \"tag\": (value: { readonly tag: \"Nothing\" } | { readonly tag: \"Just\"; readonly value: T }) => \"maybe\" }) as const;"
    ), "{}", bundle.typescript);
    assert!(bundle.typescript.contains(
        "export const label = (value: { readonly tag: \"Nothing\" } | { readonly tag: \"Just\"; readonly value: number }) => ((__ssrg$instance$Tag$0<number>()[\"tag\"](value)) as string)"
    ), "{}", bundle.typescript);
}

#[test]
fn passes_required_local_evidence_to_a_constrained_dictionary_factory() {
    let source = "\
pub type Badge = | Active
pub trait Ready<A> { fn ready value: A -> String }
pub trait Render<A> { fn render value: A -> String }
instance Ready<Badge> { fn ready value: Badge -> String = \"active\" }
instance<T> Render<Maybe<T>> where Ready<T> {
  fn render value: Maybe<T> -> String = \"ready\"
}
pub fn label value: Maybe<Badge> -> String = render value
";
    let typed = type_module("artifact/constrained-instance-dispatch/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");

    assert!(
        bundle.typescript.contains(
            "export const __ssrg$instance$Render$1 = <T,>(__ssrg$evidence$0: Readonly<Record<string, (...args: any[]) => any>>) =>"
        ),
        "{}",
        bundle.typescript
    );
    assert!(
        bundle.typescript.contains(
            "__ssrg$instance$Render$1<Badge>(__ssrg$instance$Ready$0)[\"render\"](value)"
        ),
        "{}",
        bundle.typescript
    );
}

#[test]
fn omits_empty_type_application_when_a_concrete_dictionary_needs_evidence() {
    let source = "\
pub type Badge = | Active
pub trait Ready<A> { fn ready value: A -> String }
pub trait Render<A> { fn render value: A -> String }
instance Ready<Badge> { fn ready value: Badge -> String = \"active\" }
instance Render<Badge> where Ready<Badge> {
  fn render value: Badge -> String = \"ready\"
}
pub fn label value: Badge -> String = render value
";
    let typed = type_module("artifact/concrete-constrained-dispatch/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");

    assert!(
        bundle
            .typescript
            .contains("__ssrg$instance$Render$1(__ssrg$instance$Ready$0)[\"render\"](value)"),
        "{}",
        bundle.typescript
    );
    assert!(!bundle.typescript.contains("__ssrg$instance$Render$1<>("));
}

#[test]
fn dispatches_an_instance_method_through_its_scoped_evidence() {
    let source = "\
pub type Badge = | Active
pub trait Ready<A> { fn ready value: A -> String }
pub trait Inspect<A> { fn inspect value: A -> String }
instance Ready<Badge> { fn ready value: Badge -> String = \"active\" }
instance<T> Inspect<Maybe<T>> where Ready<T> {
  fn inspect _evidence0: Maybe<T> -> String =
    match _evidence0 {
      Nothing -> \"empty\"
      Just item -> ready item
    }
}
pub fn label value: Maybe<Badge> -> String = inspect value
";
    let typed = type_module("artifact/scoped-instance-evidence/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");

    assert!(
        bundle
            .typescript
            .contains("__ssrg$evidence$0[\"ready\"](item)"),
        "{}",
        bundle.typescript
    );
    assert!(
        bundle
            .typescript
            .contains("<T,>(__ssrg$evidence$0: Readonly<Record<string, (...args: any[]) => any>>) => ({ \"inspect\": (_evidence0:"),
        "{}",
        bundle.typescript
    );
    assert!(
        bundle.typescript.contains(
            "__ssrg$instance$Inspect$1<Badge>(__ssrg$instance$Ready$0)[\"inspect\"](value)"
        ),
        "{}",
        bundle.typescript
    );
}

#[test]
fn passes_method_constraint_evidence_after_the_method_arguments() {
    let source = "\
pub type Badge = | Active
pub trait Labeled<A> { fn label value: A -> String }
pub trait Render<A> {
  fn render value: A -> String where Labeled<A>
}
instance Labeled<Badge> { fn label value: Badge -> String = \"active\" }
instance Render<Badge> {
  fn render value: Badge -> String where Labeled<Badge> = label value
}
pub fn status value: Badge -> String = render value
";
    let typed = type_module("artifact/method-constraint-dispatch/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");

    assert!(
        bundle.typescript.contains(
            "\"render\": (value: Badge) => (__ssrg$evidence$0: Readonly<Record<string, (...args: any[]) => any>>) => ((__ssrg$evidence$0[\"label\"](value)) as string)"
        ),
        "{}",
        bundle.typescript
    );
    assert!(
        bundle
            .typescript
            .contains("__ssrg$instance$Render$1[\"render\"](value)(__ssrg$instance$Labeled$0)"),
        "{}",
        bundle.typescript
    );
}

#[test]
fn keeps_instance_and_method_evidence_parameter_indexes_distinct() {
    let source = "\
pub type Badge = | Active
pub trait Ready<A> { fn ready value: A -> String }
pub trait Labeled<A> { fn label value: A -> String }
pub trait Render<A> {
  fn render value: A -> String where Labeled<A>
}
instance Ready<Badge> { fn ready value: Badge -> String = \"ready\" }
instance Labeled<Maybe<Badge>> { fn label value: Maybe<Badge> -> String = \"active\" }
instance<T> Render<Maybe<T>> where Ready<T> {
  fn render value: Maybe<T> -> String where Labeled<Maybe<T>> = label value
}
pub fn status value: Maybe<Badge> -> String = render value
";
    let typed = type_module("artifact/method-constraint-offset/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");

    assert!(
        bundle.typescript.contains(
            "<T,>(__ssrg$evidence$0: Readonly<Record<string, (...args: any[]) => any>>) => ({ \"render\": (value: { readonly tag: \"Nothing\" } | { readonly tag: \"Just\"; readonly value: T }) => (__ssrg$evidence$1: Readonly<Record<string, (...args: any[]) => any>>) =>"
        ),
        "{}",
        bundle.typescript
    );
    assert!(
        bundle
            .typescript
            .contains("__ssrg$evidence$1[\"label\"](value)"),
        "{}",
        bundle.typescript
    );
    assert!(
        bundle.typescript.contains(
            "__ssrg$instance$Render$2<Badge>(__ssrg$instance$Ready$0)[\"render\"](value)(__ssrg$instance$Labeled$1)"
        ),
        "{}",
        bundle.typescript
    );
}

#[test]
fn emits_applicative_dictionaries_with_inherited_functor_evidence() {
    let source = "\
pub trait Functor<F<_>> {
  fn map<A, B> f: (A -> B) -> value: F<A> -> F<B>
}

instance Functor<Maybe> {
  fn map<A, B> f: (A -> B) -> value: Maybe<A> -> Maybe<B> =
    match value {
      Nothing -> Nothing
      Just item -> Just $ f item
    }
}
pub trait Applicative<F<_>>
where Functor<F> {
  fn pure<A> value: A -> F<A>
  fn apply<A, B> wrapped: F<A -> B> -> value: F<A> -> F<B>
}
instance Applicative<Maybe> {
  fn pure<A> value: A -> Maybe<A> = Just value
  fn apply<A, B> wrapped: Maybe<A -> B> -> value: Maybe<A> -> Maybe<B> =
    match (wrapped, value) {
      (Just function, Just item) -> Just $ function item
      _ -> Nothing
    }
}
fn mapped<F<_>, A, B>
  f: (A -> B) -> value: F<A> -> F<B>
where Applicative<F> =
  map f value
fn ap<F<_>, A, B>
  wrapped: F<A -> B> -> value: F<A> -> F<B>
where Applicative<F> =
  apply wrapped value
fn lifted<F<_>, A>
  value: A -> F<A>
where Applicative<F> =
  pure value
fn increment value: Int -> Int = value + 1
pub let answer: Maybe<Int> =
  Just 40
  |> mapped increment
  |> ap (lifted increment)
";
    let typed = type_module("artifact/applicative-supertrait/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");
    assert!(
        bundle.typescript.contains(
            "(__ssrg$evidence$0: Readonly<Record<string, (...args: any[]) => any>>) => ({ ...__ssrg$evidence$0, \"pure\""
        ),
        "{}",
        bundle.typescript
    );
    assert!(
        bundle
            .typescript
            .contains("__ssrg$evidence$0[\"map\"](f)(value)"),
        "{}",
        bundle.typescript
    );
    assert!(
        bundle.typescript.contains(
            "mapped(increment)(_ssrg_maybe_Just(40))(__ssrg$instance$Applicative$1(__ssrg$instance$Functor$0))"
        ),
        "{}",
        bundle.typescript
    );
    assert!(
        bundle.typescript.contains(
            "lifted(increment)(__ssrg$instance$Applicative$1(__ssrg$instance$Functor$0))"
        ),
        "{}",
        bundle.typescript
    );
}

#[test]
fn emits_monad_dictionaries_with_transitive_supertrait_evidence() {
    let source =
        include_str!("../../../../../examples/spec/artifacts/schema-1/monad-maybe/main.ssrg");
    let typed = type_module("artifact/monad-supertrait/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");
    assert!(
        bundle.typescript.contains(
            "(__ssrg$evidence$0: Readonly<Record<string, (...args: any[]) => any>>) => ({ ...__ssrg$evidence$0, \"flatMap\""
        ),
        "{}",
        bundle.typescript
    );
    assert!(
        bundle
            .typescript
            .contains("__ssrg$evidence$0[\"pure\"](value)"),
        "{}",
        bundle.typescript
    );
    assert!(
        bundle
            .typescript
            .contains("__ssrg$evidence$0[\"flatMap\"](f)"),
        "{}",
        bundle.typescript
    );
    assert!(
        bundle.typescript.contains(
            "__ssrg$instance$Monad$2(__ssrg$instance$Applicative$1(__ssrg$instance$Functor$0))"
        ),
        "{}",
        bundle.typescript
    );
}

#[test]
fn declares_each_instance_method_type_parameter_where_its_arguments_arrive() {
    let source = "\
pub trait Rank<T> {
  fn order<A, B> tag: T -> left: A -> extra: B -> String where Eq<A>
  fn first<A> left: A -> tag: T -> String where Eq<A>
}
instance Rank<Int> {
  fn order<A, B> tag: Int -> left: A -> extra: B -> String where Eq<A> = \"\"
  fn first<A> left: A -> tag: Int -> String where Eq<A> = \"\"
}
";
    let typed = type_module("artifact/late-type-parameters/main.ssrg", source);
    let core = lower_typed_module(typed).expect("valid test lowering input");
    let typescript = lower_core_module_to_typescript_ir(core).expect("valid test lowering input");
    let bundle = emit_typescript_module(typescript, source).expect("valid test lowering input");

    assert!(
        bundle.typescript.contains(
            "\"order\": (tag: number) => <A,>(left: A) => <B,>(extra: B) => (__ssrg$evidence$0:"
        ),
        "{}",
        bundle.typescript
    );
    // A type parameter that the first argument names stays on that stage.
    assert!(
        bundle
            .typescript
            .contains("\"first\": <A,>(left: A) => (tag: number) => (__ssrg$evidence$0:"),
        "{}",
        bundle.typescript
    );
}
