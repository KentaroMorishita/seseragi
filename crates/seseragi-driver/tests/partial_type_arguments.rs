use seseragi_driver::{compile_module, CompileInput};

const DECLARATIONS: &str = "newtype Lift<F<_>, A> = F<A>
struct Both<F<_>, A> { wrapped: F<A>, plain: A }
fn get value: Lift<Either<String, _>, Int> -> Int = match value {
  Lift inner -> match inner {
    Right n -> n
    Left _ -> 0
  }
}
fn same<A> value: A -> A = value
";

/// The code, the message key and every detail of each diagnostic.
fn diagnostics(source: &str) -> Vec<(String, String, String)> {
    match compile_module(CompileInput::new("partial.ssrg", "fixture/partial", source)) {
        Ok(_) => Vec::new(),
        Err(error) => error
            .diagnostics
            .iter()
            .map(|diagnostic| {
                (
                    diagnostic.code.clone(),
                    diagnostic.message_key.clone(),
                    format!("{diagnostic:?}"),
                )
            })
            .collect(),
    }
}

#[test]
fn a_trailing_hole_names_the_same_type_as_leaving_the_argument_out() {
    for constructor in ["Either<String, _>", "Either<String>"] {
        let lift = format!("Lift<{constructor}, Int>");
        for body in [
            format!("fn use value: {lift} -> Int = get value"),
            format!("fn use value: {lift} -> Array<Int> = map get [value, value]"),
            format!("fn use value: {lift} -> Maybe<Int> = map get (Just value)"),
            format!("fn use value: {lift} -> Int = get (same value)"),
            format!("fn use value: ({lift}, Int) -> Int = match value {{ (first, _) -> get first }}"),
            "fn use n: Int -> Int = get (Lift (Right n))".to_owned(),
            "fn use n: Int -> Int = get (same (Lift (Right n)))".to_owned(),
            format!("alias Named = {lift}\nfn use value: Named -> Array<Named> = [value, Lift (Right 1)]"),
            format!("fn use value: Both<{constructor}, Int> -> Array<Int> = map (\\item -> item.plain) [value]"),
        ] {
            let source = format!("{DECLARATIONS}{body}\n");
            assert_eq!(diagnostics(&source), [], "{body}");
        }
    }
}

#[test]
fn the_written_arguments_still_have_to_match() {
    for body in [
        "fn use value: Lift<Either<Int, _>, Int> -> Int = get value",
        "fn use value: Lift<Either<String, _>, String> -> Int = get value",
        "fn use value: Lift<Maybe<_>, Int> -> Int = get value",
        "fn use value: Lift<Maybe, Int> -> Int = get value",
    ] {
        let found = diagnostics(&format!("{DECLARATIONS}{body}\n"));
        assert_eq!(found.len(), 1, "{body}: {found:?}");
    }
}

#[test]
fn a_type_with_the_wrong_number_of_arguments_is_reported_once() {
    for source in [
        "pub struct S { x: Maybe<Either<Int>>, y: Int }\npub fn make u: Unit -> S = S { x: Nothing, y: 1 }\n",
        "fn f value: Array<Maybe<Int, Int>> -> Int = 1\npub fn use u: Unit -> Int = f []\n",
        "fn f value: Maybe<_> -> Int = 1\npub fn use u: Unit -> Int = f (Just 1)\n",
    ] {
        let found = diagnostics(source);
        assert_eq!(found.len(), 1, "{source}: {found:?}");
        assert!(found[0].0.starts_with("SES-T06"), "{found:?}");
    }
}

#[test]
fn an_alias_with_a_hole_in_a_value_type_is_reported_once() {
    for source in [
        "alias Text<A> = Either<String, A>\nfn f value: Text<_> -> Int = 1\npub fn use u: Unit -> Int = f (Right 1)\n",
        "alias Constant<A> = Int\nfn f value: Constant<_> -> String = \"ok\"\n",
        "alias Constant<A> = Int\nalias Number = Constant<_>\nfn f value: Number -> String = \"ok\"\n",
    ] {
        let found = diagnostics(source);
        assert_eq!(found.len(), 1, "{source}: {found:?}");
        assert_eq!(found[0].0, "SES-T0601", "{source}: {found:?}");
    }
}
