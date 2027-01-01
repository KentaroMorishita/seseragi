use std::borrow::Cow;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct CanonicalInstanceHeadKey {
    trait_identity: String,
    argument_identities: Vec<String>,
}

pub(crate) fn canonical_instance_head_key(
    trait_identity: &str,
    argument_identities: &[String],
) -> CanonicalInstanceHeadKey {
    CanonicalInstanceHeadKey {
        trait_identity: canonical_trait_identity(trait_identity).into_owned(),
        argument_identities: argument_identities
            .iter()
            .map(|identity| without_open_arguments(identity).into_owned())
            .collect(),
    }
}

pub(crate) fn canonical_trait_identity(identity: &str) -> Cow<'_, str> {
    if !identity.contains("::") && crate::prelude::trait_by_name(identity).is_some() {
        Cow::Owned(format!("std/prelude::{identity}"))
    } else {
        Cow::Borrowed(identity)
    }
}

/// Whether two instances have equal `canonical_instance_head_key`s. A module
/// compares its heads with those of every module before it, so this builds no
/// key.
pub(crate) fn same_instance_head(
    (left_trait, left_arguments): (&str, &[String]),
    (right_trait, right_arguments): (&str, &[String]),
) -> bool {
    same_trait_identity(left_trait, right_trait)
        && left_arguments.len() == right_arguments.len()
        && left_arguments
            .iter()
            .zip(right_arguments)
            .all(|(left, right)| {
                left == right || without_open_arguments(left) == without_open_arguments(right)
            })
}

/// Whether two identities have equal `canonical_trait_identity`s. Different
/// ones do only when one is the bare name of a Prelude trait.
pub(crate) fn same_trait_identity(left: &str, right: &str) -> bool {
    let bare = |name: &str, identity: &str| {
        identity.strip_prefix("std/prelude::") == Some(name)
            && crate::prelude::trait_by_name(name).is_some()
    };
    left == right || bare(left, right) || bare(right, left)
}

/// `Either<E,_>` and `Either<E>` name the same constructor, so they are the
/// same instance head. Only the comparison key drops the holes; the identity
/// that artifacts carry keeps the spelling of the source.
fn without_open_arguments(identity: &str) -> Cow<'_, str> {
    if !identity.contains('_') {
        return Cow::Borrowed(identity);
    }
    let mut identity = identity.to_owned();
    while identity.contains(",_>") {
        identity = identity.replace(",_>", ">");
    }
    Cow::Owned(identity.replace("<_>", ""))
}

pub(crate) fn canonical_instance_identity(trait_name: &str, type_identity: &str) -> String {
    canonical_instance_head_identity(trait_name, &[type_identity.to_owned()])
}

pub(crate) fn canonical_instance_head_identity(
    trait_identity: &str,
    arguments: &[String],
) -> String {
    format!("{trait_identity}<{}>", arguments.join(","))
}

/// Whether `identity` is the `canonical_instance_head_identity` of the rest.
pub(crate) fn is_instance_head_identity(
    identity: &str,
    trait_identity: &str,
    arguments: &[String],
) -> bool {
    let Some(mut rest) = identity
        .strip_prefix(trait_identity)
        .and_then(|rest| rest.strip_prefix('<'))
        .and_then(|rest| rest.strip_suffix('>'))
    else {
        return false;
    };
    for (index, argument) in arguments.iter().enumerate() {
        if index > 0 {
            let Some(next) = rest.strip_prefix(',') else {
                return false;
            };
            rest = next;
        }
        let Some(next) = rest.strip_prefix(argument.as_str()) else {
            return false;
        };
        rest = next;
    }
    rest.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_identity_is_recognized_as_it_is_written() {
        let all = [vec![], vec!["A"], vec!["A", "B"], vec!["A<B>"], vec!["A,B"]]
            .map(|arguments| arguments.into_iter().map(str::to_owned).collect::<Vec<_>>());
        for written in &all {
            for asked in &all {
                for name in ["Show", "app::Show", "Sho"] {
                    let identity = canonical_instance_head_identity("Show", written);
                    assert_eq!(
                        is_instance_head_identity(&identity, name, asked),
                        identity == canonical_instance_head_identity(name, asked),
                        "{identity} {name} {asked:?}"
                    );
                }
            }
        }
        assert!(!is_instance_head_identity("Show<", "Show", &[]));
    }

    #[test]
    fn heads_compare_as_their_canonical_keys_do() {
        let traits = [
            "Show",
            "std/prelude::Show",
            "app::Show",
            "Shape",
            "std/prelude::Shape",
        ];
        let arguments = [
            "app::Box",
            "app::Box<_>",
            "app::Box<Int>",
            "Either<E>",
            "Either<E,_>",
            "Either<_,_>",
            "Either",
            "app::My_Box",
            "app::My_Box<app::In<_>>",
            "app::My_Box<app::In>",
        ]
        .map(str::to_owned);
        let heads = || {
            traits.iter().flat_map(|name| {
                (0..arguments.len())
                    .flat_map(|start| [start..start, start..start + 1])
                    .map(|range| (*name, &arguments[range]))
            })
        };
        for left in heads() {
            for right in heads() {
                assert_eq!(
                    same_instance_head(left, right),
                    canonical_instance_head_key(left.0, left.1)
                        == canonical_instance_head_key(right.0, right.1),
                    "{left:?} {right:?}"
                );
            }
        }
    }
}
