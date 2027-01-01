//! The shortest decimal text which reads back as the same `f32` or `f64`.
//!
//! The digits are found as Zmij finds them (Victor Zverovich, <https://github.com/vitaut/zmij>):
//! one product with a power of ten gives the digits of the shorter candidate, and its fraction
//! tells whether that candidate rounds to the float and which digit follows it otherwise.
//! Finding them and writing them are separate, so that the caller can reserve the exact length.
//!
//! The digits found are held in one of two ways. On AArch64 and x86-64 they are sixteen characters in a
//! vector register, stored whole, which needs free bytes after the text. Elsewhere they are
//! one number, and every byte written belongs to the text.

use core::hint::select_unpredictable as pick;

#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
use block::Body;
#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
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
            B::new::<FRACTION>(shortest::<FRACTION>(significand, scale, close))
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
#[cfg(any(test, not(any(target_arch = "aarch64", target_arch = "x86_64"))))]
mod plain {
    use core::hint::select_unpredictable as pick;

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
            // The last digit joins the others unless there is none.
            let (last, kept) = (decimal.last(), decimal.last() != 0);
            let mut digits = pick(kept, decimal.digits * 10 + last, decimal.digits);
            let mut exponent = decimal.exponent() - i32::from(kept);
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
#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
mod block {
    #[cfg(target_arch = "aarch64")]
    use core::arch::aarch64::{uint8x16_t as Digits, *};
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::{__m128i as Digits, *};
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
        Block { block: Digits, last: u8, first: i32, end: i32 },
    }

    impl Written for Body {
        const ROOM: usize = 16;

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
            let end = pick(last != 0, exponent - 1, exponent + zeros.cast_signed());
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
    #[cfg(target_arch = "aarch64")]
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
    #[cfg(target_arch = "aarch64")]
    #[inline(always)]
    pub(super) fn sixteen(high: u64, low: u64) -> (Digits, u32) {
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
    #[cfg(target_arch = "aarch64")]
    #[inline(always)]
    pub(super) unsafe fn store(out: *mut u8, block: Digits) {
        // SAFETY: as the caller promises.
        unsafe { vst1q_u8(out, block) }
    }

    /// The characters from `count` on, at most sixteen, and zero bytes after them.
    #[cfg(target_arch = "aarch64")]
    #[inline(always)]
    pub(super) fn skip(block: Digits, count: usize) -> Digits {
        // SAFETY: sixteen bytes from an offset of at most sixteen lie inside the table.
        unsafe { vqtbl1q_u8(block, vld1q_u8(FROM.as_ptr().add(count.min(16)))) }
    }

    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    pub(super) fn sixteen(high: u64, low: u64) -> (Digits, u32) {
        let split = |v: u64| [v / 10_000, v % 10_000].map(|n| i16::try_from(n).unwrap_or(0));
        let [a, b] = split(high);
        let [c, d] = split(low);
        // SAFETY: SSE2 is baseline on x86-64. No memory accesses.
        unsafe {
            let fours = _mm_setr_epi16(a, b, c, d, 0, 0, 0, 0);
            // floor(n / 100) = n * 5243 >> 19 below 10000, and
            // floor(n / 10) = n * 6554 >> 16 below 100.
            let hundreds = _mm_srli_epi16(_mm_mulhi_epu16(fours, _mm_set1_epi16(5243)), 3);
            let rest = _mm_sub_epi16(fours, _mm_mullo_epi16(hundreds, _mm_set1_epi16(100)));
            let pairs = _mm_unpacklo_epi16(hundreds, rest);
            let tens = _mm_mulhi_epu16(pairs, _mm_set1_epi16(6554));
            let ones = _mm_sub_epi16(pairs, _mm_mullo_epi16(tens, _mm_set1_epi16(10)));
            let digits = _mm_or_si128(tens, _mm_slli_epi16(ones, 8));
            let nonzero = _mm_movemask_epi8(_mm_cmpeq_epi8(digits, _mm_setzero_si128())) ^ 0xffff;
            (_mm_or_si128(digits, _mm_set1_epi8(48)), nonzero.leading_zeros() - 16)
        }
    }

    /// # Safety
    /// `out` must be valid for writing sixteen bytes.
    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    pub(super) unsafe fn store(out: *mut u8, block: Digits) {
        // SAFETY: SSE2 is baseline and the caller provides sixteen bytes.
        unsafe { _mm_storeu_si128(out.cast(), block) }
    }

    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    pub(super) fn skip(block: Digits, count: usize) -> Digits {
        let mut padded = [0u8; 32];
        // SAFETY: even at offset sixteen the load lies inside the array.
        unsafe {
            store(padded.as_mut_ptr(), block);
            _mm_loadu_si128(padded.as_ptr().add(count.min(16)).cast())
        }
    }
}

/// Lossless on every target: `usize` has at least 32 bits.
#[inline(always)]
fn size(n: u32) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

/// The position of `10^0` in the table.
const ZERO_POWER: usize = 293;
const POWERS: usize = 617;

/// `10^k` for `k` from -293 to 323 as 128 significant bits, rounded down.
static POWERS_OF_TEN: [(u64, u64); POWERS] = powers_of_ten();

const fn powers_of_ten() -> [(u64, u64); POWERS] {
    // Little-endian limbs. 10^323 has 1,073 bits, and 2^1279 / 10^293 still has 306.
    const LIMBS: usize = 20;
    const fn leading(limbs: &[u64; LIMBS]) -> (u64, u64) {
        let mut top = LIMBS - 1;
        while limbs[top] == 0 {
            top -= 1;
        }
        let second = if top >= 1 { limbs[top - 1] } else { 0 };
        let third = if top >= 2 { limbs[top - 2] } else { 0 };
        let shift = limbs[top].leading_zeros();
        let wide = (limbs[top] as u128) << 64 | second as u128;
        let bits = if shift == 0 { wide } else { wide << shift | (third >> (64 - shift)) as u128 };
        ((bits >> 64) as u64, bits as u64)
    }
    let mut table = [(0, 0); POWERS];
    let mut limbs = [0u64; LIMBS];
    limbs[0] = 1;
    let mut k = ZERO_POWER;
    while k < POWERS {
        table[k] = leading(&limbs);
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
        table[k] = leading(&limbs);
    }
    // Each begins with its highest bit, and none is within 2^33 of the next power of two. So
    // half of one, and one more, stays below 2^63, and for an `f32`, where only the higher 32
    // bits are halved, below 2^31: [`shortest`] counts on both.
    let mut k = 0;
    while k < POWERS {
        assert!(table[k].0 >> 63 == 1 && table[k].0 < u64::MAX - (1 << 33));
        k += 1;
    }
    table
}

/// One below the lowest power of two a float is a multiple of, `2^-1074`: the first of the
/// 2,048 places of [`SHIFTS`].
const LOWEST_SCALE: i32 = -1075;

/// `floor(log10(2^scale))`, or `floor(log10(3/4 * 2^scale))` for a float whose next one below
/// is half as far away as the next one above.
const fn power_of_ten(scale: i32, close: bool) -> i32 {
    (scale * 315_653 - if close { 131_072 } else { 0 }) >> 20
}

/// The bits by which the product with ten to `-power` has to move so that it is scaled by
/// `2^scale`: `scale + floor(log2(10^-power)) + 1`.
const fn binary_shift(scale: i32, power: i32) -> i32 {
    scale + ((-power * 217_707) >> 16) + 1
}

/// For each power of two from [`LOWEST_SCALE`] on, how far right its significand moves before
/// the product, which is 1 to 4 bits.
static SHIFTS: [u8; 2048] = {
    let mut table = [0; 2048];
    let (mut at, mut scale) = (0, LOWEST_SCALE);
    while at < table.len() {
        let shift = 1 - binary_shift(scale, power_of_ten(scale, false) + 1);
        assert!(1 <= shift && shift <= 4);
        table[at] = shift.to_le_bytes()[0];
        at += 1;
        scale += 1;
    }
    table
};

/// The digit after the others is the fraction times ten, rounded:
/// `(fraction * 10 + 2^63 + 6) >> 64`. It is read as `(fraction + OFFSETS[i]) >> 60` for the
/// highest four bits `i` of the fraction: fractions with the same `i` have at most one digit
/// boundary `t` among them, below which the digit is `b`, and `((b + 1) << 60) - t` carries
/// into the highest four bits from `t` on.
///
/// The source proves that no fraction lies where the six matters, and that one lies in the
/// middle of two digits only at a quarter and at three quarters. It writes the even digit
/// there. The standard formatter writes the upper one, so the entry of the quarter is one more
/// than the source's, and this table is the formula at every fraction.
static OFFSETS: [u64; 16] = [
    0x0333_3333_3333_3333,
    0,
    0xf999_9999_9999_999a,
    0xf000_0000_0000_0000,
    0xf000_0000_0000_0000,
    0xe666_6666_6666_6667,
    0xe000_0000_0000_0000,
    0xdccc_cccc_cccc_cccd,
    0xd333_3333_3333_3333,
    0xd000_0000_0000_0000,
    0xc999_9999_9999_999a,
    0xc000_0000_0000_0000,
    0xc000_0000_0000_0000,
    0xb666_6666_6666_6667,
    0xb000_0000_0000_0000,
    0xaccc_cccc_cccc_cccd,
];

/// The same for an `f32`, of whose fraction only the highest 32 bits are known. The boundary of
/// the third entry is one of those bits earlier, which makes up for the bits that are missing:
/// ten `f32` have another digit without it, and every `f32` is compared with the standard
/// formatter with it.
static SHORT_OFFSETS: [u64; 16] = {
    let mut table = OFFSETS;
    table[2] += 1 << 32;
    table
};

/// Ten to `-power - 1`, which scales a value of `power + 1` digits before the point to none.
/// [`ZERO_POWER`] is where `power` is -1.
#[inline(always)]
fn scaling(power: i32) -> (u64, u64) {
    POWERS_OF_TEN[size((292 - power).cast_unsigned())]
}

/// The highest 64 bits of the product.
#[inline(always)]
fn high_product(a: u64, b: u64) -> u64 {
    ((u128::from(a) * u128::from(b)) >> 64) as u64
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
    fn new(digits: u64, exponent: i32, last: u64) -> Self {
        Self { digits, place: exponent.cast_unsigned() << 8 | u32::from(last.to_le_bytes()[0]) }
    }

    #[inline(always)]
    fn exponent(self) -> i32 {
        self.place.cast_signed() >> 8
    }

    /// The digit after the others, or zero when the decimal ends with the others.
    #[inline(always)]
    fn last(self) -> u64 {
        u64::from(self.place.to_le_bytes()[0])
    }
}

/// The shortest decimal which rounds to `significand * 2^scale`, a float of `FRACTION` bits
/// below its highest. `close` tells that the next float below is only half as far away as the
/// next one above.
///
/// The value is scaled by a power of ten so that its whole part is the decimal which is one
/// digit short of telling every float apart: 15 or 16 digits of an `f64`, 6 to 8 of an `f32`,
/// fewer of a subnormal value. Half the distance to the next float, scaled likewise, is less
/// than a half. So at most one of the whole numbers around the value rounds to the float, and
/// it is the shortest decimal; where neither does, the closest decimal with one digit more is.
#[inline(always)]
fn shortest<const FRACTION: u32>(significand: u64, scale: i32, close: bool) -> Decimal {
    if close {
        return shortest_of_a_power_of_two::<FRACTION>(scale);
    }
    let power = power_of_ten(scale, false);
    let shift = u32::from(SHIFTS[size((scale - LOWEST_SCALE).cast_unsigned())]);
    let (high, low) = scaling(power);
    // A boundary belongs to the value when its significand is even.
    let even = 1 - (significand & 1);
    // The whole part, the fraction in units of 2^-64, and half the distance to the next float
    // in the same units.
    let (whole, fraction, half, offsets) = if FRACTION == 23 {
        // The higher half of the power is enough for 24 bits, and 32 bits of the fraction for
        // the comparisons, as every `f32` shows.
        let product = high_product(high, (significand << 33) >> shift);
        (product >> 32, product << 32, ((high >> 32 >> shift) + even) << 32, &SHORT_OFFSETS)
    } else {
        let scaled = (significand << 10) >> shift;
        // The highest 128 bits of a product of 192. The sum does not overflow.
        let product = u128::from(scaled) * u128::from(high) + u128::from(high_product(scaled, low));
        let (top, bottom) = ((product >> 64) as u64, product as u64);
        (top >> 9, top << 55 | bottom >> 9, (high >> shift) + even, &OFFSETS)
    };
    // The whole number above rounds to the float when the fraction and the half reach one.
    // The one below does when the fraction is less than the half. As the half is below 2^63,
    // neither does exactly when the sum, without what it carries, is twice the half or more.
    let (sum, above) = fraction.overflowing_add(half);
    let digit = fraction.wrapping_add(offsets[usize::from((fraction >> 60).to_le_bytes()[0])]) >> 60;
    Decimal::new(whole + u64::from(above), power + 1, pick(sum >= half << 1, digit, 0))
}

/// The shortest decimal which rounds to `2^FRACTION * 2^scale`, whose next float below is half
/// as far away as the next one above. The product with a power of two is a shift.
#[inline(never)]
fn shortest_of_a_power_of_two<const FRACTION: u32>(scale: i32) -> Decimal {
    let power = power_of_ten(scale, true);
    // -2 to 1.
    let shift = binary_shift(scale, power + 1);
    // The higher half of the power is enough: the bits below it change no text, as every power
    // of two of both widths shows.
    let (high, _) = scaling(power);
    let fraction = high << (shift + FRACTION.cast_signed()).cast_unsigned();
    // Half the distance to the float above, and a quarter of it to the float below.
    let half = high >> (1 - shift).cast_unsigned();
    let above = half > !fraction;
    let below = half >> 1 > fraction;
    let whole = (half >> (63 - FRACTION)) + u64::from(above);
    // The closest digit, the upper one from the middle on, and no lower than the first one
    // above the boundary below.
    let digit = ((u128::from(fraction) * 10 + (1 << 63)) >> 64) as u64;
    let least = high_product(fraction.wrapping_sub(half >> 1), 10) + 1;
    Decimal::new(whole, power + 1, if above | below { 0 } else { digit.max(least) })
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
        #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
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
        // An odd number over a power of two is a decimal which ends in 25 or 75. Where it has
        // two digits more than the shorter candidate, the digit after that candidate lies in
        // the middle of two, and the standard formatter writes the upper one.
        for power in 2..=24u32 {
            let five = 5u128.pow(power);
            for digits in [16u32, 17] {
                let least = u64::try_from(10u128.pow(digits) / five).unwrap_or(u64::MAX);
                let most = u64::try_from(10u128.pow(digits + 1) / five).unwrap_or(u64::MAX).min(1 << 53);
                if most < least + 2 {
                    continue;
                }
                for _ in 0..200 {
                    let odd = (least + random() % (most - least)) | 1;
                    check(odd as f64 / (1u64 << power) as f64);
                }
            }
        }
        // The same of an `f32`, and three of the ten whose digit needs the boundary which
        // [`SHORT_OFFSETS`] moves.
        for bits in [0x3b90_0000u32, 0x4000_4000, 0x7027_0c00, 0x71d0_cf00, 0x7382_8160] {
            check(f32::from_bits(bits));
            check(-f32::from_bits(bits));
        }
    }

    /// The table holds each power rounded down. The sum is that of the table of the source,
    /// which exact integer arithmetic gives too.
    #[test]
    fn float_text_powers_of_ten_are_rounded_down() {
        assert_eq!(scaling(-1), POWERS_OF_TEN[ZERO_POWER], "the place of 10^0");
        assert_eq!(scaling(-1), (1 << 63, 0), "10^0");
        assert_eq!(scaling(0), (0xcccc_cccc_cccc_cccc, 0xcccc_cccc_cccc_cccc), "10^-1");
        assert_eq!(scaling(292), (0xcc5f_c196_fefd_7d0c, 0x1e53_ed49_a962_72c8), "10^-293");
        assert_eq!(scaling(-28), (0xcecb_8f27_f420_0f3a, 0), "10^27");
        assert_eq!(scaling(-29), (0x813f_3978_f894_0984, 0x4000_0000_0000_0000), "10^28");
        assert_eq!(scaling(-324), (0xfcf6_2c1d_ee38_2c42, 0x4672_9e03_dd9e_d7b5), "10^323");
        let sum = POWERS_OF_TEN.iter().fold(0u64, |sum, &(high, low)| {
            ((sum ^ high).wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(low)).rotate_left(7)
        });
        assert_eq!(sum, 0xd4e7_87d0_cc64_30ce);
    }

    /// The offsets are their formula at every fraction: the fraction times ten, rounded, the
    /// upper digit from the middle on.
    #[test]
    fn float_text_offsets_round_to_the_closest_digit() {
        let digit = |fraction: u64| (fraction.wrapping_add(OFFSETS[usize::from((fraction >> 60).to_le_bytes()[0])])) >> 60;
        let rounded = |fraction: u64| u64::try_from((u128::from(fraction) * 10 + (1 << 63) + 6) >> 64).unwrap_or(u64::MAX);
        let mut state = 0x853c_49e6_748f_ea9bu64;
        let mut fractions = vec![0, 1, u64::MAX];
        for nibble in 0..16u64 {
            fractions.extend([nibble << 60, (nibble << 60) + 1, (nibble << 60 | (1 << 60) - 1)]);
        }
        for boundary in 0..10u128 {
            // The first fraction of each digit, and those around it.
            let first = u64::try_from((((2 * boundary + 1) << 64) + 19) / 20).unwrap_or(u64::MAX);
            fractions.extend([first - 2, first - 1, first, first + 1]);
        }
        for _ in 0..100_000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            fractions.push(state);
        }
        for fraction in fractions {
            assert_eq!(digit(fraction), rounded(fraction), "{fraction:#x}");
        }
    }

    /// The block is the sixteen digits, ends in the zeros it reports, and loses the characters
    /// it is asked to.
    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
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
