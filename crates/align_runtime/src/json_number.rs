//! Destination-width JSON decimal conversion using integer significands and rounding.
//!
//! Native floating-point multiply/divide fast paths depend on the caller's rounding mode.
//! Convert exactly representable integers directly. Other inputs use minimal-lexical's
//! integer Eisel-Lemire path and bounded stack bigint fallback.
//! The pinned dependency exposes these components; grammar is owned by JsonParser::number_span.
use minimal_lexical::{Float, extended_float::extended_to_float, number::Number};

#[inline]
fn significand<const BLOCKS: bool>(bytes: &[u8]) -> (u64, i128, Option<usize>, usize) {
    let mut mantissa = 0_u64;
    let mut kept = 0_u32;
    let mut discarded = 0_i128;
    let mut point = None;
    let mut end = 0;
    while let Some(&digit) = bytes.get(end) {
        if digit == b'e' || digit == b'E' {
            break;
        }
        if digit == b'.' {
            point = Some(end);
        } else if kept != 0 || digit != b'0' {
            // A group cannot straddle the point, the exponent or the 19-digit limit.
            if BLOCKS
                && kept <= 11
                && let Some(group) = bytes[end..].first_chunk::<8>()
                && let Some(block) = super::eight_decimal_digits(*group)
            {
                mantissa = mantissa * 100_000_000 + block;
                kept += 8;
                end += 8;
                continue;
            }
            if kept < 19 {
                mantissa = mantissa * 10 + u64::from(digit - b'0');
                kept += 1;
            } else {
                discarded += 1;
            }
        }
        end += 1;
    }
    (mantissa, discarded, point, end)
}

#[inline]
fn magnitude<F: Float>(bytes: &[u8]) -> F {
    // Keep short tokens free of the block test on every digit.
    let (mantissa, discarded, point, end) = if bytes.len() >= 8 {
        significand::<true>(bytes)
    } else {
        significand::<false>(bytes)
    };
    // An integer through 2^precision is exact under every rounding mode.
    // A truncated significand or a decimal scale still needs the rounding path.
    if end == bytes.len() && point.is_none() && discarded == 0 && mantissa <= F::MAX_MANTISSA_FAST_PATH {
        return F::from_u64(mantissa);
    }
    let mut exponent = 0_i128;
    if end < bytes.len() {
        let mut digits = &bytes[end + 1..];
        let negative = digits.first() == Some(&b'-');
        if matches!(digits.first(), Some(b'+' | b'-')) {
            digits = &digits[1..];
        }
        for &digit in digits {
            exponent = exponent
                .saturating_mul(10)
                .saturating_add(i128::from(digit - b'0'));
        }
        if negative {
            exponent = -exponent;
        }
    }
    let fraction_len = point.map_or(0, |point| end - point - 1);
    let decimal_exponent = exponent
        .saturating_sub(fraction_len as i128)
        .saturating_add(discarded);
    let num = Number {
        mantissa,
        exponent: i32::try_from(decimal_exponent).unwrap_or(if decimal_exponent < 0 {
            i32::MIN
        } else {
            i32::MAX
        }),
        many_digits: discarded != 0,
    };
    let mut fp = minimal_lexical::parse::moderate_path::<F>(&num);
    if fp.exp < 0 {
        fp.exp -= F::INVALID_FP;
        let integer = bytes[..point.unwrap_or(end)].trim_ascii_start_zero();
        let fraction = point
            .map_or(&[][..], |point| &bytes[point + 1..end])
            .trim_ascii_end_zero();
        fp = minimal_lexical::slow::slow::<F, _, _>(num, fp, integer.iter(), fraction.iter());
    }
    extended_to_float::<F>(fp)
}

// Slice-only trimming preserves input borrowing and never allocates or rewrites a token.
trait DecimalDigits {
    fn trim_ascii_start_zero(&self) -> &[u8];
    fn trim_ascii_end_zero(&self) -> &[u8];
}
impl DecimalDigits for [u8] {
    fn trim_ascii_start_zero(&self) -> &[u8] {
        &self[self.iter().position(|&b| b != b'0').unwrap_or(self.len())..]
    }
    fn trim_ascii_end_zero(&self) -> &[u8] {
        &self[..self
            .iter()
            .rposition(|&b| b != b'0')
            .map_or(0, |index| index + 1)]
    }
}

/// The nearest value of a decimal text whose grammar the caller has checked. Leading zeros are
/// allowed. A magnitude above the finite range gives an infinity.
#[inline]
pub(super) fn rounded<F: Float + core::ops::Neg<Output = F>>(text: &[u8]) -> F {
    match text.strip_prefix(b"-") {
        Some(positive) => -magnitude::<F>(positive),
        None => magnitude(text),
    }
}

pub(super) fn f32(text: &[u8]) -> Option<f32> {
    Some(rounded(text)).filter(|value: &f32| value.is_finite())
}

pub(super) fn f64(text: &[u8]) -> Option<f64> {
    Some(rounded(text)).filter(|value: &f64| value.is_finite())
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn r63_numeric_host_rounding_independence() {
        unsafe extern "C" {
            fn fegetround() -> i32;
            fn fesetround(mode: i32) -> i32;
        }
        struct Restore(i32);
        impl Drop for Restore {
            fn drop(&mut self) {
                unsafe {
                    fesetround(self.0);
                }
            }
        }
        let _restore = Restore(unsafe { fegetround() });
        #[cfg(target_arch = "x86_64")]
        let modes = [0, 0x400, 0x800, 0xc00];
        #[cfg(target_arch = "aarch64")]
        let modes = [0, 0x400000, 0x800000, 0xc00000];
        for mode in modes {
            assert_eq!(unsafe { fesetround(mode) }, 0);
            crate::r63_tests::r63_numeric_vectors();
            assert_eq!(
                unsafe { fegetround() },
                mode,
                "conversion does not mutate caller state"
            );
        }
    }

    #[test]
    fn r63_numeric_grouped_significands_match_scalar() {
        // Move the point and exponent across each group and rounding boundary.
        let digits = "123456789012345678901234567890";
        for left in 0..=digits.len() {
            for right in 1..=digits.len() {
                let integer = if left == 0 { "0" } else { &digits[..left] };
                for zeros in ["", "000000000"] {
                    let text = format!("{integer}.{zeros}{}e-12", &digits[..right]);
                    let bytes = text.as_bytes();
                    assert_eq!(super::significand::<true>(bytes), super::significand::<false>(bytes), "{text}");
                }
            }
        }
    }

    #[test]
    fn r63_numeric_long_significands_and_exponents() {
        for text in [
            format!("0.{}1e10001", "0".repeat(10000)),
            format!("1{}e-10000", "0".repeat(10000)),
            format!("0.3{}", "0".repeat(10000)),
            format!("1.000000059604644775390625{}1", "0".repeat(10000)),
            "1e999999999999999999999999999999999999999999999999999".into(),
            "-1e-999999999999999999999999999999999999999999999999999".into(),
            "0e999999999999999999999999999999999999999999999999999".into(),
        ] {
            assert_eq!(
                super::f32(text.as_bytes()).map(f32::to_bits),
                text.parse::<f32>()
                    .ok()
                    .filter(|x| x.is_finite())
                    .map(f32::to_bits)
            );
            assert_eq!(
                super::f64(text.as_bytes()).map(f64::to_bits),
                text.parse::<f64>()
                    .ok()
                    .filter(|x| x.is_finite())
                    .map(f64::to_bits)
            );
        }
    }
}
