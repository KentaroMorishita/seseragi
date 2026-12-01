fn native_bytes_codec_offset(tag: &'static str, offset: usize) -> V {
    native_left(V::adt(
        tag,
        V::Record(Shared::new(BTreeMap::from([(
            "offset".into(),
            V::Int(i64::try_from(offset).expect("Bytes codec offset fits Int")),
        )]))),
    ))
}

const fn native_build_base64_decode_table(url_safe: bool) -> [u8; 256] {
    let mut table = [255u8; 256];
    let mut i = 0u8;
    while i < 26 {
        table[(b'A' + i) as usize] = i;
        table[(b'a' + i) as usize] = i + 26;
        i += 1;
    }
    let mut d = 0u8;
    while d < 10 {
        table[(b'0' + d) as usize] = d + 52;
        d += 1;
    }
    if url_safe {
        table[b'-' as usize] = 62;
        table[b'_' as usize] = 63;
    } else {
        table[b'+' as usize] = 62;
        table[b'/' as usize] = 63;
    }
    table
}

const fn native_build_hex_decode_table() -> [u8; 256] {
    let mut table = [255u8; 256];
    let mut d = 0u8;
    while d < 10 {
        table[(b'0' + d) as usize] = d;
        d += 1;
    }
    let mut i = 0u8;
    while i < 6 {
        table[(b'A' + i) as usize] = i + 10;
        table[(b'a' + i) as usize] = i + 10;
        i += 1;
    }
    table
}

const NATIVE_BASE64_STD_DECODE: [u8; 256] = native_build_base64_decode_table(false);
const NATIVE_BASE64_URL_DECODE: [u8; 256] = native_build_base64_decode_table(true);
const NATIVE_HEX_DECODE: [u8; 256] = native_build_hex_decode_table();

fn native_base64_encode(bytes: &[u8], url_safe: bool) -> V {
    let alphabet = if url_safe {
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_"
    } else {
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
    };
    let capacity = if url_safe {
        (bytes.len() / 3) * 4
            + match bytes.len() % 3 {
                0 => 0,
                1 => 2,
                _ => 3,
            }
    } else {
        bytes.len().div_ceil(3) * 4
    };
    let mut output = Vec::with_capacity(capacity);
    let mut chunks = bytes.chunks_exact(3);
    for chunk in &mut chunks {
        let first = chunk[0];
        let second = chunk[1];
        let third = chunk[2];
        output.push(alphabet[(first >> 2) as usize]);
        output.push(alphabet[(((first & 3) << 4) | (second >> 4)) as usize]);
        output.push(alphabet[(((second & 15) << 2) | (third >> 6)) as usize]);
        output.push(alphabet[(third & 63) as usize]);
    }
    match chunks.remainder() {
        [first] => {
            output.push(alphabet[(first >> 2) as usize]);
            output.push(alphabet[((first & 3) << 4) as usize]);
            if !url_safe {
                output.push(b'=');
                output.push(b'=');
            }
        }
        [first, second] => {
            output.push(alphabet[(first >> 2) as usize]);
            output.push(alphabet[(((first & 3) << 4) | (second >> 4)) as usize]);
            output.push(alphabet[((second & 15) << 2) as usize]);
            if !url_safe {
                output.push(b'=');
            }
        }
        _ => {}
    }
    V::string(String::from_utf8(output).expect("ASCII base64"))
}

fn native_base64_decode_error(bytes: &[u8], url_safe: bool, table: &[u8; 256]) -> V {
    let mut digit_count = 0usize;
    let mut last_digit = 0u8;
    let mut first_padding = None;
    for (offset, &code) in bytes.iter().enumerate() {
        if code == b'=' {
            if url_safe {
                return native_bytes_codec_offset("std/bytes/base64::InvalidBase64Padding", offset);
            }
            first_padding.get_or_insert(offset);
            continue;
        }
        let value = table[code as usize];
        if value >= 64 {
            return native_bytes_codec_offset("std/bytes/base64::InvalidBase64Digit", offset);
        }
        if let Some(offset) = first_padding {
            return native_bytes_codec_offset("std/bytes/base64::InvalidBase64Padding", offset);
        }
        digit_count += 1;
        last_digit = value;
    }
    let remainder = digit_count % 4;
    if !url_safe {
        let padding = bytes.len() - digit_count;
        let expected = match remainder {
            2 => 2,
            3 => 1,
            _ => 0,
        };
        if remainder == 1 || padding > 2 || padding != expected {
            return native_bytes_codec_offset(
                "std/bytes/base64::InvalidBase64Padding",
                first_padding.unwrap_or(bytes.len()),
            );
        }
    }
    if (remainder == 2 && last_digit & 15 != 0) || (remainder == 3 && last_digit & 3 != 0) {
        return native_bytes_codec_offset(
            "std/bytes/base64::NonCanonicalBase64Bits",
            digit_count - 1,
        );
    }
    unreachable!("native_base64_decode_error called on valid base64")
}

fn native_base64_decode(text: &str, url_safe: bool) -> V {
    let bytes = text.as_bytes();
    let invalid_length = if url_safe {
        bytes.len() % 4 == 1
    } else {
        bytes.len() % 4 != 0
    };
    if invalid_length {
        return native_left(V::adt(
            "std/bytes/base64::InvalidBase64Length",
            V::Int(i64::try_from(bytes.len()).expect("Base64 length fits Int")),
        ));
    }
    if bytes.is_empty() {
        return native_right(V::Bytes(Shared::new(Vec::new())));
    }
    let table = if url_safe {
        &NATIVE_BASE64_URL_DECODE
    } else {
        &NATIVE_BASE64_STD_DECODE
    };
    let mut output = Vec::with_capacity((bytes.len() / 4) * 3 + 2);
    let full_end = if bytes.len() >= 4 {
        if bytes.len() % 4 == 0 {
            bytes.len() - 4
        } else {
            bytes.len() & !3
        }
    } else {
        0
    };
    for chunk in bytes[..full_end].chunks_exact(4) {
        let v0 = table[chunk[0] as usize];
        let v1 = table[chunk[1] as usize];
        let v2 = table[chunk[2] as usize];
        let v3 = table[chunk[3] as usize];
        if (v0 | v1 | v2 | v3) >= 64 {
            return native_base64_decode_error(bytes, url_safe, table);
        }
        output.push((v0 << 2) | (v1 >> 4));
        output.push((v1 << 4) | (v2 >> 2));
        output.push((v2 << 6) | v3);
    }
    let tail = &bytes[full_end..];
    match tail {
        [b0, b1, b2, b3] => {
            let v0 = table[*b0 as usize];
            let v1 = table[*b1 as usize];
            let v2 = table[*b2 as usize];
            let v3 = table[*b3 as usize];
            if (v0 | v1 | v2 | v3) < 64 {
                output.push((v0 << 2) | (v1 >> 4));
                output.push((v1 << 4) | (v2 >> 2));
                output.push((v2 << 6) | v3);
            } else if !url_safe && *b3 == b'=' {
                if *b2 == b'=' {
                    if (v0 | v1) >= 64 || (v1 & 15) != 0 {
                        return native_base64_decode_error(bytes, url_safe, table);
                    }
                    output.push((v0 << 2) | (v1 >> 4));
                } else {
                    if (v0 | v1 | v2) >= 64 || (v2 & 3) != 0 {
                        return native_base64_decode_error(bytes, url_safe, table);
                    }
                    output.push((v0 << 2) | (v1 >> 4));
                    output.push((v1 << 4) | (v2 >> 2));
                }
            } else {
                return native_base64_decode_error(bytes, url_safe, table);
            }
        }
        [b0, b1] => {
            let v0 = table[*b0 as usize];
            let v1 = table[*b1 as usize];
            if (v0 | v1) >= 64 || (v1 & 15) != 0 {
                return native_base64_decode_error(bytes, url_safe, table);
            }
            output.push((v0 << 2) | (v1 >> 4));
        }
        [b0, b1, b2] => {
            let v0 = table[*b0 as usize];
            let v1 = table[*b1 as usize];
            let v2 = table[*b2 as usize];
            if (v0 | v1 | v2) >= 64 || (v2 & 3) != 0 {
                return native_base64_decode_error(bytes, url_safe, table);
            }
            output.push((v0 << 2) | (v1 >> 4));
            output.push((v1 << 4) | (v2 >> 2));
        }
        _ => {}
    }
    native_right(V::Bytes(Shared::new(output)))
}

fn native_hex_encode(bytes: &[u8]) -> V {
    let digits = b"0123456789abcdef";
    let mut output = Vec::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        output.push(digits[(byte >> 4) as usize]);
        output.push(digits[(byte & 15) as usize]);
    }
    V::string(String::from_utf8(output).expect("ASCII hex"))
}

fn native_hex_decode(text: &str) -> V {
    let bytes = text.as_bytes();
    if bytes.len() % 2 != 0 {
        return native_left(V::adt(
            "std/bytes/hex::OddHexLength",
            V::Int(i64::try_from(bytes.len()).expect("Hex length fits Int")),
        ));
    }
    let mut output = Vec::with_capacity(bytes.len() / 2);
    for (index, pair) in bytes.chunks_exact(2).enumerate() {
        let high = NATIVE_HEX_DECODE[pair[0] as usize];
        if high >= 16 {
            return native_bytes_codec_offset("std/bytes/hex::InvalidHexDigit", index * 2);
        }
        let low = NATIVE_HEX_DECODE[pair[1] as usize];
        if low >= 16 {
            return native_bytes_codec_offset("std/bytes/hex::InvalidHexDigit", index * 2 + 1);
        }
        output.push((high << 4) | low);
    }
    native_right(V::Bytes(Shared::new(output)))
}

#[cfg(test)]
mod bytes_codec_tests {
    use super::*;

    fn decode(name: &str, text: &str) -> V {
        native_bytes_operation(name, vec![V::text(text)])
    }

    #[test]
    fn codecs_match_canonical_vectors_and_every_byte_with_all_tail_lengths() {
        clear_dictionaries();
        for (plain, hex, base64, url) in [
            ("", "", "", ""),
            ("f", "66", "Zg==", "Zg"),
            ("fo", "666f", "Zm8=", "Zm8"),
            ("foo", "666f6f", "Zm9v", "Zm9v"),
            ("foob", "666f6f62", "Zm9vYg==", "Zm9vYg"),
            ("fooba", "666f6f6261", "Zm9vYmE=", "Zm9vYmE"),
            ("foobar", "666f6f626172", "Zm9vYmFy", "Zm9vYmFy"),
        ] {
            for (module, encode, decode, expected) in [
                ("hex", "encode", "decode", hex),
                ("base64", "encode", "decode", base64),
                ("base64", "encodeUrl", "decodeUrl", url),
            ] {
                let bytes = V::Bytes(Shared::new(plain.as_bytes().to_vec()));
                let encoded =
                    native_bytes_operation(&format!("std/bytes/{module}::{encode}"), vec![bytes]);
                assert_eq!(native_text(&encoded), expected);
                let decoded = self::decode(&format!("std/bytes/{module}::{decode}"), expected);
                assert!(decoded.tagged("std/prelude::Right"));
                assert_eq!(native_bytes(&decoded.payload()), plain.as_bytes());
            }
        }
        for length in 0..=258 {
            let input: Vec<u8> = (0..length)
                .map(|index| (index * 67 + length) as u8)
                .collect();
            let bytes = V::Bytes(Shared::new(input.clone()));
            for (module, encode, decode) in [
                ("hex", "encode", "decode"),
                ("base64", "encode", "decode"),
                ("base64", "encodeUrl", "decodeUrl"),
            ] {
                let encoded = native_bytes_operation(
                    &format!("std/bytes/{module}::{encode}"),
                    vec![bytes.clone()],
                );
                let decoded = self::decode(
                    &format!("std/bytes/{module}::{decode}"),
                    native_text(&encoded),
                );
                assert!(decoded.tagged("std/prelude::Right"));
                assert_eq!(native_bytes(&decoded.payload()), input);
                assert_eq!(native_bytes(&bytes), input);
            }
        }
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn decoders_preserve_error_variants_payloads_and_validation_order() {
        clear_dictionaries();
        for (operation, text, tag, value) in [
            ("hex::decode", "é0", "OddHexLength", 3),
            ("hex::decode", "0é0", "InvalidHexDigit", 1),
            ("hex::decode", "00🙂", "InvalidHexDigit", 2),
            ("hex::decode", "00xz", "InvalidHexDigit", 2),
            ("base64::decode", "éAA=", "InvalidBase64Length", 5),
            ("base64::decode", "AAé", "InvalidBase64Digit", 2),
            ("base64::decode", "=AA?", "InvalidBase64Padding", 0),
            ("base64::decode", "AA=?", "InvalidBase64Digit", 3),
            ("base64::decode", "====", "InvalidBase64Padding", 0),
            ("base64::decode", "AB==", "NonCanonicalBase64Bits", 1),
            ("base64::decode", "AAB=", "NonCanonicalBase64Bits", 2),
            ("base64::decodeUrl", "AA===", "InvalidBase64Length", 5),
            ("base64::decodeUrl", "AA=", "InvalidBase64Padding", 2),
            ("base64::decodeUrl", "?=", "InvalidBase64Digit", 0),
            ("base64::decodeUrl", "=é", "InvalidBase64Padding", 0),
            ("base64::decodeUrl", "AB", "NonCanonicalBase64Bits", 1),
            ("base64::decodeUrl", "AAB", "NonCanonicalBase64Bits", 2),
        ] {
            let result = decode(&format!("std/bytes/{operation}"), text);
            assert!(result.tagged("std/prelude::Left"), "{operation}/{text}");
            let error = result.payload();
            let module = operation.split("::").next().unwrap();
            assert!(
                error.tagged(&format!("std/bytes/{module}::{tag}")),
                "{operation}/{text}"
            );
            let payload = error.payload();
            let actual = if tag.ends_with("Length") {
                payload
            } else {
                payload.field("offset")
            };
            assert!(
                matches!(actual, V::Int(actual) if actual == value),
                "{operation}/{text}"
            );
        }
        assert_eq!(LIVE.with(Cell::get), 0);
    }
}
