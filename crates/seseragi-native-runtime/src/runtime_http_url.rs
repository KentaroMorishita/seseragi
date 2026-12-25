// `std/http.parseUrl` follows the WHATWG URL parser of the TS target for the
// inputs it can accept: ASCII text whose `%` signs start valid escapes. Only
// what `parseUrl` observes is kept: the scheme, the presence of credentials
// and of a fragment, and the serialized URL. The client crate
// `seseragi-native-clients` compiles this same file for WebSocket URLs.

#[derive(Debug, PartialEq)]
pub(crate) enum NativeHttpUrl {
    Http {
        href: String,
        credentials: bool,
        fragment: bool,
    },
    // A URL the TS parser accepts, with a scheme other than http and https.
    Other(String),
    // A ws or wss URL, serialized, and whether it has a fragment.
    WebSocket {
        href: String,
        fragment: bool,
    },
}

const NATIVE_URL_SPECIAL: [(&str, Option<u16>); 6] = [
    ("http", Some(80)),
    ("https", Some(443)),
    ("ws", Some(80)),
    ("wss", Some(443)),
    ("ftp", Some(21)),
    ("file", None),
];

pub(crate) fn native_url_parse(input: &str) -> Option<NativeHttpUrl> {
    let trimmed = input.trim_matches(|c: char| c <= ' ');
    let text: std::borrow::Cow<'_, str> =
        if trimmed.bytes().any(|b| matches!(b, b'\t' | b'\n' | b'\r')) {
            std::borrow::Cow::Owned(
                trimmed
                    .chars()
                    .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
                    .collect(),
            )
        } else {
            std::borrow::Cow::Borrowed(trimmed)
        };
    let text_ref = text.as_ref();
    let colon = text_ref.find(':')?;
    let raw_scheme = &text_ref[..colon];
    let mut letters = raw_scheme.bytes();
    if !letters.next()?.is_ascii_alphabetic()
        || !letters.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return None;
    }
    let scheme: std::borrow::Cow<'_, str> = if raw_scheme.bytes().any(|b| b.is_ascii_uppercase()) {
        std::borrow::Cow::Owned(raw_scheme.to_ascii_lowercase())
    } else {
        std::borrow::Cow::Borrowed(raw_scheme)
    };
    let scheme_ref = scheme.as_ref();
    let rest = &text_ref[colon + 1..];
    let Some(&(_, default_port)) = NATIVE_URL_SPECIAL
        .iter()
        .find(|(name, _)| *name == scheme_ref)
    else {
        return native_url_opaque(rest).then(|| NativeHttpUrl::Other(scheme.into_owned()));
    };
    if scheme_ref == "file" {
        return native_url_file(rest).then(|| NativeHttpUrl::Other(scheme.into_owned()));
    }
    // A special scheme skips any slashes and backslashes before its authority.
    let rest = rest.trim_start_matches(['/', '\\']);
    let end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
    let (authority, rest) = rest.split_at(end);
    // Any `@` marks userinfo, even with an empty user name and password.
    let (credentials, host_port) = match authority.rfind('@') {
        Some(at) => (true, &authority[at + 1..]),
        None => (false, authority),
    };
    let (host, port) = native_url_host_port(host_port)?;
    let host = native_url_host(host)?;
    let port = match port {
        None | Some("") => None,
        Some(port) => {
            if !port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let value = port.trim_start_matches('0');
            if value.len() > 5 {
                return None;
            }
            let value: u32 = if value.is_empty() {
                0
            } else {
                value.parse().ok()?
            };
            if value > 65535 {
                return None;
            }
            (Some(value as u16) != default_port).then_some(value as u16)
        }
    };
    let (path_and_query, fragment) = match rest.find('#') {
        Some(hash) => (&rest[..hash], Some(&rest[hash + 1..])),
        None => (rest, None),
    };
    let (path, query) = match path_and_query.find('?') {
        Some(question) => (
            &path_and_query[..question],
            Some(&path_and_query[question + 1..]),
        ),
        None => (path_and_query, None),
    };
    let extra_cap = scheme_ref.len()
        + 3
        + host.len()
        + if port.is_some() { 6 } else { 0 }
        + path.len().max(1)
        + query.map_or(0, |q| q.len() + 1)
        + fragment.map_or(0, |f| f.len() + 1);
    let mut href = String::with_capacity(extra_cap);
    href.push_str(scheme_ref);
    href.push_str("://");
    href.push_str(&host);
    if let Some(port) = port {
        href.push(':');
        let mut buf = [0u8; 5];
        let mut n = port;
        let mut i = buf.len();
        loop {
            i -= 1;
            buf[i] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        href.push_str(std::str::from_utf8(&buf[i..]).expect("ASCII port"));
    }
    native_url_push_path(&mut href, path);
    if let Some(query) = query {
        href.push('?');
        native_url_encode(&mut href, query, |b| {
            b < 0x21 || b > 0x7e || matches!(b, b'"' | b'#' | b'<' | b'>' | b'\'')
        });
    }
    if let Some(fragment) = fragment {
        href.push('#');
        native_url_encode(&mut href, fragment, |b| {
            b < 0x21 || b > 0x7e || matches!(b, b'"' | b'<' | b'>' | b'`')
        });
    }
    if scheme_ref == "ws" || scheme_ref == "wss" {
        return Some(NativeHttpUrl::WebSocket {
            href,
            fragment: fragment.is_some(),
        });
    }
    if scheme_ref != "http" && scheme_ref != "https" {
        return Some(NativeHttpUrl::Other(scheme.into_owned()));
    }
    Some(NativeHttpUrl::Http {
        href,
        credentials,
        fragment: fragment.is_some(),
    })
}

// A file URL is invalid only through its host, which takes no port or
// credentials. A Windows drive letter in the host position is a path.
fn native_url_file(rest: &str) -> bool {
    let Some(rest) = rest
        .strip_prefix(['/', '\\'])
        .and_then(|r| r.strip_prefix(['/', '\\']))
    else {
        return true;
    };
    let end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    let drive = host.len() == 2
        && host.as_bytes()[0].is_ascii_alphabetic()
        && matches!(host.as_bytes()[1], b':' | b'|');
    host.is_empty() || drive || native_url_host(host).is_some()
}

// A URL without a special scheme. Only an authority can make it invalid.
fn native_url_opaque(rest: &str) -> bool {
    let Some(rest) = rest.strip_prefix("//") else {
        return true;
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let host_port = authority
        .rfind('@')
        .map_or(authority, |at| &authority[at + 1..]);
    if authority.contains('@') && host_port.is_empty() {
        return false;
    }
    let Some((host, port)) = native_url_host_port(host_port) else {
        return false;
    };
    if let Some(port) = port {
        // A port needs a host, and must fit in 16 bits.
        let digits = port.trim_start_matches('0');
        if host.is_empty()
            || !port.bytes().all(|b| b.is_ascii_digit())
            || digits.len() > 5
            || (!digits.is_empty() && digits.parse::<u32>().map_or(true, |p| p > 65535))
        {
            return false;
        }
    }
    if host.starts_with('[') {
        return native_url_ipv6(&host[1..host.len() - 1]).is_some();
    }
    // Only the forbidden host code points refuse an opaque host; other
    // controls and DEL are allowed there, unlike in a domain.
    !host.bytes().any(|b| {
        b == 0
            || matches!(
                b,
                b' ' | b'#'
                    | b'/'
                    | b':'
                    | b'<'
                    | b'>'
                    | b'?'
                    | b'@'
                    | b'['
                    | b'\\'
                    | b']'
                    | b'^'
                    | b'|'
            )
    })
}

fn native_url_host_port(text: &str) -> Option<(&str, Option<&str>)> {
    if text.starts_with('[') {
        let close = text.find(']')?;
        let rest = &text[close + 1..];
        return match rest.strip_prefix(':') {
            Some(port) => Some((&text[..=close], Some(port))),
            None if rest.is_empty() => Some((&text[..=close], None)),
            None => None,
        };
    }
    Some(match text.find(':') {
        Some(colon) => (&text[..colon], Some(&text[colon + 1..])),
        None => (text, None),
    })
}

fn native_url_host(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    if let Some(inner) = text.strip_prefix('[') {
        let inner = inner.strip_suffix(']')?;
        return Some(format!("[{}]", native_url_ipv6(inner)?));
    }
    let domain: std::borrow::Cow<'_, str> = if !text.as_bytes().contains(&b'%') && text.is_ascii() {
        if text.bytes().any(|b| b.is_ascii_uppercase()) {
            std::borrow::Cow::Owned(text.to_ascii_lowercase())
        } else {
            std::borrow::Cow::Borrowed(text)
        }
    } else {
        let decoded = native_url_percent_decode(text);
        let domain = String::from_utf8(decoded).ok()?;
        if domain.is_ascii() {
            std::borrow::Cow::Owned(domain.to_ascii_lowercase())
        } else {
            std::borrow::Cow::Owned(native_url_domain_to_ascii(&domain)?)
        }
    };
    let domain_ref = domain.as_ref();
    if domain_ref.is_empty()
        || domain_ref.bytes().any(|b| {
            b <= 0x20
                || b == 0x7f
                || matches!(
                    b,
                    b'#' | b'%'
                        | b'/'
                        | b':'
                        | b'<'
                        | b'>'
                        | b'?'
                        | b'@'
                        | b'['
                        | b'\\'
                        | b']'
                        | b'^'
                        | b'|'
                )
        })
    {
        return None;
    }
    if domain_ref
        .split('.')
        .any(|label| label.starts_with("xn--") && native_url_punycode(&label[4..]).is_none())
    {
        return None;
    }
    if !native_url_bidi(domain_ref) {
        return None;
    }
    if native_url_ends_in_number(domain_ref) {
        return native_url_ipv4(domain_ref);
    }
    Some(domain.into_owned())
}

// A small part of IDNA ToASCII for a host that is not ASCII after
// percent-decoding: full stops and fullwidth ASCII map to ASCII, letters
// lowercase, and each label that is still not ASCII becomes Punycode. Full
// IDNA needs Unicode mapping and normalization tables the native runtime does
// not carry, so a host with a combining mark, which normalization could
// change, is refused rather than encoded differently from the TS target.
fn native_url_domain_to_ascii(domain: &str) -> Option<String> {
    // Characters IDNA maps through compatibility tables (ligatures, width
    // and presentation forms, letterlike and enclosed symbols, superscripts,
    // math letters and similar) are refused: encoding them unmapped would
    // name a different host than the TS target.
    let compatibility = |c: char| {
        matches!(c as u32,
            0x00aa | 0x00b2 | 0x00b3 | 0x00b5 | 0x00b9 | 0x00ba | 0x00bc..=0x00be
            | 0x0132 | 0x0133 | 0x013f | 0x0140 | 0x0149 | 0x017f | 0x01c4..=0x01cc
            | 0x01f1..=0x01f3 | 0x02b0..=0x02ff | 0x1d2c..=0x1dbf | 0x2000..=0x209f | 0x20a8 | 0x2100..=0x218f | 0x2460..=0x24ff | 0x2f00..=0x2fdf
            | 0x3000..=0x303f | 0x3200..=0x33ff | 0xf900..=0xfaff | 0xfb00..=0xfdff
            | 0xfe10..=0xfe1f | 0xfe30..=0xfe4f | 0xfe50..=0xfeff | 0xff00..=0xffef
            | 0x1d400..=0x1d7ff | 0x1f100..=0x1f2ff | 0x2f800..=0x2fa1f)
    };
    let mut mapped = String::new();
    for c in domain.chars() {
        match c as u32 {
            // IDNA ignores these: soft hyphen, combining grapheme joiner,
            // Mongolian variation selectors, zero width space, word joiner and
            // invisible operators, variation selectors and the BOM.
            0x00ad
            | 0x034f
            | 0x180b..=0x180d
            | 0x180f
            | 0x200b
            | 0x2060..=0x2064
            | 0xfe00..=0xfe0f
            | 0xfeff
            | 0x1bca0..=0x1bca3
            | 0xe0100..=0xe01ef => {}
            0x3002 | 0xff0e | 0xff61 => mapped.push('.'),
            0xff01..=0xff5e => mapped.push(
                char::from_u32(c as u32 - 0xfee0)
                    .unwrap()
                    .to_ascii_lowercase(),
            ),
            // Cherokee letters fold to the uppercase forms in IDNA.
            0x13a0..=0x13f5 => mapped.push(c),
            0x13f8..=0x13fd => mapped.push(char::from_u32(c as u32 - 8).unwrap()),
            0xab70..=0xabbf => mapped.push(char::from_u32(c as u32 - 0xab70 + 0x13a0).unwrap()),
            _ if compatibility(c) => return None,
            _ => mapped.extend(c.to_lowercase()),
        }
    }
    // Only scripts whose letters IDNA keeps as they are, once lowercased,
    // and which Unicode normalization never changes, are encoded natively.
    // Any other character could normalize to a different host on the TS
    // target, so it is refused.
    let stable = |c: char| {
        c.is_ascii()
            || matches!(c as u32,
                0x00c0..=0x00d6 | 0x00d8..=0x00f6 | 0x00f8..=0x017f | 0x0386 | 0x0388..=0x03ce
                | 0x0400..=0x0482 | 0x048a..=0x04ff | 0x05d0..=0x05ea | 0x0621..=0x063a
                | 0x0641..=0x064a | 0x0660..=0x0669 | 0x0679..=0x06d3 | 0x06d5
                | 0x06f0..=0x06f9 | 0x13a0..=0x13f5 | 0x2600..=0x27bf | 0x3041..=0x3096
                | 0x30a1..=0x30fa | 0x30fc | 0x4e00..=0x9fff | 0xac00..=0xd7a3
                | 0x1f300..=0x1faff)
    };
    if !mapped.chars().all(stable) {
        return None;
    }
    if mapped.chars().any(|c| {
        c.is_control()
            || c.is_whitespace()
            || matches!(c as u32,
                0x0300..=0x036f | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x20d0..=0x20ff | 0xfe20..=0xfe2f)
    }) {
        return None;
    }
    let labels = mapped
        .split('.')
        .map(|label| {
            if label.is_ascii() {
                Some(label.to_owned())
            } else {
                Some(format!("xn--{}", native_url_punycode_encode(label)?))
            }
        })
        .collect::<Option<Vec<_>>>()?;
    Some(labels.join("."))
}

// Encodes a label as Punycode (RFC 3492).
fn native_url_punycode_encode(label: &str) -> Option<String> {
    let (base, tmin, tmax, skew, damp) = (36u32, 1u32, 26u32, 38u32, 700u32);
    let adapt = |delta: u32, points: u32, first: bool| {
        let mut delta = if first { delta / damp } else { delta / 2 };
        delta += delta / points;
        let mut k = 0;
        while delta > ((base - tmin) * tmax) / 2 {
            delta /= base - tmin;
            k += base;
        }
        k + (base - tmin + 1) * delta / (delta + skew)
    };
    let digit = |d: u32| {
        (if d < 26 {
            b'a' + d as u8
        } else {
            b'0' + (d - 26) as u8
        }) as char
    };
    let input: Vec<u32> = label.chars().map(|c| c as u32).collect();
    let mut output: String = label.chars().filter(char::is_ascii).collect();
    let basic = output.len() as u32;
    let mut handled = basic;
    if basic > 0 {
        output.push('-');
    }
    let (mut n, mut delta, mut bias) = (128u32, 0u32, 72u32);
    while (handled as usize) < input.len() {
        let m = *input.iter().filter(|c| **c >= n).min()?;
        delta = delta.checked_add((m - n).checked_mul(handled + 1)?)?;
        n = m;
        for c in &input {
            if *c < n {
                delta = delta.checked_add(1)?;
            }
            if *c == n {
                let mut q = delta;
                let mut k = base;
                loop {
                    let t = if k <= bias {
                        tmin
                    } else if k >= bias + tmax {
                        tmax
                    } else {
                        k - bias
                    };
                    if q < t {
                        break;
                    }
                    output.push(digit(t + (q - t) % (base - t)));
                    q = (q - t) / (base - t);
                    k += base;
                }
                output.push(digit(q));
                bias = adapt(delta, handled + 1, handled == basic);
                delta = 0;
                handled += 1;
            }
        }
        delta += 1;
        n += 1;
    }
    Some(output)
}

// The IDNA Bidi rule (RFC 5893) for a domain with right-to-left text, as the
// Bun URL parser applies it. Characters are classed only for the scripts the
// native runtime encodes; any other right-to-left character is refused.
fn native_url_bidi(domain: &str) -> bool {
    #[derive(Clone, Copy, PartialEq)]
    enum Class {
        L,
        R,
        Al,
        En,
        An,
        Es,
        Et,
        Cs,
        Nsm,
        Bn,
        On,
    }
    let class = |c: char| -> Option<Class> {
        Some(match c as u32 {
            0x30..=0x39 => Class::En,
            0x2d => Class::Es,
            0x41..=0x5a | 0x61..=0x7a => Class::L,
            0x00..=0x7f => Class::On,
            0x05d0..=0x05ea | 0x05ef..=0x05f2 => Class::R,
            // Hebrew to Arabic Extended-A, from the Unicode Bidi_Class. IDNA
            // allows no host with one of these characters.
            0x0590
            | 0x05c8..=0x05cf
            | 0x05eb..=0x05ee
            | 0x05f5..=0x0605
            | 0x061c
            | 0x0675..=0x0678
            | 0x06dd
            | 0x070e..=0x070f
            | 0x074b..=0x074c
            | 0x07b2..=0x07bf
            | 0x07fb..=0x07fc
            | 0x082e..=0x082f
            | 0x083f
            | 0x085c..=0x085d
            | 0x085f
            | 0x086b..=0x086f
            | 0x088f..=0x0896
            | 0x08e2 => return None,
            0x0591..=0x05bd
            | 0x05bf
            | 0x05c1..=0x05c2
            | 0x05c4..=0x05c5
            | 0x05c7
            | 0x0610..=0x061a
            | 0x064b..=0x065f
            | 0x0670
            | 0x06d6..=0x06dc
            | 0x06df..=0x06e4
            | 0x06e7..=0x06e8
            | 0x06ea..=0x06ed
            | 0x0711
            | 0x0730..=0x074a
            | 0x07a6..=0x07b0
            | 0x07eb..=0x07f3
            | 0x07fd
            | 0x0816..=0x0819
            | 0x081b..=0x0823
            | 0x0825..=0x0827
            | 0x0829..=0x082d
            | 0x0859..=0x085b
            | 0x0897..=0x089f
            | 0x08ca..=0x08e1
            | 0x08e3..=0x08ff => Class::Nsm,
            0x0660..=0x0669 | 0x066b..=0x066c => Class::An,
            0x06f0..=0x06f9 => Class::En,
            0x0609..=0x060a | 0x066a => Class::Et,
            0x060c => Class::Cs,
            0x0606..=0x0607 | 0x060e..=0x060f | 0x06de | 0x06e9 | 0x07f6..=0x07f9 => Class::On,
            0x0600..=0x07bf | 0x0860..=0x08c9 => Class::Al,
            0x0590..=0x085f => Class::R,
            0x200c..=0x200d => Class::Bn,
            0xfb1d..=0xfdff | 0xfe70..=0xfeff | 0x10800..=0x10fff | 0x1e800..=0x1efff => {
                return None
            }
            0x2600..=0x27bf | 0x1f300..=0x1faff => Class::On,
            _ => Class::L,
        })
    };
    let mut labels = Vec::new();
    for label in domain.split('.').filter(|label| !label.is_empty()) {
        let text = match label.strip_prefix("xn--") {
            Some(encoded) => match native_url_punycode(encoded) {
                Some(decoded) => decoded,
                None => return false,
            },
            None => label.to_owned(),
        };
        if !native_url_joiners(&text) {
            return false;
        }
        match text.chars().map(class).collect::<Option<Vec<_>>>() {
            // No label starts with a mark.
            Some(classes) if classes.first() == Some(&Class::Nsm) => return false,
            Some(classes) => labels.push(classes),
            None => return false,
        }
    }
    let bidi = labels
        .iter()
        .flatten()
        .any(|class| matches!(class, Class::R | Class::Al | Class::An));
    if !bidi {
        return true;
    }
    labels.iter().all(|classes| {
        // Marks at the end belong to the character before them.
        let last = classes.iter().rfind(|class| **class != Class::Nsm);
        match classes.first() {
            Some(Class::R | Class::Al) => {
                let allowed = classes.iter().all(|class| *class != Class::L);
                let last = matches!(last, Some(Class::R | Class::Al | Class::En | Class::An));
                let numbers = !(classes.contains(&Class::En) && classes.contains(&Class::An));
                allowed && last && numbers
            }
            Some(Class::L) => {
                let allowed = classes
                    .iter()
                    .all(|class| !matches!(class, Class::R | Class::Al | Class::An));
                allowed && matches!(last, Some(Class::L | Class::En))
            }
            _ => false,
        }
    })
}

// A zero width joiner or non-joiner needs a character before it that joins or
// is a virama (RFC 5892, appendix A). Between Hebrew and basic Arabic letters,
// only a non-joiner that separates two that would join is valid. Other scripts
// are not checked, so a valid host is never refused.
fn native_url_joiners(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let mark = |c: &&char| !matches!(**c as u32, 0x0591..=0x05bd | 0x05bf | 0x05c1..=0x05c2 | 0x05c4..=0x05c5 | 0x05c7 | 0x0610..=0x061a | 0x064b..=0x065f | 0x0670 | 0x06d6..=0x06dc | 0x06df..=0x06e4 | 0x06e7..=0x06e8 | 0x06ea..=0x06ed);
    let checked = |c: char| matches!(c as u32, 0x0590..=0x06ff | 0x200c..=0x200d);
    let other = |c: char| c as u32 >= 0x0300 && !checked(c);
    chars.iter().enumerate().all(|(at, c)| {
        if !matches!(*c as u32, 0x200c..=0x200d) {
            return true;
        }
        let Some(before) = chars[..at].iter().rfind(mark) else {
            return false;
        };
        let after = chars[at + 1..].iter().find(mark);
        if checked(*before) {
            *c as u32 == 0x200c
                && native_url_joins(*before) == Some(true)
                && after.is_some_and(|c| other(*c) || native_url_joins(*c).is_some())
        } else {
            other(*before)
        }
    })
}

// Whether an Arabic letter joins the next one, for a letter that joins the one
// before it (Unicode Joining_Type D and R).
fn native_url_joins(c: char) -> Option<bool> {
    match c as u32 {
        0x0622..=0x0625
        | 0x0627
        | 0x0629
        | 0x062f..=0x0632
        | 0x0648
        | 0x0671..=0x0673
        | 0x0675..=0x0677
        | 0x0688..=0x0699
        | 0x06c0
        | 0x06c3..=0x06cb
        | 0x06cd
        | 0x06cf
        | 0x06d2..=0x06d3
        | 0x06d5
        | 0x06ee..=0x06ef => Some(false),
        0x0620
        | 0x0626
        | 0x0628
        | 0x062a..=0x062e
        | 0x0633..=0x063f
        | 0x0641..=0x0647
        | 0x0649..=0x064a
        | 0x066e..=0x066f
        | 0x0678..=0x0687
        | 0x069a..=0x06bf
        | 0x06c1..=0x06c2
        | 0x06cc
        | 0x06ce
        | 0x06d0..=0x06d1
        | 0x06fa..=0x06fc
        | 0x06ff => Some(true),
        _ => None,
    }
}

// Decodes a Punycode label (RFC 3492). As in the Bun URL parser, a label that
// fails to decode, decodes to nothing but ASCII, or decodes to a control or
// space, is not a valid host. Full IDNA validation (mapping and
// normalization) is not done natively.
fn native_url_punycode(input: &str) -> Option<String> {
    let (base, tmin, tmax, skew, damp) = (36u32, 1u32, 26u32, 38u32, 700u32);
    let adapt = |delta: u32, points: u32, first: bool| {
        let mut delta = if first { delta / damp } else { delta / 2 };
        delta += delta / points;
        let mut k = 0;
        while delta > ((base - tmin) * tmax) / 2 {
            delta /= base - tmin;
            k += base;
        }
        k + (base - tmin + 1) * delta / (delta + skew)
    };
    let (basic, rest) = match input.rfind('-') {
        Some(dash) => (&input[..dash], &input[dash + 1..]),
        None => ("", input),
    };
    let mut output: Vec<char> = basic.chars().collect();
    let (mut n, mut i, mut bias) = (128u32, 0u32, 72u32);
    let mut digits = rest.bytes().peekable();
    while digits.peek().is_some() {
        let (previous, mut weight, mut k) = (i, 1u32, base);
        loop {
            let digit = match digits.next()? {
                b @ b'a'..=b'z' => (b - b'a') as u32,
                b @ b'0'..=b'9' => (b - b'0') as u32 + 26,
                _ => return None,
            };
            i = i.checked_add(digit.checked_mul(weight)?)?;
            let t = if k <= bias {
                tmin
            } else if k >= bias + tmax {
                tmax
            } else {
                k - bias
            };
            if digit < t {
                break;
            }
            weight = weight.checked_mul(base - t)?;
            k += base;
        }
        let points = output.len() as u32 + 1;
        bias = adapt(i - previous, points, previous == 0);
        n = n.checked_add(i / points)?;
        i %= points;
        // A decoded label holds no ASCII, controls or spaces. Other IDNA
        // mappings are not checked, so a valid host is never refused.
        let c =
            char::from_u32(n).filter(|c| !c.is_ascii() && !c.is_control() && !c.is_whitespace())?;
        output.insert(i as usize, c);
        i += 1;
    }
    let decoded: String = output.into_iter().collect();
    (!decoded.is_ascii()).then_some(decoded)
}

fn native_url_ends_in_number(domain: &str) -> bool {
    let trimmed = domain.strip_suffix('.').unwrap_or(domain);
    if trimmed.is_empty() {
        return false;
    }
    let last = trimmed.rsplit('.').next().unwrap_or("");
    if !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    let hex = last.strip_prefix("0x").or_else(|| last.strip_prefix("0X"));
    hex.is_some_and(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn native_url_ipv4_number(text: &str) -> Option<u64> {
    if text.is_empty() {
        return None;
    }
    let (digits, radix) =
        if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
            (hex, 16)
        } else if text.len() > 1 && text.starts_with('0') {
            (&text[1..], 8)
        } else {
            (text, 10)
        };
    if digits.is_empty() {
        return Some(0);
    }
    if !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    // Any value above 2^32 fails, so saturation keeps the comparison exact.
    Some(digits.chars().fold(0u64, |value, c| {
        value
            .saturating_mul(radix as u64)
            .saturating_add(c.to_digit(radix).unwrap() as u64)
            .min(1 << 40)
    }))
}

fn native_url_ipv4(domain: &str) -> Option<String> {
    let mut parts: Vec<&str> = domain.split('.').collect();
    if parts.last() == Some(&"") {
        parts.pop();
    }
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    let numbers = parts
        .iter()
        .map(|part| native_url_ipv4_number(part))
        .collect::<Option<Vec<_>>>()?;
    let (last, leading) = numbers.split_last().unwrap();
    if leading.iter().any(|n| *n > 255) || *last >= 256u64.pow(5 - numbers.len() as u32) {
        return None;
    }
    let mut address = *last;
    for (index, n) in leading.iter().enumerate() {
        address += n * 256u64.pow(3 - index as u32);
    }
    Some(
        (0..4)
            .map(|i| ((address >> (24 - 8 * i)) & 255).to_string())
            .collect::<Vec<_>>()
            .join("."),
    )
}

fn native_url_ipv6(text: &str) -> Option<String> {
    let mut pieces = [0u16; 8];
    let bytes = text.as_bytes();
    let (mut index, mut pointer, mut compress) = (0usize, 0usize, None);
    if bytes.first() == Some(&b':') {
        if bytes.get(1) != Some(&b':') {
            return None;
        }
        index = 2;
        pointer = 1;
        compress = Some(1);
    }
    while index < bytes.len() {
        if pointer == 8 {
            return None;
        }
        if bytes[index] == b':' {
            if compress.is_some() {
                return None;
            }
            index += 1;
            pointer += 1;
            compress = Some(pointer);
            continue;
        }
        let (mut value, mut length) = (0u16, 0);
        while length < 4 && index < bytes.len() && bytes[index].is_ascii_hexdigit() {
            value = value * 16 + (bytes[index] as char).to_digit(16).unwrap() as u16;
            index += 1;
            length += 1;
        }
        if index < bytes.len() && bytes[index] == b'.' {
            if length == 0 || pointer > 6 {
                return None;
            }
            index -= length;
            let mut seen = 0;
            while index < bytes.len() {
                let mut part: Option<u16> = None;
                if seen > 0 {
                    if bytes[index] == b'.' && seen < 4 {
                        index += 1;
                    } else {
                        return None;
                    }
                }
                if index >= bytes.len() || !bytes[index].is_ascii_digit() {
                    return None;
                }
                while index < bytes.len() && bytes[index].is_ascii_digit() {
                    let digit = (bytes[index] - b'0') as u16;
                    part = match part {
                        None => Some(digit),
                        Some(0) => return None,
                        Some(previous) => Some(previous * 10 + digit),
                    };
                    if part? > 255 {
                        return None;
                    }
                    index += 1;
                }
                pieces[pointer] = pieces[pointer] * 256 + part?;
                seen += 1;
                if seen == 2 || seen == 4 {
                    pointer += 1;
                }
            }
            if seen != 4 {
                return None;
            }
            break;
        }
        if index < bytes.len() && bytes[index] == b':' {
            index += 1;
            if index >= bytes.len() {
                return None;
            }
        } else if index < bytes.len() {
            return None;
        }
        pieces[pointer] = value;
        pointer += 1;
    }
    if let Some(compress) = compress {
        let mut swaps = pointer - compress;
        pointer = 7;
        while pointer != 0 && swaps > 0 {
            pieces.swap(pointer, compress + swaps - 1);
            pointer -= 1;
            swaps -= 1;
        }
    } else if pointer != 8 {
        return None;
    }
    // The longest run of two or more zero pieces is written as `::`.
    let (mut best, mut best_length, mut start) = (None, 1, None);
    for (i, piece) in pieces.iter().enumerate() {
        if *piece == 0 {
            let first = *start.get_or_insert(i);
            if i + 1 - first > best_length {
                best = Some(first);
                best_length = i + 1 - first;
            }
        } else {
            start = None;
        }
    }
    let mut output = String::new();
    let mut i = 0;
    while i < 8 {
        if Some(i) == best {
            output.push_str(if i == 0 { "::" } else { ":" });
            i += best_length;
            continue;
        }
        output.push_str(&format!("{:x}", pieces[i]));
        if i != 7 {
            output.push(':');
        }
        i += 1;
    }
    Some(output)
}

fn native_url_percent_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let (Some(high), Some(low)) = (
                bytes.get(i + 1).and_then(|b| (*b as char).to_digit(16)),
                bytes.get(i + 2).and_then(|b| (*b as char).to_digit(16)),
            ) {
                output.push((high * 16 + low) as u8);
                i += 3;
                continue;
            }
        }
        output.push(bytes[i]);
        i += 1;
    }
    output
}

fn native_url_encode(output: &mut String, text: &str, encode: impl Fn(u8) -> bool) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let bytes = text.as_bytes();
    let mut start = 0;
    for (index, &byte) in bytes.iter().enumerate() {
        if encode(byte) {
            if start < index {
                output.push_str(&text[start..index]);
            }
            output.push('%');
            output.push(HEX[(byte >> 4) as usize] as char);
            output.push(HEX[(byte & 0x0f) as usize] as char);
            start = index + 1;
        }
    }
    if start < text.len() {
        output.push_str(&text[start..]);
    }
}

fn native_url_path_needs_encode(b: u8) -> bool {
    b < 0x21
        || b > 0x7e
        || matches!(
            b,
            b'"' | b'#' | b'<' | b'>' | b'?' | b'^' | b'`' | b'{' | b'}'
        )
}

fn native_url_is_double_dot(part: &str) -> bool {
    part == ".."
        || part.eq_ignore_ascii_case(".%2e")
        || part.eq_ignore_ascii_case("%2e.")
        || part.eq_ignore_ascii_case("%2e%2e")
}

fn native_url_is_single_dot(part: &str) -> bool {
    part == "." || part.eq_ignore_ascii_case("%2e")
}

fn native_url_push_path(output: &mut String, path: &str) {
    if path.is_empty() {
        output.push('/');
        return;
    }
    if path.starts_with('/')
        && !path
            .bytes()
            .any(|b| b == b'\\' || native_url_path_needs_encode(b))
        && !path[1..]
            .split('/')
            .any(|part| native_url_is_single_dot(part) || native_url_is_double_dot(part))
    {
        output.push_str(path);
        return;
    }
    let mut segments: Vec<&str> = Vec::new();
    let mut iter = path.split(['/', '\\']).peekable();
    // Skip the empty prefix before a leading separator when one is present.
    let first = iter.next();
    if iter.peek().is_none() {
        if let Some(only) = first {
            if !native_url_is_single_dot(only) && !native_url_is_double_dot(only) {
                segments.push(only);
            } else {
                segments.push("");
            }
        }
    } else {
        while let Some(part) = iter.next() {
            let last = iter.peek().is_none();
            if native_url_is_double_dot(part) {
                segments.pop();
                if last {
                    segments.push("");
                }
            } else if native_url_is_single_dot(part) {
                if last {
                    segments.push("");
                }
            } else {
                segments.push(part);
            }
        }
    }
    if segments.is_empty() {
        output.push('/');
        return;
    }
    for segment in segments {
        output.push('/');
        native_url_encode(output, segment, native_url_path_needs_encode);
    }
}

#[cfg(test)]
mod http_url_tests {
    use super::*;

    fn href(input: &str) -> Option<String> {
        match native_url_parse(input)? {
            NativeHttpUrl::Http { href, .. } => Some(href),
            NativeHttpUrl::Other(scheme) => Some(format!("other {scheme}")),
            NativeHttpUrl::WebSocket { href, .. } => {
                Some(format!("other {}", href.split(':').next().unwrap_or("")))
            }
        }
    }

    #[test]
    fn urls_serialize_like_the_whatwg_parser() {
        for (input, expected) in [
            ("http://Example.COM", Some("http://example.com/")),
            ("HTTPS://example.com:443/a", Some("https://example.com/a")),
            ("http://example.com:0080/", Some("http://example.com/")),
            ("http://example.com:8080", Some("http://example.com:8080/")),
            ("http:example.com/x", Some("http://example.com/x")),
            ("http:\\\\example.com\\a\\b", Some("http://example.com/a/b")),
            ("  http://a/\tb\n ", Some("http://a/b")),
            ("http://a/b/../c/./d/..", Some("http://a/c/")),
            ("http://a/%2e%2E/x/%2E", Some("http://a/x/")),
            ("http://a/a b?c d'e", Some("http://a/a%20b?c%20d%27e")),
            ("http://a/?", Some("http://a/?")),
            ("http://a/#", Some("http://a/#")),
            ("http://0x7f.1/", Some("http://127.0.0.1/")),
            ("http://2130706433", Some("http://127.0.0.1/")),
            ("http://[0:0::1]:81/", Some("http://[::1]:81/")),
            ("http://[1:0:0:2::3:0]/", Some("http://[1::2:0:0:3:0]/")),
            (
                "http://[::ffff:192.168.0.1]/",
                Some("http://[::ffff:c0a8:1]/"),
            ),
            ("http://@a/", Some("http://a/")),
            ("http://example.com:65536/", None),
            ("http://exa mple.com/", None),
            ("http://", None),
            ("http://a:b/", None),
            ("http://256.0.0.1/", None),
            ("http://[1::2::3]/", None),
            ("http://%41.com/", Some("http://a.com/")),
            ("http://%C3%A9.com/", Some("http://xn--9ca.com/")),
            ("http://%C3%89.com/", Some("http://xn--9ca.com/")),
            ("http://%EF%BD%81.com/", Some("http://a.com/")),
            ("http://a%E3%80%82b/", Some("http://a.b/")),
            ("http://%E2%98%83.com/", Some("http://xn--n3h.com/")),
            ("http://%F0%9F%92%A9.la/", Some("http://xn--ls8h.la/")),
            ("http://M%C3%BCnchen.DE/", Some("http://xn--mnchen-3ya.de/")),
            (
                "http://%E4%BE%8B%E3%81%88.jp/",
                Some("http://xn--r8jz45g.jp/"),
            ),
            ("http://%E1%8E%A0.com/", Some("http://xn--58d.com/")),
            ("http://%EA%AD%B0.com/", Some("http://xn--58d.com/")),
            ("http://%C3%9F.com/", Some("http://xn--zca.com/")),
            ("http://%CF%82.com/", Some("http://xn--3xa.com/")),
            (
                "http://%E6%97%A5%E6%9C%AC.com/",
                Some("http://xn--wgv71a.com/"),
            ),
            ("http://a%C2%AD.com/", Some("http://a.com/")),
            ("http://%EF%BC%A1.com/", Some("http://a.com/")),
            ("http://a%EF%B8%8F.com/", Some("http://a.com/")),
            ("http://a%E2%80%8B.com/", Some("http://a.com/")),
            ("http://a%CD%8F.com/", Some("http://a.com/")),
            ("http://a%E2%80%8D.com/", None),
            ("http://%E0%A5%98.com/", None),
            ("http://xn--a-0hc.com/", None),
            ("http://a%D7%90.com/", None),
            ("http://1%D7%90.com/", None),
            ("http://%D7%90%D7%91.1a.com/", None),
            ("http://%D7%90%D7%91.com/", Some("http://xn--4dbc.com/")),
            ("http://%D7%90%D7%91.a.com/", Some("http://xn--4dbc.a.com/")),
            ("http://%D7%901.com/", Some("http://xn--1-zhc.com/")),
            ("http://%D8%A8%D8%AA.com/", Some("http://xn--ngbe.com/")),
            ("http://%D7%90-%D7%91.com/", Some("http://xn----zhce.com/")),
            // Persian and Urdu letters, extended digits, marks and a zero
            // width non-joiner.
            ("http://xn--mgba3gch31f/", Some("http://xn--mgba3gch31f/")),
            (
                "http://xn--mgbai9azgqp6j/",
                Some("http://xn--mgbai9azgqp6j/"),
            ),
            (
                "http://xn--mgba3a4f16a.ir/",
                Some("http://xn--mgba3a4f16a.ir/"),
            ),
            ("http://xn--ngbc5azdtcb/", Some("http://xn--ngbc5azdtcb/")),
            (
                "http://xn--mgba3a4f16a7g/",
                Some("http://xn--mgba3a4f16a7g/"),
            ),
            (
                "http://xn--mgba3gch31f060k/",
                Some("http://xn--mgba3gch31f060k/"),
            ),
            (
                "http://%D9%BE%D8%A7%DA%A9%D8%B3%D8%AA%D8%A7%D9%86/",
                Some("http://xn--mgbai9azgqp6j/"),
            ),
            (
                "http://%D8%A7%DB%8C%D8%B1%D8%A7%D9%86%DB%B1/",
                Some("http://xn--mgba3a4f16a7g/"),
            ),
            // A digit or a mark first, and joiners with nothing to separate.
            ("http://xn--1-zmca3b2g59a/", None),
            ("http://xn--ngb9e/", None),
            ("http://xn--mgbc799q/", None),
            ("http://xn--ngba000r/", None),
            ("http://xn--ab-j1t/", None),
            ("http://xn--ngb2cx87i/", None),
            ("http://xn--ngb1cy87i/", None),
            ("http://xn--ngba799qa/", None),
            ("http://xn--ngba08c281f/", None),
            ("http://xn--ngba7iz95i/", Some("http://xn--ngba7iz95i/")),
            ("http://%E0%B8%81.com/", None),
            // Compatibility mappings need IDNA tables; they are refused.
            ("http://%EF%AC%83.com/", None),
            ("http://%E2%91%A0.com/", None),
            ("http://%E2%84%8C.com/", None),
            ("http://%F0%9D%90%80.com/", None),
            ("http://%C2%B2.com/", None),
            ("http://%C5%BF.com/", None),
            ("http://%EF%BD%B1.com/", None),
            ("http://%FF.com/", None),
            ("http://%C2%A0.com/", None),
            // Normalization would compose this; it is refused natively.
            ("http://e%CC%81.com/", None),
            ("http://xn--9ca.com/", Some("http://xn--9ca.com/")),
            (
                "http://XN--MNCHEN-3YA.de/",
                Some("http://xn--mnchen-3ya.de/"),
            ),
            ("http://xn--ls8h.la/", Some("http://xn--ls8h.la/")),
            ("http://xn--58d.com/", Some("http://xn--58d.com/")),
            ("http://xn--a.com/", None),
            ("http://xn--.com/", None),
            ("http://xn--abc-.com/", None),
            ("http://xn--zz/", None),
            ("mailto:a@b", Some("other mailto")),
            ("ftp://a/", Some("other ftp")),
            ("ftp://", None),
            ("1http://a/", None),
            ("example.com", None),
            ("http://a/^", Some("http://a/%5E")),
            ("file://[invalid]/", None),
            ("file://a:80/", None),
            ("file://u@a/", None),
            ("file://C:/x", Some("other file")),
            ("file:///x", Some("other file")),
            ("file://host/x", Some("other file")),
            ("foo://a:99999999999999999999/", None),
            ("foo://:1/", None),
            ("foo://a:1/", Some("other foo")),
            ("foo:///x", Some("other foo")),
            ("foo://a\u{7f}b/", Some("other foo")),
            ("foo://a\u{1}b/", Some("other foo")),
            ("foo://a%zzb/", Some("other foo")),
            ("foo://a\0b/", None),
            ("foo://a^b/", None),
            ("http://a/{x}|`y`", Some("http://a/%7Bx%7D|%60y%60")),
            ("http://a?b#c d", Some("http://a/?b#c%20d")),
            ("http://09/", None),
            ("http://1.2.3.4.5/", None),
            ("http://a./", Some("http://a./")),
            ("http://0x/", Some("http://0.0.0.0/")),
            ("http://a/..", Some("http://a/")),
            ("http://a/./", Some("http://a/")),
            ("http://a:/", Some("http://a/")),
        ] {
            assert_eq!(href(input).as_deref(), expected, "{input}");
        }
    }

    #[test]
    fn credentials_and_fragments_are_reported() {
        let Some(NativeHttpUrl::Http {
            credentials,
            fragment,
            ..
        }) = native_url_parse("http://u:p@a/#x")
        else {
            panic!()
        };
        assert!(credentials && fragment);
        let Some(NativeHttpUrl::Http {
            credentials,
            fragment,
            ..
        }) = native_url_parse("http://:@a/#")
        else {
            panic!()
        };
        // An empty user name, password or fragment still counts.
        assert!(credentials && fragment);
        let Some(NativeHttpUrl::Http {
            credentials,
            fragment,
            ..
        }) = native_url_parse("http://a/?q")
        else {
            panic!()
        };
        assert!(!credentials && !fragment);
    }
}
