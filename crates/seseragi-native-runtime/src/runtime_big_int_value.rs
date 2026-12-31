pub struct NativeBigInt {
    negative: bool,
    // Canonical unsigned magnitude, little-endian base 2^32. Zero has one word.
    limbs: Vec<u32>,
    decimal: std::cell::OnceCell<String>,
}

impl TraceValue for NativeBigInt {
    fn edges(&self, _: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        Ok(())
    }
    fn payload_bytes(&self) -> usize {
        // `decimal` is filled in later, so it is not counted.
        self.limbs.capacity() * size_of::<u32>()
    }
}

impl NativeBigInt {
    fn from_limbs(negative: bool, mut limbs: Vec<u32>) -> Self {
        while limbs.len() > 1 && limbs.last() == Some(&0) {
            limbs.pop();
        }
        if limbs.is_empty() {
            limbs.push(0);
        }
        Self {
            negative: negative && !(limbs.len() == 1 && limbs[0] == 0),
            limbs,
            decimal: std::cell::OnceCell::new(),
        }
    }

    fn from_i64(value: i64) -> Self {
        let magnitude = value.unsigned_abs();
        let lo = magnitude as u32;
        let hi = (magnitude >> 32) as u32;
        let limbs = if hi != 0 { vec![lo, hi] } else { vec![lo] };
        Self {
            negative: value < 0,
            limbs,
            decimal: std::cell::OnceCell::new(),
        }
    }

    fn from_u128_magnitude(negative: bool, magnitude: u128) -> Self {
        let w0 = magnitude as u32;
        let w1 = (magnitude >> 32) as u32;
        let w2 = (magnitude >> 64) as u32;
        let w3 = (magnitude >> 96) as u32;
        let limbs = if w3 != 0 {
            vec![w0, w1, w2, w3]
        } else if w2 != 0 {
            vec![w0, w1, w2]
        } else if w1 != 0 {
            vec![w0, w1]
        } else {
            vec![w0]
        };
        Self {
            negative: negative && magnitude != 0,
            limbs,
            decimal: std::cell::OnceCell::new(),
        }
    }

    fn to_u128_magnitude(&self) -> Option<u128> {
        if self.limbs.len() > 4 {
            return None;
        }
        let mut magnitude = 0_u128;
        for (index, &limb) in self.limbs.iter().enumerate() {
            magnitude |= u128::from(limb) << (index * 32);
        }
        Some(magnitude)
    }

    fn from_i128(value: i128) -> Self {
        Self::from_u128_magnitude(value < 0, value.unsigned_abs())
    }

    fn to_i128(&self) -> Option<i128> {
        if self.limbs.len() > 4 {
            return None;
        }
        let mut magnitude = 0_u128;
        for (index, &limb) in self.limbs.iter().enumerate() {
            magnitude |= u128::from(limb) << (index * 32);
        }
        if self.negative {
            if magnitude == (i128::MAX as u128) + 1 {
                Some(i128::MIN)
            } else if magnitude <= i128::MAX as u128 {
                Some(-(magnitude as i128))
            } else {
                None
            }
        } else if magnitude <= i128::MAX as u128 {
            Some(magnitude as i128)
        } else {
            None
        }
    }

    fn is_zero(&self) -> bool {
        self.limbs.len() == 1 && self.limbs[0] == 0
    }

    fn radix_group(radix: u32) -> (usize, u32) {
        assert!((2..=36).contains(&radix), "Rust ABI: invalid BigInt radix");
        let (mut width, mut factor) = (0, 1_u32);
        while factor <= u32::MAX / radix {
            factor *= radix;
            width += 1;
        }
        (width, factor)
    }

    fn from_digits(negative: bool, digits: &[u8], radix: u32) -> Self {
        let trimmed = match digits.iter().position(|&b| b != b'0') {
            Some(first) => &digits[first..],
            None => return Self::from_i64(0),
        };
        if radix == 16 {
            let mut limbs = Vec::with_capacity(trimmed.len().div_ceil(8));
            for chunk in trimmed.rchunks(8) {
                let mut word = 0_u32;
                for &byte in chunk {
                    word =
                        (word << 4) | native_big_int_digit(byte).expect("validated BigInt digit");
                }
                limbs.push(word);
            }
            return Self::from_limbs(negative, limbs);
        }
        if radix == 2 {
            let mut limbs = Vec::with_capacity(trimmed.len().div_ceil(32));
            for chunk in trimmed.rchunks(32) {
                let mut word = 0_u32;
                for &byte in chunk {
                    word = (word << 1) | u32::from(byte - b'0');
                }
                limbs.push(word);
            }
            return Self::from_limbs(negative, limbs);
        }
        if radix == 8 {
            let mut limbs = Vec::with_capacity((trimmed.len() * 3).div_ceil(32));
            let mut acc = 0_u64;
            let mut bits = 0_u32;
            for &byte in trimmed.iter().rev() {
                acc |= u64::from(byte - b'0') << bits;
                bits += 3;
                if bits >= 32 {
                    limbs.push(acc as u32);
                    acc >>= 32;
                    bits -= 32;
                }
            }
            if bits > 0 && acc != 0 {
                limbs.push(acc as u32);
            }
            return Self::from_limbs(negative, limbs);
        }
        if radix == 10 && trimmed.len() <= 38 {
            let mut magnitude = 0_u128;
            for &byte in trimmed {
                magnitude = magnitude * 10 + u128::from(byte - b'0');
            }
            return Self::from_u128_magnitude(negative, magnitude);
        }
        let (width, full_factor) = Self::radix_group(radix);
        let mut limbs = Vec::with_capacity(trimmed.len().div_ceil(width) + 1);
        limbs.push(0_u32);
        for chunk in trimmed.chunks(width) {
            let mut carry = 0_u64;
            let factor = if chunk.len() == width {
                for &byte in chunk {
                    carry = carry * u64::from(radix)
                        + u64::from(native_big_int_digit(byte).expect("validated BigInt digit"));
                }
                u64::from(full_factor)
            } else {
                let mut f = 1_u64;
                for &byte in chunk {
                    f *= u64::from(radix);
                    carry = carry * u64::from(radix)
                        + u64::from(native_big_int_digit(byte).expect("validated BigInt digit"));
                }
                f
            };
            for limb in &mut limbs {
                let value = u64::from(*limb) * factor + carry;
                *limb = value as u32;
                carry = value >> 32;
            }
            if carry != 0 {
                limbs.push(carry as u32);
            }
        }
        Self::from_limbs(negative, limbs)
    }

    fn format_uncached(&self, radix: u32) -> String {
        if self.is_zero() {
            return "0".into();
        }
        const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
        if radix == 16 {
            let top = *self.limbs.last().expect("non-empty BigInt");
            let top_nibbles = (32 - top.leading_zeros()).div_ceil(4) as usize;
            let mut output = Vec::with_capacity(
                usize::from(self.negative) + top_nibbles + (self.limbs.len() - 1) * 8,
            );
            if self.negative {
                output.push(b'-');
            }
            for shift in (0..top_nibbles).rev() {
                output.push(DIGITS[((top >> (shift * 4)) & 0xf) as usize]);
            }
            for &limb in self.limbs[..self.limbs.len() - 1].iter().rev() {
                for shift in (0..8).rev() {
                    output.push(DIGITS[((limb >> (shift * 4)) & 0xf) as usize]);
                }
            }
            return String::from_utf8(output).expect("ASCII BigInt output");
        }
        if radix == 2 {
            let top = *self.limbs.last().expect("non-empty BigInt");
            let top_bits = (32 - top.leading_zeros()) as usize;
            let mut output = Vec::with_capacity(
                usize::from(self.negative) + top_bits + (self.limbs.len() - 1) * 32,
            );
            if self.negative {
                output.push(b'-');
            }
            for shift in (0..top_bits).rev() {
                output.push(b'0' + ((top >> shift) & 1) as u8);
            }
            for &limb in self.limbs[..self.limbs.len() - 1].iter().rev() {
                for shift in (0..32).rev() {
                    output.push(b'0' + ((limb >> shift) & 1) as u8);
                }
            }
            return String::from_utf8(output).expect("ASCII BigInt output");
        }
        if radix == 8 {
            let total_bits = (self.limbs.len() - 1) * 32
                + (32 - self.limbs.last().expect("non-empty BigInt").leading_zeros()) as usize;
            let mut output =
                Vec::with_capacity(usize::from(self.negative) + total_bits.div_ceil(3));
            let mut acc = 0_u64;
            let mut bits = 0_u32;
            for &limb in &self.limbs {
                acc |= u64::from(limb) << bits;
                bits += 32;
                while bits >= 3 {
                    output.push(b'0' + (acc & 7) as u8);
                    acc >>= 3;
                    bits -= 3;
                }
            }
            if bits > 0 && acc != 0 {
                output.push(b'0' + (acc & 7) as u8);
            }
            while output.len() > 1 && output.last() == Some(&b'0') {
                output.pop();
            }
            if self.negative {
                output.push(b'-');
            }
            output.reverse();
            return String::from_utf8(output).expect("ASCII BigInt output");
        }
        if let Some(mut mag) = self.to_u128_magnitude() {
            let mut buf = [0_u8; 130];
            let mut pos = buf.len();
            let base = u128::from(radix);
            while mag != 0 {
                pos -= 1;
                buf[pos] = DIGITS[(mag % base) as usize];
                mag /= base;
            }
            if self.negative {
                pos -= 1;
                buf[pos] = b'-';
            }
            return std::str::from_utf8(&buf[pos..])
                .expect("ASCII BigInt output")
                .to_owned();
        }
        let (width, divisor) = Self::radix_group(radix);
        let mut limbs = self.limbs.clone();
        let mut output = Vec::with_capacity(limbs.len() * width + 1);
        while !(limbs.len() == 1 && limbs[0] == 0) {
            let mut remainder = 0_u64;
            for limb in limbs.iter_mut().rev() {
                let value = (remainder << 32) | u64::from(*limb);
                *limb = (value / u64::from(divisor)) as u32;
                remainder = value % u64::from(divisor);
            }
            while limbs.len() > 1 && limbs.last() == Some(&0) {
                limbs.pop();
            }
            let last = limbs.len() == 1 && limbs[0] == 0;
            for _ in 0..width {
                output.push(DIGITS[(remainder % u64::from(radix)) as usize]);
                remainder /= u64::from(radix);
                if last && remainder == 0 {
                    break;
                }
            }
        }
        if self.negative {
            output.push(b'-');
        }
        output.reverse();
        String::from_utf8(output).expect("ASCII BigInt output")
    }

    pub fn decimal(&self) -> &str {
        self.decimal.get_or_init(|| self.format_uncached(10))
    }

    fn format_radix(&self, radix: u32) -> String {
        if radix == 10 {
            self.decimal().to_owned()
        } else {
            self.format_uncached(radix)
        }
    }

    fn to_safe_int(&self) -> Option<i64> {
        if self.limbs.len() > 2 {
            return None;
        }
        let magnitude =
            u64::from(self.limbs[0]) | (u64::from(*self.limbs.get(1).unwrap_or(&0)) << 32);
        if magnitude > 9_007_199_254_740_991 {
            return None;
        }
        Some(if self.negative {
            -(magnitude as i64)
        } else {
            magnitude as i64
        })
    }

    fn equal(&self, other: &Self) -> bool {
        self.negative == other.negative && self.limbs == other.limbs
    }

    pub fn compare(&self, other: &Self) -> std::cmp::Ordering {
        if self.negative != other.negative {
            return if self.negative {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
        let magnitude = self
            .limbs
            .len()
            .cmp(&other.limbs.len())
            .then_with(|| self.limbs.iter().rev().cmp(other.limbs.iter().rev()));
        if self.negative {
            magnitude.reverse()
        } else {
            magnitude
        }
    }

    /// What tells two values apart, for a hash.
    pub fn content(&self) -> (bool, &[u32]) {
        (self.negative, &self.limbs)
    }

    pub fn hash(&self) -> i64 {
        let mut state = (0x811c9dc5_u32 ^ u32::from(self.negative)).wrapping_mul(0x01000193);
        for limb in &self.limbs {
            state = (state ^ limb).wrapping_mul(0x01000193);
        }
        i64::from(state as i32)
    }
}
