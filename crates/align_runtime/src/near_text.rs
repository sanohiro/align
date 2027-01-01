//! Search a text for another. Two bytes of the needle are looked for at 64 places at once, so there is no branch on the
//! length of a text of up to 64 bytes, and none on a place where the needle is not. Nothing has to be prepared.
//! `as usize` is of places in 64 bits and of addresses.

/// How many bits of what [`block::short`] gives stand for a place, and one for each.
const MARK_BITS: usize = if cfg!(target_arch = "aarch64") { 4 } else { 1 };
const ALL_MARKS: u64 = if cfg!(target_arch = "aarch64") { 0x1111_1111_1111_1111 } else { u64::MAX };

#[cfg(target_arch = "aarch64")]
mod block {
    use core::arch::aarch64::*;

    pub(super) type Block = uint8x16_t;

    #[inline(always)]
    pub(super) fn of(byte: u8) -> Block {
        // SAFETY: NEON is always there.
        unsafe { vdupq_n_u8(byte) }
    }

    /// The places from `text` on where `first` is, and `last` so many bytes behind it.
    ///
    /// # Safety
    /// Sixteen bytes from `text` on and from `gap` behind it can be read.
    #[inline(always)]
    pub(super) unsafe fn pairs(text: *const u8, gap: usize, first: Block, last: Block) -> Block {
        unsafe { vandq_u8(vceqq_u8(vld1q_u8(text), first), vceqq_u8(vld1q_u8(text.add(gap)), last)) }
    }

    #[inline(always)]
    fn marks_of_one(found: Block) -> u64 {
        // SAFETY: NEON is always there.
        unsafe { vget_lane_u64::<0>(vreinterpret_u64_u8(vshrn_n_u16::<4>(vreinterpretq_u16_u8(found)))) }
    }

    #[inline(always)]
    pub(super) fn any([a, b, c, d]: [Block; 4]) -> bool {
        // SAFETY: NEON is always there.
        marks_of_one(unsafe { vorrq_u8(vorrq_u8(a, b), vorrq_u8(c, d)) }) != 0
    }

    /// One bit for each place.
    #[inline(always)]
    pub(super) fn marks(found: [Block; 4]) -> u64 {
        super::super::block_search::marks_of_blocks(found)
    }

    /// `MARK_BITS` for each of the [`pairs`] in a text of `len` bytes, 1 to 16. Those of places where no pair begins mean
    /// nothing.
    ///
    /// # Safety
    /// The text can be read, and `gap` is less than `len`.
    #[inline(always)]
    pub(super) unsafe fn short(text: *const u8, len: usize, gap: usize, first: Block, last: Block) -> u64 {
        /// Entry `i` is `i`.
        static PLACES: [u8; 46] = {
            let mut places = [0; 46];
            let mut i = 0;
            while i < 46 {
                places[i as usize] = i;
                i += 1;
            }
            places
        };
        let at = text as usize % 16;
        let (one, two): (Block, Block);
        // SAFETY: both begin at a multiple of sixteen and have a byte of the text, so they are on its pages. Nobody but the
        // processor sees that they may have bytes which are not of the text. The places are up to 15 + 15 + 15.
        unsafe {
            core::arch::asm!(
                "ldr {one:q}, [{first}]",
                "ldr {two:q}, [{last}]",
                first = in(reg) text.wrapping_sub(at),
                last = in(reg) text.wrapping_sub(at).wrapping_add((at + len - 1) & 16),
                one = out(vreg) one,
                two = out(vreg) two,
                options(pure, readonly, nostack, preserves_flags),
            );
            let bytes = |from: usize| vqtbl2q_u8(uint8x16x2_t(one, two), vld1q_u8(PLACES.as_ptr().add(from)));
            marks_of_one(vandq_u8(vceqq_u8(bytes(at), first), vceqq_u8(bytes(at + gap), last)))
        }
    }
}

#[cfg(target_arch = "x86_64")]
mod block {
    use core::arch::x86_64::*;

    pub(super) type Block = __m128i;

    #[inline(always)]
    pub(super) fn of(byte: u8) -> Block {
        // SAFETY: SSE2 is always there.
        unsafe { _mm_set1_epi8(byte.cast_signed()) }
    }

    /// The places from `text` on where `first` is, and `last` so many bytes behind it.
    ///
    /// # Safety
    /// Sixteen bytes from `text` on and from `gap` behind it can be read.
    #[inline(always)]
    pub(super) unsafe fn pairs(text: *const u8, gap: usize, first: Block, last: Block) -> Block {
        unsafe {
            let bytes = |from: usize| _mm_loadu_si128(text.add(from).cast());
            _mm_and_si128(_mm_cmpeq_epi8(bytes(0), first), _mm_cmpeq_epi8(bytes(gap), last))
        }
    }

    #[inline(always)]
    fn marks_of_one(found: Block) -> u64 {
        // SAFETY: SSE2 is always there.
        u64::from(unsafe { _mm_movemask_epi8(found) }.cast_unsigned())
    }

    #[inline(always)]
    pub(super) fn any([a, b, c, d]: [Block; 4]) -> bool {
        // SAFETY: SSE2 is always there.
        marks_of_one(unsafe { _mm_or_si128(_mm_or_si128(a, b), _mm_or_si128(c, d)) }) != 0
    }

    /// One bit for each place.
    #[inline(always)]
    pub(super) fn marks([a, b, c, d]: [Block; 4]) -> u64 {
        marks_of_one(a) | marks_of_one(b) << 16 | marks_of_one(c) << 32 | marks_of_one(d) << 48
    }

    /// `MARK_BITS` for each of the [`pairs`] in a text of `len` bytes, 1 to 16. Those of places where no pair begins mean
    /// nothing.
    ///
    /// # Safety
    /// The text can be read, and `gap` is less than `len`.
    #[inline(always)]
    pub(super) unsafe fn short(text: *const u8, len: usize, gap: usize, first: Block, last: Block) -> u64 {
        let at = text as usize % 16;
        let (one, two): (Block, Block);
        // SAFETY: both begin at a multiple of sixteen and have a byte of the text, so they are on its pages. Nobody but the
        // processor sees that they may have bytes which are not of the text.
        unsafe {
            core::arch::asm!(
                "movdqa {one}, [{first}]",
                "movdqa {two}, [{last}]",
                first = in(reg) text.wrapping_sub(at),
                last = in(reg) text.wrapping_sub(at).wrapping_add((at + len - 1) & 16),
                one = out(xmm_reg) one,
                two = out(xmm_reg) two,
                options(pure, readonly, nostack, preserves_flags),
            );
            let places = |byte: Block| (marks_of_one(_mm_cmpeq_epi8(one, byte)) | marks_of_one(_mm_cmpeq_epi8(two, byte)) << 16) >> at;
            places(first) & places(last) >> gap
        }
    }
}

/// The same without vectors.
#[cfg(any(test, not(any(target_arch = "aarch64", target_arch = "x86_64"))))]
mod by_bytes {
    pub(super) type Block = [u8; 16];

    pub(super) fn of(byte: u8) -> Block {
        [byte; 16]
    }

    /// # Safety
    /// Sixteen bytes from `text` on and from `gap` behind it can be read.
    pub(super) unsafe fn pairs(text: *const u8, gap: usize, first: Block, last: Block) -> Block {
        core::array::from_fn(|i| u8::from(unsafe { *text.add(i) == first[i] && *text.add(gap + i) == last[i] }))
    }

    #[cfg_attr(test, expect(dead_code, reason = "`marks` has the same places"))]
    pub(super) fn any(found: [Block; 4]) -> bool {
        marks(found) != 0
    }

    pub(super) fn marks(found: [Block; 4]) -> u64 {
        found.as_flattened().iter().rev().fold(0, |marks, &found| marks << 1 | u64::from(found))
    }

    /// # Safety
    /// The text can be read, and `gap` is less than `len`.
    pub(super) unsafe fn short(text: *const u8, len: usize, gap: usize, first: Block, last: Block) -> u64 {
        (0..len - gap).fold(0, |marks, i| marks | u64::from(unsafe { *text.add(i) == first[0] && *text.add(gap + i) == last[0] }) << i)
    }
}
#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
use by_bytes as block;

/// Whether `size` bytes are the same, 3 or more.
///
/// # Safety
/// Both can be read.
#[inline(always)]
unsafe fn same(a: *const u8, b: *const u8, size: usize) -> bool {
    #[inline(always)]
    unsafe fn differ<T: core::ops::BitXor<Output = T>>(a: *const u8, b: *const u8, at: usize) -> T {
        unsafe { a.add(at).cast::<T>().read_unaligned() ^ b.add(at).cast::<T>().read_unaligned() }
    }
    unsafe {
        if size < 4 {
            return differ::<u16>(a, b, 0) | differ::<u16>(a, b, size - 2) == 0;
        }
        if size < 8 {
            return differ::<u32>(a, b, 0) | differ::<u32>(a, b, size - 4) == 0;
        }
        (0..size - 8).step_by(8).all(|at| differ::<u64>(a, b, at) == 0) && differ::<u64>(a, b, size - 8) == 0
    }
}

/// Whether the bytes of a needle at its begin and at `gap` are the same. A blank before and after a word is found at each
/// place of an indentation.
///
/// # Safety
/// The needle has more than `gap` bytes, which can be read.
#[inline(always)]
unsafe fn alike(needle: *const u8, gap: usize) -> bool {
    // The searches load both bytes right into vectors. Without `volatile` LLVM would take them there from the registers
    // which this comparison needs, which is later, for each needle and not only for one which comes here. No thread writes
    // a text while another one searches it, so this waits for nobody, and the entries stay `nosync`.
    unsafe { needle.read_volatile() == needle.add(gap).read_volatile() }
}

/// The last byte of a needle up to `gap` which is not the same as the first, or `gap` if there is none.
///
/// # Safety
/// As there.
#[inline(never)]
unsafe fn other_byte(needle: *const u8, gap: usize) -> usize {
    (1..gap).rev().find(|&at| unsafe { !alike(needle, at) }).unwrap_or(gap)
}

/// The places in a text of 17 to 64 bytes which have two bytes of a needle: marks, and the place of each.
///
/// # Safety
/// Both can be read. The needle has more than `gap` bytes, and the text at least 16 more.
#[inline(always)]
unsafe fn places(text: *const u8, len: usize, needle: *const u8, gap: usize) -> (u64, impl Fn(usize) -> usize) {
    // The last block of places ends with the text, and may repeat some of the one before.
    let end = len - 16 - gap;
    // SAFETY: behind each place of a block there is the byte `gap` later.
    let found = unsafe {
        let (one, two) = (block::of(*needle), block::of(*needle.add(gap)));
        [0, end.min(16), end.min(32), end].map(|from| block::pairs(text.add(from), gap, one, two))
    };
    (block::marks(found), move |mark| (mark & !15).min(end) + mark % 16)
}

/// The first place of a needle in a text of up to 64 bytes.
///
/// # Safety
/// Both can be read, and the needle is neither empty nor longer than the text.
#[inline(always)]
pub(super) unsafe fn find(text: *const u8, len: usize, needle: *const u8, size: usize) -> Option<usize> {
    /// The same with another byte than the one at `gap`. As a call which nearly no needle needs, it costs the others
    /// neither registers nor a frame.
    #[inline(never)]
    unsafe fn with_other_byte(text: *const u8, len: usize, needle: *const u8, size: usize, gap: usize) -> Option<usize> {
        unsafe {
            let (marks, place) = places(text, len, needle, other_byte(needle, gap));
            first(marks, place, |at| at + size <= len && same(text.add(at), needle, size))
        }
    }
    // SAFETY: only a place which has room for the needle is compared.
    unsafe {
        if len <= 16 {
            let marks = block::short(text, len, size - 1, block::of(*needle), block::of(*needle.add(size - 1)));
            let marks = marks & ALL_MARKS >> (64 - MARK_BITS * (len - size + 1));
            return first(marks, |mark| mark / MARK_BITS, |at| size <= 2 || same(text.add(at), needle, size));
        }
        let gap = (size - 1).min(len - 16);
        let (mut marks, place) = places(text, len, needle, gap);
        while marks != 0 {
            let at = place(marks.trailing_zeros() as usize);
            if size <= 2 || at + size <= len && same(text.add(at), needle, size) {
                return Some(at);
            }
            if alike(needle, gap) {
                return with_other_byte(text, len, needle, size, gap);
            }
            marks &= marks - 1;
        }
        None
    }
}

/// The same for a text of more than 64 bytes. The first bytes of a needle cost nothing to pick, and most needles are not
/// where these are often. If they are, and the rest of the text is worth it, the two bytes which texts have least are
/// looked for. If that does not help either, `far` searches from a place on, and says how far behind that the needle is.
/// A longer needle gets no more comparisons in a longer text, so their work never grows with both.
///
/// # Safety
/// As there. The needle has two bytes or more.
#[inline(always)]
pub(super) unsafe fn find_long(
    text: *const u8,
    len: usize,
    needle: *const u8,
    size: usize,
    far: impl FnOnce(usize) -> Option<usize>,
) -> Option<usize> {
    /// The searcher of `memchr` takes about a thousand cycles to prepare. It has 32 bytes in a vector on x86-64.
    const FAR: Option<usize> = if cfg!(target_arch = "x86_64") { Some(8192) } else { None };
    // SAFETY: each block of places has room for the byte which is `b` behind, and a place is only compared if the needle
    // has room. `b` grows only where more than 256 bytes are left.
    unsafe {
        let far = |at: usize| far(at).map(|behind| at + behind);
        let (mut a, mut b, mut picked) = (0, (size - 1).min(len - 64), size == 2);
        let (mut at, mut wrong) = (0, 0);
        'pair: loop {
            let end = len - 64 - b;
            let (one, two) = (block::of(*needle.add(a)), block::of(*needle.add(b)));
            loop {
                let found = [0, 16, 32, 48].map(|from| block::pairs(text.add(at + from + a), b - a, one, two));
                if block::any(found) {
                    let mut marks = block::marks(found);
                    while marks != 0 {
                        let place = at + marks.trailing_zeros() as usize;
                        if place + size > len {
                            return None;
                        }
                        if size == 2 || same(text.add(place), needle, size) {
                            return Some(place);
                        }
                        marks &= marks - 1;
                        wrong += 1;
                        if wrong == 1 && alike(needle, b) {
                            b = other_byte(needle, b);
                            continue 'pair;
                        }
                        if wrong >= 4 && !picked && len - at > 256 {
                            picked = true;
                            (a, b) = rare_bytes(core::slice::from_raw_parts(needle, size.min(16)));
                            continue 'pair;
                        }
                    }
                    if wrong > 64 + if size <= 64 { at / 128 } else { 0 } {
                        return far(at);
                    }
                }
                if at >= end {
                    return None;
                }
                at = (at + 64).min(end);
                if FAR.is_some_and(|far| at >= far) {
                    return far(at);
                }
            }
        }
    }
}

/// The first place of a mark which is `right`.
#[inline(always)]
fn first(mut marks: u64, place: impl Fn(usize) -> usize, right: impl Fn(usize) -> bool) -> Option<usize> {
    while marks != 0 {
        let at = place(marks.trailing_zeros() as usize);
        if right(at) {
            return Some(at);
        }
        marks &= marks - 1;
    }
    None
}

/// The places of the two bytes of a needle which texts have least, in their order.
#[inline(never)]
fn rare_bytes(needle: &[u8]) -> (usize, usize) {
    let pair = memchr::arch::all::packedpair::Pair::new(needle).map(|pair| (usize::from(pair.index1()), usize::from(pair.index2())));
    let (a, b) = pair.unwrap_or((0, needle.len() - 1));
    (a.min(b), a.max(b))
}

#[cfg(test)]
mod tests {
    use super::{MARK_BITS, block, by_bytes, find, find_long};

    fn oracle(text: &[u8], needle: &[u8]) -> Option<usize> {
        text.windows(needle.len()).position(|bytes| bytes == needle)
    }

    /// All searches of one text.
    fn check(text: &[u8], needle: &[u8]) {
        let expected = oracle(text, needle);
        let context = || format!("{:?} in {:?}", String::from_utf8_lossy(needle), String::from_utf8_lossy(text));
        // SAFETY: both are slices, and the needle is neither empty nor longer than the text.
        unsafe {
            if text.len() <= 64 {
                assert_eq!(find(text.as_ptr(), text.len(), needle.as_ptr(), needle.len()), expected, "{}", context());
            } else if needle.len() >= 2 {
                let far = |from: usize| oracle(&text[from..], needle);
                assert_eq!(find_long(text.as_ptr(), text.len(), needle.as_ptr(), needle.len(), far), expected, "{}", context());
            }
        }
        // The entries of the programs, which know these searches from the length alone.
        let (len, size) = (text.len() as i64, needle.len() as i64);
        unsafe {
            assert_eq!(crate::align_rt_str_find(text.as_ptr(), len, needle.as_ptr(), size), expected.map_or(-1, |at| at as i64), "{}", context());
            let found = crate::align_rt_str_contains(text.as_ptr(), len, needle.as_ptr(), size);
            assert_eq!(found, i32::from(expected.is_some()), "{}", context());
        }
    }

    struct Numbers(u64);

    impl Numbers {
        fn below(&mut self, limit: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % limit as u64) as usize
        }

        /// Few different letters give many places which are almost right.
        fn text(&mut self, len: usize, letters: usize) -> Vec<u8> {
            (0..len).map(|_| b'a' + self.below(letters) as u8).collect()
        }
    }

    /// Each length and each place in memory, with needles which begin before the text, end behind it, or have one other
    /// byte: what lies around a text must not count.
    #[test]
    fn short_texts_agree_with_a_scan_at_each_place_in_memory() {
        #[repr(align(16))]
        struct Aligned([u8; 256]);
        let mut numbers = Numbers(0x9E37_79B9_7F4A_7C15);
        for letters in [1, 2, 3, 20] {
            let around = Aligned(numbers.text(256, letters).try_into().unwrap());
            for len in 1..=130 {
                for at in 64..80 {
                    let text = &around.0[at..at + len];
                    for size in [1, 2, 3, 4, 5, 7, 8, 9, 15, 16, 17, 25, 33, 63, 64, 65, len].into_iter().filter(|&size| size <= len) {
                        let inside = numbers.below(len - size + 1);
                        check(text, &text[inside..inside + size]);
                        check(text, &text[len - size..]);
                        check(text, &around.0[at - 1..at - 1 + size]);
                        check(text, &around.0[at + len + 1 - size..at + len + 1]);
                        let mut other = text[inside..inside + size].to_vec();
                        other[numbers.below(size)] = b'z';
                        check(text, &other);
                    }
                }
            }
        }
    }

    /// More wrong places than are compared with either pair of bytes, up to the search which takes the rest.
    #[test]
    fn long_texts_agree_with_a_scan() {
        let mut numbers = Numbers(0xD1B5_4A32_D192_ED03);
        for letters in [1, 2, 4, 26] {
            for len in [65, 66, 80, 127, 128, 129, 300, 321, 1000, 9000, 20_000] {
                for size in [2, 3, 4, 8, 15, 16, 17, 31, 32, 33, 63, 64, 65, 66, 130, 700].into_iter().filter(|&size| size <= len) {
                    let mut text = numbers.text(len, letters);
                    let inside = numbers.below(len - size + 1);
                    check(&text, &text[inside..inside + size]);
                    check(&text, &text[len - size..]);
                    // The needle is once in the text, and all other places have its bytes but for one in the middle.
                    let mut needle = text[inside..inside + size].to_vec();
                    needle[size / 2] = b'Q';
                    check(&text, &needle);
                    text[inside + size / 2] = b'Q';
                    check(&text, &needle);
                    // The same with the only place at the end.
                    text[inside + size / 2] = b'a';
                    text[len - size..].copy_from_slice(&needle);
                    check(&text, &needle);
                }
            }
        }
    }

    /// The bytes around a text may belong to nobody.
    #[cfg(unix)]
    #[test]
    fn texts_at_the_edge_of_a_page() {
        let page = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap();
        // SAFETY: three pages of its own, of which only the second one can be touched.
        let middle = unsafe {
            let flags = libc::MAP_PRIVATE | libc::MAP_ANON;
            let pages = libc::mmap(core::ptr::null_mut(), 3 * page, libc::PROT_NONE, flags, -1, 0);
            assert_ne!(pages, libc::MAP_FAILED);
            let middle = pages.byte_add(page);
            assert_eq!(libc::mprotect(middle, page, libc::PROT_READ | libc::PROT_WRITE), 0);
            core::slice::from_raw_parts_mut(middle.cast::<u8>(), page)
        };
        let mut numbers = Numbers(0xA076_1D64_78BD_642F);
        middle.copy_from_slice(&numbers.text(page, 2));
        for len in 1..=200 {
            for size in (1..=len.min(20)).chain([len]) {
                let (first, last) = (&middle[..len], &middle[page - len..]);
                // The needle too is at the edge.
                check(first, &middle[page - size..]);
                check(last, &middle[page - size..]);
                check(first, &middle[..size]);
                check(last, &middle[..size]);
            }
        }
        // SAFETY: nothing refers to the pages any more.
        assert_eq!(unsafe { libc::munmap(middle.as_mut_ptr().byte_sub(page).cast(), 3 * page) }, 0);
    }

    /// The form without vectors, which the other processors use, finds the same places.
    #[test]
    fn blocks_agree_with_their_form_without_vectors() {
        let mut numbers = Numbers(0xE703_7ED1_A0B4_28DB);
        for _ in 0..2000 {
            let text = numbers.text(64, 2);
            let gap = numbers.below(32);
            // SAFETY: the text has 64 bytes, and `at + gap + 16` is less.
            unsafe {
                let at = numbers.below(16);
                let start = text.as_ptr().add(at);
                let gaps = [gap, 0, 1, numbers.below(32)];
                let pairs = gaps.map(|gap| block::pairs(start, gap, block::of(b'a'), block::of(b'b')));
                let others = gaps.map(|gap| by_bytes::pairs(start, gap, by_bytes::of(b'a'), by_bytes::of(b'b')));
                assert_eq!(block::marks(pairs), by_bytes::marks(others));
                for i in 0..4 {
                    let one = |i: usize| core::array::from_fn(|k| if k == i { pairs[i] } else { block::of(0) });
                    assert_eq!(block::any(one(i)), others[i].contains(&1));
                }
                let len = 1 + numbers.below(16);
                let gap = gap % len;
                let short = block::short(start, len, gap, block::of(b'a'), block::of(b'b'));
                let other = by_bytes::short(start, len, gap, by_bytes::of(b'a'), by_bytes::of(b'b'));
                assert!((0..len - gap).all(|i| short >> (i * MARK_BITS) & 1 == other >> i & 1));
            }
        }
    }
}
