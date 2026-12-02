const NATIVE_GRAPHEME_CR: u32 = 1;
const NATIVE_GRAPHEME_LF: u32 = 2;
const NATIVE_GRAPHEME_CONTROL: u32 = 3;
const NATIVE_GRAPHEME_EXTEND: u32 = 4;
const NATIVE_GRAPHEME_ZWJ: u32 = 5;
const NATIVE_GRAPHEME_RI: u32 = 6;
const NATIVE_GRAPHEME_PREPEND: u32 = 7;
const NATIVE_GRAPHEME_SPACING_MARK: u32 = 8;
const NATIVE_GRAPHEME_L: u32 = 9;
const NATIVE_GRAPHEME_V: u32 = 10;
const NATIVE_GRAPHEME_T: u32 = 11;
const NATIVE_GRAPHEME_LV: u32 = 12;
const NATIVE_GRAPHEME_LVT: u32 = 13;

#[inline]
fn native_grapheme_ascii_class(byte: u8) -> u32 {
    match byte {
        b'\r' => NATIVE_GRAPHEME_CR,
        b'\n' => NATIVE_GRAPHEME_LF,
        0x00..=0x1f | 0x7f => NATIVE_GRAPHEME_CONTROL,
        _ => 0,
    }
}

#[inline]
fn native_grapheme_classify(scalar: char) -> (u32, u32, bool) {
    use native_unicode_data::{EXTENDED_PICTOGRAPHIC, GRAPHEME_BREAK, INDIC_CONJUNCT_BREAK};

    let point = u32::from(scalar);
    if point < 0x80 {
        return (native_grapheme_ascii_class(point as u8), 0, false);
    }
    let current = native_unicode_range(GRAPHEME_BREAK, scalar, 0);
    let conjunct = if (0x0300..=0xe01ef).contains(&point) {
        native_unicode_range(INDIC_CONJUNCT_BREAK, scalar, 0)
    } else {
        0
    };
    let pictographic = if (0x00a9..=0x1fffd).contains(&point) {
        native_unicode_range(EXTENDED_PICTOGRAPHIC, scalar, 0) != 0
    } else {
        false
    };
    (current, conjunct, pictographic)
}

#[inline]
fn native_grapheme_step(
    previous: &mut u32,
    regional_odd: &mut bool,
    emoji: &mut u8,
    indic: &mut u8,
    scalar: char,
) -> bool {
    let point = u32::from(scalar);
    if *previous == 0 && (0x20..0x7f).contains(&point) {
        *regional_odd = false;
        *emoji = 0;
        *indic = 0;
        return false;
    }

    let (current, conjunct, pictographic) = native_grapheme_classify(scalar);
    let prev = *previous;
    let joined = if prev == NATIVE_GRAPHEME_CR && current == NATIVE_GRAPHEME_LF {
        true
    } else if matches!(
        prev,
        NATIVE_GRAPHEME_CR | NATIVE_GRAPHEME_LF | NATIVE_GRAPHEME_CONTROL
    ) || matches!(
        current,
        NATIVE_GRAPHEME_CR | NATIVE_GRAPHEME_LF | NATIVE_GRAPHEME_CONTROL
    ) {
        false
    } else {
        matches!(
            (prev, current),
            (
                NATIVE_GRAPHEME_L,
                NATIVE_GRAPHEME_L | NATIVE_GRAPHEME_V | NATIVE_GRAPHEME_LV | NATIVE_GRAPHEME_LVT
            ) | (
                NATIVE_GRAPHEME_LV | NATIVE_GRAPHEME_V,
                NATIVE_GRAPHEME_V | NATIVE_GRAPHEME_T
            ) | (NATIVE_GRAPHEME_LVT | NATIVE_GRAPHEME_T, NATIVE_GRAPHEME_T)
                | (
                    _,
                    NATIVE_GRAPHEME_EXTEND | NATIVE_GRAPHEME_ZWJ | NATIVE_GRAPHEME_SPACING_MARK
                )
                | (NATIVE_GRAPHEME_PREPEND, _)
        ) || (conjunct == 1 && *indic == 2)
            || (pictographic && *emoji == 2)
            || (prev == NATIVE_GRAPHEME_RI && current == NATIVE_GRAPHEME_RI && *regional_odd)
    };

    *regional_odd = current == NATIVE_GRAPHEME_RI && !*regional_odd;
    *emoji = if pictographic || (current == NATIVE_GRAPHEME_EXTEND && *emoji == 1) {
        1
    } else if current == NATIVE_GRAPHEME_ZWJ && *emoji == 1 {
        2
    } else {
        0
    };
    *indic = if conjunct == 1 {
        1
    } else if conjunct == 3 && *indic != 0 {
        2
    } else if conjunct == 2 {
        *indic
    } else {
        0
    };
    *previous = current;
    joined
}

fn native_grapheme_for_each_boundary(text: &str, mut visit: impl FnMut(usize) -> bool) {
    if !visit(0) || text.is_empty() {
        return;
    }
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && bytes[i] < 0x80 {
        if i != 0 && !(bytes[i] == b'\n' && bytes[i - 1] == b'\r') && !visit(i) {
            return;
        }
        i += 1;
    }
    if i == bytes.len() {
        let _ = visit(bytes.len());
        return;
    }

    let mut previous = if i == 0 {
        u32::MAX
    } else {
        native_grapheme_ascii_class(bytes[i - 1])
    };
    let (mut regional_odd, mut emoji, mut indic) = (false, 0u8, 0u8);
    for (offset, scalar) in text[i..].char_indices() {
        let byte = i + offset;
        let joined = native_grapheme_step(
            &mut previous,
            &mut regional_odd,
            &mut emoji,
            &mut indic,
            scalar,
        );
        if byte != 0 && !joined && !visit(byte) {
            return;
        }
    }
    let _ = visit(text.len());
}

#[cfg(test)]
fn native_grapheme_boundaries(text: &str) -> std::vec::IntoIter<usize> {
    let mut boundaries = Vec::with_capacity(text.len().min(64) + 1);
    native_grapheme_for_each_boundary(text, |byte| {
        boundaries.push(byte);
        true
    });
    boundaries.into_iter()
}

fn native_grapheme_length(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut count = 0usize;
    while i < bytes.len() && bytes[i] < 0x80 {
        if i == 0 || !(bytes[i] == b'\n' && bytes[i - 1] == b'\r') {
            count += 1;
        }
        i += 1;
    }
    if i == bytes.len() {
        return count;
    }

    let mut previous = if i == 0 {
        u32::MAX
    } else {
        native_grapheme_ascii_class(bytes[i - 1])
    };
    if i == 0 {
        count = 1;
    }
    let (mut regional_odd, mut emoji, mut indic) = (false, 0u8, 0u8);
    for (offset, scalar) in text[i..].char_indices() {
        let byte = i + offset;
        let joined = native_grapheme_step(
            &mut previous,
            &mut regional_odd,
            &mut emoji,
            &mut indic,
            scalar,
        );
        if byte != 0 && !joined {
            count += 1;
        }
    }
    count
}

pub fn native_grapheme_operation(name: &str, arguments: Vec<V>) -> V {
    match name {
        "std/text/grapheme::length" => {
            let [text] = arguments.as_slice() else {
                panic!("Rust ABI: grapheme unary arity")
            };
            checked_int(native_grapheme_length(native_text(text)) as i64)
        }
        "std/text/grapheme::byteBoundaries" => {
            let [text] = arguments.as_slice() else {
                panic!("Rust ABI: grapheme unary arity")
            };
            let text = native_text(text);
            let mut result = Vec::with_capacity(text.len().min(64) + 1);
            native_grapheme_for_each_boundary(text, |byte| {
                result.push(checked_int(byte as i64));
                true
            });
            V::Array(Shared::new(result))
        }
        "std/text/grapheme::clusters" => {
            let [text] = arguments.as_slice() else {
                panic!("Rust ABI: grapheme unary arity")
            };
            let text = native_text(text);
            if text.is_empty() {
                return V::Array(Shared::new(Vec::new()));
            }
            let mut result = Vec::with_capacity(text.len().min(64));
            let mut previous = 0usize;
            let mut first = true;
            native_grapheme_for_each_boundary(text, |byte| {
                if first {
                    first = false;
                } else {
                    result.push(V::text(&text[previous..byte]));
                    previous = byte;
                }
                true
            });
            V::Array(Shared::new(result))
        }
        "std/text/grapheme::at" => {
            let [V::Int(index), text] = arguments.as_slice() else {
                panic!("Rust ABI: grapheme.at expects Int and String")
            };
            let text = native_text(text);
            let cluster = usize::try_from(*index).ok().and_then(|target| {
                let mut current_index = 0usize;
                let mut start = None;
                let mut end = None;
                native_grapheme_for_each_boundary(text, |byte| {
                    if start.is_some() {
                        end = Some(byte);
                        return false;
                    }
                    if current_index == target {
                        start = Some(byte);
                    }
                    current_index += 1;
                    true
                });
                Some(V::text(&text[start?..end?]))
            });
            match cluster {
                Some(cluster) => V::adt("std/prelude::Just", cluster),
                None => V::adt("std/prelude::Nothing", V::Unit),
            }
        }
        "std/text/grapheme::slice" => {
            let [V::Int(start), V::Int(end), text] = arguments.as_slice() else {
                panic!("Rust ABI: grapheme.slice expects Int bounds and String")
            };
            let text = native_text(text);
            if *start < 0 || start > end {
                let size = native_grapheme_length(text) as i64;
                return native_left(V::adt(
                    "std/text/grapheme::InvalidGraphemeRange",
                    V::Record(Shared::new(BTreeMap::from([
                        ("start".into(), V::Int(*start)),
                        ("end".into(), V::Int(*end)),
                        ("length".into(), V::Int(size)),
                    ]))),
                ));
            }
            let (mut index, mut first, mut last) = (0i64, 0usize, 0usize);
            let mut size = 0i64;
            native_grapheme_for_each_boundary(text, |byte| {
                size = index;
                if index == *start {
                    first = byte;
                }
                if index == *end {
                    last = byte;
                }
                index += 1;
                true
            });
            if *end > size {
                native_left(V::adt(
                    "std/text/grapheme::InvalidGraphemeRange",
                    V::Record(Shared::new(BTreeMap::from([
                        ("start".into(), V::Int(*start)),
                        ("end".into(), V::Int(*end)),
                        ("length".into(), V::Int(size)),
                    ]))),
                ))
            } else {
                native_right(V::text(&text[first..last]))
            }
        }
        _ => panic!("Rust ABI: unsupported grapheme operation"),
    }
}

#[cfg(test)]
mod grapheme_tests {
    use super::*;

    fn integer(value: &V) -> i64 {
        let V::Int(value) = value else { panic!() };
        *value
    }

    fn operation(name: &str, mut arguments: Vec<V>, text: &str) -> V {
        arguments.push(V::text(text));
        native_text_operation(&format!("std/text/grapheme::{name}"), arguments)
    }

    fn assert_clusters(text: &str, clusters: &[&str]) {
        let mut expected = vec![0];
        for cluster in clusters {
            expected.push(expected.last().unwrap() + cluster.len());
        }
        assert_eq!(
            native_grapheme_boundaries(text).collect::<Vec<_>>(),
            expected,
            "{text:?}"
        );
        assert_eq!(
            integer(&operation("length", vec![], text)),
            clusters.len() as i64
        );
        let V::Array(actual) = operation("byteBoundaries", vec![], text) else {
            panic!()
        };
        assert_eq!(
            actual.get().iter().map(integer).collect::<Vec<_>>(),
            expected.iter().map(|&byte| byte as i64).collect::<Vec<_>>()
        );
        let V::Array(actual) = operation("clusters", vec![], text) else {
            panic!()
        };
        assert_eq!(
            actual.get().iter().map(native_text).collect::<Vec<_>>(),
            clusters
        );
        assert_eq!(clusters.concat(), text);
    }

    #[test]
    fn all_pinned_extended_grapheme_break_cases_match_clusters_and_utf8_offsets() {
        let mut count = 0;
        for line in
            include_str!("../../../runtime/unicode/ucd/auxiliary/GraphemeBreakTest.txt").lines()
        {
            let value = line.split('#').next().unwrap().trim();
            if value.is_empty() {
                continue;
            }
            let clusters = value
                .split('÷')
                .filter_map(|group| {
                    let cluster = group
                        .split_whitespace()
                        .filter(|token| *token != "×")
                        .map(|hex| char::from_u32(u32::from_str_radix(hex, 16).unwrap()).unwrap())
                        .collect::<String>();
                    (!cluster.is_empty()).then_some(cluster)
                })
                .collect::<Vec<_>>();
            assert_clusters(
                &clusters.concat(),
                &clusters.iter().map(String::as_str).collect::<Vec<_>>(),
            );
            count += 1;
        }
        assert!(count > 700);
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn at_and_slice_preserve_graphemes_and_exact_invalid_range_payloads() {
        for clusters in [
            vec![],
            vec!["a"],
            vec!["A", "👍🏽", "e\u{301}"],
            vec!["\0", "\r\n", "é", "e\u{301}", "\u{10ffff}"],
            vec!["👩‍💻", "🇯🇵", "🇺", "क्‍क", "\u{600}a"],
        ] {
            let text = clusters.concat();
            assert_clusters(&text, &clusters);
            let size = clusters.len() as i64;
            let mut indices = vec![-9_007_199_254_740_991, -1];
            indices.extend(0..=size + 1);
            indices.push(9_007_199_254_740_991);
            for &start in &indices {
                let at = operation("at", vec![V::Int(start)], &text);
                if (0..size).contains(&start) {
                    assert!(at.tagged("std/prelude::Just"));
                    assert_eq!(native_text(&at.payload()), clusters[start as usize]);
                } else {
                    assert!(at.tagged("std/prelude::Nothing"));
                }
                for &end in &indices {
                    let slice = operation("slice", vec![V::Int(start), V::Int(end)], &text);
                    if 0 <= start && start <= end && end <= size {
                        assert!(slice.tagged("std/prelude::Right"));
                        assert_eq!(
                            native_text(&slice.payload()),
                            clusters[start as usize..end as usize].concat()
                        );
                    } else {
                        assert!(slice.tagged("std/prelude::Left"));
                        let error = slice.payload();
                        assert!(error.tagged("std/text/grapheme::InvalidGraphemeRange"));
                        let payload = error.payload();
                        assert_eq!(integer(&payload.field("start")), start);
                        assert_eq!(integer(&payload.field("end")), end);
                        assert_eq!(integer(&payload.field("length")), size);
                    }
                }
            }
        }
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn long_combining_emoji_indic_and_regional_runs_keep_streaming_state() {
        let combined = format!("a{}", "\u{301}".repeat(100_000));
        assert_clusters(&combined, &[&combined]);
        let emoji = format!("👩{}‍💻", "\u{301}".repeat(100_000));
        assert_clusters(&emoji, &[&emoji]);
        let indic = format!("क{}्क", "\u{93c}".repeat(100_000));
        assert_clusters(&indic, &[&indic]);
        let flags = "🇦".repeat(100_001);
        let mut expected = vec!["🇦🇦"; 50_000];
        expected.push("🇦");
        assert_clusters(&flags, &expected);
        assert_eq!(LIVE.with(Cell::get), 0);
    }
}
