// Keep parsing, thread priority, and capture resets aligned with runtime/ts/src/regex.ts.
pub struct NativeRegex {
    instructions: Vec<NativeRegexInstruction>,
    start: usize,
    capture_count: usize,
    counter_count: usize,
    named: Vec<(String, usize)>,
    options: NativeRegexOptions,
}

impl TraceValue for NativeRegex {
    fn edges(&self, _: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        Ok(())
    }
}

#[derive(Clone, Copy, Default)]
struct NativeRegexOptions {
    case_insensitive: bool,
    multiline: bool,
    dot_matches_newline: bool,
}

#[derive(Clone, Copy)]
enum NativeRegexAssertion {
    Start,
    End,
    AbsoluteStart,
    AbsoluteEnd,
}

#[derive(Clone)]
enum NativeRegexProperty {
    Alphabetic,
    Whitespace,
    Categories(u32, u32),
}

#[derive(Clone)]
enum NativeRegexTerm {
    Range(u32, u32),
    Digit(bool),
    Space(bool),
    Word(bool),
    Property(NativeRegexProperty, bool),
}

#[derive(Clone)]
struct NativeRegexMatcher {
    terms: Vec<NativeRegexTerm>,
    negated: bool,
    dot: bool,
}

fn native_regex_category(scalar: char) -> u32 {
    native_unicode_range(native_unicode_data::GENERAL_CATEGORY, scalar, 28)
}

fn native_regex_alphabetic(scalar: char) -> bool {
    native_unicode_range(native_unicode_data::ALPHABETIC, scalar, 0) != 0
}

fn native_regex_whitespace(scalar: char) -> bool {
    native_unicode_range(native_unicode_data::WHITE_SPACE, scalar, 0) != 0
}

fn native_regex_property(name: &str) -> Option<NativeRegexProperty> {
    use NativeRegexProperty::*;
    let normalized: String = name
        .chars()
        .filter(|c| !matches!(c, '_' | '-' | ' '))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    Some(match normalized.as_str() {
        "alphabetic" => Alphabetic,
        "whitespace" => Whitespace,
        "uppercaseletter" | "lu" => Categories(0, 0),
        "lowercaseletter" | "ll" => Categories(1, 1),
        "titlecaseletter" | "lt" => Categories(2, 2),
        "modifierletter" | "lm" => Categories(3, 3),
        "otherletter" | "lo" => Categories(4, 4),
        "nonspacingmark" | "mn" => Categories(5, 5),
        "spacingmark" | "mc" => Categories(6, 6),
        "enclosingmark" | "me" => Categories(7, 7),
        "decimalnumber" | "nd" => Categories(8, 8),
        "letternumber" | "nl" => Categories(9, 9),
        "othernumber" | "no" => Categories(10, 10),
        "connectorpunctuation" | "pc" => Categories(11, 11),
        "dashpunctuation" | "pd" => Categories(12, 12),
        "openpunctuation" | "ps" => Categories(13, 13),
        "closepunctuation" | "pe" => Categories(14, 14),
        "initialpunctuation" | "pi" => Categories(15, 15),
        "finalpunctuation" | "pf" => Categories(16, 16),
        "otherpunctuation" | "po" => Categories(17, 17),
        "mathsymbol" | "sm" => Categories(18, 18),
        "currencysymbol" | "sc" => Categories(19, 19),
        "modifiersymbol" | "sk" => Categories(20, 20),
        "othersymbol" | "so" => Categories(21, 21),
        "spaceseparator" | "zs" => Categories(22, 22),
        "lineseparator" | "zl" => Categories(23, 23),
        "paragraphseparator" | "zp" => Categories(24, 24),
        "control" | "cc" => Categories(25, 25),
        "format" | "cf" => Categories(26, 26),
        "privateuse" | "co" => Categories(27, 27),
        "unassigned" | "cn" => Categories(28, 28),
        "letter" | "l" => Categories(0, 4),
        "mark" | "m" => Categories(5, 7),
        "number" | "n" => Categories(8, 10),
        "punctuation" | "p" => Categories(11, 17),
        "symbol" | "s" => Categories(18, 21),
        "separator" | "z" => Categories(22, 24),
        "other" | "c" => Categories(25, 28),
        _ => return None,
    })
}

fn native_regex_fold_equivalents(scalar: char) -> &'static [char] {
    static GROUPS: std::sync::OnceLock<BTreeMap<char, Vec<char>>> = std::sync::OnceLock::new();
    let groups = GROUPS.get_or_init(|| {
        let mut adjacency: BTreeMap<char, Vec<char>> = BTreeMap::new();
        for &(from, mapping) in native_text_case_data::SIMPLE_FOLD {
            let from = char::from_u32(from).unwrap();
            let to = char::from_u32(mapping[0]).unwrap();
            adjacency.entry(from).or_default().push(to);
            adjacency.entry(to).or_default().push(from);
        }
        let mut groups = BTreeMap::new();
        for &point in adjacency.keys() {
            if groups.contains_key(&point) {
                continue;
            }
            let mut group = vec![point];
            let mut cursor = 0;
            while cursor < group.len() {
                for &next in &adjacency[&group[cursor]] {
                    if !group.contains(&next) {
                        group.push(next);
                    }
                }
                cursor += 1;
            }
            for &member in &group {
                groups.insert(member, group.clone());
            }
        }
        groups
    });
    groups.get(&scalar).map_or(&[], Vec::as_slice)
}

fn native_regex_line_terminator(scalar: char) -> bool {
    matches!(scalar, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

impl NativeRegexMatcher {
    fn matches(&self, scalar: char, options: NativeRegexOptions) -> bool {
        if self.dot {
            return options.dot_matches_newline || !native_regex_line_terminator(scalar);
        }
        let folded = if options.case_insensitive {
            native_regex_fold_equivalents(scalar)
        } else {
            &[]
        };
        let equivalents = if folded.is_empty() {
            std::slice::from_ref(&scalar)
        } else {
            folded
        };
        let matched = self.terms.iter().any(|term| {
            let negated = match term {
                NativeRegexTerm::Range(_, _) => false,
                NativeRegexTerm::Digit(n)
                | NativeRegexTerm::Space(n)
                | NativeRegexTerm::Word(n)
                | NativeRegexTerm::Property(_, n) => *n,
            };
            let matched = equivalents.iter().any(|&point| match term {
                NativeRegexTerm::Range(start, end) => (*start..=*end).contains(&(point as u32)),
                NativeRegexTerm::Digit(_) => point.is_ascii_digit(),
                NativeRegexTerm::Space(_) => native_regex_whitespace(point),
                NativeRegexTerm::Word(_) => {
                    native_regex_alphabetic(point)
                        || matches!(native_regex_category(point), 5..=8 | 11)
                }
                NativeRegexTerm::Property(property, _) => match property {
                    NativeRegexProperty::Alphabetic => native_regex_alphabetic(point),
                    NativeRegexProperty::Whitespace => native_regex_whitespace(point),
                    NativeRegexProperty::Categories(start, end) => {
                        (*start..=*end).contains(&native_regex_category(point))
                    }
                },
            });
            matched != negated
        });
        matched != self.negated
    }
}

fn native_regex_record(fields: Vec<(&'static str, V)>) -> V {
    V::Record(Shared::new(
        fields
            .into_iter()
            .map(|(key, value)| (key.into(), value))
            .collect(),
    ))
}

fn native_regex_compile(options: NativeRegexOptions, pattern: &str) -> V {
    let mut parser = NativeRegexParser::new(pattern);
    match parser.parse() {
        Err(error) => native_left(error.value()),
        Ok(node) => {
            let mut regex = NativeRegex {
                instructions: vec![],
                start: 0,
                capture_count: parser.captures,
                counter_count: 0,
                named: parser.named,
                options,
            };
            let fragment = regex.compile_node(&node);
            let accept = regex.emit(NativeRegexInstruction::Accept);
            regex.patch(fragment.exits, accept);
            regex.start = fragment.start;
            native_right(V::Regex(Shared::new(regex)))
        }
    }
}

enum NativeRegexBoundaries {
    Ascii,
    Offsets(Vec<usize>),
}

impl NativeRegexBoundaries {
    fn from_text(text: &str) -> Self {
        if text.is_ascii() {
            Self::Ascii
        } else {
            let mut boundaries: Vec<_> = text.char_indices().map(|s| s.0).collect();
            boundaries.push(text.len());
            Self::Offsets(boundaries)
        }
    }

    fn byte(&self, scalar: usize) -> usize {
        match self {
            Self::Ascii => scalar,
            Self::Offsets(offsets) => offsets[scalar],
        }
    }
}

fn native_regex_capture(
    text: &str,
    boundaries: &NativeRegexBoundaries,
    start: usize,
    end: usize,
) -> V {
    let (start, end) = (boundaries.byte(start), boundaries.byte(end));
    native_regex_record(vec![
        (
            "span",
            native_regex_record(vec![
                ("start", V::Int(start as i64)),
                ("end", V::Int(end as i64)),
            ]),
        ),
        ("text", V::text(&text[start..end])),
    ])
}

fn native_regex_public_match(
    regex: &NativeRegex,
    text: &str,
    boundaries: &NativeRegexBoundaries,
    matched: NativeRegexMatch,
) -> V {
    let whole = native_regex_capture(text, boundaries, matched.start, matched.end);
    let captures: Vec<_> = matched
        .captures
        .chunks_exact(2)
        .map(|slots| match (slots[0], slots[1]) {
            (Some(start), Some(end)) => V::adt(
                "std/prelude::Just",
                native_regex_capture(text, boundaries, start, end),
            ),
            _ => V::adt("std/prelude::Nothing", V::Unit),
        })
        .collect();
    let mut named = native_map_operation("std/map::empty", vec![], vec![V::Unit]);
    if !regex.named.is_empty() {
        let dictionaries = vec![
            native_operator_dictionary("std/string::Eq"),
            native_hash_dictionary("std/string::Hash"),
        ];
        for (name, index) in &regex.named {
            named = native_map_operation(
                "std/map::insert",
                dictionaries.clone(),
                vec![V::text(name), captures[*index].clone(), named],
            );
        }
    }
    native_regex_record(vec![
        ("span", whole.field("span")),
        ("text", whole.field("text")),
        ("captures", V::Array(Shared::new(captures))),
        ("named", named),
    ])
}

pub fn native_regex_operation(name: &str, arguments: Vec<V>) -> V {
    match (name, arguments.as_slice()) {
        ("std/regex::defaultOptions", [V::Unit]) => native_regex_record(vec![
            ("caseInsensitive", V::Bool(false)),
            ("multiline", V::Bool(false)),
            ("dotMatchesNewline", V::Bool(false)),
        ]),
        ("std/regex::compile", [pattern]) => {
            native_regex_compile(NativeRegexOptions::default(), native_text(pattern))
        }
        ("std/regex::compileWith", [options, pattern]) => native_regex_compile(
            NativeRegexOptions {
                case_insensitive: options.field("caseInsensitive").boolean(),
                multiline: options.field("multiline").boolean(),
                dot_matches_newline: options.field("dotMatchesNewline").boolean(),
            },
            native_text(pattern),
        ),
        ("std/regex::isMatch" | "std/regex::find", [V::Regex(regex), text]) => {
            let text = native_text(text);
            let chars: Vec<char> = text.chars().collect();
            let matched = regex.get().find(&chars);
            if name == "std/regex::isMatch" {
                return V::Bool(matched.is_some());
            }
            match matched {
                Some(matched) => V::adt(
                    "std/prelude::Just",
                    native_regex_public_match(
                        regex.get(),
                        text,
                        &NativeRegexBoundaries::from_text(text),
                        matched,
                    ),
                ),
                None => V::adt("std/prelude::Nothing", V::Unit),
            }
        }
        ("std/regex::findAll" | "std/regex::split", [V::Regex(regex), text]) => {
            let text = native_text(text);
            let boundaries = NativeRegexBoundaries::from_text(text);
            let chars: Vec<char> = text.chars().collect();
            let matches = regex.get().find_all(&chars);
            if name == "std/regex::findAll" {
                return V::Array(Shared::new(
                    matches
                        .into_iter()
                        .map(|matched| {
                            native_regex_public_match(regex.get(), text, &boundaries, matched)
                        })
                        .collect(),
                ));
            }
            let mut parts = Vec::with_capacity(matches.len() + 1);
            let mut previous = 0;
            for matched in matches {
                parts.push(V::text(&text[previous..boundaries.byte(matched.start)]));
                previous = boundaries.byte(matched.end);
            }
            parts.push(V::text(&text[previous..]));
            V::Array(Shared::new(parts))
        }
        (
            "std/regex::replaceAll" | "std/regex::replaceAllWith",
            [V::Regex(regex), replacement, text_val],
        ) => {
            let text = native_text(text_val);
            let boundaries = NativeRegexBoundaries::from_text(text);
            let chars: Vec<char> = text.chars().collect();
            let matches = regex.get().find_all(&chars);
            if matches.is_empty() {
                return text_val.clone();
            }
            let mut output = String::with_capacity(text.len());
            let mut previous = 0;
            for matched in matches {
                output.push_str(&text[previous..boundaries.byte(matched.start)]);
                previous = boundaries.byte(matched.end);
                if name == "std/regex::replaceAllWith" {
                    let value = replacement.apply(native_regex_public_match(
                        regex.get(),
                        text,
                        &boundaries,
                        matched,
                    ));
                    output.push_str(native_text(&value));
                } else {
                    output.push_str(native_text(replacement));
                }
            }
            output.push_str(&text[previous..]);
            V::string(output)
        }
        ("std/regex::escape", [text]) => {
            let source = native_text(text);
            let mut escaped = String::with_capacity(source.len());
            for scalar in source.chars() {
                match scalar {
                    '\\' | '.' | '^' | '$' | '|' | '?' | '*' | '+' | '(' | ')' | '[' | ']'
                    | '{' | '}' => {
                        escaped.push('\\');
                        escaped.push(scalar);
                    }
                    '\n' => escaped.push_str("\\n"),
                    '\r' => escaped.push_str("\\r"),
                    '\t' => escaped.push_str("\\t"),
                    '\0' => escaped.push_str("\\u{0}"),
                    _ => escaped.push(scalar),
                }
            }
            V::string(escaped)
        }
        _ => panic!("Rust ABI: unadmitted Regex operation or arguments"),
    }
}

// The standard instances of the std/regex records. Display and equality
// follow the TS runtime field by field: Show renders the matched text as is
// and Debug quotes it, and a record is never parenthesized as a payload.
fn native_regex_int(value: &V) -> i64 {
    let V::Int(value) = value else {
        panic!("Rust ABI: Regex record Int field")
    };
    *value
}

fn native_regex_bool_text(value: &V) -> &'static str {
    if value.boolean() {
        "True"
    } else {
        "False"
    }
}

fn native_regex_span_text(span: &V) -> String {
    format!(
        "RegexSpan {{ start: {}, end: {} }}",
        native_regex_int(&span.field("start")),
        native_regex_int(&span.field("end"))
    )
}

fn native_regex_string_display(debug: bool) -> V {
    native_primitive_display_dictionary(if debug {
        "Debug<std/prelude::String>"
    } else {
        "Show<std/prelude::String>"
    })
}

fn native_regex_text(dictionary: &V, method: &str, value: V) -> String {
    let V::Text(text) = dictionary.field(method).apply(value) else {
        panic!("Rust ABI: display method must return String")
    };
    text.get().as_str().to_owned()
}

fn native_regex_record_text(name: &str, value: &V, debug: bool) -> String {
    let method = if debug { "debug" } else { "show" };
    let string = native_regex_string_display(debug);
    match name {
        "std/regex::RegexSpan" => native_regex_span_text(value),
        "std/regex::RegexOptions" => format!(
            "RegexOptions {{ caseInsensitive: {}, multiline: {}, dotMatchesNewline: {} }}",
            native_regex_bool_text(&value.field("caseInsensitive")),
            native_regex_bool_text(&value.field("multiline")),
            native_regex_bool_text(&value.field("dotMatchesNewline"))
        ),
        "std/regex::RegexCapture" => format!(
            "RegexCapture {{ span: {}, text: {} }}",
            native_regex_span_text(&value.field("span")),
            native_regex_text(&string, method, value.field("text"))
        ),
        "std/regex::RegexMatch" => {
            let capture = native_regex_record_dictionary("std/regex::RegexCapture", method);
            let maybe = native_maybe_display_dictionary(capture, debug);
            let captures = native_array_display_dictionary(maybe.clone(), debug);
            let named =
                native_standard_display_dictionary("std/map", vec![string.clone(), maybe], debug);
            format!(
                "RegexMatch {{ span: {}, text: {}, captures: {}, named: {} }}",
                native_regex_span_text(&value.field("span")),
                native_regex_text(&string, method, value.field("text")),
                native_regex_text(&captures, method, value.field("captures")),
                native_regex_text(&named, method, value.field("named"))
            )
        }
        _ => panic!("Rust ABI: Regex record display identity"),
    }
}

fn native_regex_capture_equal(left: &V, right: &V) -> bool {
    native_regex_record_equal(
        "std/regex::RegexSpan",
        &left.field("span"),
        &right.field("span"),
    ) && native_text(&left.field("text")) == native_text(&right.field("text"))
}

fn native_regex_maybe_capture_equal(left: &V, right: &V) -> bool {
    match (
        left.tagged("std/prelude::Just"),
        right.tagged("std/prelude::Just"),
    ) {
        (true, true) => native_regex_capture_equal(&left.payload(), &right.payload()),
        (false, false) => true,
        _ => false,
    }
}

fn native_regex_record_equal(name: &str, left: &V, right: &V) -> bool {
    match name {
        "std/regex::RegexSpan" => {
            native_regex_int(&left.field("start")) == native_regex_int(&right.field("start"))
                && native_regex_int(&left.field("end")) == native_regex_int(&right.field("end"))
        }
        "std/regex::RegexOptions" => ["caseInsensitive", "multiline", "dotMatchesNewline"]
            .into_iter()
            .all(|field| left.field(field).boolean() == right.field(field).boolean()),
        "std/regex::RegexCapture" => native_regex_capture_equal(left, right),
        "std/regex::RegexMatch" => {
            let (V::Array(a), V::Array(b)) = (left.field("captures"), right.field("captures"))
            else {
                panic!("Rust ABI: RegexMatch captures")
            };
            let maybe = V::dict(vec![(
                "eq",
                V::fun(vec![], |_, left| {
                    V::fun(vec![left], |c, right| {
                        V::Bool(native_regex_maybe_capture_equal(&c[0], &right))
                    })
                }),
            )]);
            let named = native_standard_composite_dictionary(
                "std/map::Eq",
                vec![
                    native_operator_dictionary("std/string::Eq"),
                    native_hash_dictionary("std/string::Hash"),
                    maybe,
                ],
            );
            native_regex_record_equal(
                "std/regex::RegexSpan",
                &left.field("span"),
                &right.field("span"),
            ) && native_text(&left.field("text")) == native_text(&right.field("text"))
                && a.get().len() == b.get().len()
                && a.get()
                    .iter()
                    .zip(b.get().iter())
                    .all(|(a, b)| native_regex_maybe_capture_equal(a, b))
                && named
                    .field("eq")
                    .apply(left.field("named"))
                    .apply(right.field("named"))
                    .boolean()
        }
        _ => panic!("Rust ABI: Regex record equality identity"),
    }
}

pub fn native_regex_record_dictionary(name: &'static str, method: &'static str) -> V {
    let eq = || {
        V::fun(vec![V::text(name)], |c, left| {
            let mut captures = c.to_vec();
            captures.push(left);
            V::fun(captures, |c, right| {
                V::Bool(native_regex_record_equal(native_text(&c[0]), &c[1], &right))
            })
        })
    };
    match method {
        "show" | "debug" => V::dict(vec![(
            method,
            V::fun(
                vec![V::text(name), V::Bool(method == "debug")],
                |c, value| {
                    native_display(|| {
                        V::text(&native_regex_record_text(
                            native_text(&c[0]),
                            &value,
                            c[1].boolean(),
                        ))
                    })
                },
            ),
        )]),
        "eq" => V::dict(vec![("eq", eq())]),
        "compare" => {
            assert_eq!(name, "std/regex::RegexSpan");
            V::dict(vec![
                ("eq", eq()),
                (
                    "compare",
                    V::fun(vec![], |_, left| {
                        V::fun(vec![left], |c, right| {
                            let key = |span: &V| {
                                (
                                    native_regex_int(&span.field("start")),
                                    native_regex_int(&span.field("end")),
                                )
                            };
                            V::adt(
                                match key(&c[0]).cmp(&key(&right)) {
                                    std::cmp::Ordering::Less => "std/prelude::Less",
                                    std::cmp::Ordering::Equal => "std/prelude::Equal",
                                    std::cmp::Ordering::Greater => "std/prelude::Greater",
                                },
                                V::Unit,
                            )
                        })
                    }),
                ),
            ])
        }
        _ => panic!("Rust ABI: Regex record dictionary method"),
    }
}
