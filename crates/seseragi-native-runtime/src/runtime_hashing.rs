// A seed that is mixed into a finished 32-bit hash cannot separate two values
// with the same hash. While a Map or Set index asks for a hash, the standard
// dictionaries therefore read its seed with the content.
thread_local! {
    static INDEX_SEED: Cell<Option<u64>> = const { Cell::new(None) };
}

// Runs a dictionary's hash for an index. A hash may itself use a Map.
fn native_hash_for_index<T>(seed: u64, run: impl FnOnce() -> T) -> T {
    struct Restore(Option<u64>);
    impl Drop for Restore {
        fn drop(&mut self) {
            INDEX_SEED.with(|active| active.set(self.0));
        }
    }
    let _restore = Restore(INDEX_SEED.with(|active| active.replace(Some(seed))));
    run()
}

// SipHash of the content, with the seed read first.
fn native_seeded_hash(seed: u64, content: impl std::hash::Hash) -> i64 {
    use std::hash::Hasher;
    let mut hasher = std::hash::DefaultHasher::new();
    hasher.write_u64(seed);
    content.hash(&mut hasher);
    hasher.finish() as i32 as i64
}

// The hash of a standard dictionary: `public` outside an index.
fn native_content_hash(content: impl std::hash::Hash, public: impl FnOnce() -> i64) -> i64 {
    match INDEX_SEED.with(Cell::get) {
        Some(seed) => native_seeded_hash(seed, content),
        None => public(),
    }
}

// Public Hash values contain no process-local seed. String/Char fold Unicode
// scalar values with the same wrapping 32-bit FNV steps as the TS runtime.
fn native_hash_scalars(value: impl Iterator<Item = char>) -> i64 {
    let mut state = 0x811c9dc5_u32;
    for scalar in value {
        state = (state ^ scalar as u32).wrapping_mul(0x01000193);
    }
    state as i32 as i64
}

fn native_hash_str(text: &str) -> i64 {
    if text.is_ascii() {
        let mut state = 0x811c9dc5_u32;
        for &byte in text.as_bytes() {
            state = (state ^ u32::from(byte)).wrapping_mul(0x01000193);
        }
        state as i32 as i64
    } else {
        native_hash_scalars(text.chars())
    }
}

// Mixes both 32-bit halves of a hash into the state, one after the other. One
// folded half would make different Ints collide whatever the seed is.
pub fn native_mix_int(state: u32, hash: i64) -> u32 {
    let low = (state ^ hash as u32).wrapping_mul(0x01000193);
    (low ^ (hash >> 32) as u32).wrapping_mul(0x01000193)
}

pub fn native_hash_dictionary(identity: &'static str) -> V {
    cached(identity, || {
        let code: fn(&[V], V) -> V = match identity {
            "std/int::Hash" => |_, value| match value {
                V::Int(value) => {
                    let value = checked_int_value(value);
                    V::Int(native_content_hash(value, || value))
                }
                _ => panic!("Rust ABI: Hash<Int> requires Int"),
            },
            "std/bool::Hash" => |_, value| match value {
                V::Bool(value) => V::Int(native_content_hash(value, || i64::from(value))),
                _ => panic!("Rust ABI: Hash<Bool> requires Bool"),
            },
            "std/char::Hash" => |_, value| match value {
                V::Char(value) => V::Int(native_content_hash(value, || {
                    native_hash_scalars(std::iter::once(value))
                })),
                _ => panic!("Rust ABI: Hash<Char> requires Char"),
            },
            "std/string::Hash" => |_, value| match value {
                V::Text(value) => {
                    let text: &str = value.get();
                    V::Int(native_content_hash(text, || native_hash_str(text)))
                }
                _ => panic!("Rust ABI: Hash<String> requires String"),
            },
            "std/unit::Hash" => |_, value| match value {
                V::Unit => V::Int(0),
                _ => panic!("Rust ABI: Hash<Unit> requires Unit"),
            },
            _ => panic!("Rust ABI: unsupported primitive Hash dictionary"),
        };
        V::dict(vec![("hash", V::fun(vec![], code))])
    })
}

#[cfg(test)]
mod hashing_tests {
    use super::*;

    // Two texts with the same public hash, found by counting up.
    fn colliding() -> (V, V) {
        let mut seen = std::collections::HashMap::new();
        (0_u32..)
            .find_map(|index| {
                let text = format!("{index:x}");
                let hash = native_hash_str(&text);
                let other = seen.insert(hash, text.clone())?;
                Some((V::text(&other), V::text(&text)))
            })
            .unwrap()
    }

    #[test]
    fn an_index_seed_separates_texts_with_the_same_public_hash() {
        clear_dictionaries();
        let dictionary = native_hash_dictionary("std/string::Hash");
        let hash = dictionary.field("hash");
        let (left, right) = colliding();
        let of = |value: &V| {
            let V::Int(hash) = hash.apply(value.clone()) else {
                panic!("Hash result")
            };
            hash
        };
        assert_eq!(of(&left), of(&right));
        for seed in [0, 1, u64::MAX, 1 << 40] {
            native_hash_for_index(seed, || {
                assert_ne!(of(&left), of(&right));
                assert_ne!(of(&left), native_hash_for_index(seed ^ 2, || of(&left)));
                assert_ne!(
                    of(&left),
                    native_hash_for_index(seed ^ 1 << 50, || of(&left))
                );
            });
            // The direct path of a Map and its dictionary agree.
            let map = NativeMap::empty(seed);
            let direct = native_map_hash(&map, &left, &[V::Unit, dictionary.clone()]);
            let wrapped = V::dict(vec![("hash", hash.clone())]);
            assert_eq!(
                direct,
                native_map_hash(&map, &left, &[V::Unit, wrapped.clone()])
            );
        }
        // The seed ends with the index, also after a defect.
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            native_hash_for_index(1, || panic!("defect"))
        }));
        assert!(failed.is_err());
        assert_eq!(INDEX_SEED.with(Cell::get), None);
        assert_eq!(of(&left), of(&right));
        clear_dictionaries();
    }

    #[test]
    fn public_hashes_preserve_safe_ints_sign_and_unicode_scalar_sequences() {
        let int = native_hash_dictionary("std/int::Hash").field("hash");
        for value in [
            -9007199254740991,
            -4294967296,
            -1,
            0,
            1,
            4294967296,
            9007199254740991,
        ] {
            assert!(matches!(int.apply(V::Int(value)), V::Int(actual) if actual == value));
        }
        for (text, expected) in [("", -2128831035), ("a", -468965076), ("雫🙂", -128254984)] {
            assert_eq!(native_hash_scalars(text.chars()), expected);
        }
        let char_hash = native_hash_dictionary("std/char::Hash").field("hash");
        let text_hash = native_hash_dictionary("std/string::Hash").field("hash");
        for code in [0, 0x7f, 0x80, 0xffff, 0x10000, 0x1f642, 0x10ffff] {
            let scalar = char::from_u32(code).unwrap();
            assert_eq!(
                char_hash.apply(V::Char(scalar)).render(),
                text_hash.apply(V::text(&scalar.to_string())).render()
            );
        }
        // The same numbers as `mixHash` of the TS runtime with the seed 0.
        for (hash, expected) in [
            (0, 1253096711),
            (-1, 1874009918),
            (1, 615406048),
            (4294967296, 1236320148),
            (4294967297, 632183631),
            (-4294967296, 3025122041),
            (9007199254740991, 1662194590),
        ] {
            assert_eq!(native_mix_hash(hash, 0), expected, "{hash}");
        }
        drop((int, char_hash, text_hash));
        clear_dictionaries();
        assert_eq!(LIVE.with(Cell::get), 0);
    }
}
