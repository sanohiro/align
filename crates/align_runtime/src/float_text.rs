//! The shortest decimal text which reads back as the same `f32` or `f64`.
//!
//! The digits come from Schubfach (Raffaello Giulietti, "The Schubfach way to render doubles").
//! Finding them and writing them are separate, so that the caller can reserve the exact length.

use crate::{decimal_digits, write_decimal};

/// The canonical text of a float: positional, always with a point, and `inf`, `-inf` or `NaN`.
pub(crate) struct FloatText {
    negative: bool,
    /// The complete text after the sign when it does not come from digits.
    word: &'static [u8],
    /// The value is `digits * 10^exponent`, and `count` is the number of digits.
    digits: u64,
    exponent: i32,
    count: usize,
}

impl From<f32> for FloatText {
    #[inline(always)]
    fn from(value: f32) -> Self {
        Self::new::<23, 0xff>(u64::from(value.to_bits() & (u32::MAX >> 1)), value.is_sign_negative())
    }
}

impl From<f64> for FloatText {
    #[inline(always)]
    fn from(value: f64) -> Self {
        Self::new::<52, 0x7ff>(value.to_bits() & (u64::MAX >> 1), value.is_sign_negative())
    }
}

impl FloatText {
    /// `magnitude` holds the bits below the sign: an exponent field whose largest value is
    /// `SPECIAL`, over `FRACTION` bits.
    #[inline(always)]
    fn new<const FRACTION: u32, const SPECIAL: u64>(magnitude: u64, negative: bool) -> Self {
        let fraction = magnitude & ((1 << FRACTION) - 1);
        let field = magnitude >> FRACTION;
        let word = |word, negative| Self { negative, word, digits: 0, exponent: 0, count: 0 };
        if field == SPECIAL {
            return if fraction == 0 { word(b"inf", negative) } else { word(b"NaN", false) };
        }
        if magnitude == 0 {
            return word(b"0.0", negative);
        }
        // The value is `significand * 2^scale`.
        let bias = SPECIAL >> 1;
        let normal = field != 0;
        let significand = fraction | u64::from(normal) << FRACTION;
        let scale = i32::try_from((field + u64::from(!normal)).cast_signed() - bias.cast_signed())
            .unwrap_or(0)
            - FRACTION.cast_signed();
        let (mut digits, mut exponent) =
            if (-FRACTION.cast_signed()..=0).contains(&scale)
                && significand.trailing_zeros() >= scale.unsigned_abs()
            {
                // An integer below 2^(FRACTION + 1). No other integer rounds to it.
                (significand >> -scale, 0)
            } else {
                shortest(significand, scale, fraction == 0 && field > 1)
            };
        if exponent < 0 && digits.is_multiple_of(10) {
            // 0.25 arrives as 16 digits. The value is not an integer, since those have a
            // nonnegative exponent here, so all zeros at the end lie after the point.
            digits = remove_zeros::<100_000_000, 8>(digits, &mut exponent);
            digits = remove_zeros::<10_000, 4>(digits, &mut exponent);
            digits = remove_zeros::<100, 2>(digits, &mut exponent);
            digits = remove_zeros::<10, 1>(digits, &mut exponent);
        }
        Self { negative, word: b"", digits, exponent, count: decimal_digits(digits) }
    }

    /// The distance between the last digit and the point.
    fn places(&self) -> usize {
        size(self.exponent.unsigned_abs())
    }

    #[inline(always)]
    pub(crate) fn len(&self) -> usize {
        let body = if !self.word.is_empty() {
            self.word.len()
        } else if self.exponent >= 0 {
            self.count + self.places() + 2
        } else if self.count > self.places() {
            self.count + 1
        } else {
            2 + self.places()
        };
        usize::from(self.negative) + body
    }

    /// Write the text.
    ///
    /// # Safety
    /// `out` must be valid for writing [`FloatText::len`] bytes, all of which are written.
    #[inline(always)]
    pub(crate) unsafe fn write(&self, mut out: *mut u8) {
        // SAFETY: every branch writes the bytes which `len` counts for it, from the front on.
        unsafe {
            if self.negative {
                out.write(b'-');
                out = out.add(1);
            }
            let places = self.places();
            if !self.word.is_empty() {
                out.copy_from_nonoverlapping(self.word.as_ptr(), self.word.len());
            } else if self.exponent >= 0 {
                write_decimal(out, self.count, self.digits);
                if places != 0 {
                    out.add(self.count).write_bytes(b'0', places);
                }
                out.add(self.count + places).cast::<[u8; 2]>().write(*b".0");
            } else if self.count > places {
                // At least one digit is before the point, so at most 16 are after it.
                let unit = 10u64.pow(self.exponent.unsigned_abs());
                let whole = self.count - places;
                write_decimal(out, whole, self.digits / unit);
                out.add(whole).write(b'.');
                write_decimal(out.add(whole + 1), places, self.digits % unit);
            } else {
                out.cast::<[u8; 2]>().write(*b"0.");
                let zeros = places - self.count;
                if zeros != 0 {
                    out.add(2).write_bytes(b'0', zeros);
                }
                write_decimal(out.add(2 + zeros), self.count, self.digits);
            }
        }
    }
}

/// Divide by `POWER = 10^ZEROS` if nothing is lost.
#[inline(always)]
fn remove_zeros<const POWER: u64, const ZEROS: i32>(digits: u64, exponent: &mut i32) -> u64 {
    if digits.is_multiple_of(POWER) {
        *exponent += ZEROS;
        digits / POWER
    } else {
        digits
    }
}

/// Lossless on every target: `usize` has at least 32 bits.
#[inline(always)]
fn size(n: u32) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

/// The position of `10^0` in the table.
const ZERO_POWER: usize = 292;
const POWERS: usize = 617;

/// `10^k` for `k` from -292 to 324 as 128 significant bits, rounded up.
static POWERS_OF_TEN: [(u64, u64); POWERS] = powers_of_ten();

const fn powers_of_ten() -> [(u64, u64); POWERS] {
    // Little-endian limbs. 10^324 has 1,077 bits, and 2^1279 / 10^292 still has 309.
    const LIMBS: usize = 20;
    const fn leading(limbs: &[u64; LIMBS], mut inexact: bool) -> (u64, u64) {
        let mut top = LIMBS - 1;
        while limbs[top] == 0 {
            top -= 1;
        }
        let mut part = [0u64; 3];
        let mut at = 0;
        while at <= top {
            if at < 3 {
                part[at] = limbs[top - at];
            } else if limbs[top - at] != 0 {
                inexact = true;
            }
            at += 1;
        }
        let shift = part[0].leading_zeros();
        let wide = (part[0] as u128) << 64 | part[1] as u128;
        let bits = if shift == 0 { wide } else { wide << shift | (part[2] >> (64 - shift)) as u128 };
        inexact |= part[2] << shift != 0;
        let bits = bits + inexact as u128;
        ((bits >> 64) as u64, bits as u64)
    }
    let mut table = [(0, 0); POWERS];
    let mut limbs = [0u64; LIMBS];
    limbs[0] = 1;
    let mut k = ZERO_POWER;
    while k < POWERS {
        table[k] = leading(&limbs, false);
        let mut carry = 0u128;
        let mut i = 0;
        while i < LIMBS {
            carry += limbs[i] as u128 * 10;
            limbs[i] = carry as u64;
            carry >>= 64;
            i += 1;
        }
        k += 1;
    }
    let mut limbs = [0u64; LIMBS];
    limbs[LIMBS - 1] = 1 << 63;
    let mut k = ZERO_POWER;
    while k > 0 {
        k -= 1;
        // Dividing one step at a time rounds down exactly as a single division would.
        let mut rest = 0u128;
        let mut i = LIMBS;
        while i > 0 {
            i -= 1;
            rest = rest << 64 | limbs[i] as u128;
            limbs[i] = (rest / 10) as u64;
            rest %= 10;
        }
        table[k] = leading(&limbs, true);
    }
    table
}

/// The digits and the exponent of the shortest decimal which rounds to `significand * 2^scale`,
/// and of those the closest one. `close` tells that the next float below is only half as far away
/// as the next one above.
#[inline(never)]
fn shortest(significand: u64, scale: i32, close: bool) -> (u64, i32) {
    // A boundary belongs to the value when its significand is even.
    let odd = significand & 1;
    let four = 4 * significand;
    // floor(log10(2^scale)), or floor(log10(3/4 * 2^scale)) for the closer boundary.
    let k = (scale * 1_262_611 - if close { 524_031 } else { 0 }) >> 22;
    // scale + floor(log2(10^-k)) + 1, which is 1 to 4.
    let shift = scale + ((-k * 1_741_647) >> 19) + 1;
    let (high, low) = if k <= 0 {
        POWERS_OF_TEN[ZERO_POWER + size(k.unsigned_abs())]
    } else {
        POWERS_OF_TEN[ZERO_POWER - size(k.unsigned_abs())]
    };
    // The product with the power of ten. A lost fraction is kept in the lowest bit.
    let scaled = |quarter: u64| {
        let quarter = u128::from(quarter << shift);
        let product = quarter * u128::from(high) + ((quarter * u128::from(low)) >> 64);
        (product >> 64) as u64 | u64::from(product as u64 > 1)
    };
    let value = scaled(four);
    let lower = scaled(four - 2 + u64::from(close)) + odd;
    let upper = scaled(four + 2) - odd;
    let whole = value / 4;
    if whole >= 10 {
        let tens = whole / 10;
        let below = lower <= 40 * tens;
        let above = 40 * tens + 40 <= upper;
        if below != above {
            return (tens + u64::from(above), k + 1);
        }
    }
    let below = lower <= 4 * whole;
    let above = 4 * whole + 4 <= upper;
    if below != above {
        return (whole + u64::from(above), k);
    }
    // Both or neither are inside: take the closer one, and the upper one from the middle on, as
    // the standard formatter does.
    (whole + u64::from(value >= 4 * whole + 2), k)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(value: impl Into<FloatText> + std::fmt::Display + Copy) {
        let mut expected = value.to_string();
        if !expected.contains(['.', 'n', 'N']) {
            expected.push_str(".0");
        }
        let text: FloatText = value.into();
        let mut actual = [0xa5; 400];
        assert_eq!(text.len(), expected.len(), "{expected}");
        unsafe { text.write(actual.as_mut_ptr()) };
        assert_eq!(&actual[..expected.len()], expected.as_bytes(), "{expected}");
        assert!(actual[expected.len()..].iter().all(|&byte| byte == 0xa5), "{expected}");
    }

    fn check_f64(bits: u64) {
        check(f64::from_bits(bits));
        check(f64::from_bits(bits ^ (1 << 63)));
    }

    #[test]
    fn float_text_agrees_with_the_standard_formatter() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut random = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let small = |n: u64| i32::try_from(n).unwrap_or(0);
        // Every exponent, at a power of two, next to it, and in between.
        for exponent in 0..=0x7ffu64 {
            for fraction in [0, 1, 2, 3, (1 << 51) - 1, 1 << 51, (1 << 52) - 2, (1 << 52) - 1, random() >> 12] {
                check_f64(exponent << 52 | fraction);
            }
        }
        for exponent in 0..=0xffu32 {
            for fraction in [0, 1, 2, 3, (1 << 22) - 1, 1 << 22, (1 << 23) - 2, (1 << 23) - 1] {
                check(f32::from_bits(exponent << 23 | fraction));
                check(-f32::from_bits(exponent << 23 | fraction));
            }
        }
        for _ in 0..40_000 {
            let bits = random();
            check_f64(bits);
            check(f32::from_bits(u32::try_from(bits >> 32).unwrap_or(0)));
            // Few digits, then every place for the point.
            let digits = (bits >> 20) % 1_000_000;
            check(digits as f64 / 10f64.powi(small(bits % 12)));
            check(digits as f32 / 10f32.powi(small(bits % 9)));
            check(digits as f64 * 10f64.powi(small(bits % 20)));
        }
    }

    #[test]
    #[ignore = "exhaustive over f32 and a long random run over f64"]
    fn float_text_exhaustive() {
        std::thread::scope(|scope| {
            for part in 0..8u32 {
                scope.spawn(move || {
                    for bits in part << 28..=(part << 28 | 0x0fff_ffff) {
                        check(f32::from_bits(bits));
                    }
                    let mut state = 0x1234_5678_9abc_def1 + u64::from(part);
                    for _ in 0..100_000_000u32 {
                        state ^= state << 13;
                        state ^= state >> 7;
                        state ^= state << 17;
                        check(f64::from_bits(state));
                    }
                });
            }
        });
    }
}
