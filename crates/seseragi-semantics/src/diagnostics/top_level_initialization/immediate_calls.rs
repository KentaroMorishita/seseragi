//! The standard functions known to call a function argument before they
//! return. Any other function may keep it for later, so its call is no error
//! here; reading an uninitialized value then stops the program.

pub(super) struct ImmediateCall {
    /// How many arguments the call takes before it runs.
    pub(super) arity: usize,
    /// The position of each function argument, and how many arguments it gets.
    pub(super) functions: &'static [(usize, usize)],
    /// A trait method, which only some instances run at once.
    pub(super) by_instance: bool,
}

pub(super) fn find(identity: &str) -> Option<ImmediateCall> {
    let (arity, functions, by_instance): (_, &'static [(usize, usize)], _) = match identity {
        "std/prelude::Functor::map"
        | "std/prelude::Applicative::apply"
        | "std/prelude::Monad::flatMap"
        | "std/prelude::Traversable::traverse"
        | "map"
        | "apply" => (2, &[(0, 1)], true),
        // The operands of an operator stay in the order of the source.
        ">>=" => (2, &[(1, 1)], true),
        "std/prelude::Reducible::reduce" | "std/prelude::reduce" => (3, &[(1, 2)], true),
        "std/prelude::any" | "std/prelude::all" => (2, &[(0, 1)], true),
        "std/prelude::flip" => (3, &[(0, 2)], false),
        "std/prelude::compose" => (3, &[(0, 1), (1, 1)], false),
        _ => {
            let (module, name) = identity.split_once("::")?;
            let functions: (usize, &'static [(usize, usize)]) = match (module, name) {
                (
                    "std/array" | "std/list",
                    "filter" | "filterMap" | "flatMap" | "find" | "findIndex" | "sortBy"
                    | "groupBy" | "takeWhile" | "dropWhile",
                )
                | ("std/set", "filter" | "map")
                | ("std/map", "mapValues")
                | ("std/either", "mapLeft" | "mapRight" | "traverse")
                | ("std/maybe", "traverse") => (2, &[(0, 1)]),
                ("std/array" | "std/list", "zipWith") | ("std/map", "mergeWith") => (3, &[(0, 2)]),
                ("std/map", "filter") | ("std/non-empty-list", "reduce1") => (2, &[(0, 2)]),
                ("std/array" | "std/list", "reduceRight") | ("std/collection", "reduceUntil") => {
                    (3, &[(1, 2)])
                }
                ("std/map", "upsert") | ("std/regex", "replaceAllWith") => (3, &[(1, 1)]),
                ("std/map", "mapKeysWith") => (3, &[(0, 2), (1, 1)]),
                ("std/either", "bimap" | "fold") => (3, &[(0, 1), (1, 1)]),
                _ => return None,
            };
            (functions.0, functions.1, false)
        }
    };
    Some(ImmediateCall {
        arity,
        functions,
        by_instance,
    })
}

pub(super) fn is_immediate_instance(identity: &str) -> bool {
    matches!(
        identity.split_once("::").map(|(module, _)| module),
        Some(
            "std/array"
                | "std/list"
                | "std/non-empty-list"
                | "std/map"
                | "std/set"
                | "std/range"
                | "std/maybe"
                | "std/either"
                | "std/validation"
        )
    )
}
