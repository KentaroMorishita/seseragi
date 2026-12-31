const NATIVE_TIME_NANOS_PER_SECOND: i128 = 1_000_000_000;
const NATIVE_TIME_NANOS_PER_DAY: i128 = 86_400 * NATIVE_TIME_NANOS_PER_SECOND;
const NATIVE_TIME_MAX_YEAR: i128 = 9_007_199_254_740_991;
const NATIVE_TIME_FRACTION_SCALES: [i64; 10] = [
    1,
    10,
    100,
    1_000,
    10_000,
    100_000,
    1_000_000,
    10_000_000,
    100_000_000,
    1_000_000_000,
];

#[derive(Clone, Copy)]
struct NativeTimeDateParts {
    year: i64,
    month: i64,
    day: i64,
}

#[derive(Clone, Copy)]
struct NativeTimeClockParts {
    hour: i64,
    minute: i64,
    second: i64,
    nanosecond: i64,
}

#[inline]
fn native_time_digit(byte: u8) -> Option<i64> {
    let value = byte.wrapping_sub(b'0');
    (value <= 9).then_some(i64::from(value))
}

#[inline]
fn native_time_two_digits(bytes: &[u8], offset: usize) -> Option<i64> {
    let hi = native_time_digit(bytes[offset])?;
    let lo = native_time_digit(bytes[offset + 1])?;
    Some(hi * 10 + lo)
}

#[inline]
fn native_time_four_digits(bytes: &[u8], offset: usize) -> Option<i64> {
    let d0 = native_time_digit(bytes[offset])?;
    let d1 = native_time_digit(bytes[offset + 1])?;
    let d2 = native_time_digit(bytes[offset + 2])?;
    let d3 = native_time_digit(bytes[offset + 3])?;
    Some(d0 * 1000 + d1 * 100 + d2 * 10 + d3)
}

#[inline]
fn native_time_push_2(buf: &mut Vec<u8>, value: i64) {
    let value = value as u8;
    buf.push(b'0' + (value / 10));
    buf.push(b'0' + (value % 10));
}

#[inline]
fn native_time_push_4(buf: &mut Vec<u8>, value: i64) {
    let value = value as u32;
    buf.push(b'0' + ((value / 1000) as u8));
    buf.push(b'0' + (((value / 100) % 10) as u8));
    buf.push(b'0' + (((value / 10) % 10) as u8));
    buf.push(b'0' + ((value % 10) as u8));
}

fn native_time_push_date(buf: &mut Vec<u8>, year: i64, month: i64, day: i64) {
    if (0..=9999).contains(&year) {
        native_time_push_4(buf, year);
    } else {
        buf.push(if year < 0 { b'-' } else { b'+' });
        let mut mag = year.unsigned_abs();
        let mut digits = [b'0'; 20];
        let mut pos = 20;
        while mag > 0 {
            pos -= 1;
            digits[pos] = b'0' + ((mag % 10) as u8);
            mag /= 10;
        }
        let start = pos.min(14);
        buf.extend_from_slice(&digits[start..]);
    }
    buf.push(b'-');
    native_time_push_2(buf, month);
    buf.push(b'-');
    native_time_push_2(buf, day);
}

fn native_time_push_clock(buf: &mut Vec<u8>, hour: i64, minute: i64, second: i64, nanosecond: i64) {
    native_time_push_2(buf, hour);
    buf.push(b':');
    native_time_push_2(buf, minute);
    buf.push(b':');
    native_time_push_2(buf, second);
    if nanosecond != 0 {
        buf.push(b'.');
        let mut mag = nanosecond as u32;
        let mut digits = [b'0'; 9];
        let mut index = 9;
        while index > 0 {
            index -= 1;
            digits[index] = b'0' + ((mag % 10) as u8);
            mag /= 10;
        }
        let mut end = 9;
        while end > 0 && digits[end - 1] == b'0' {
            end -= 1;
        }
        buf.extend_from_slice(&digits[..end]);
    }
}

fn native_time_push_offset(buf: &mut Vec<u8>, seconds: i64) {
    if seconds == 0 {
        buf.push(b'Z');
    } else {
        buf.push(if seconds < 0 { b'-' } else { b'+' });
        let abs = seconds.abs();
        native_time_push_2(buf, abs / 3600);
        buf.push(b':');
        native_time_push_2(buf, (abs % 3600) / 60);
        if abs % 60 != 0 {
            buf.push(b':');
            native_time_push_2(buf, abs % 60);
        }
    }
}

fn native_time_value(owner: &'static str, parts: Vec<V>) -> V {
    V::adt(owner, V::Tuple(Shared::new(parts)))
}

fn native_time_payload<'a>(value: &'a V, owner: &str) -> &'a V {
    let V::Adt(value) = value else {
        panic!("Rust ABI: expected {owner}")
    };
    assert_eq!(value.get().0, owner, "Rust ABI: calendar value owner");
    &value.get().1
}

fn native_time_parts<'a, const N: usize>(value: &'a V, owner: &str) -> &'a [V; N] {
    let V::Tuple(parts) = native_time_payload(value, owner) else {
        panic!("Rust ABI: calendar payload")
    };
    parts
        .get()
        .as_slice()
        .try_into()
        .expect("Rust ABI: calendar field count")
}

fn native_time_numbers<const N: usize>(value: &V, owner: &str) -> [i64; N] {
    native_time_parts::<N>(value, owner).each_ref().map(|part| {
        let V::Int(value) = part else {
            panic!("Rust ABI: calendar Int field")
        };
        checked_int_value(*value)
    })
}

fn native_time_error(tag: &'static str, fields: impl IntoIterator<Item = (&'static str, V)>) -> V {
    native_left(V::adt(
        tag,
        V::Record(Shared::new(
            fields
                .into_iter()
                .map(|(key, value)| (key.into(), value))
                .collect(),
        )),
    ))
}

fn native_time_invalid_date(year: i64, month: i64, day: i64) -> V {
    native_time_error(
        "std/time::InvalidDate",
        [
            ("year", V::Int(year)),
            ("month", V::Int(month)),
            ("day", V::Int(day)),
        ],
    )
}

#[inline]
fn native_time_valid_date(year: i64, month: i64, day: i64) -> bool {
    let leap = (year & 3) == 0 && (year % 100 != 0 || year % 400 == 0);
    let length = match month {
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return false,
    };
    (1..=length).contains(&day)
}

fn native_time_date(year: i64, month: i64, day: i64) -> V {
    for value in [year, month, day] {
        checked_int_value(value);
    }
    if native_time_valid_date(year, month, day) {
        native_right(native_time_value(
            "std/time::LocalDate",
            vec![V::Int(year), V::Int(month), V::Int(day)],
        ))
    } else {
        native_time_invalid_date(year, month, day)
    }
}

fn native_time_clock(hour: i64, minute: i64, second: i64, nanosecond: i64) -> V {
    for value in [hour, minute, second, nanosecond] {
        checked_int_value(value);
    }
    if (0..24).contains(&hour)
        && (0..60).contains(&minute)
        && (0..60).contains(&second)
        && (0..1_000_000_000).contains(&nanosecond)
    {
        native_right(native_time_value(
            "std/time::LocalTime",
            vec![
                V::Int(hour),
                V::Int(minute),
                V::Int(second),
                V::Int(nanosecond),
            ],
        ))
    } else {
        native_time_error(
            "std/time::InvalidTime",
            [
                ("hour", V::Int(hour)),
                ("minute", V::Int(minute)),
                ("second", V::Int(second)),
                ("nanosecond", V::Int(nanosecond)),
            ],
        )
    }
}

fn native_time_local(date: &V, time: &V) -> V {
    native_time_numbers::<3>(date, "std/time::LocalDate");
    native_time_numbers::<4>(time, "std/time::LocalTime");
    native_time_value("std/time::LocalDateTime", vec![date.clone(), time.clone()])
}

fn native_time_offset(seconds: i64) -> V {
    checked_int_value(seconds);
    if (-64_800..=64_800).contains(&seconds) {
        native_right(V::adt("std/time::UtcOffset", V::Int(seconds)))
    } else {
        native_left(V::adt("std/time::InvalidUtcOffsetSeconds", V::Int(seconds)))
    }
}

fn native_time_offset_seconds(offset: &V) -> i64 {
    let V::Int(seconds) = native_time_payload(offset, "std/time::UtcOffset") else {
        panic!("Rust ABI: UtcOffset payload")
    };
    assert!(
        (-64_800..=64_800).contains(seconds),
        "Rust ABI: UtcOffset range"
    );
    *seconds
}

fn native_time_instant(value: &V) -> &NativeBigInt {
    let V::BigInt(nanoseconds) = native_time_payload(value, "std/time::Instant") else {
        panic!("Rust ABI: Instant payload")
    };
    nanoseconds.get()
}

fn native_time_at_offset(offset: &V, instant: &V) -> V {
    native_time_offset_seconds(offset);
    native_time_instant(instant);
    native_time_value(
        "std/time::OffsetDateTime",
        vec![instant.clone(), offset.clone()],
    )
}

fn native_time_text_failure_bytes(offset: usize) -> V {
    native_time_error(
        "std/time::InvalidDateTimeText",
        [("offset", V::Int(offset as i64))],
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NativeTimeShape {
    Date,
    Time,
    DateTime,
    OffsetDateTime,
}

/// Reads `text` again to find the first place where `shape` cannot go on.
/// Everything before it is ASCII, so it is also the start of a character.
fn native_time_text_failure(text: &str, shape: NativeTimeShape) -> V {
    let mut index = 0;
    native_time_take_shape(text.as_bytes(), &mut index, shape);
    native_time_text_failure_bytes(index)
}

/// Moves `index` past the part of `shape` that is there.
fn native_time_take_shape(bytes: &[u8], index: &mut usize, shape: NativeTimeShape) -> Option<()> {
    use NativeTimeShape::{Date, DateTime, OffsetDateTime, Time};
    if shape != Time {
        if native_time_take_sign(bytes, index) {
            let negative = bytes[*index - 1] == b'-';
            let start = *index;
            (native_time_take_digits(bytes, index, usize::MAX) >= 6).then_some(())?;
            let has_dash = bytes.get(*index) == Some(&b'-');
            if native_time_invalid_signed_year(negative, &bytes[start..*index], has_dash) {
                *index = 0;
                return None;
            }
        } else {
            native_time_take(bytes, index, b"0000")?;
        }
        native_time_take(bytes, index, b"-00-00")?;
    }
    if matches!(shape, DateTime | OffsetDateTime) {
        native_time_take(bytes, index, b"T")?;
    }
    if shape != Date {
        native_time_take(bytes, index, b"00:00:00")?;
        if native_time_take(bytes, index, b".").is_some() {
            (native_time_take_digits(bytes, index, 9) > 0).then_some(())?;
        }
    }
    if shape == OffsetDateTime
        && native_time_take(bytes, index, b"Z").is_none()
        && native_time_take_sign(bytes, index)
    {
        native_time_take(bytes, index, b"00")?;
        for _ in 0..2 {
            native_time_take(bytes, index, b":00")?;
            if bytes[*index - 2] >= b'6' {
                *index -= 2;
                return None;
            }
        }
    }
    Some(())
}

/// Moves `index` past `pattern`, where `0` is any digit.
fn native_time_take(bytes: &[u8], index: &mut usize, pattern: &[u8]) -> Option<()> {
    for &expected in pattern {
        let found = *bytes.get(*index)?;
        let matches = if expected == b'0' {
            found.is_ascii_digit()
        } else {
            found == expected
        };
        matches.then_some(())?;
        *index += 1;
    }
    Some(())
}

fn native_time_take_digits(bytes: &[u8], index: &mut usize, most: usize) -> usize {
    let start = *index;
    while *index - start < most && native_time_take(bytes, index, b"0").is_some() {}
    *index - start
}

fn native_time_invalid_signed_year(negative: bool, digits: &[u8], has_dash: bool) -> bool {
    let first_non_zero = digits
        .iter()
        .position(|&byte| byte != b'0')
        .unwrap_or(digits.len());
    let significant = &digits[first_non_zero..];
    (has_dash && (significant.is_empty() || (!negative && significant.len() <= 4)))
        || significant.len() > 16
        || (significant.len() == 16 && significant > b"9007199254740991")
}

fn native_time_take_sign(bytes: &[u8], index: &mut usize) -> bool {
    native_time_take(bytes, index, b"+").is_some() || native_time_take(bytes, index, b"-").is_some()
}

fn native_time_parse_date_raw(
    text: &str,
    failure: impl Fn() -> V,
) -> Result<NativeTimeDateParts, V> {
    let bytes = text.as_bytes();
    if bytes.len() == 10 && bytes[4] == b'-' && bytes[7] == b'-' {
        if let (Some(year), Some(month), Some(day)) = (
            native_time_four_digits(bytes, 0),
            native_time_two_digits(bytes, 5),
            native_time_two_digits(bytes, 8),
        ) {
            return if native_time_valid_date(year, month, day) {
                Ok(NativeTimeDateParts { year, month, day })
            } else {
                Err(native_time_invalid_date(year, month, day))
            };
        }
    }
    let signed = matches!(bytes.first(), Some(b'+' | b'-'));
    if !signed || bytes.len() < 13 {
        return Err(failure());
    }
    let year_end = bytes.len() - 6;
    let digits = year_end - 1;
    if digits < 6 || bytes[year_end] != b'-' || bytes[year_end + 3] != b'-' {
        return Err(failure());
    }
    let (Some(month), Some(day)) = (
        native_time_two_digits(bytes, year_end + 1),
        native_time_two_digits(bytes, year_end + 4),
    ) else {
        return Err(failure());
    };
    if !bytes[1..year_end].iter().all(u8::is_ascii_digit) {
        return Err(failure());
    }
    let year = if digits <= 15 {
        let mut mag = 0_i64;
        for &byte in &bytes[1..year_end] {
            mag = mag * 10 + i64::from(byte - b'0');
        }
        if bytes[0] == b'-' {
            -mag
        } else {
            mag
        }
    } else {
        let year = text[..year_end].parse::<f64>().expect("ASCII year");
        if !year.is_finite() || year.abs() > NATIVE_TIME_MAX_YEAR as f64 {
            // `InvalidDate` cannot hold a year outside the range of Int.
            return Err(native_time_text_failure_bytes(0));
        }
        year as i64
    };
    if (0..=9999).contains(&year) {
        // A year from 0 to 9999 is written with four digits and no sign.
        return Err(native_time_text_failure_bytes(0));
    }
    if native_time_valid_date(year, month, day) {
        Ok(NativeTimeDateParts { year, month, day })
    } else {
        Err(native_time_invalid_date(year, month, day))
    }
}

fn native_time_parse_date(text: &str) -> V {
    match native_time_parse_date_raw(text, || {
        native_time_text_failure(text, NativeTimeShape::Date)
    }) {
        Ok(parts) => native_right(native_time_value(
            "std/time::LocalDate",
            vec![V::Int(parts.year), V::Int(parts.month), V::Int(parts.day)],
        )),
        Err(error) => error,
    }
}

fn native_time_parse_clock_raw(
    text: &str,
    failure: impl Fn() -> V,
) -> Result<NativeTimeClockParts, V> {
    let bytes = text.as_bytes();
    if bytes.len() < 8 || bytes[2] != b':' || bytes[5] != b':' {
        return Err(failure());
    }
    let (Some(hour), Some(minute), Some(second)) = (
        native_time_two_digits(bytes, 0),
        native_time_two_digits(bytes, 3),
        native_time_two_digits(bytes, 6),
    ) else {
        return Err(failure());
    };
    let nanosecond = if bytes.len() == 8 {
        0
    } else if (10..=18).contains(&bytes.len()) && bytes[8] == b'.' {
        let mut frac = 0_i64;
        for &byte in &bytes[9..] {
            let Some(digit) = native_time_digit(byte) else {
                return Err(failure());
            };
            frac = frac * 10 + digit;
        }
        frac * NATIVE_TIME_FRACTION_SCALES[18 - bytes.len()]
    } else {
        return Err(failure());
    };
    if (0..24).contains(&hour)
        && (0..60).contains(&minute)
        && (0..60).contains(&second)
        && (0..1_000_000_000).contains(&nanosecond)
    {
        Ok(NativeTimeClockParts {
            hour,
            minute,
            second,
            nanosecond,
        })
    } else {
        Err(native_time_error(
            "std/time::InvalidTime",
            [
                ("hour", V::Int(hour)),
                ("minute", V::Int(minute)),
                ("second", V::Int(second)),
                ("nanosecond", V::Int(nanosecond)),
            ],
        ))
    }
}

fn native_time_parse_clock(text: &str) -> V {
    match native_time_parse_clock_raw(text, || {
        native_time_text_failure(text, NativeTimeShape::Time)
    }) {
        Ok(parts) => native_right(native_time_value(
            "std/time::LocalTime",
            vec![
                V::Int(parts.hour),
                V::Int(parts.minute),
                V::Int(parts.second),
                V::Int(parts.nanosecond),
            ],
        )),
        Err(error) => error,
    }
}

fn native_time_parse_local_raw(
    text: &str,
    failure: impl Fn() -> V,
) -> Result<(NativeTimeDateParts, NativeTimeClockParts), V> {
    let bytes = text.as_bytes();
    let Some(separator) = bytes.iter().position(|&byte| byte == b'T') else {
        return Err(failure());
    };
    if separator == 0 || bytes[separator + 1..].contains(&b'T') {
        return Err(failure());
    }
    let date = native_time_parse_date_raw(&text[..separator], &failure)?;
    let time = native_time_parse_clock_raw(&text[separator + 1..], &failure)?;
    Ok((date, time))
}

fn native_time_parse_local(text: &str) -> V {
    match native_time_parse_local_raw(text, || {
        native_time_text_failure(text, NativeTimeShape::DateTime)
    }) {
        Ok((date, time)) => native_right(native_time_value(
            "std/time::LocalDateTime",
            vec![
                native_time_value(
                    "std/time::LocalDate",
                    vec![V::Int(date.year), V::Int(date.month), V::Int(date.day)],
                ),
                native_time_value(
                    "std/time::LocalTime",
                    vec![
                        V::Int(time.hour),
                        V::Int(time.minute),
                        V::Int(time.second),
                        V::Int(time.nanosecond),
                    ],
                ),
            ],
        )),
        Err(error) => error,
    }
}

fn native_time_parse_offset(text: &str) -> V {
    let bytes = text.as_bytes();
    let failure = || native_time_text_failure(text, NativeTimeShape::OffsetDateTime);
    let (start, seconds, invalid) = if bytes.last() == Some(&b'Z') {
        (bytes.len() - 1, 0, None)
    } else if bytes.len() >= 6 {
        // `+HH:mm`, or `+HH:mm:ss` for an offset with seconds.
        let sign = |start: usize| matches!(bytes[start], b'+' | b'-');
        let start = if sign(bytes.len() - 6) {
            bytes.len() - 6
        } else if bytes.len() >= 9 && sign(bytes.len() - 9) {
            bytes.len() - 9
        } else {
            return failure();
        };
        let suffix = &bytes[start..];
        if suffix[3] != b':' || suffix.get(6).is_some_and(|byte| *byte != b':') {
            return failure();
        }
        let (Some(hour), Some(minute)) = (
            native_time_two_digits(suffix, 1),
            native_time_two_digits(suffix, 4),
        ) else {
            return failure();
        };
        let second = if suffix.len() == 6 {
            0
        } else if let Some(second) = native_time_two_digits(suffix, 7) {
            second
        } else {
            return failure();
        };
        (
            start,
            (if suffix[0] == b'-' { -1 } else { 1 }) * (hour * 3600 + minute * 60 + second),
            if minute > 59 {
                Some(4)
            } else {
                (second > 59).then_some(7)
            },
        )
    } else {
        return failure();
    };
    let (date, time) = match native_time_parse_local_raw(&text[..start], failure) {
        Ok(parts) => parts,
        Err(error) => return error,
    };
    if let Some(index) = invalid {
        return native_time_text_failure_bytes(start + index);
    }
    if !(-64_800..=64_800).contains(&seconds) {
        return native_left(V::adt("std/time::InvalidUtcOffsetSeconds", V::Int(seconds)));
    }
    let nanos = native_time_epoch_nanoseconds_parts(date, time)
        - i128::from(seconds) * NATIVE_TIME_NANOS_PER_SECOND;
    let instant = V::adt(
        "std/time::Instant",
        V::BigInt(Shared::new(NativeBigInt::from_i128(nanos))),
    );
    let offset = V::adt("std/time::UtcOffset", V::Int(seconds));
    native_right(native_time_value(
        "std/time::OffsetDateTime",
        vec![instant, offset],
    ))
}

#[inline]
fn native_time_epoch_nanoseconds_parts(
    date: NativeTimeDateParts,
    time: NativeTimeClockParts,
) -> i128 {
    let year = i128::from(date.year);
    let month = i128::from(date.month);
    let day = i128::from(date.day);
    let hour = i128::from(time.hour);
    let minute = i128::from(time.minute);
    let second = i128::from(time.second);
    let nanosecond = i128::from(time.nanosecond);
    let adjusted_year = year - i128::from(month <= 2);
    let era = adjusted_year.div_euclid(400);
    let year_of_era = adjusted_year - era * 400;
    let adjusted_month = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * adjusted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146097 + day_of_era - 719468;
    days * NATIVE_TIME_NANOS_PER_DAY
        + (hour * 3600 + minute * 60 + second) * NATIVE_TIME_NANOS_PER_SECOND
        + nanosecond
}

fn native_time_epoch_nanoseconds(local: &V) -> i128 {
    let [date, time] = native_time_parts::<2>(local, "std/time::LocalDateTime");
    let [year, month, day] = native_time_numbers::<3>(date, "std/time::LocalDate");
    let [hour, minute, second, nanosecond] = native_time_numbers::<4>(time, "std/time::LocalTime");
    native_time_epoch_nanoseconds_parts(
        NativeTimeDateParts { year, month, day },
        NativeTimeClockParts {
            hour,
            minute,
            second,
            nanosecond,
        },
    )
}

#[inline]
fn native_time_parts_from_nanoseconds(nanos: i128) -> (NativeTimeDateParts, NativeTimeClockParts) {
    let days = nanos.div_euclid(NATIVE_TIME_NANOS_PER_DAY);
    let within_day = nanos.rem_euclid(NATIVE_TIME_NANOS_PER_DAY);
    let shifted = days + 719468;
    let era = shifted.div_euclid(146097);
    let day_of_era = shifted - era * 146097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    let year = year_of_era + era * 400 + i128::from(month <= 2);
    assert!(
        year.abs() <= NATIVE_TIME_MAX_YEAR,
        "Instant calendar year is outside the Int range"
    );
    let seconds = within_day / NATIVE_TIME_NANOS_PER_SECOND;
    (
        NativeTimeDateParts {
            year: year as i64,
            month: month as i64,
            day: day as i64,
        },
        NativeTimeClockParts {
            hour: (seconds / 3600) as i64,
            minute: (seconds % 3600 / 60) as i64,
            second: (seconds % 60) as i64,
            nanosecond: (within_day % NATIVE_TIME_NANOS_PER_SECOND) as i64,
        },
    )
}

fn native_time_local_from_nanoseconds(nanos: i128) -> V {
    let (date, time) = native_time_parts_from_nanoseconds(nanos);
    native_time_value(
        "std/time::LocalDateTime",
        vec![
            native_time_value(
                "std/time::LocalDate",
                vec![V::Int(date.year), V::Int(date.month), V::Int(date.day)],
            ),
            native_time_value(
                "std/time::LocalTime",
                vec![
                    V::Int(time.hour),
                    V::Int(time.minute),
                    V::Int(time.second),
                    V::Int(time.nanosecond),
                ],
            ),
        ],
    )
}

#[inline]
fn native_time_offset_parts(value: &V) -> (NativeTimeDateParts, NativeTimeClockParts, i64) {
    let [instant, offset] = native_time_parts::<2>(value, "std/time::OffsetDateTime");
    let offset_seconds = native_time_offset_seconds(offset);
    let nanos = native_time_instant(instant)
        .to_i128()
        .expect("Instant calendar year is outside the Int range");
    let nanos = nanos
        .checked_add(i128::from(offset_seconds) * NATIVE_TIME_NANOS_PER_SECOND)
        .expect("Instant calendar year is outside the Int range");
    let (date, time) = native_time_parts_from_nanoseconds(nanos);
    (date, time, offset_seconds)
}

fn native_time_offset_local(value: &V) -> V {
    let (date, time, _) = native_time_offset_parts(value);
    native_time_value(
        "std/time::LocalDateTime",
        vec![
            native_time_value(
                "std/time::LocalDate",
                vec![V::Int(date.year), V::Int(date.month), V::Int(date.day)],
            ),
            native_time_value(
                "std/time::LocalTime",
                vec![
                    V::Int(time.hour),
                    V::Int(time.minute),
                    V::Int(time.second),
                    V::Int(time.nanosecond),
                ],
            ),
        ],
    )
}

fn native_time_format_date(value: &V) -> String {
    let [year, month, day] = native_time_numbers::<3>(value, "std/time::LocalDate");
    let mut buf = Vec::with_capacity(16);
    native_time_push_date(&mut buf, year, month, day);
    String::from_utf8(buf).expect("ASCII LocalDate")
}

fn native_time_format_clock(value: &V) -> String {
    let [hour, minute, second, nanosecond] = native_time_numbers::<4>(value, "std/time::LocalTime");
    let mut buf = Vec::with_capacity(18);
    native_time_push_clock(&mut buf, hour, minute, second, nanosecond);
    String::from_utf8(buf).expect("ASCII LocalTime")
}

fn native_time_format_local(value: &V) -> String {
    let [date, time] = native_time_parts::<2>(value, "std/time::LocalDateTime");
    let [year, month, day] = native_time_numbers::<3>(date, "std/time::LocalDate");
    let [hour, minute, second, nanosecond] = native_time_numbers::<4>(time, "std/time::LocalTime");
    let mut buf = Vec::with_capacity(32);
    native_time_push_date(&mut buf, year, month, day);
    buf.push(b'T');
    native_time_push_clock(&mut buf, hour, minute, second, nanosecond);
    String::from_utf8(buf).expect("ASCII LocalDateTime")
}

fn native_time_format_offset(value: &V) -> String {
    let (date, time, seconds) = native_time_offset_parts(value);
    let mut buf = Vec::with_capacity(40);
    native_time_push_date(&mut buf, date.year, date.month, date.day);
    buf.push(b'T');
    native_time_push_clock(
        &mut buf,
        time.hour,
        time.minute,
        time.second,
        time.nanosecond,
    );
    native_time_push_offset(&mut buf, seconds);
    String::from_utf8(buf).expect("ASCII OffsetDateTime")
}

pub fn native_time_operation(name: &str, arguments: Vec<V>) -> V {
    match (name, arguments.as_slice()) {
        ("std/time::localDate", [V::Int(year), V::Int(month), V::Int(day)]) => {
            native_time_date(*year, *month, *day)
        }
        (
            "std/time::localTime",
            [V::Int(hour), V::Int(minute), V::Int(second), V::Int(nanosecond)],
        ) => native_time_clock(*hour, *minute, *second, *nanosecond),
        ("std/time::localDateTime", [date, time]) => native_time_local(date, time),
        ("std/time::utcOffset", [V::Int(seconds)]) => native_time_offset(*seconds),
        ("std/time::parseLocalDate", [text]) => native_time_parse_date(native_text(text)),
        ("std/time::parseLocalTime", [text]) => native_time_parse_clock(native_text(text)),
        ("std/time::parseLocalDateTime", [text]) => native_time_parse_local(native_text(text)),
        ("std/time::parseOffsetDateTime", [text]) => native_time_parse_offset(native_text(text)),
        ("std/time::formatLocalDate", [value]) => V::string(native_time_format_date(value)),
        ("std/time::formatLocalTime", [value]) => V::string(native_time_format_clock(value)),
        ("std/time::formatLocalDateTime", [value]) => V::string(native_time_format_local(value)),
        ("std/time::formatOffsetDateTime", [value]) => V::string(native_time_format_offset(value)),
        ("std/time::atOffset", [offset, instant]) => native_time_at_offset(offset, instant),
        ("std/time::offsetInstant", [value]) => {
            native_time_parts::<2>(value, "std/time::OffsetDateTime")[0].clone()
        }
        ("std/time::offsetLocalDateTime", [value]) => native_time_offset_local(value),
        _ => panic!("Rust ABI: unadmitted native calendar operation"),
    }
}

#[cfg(test)]
mod time_calendar_tests {
    use super::*;

    fn error_text(result: &V) -> String {
        assert!(result.tagged("std/prelude::Left"));
        native_standard_error_text("std/time::DateTimeError", &result.payload(), false, None)
    }

    #[test]
    fn constructors_preserve_date_time_and_offset_error_payloads() {
        for (year, month, day) in [
            (1900, 2, 29),
            (-100, 2, 29),
            (2024, 0, 1),
            (2024, 13, 1),
            (2024, 1, 0),
            (2024, 4, 31),
        ] {
            assert_eq!(
                error_text(&native_time_date(year, month, day)),
                format!("InvalidDate {{ year: {year}, month: {month}, day: {day} }}")
            );
        }
        for (hour, minute, second, nanosecond) in [
            (-1, 0, 0, 0),
            (24, 0, 0, 0),
            (0, -1, 0, 0),
            (0, 60, 0, 0),
            (0, 0, -1, 0),
            (23, 59, 60, 0),
            (0, 0, 0, -1),
            (0, 0, 0, 1_000_000_000),
        ] {
            assert_eq!(error_text(&native_time_clock(hour, minute, second, nanosecond)), format!("InvalidTime {{ hour: {hour}, minute: {minute}, second: {second}, nanosecond: {nanosecond} }}"));
        }
        for seconds in [
            -9_007_199_254_740_991,
            -64_801,
            64_801,
            9_007_199_254_740_991,
        ] {
            assert_eq!(
                error_text(&native_time_offset(seconds)),
                if seconds < 0 {
                    format!("InvalidUtcOffsetSeconds ({seconds})")
                } else {
                    format!("InvalidUtcOffsetSeconds {seconds}")
                }
            );
        }
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn parsers_point_at_the_first_wrong_byte_and_keep_the_validation_order() {
        for (parse, text, offset) in [
            (native_time_parse_date as fn(&str) -> V, "", 0),
            (native_time_parse_date, "2024/01/01", 4),
            (native_time_parse_date, "2024-01/01", 7),
            (native_time_parse_date, "202🙂-01-01", 3),
            (native_time_parse_date, "あ2024-01-01", 0),
            (native_time_parse_clock, "01:0🙂:00", 4),
            (native_time_parse_clock, "🙂:00:00", 0),
            (native_time_parse_clock, "01:02:03.1234567890", 18),
            (native_time_parse_local, "2024-01-01T🙂", 11),
            (native_time_parse_local, "2024-01-01T01:0🙂:00", 15),
            (native_time_parse_local, "🙂TT", 0),
            (native_time_parse_offset, "2024-01-01T00:00:00+00:60", 23),
            (native_time_parse_offset, "2024-01-01T🙂+00:60", 11),
            (native_time_parse_offset, "2020-01-01T00:00:00+00:60", 23),
            (native_time_parse_offset, "2020-01-01T00:00:00+00:60x", 23),
            (native_time_parse_offset, "2020-01-01T00:00:00-00:99🙂", 23),
            (native_time_parse_offset, "2020-01-01T00:00:00+00:60:", 23),
            (native_time_parse_offset, "2020-01-01T00:00:00-00:61:1", 23),
            (
                native_time_parse_offset,
                "2020-01-01T00:00:00-00:00:60🙂",
                26,
            ),
            (
                native_time_parse_offset,
                "2020-01-01T00:00:00+00:59:99x",
                26,
            ),
            (
                native_time_parse_offset,
                "2020-01-01T00:00:00-00:59:59🙂",
                28,
            ),
            (native_time_parse_offset, "2020-01-01T00:00:00+00:59:6", 27),
            (
                native_time_parse_offset,
                "2020-01-01T00:00:00.123+00:60x",
                27,
            ),
            (native_time_parse_offset, "2020-01-01T00:🙂:00+00:60x", 14),
            (native_time_parse_offset, "🙂", 0),
            (native_time_parse_offset, "2024-01-01t00:00:00z", 10),
            (native_time_parse_offset, "2024-01-01T00:00:00+0900", 22),
        ] {
            assert_eq!(
                error_text(&parse(text)),
                format!("InvalidDateTimeText {{ offset: {offset} }}"),
                "{text:?}"
            );
        }
        assert_eq!(
            error_text(&native_time_parse_offset("2023-02-29T24:00:00+00:60")),
            "InvalidDate { year: 2023, month: 2, day: 29 }"
        );
        // `InvalidDate` holds an Int, so a year outside its range is a text error.
        for text in [
            "+9007199254740992-01-01".to_owned(),
            "-9007199254740993-01-01".to_owned(),
            format!("+{}-01-01", "9".repeat(400)),
        ] {
            for error in [
                native_time_parse_date(&text),
                native_time_parse_local(&format!("{text}T00:00:00")),
                native_time_parse_offset(&format!("{text}T00:00:00Z")),
            ] {
                assert_eq!(error_text(&error), "InvalidDateTimeText { offset: 0 }");
            }
        }
        // A year from 0 to 9999 has four digits and no sign.
        for text in [
            "+002024", "+000001", "-000000", "+000000", "+009999", "-0000000",
        ] {
            for error in [
                native_time_parse_date(&format!("{text}-01-01")),
                native_time_parse_local(&format!("{text}-01-01T00:00:00")),
                native_time_parse_offset(&format!("{text}-01-01T00:00:00Z")),
            ] {
                assert_eq!(
                    error_text(&error),
                    "InvalidDateTimeText { offset: 0 }",
                    "{text}"
                );
            }
        }
        for text in ["+010000-01-01", "-000001-12-31"] {
            assert!(
                native_time_parse_date(text).tagged("std/prelude::Right"),
                "{text}"
            );
        }
        // Invalid signed years report offset 0 even when trailing syntax fails.
        for (parse, suffix) in [
            (native_time_parse_date as fn(&str) -> V, ""),
            (native_time_parse_local, "T00:00:00"),
            (native_time_parse_offset, "T00:00:00Z"),
        ] {
            for year in [
                "+000001".to_owned(),
                "-000000".to_owned(),
                "+009999".to_owned(),
                "+9007199254740992".to_owned(),
                "-9007199254740993".to_owned(),
                format!("+{}", "9".repeat(400)),
            ] {
                for extra in ["", "x"] {
                    let text = format!("{year}-01-01{suffix}{extra}");
                    assert_eq!(
                        error_text(&parse(&text)),
                        "InvalidDateTimeText { offset: 0 }",
                        "{text}"
                    );
                }
            }
            let valid_trailing = format!("+000010000-01-01{suffix}x");
            assert_eq!(
                error_text(&parse(&valid_trailing)),
                format!("InvalidDateTimeText {{ offset: {} }}", 16 + suffix.len()),
                "{valid_trailing}"
            );
            let valid_negative = format!("-000001-01-01{suffix}x");
            assert_eq!(
                error_text(&parse(&valid_negative)),
                format!("InvalidDateTimeText {{ offset: {} }}", 13 + suffix.len()),
                "{valid_negative}"
            );
            let bad_year_char = format!("+01雪000-01-01{suffix}");
            assert_eq!(
                error_text(&parse(&bad_year_char)),
                "InvalidDateTimeText { offset: 3 }",
                "{bad_year_char}"
            );
            for incomplete in ["+000001", "+000001雪", "-000000"] {
                assert_eq!(
                    error_text(&parse(incomplete)),
                    "InvalidDateTimeText { offset: 7 }",
                    "{incomplete}"
                );
            }
            assert_eq!(
                error_text(&parse("+9007199254740992")),
                "InvalidDateTimeText { offset: 0 }"
            );
        }
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn epoch_conversion_preserves_negative_fractions_leap_centuries_and_extreme_years() {
        for (text, nanoseconds) in [
            ("1970-01-01T00:00:00Z", "0"),
            ("1969-12-31T23:59:59.999999999Z", "-1"),
            ("2000-01-01T00:00:00Z", "946684800000000000"),
            ("2000-02-29T00:00:00Z", "951782400000000000"),
            ("0000-01-01T00:00:00Z", "-62167219200000000000"),
            ("-000001-12-31T00:00:00Z", "-62167305600000000000"),
        ] {
            let value = native_time_parse_offset(text).payload();
            let [instant, _] = native_time_parts::<2>(&value, "std/time::OffsetDateTime");
            assert_eq!(
                native_time_instant(instant).decimal(),
                nanoseconds,
                "{text}"
            );
            assert_eq!(native_time_format_offset(&value), text);
        }
        for (text, index) in [
            ("2020-01-01T00:00:00+09:60:01", 23),
            ("2020-01-01T00:00:00+09:00x", 25),
            ("2020-01-01T00:00:00+09:00:", 26),
            ("2020-01-01T00:00:00+09:00:60", 26),
            ("2020-01-01T00:00:00+09:00:1", 27),
        ] {
            let failure = native_time_parse_offset(text).payload();
            assert!(failure.tagged("std/time::InvalidDateTimeText"), "{text}");
            assert_eq!(
                failure.payload().field("offset").render(),
                index.to_string(),
                "{text}"
            );
        }
        for text in [
            "1799-12-31T19:03:58-04:56:02",
            "+9007199254740991-12-31T23:59:59.999999999Z",
            "-9007199254740991-01-01T00:00:00Z",
            "-000400-02-29T00:00:00Z",
            "+010000-01-01T00:00:00Z",
        ] {
            assert_eq!(
                native_time_format_offset(&native_time_parse_offset(text).payload()),
                text
            );
        }
        let value = native_time_parse_offset("1969-12-31T23:59:59.999999999Z").payload();
        let instant = native_time_parts::<2>(&value, "std/time::OffsetDateTime")[0].clone();
        for (seconds, expected) in [
            (1, "1970-01-01T00:00:00.999999999+00:00:01"),
            (-1, "1969-12-31T23:59:58.999999999-00:00:01"),
            (64_800, "1970-01-01T17:59:59.999999999+18:00"),
            (-64_800, "1969-12-31T05:59:59.999999999-18:00"),
        ] {
            let offset = native_time_offset(seconds).payload();
            assert_eq!(
                native_time_format_offset(&native_time_at_offset(&offset, &instant)),
                expected
            );
        }
        drop((value, instant));
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn big_int_i128_roundtrip_and_overflow_boundaries() {
        for value in [
            0_i128,
            1,
            -1,
            i64::MAX as i128,
            i64::MIN as i128,
            (1_i128 << 64) - 1,
            1_i128 << 64,
            -(1_i128 << 64),
            i128::MAX,
            i128::MIN,
        ] {
            let big = NativeBigInt::from_i128(value);
            assert_eq!(big.to_i128(), Some(value), "{value}");
            assert_eq!(big.decimal(), value.to_string(), "{value}");
        }
        let over_max = native_big_int_parse("170141183460469231731687303715884105728").payload();
        let V::BigInt(over_max) = &over_max else {
            panic!("expected BigInt");
        };
        assert_eq!(over_max.get().to_i128(), None);
        let under_min = native_big_int_parse("-170141183460469231731687303715884105729").payload();
        let V::BigInt(under_min) = &under_min else {
            panic!("expected BigInt");
        };
        assert_eq!(under_min.get().to_i128(), None);
    }
}
