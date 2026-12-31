// Portable paths retain their canonical opaque owner. They are not String
// aliases, and lexical normalization never resolves a symlink.
pub fn native_text(value: &V) -> &str {
    let V::Text(text) = value else {
        panic!("Rust ABI: expected String")
    };
    text.get()
}
pub fn native_path(text: &str) -> V {
    V::adt("std/path::Path", V::text(text))
}
#[inline]
fn native_path_string(text: String) -> V {
    V::adt("std/path::Path", V::string(text))
}
/// The `Path` a provider returns as text (spec 15.57): the same validation
/// as `std/path::parse`.
pub fn native_path_from_provider(text: &str) -> Result<V, String> {
    match native_path_validation(text) {
        Some(error) => Err(format!("invalid portable path: {}", error.render())),
        None => Ok(native_path(text)),
    }
}
/// The text a provider receives for a `Path`.
pub fn native_path_to_provider(value: &V) -> String {
    native_path_text(value).to_owned()
}
/// A path of the host as the text of a `Path`, or `None` when a `Path` cannot
/// name it. Only Windows separates segments with `\\`. Elsewhere it belongs to
/// a name, and so may bytes that are not UTF-8.
fn native_portable_host_path(path: &std::path::Path) -> Option<String> {
    let text = path.to_str()?;
    #[cfg(windows)]
    let text = &text.replace('\\', "/");
    native_path_validation(text)
        .is_none()
        .then(|| text.to_owned())
}
#[inline]
fn native_path_text(value: &V) -> &str {
    let V::Adt(path) = value else {
        panic!("Rust ABI: expected Path")
    };
    assert_eq!(path.get().0, "std/path::Path", "Rust ABI: Path owner");
    native_text(&path.get().1)
}
fn native_left(value: V) -> V {
    V::adt("std/prelude::Left", value)
}
pub fn native_right(value: V) -> V {
    V::adt("std/prelude::Right", value)
}
fn native_path_error(tag: &'static str, payload: V) -> V {
    V::adt(tag, payload)
}
fn native_path_offset_error(tag: &'static str, text: &str, byte_index: usize) -> V {
    let offset = text[..byte_index].encode_utf16().count();
    native_path_error(
        tag,
        V::Record(Shared::new(Fields::from([(
            "offset".into(),
            V::Int(offset as i64),
        )]))),
    )
}
fn native_path_validation(text: &str) -> Option<V> {
    if text.is_empty() {
        return Some(native_path_error("std/path::EmptyPath", V::Unit));
    }
    let bytes = text.as_bytes();
    let mut first_backslash = None;
    for (index, &byte) in bytes.iter().enumerate() {
        if byte == b'\0' {
            return Some(native_path_offset_error(
                "std/path::PathContainsNul",
                text,
                index,
            ));
        }
        if byte == b'\\' && first_backslash.is_none() {
            first_backslash = Some(index);
        }
    }
    if let Some(index) = first_backslash {
        return Some(native_path_offset_error(
            "std/path::PathContainsBackslash",
            text,
            index,
        ));
    }
    if bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes.get(2) != Some(&b'/')
    {
        return Some(native_path_error("std/path::InvalidDriveRoot", V::Unit));
    }
    if let Some(unc) = text.strip_prefix("//") {
        let mut parts = unc.split('/');
        if !(0..2).all(|_| {
            parts
                .next()
                .is_some_and(|p| !p.is_empty() && p != "." && p != "..")
        }) {
            return Some(native_path_error("std/path::InvalidUncRoot", V::Unit));
        }
    }
    None
}
#[inline]
fn native_path_is_absolute(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    bytes[0] == b'/'
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'/')
}
#[inline]
fn native_path_root_body_start(text: &str) -> usize {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return 0;
    }
    if bytes[0] == b'/' {
        if bytes.len() >= 2 && bytes[1] == b'/' {
            let s1 = 2 + bytes[2..].iter().position(|&b| b == b'/').unwrap();
            let after_s1 = s1 + 1;
            return match bytes[after_s1..].iter().position(|&b| b == b'/') {
                Some(off) => after_s1 + off + 1,
                None => bytes.len(),
            };
        }
        return 1;
    }
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/' {
        return 3;
    }
    0
}
fn native_path_normalize_cow(text: &str) -> std::borrow::Cow<'_, str> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let body_start = native_path_root_body_start(text);
    let relative = body_start == 0;

    if body_start == len {
        if bytes[len - 1] == b'/' {
            return std::borrow::Cow::Borrowed(text);
        }
        let mut out = String::with_capacity(len + 1);
        out.push_str(text);
        out.push('/');
        return std::borrow::Cow::Owned(out);
    }

    if relative && text == "." {
        return std::borrow::Cow::Borrowed(text);
    }

    // Fast path: if no empty segments, `.` segments, or collapsible `..` exist,
    // return the original path without allocating.
    let mut clean = true;
    let mut saw_normal = false;
    let mut pos = body_start;
    while pos < len {
        let seg_end = match bytes[pos..].iter().position(|&b| b == b'/') {
            Some(off) => pos + off,
            None => len,
        };
        let seg = &bytes[pos..seg_end];
        if seg.is_empty() || seg == b"." || (seg == b".." && (!relative || saw_normal)) {
            clean = false;
            break;
        }
        if seg != b".." {
            saw_normal = true;
        }
        if seg_end == len {
            break;
        }
        if seg_end + 1 == len {
            clean = false;
            break;
        }
        pos = seg_end + 1;
    }
    if clean {
        return std::borrow::Cow::Borrowed(text);
    }

    let mut normalized: Vec<&str> = Vec::new();
    for segment in text[body_start..].split('/') {
        match segment {
            "" | "." => (),
            ".." => {
                if normalized.last().is_some_and(|p| *p != "..") {
                    normalized.pop();
                } else if relative {
                    normalized.push("..");
                }
            }
            other => normalized.push(other),
        }
    }
    if normalized.is_empty() {
        return if relative {
            std::borrow::Cow::Borrowed(".")
        } else {
            std::borrow::Cow::Borrowed(&text[..body_start])
        };
    }
    let mut out = String::with_capacity(len);
    out.push_str(&text[..body_start]);
    if relative && native_path_reads_as_drive(normalized[0]) {
        out.push_str("./");
    }
    for (index, segment) in normalized.iter().enumerate() {
        if index > 0 {
            out.push('/');
        }
        out.push_str(segment);
    }
    std::borrow::Cow::Owned(out)
}
/// Whether a relative path that starts with this name reads as a drive. Such a
/// path keeps a `.` in front.
fn native_path_reads_as_drive(name: &str) -> bool {
    matches!(name.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic())
}
fn native_path_normalize(text: &str) -> String {
    native_path_normalize_cow(text).into_owned()
}
fn native_path_append(base: &str, child: &str) -> String {
    let trimmed = base.trim_end_matches('/');
    let mut out = String::with_capacity(trimmed.len() + 1 + child.len());
    out.push_str(trimmed);
    out.push('/');
    out.push_str(child);
    out
}
#[inline]
fn native_path_last_segment(text: &str) -> Option<&str> {
    let body_start = native_path_root_body_start(text);
    let trimmed = text[body_start..].trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let start = trimmed.rfind('/').map_or(0, |index| index + 1);
    Some(&trimmed[start..])
}
fn native_path_operation(name: &str, args: &[V]) -> V {
    match name {
        "std/path::current" => {
            assert!(matches!(args[0], V::Unit));
            native_path(".")
        }
        "std/path::parse" => {
            let text = native_text(&args[0]);
            native_path_validation(text)
                .map(native_left)
                .unwrap_or_else(|| native_right(V::adt("std/path::Path", args[0].clone())))
        }
        "std/path::render" => {
            let V::Adt(path) = &args[0] else {
                panic!("Rust ABI: expected Path")
            };
            assert_eq!(path.get().0, "std/path::Path", "Rust ABI: Path owner");
            let _ = native_text(&path.get().1);
            path.get().1.clone()
        }
        "std/path::normalize" => {
            let text = native_path_text(&args[0]);
            match native_path_normalize_cow(text) {
                std::borrow::Cow::Borrowed(slice)
                    if std::ptr::eq(slice.as_ptr(), text.as_ptr()) && slice.len() == text.len() =>
                {
                    args[0].clone()
                }
                std::borrow::Cow::Borrowed(slice) => native_path(slice),
                std::borrow::Cow::Owned(owned) => native_path_string(owned),
            }
        }
        "std/path::isAbsolute" => V::Bool(native_path_is_absolute(native_path_text(&args[0]))),
        "std/path::child" => {
            let child = native_text(&args[0]);
            let base = native_path_text(&args[1]);
            if child.is_empty()
                || matches!(child, "." | "..")
                || child.bytes().any(|b| matches!(b, b'/' | b'\\' | b'\0'))
            {
                native_left(native_path_error(
                    "std/path::InvalidPathSegment",
                    args[0].clone(),
                ))
            } else {
                native_right(native_path_string(native_path_append(base, child)))
            }
        }
        "std/path::join" => {
            let child = native_path_text(&args[0]);
            let base = native_path_text(&args[1]);
            if native_path_is_absolute(child) {
                native_left(native_path_error("std/path::AbsoluteChildPath", V::Unit))
            } else if child == "." {
                native_right(args[1].clone())
            } else if base == "." {
                native_right(args[0].clone())
            } else {
                native_right(native_path_string(native_path_append(base, child)))
            }
        }
        "std/path::parent" => {
            let text = native_path_text(&args[0]);
            let body_start = native_path_root_body_start(text);
            if body_start == 0 && text == "." {
                return native_maybe(None);
            }
            let trimmed_body = text[body_start..].trim_end_matches('/');
            if trimmed_body.is_empty() {
                return native_maybe(None);
            }
            let parent = match trimmed_body.rfind('/') {
                Some(index) => native_path(&text[..body_start + index]),
                None if body_start == 0 => native_path("."),
                None => native_path(&text[..body_start]),
            };
            native_maybe(Some(parent))
        }
        "std/path::fileName" | "std/path::extension" => {
            let file = native_path_last_segment(native_path_text(&args[0]));
            let value = if name.ends_with("extension") {
                file.and_then(|s| {
                    s.rfind('.')
                        .filter(|i| *i > 0 && *i + 1 < s.len())
                        .map(|i| &s[i + 1..])
                })
            } else {
                file
            };
            native_maybe(value.map(V::text))
        }
        _ => panic!("Rust ABI: unsupported Path operation"),
    }
}

#[cfg(test)]
mod path_tests {
    use super::*;
    #[test]
    fn a_relative_path_never_normalizes_to_a_drive() {
        for (input, expected) in [
            ("./C:/a", "./C:/a"),
            ("./a:b", "./a:b"),
            ("x/.././/C:/a/", "./C:/a"),
            ("../C:/a", "../C:/a"),
            ("./1:b", "1:b"),
            ("C:/./a", "C:/a"),
        ] {
            assert_eq!(native_path_normalize(input), expected);
            assert_eq!(native_path_normalize(expected), expected);
            assert!(native_path_validation(expected).is_none());
        }
        assert_eq!(native_kept_parent_path("./C:/../a"), "./C:/../a");
    }

    #[test]
    fn portable_roots_normalization_and_error_offsets_keep_the_path_contract() {
        for (input, expected) in [
            ("./a/../b", "b"),
            ("../../a", "../../a"),
            ("/../../a", "/a"),
            ("C:/a/../", "C:/"),
            ("//server/share", "//server/share/"),
            ("//server/share/", "//server/share/"),
            ("//server/share/a/..", "//server/share/"),
            ("a/b/c", "a/b/c"),
            ("a/b/", "a/b"),
            ("A💡", "A💡"),
        ] {
            let parsed = native_path_operation("std/path::parse", &[V::text(input)]);
            assert!(parsed.tagged("std/prelude::Right"));
            let normalized = native_path_operation("std/path::normalize", &[parsed.payload()]);
            assert_eq!(native_path_text(&normalized), expected);
        }
        let error = native_path_validation("💡\0").unwrap();
        assert!(error.tagged("std/path::PathContainsNul"));
        assert_eq!(error.payload().field("offset").render(), "2");
        let nul_wins = native_path_validation("a\\b\0").unwrap();
        assert!(nul_wins.tagged("std/path::PathContainsNul"));
        assert_eq!(nul_wins.payload().field("offset").render(), "3");
        let invalid =
            native_path_operation("std/path::child", &[V::text("../file"), native_path(".")]);
        assert!(invalid.tagged("std/prelude::Left"));
        assert!(invalid.payload().tagged("std/path::InvalidPathSegment"));

        for (input, expected_parent, expected_name, expected_ext) in [
            (".", None, Some("."), None),
            ("/", None, None, None),
            ("C:/", None, None, None),
            ("//server/share", None, None, None),
            ("//server/share/", None, None, None),
            ("a", Some("."), Some("a"), None),
            ("a/b/", Some("a"), Some("b"), None),
            ("a//b", Some("a/"), Some("b"), None),
            ("/a", Some("/"), Some("a"), None),
            (
                "C:/a/app.tar.gz",
                Some("C:/a"),
                Some("app.tar.gz"),
                Some("gz"),
            ),
            ("//server/share/a", Some("//server/share/"), Some("a"), None),
            (
                "/dir.d/.gitignore",
                Some("/dir.d"),
                Some(".gitignore"),
                None,
            ),
        ] {
            let p = native_path(input);
            let par = native_path_operation("std/path::parent", &[p.clone()]);
            match expected_parent {
                Some(exp) => {
                    assert!(par.tagged("std/prelude::Just"), "{input}");
                    assert_eq!(native_path_text(&par.payload()), exp, "{input}");
                }
                None => assert!(par.tagged("std/prelude::Nothing"), "{input}"),
            }
            let name = native_path_operation("std/path::fileName", &[p.clone()]);
            match expected_name {
                Some(exp) => {
                    assert!(name.tagged("std/prelude::Just"), "{input}");
                    assert_eq!(native_text(&name.payload()), exp, "{input}");
                }
                None => assert!(name.tagged("std/prelude::Nothing"), "{input}"),
            }
            let ext = native_path_operation("std/path::extension", &[p]);
            match expected_ext {
                Some(exp) => {
                    assert!(ext.tagged("std/prelude::Just"), "{input}");
                    assert_eq!(native_text(&ext.payload()), exp, "{input}");
                }
                None => assert!(ext.tagged("std/prelude::Nothing"), "{input}"),
            }
        }
    }
}
