// `std/http/multipart` values. A Multipart keeps its boundary and its parts in
// the order they were added; `body` streams them as multipart/form-data with
// the same headers, separators and refusals as the TS target.

const NATIVE_MULTIPART: &str = "std/http/multipart::Multipart";

/// `parts` is Unit without a part, and otherwise an array of the parts before
/// the last one and the last one. An added part then copies none of the others.
fn native_multipart_value(boundary: V, parts: V) -> V {
    native_http_value(
        NATIVE_MULTIPART,
        native_http_record(vec![("boundary", boundary), ("parts", parts)]),
    )
}

/// The parts in the order in which they were added.
fn native_multipart_parts(multipart: &V) -> Vec<V> {
    let mut parts = Vec::new();
    let mut rest = multipart.field("parts");
    while let V::Array(added) = &rest {
        let [before, part] = added.get().as_slice() else {
            panic!("Rust ABI: multipart parts")
        };
        parts.push(part.clone());
        let before = before.clone();
        rest = before;
    }
    parts.reverse();
    parts
}

// `seseragi-` and 18 random bytes in lowercase hex, as on the TS target.
fn native_multipart_boundary() -> V {
    let mut random = [0u8; 18];
    if native_entropy_fill(&mut random).is_err() {
        panic!("Rust ABI: no secure random source for a multipart boundary");
    }
    let mut boundary = String::from("seseragi-");
    for byte in random {
        boundary.push_str(&format!("{byte:02x}"));
    }
    V::text(&boundary)
}

// A field name or filename must be non-empty and free of control characters.
fn native_multipart_disposition_valid(value: &str) -> bool {
    !value.is_empty() && !value.chars().any(|c| (c as u32) < 0x20 || c as u32 == 0x7f)
}

fn native_multipart_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "!#$%&'*+.^_`|~-".contains(c)
}

// Horizontal whitespace allowed around MIME type parameter separators (`[ \t]`).
fn native_multipart_ows(c: char) -> bool {
    matches!(c, ' ' | '\t')
}

// `type/subtype` followed by `; name=value` parameters, where a value is a
// token or a quoted string without quotes or control characters other than HTAB.
fn native_multipart_mime_valid(value: &str) -> bool {
    let chars: Vec<char> = value.chars().collect();
    let mut at = 0;
    let token = |at: &mut usize| {
        let start = *at;
        while *at < chars.len() && native_multipart_token_char(chars[*at]) {
            *at += 1;
        }
        *at > start
    };
    let expect = |at: &mut usize, expected: char| {
        let found = chars.get(*at) == Some(&expected);
        if found {
            *at += 1;
        }
        found
    };
    let spaces = |at: &mut usize| {
        while *at < chars.len() && native_multipart_ows(chars[*at]) {
            *at += 1;
        }
    };
    if !(token(&mut at) && expect(&mut at, '/') && token(&mut at)) {
        return false;
    }
    while at < chars.len() {
        spaces(&mut at);
        if !expect(&mut at, ';') {
            return false;
        }
        spaces(&mut at);
        if !(token(&mut at) && expect(&mut at, '=')) {
            return false;
        }
        if expect(&mut at, '"') {
            while at < chars.len() {
                let c = chars[at];
                if c == '"' || ((c as u32) < 0x20 && c != '\t') || c == '\x7f' {
                    break;
                }
                at += 1;
            }
            if !expect(&mut at, '"') {
                return false;
            }
        } else if !token(&mut at) {
            return false;
        }
    }
    true
}

fn native_multipart_build_error(tag: &'static str, value: &V) -> V {
    native_left(V::adt(tag, value.clone()))
}

fn native_multipart_append(name: &V, filename: &V, mime_type: &V, content: V, multipart: &V) -> V {
    if !native_multipart_disposition_valid(native_text(name)) {
        return native_multipart_build_error("std/http/multipart::InvalidMultipartFieldName", name);
    }
    if filename.tagged("std/prelude::Just")
        && !native_multipart_disposition_valid(native_text(&filename.payload()))
    {
        return native_multipart_build_error(
            "std/http/multipart::InvalidMultipartFileName",
            &filename.payload(),
        );
    }
    if mime_type.tagged("std/prelude::Just")
        && !native_multipart_mime_valid(native_text(&mime_type.payload()))
    {
        return native_multipart_build_error(
            "std/http/multipart::InvalidMultipartMimeType",
            &mime_type.payload(),
        );
    }
    let current = native_http_inner(multipart, NATIVE_MULTIPART);
    let part = native_http_record(vec![
        ("name", name.clone()),
        ("filename", filename.clone()),
        ("mimeType", mime_type.clone()),
        ("body", content),
    ]);
    let parts = V::Array(Shared::new(vec![current.field("parts"), part]));
    native_right(native_multipart_value(current.field("boundary"), parts))
}

fn native_multipart_quote(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn native_multipart_part_header(boundary: &str, part: &V) -> String {
    let mut header = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"",
        native_multipart_quote(native_text(&part.field("name")))
    );
    let filename = part.field("filename");
    if filename.tagged("std/prelude::Just") {
        header.push_str(&format!(
            "; filename=\"{}\"",
            native_multipart_quote(native_text(&filename.payload()))
        ));
    }
    header.push_str("\r\n");
    let mime_type = part.field("mimeType");
    if mime_type.tagged("std/prelude::Just") {
        header.push_str(&format!(
            "Content-Type: {}\r\n",
            native_text(&mime_type.payload())
        ));
    }
    header.push_str("\r\n");
    header
}

fn native_multipart_chunk(text: &str) -> V {
    native_stream_singleton(V::Bytes(Shared::new(text.as_bytes().to_vec())))
}

// Each part is its header, its own Body's non-empty chunks and a CRLF; the
// closing delimiter follows the last part. Concatenation opens a part's Body
// only once the stream reaches it and closes it when the part ends.
fn native_multipart_body(multipart: &V) -> V {
    let current = native_http_inner(multipart, NATIVE_MULTIPART);
    let boundary = current.field("boundary");
    let boundary = native_text(&boundary);
    let non_empty = V::fun(Vec::new(), |_, chunk| {
        V::Bool(!native_bytes(&chunk).is_empty())
    });
    let mut pieces = Vec::new();
    for part in &native_multipart_parts(current) {
        pieces.push(native_multipart_chunk(&native_multipart_part_header(
            boundary, part,
        )));
        let content = native_http_inner(&part.field("body"), "std/http::Body").field("stream");
        pieces.push(native_stream_operation(
            "std/stream::filter",
            vec![non_empty.clone(), content],
        ));
        pieces.push(native_multipart_chunk("\r\n"));
    }
    pieces.push(native_multipart_chunk(&format!("--{boundary}--\r\n")));
    let mut pieces = pieces.into_iter();
    let first = pieces
        .next()
        .expect("Rust ABI: multipart closing delimiter");
    let stream = pieces.fold(first, |prefix, suffix| {
        native_stream_operation("std/stream::concat", vec![suffix, prefix])
    });
    native_http_body(stream, -1)
}

pub fn native_multipart_operation(name: &str, arguments: Vec<V>) -> V {
    let a = &arguments;
    match name {
        "std/http/multipart::empty" => native_multipart_value(native_multipart_boundary(), V::Unit),
        "std/http/multipart::appendText" => native_multipart_append(
            &a[0],
            &V::adt("std/prelude::Nothing", V::Unit),
            &V::adt("std/prelude::Just", V::text("text/plain; charset=utf-8")),
            native_http_body(
                native_stream_singleton(V::Bytes(Shared::new(
                    native_text(&a[1]).as_bytes().to_vec(),
                ))),
                -1,
            ),
            &a[2],
        ),
        "std/http/multipart::appendBytes" => native_multipart_append(
            &a[0],
            &a[1],
            &a[2],
            native_http_body(native_stream_singleton(a[3].clone()), -1),
            &a[4],
        ),
        "std/http/multipart::appendBody" => {
            native_multipart_append(&a[0], &a[1], &a[2], a[3].clone(), &a[4])
        }
        "std/http/multipart::contentType" => {
            let boundary = native_http_inner(&a[0], NATIVE_MULTIPART).field("boundary");
            V::text(&format!(
                "multipart/form-data; boundary={}",
                native_text(&boundary)
            ))
        }
        "std/http/multipart::body" => native_multipart_body(&a[0]),
        _ => panic!("Rust ABI: unsupported std/http/multipart operation {name}"),
    }
}

#[cfg(test)]
mod http_multipart_tests {
    use super::*;

    #[test]
    fn mime_types_follow_the_ts_pattern() {
        for valid in [
            "text/plain",
            "text/plain; charset=utf-8",
            "text/plain;charset=utf-8",
            "application/x.a+b; a=1;\tb=\"x y; z\"",
            "image/svg+xml",
        ] {
            assert!(native_multipart_mime_valid(valid), "{valid}");
        }
        for invalid in [
            "",
            "text",
            "text/",
            "/plain",
            "text/plain ",
            "text/plain;",
            "text/plain; a",
            "text/plain; a=",
            "text/plain; a=\"x",
            "text/plain; a=\"x\ry\"",
            "text/plain\r\n; charset=utf-8",
            "text/plain;\r\ncharset=utf-8",
            "text/plain\n; charset=utf-8",
            "text/plain; a=\"x\x01y\"",
            "text/plain; a=\"x\x7fy\"",
            "text/pl ain",
            "text/plain\u{85}; a=1",
            "テキスト/plain",
        ] {
            assert!(!native_multipart_mime_valid(invalid), "{invalid:?}");
        }
    }

    #[test]
    fn disposition_values_refuse_empty_and_control_characters() {
        assert!(native_multipart_disposition_valid("名前 \"x\""));
        for invalid in ["", "a\rb", "a\nb", "a\u{7f}", "\u{1f}"] {
            assert!(!native_multipart_disposition_valid(invalid), "{invalid:?}");
        }
        assert_eq!(native_multipart_quote("a\\b\"c"), "a\\\\b\\\"c");
    }

    fn append_text(name: &str, multipart: &V) -> V {
        native_multipart_operation(
            "std/http/multipart::appendText",
            vec![V::text(name), V::text("value"), multipart.clone()],
        )
        .payload()
    }

    fn part_names(multipart: &V) -> Vec<String> {
        native_multipart_parts(native_http_inner(multipart, NATIVE_MULTIPART))
            .iter()
            .map(|part| native_text(&part.field("name")).to_owned())
            .collect()
    }

    #[test]
    fn parts_added_to_one_value_do_not_change_each_other() {
        let empty = native_multipart_operation("std/http/multipart::empty", vec![V::Unit]);
        let shared = append_text("b", &append_text("a", &empty));
        let left = append_text("left", &shared);
        let right = append_text("right", &shared);
        assert!(part_names(&empty).is_empty());
        assert_eq!(part_names(&shared), ["a", "b"]);
        assert_eq!(part_names(&left), ["a", "b", "left"]);
        assert_eq!(part_names(&right), ["a", "b", "right"]);
    }

    #[test]
    fn a_multipart_with_many_parts_is_built_and_dropped() {
        let mut multipart = native_multipart_operation("std/http/multipart::empty", vec![V::Unit]);
        for index in 0..50_000 {
            multipart = append_text(&index.to_string(), &multipart);
        }
        let names = part_names(&multipart);
        assert_eq!(names.len(), 50_000);
        assert_eq!(names[49_999], "49999");
        drop(multipart);
    }

    #[test]
    fn boundaries_are_fresh_and_shaped_like_ts() {
        let first = native_multipart_boundary();
        let second = native_multipart_boundary();
        let text = native_text(&first);
        assert_eq!(text.len(), "seseragi-".len() + 36);
        assert!(text.starts_with("seseragi-"));
        assert!(text["seseragi-".len()..]
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_ne!(native_text(&first), native_text(&second));
    }
}
