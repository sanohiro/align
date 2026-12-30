//! Destination-width JSON decimal conversion using integer significands and rounding.
//!
//! Native floating-point multiply/divide fast paths depend on the caller's rounding mode.
//! Convert exactly representable integers directly. Other inputs use minimal-lexical's
//! integer Eisel-Lemire path and bounded stack bigint fallback.
//! The pinned dependency exposes these components. `read` and `integer` check the JSON grammar
//! while they gather the digits; the other entries take a span whose grammar the caller has
//! checked, as JsonParser::number_span does for a number which is only skipped.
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

/// The nearest value of an exact significand times a power of ten, or `None` where only the
/// digits themselves can decide the rounding.
#[inline]
fn scaled<F: Float>(mantissa: u64, scale: i64) -> Option<F> {
    // An integer through 2^precision is exact under every rounding mode.
    if scale == 0 && mantissa <= F::MAX_MANTISSA_FAST_PATH {
        return Some(F::from_u64(mantissa));
    }
    let exponent = i32::try_from(scale).unwrap_or(if scale < 0 { i32::MIN } else { i32::MAX });
    let fp = minimal_lexical::parse::moderate_path::<F>(&Number { mantissa, exponent, many_digits: false });
    (fp.exp >= 0).then(|| extended_to_float::<F>(fp))
}

/// The value of the digits which the eight bytes at `at` begin with, and how many there are. That
/// has no pattern, so no branch is taken on it. `None` where the text ends before.
#[inline(always)]
fn digits(text: &[u8], at: usize) -> Option<(u64, usize)> {
    let word = u64::from_le_bytes(*text.get(at..)?.first_chunk()?);
    // As in `eight_decimal_digits`: exact up to the first byte which is no digit.
    let other = (word.wrapping_sub(0x3030_3030_3030_3030) | word.wrapping_add(0x4646_4646_4646_4646)) & 0x8080_8080_8080_8080;
    let bits = other.trailing_zeros() & !7;
    if bits == 0 {
        return Some((0, 0));
    }
    // The digits move to the last bytes of the word, and zeros come before them.
    let word = (word & 0x0f0f_0f0f_0f0f_0f0f) << (bits.wrapping_neg() & 63);
    let pairs = (word * 10 + (word >> 8)) & 0x00ff_00ff_00ff_00ff;
    let quads = (pairs * 100 + (pairs >> 16)) & 0x0000_ffff_0000_ffff;
    Some(((quads & 0xffff) * 10_000 + (quads >> 32), usize::try_from(bits / 8).ok()?))
}

/// The value of the digits at the start of `text` and how many there are. `None` with twenty and
/// more, and where the text ends within a word which has to be looked at: the first one, or the
/// one after a full one.
#[inline(always)]
fn short_digits(text: &[u8]) -> Option<(u64, usize)> {
    const POWERS: [u64; 9] = [1, 10, 100, 1000, 10_000, 100_000, 1_000_000, 10_000_000, 100_000_000];
    let (mut value, mut count) = digits(text, 0)?;
    if count == 8 {
        let (low, more) = digits(text, 8)?;
        value = value * POWERS.get(more)? + low;
        count += more;
        if more == 8 {
            // Whatever nineteen digits are, they fit in 64 bits.
            let (low, more) = digits(text, 16)?;
            value = value * POWERS.get(..4)?.get(more)? + low;
            count += more;
        }
    }
    Some((value, count))
}

/// The same for any digits whose value fits in 64 bits.
fn any_digits(text: &[u8]) -> Option<(u64, usize)> {
    let mut value = 0_u64;
    for (count, byte) in text.iter().enumerate() {
        match byte.wrapping_sub(b'0') {
            digit @ 0..=9 => value = value.checked_mul(10)?.checked_add(u64::from(digit))?,
            _ => return Some((value, count)),
        }
    }
    Some((value, text.len()))
}

/// The JSON integer which starts at `start` and the place where it ends, or `None` where the text
/// there is not one (`-?int`, no leading zero before a digit) or a field of `width` bytes cannot
/// hold it. The value is given as the low bytes of a word.
#[inline(always)]
pub(super) fn integer(src: &[u8], start: usize, width: usize, signed: bool) -> Option<(u64, usize)> {
    // With twenty digits, next to the end of the text, and for a text which is refused.
    #[inline(never)]
    fn any_integer(src: &[u8], start: usize, width: usize, signed: bool) -> Option<(u64, usize)> {
        integer_of(any_digits, src, start, width, signed)
    }
    // A single digit is worth a branch: a table of flags or classes has nothing else.
    if let Some(&[digit @ b'0'..=b'9', next]) = src.get(start..).and_then(|text| text.first_chunk()) && !next.is_ascii_digit() {
        return Some((u64::from(digit - b'0'), start + 1));
    }
    match integer_of(short_digits, src, start, width, signed) {
        None => any_integer(src, start, width, signed),
        read => read,
    }
}

/// [`integer`] with one of the two ways to read its digits.
#[inline(always)]
fn integer_of(digits: fn(&[u8]) -> Option<(u64, usize)>, src: &[u8], start: usize, width: usize, signed: bool) -> Option<(u64, usize)> {
    let text = src.get(start..)?;
    // A sign is guessed by a branch: the place of the digits must not wait for that byte.
    let (text, negative) = match text.split_first()? {
        (b'-', text) => {
            core::hint::cold_path();
            (text, true)
        }
        _ => (text, false),
    };
    let (value, count) = digits(text)?;
    // One branch, which is never taken for an integer.
    if (count == 0) | ((count > 1) & (text.first() == Some(&b'0'))) {
        return None;
    }
    // Only the sign of a zero is taken for an unsigned field, and by `u64` not even that.
    if negative && !signed && (value != 0 || width == 8) {
        return None;
    }
    let most = u64::MAX.checked_shr(u32::try_from(64 - 8 * width + usize::from(signed)).ok()?)? + u64::from(negative);
    let end = start + usize::from(negative) + count;
    (value <= most).then_some((if negative { value.wrapping_neg() } else { value }, end))
}

/// The JSON number which starts at `start` and the place where it ends, or `None` where the text
/// there is not a number (`-?int(.digits)?([eE][+-]?digits)?`, no leading zero before a digit).
/// The grammar and the significand are read in one pass. A number of more than nineteen digits,
/// and one whose rounding its first nineteen cannot decide, is read again by [`magnitude`].
#[inline]
pub(super) fn read<F: Float + core::ops::Neg<Output = F>>(src: &[u8], start: usize) -> Option<(F, usize)> {
    let digit = |at: usize| src.get(at).map(|byte| byte.wrapping_sub(b'0')).filter(|&digit| digit < 10);
    let negative = src.get(start) == Some(&b'-');
    let first = start + usize::from(negative);
    let mut at = first;
    // More than nineteen digits wrap; the count below finds them.
    let mut mantissa = 0_u64;
    while let Some(value) = digit(at) {
        mantissa = mantissa.wrapping_mul(10).wrapping_add(u64::from(value));
        at += 1;
    }
    let mut digits = at - first;
    if digits == 0 || (digits > 1 && src.get(first) == Some(&b'0')) {
        return None;
    }
    let mut scale = 0_i64;
    if src.get(at) == Some(&b'.') {
        let point = at;
        at += 1;
        while let Some(block) = src.get(at..).and_then(|rest| rest.first_chunk::<8>()).and_then(|group| super::eight_decimal_digits(*group)) {
            mantissa = mantissa.wrapping_mul(100_000_000).wrapping_add(block);
            at += 8;
        }
        while let Some(value) = digit(at) {
            mantissa = mantissa.wrapping_mul(10).wrapping_add(u64::from(value));
            at += 1;
        }
        let fraction = at - point - 1;
        if fraction == 0 {
            return None;
        }
        digits += fraction;
        scale = -i64::try_from(fraction).ok()?;
    }
    if let Some(b'e' | b'E') = src.get(at) {
        at += 1;
        let down = src.get(at) == Some(&b'-');
        at += usize::from(down || src.get(at) == Some(&b'+'));
        let from = at;
        let mut exponent = 0_i64;
        while let Some(value) = digit(at) {
            // Above this every value is zero or beyond the finite range.
            if exponent < 100_000_000 {
                exponent = exponent * 10 + i64::from(value);
            }
            at += 1;
        }
        if at == from {
            return None;
        }
        scale += if down { -exponent } else { exponent };
    }
    let exact = if digits <= 19 { scaled::<F>(mantissa, scale) } else { None };
    let magnitude = exact.unwrap_or_else(|| magnitude::<F>(&src[first..at]));
    Some((if negative { -magnitude } else { magnitude }, at))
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

    /// One pass over a number gives what the grammar scan and the conversion of its span give, at
    /// either width and wherever the number stands: the same refusals, the same end and the same
    /// bits, which are also those of the standard library.
    #[test]
    fn json_number_one_pass_matches_span_then_round() {
        let mut seed = 0x243f_6a88_85a3_08d3_u64;
        let mut random = move |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            usize::try_from(seed % u64::try_from(below).unwrap_or(1)).unwrap_or(0)
        };
        let signs = ["", "", "-", "-", "+", "--"];
        let exponents = [
            "", "", "", "e", "e+", "E-", "e5", "E+5", "e-5", "e22", "e23", "e-22", "e308", "e309", "e-307", "e-308", "e-323", "e-324",
            "e-325", "e400", "e-400", "e0000000000000000000005", "e-00", "e99999999", "e100000000", "e-100000001", "e99999999999999999999",
            "e-99999999999999999999", "e1.5", "e5e5",
        ];
        // Also bytes above ASCII, which the eight bytes examined after the point may hold.
        let after = ["", "", ",", " ", "]", "}", "x", "-", "\"", "\n1", "é", "０１２", "\u{b0}\u{b9}\u{b3}\u{b2}"];
        let mut accepted = 0;
        let mut long = 0;
        // Values between two neighbours of either width, and the ends of the finite range.
        let hard = [
            "9007199254740993", "9007199254740995", "18014398509481986", "16777217", "33554434", "16777217.0", "1.6777217e7",
            "900719925474099.3e1", "1.00000017881393432617", "8.5e22", "1e23", "4.35e23", "0.1e-323", "2.4703282292062327e-324",
            "2.4703282292062328e-324", "7.0064923216240854e-46", "1.401298464324817e-45", "1.7976931348623157e308",
            "1.7976931348623158e308", "1.7976931348623159e308", "3.4028235e38", "3.4028236e38", "2.2250738585072011e-308",
            "9999999999999999999", "10000000000000000000", "0.9999999999999999999", "0.09999999999999999999", "-0", "-0.0", "0e5",
        ];
        for round in 0..400_000 + hard.len() {
            let digits = |most: usize, random: &mut dyn FnMut(usize) -> usize| -> String {
                let zeros = if random(4) == 0 { random(most) } else { 0 };
                let rest = random(most + 1);
                (0..zeros).map(|_| '0').chain((0..rest).map(|_| char::from(b"0123456789"[random(10)]))).collect()
            };
            // Lengths around the eight digits of a block and the nineteen of an exact significand.
            let most = [1, 3, 9, 17, 20, 40][random(6)];
            let integer = match random(8) { 0 => String::new(), 1 => "0".into(), _ => digits(most, &mut random) };
            let fraction = match random(4) { 0 => String::new(), 1 => format!(".{}", digits(8, &mut random)), _ => format!(".{}", digits(most, &mut random)) };
            let lead = ["", "", " ", "[", "x1"][random(5)];
            let number = match hard.get(round) {
                Some(&number) => number.to_string(),
                None => format!("{}{integer}{fraction}{}", signs[random(signs.len())], exponents[random(exponents.len())]),
            };
            let text = format!("{lead}{number}{}", after[random(after.len())]);
            let (bytes, start) = (text.as_bytes(), lead.len());
            let mut parser = crate::JsonParser::new(bytes);
            parser.pos = start;
            let span = parser.number_span();
            let wide = super::read::<f64>(bytes, start).map(|(value, end)| (value.to_bits(), end));
            let narrow = super::read::<f32>(bytes, start).map(|(value, end)| (value.to_bits(), end));
            assert_eq!(wide, span.map(|span| (super::rounded::<f64>(span).to_bits(), parser.pos)), "{round} {text}");
            assert_eq!(narrow, span.map(|span| (super::rounded::<f32>(span).to_bits(), parser.pos)), "{round} {text}");
            if let Some(span) = span {
                let span = core::str::from_utf8(span).expect("ASCII");
                assert_eq!(wide.map(|read| read.0), span.parse::<f64>().ok().map(f64::to_bits), "{round} {text}");
                assert_eq!(narrow.map(|read| read.0), span.parse::<f32>().ok().map(f32::to_bits), "{round} {text}");
                accepted += 1;
                // The digits of the significand decide; those of the exponent do not count.
                let significand = span.split(['e', 'E']).next().unwrap_or(span);
                long += usize::from(significand.bytes().filter(u8::is_ascii_digit).count() > 19);
            }
        }
        // Both the numbers read in one pass and those read again are well represented.
        assert!(accepted > 100_000 && long > 20_000 && accepted - long > 50_000, "{accepted} {long}");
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
                Some(super::rounded::<f32>(text.as_bytes())).filter(|x| x.is_finite()).map(f32::to_bits),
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
