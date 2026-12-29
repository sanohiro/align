//! The shortest decimal text which reads back as the same `f32` or `f64`.
//!
//! The digits come from Schubfach (Raffaello Giulietti, "The Schubfach way to render doubles").
//! Finding them and writing them are separate, so that the caller can reserve the exact length.
//!
//! The digits found are held in one of two ways. On AArch64 they are sixteen characters in a
//! vector register, stored whole, which needs free bytes after the text. Elsewhere they are
//! one number, and every byte written belongs to the text.

#[cfg(target_arch = "aarch64")]
use block::Body;
#[cfg(not(target_arch = "aarch64"))]
use plain::Body;

/// The free bytes which [`FloatText::write_in_room`] needs after the text.
pub(crate) const FLOAT_TEXT_ROOM: usize = Body::ROOM;

/// No text is longer: a sign, `0.`, 323 zeros and 17 digits.
pub(crate) const FLOAT_TEXT_LONGEST: usize = 343;

/// The canonical text of a float: positional, always with a point, and `inf`, `-inf` or `NaN`.
pub(crate) type FloatText = Text<Body>;

/// A sign and what follows it, held as `B`.
pub(crate) struct Text<B> {
    negative: bool,
    body: B,
}

impl<B: Written> From<f32> for Text<B> {
    #[inline(always)]
    fn from(value: f32) -> Self {
        Self::new::<23, 0xff>(u64::from(value.to_bits() & (u32::MAX >> 1)), value.is_sign_negative())
    }
}

impl<B: Written> From<f64> for Text<B> {
    #[inline(always)]
    fn from(value: f64) -> Self {
        Self::new::<52, 0x7ff>(value.to_bits() & (u64::MAX >> 1), value.is_sign_negative())
    }
}

/// What follows the sign of a text, ready to be measured and written.
pub(crate) trait Written: Copy {
    /// The free bytes which [`Written::write`] needs after the text.
    const ROOM: usize;

    /// Whether the decimal comes with its last digit apart.
    const APART: bool;

    /// A text which is not digits: `inf`, `NaN` or `0.0`.
    fn word(word: &'static [u8]) -> Self;

    /// An integer which is its own digits.
    fn whole(digits: u64) -> Self;

    /// `FRACTION` is that of the float the decimal was found for.
    fn new<const FRACTION: u32>(decimal: Decimal) -> Self;

    fn len(&self) -> usize;

    /// # Safety
    /// `out` must be valid for writing [`Written::len`] and [`Written::ROOM`] more bytes. The
    /// first are all written.
    unsafe fn write(&self, out: *mut u8);
}

impl<B: Written> Text<B> {
    /// `magnitude` holds the bits below the sign: an exponent field whose largest value is
    /// `SPECIAL`, over `FRACTION` bits.
    #[inline(always)]
    fn new<const FRACTION: u32, const SPECIAL: u64>(magnitude: u64, negative: bool) -> Self {
        let fraction = magnitude & ((1 << FRACTION) - 1);
        let field = magnitude >> FRACTION;
        let word = |word, negative| Self { negative, body: B::word(word) };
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
        let body = if (-FRACTION.cast_signed()..=0).contains(&scale)
            && significand.trailing_zeros() >= scale.unsigned_abs()
        {
            // An integer below 2^(FRACTION + 1). No other integer rounds to it.
            B::whole(significand >> -scale)
        } else {
            let close = fraction == 0 && field > 1;
            B::new::<FRACTION>(if B::APART {
                shortest::<true>(significand, scale, close)
            } else {
                shortest::<false>(significand, scale, close)
            })
        };
        Self { negative, body }
    }

    #[inline(always)]
    pub(crate) fn len(&self) -> usize {
        usize::from(self.negative) + self.body.len()
    }

    /// Write the text, and after it up to [`Written::ROOM`] bytes which are not part of it.
    ///
    /// # Safety
    /// `out` must be valid for writing [`Text::len`] and [`Written::ROOM`] more bytes. The
    /// bytes of the text are all written.
    #[inline(always)]
    pub(crate) unsafe fn write_in_room(&self, mut out: *mut u8) {
        // SAFETY: a text has three bytes at least, so the sign lies inside it. What follows
        // writes as its type states.
        unsafe {
            // The sign, or a byte which the text overwrites.
            out.write(b'-');
            out = out.add(usize::from(self.negative));
            self.body.write(out);
        }
    }

    /// Write the text and nothing after it.
    ///
    /// # Safety
    /// `out` must be valid for writing [`Text::len`] bytes, all of which are written.
    #[inline]
    pub(crate) unsafe fn write(&self, out: *mut u8) {
        if B::ROOM == 0 {
            // SAFETY: without room, this is the same promise.
            return unsafe { self.write_in_room(out) };
        }
        const { assert!(B::ROOM <= 64) };
        let len = self.len();
        let mut room = core::mem::MaybeUninit::<[u8; FLOAT_TEXT_LONGEST + 64]>::uninit();
        debug_assert!(len <= FLOAT_TEXT_LONGEST, "a float text is longer than the longest");
        if len > FLOAT_TEXT_LONGEST {
            // No value reaches this: the owner tests hold every text to the longest. A text
            // which did would not fit the bytes above, and no byte is written outside them.
            return;
        }
        // SAFETY: the text and its room fit, the text is all written, and the caller provides
        // as many bytes.
        unsafe {
            self.write_in_room(room.as_mut_ptr().cast());
            out.copy_from_nonoverlapping(room.as_ptr().cast(), len);
        }
    }
}

/// The digits as one number, written a side of the point at a time. Every byte it writes
/// belongs to the text.
#[cfg(any(test, not(target_arch = "aarch64")))]
mod plain {
    use super::{Decimal, Written, size};
    use crate::{decimal_digits, write_decimal};

    /// A word, or without one the value `digits * 10^exponent`, where `count` is the number of
    /// digits.
    #[derive(Clone, Copy)]
    pub(crate) struct Body {
        word: &'static [u8],
        digits: u64,
        exponent: i32,
        count: usize,
    }

    impl Body {
        /// The distance between the last digit and the point.
        fn places(&self) -> usize {
            size(self.exponent.unsigned_abs())
        }
    }

    impl Written for Body {
        const ROOM: usize = 0;
        const APART: bool = false;

        #[inline(always)]
        fn word(word: &'static [u8]) -> Self {
            Self { word, digits: 0, exponent: 0, count: 0 }
        }

        #[inline(always)]
        fn whole(digits: u64) -> Self {
            Self { word: b"", digits, exponent: 0, count: decimal_digits(digits) }
        }

        #[inline(always)]
        fn new<const FRACTION: u32>(decimal: Decimal) -> Self {
            let (mut digits, mut exponent) = (decimal.digits, decimal.exponent());
            if exponent < 0 && digits.is_multiple_of(10) {
                // 0.25 arrives as 16 digits. The value is not an integer, since those have a
                // nonnegative exponent here, so all zeros at the end lie after the point.
                digits = remove_zeros::<100_000_000, 8>(digits, &mut exponent);
                digits = remove_zeros::<10_000, 4>(digits, &mut exponent);
                digits = remove_zeros::<100, 2>(digits, &mut exponent);
                digits = remove_zeros::<10, 1>(digits, &mut exponent);
            }
            Self { word: b"", digits, exponent, count: decimal_digits(digits) }
        }

        #[inline(always)]
        fn len(&self) -> usize {
            if !self.word.is_empty() {
                self.word.len()
            } else if self.exponent >= 0 {
                self.count + self.places() + 2
            } else if self.count > self.places() {
                self.count + 1
            } else {
                2 + self.places()
            }
        }

        #[inline(always)]
        unsafe fn write(&self, out: *mut u8) {
            // SAFETY: every branch writes the bytes which `len` counts for it, from the front on.
            unsafe {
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
}

/// Sixteen digits as characters in a vector register, stored whole. The conversion is that of
/// Zmij (Victor Zverovich), whose NEON version is by Dougall Johnson.
#[cfg(target_arch = "aarch64")]
mod block {
    use core::arch::aarch64::*;
    use core::hint::select_unpredictable as pick;

    use super::{Decimal, Written, size};
    use crate::{decimal_digits, write_decimal};

    #[derive(Clone, Copy)]
    pub(crate) enum Body {
        /// The complete text.
        Word(&'static [u8]),
        /// An integer which is its own digits, and their count.
        Whole { digits: u64, count: usize },
        /// Sixteen digits which begin with one that is not zero, and a seventeenth unless it
        /// is zero. `first` is the power of ten of the first digit and `end` that of the last
        /// one which is not zero.
        Block { block: uint8x16_t, last: u8, first: i32, end: i32 },
    }

    impl Written for Body {
        const ROOM: usize = 16;
        const APART: bool = true;

        #[inline(always)]
        fn word(word: &'static [u8]) -> Self {
            Self::Word(word)
        }

        #[inline(always)]
        fn whole(digits: u64) -> Self {
            Self::Whole { digits, count: decimal_digits(digits) }
        }

        #[inline(always)]
        fn new<const FRACTION: u32>(decimal: Decimal) -> Self {
            let (digits, last, exponent) = (decimal.digits, decimal.last(), decimal.exponent());
            // Two numbers of eight digits, the first of which begins with a digit that is not
            // zero.
            let halves = |sixteen: u64| {
                let high = u64::try_from((u128::from(sixteen) * 0xabcc_7711_8461_cefd) >> 90).unwrap_or(0);
                (high, sixteen - high * 100_000_000)
            };
            let ((high, low), last, exponent) = if FRACTION == 52 && digits >= 100_000_000_000_000 {
                // Fifteen or sixteen digits: every normal `f64` and the largest subnormal ones.
                // The last digit completes fifteen.
                let short = digits < 1_000_000_000_000_000;
                (halves(pick(short, digits * 10 + last, digits)), pick(short, 0, last), exponent - i32::from(short))
            } else if FRACTION == 23 && digits >= 100_000 {
                // Six to eight digits: every normal `f32`. With the last one they fill the
                // first half, or go one digit into the second.
                let (eight, seven) = (digits >= 10_000_000, digits >= 1_000_000);
                let unit = pick(eight, 1, pick(seven, 10, 100));
                let last_unit = pick(eight, 0, pick(seven, 1, 10));
                let after = pick(eight, 10_000_000, 0);
                ((digits * unit + last * last_unit, last * after), 0, exponent - 10 + i32::from(eight) + i32::from(seven))
            } else {
                // Fewer digits, of a subnormal value. Zeros after them complete sixteen.
                let all = digits * 10 + last;
                let pad = 16 - u32::try_from(decimal_digits(all)).unwrap_or(0);
                (halves(all * 10u64.pow(pad)), 0, exponent - 1 - pad.cast_signed())
            };
            let (block, zeros) = sixteen(high, low);
            let end = if last != 0 { exponent - 1 } else { exponent + zeros.cast_signed() };
            Self::Block { block, last: last.to_le_bytes()[0], first: exponent + 15, end }
        }

        #[inline(always)]
        fn len(&self) -> usize {
            match *self {
                Self::Word(word) => word.len(),
                Self::Whole { count, .. } => count + 2,
                // The digits before the point, or one zero, then the point, then the places
                // after it, or one zero.
                Self::Block { first, end, .. } => 2 + size(first.max(0).unsigned_abs()) + size(end.min(-1).unsigned_abs()),
            }
        }

        #[inline(always)]
        unsafe fn write(&self, out: *mut u8) {
            // SAFETY: every store ends inside the text or at most sixteen bytes after it, as
            // noted at each one.
            unsafe {
                let (block, last, first, end) = match *self {
                    Self::Word(word) => return out.copy_from_nonoverlapping(word.as_ptr(), word.len()),
                    Self::Whole { digits, count } => {
                        write_decimal(out, count, digits);
                        out.add(count).cast::<[u8; 2]>().write(*b".0");
                        return;
                    }
                    Self::Block { block, last, first, end } => (block, last, first, end),
                };
                if end >= 0 {
                    // An integer of `whole` digits, at least eight, and `.0`. The zeros which
                    // end the block are digits of it. The text has two bytes more than whole
                    // digits, and seventeen bytes are stored before the zeros.
                    let whole = size(first.unsigned_abs()) + 1;
                    store(out, block);
                    out.add(16).write(b'0' + last);
                    if whole > 17 {
                        out.add(17).write_bytes(b'0', whole - 17);
                    }
                    out.add(whole).cast::<[u8; 2]>().write(*b".0");
                    return;
                }
                // Below one: `0.`, zeros, and the digits from `start` on. Otherwise the digits
                // from the beginning, and those after the first `whole` of them once more, one
                // byte further, which leaves room for the point. Both are the same stores at
                // different places, so no branch separates them.
                let small = first < 0;
                let start = pick(small, size(first.unsigned_abs()) + 1, 0);
                let whole = pick(small, 0, size(first.unsigned_abs()) + 1);
                // A text has three bytes at least.
                out.cast::<[u8; 16]>().write(*b"0.00000000000000");
                if start > 16 {
                    out.add(16).write_bytes(b'0', start - 16);
                }
                // The text ends at least one byte after `digits`.
                let digits = out.add(start);
                store(digits, block);
                // At most sixteen digits are whole, so this ends 33 bytes after `digits` at
                // most, and the text has two bytes more than its whole digits at least.
                store(digits.add(pick(small, 0, whole + 1)), skip(block, whole));
                digits.add(16 + usize::from(!small)).write(b'0' + last);
                out.add(pick(small, 1, whole)).write(b'.');
            }
        }
    }

    /// The positions of the characters from each count on, and none after the sixteenth.
    static FROM: [u8; 32] = {
        let mut from = [0xff; 32];
        let mut at = 0;
        while at < 16 {
            from[at] = at.to_le_bytes()[0];
            at += 1;
        }
        from
    };

    /// The digits of `high` and then of `low`, both below 10^8, as characters, and how many
    /// zeros end them.
    #[inline(always)]
    pub(super) fn sixteen(high: u64, low: u64) -> (uint8x16_t, u32) {
        // SAFETY: NEON belongs to every AArch64 target, and no step reads memory.
        unsafe {
            let halves = vreinterpret_s32_u64(vcreate_u64(low << 32 | high));
            // Each step divides by a power of ten with a multiplication, and puts the quotient
            // and the remainder side by side: `n + (2^16 - 10^4) * (n / 10^4)` has the
            // remainder below the quotient.
            let quotients = vshr_n_u32::<9>(vreinterpret_u32_s32(vqdmulh_n_s32(halves, 109_951_163)));
            let fours = vmla_n_s32(halves, vreinterpret_s32_u32(quotients), 0x1_0000 - 10_000);
            let fours = vreinterpretq_s32_u32(vshll_n_u16::<0>(vreinterpret_u16_s32(fours)));
            let pairs = vmlaq_n_s32(fours, vqdmulhq_n_s32(fours, 5_243 << 12), 0x1_0000 - 100);
            let pairs = vreinterpretq_s16_s32(pairs);
            let ones = vmlaq_n_s16(pairs, vqdmulhq_n_s16(pairs, 0xce0), 0x100 - 10);
            // Each half has its last digit first.
            let digits = vrev64q_u8(vreinterpretq_u8_s16(ones));
            // Four bits for each digit which is not zero, the last digit highest.
            let found = vshrn_n_u16::<4>(vreinterpretq_u16_u8(vtstq_u8(digits, digits)));
            let zeros = vget_lane_u64::<0>(vreinterpret_u64_u8(found)).leading_zeros() / 4;
            (vorrq_u8(digits, vdupq_n_u8(b'0')), zeros)
        }
    }

    /// # Safety
    /// `out` must be valid for writing sixteen bytes.
    #[inline(always)]
    pub(super) unsafe fn store(out: *mut u8, block: uint8x16_t) {
        // SAFETY: as the caller promises.
        unsafe { vst1q_u8(out, block) }
    }

    /// The characters from `count` on, at most sixteen, and zero bytes after them.
    #[inline(always)]
    pub(super) fn skip(block: uint8x16_t, count: usize) -> uint8x16_t {
        // SAFETY: sixteen bytes from an offset of at most sixteen lie inside the table.
        unsafe { vqtbl1q_u8(block, vld1q_u8(FROM.as_ptr().add(count.min(16)))) }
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

/// The shortest decimal which rounds to a float, and of those the closest one:
/// `digits * 10^exponent + last * 10^(exponent - 1)`. It is two scalars, which a function
/// returns in registers.
#[derive(Clone, Copy)]
pub(crate) struct Decimal {
    digits: u64,
    /// The exponent, above a lowest byte which is the last digit.
    place: u32,
}

impl Decimal {
    #[inline(always)]
    fn new(digits: u64, exponent: i32, last: u8) -> Self {
        Self { digits, place: exponent.cast_unsigned() << 8 | u32::from(last) }
    }

    #[inline(always)]
    fn exponent(self) -> i32 {
        self.place.cast_signed() >> 8
    }

    /// Zero unless the last digit was asked for apart.
    #[cfg(target_arch = "aarch64")]
    #[inline(always)]
    fn last(self) -> u64 {
        u64::from(self.place.to_le_bytes()[0])
    }
}

/// The shortest decimal which rounds to `significand * 2^scale`. `close` tells that the next
/// float below is only half as far away as the next one above. With `APART`, a decimal which
/// is no shorter than the value at hand has its last digit apart from the others.
#[inline(never)]
fn shortest<const APART: bool>(significand: u64, scale: i32, close: bool) -> Decimal {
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
    let tens = whole / 10;
    if whole >= 10 {
        let below = lower <= 40 * tens;
        let above = 40 * tens + 40 <= upper;
        if below != above {
            return Decimal::new(tens + u64::from(above), k + 1, 0);
        }
    }
    let below = lower <= 4 * whole;
    let above = 4 * whole + 4 <= upper;
    if !APART {
        if below != above {
            return Decimal::new(whole + u64::from(above), k, 0);
        }
        // Both or neither are inside: take the closer one, and the upper one from the middle
        // on, as the standard formatter does.
        return Decimal::new(whole + u64::from(value >= 4 * whole + 2), k, 0);
    }
    let up = if below != above { above } else { value >= 4 * whole + 2 };
    // The last digit of the one taken. Going up from nine carries into the others.
    let last = whole - 10 * tens + u64::from(up);
    let carry = u64::from(last == 10);
    Decimal::new(tens + carry, k + 1, (last - 10 * carry).to_le_bytes()[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_as<B: Written>(value: impl Into<Text<B>> + std::fmt::Display + Copy) {
        let mut expected = value.to_string();
        if !expected.contains(['.', 'n', 'N']) {
            expected.push_str(".0");
        }
        let text: Text<B> = value.into();
        let mut actual = [0xa5; 420];
        assert_eq!(text.len(), expected.len(), "{expected}");
        assert!(text.len() <= FLOAT_TEXT_LONGEST, "{expected}");
        unsafe { text.write(actual.as_mut_ptr()) };
        assert_eq!(&actual[..expected.len()], expected.as_bytes(), "{expected}");
        assert!(actual[expected.len()..].iter().all(|&byte| byte == 0xa5), "{expected}");
        // With room, the text is the same and nothing is written after the room.
        let mut actual = [0xa5; 420];
        unsafe { text.write_in_room(actual.as_mut_ptr()) };
        assert_eq!(&actual[..expected.len()], expected.as_bytes(), "{expected} in room");
        assert!(actual[expected.len() + B::ROOM..].iter().all(|&byte| byte == 0xa5), "{expected}");
    }

    /// Both ways of holding the digits, on a target which has both.
    fn check<T: Into<Text<plain::Body>> + Into<FloatText> + std::fmt::Display + Copy>(value: T) {
        check_as::<plain::Body>(value);
        #[cfg(target_arch = "aarch64")]
        check_as::<block::Body>(value);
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
            // Subnormal values, which have fewer digits.
            check(f64::from_bits(bits >> 12 >> (bits % 52)));
            check(f32::from_bits(u32::try_from(bits >> 41 >> (bits % 23)).unwrap_or(0)));
        }
    }

    /// The block is the sixteen digits, ends in the zeros it reports, and loses the characters
    /// it is asked to.
    #[cfg(target_arch = "aarch64")]
    #[test]
    fn float_text_block_holds_sixteen_digits() {
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut random = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % 100_000_000
        };
        let mut halves = vec![0, 1, 9, 10, 99_999_999, 90_000_000, 12_345_678, 10_000_000];
        halves.extend((0..8).map(|power| 10u64.pow(power)));
        halves.extend((0..8).map(|power| 7 * 10u64.pow(power)));
        let mut pairs: Vec<(u64, u64)> = halves.iter().flat_map(|&high| halves.iter().map(move |&low| (high, low))).collect();
        pairs.extend((0..20_000).map(|_| (random(), random())));
        for (high, low) in pairs {
            let text = format!("{high:08}{low:08}");
            let (digits, zeros) = block::sixteen(high, low);
            assert_eq!(usize::try_from(zeros).ok(), Some(text.len() - text.trim_end_matches('0').len()), "{text}");
            for count in 0..=18 {
                let mut expected = [0u8; 16];
                let kept = &text.as_bytes()[count.min(16)..];
                expected[..kept.len()].copy_from_slice(kept);
                let mut actual = [0xa5u8; 18];
                unsafe { block::store(actual.as_mut_ptr().add(1), block::skip(digits, count)) };
                assert_eq!(actual[1..17], expected, "{text} from {count}");
                assert_eq!([actual[0], actual[17]], [0xa5; 2], "{text} from {count}");
            }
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
                        check(f32::from_bits(bits | 1 << 31));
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
