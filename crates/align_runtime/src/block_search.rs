//! Search a text for a few bytes by blocks of sixteen, or for one byte in the first 64 at once.

/// How many bits of the word of [`marks`] stand for a byte.
const MARK_BITS: u32 = if cfg!(target_arch = "aarch64") { 4 } else { 1 };

/// A word whose lowest set bit is that of the first byte equal to one of `needles`. It is zero
/// where there is none.
#[inline(always)]
pub(super) fn marks<const N: usize>(block: &[u8; 16], needles: [u8; N]) -> u64 {
    #[cfg(target_arch = "aarch64")]
    // SAFETY: NEON is always there, and the block has the sixteen bytes which are loaded.
    unsafe {
        use core::arch::aarch64::*;
        let bytes = vld1q_u8(block.as_ptr());
        let found = needles.iter().fold(vdupq_n_u8(0), |found, &needle| vorrq_u8(found, vceqq_u8(bytes, vdupq_n_u8(needle))));
        vget_lane_u64::<0>(vreinterpret_u64_u8(vshrn_n_u16::<4>(vreinterpretq_u16_u8(found))))
    }
    #[cfg(target_arch = "x86_64")]
    // SAFETY: SSE2 is always there, and the block has the sixteen bytes which are loaded.
    unsafe {
        use core::arch::x86_64::*;
        let bytes = _mm_loadu_si128(block.as_ptr().cast());
        let found = needles.iter().fold(_mm_setzero_si128(), |found, &needle| {
            _mm_or_si128(found, _mm_cmpeq_epi8(bytes, _mm_set1_epi8(needle.cast_signed())))
        });
        u64::from(_mm_movemask_epi8(found).cast_unsigned())
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    marks_by_bytes(block, needles)
}

/// [`marks`] with one bit for each byte, where there is no block look for the architecture.
#[cfg(any(test, not(any(target_arch = "aarch64", target_arch = "x86_64"))))]
fn marks_by_bytes<const N: usize>(block: &[u8; 16], needles: [u8; N]) -> u64 {
    block.iter().rev().fold(0, |marks, byte| marks << 1 | u64::from(needles.contains(byte)))
}

/// One bit for each byte of a block of 64 which is `needle`.
#[inline(always)]
pub(super) fn marks_of_64(block: &[u8; 64], needle: u8) -> u64 {
    #[cfg(target_arch = "aarch64")]
    // SAFETY: NEON is always there, and the block has the four times sixteen bytes which are loaded.
    unsafe {
        use core::arch::aarch64::*;
        let wanted = vdupq_n_u8(needle);
        marks_of_blocks([0, 16, 32, 48].map(|from| vceqq_u8(vld1q_u8(block.as_ptr().add(from)), wanted)))
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        // Where it is not NEON, `marks` has one bit for each byte.
        block.as_chunks::<16>().0.iter().rev().fold(0, |all, part| all << 16 | marks(part, [needle]))
    }
}

/// One bit for each byte of four blocks which have all or no bits of a byte.
#[cfg(target_arch = "aarch64")]
#[inline(always)]
pub(super) fn marks_of_blocks(found: [core::arch::aarch64::uint8x16_t; 4]) -> u64 {
    use core::arch::aarch64::*;
    static BITS: u128 = 0x8040_2010_0804_0201_8040_2010_0804_0201;
    // SAFETY: NEON is always there.
    unsafe {
        // LLVM would see that no two of these bits meet, and make three instructions of each addition
        // of pairs. It cannot see what a volatile read gives.
        let bits = core::ptr::read_volatile((&raw const BITS).cast::<uint8x16_t>());
        let [a, b, c, d] = found.map(|found| vandq_u8(found, bits));
        let sums = vpaddq_u8(vpaddq_u8(a, b), vpaddq_u8(c, d));
        vget_lane_u64::<0>(vreinterpret_u64_u8(vpadd_u8(vget_low_u8(sums), vget_high_u8(sums))))
    }
}

/// The place of the first `needle`, or -1, in a text which begins with `block`; `rest` gives what is
/// behind that. One look at 64 bytes and one branch find what is near, as the end of a line is,
/// wherever it is there. `memchr` decides on the first sixteen bytes and then on each block.
#[inline(always)]
pub(super) fn find_near<'a>(block: &[u8; 64], rest: impl FnOnce() -> &'a [u8], needle: u8) -> i64 {
    // The C convention lets the caller jump here: it needs no frame to stop an unwinding.
    #[inline(never)]
    unsafe extern "C" fn far(rest: *const u8, len: usize, needle: u8) -> i64 {
        // SAFETY: the parts of the slice below.
        let rest = unsafe { core::slice::from_raw_parts(rest, len) };
        memchr::memchr(needle, rest).map_or(-1, |at| at as i64 + 64)
    }
    let marks = marks_of_64(block, needle);
    if marks != 0 {
        return i64::from(marks.trailing_zeros());
    }
    let rest = rest();
    // SAFETY: the parts of a slice.
    unsafe { far(rest.as_ptr(), rest.len(), needle) }
}

/// The byte of the lowest set bit of [`marks`].
#[inline(always)]
pub(super) fn first_mark(marks: u64) -> usize {
    usize::try_from(marks.trailing_zeros() / MARK_BITS).unwrap_or(0)
}

/// The first of `needles` in up to `most` pairs of blocks, or how many bytes these have. No branch
/// is taken on the block of a pair.
#[inline(always)]
pub(super) fn blocks<const N: usize>(input: &[u8], needles: [u8; N], most: usize) -> Result<usize, usize> {
    let mut searched = 0;
    for pair in input.as_chunks::<16>().0.as_chunks::<2>().0.iter().take(most) {
        let [first, second] = pair.map(|block| marks(&block, needles));
        if first | second != 0 {
            let (marks, before) = if first != 0 { (first, 0) } else { (second, 16) };
            return Ok(searched + before + first_mark(marks));
        }
        searched += 32;
    }
    Err(searched)
}

/// The number of bytes of a word before its first mark, eight where there is none.
#[inline(always)]
pub(super) fn before_mark(marks: u64) -> usize {
    usize::try_from(marks.trailing_zeros() / 8).unwrap_or(0)
}

/// The same for two words. The place of what follows waits for it, and it has no pattern: no branch
/// is taken on it.
#[inline(always)]
pub(super) fn before_mark_of_two(low: u64, high: u64) -> usize {
    let (marks, before) = if low != 0 { (low, 0) } else { (high, 8) };
    before + before_mark(marks)
}

/// How many bytes of a block are before the first `needle`: sixteen where there is none. This is by
/// words, which give it sooner than [`marks`], for a place in the text which the next look waits
/// for.
#[inline(always)]
pub(super) fn bytes_before(block: &[u8; 16], needle: u8) -> usize {
    const ONES: u64 = 0x0101_0101_0101_0101;
    let look = |word: Option<&[u8; 8]>| {
        let different = word.map_or(0, |word| u64::from_le_bytes(*word)) ^ (ONES * u64::from(needle));
        // A borrow can only mark bytes above an equal one, so the lowest mark is always exact.
        different.wrapping_sub(ONES) & !different & (ONES << 7)
    };
    let (words, _) = block.as_chunks::<8>();
    before_mark_of_two(look(words.first()), look(words.get(1)))
}

/// The first `needle` from `at` on, or the end of the text.
#[inline(always)]
pub(super) fn find(src: &[u8], at: usize, needle: u8) -> usize {
    #[inline(never)]
    fn far(src: &[u8], at: usize, needle: u8) -> usize {
        let rest = src.get(at..).unwrap_or_default();
        match blocks(rest, [needle], 4) {
            Ok(index) => at + index,
            Err(searched) => memchr::memchr(needle, &rest[searched..]).map_or(src.len(), |index| at + searched + index),
        }
    }
    match src.get(at..).and_then(|rest| rest.first_chunk()).map(|block| bytes_before(block, needle)) {
        Some(clean @ 0..16) => at + clean,
        Some(_) => far(src, at + 16, needle),
        None => far(src, at, needle),
    }
}

/// The first of `needles` from `at` on and before `end`, or `end`. The bytes behind `end` are read
/// where the text has them, so a short part of a text needs no loop over its bytes.
#[inline(always)]
pub(super) fn find_before<const N: usize>(src: &[u8], mut at: usize, end: usize, needles: [u8; N]) -> usize {
    while at < end {
        let Some(block) = src.get(at..).and_then(|rest| rest.first_chunk()) else {
            return src[at..end].iter().position(|byte| needles.contains(byte)).map_or(end, |index| at + index);
        };
        let marks = marks(block, needles);
        if marks != 0 {
            return end.min(at + first_mark(marks));
        }
        at += 16;
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every byte beside a needle at every place of a block, and all neighbours of the needles.
    #[test]
    fn block_looks_find_the_first_needle() {
        for place in 0..16 {
            for before in 0..=255 {
                for needle in *b",\r\n\"" {
                    let mut block = [before; 16];
                    block[place..].fill(needle);
                    let first = |needles: &[u8]| block.iter().position(|byte| needles.contains(byte));
                    let (marks, by_bytes) = (marks(&block, *b",\r\n\""), marks_by_bytes(&block, *b",\r\n\""));
                    assert_eq!((marks != 0).then(|| first_mark(marks)), first(b",\r\n\""), "{block:?}");
                    assert_eq!((by_bytes != 0).then(|| by_bytes.trailing_zeros()), first(b",\r\n\"").and_then(|first| u32::try_from(first).ok()), "{block:?}");
                    assert_eq!(bytes_before(&block, b'"'), first(b"\"").unwrap_or(16), "{block:?}");
                }
            }
        }
        assert_eq!(marks(&[b'x'; 16], *b",\r\n\""), 0);
    }

    /// Every place of a block of 64, with every byte before it, and more needles behind it.
    #[test]
    fn a_look_at_64_bytes_marks_each_needle() {
        for needle in [b'\n', 0, 0x7f, 0x80, 0xff] {
            for before in (0..=255).filter(|&before| before != needle) {
                assert_eq!(marks_of_64(&[before; 64], needle), 0, "{before} {needle}");
                for place in 0..64 {
                    let mut block = [before; 64];
                    block[place] = needle;
                    assert_eq!(marks_of_64(&block, needle), 1 << place, "{before} {needle} {place}");
                    block[place..].fill(needle);
                    assert_eq!(marks_of_64(&block, needle), u64::MAX << place, "{before} {needle} {place}");
                }
            }
        }
    }

    #[test]
    fn the_first_needle_is_found_from_every_place() {
        // The last two are the needles with another lowest bit, which a borrow marks behind them.
        for (around, second) in [(b'x', b'&'), (0, b'&'), (0xff, b'&'), (b'&' ^ 1, b'&'), (b'<' ^ 1, b'<' ^ 1)] {
            for length in [0usize, 1, 7, 8, 9, 15, 16, 17, 31, 32, 33, 47, 48, 49, 63, 64, 65, 143, 144, 145, 146, 170] {
                let mut text = vec![around; length];
                for place in 0..=length {
                    if place < length { text[place] = b'<'; }
                    if place + 1 < length { text[place + 1] = second; }
                    for at in 0..=length {
                        let first = |needles: &[u8]| text[at..].iter().position(|byte| needles.contains(byte)).map_or(length, |index| at + index);
                        assert_eq!(find(&text, at, b'<'), first(b"<"), "{length} {place} {at}");
                        assert_eq!(find(&text, at, b'&'), first(b"&"), "{length} {place} {at}");
                        for end in [at, at + 1, at + 9, at + 16, at + 17, at + 40, length].into_iter().filter(|end| (at..=length).contains(end)) {
                            assert_eq!(find_before(&text, at, end, *b"&<"), first(b"&<").min(end), "{length} {place} {at} {end}");
                        }
                    }
                    if place < length { text[place] = around; }
                    if place + 1 < length { text[place + 1] = around; }
                }
            }
        }
    }
}
