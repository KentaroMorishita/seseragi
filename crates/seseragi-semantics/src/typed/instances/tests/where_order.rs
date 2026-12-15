use crate::{type_module, TypedInstanceImplementation, TypedModule, TypedType};

/// Each method's `where` constraints, written as `Trait<Argument, ...>`.
fn method_constraints(typed: &TypedModule) -> Vec<(String, Vec<String>)> {
    typed
        .instances
        .iter()
        .flat_map(|instance| match &instance.implementation {
            TypedInstanceImplementation::UserDefined { methods } => methods.as_slice(),
            _ => &[],
        })
        .map(|method| {
            let constraints = method
                .scheme
                .constraints
                .iter()
                .map(|constraint| {
                    let arguments = constraint
                        .arguments
                        .iter()
                        .map(|argument| match argument {
                            TypedType::Named { name, .. } => name.clone(),
                            other => format!("{other:?}"),
                        })
                        .collect::<Vec<_>>();
                    format!("{}<{}>", constraint.name, arguments.join(", "))
                })
                .collect();
            (method.name.clone(), constraints)
        })
        .collect()
}

#[test]
fn an_instance_method_takes_its_dictionaries_in_the_trait_order() {
    let typed = type_module(
        "fixture/where-order/main.ssrg",
        "trait Describe<F<_>> {
  fn describe<A> value: F<A> -> String where Show<A>, Eq<A>
}
instance Describe<Array> {
  fn describe<A> value: Array<A> -> String where Eq<A>, Show<A> = \"\"
}
trait Pair<T> {
  fn pair<A, B> tag: T -> left: A -> right: B -> String where Show<A>, Show<B>
}
instance Pair<String> {
  fn pair<X, Y> tag: String -> left: X -> right: Y -> String where Show<Y>, Show<X> = tag
}
trait Rank<T> {
  fn rank<A> tag: T -> left: A -> String where Show<A>, Eq<A>, Ord<A>
}
instance Rank<Int> {
  fn rank<A> tag: Int -> left: A -> String where Ord<A>, Show<A>, Eq<A> = \"\"
}
",
    );

    assert_eq!(
        method_constraints(&typed),
        [
            (
                "describe".to_owned(),
                vec!["Show<A>".to_owned(), "Eq<A>".to_owned()]
            ),
            (
                "pair".to_owned(),
                vec!["Show<X>".to_owned(), "Show<Y>".to_owned()]
            ),
            (
                "rank".to_owned(),
                vec![
                    "Show<A>".to_owned(),
                    "Eq<A>".to_owned(),
                    "Ord<A>".to_owned()
                ]
            ),
        ]
    );
}
