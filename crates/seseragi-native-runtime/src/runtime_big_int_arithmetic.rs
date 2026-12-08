impl NativeBigInt {
    fn magnitude_order(left: &[u32], right: &[u32]) -> std::cmp::Ordering {
        left.len()
            .cmp(&right.len())
            .then_with(|| left.iter().rev().cmp(right.iter().rev()))
    }

    fn add_magnitudes(left: &[u32], right: &[u32]) -> Vec<u32> {
        let length = left.len().max(right.len());
        let mut result =
            Vec::with_capacity(length.checked_add(1).expect("BigInt allocation overflow"));
        let mut carry = 0_u64;
        for index in 0..length {
            let value = u64::from(*left.get(index).unwrap_or(&0))
                + u64::from(*right.get(index).unwrap_or(&0))
                + carry;
            result.push(value as u32);
            carry = value >> 32;
        }
        if carry != 0 {
            result.push(carry as u32);
        }
        result
    }

    // left >= right. Subtraction and normalization each visit a word once.
    fn subtract_magnitudes(left: &mut Vec<u32>, right: &[u32]) {
        let mut borrow = 0_i64;
        for (index, word) in left.iter_mut().enumerate() {
            let value = i64::from(*word) - i64::from(*right.get(index).unwrap_or(&0)) - borrow;
            *word = value as u32;
            borrow = i64::from(value < 0);
        }
        assert_eq!(borrow, 0, "Rust ABI: negative BigInt magnitude difference");
        while left.len() > 1 && left.last() == Some(&0) {
            left.pop();
        }
    }

    fn add_signed(
        left_negative: bool,
        left_limbs: &[u32],
        right_negative: bool,
        right_limbs: &[u32],
    ) -> Self {
        if left_limbs.len() <= 3 && right_limbs.len() <= 3 {
            let mut a = 0_u128;
            for (i, &w) in left_limbs.iter().enumerate() {
                a |= u128::from(w) << (i * 32);
            }
            let mut b = 0_u128;
            for (i, &w) in right_limbs.iter().enumerate() {
                b |= u128::from(w) << (i * 32);
            }
            return if left_negative == right_negative {
                Self::from_u128_magnitude(left_negative, a + b)
            } else if a >= b {
                Self::from_u128_magnitude(left_negative, a - b)
            } else {
                Self::from_u128_magnitude(right_negative, b - a)
            };
        }
        if left_negative == right_negative {
            return Self::from_limbs(left_negative, Self::add_magnitudes(left_limbs, right_limbs));
        }
        let (larger_neg, larger, smaller) =
            if Self::magnitude_order(left_limbs, right_limbs).is_lt() {
                (right_negative, right_limbs, left_limbs)
            } else {
                (left_negative, left_limbs, right_limbs)
            };
        let mut result = larger.to_vec();
        Self::subtract_magnitudes(&mut result, smaller);
        Self::from_limbs(larger_neg, result)
    }

    pub fn add(&self, right: &Self) -> Self {
        Self::add_signed(self.negative, &self.limbs, right.negative, &right.limbs)
    }

    fn subtract(&self, right: &Self) -> Self {
        Self::add_signed(self.negative, &self.limbs, !right.negative, &right.limbs)
    }

    fn multiply(&self, right: &Self) -> Self {
        if self.is_zero() || right.is_zero() {
            return Self::from_i64(0);
        }
        if self.limbs.len() <= 2 && right.limbs.len() <= 2 {
            let a =
                u128::from(self.limbs[0]) | (u128::from(*self.limbs.get(1).unwrap_or(&0)) << 32);
            let b =
                u128::from(right.limbs[0]) | (u128::from(*right.limbs.get(1).unwrap_or(&0)) << 32);
            return Self::from_u128_magnitude(self.negative != right.negative, a * b);
        }
        let length = self
            .limbs
            .len()
            .checked_add(right.limbs.len())
            .expect("BigInt allocation overflow");
        let mut result = vec![0_u32; length];
        for (i, &left) in self.limbs.iter().enumerate() {
            if left == 0 {
                continue;
            }
            let left_u64 = u64::from(left);
            let mut carry = 0_u64;
            for (j, &right_word) in right.limbs.iter().enumerate() {
                let value = left_u64 * u64::from(right_word) + u64::from(result[i + j]) + carry;
                result[i + j] = value as u32;
                carry = value >> 32;
            }
            result[i + right.limbs.len()] = carry as u32;
        }
        Self::from_limbs(self.negative != right.negative, result)
    }

    fn quotient_remainder(&self, divisor: &Self) -> (Self, Self) {
        assert!(!divisor.is_zero(), "Seseragi BigInt division by zero");
        if Self::magnitude_order(&self.limbs, &divisor.limbs).is_lt() {
            return (
                Self::from_i64(0),
                Self::from_limbs(self.negative, self.limbs.clone()),
            );
        }
        let quotient_negative = self.negative != divisor.negative;
        if let (Some(a), Some(b)) = (self.to_u128_magnitude(), divisor.to_u128_magnitude()) {
            return (
                Self::from_u128_magnitude(quotient_negative, a / b),
                Self::from_u128_magnitude(self.negative, a % b),
            );
        }
        if divisor.limbs.len() == 1 {
            let d = u64::from(divisor.limbs[0]);
            let mut quotient = vec![0_u32; self.limbs.len()];
            let mut rem = 0_u64;
            for index in (0..self.limbs.len()).rev() {
                let value = (rem << 32) | u64::from(self.limbs[index]);
                quotient[index] = (value / d) as u32;
                rem = value % d;
            }
            return (
                Self::from_limbs(quotient_negative, quotient),
                Self::from_limbs(self.negative, vec![rem as u32]),
            );
        }
        // Knuth Algorithm D (TAOCP Vol. 2, 4.3.1) in base 2^32.
        let n = divisor.limbs.len();
        let m = self.limbs.len() - n;
        let shift = divisor.limbs[n - 1].leading_zeros();
        let mut vn = vec![0_u32; n];
        let mut un = vec![0_u32; m + n + 1];
        if shift == 0 {
            vn.copy_from_slice(&divisor.limbs);
            un[..m + n].copy_from_slice(&self.limbs);
        } else {
            let inv_shift = 32 - shift;
            for i in (1..n).rev() {
                vn[i] = (divisor.limbs[i] << shift) | (divisor.limbs[i - 1] >> inv_shift);
            }
            vn[0] = divisor.limbs[0] << shift;
            un[m + n] = self.limbs[m + n - 1] >> inv_shift;
            for i in (1..m + n).rev() {
                un[i] = (self.limbs[i] << shift) | (self.limbs[i - 1] >> inv_shift);
            }
            un[0] = self.limbs[0] << shift;
        }
        let mut quotient = vec![0_u32; m + 1];
        let vn1 = u64::from(vn[n - 1]);
        let vn2 = u64::from(vn[n - 2]);
        for j in (0..=m).rev() {
            let numerator = (u64::from(un[j + n]) << 32) | u64::from(un[j + n - 1]);
            let mut qhat = numerator / vn1;
            let mut rhat = numerator % vn1;
            while qhat >= (1_u64 << 32) || qhat * vn2 > (rhat << 32) + u64::from(un[j + n - 2]) {
                qhat -= 1;
                rhat += vn1;
                if rhat >= (1_u64 << 32) {
                    break;
                }
            }
            let mut borrow = 0_i128;
            for i in 0..n {
                let p = u128::from(qhat) * u128::from(vn[i]);
                let sub = i128::from(un[j + i]) - borrow - i128::from(p as u32);
                un[j + i] = sub as u32;
                borrow = ((p >> 32) as i128) - (sub >> 32);
            }
            let sub = i128::from(un[j + n]) - borrow;
            un[j + n] = sub as u32;
            if sub < 0 {
                qhat -= 1;
                let mut carry = 0_u64;
                for i in 0..n {
                    let sum = u64::from(un[j + i]) + u64::from(vn[i]) + carry;
                    un[j + i] = sum as u32;
                    carry = sum >> 32;
                }
                un[j + n] = un[j + n].wrapping_add(carry as u32);
            }
            quotient[j] = qhat as u32;
        }
        let mut remainder = vec![0_u32; n];
        if shift == 0 {
            remainder.copy_from_slice(&un[..n]);
        } else {
            let inv_shift = 32 - shift;
            for i in 0..n - 1 {
                remainder[i] = (un[i] >> shift) | (un[i + 1] << inv_shift);
            }
            remainder[n - 1] = un[n - 1] >> shift;
        }
        (
            Self::from_limbs(quotient_negative, quotient),
            Self::from_limbs(self.negative, remainder),
        )
    }

    pub fn power(&self, exponent: i64) -> Self {
        let exponent = checked_int_value(exponent);
        assert!(exponent >= 0, "Seseragi BigInt negative exponent");
        if exponent == 0 {
            return Self::from_i64(1);
        }
        if exponent == 1 {
            return Self::from_limbs(self.negative, self.limbs.clone());
        }
        if self.is_zero() {
            return Self::from_i64(0);
        }
        if self.limbs.len() == 1 && self.limbs[0] == 1 {
            return Self::from_i64(if self.negative && (exponent & 1) == 1 {
                -1
            } else {
                1
            });
        }
        let mut remaining = exponent as u64;
        let mut result = Self::from_i64(1);
        let mut factor = Self::from_limbs(self.negative, self.limbs.clone());
        while remaining != 0 {
            if remaining & 1 != 0 {
                result = result.multiply(&factor);
            }
            remaining >>= 1;
            if remaining != 0 {
                factor = factor.multiply(&factor);
            }
        }
        result
    }
}

pub fn native_big_int_arithmetic(operator: &str, left: V, right: V) -> V {
    let V::BigInt(left) = left else {
        panic!("Rust ABI: expected BigInt left operand")
    };
    if operator == "**" {
        let V::Int(exponent) = right else {
            panic!("Rust ABI: expected BigInt Int exponent")
        };
        return V::BigInt(Shared::new(left.get().power(exponent)));
    }
    let V::BigInt(right) = right else {
        panic!("Rust ABI: expected BigInt right operand")
    };
    let (left, right) = (left.get(), right.get());
    let value = match operator {
        "+" => left.add(right),
        "-" => left.subtract(right),
        "*" => left.multiply(right),
        "/" => {
            assert!(!right.is_zero(), "Seseragi BigInt division by zero");
            left.quotient_remainder(right).0
        }
        "%" => {
            assert!(!right.is_zero(), "Seseragi BigInt remainder by zero");
            left.quotient_remainder(right).1
        }
        _ => panic!("Rust ABI: unsupported BigInt arithmetic operator"),
    };
    V::BigInt(Shared::new(value))
}

pub fn native_big_int_arithmetic_dictionary(identity: &'static str) -> V {
    let (method, operator) = match identity {
        "std/big-int::Add" => ("add", "+"),
        "std/big-int::Sub" => ("sub", "-"),
        "std/big-int::Mul" => ("mul", "*"),
        "std/big-int::Div" => ("div", "/"),
        "std/big-int::Rem" => ("rem", "%"),
        "std/big-int::Pow" => ("pow", "**"),
        _ => panic!("Rust ABI: unsupported BigInt arithmetic dictionary"),
    };
    V::dict(vec![(
        method,
        V::fun(vec![V::text(operator)], |captures, left| {
            V::fun(vec![captures[0].clone(), left], |captures, right| {
                native_big_int_arithmetic(native_text(&captures[0]), captures[1].clone(), right)
            })
        }),
    )])
}

pub fn native_big_int_constant_dictionary(one: bool) -> V {
    V::dict(vec![(
        if one { "one" } else { "zero" },
        V::fun(vec![V::Bool(one)], |captures, unit| {
            assert!(
                matches!(unit, V::Unit),
                "Rust ABI: expected BigInt constant Unit"
            );
            V::BigInt(Shared::new(NativeBigInt::from_i64(i64::from(
                captures[0].boolean(),
            ))))
        }),
    )])
}

#[cfg(test)]
mod big_int_arithmetic_tests {
    use super::*;

    #[test]
    fn signed_arithmetic_matches_independent_i128_results_at_word_boundaries() {
        let values = [
            i64::MIN,
            -9_007_199_254_740_991,
            -4_294_967_296,
            -1,
            0,
            1,
            4_294_967_295,
            4_294_967_296,
            9_007_199_254_740_991,
            i64::MAX,
        ];
        for left in values {
            for right in values {
                let (a, b) = (NativeBigInt::from_i64(left), NativeBigInt::from_i64(right));
                let (x, y) = (i128::from(left), i128::from(right));
                assert_eq!(a.add(&b).decimal(), (x + y).to_string());
                assert_eq!(a.subtract(&b).decimal(), (x - y).to_string());
                assert_eq!(a.multiply(&b).decimal(), (x * y).to_string());
                if right != 0 {
                    let (quotient, remainder) = a.quotient_remainder(&b);
                    assert_eq!(quotient.decimal(), (x / y).to_string());
                    assert_eq!(remainder.decimal(), (x % y).to_string());
                    assert!(quotient.multiply(&b).add(&remainder).equal(&a));
                }
            }
        }
    }

    #[test]
    fn multiword_division_matches_python_vectors_and_truncates_toward_zero() {
        // Expected values were computed independently with Python integers.
        for left_negative in [false, true] {
            for right_negative in [false, true] {
                let a = NativeBigInt::from_digits(left_negative, b"231584178474632390847141970017375815707220534065123005005841917230689795715129", 10);
                let b =
                    NativeBigInt::from_digits(right_negative, b"79228162514264337593543950433", 10);
                let (q, r) = a.quotient_remainder(&b);
                let expected_q = if left_negative != right_negative {
                    "-2923003274661805836407369661853897689020802007040"
                } else {
                    "2923003274661805836407369661853897689020802007040"
                };
                let expected_r = if left_negative {
                    "-347130829978233118666809"
                } else {
                    "347130829978233118666809"
                };
                assert_eq!(q.decimal(), expected_q);
                assert_eq!(r.decimal(), expected_r);
                assert!(q.multiply(&b).add(&r).equal(&a));
                assert!(NativeBigInt::magnitude_order(&r.limbs, &b.limbs).is_lt());
            }
        }
    }

    #[test]
    fn power_is_exact_and_keeps_logarithmic_safe_int_exponents_and_typed_errors() {
        assert_eq!(NativeBigInt::from_i64(0).power(0).decimal(), "1");
        assert_eq!(
            NativeBigInt::from_i64(-2).power(129).decimal(),
            "-680564733841876926926749214863536422912"
        );
        for (base, exponent, expected) in [
            (-1, 9_007_199_254_740_991, "-1"),
            (-1, 9_007_199_254_740_990, "1"),
            (0, 9_007_199_254_740_991, "0"),
        ] {
            assert_eq!(
                NativeBigInt::from_i64(base).power(exponent).decimal(),
                expected
            );
        }
        {
            let zero = native_big_int_constant_dictionary(false)
                .field("zero")
                .apply(V::Unit);
            let one = native_big_int_constant_dictionary(true)
                .field("one")
                .apply(V::Unit);
            assert_eq!(zero.render(), "0");
            assert_eq!(one.render(), "1");
            for operation in [
                "std/big-int::checkedDivide",
                "std/big-int::checkedRemainder",
            ] {
                let error =
                    native_big_int_standard_operation(operation, vec![zero.clone(), one.clone()]);
                assert!(error.tagged("std/prelude::Left"));
                assert!(error.payload().tagged("std/big-int::BigIntDivisionByZero"));
            }
            let error = native_big_int_standard_operation(
                "std/big-int::checkedPower",
                vec![V::Int(-2), one.clone()],
            );
            assert!(error.tagged("std/prelude::Left"));
            assert!(error
                .payload()
                .tagged("std/big-int::NegativeBigIntExponent"));
            assert!(matches!(error.payload().payload(), V::Int(-2)));
        }
        clear_dictionaries();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn saved_arithmetic_methods_keep_explicit_managed_captures_and_collect_cycles() {
        enable_cycle_collection();
        let left = native_big_int_parse("4294967296").payload();
        let cell = V::reference(left.clone());
        let add = native_big_int_arithmetic_dictionary("std/big-int::Add")
            .field("add")
            .apply(left.clone());
        assert_eq!(add.apply(left.clone()).render(), "8589934592");
        let capture = V::fun(vec![cell.clone(), add.clone()], |c, _| {
            c[1].apply(c[0].read_reference())
        });
        cell.write_reference(V::Tuple(Shared::new(vec![
            cell.clone(),
            left.clone(),
            capture.clone(),
        ])));
        assert_eq!(collect_cycles().unwrap().reclaimed, 0);
        drop((left, cell, add, capture));
        assert!(collect_cycles().unwrap().reclaimed > 0);
        clear_dictionaries();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn knuth_division_add_back_and_power_of_two_radix_edge_cases() {
        // Classic Knuth Algorithm D add-back trigger (base 2^32):
        // dividend = [0, 0, 0xffff_ffff, 0xffff_fffe, 0x7fff_ffff]
        // divisor  = [0xffff_ffff, 0xffff_ffff, 0x8000_0000] (shift == 0)
        // Here qhat is overestimated by 1 even after the two-limb test, exercising add-back.
        let add_back_dividend =
            NativeBigInt::from_limbs(false, vec![0, 0, 0xffff_ffff, 0xffff_fffe, 0x7fff_ffff]);
        let add_back_divisor =
            NativeBigInt::from_limbs(false, vec![0xffff_ffff, 0xffff_ffff, 0x8000_0000]);
        let (q, r) = add_back_dividend.quotient_remainder(&add_back_divisor);
        assert!(NativeBigInt::magnitude_order(&r.limbs, &add_back_divisor.limbs).is_lt());
        assert!(q
            .multiply(&add_back_divisor)
            .add(&r)
            .equal(&add_back_dividend));

        // Non-zero normalization shift (top limb == 1) and single-limb divisor on >4 limbs.
        let shift_dividend =
            NativeBigInt::from_limbs(true, vec![1, 0xffff_ffff, 0, 0x1234_5678, 0xdead_beef, 7]);
        let shift_divisor = NativeBigInt::from_limbs(false, vec![0x9999_9999, 0x5555_5555, 1]);
        let (qs, rs) = shift_dividend.quotient_remainder(&shift_divisor);
        assert!(qs.negative && rs.negative);
        assert!(NativeBigInt::magnitude_order(&rs.limbs, &shift_divisor.limbs).is_lt());
        assert!(qs.multiply(&shift_divisor).add(&rs).equal(&shift_dividend));

        let single_divisor = NativeBigInt::from_i64(0x7fff_ffff);
        let (q1, r1) = shift_dividend.quotient_remainder(&single_divisor);
        assert!(NativeBigInt::magnitude_order(&r1.limbs, &single_divisor.limbs).is_lt());
        assert!(q1.multiply(&single_divisor).add(&r1).equal(&shift_dividend));

        // Power-of-two radix roundtrips across limb/bit boundaries (radixes 2, 8, 16).
        for radix in [2_u32, 8, 16] {
            let formatted = shift_dividend.format_radix(radix);
            let digits = formatted.strip_prefix('-').unwrap();
            let reparsed = NativeBigInt::from_digits(true, digits.as_bytes(), radix);
            assert!(reparsed.equal(&shift_dividend));
            // Leading zeros in radix input must normalize cleanly.
            let padded = format!("00000000{digits}");
            assert!(
                NativeBigInt::from_digits(true, padded.as_bytes(), radix).equal(&shift_dividend)
            );
        }
        assert!(NativeBigInt::from_digits(true, b"000000", 16).is_zero());
        assert!(!NativeBigInt::from_digits(true, b"000000", 16).negative);
        assert!(NativeBigInt::from_digits(true, b"000000", 8).is_zero());
        assert!(NativeBigInt::from_digits(true, b"000000", 2).is_zero());
    }
}
