// Seseragi Float spelling: shortest binary64 round trip, ties to an even
// decimal significand, fixed notation in [1e-6, 1e21), and an explicit .0.
// Rust's shortest formatter chooses the other candidate on decimal midpoints.
// Compare that midpoint as an exact odd integer times a power of two; never
// decide a decimal tie by parsing it back into an already-rounded f64.
fn float_decimal_midpoint(value: f64, significand: u64, power: i32) -> bool {
    let bits = value.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32;
    let mantissa = (bits & ((1_u64 << 52) - 1)) | if exponent == 0 { 0 } else { 1_u64 << 52 };
    let zeros = mantissa.trailing_zeros();
    let binary_power = if exponent == 0 {
        -1074
    } else {
        exponent - 1075
    } + zeros as i32;
    if binary_power != power - 1 {
        return false;
    }
    let mut decimal_odd = 2 * significand - 1;
    for _ in 0..power.max(0) {
        let Some(next) = decimal_odd.checked_mul(5) else {
            return false;
        };
        decimal_odd = next;
    }
    for _ in power.min(0)..0 {
        if decimal_odd % 5 != 0 {
            return false;
        }
        decimal_odd /= 5;
    }
    decimal_odd == mantissa >> zeros
}

struct NativeFloatStackBuf {
    bytes: [u8; 32],
    len: usize,
}

impl NativeFloatStackBuf {
    fn new() -> Self {
        Self {
            bytes: [0; 32],
            len: 0,
        }
    }

    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    fn as_str(&self) -> &str {
        std::str::from_utf8(self.as_bytes()).expect("ASCII float buffer")
    }
}

impl std::fmt::Write for NativeFloatStackBuf {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        let src = text.as_bytes();
        let next = self.len + src.len();
        if next > self.bytes.len() {
            return Err(std::fmt::Error);
        }
        self.bytes[self.len..next].copy_from_slice(src);
        self.len = next;
        Ok(())
    }
}

fn native_push_i32(value: i32, explicit_plus: bool, out: &mut String) {
    if value < 0 {
        out.push('-');
    } else if explicit_plus {
        out.push('+');
    }
    let mut mag = value.unsigned_abs();
    let mut buf = [0_u8; 12];
    let mut pos = buf.len();
    loop {
        pos -= 1;
        buf[pos] = b'0' + (mag % 10) as u8;
        mag /= 10;
        if mag == 0 {
            break;
        }
    }
    out.push_str(std::str::from_utf8(&buf[pos..]).expect("ASCII exponent"));
}

fn native_float_format_core(
    value: f64,
    explicit_zero_frac: bool,
    explicit_exp_plus: bool,
    out: &mut String,
) {
    if value.is_nan() {
        out.push_str("NaN");
        return;
    }
    if value == f64::INFINITY {
        out.push_str("Infinity");
        return;
    }
    if value == f64::NEG_INFINITY {
        out.push_str("-Infinity");
        return;
    }
    if value == 0.0 {
        if !explicit_zero_frac {
            out.push('0');
        } else if value.is_sign_negative() {
            out.push_str("-0.0");
        } else {
            out.push_str("0.0");
        }
        return;
    }
    let abs = value.abs();
    let mut shortest = NativeFloatStackBuf::new();
    std::fmt::Write::write_fmt(&mut shortest, format_args!("{abs:e}")).expect("binary64 format");
    let raw = shortest.as_bytes();
    let mut significand = 0_u64;
    let mut digit_count = 0_i32;
    let mut index = 0_usize;
    while index < raw.len() && raw[index] != b'e' {
        let byte = raw[index];
        if byte != b'.' {
            significand = significand * 10 + u64::from(byte - b'0');
            digit_count += 1;
        }
        index += 1;
    }
    debug_assert!(index < raw.len() && raw[index] == b'e');
    index += 1;
    let exp_neg = raw.get(index) == Some(&b'-');
    if exp_neg || raw.get(index) == Some(&b'+') {
        index += 1;
    }
    let mut exponent = 0_i32;
    while index < raw.len() {
        exponent = exponent * 10 + i32::from(raw[index] - b'0');
        index += 1;
    }
    if exp_neg {
        exponent = -exponent;
    }

    let power = exponent - digit_count + 1;
    if significand % 2 == 1 && float_decimal_midpoint(abs, significand, power) {
        let mut candidate_buf = NativeFloatStackBuf::new();
        // At powers of two the round-trip interval is asymmetric. The even
        // decimal candidate is eligible only if it still denotes this value.
        if std::fmt::Write::write_fmt(
            &mut candidate_buf,
            format_args!("{}e{power}", significand - 1),
        )
        .is_ok()
            && candidate_buf
                .as_str()
                .parse::<f64>()
                .is_ok_and(|candidate| candidate.to_bits() == abs.to_bits())
        {
            significand -= 1;
        }
    }

    let mut digits_buf = [0_u8; 24];
    let mut start = digits_buf.len();
    let mut rem = significand;
    while rem != 0 {
        start -= 1;
        digits_buf[start] = b'0' + (rem % 10) as u8;
        rem /= 10;
    }
    let mut end = digits_buf.len();
    while end > start && digits_buf[end - 1] == b'0' {
        end -= 1;
    }
    let digits = std::str::from_utf8(&digits_buf[start..end]).expect("ASCII significand");

    if value.is_sign_negative() {
        out.push('-');
    }
    if !(-6..21).contains(&exponent) {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        native_push_i32(exponent, explicit_exp_plus, out);
        return;
    }
    let point = exponent + 1;
    if point <= 0 {
        out.push_str("0.");
        for _ in 0..(-point) {
            out.push('0');
        }
        out.push_str(digits);
    } else if point as usize >= digits.len() {
        out.push_str(digits);
        for _ in 0..(point as usize - digits.len()) {
            out.push('0');
        }
        if explicit_zero_frac {
            out.push_str(".0");
        }
    } else {
        out.push_str(&digits[..point as usize]);
        out.push('.');
        out.push_str(&digits[point as usize..]);
    }
}

fn native_float_format_into(value: f64, out: &mut String) {
    native_float_format_core(value, true, false, out);
}

fn native_float_format(value: f64) -> String {
    let mut out = String::with_capacity(28);
    native_float_format_into(value, &mut out);
    out
}

fn native_number_text_into(value: f64, out: &mut String) {
    native_float_format_core(value, false, true, out);
}

fn native_number_text(value: f64) -> String {
    let mut out = String::with_capacity(28);
    native_number_text_into(value, &mut out);
    out
}

#[cfg(test)]
mod float_display_tests {
    use super::*;

    #[test]
    fn canonical_float_special_values_and_decimal_boundaries() {
        for (value, expected) in [
            (f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1e-6, "0.000001"),
            (1e-7, "1e-7"),
            (1e20, "100000000000000000000.0"),
            (1e21, "1e21"),
            (f64::from_bits(1), "5e-324"),
            (f64::MAX, "1.7976931348623157e308"),
        ] {
            assert_eq!(native_float_format(value), expected);
        }
    }

    #[test]
    fn shortest_decimal_midpoints_choose_even_without_changing_neighbours() {
        for (bits, expected) in [
            (0x43040c2d2010d68a, "705360935656145.2"),
            (0x3e60000000000000, "2.9802322387695312e-8"),
            (0xc2ed3e97ef9ae674, "-257237393921843.62"),
            (0x4310000000000001, "1125899906842624.2"),
            (0x3e70000000000000, "5.960464477539063e-8"),
        ] {
            assert_eq!(native_float_format(f64::from_bits(bits)), expected);
        }
        for bits in 0x43040c2d2010d680..=0x43040c2d2010d690 {
            let value = f64::from_bits(bits);
            assert_eq!(
                native_float_format(value).parse::<f64>().unwrap().to_bits(),
                bits
            );
        }
    }
}
