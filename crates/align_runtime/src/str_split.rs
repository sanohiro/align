use super::{
    AlignStr, align_rt_alloc, align_rt_alloc_size_fail, align_rt_realloc, safe_len, str_subview,
    validate_utf8,
};

unsafe fn split_input<'a>(ptr: *const u8, n: usize) -> Option<&'a str> {
    if ptr.is_null() {
        return (n == 0).then_some("");
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, n) };
    if bytes.is_ascii() || validate_utf8(bytes) {
        // Either predicate proves the whole input is valid UTF-8.
        Some(unsafe { std::str::from_utf8_unchecked(bytes) })
    } else {
        None
    }
}

fn split_header_bytes(capacity: usize) -> i64 {
    capacity
        .checked_mul(size_of::<AlignStr>())
        .and_then(|bytes| isize::try_from(bytes).ok())
        .and_then(|bytes| i64::try_from(bytes).ok())
        .unwrap_or_else(|| align_rt_alloc_size_fail())
}

fn split_scalar_fields(text: &str) -> AlignStr {
    let bytes = text.as_bytes();
    let ascii = bytes.is_ascii();
    let scalars = if ascii {
        bytes.len()
    } else {
        text.chars().count()
    };
    let count = scalars + 2;
    let out = align_rt_alloc(split_header_bytes(count)).cast::<AlignStr>();
    unsafe {
        out.write(str_subview(&bytes[..0]));
        if ascii {
            for i in 0..bytes.len() {
                out.add(i + 1).write(AlignStr {
                    ptr: bytes.as_ptr().add(i),
                    len: 1,
                });
            }
        } else {
            for (i, (offset, ch)) in text.char_indices().enumerate() {
                out.add(i + 1)
                    .write(str_subview(&bytes[offset..offset + ch.len_utf8()]));
            }
        }
        out.add(count - 1).write(str_subview(&bytes[bytes.len()..]));
    }
    AlignStr {
        ptr: out.cast(),
        len: count as i64,
    }
}

/// The headers written so far. `start` is where the next field begins.
struct Fields<'a> {
    bytes: &'a [u8],
    width: usize,
    out: *mut AlignStr,
    count: usize,
    capacity: usize,
    start: usize,
}

impl<'a> Fields<'a> {
    fn new(bytes: &'a [u8], width: usize) -> Self {
        Self { bytes, width, out: core::ptr::null_mut(), count: 0, capacity: 0, start: 0 }
    }

    /// Storage for more fields. `rest` is the number of bytes from the current match on, and each
    /// further match needs `width` of them.
    #[cold]
    #[inline(never)]
    fn grow(out: *mut AlignStr, count: usize, rest: usize, width: usize) -> (*mut AlignStr, usize) {
        let most = (count + 1 + rest / width).min(isize::MAX.unsigned_abs() / size_of::<AlignStr>());
        if count + 1 >= most {
            align_rt_alloc_size_fail();
        }
        let capacity = (count * 2 + 2).max(16).min(most);
        let bytes = split_header_bytes(capacity);
        let out = if out.is_null() {
            align_rt_alloc(bytes)
        } else {
            unsafe { align_rt_realloc(out.cast(), bytes) }
        };
        (out.cast(), capacity)
    }

    /// End a field at a match.
    #[inline(always)]
    fn end(&mut self, at: usize) {
        // One more cell stays free for the last field, which may be empty.
        if self.count + 1 >= self.capacity {
            (self.out, self.capacity) =
                Self::grow(self.out, self.count, self.bytes.len() - at, self.width);
        }
        unsafe { self.out.add(self.count).write(str_subview(&self.bytes[self.start..at])) };
        self.count += 1;
        self.start = at + self.width;
    }

    fn finish(self) -> AlignStr {
        let out = if self.out.is_null() {
            align_rt_alloc(split_header_bytes(1)).cast()
        } else {
            self.out
        };
        unsafe { out.add(self.count).write(str_subview(&self.bytes[self.start..])) };
        AlignStr { ptr: out.cast(), len: (self.count + 1) as i64 }
    }
}

fn split_literal_fields(
    bytes: &[u8],
    width: usize,
    matches: impl Iterator<Item = usize>,
) -> AlignStr {
    let mut fields = Fields::new(bytes, width);
    for at in matches {
        fields.end(at);
    }
    fields.finish()
}

/// One bit for each byte of the block which equals `byte`, the first byte lowest.
#[inline(always)]
fn equal_bytes(block: &[u8; 64], byte: u8) -> u64 {
    #[cfg(target_arch = "aarch64")]
    // SAFETY: NEON is baseline here and the four loads stay inside the block.
    unsafe {
        use core::arch::aarch64::*;
        let wanted = vdupq_n_u8(byte);
        let equal = |at: usize| vceqq_u8(vld1q_u8(block.as_ptr().add(at)), wanted);
        let (a, b, c, d) = (equal(0), equal(16), equal(32), equal(48));
        let any = vorrq_u8(vorrq_u8(a, b), vorrq_u8(c, d));
        if vmaxvq_u8(any) == 0 {
            return 0;
        }
        // Keep one bit of each byte and add neighbours until eight bytes hold them all.
        let place = vreinterpretq_u8_u64(vdupq_n_u64(0x8040_2010_0804_0201));
        let ab = vpaddq_u8(vandq_u8(a, place), vandq_u8(b, place));
        let cd = vpaddq_u8(vandq_u8(c, place), vandq_u8(d, place));
        let all = vpaddq_u8(ab, cd);
        vgetq_lane_u64(vreinterpretq_u64_u8(vpaddq_u8(all, all)), 0)
    }
    #[cfg(target_arch = "x86_64")]
    // SAFETY: SSE2 is baseline here and the four loads stay inside the block.
    unsafe {
        use core::arch::x86_64::*;
        let wanted = _mm_set1_epi8(byte.cast_signed());
        let equal = |at: usize| {
            let part = _mm_loadu_si128(block.as_ptr().add(at).cast());
            u64::from(_mm_movemask_epi8(_mm_cmpeq_epi8(part, wanted)).cast_unsigned())
        };
        equal(0) | equal(16) << 16 | equal(32) << 32 | equal(48) << 48
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        (0..64).fold(0, |mask, at| mask | u64::from(block[at] == byte) << at)
    }
}

/// [`equal_bytes`] for fewer than 64 bytes.
#[inline(always)]
fn equal_bytes_short(bytes: &[u8], byte: u8) -> u64 {
    // Adding LOW cannot carry between bytes; only an equal byte leaves bit 7 clear. The product
    // moves those eight bits next to each other.
    let word = |part: &[u8; 8]| {
        const LOW: u64 = 0x7f7f_7f7f_7f7f_7f7f;
        let unequal = u64::from_le_bytes(*part) ^ u64::from_le_bytes([byte; 8]);
        let equal = !(((unequal & LOW) + LOW) | unequal | LOW);
        (equal >> 7).wrapping_mul(0x0102_0408_1020_4080) >> 56
    };
    let Some(last) = bytes.last_chunk() else {
        return bytes.iter().rev().fold(0, |mask, &b| mask << 1 | u64::from(b == byte));
    };
    let mut mask = word(last) << (bytes.len() - 8);
    for (index, part) in bytes.as_chunks().0.iter().enumerate() {
        mask |= word(part) << (8 * index);
    }
    mask
}

/// Split at a short literal. A search which begins again after each match spends most of its time
/// on beginning, so the candidates of 64 starts are found together: the first and the last byte are
/// where the literal has them.
fn split_short_fields<const N: usize>(bytes: &[u8], needle: [u8; N]) -> AlignStr {
    let mut fields = Fields::new(bytes, N);
    let mut confirm = |base: usize, mut mask: u64| {
        while mask != 0 {
            let at = base + usize::try_from(mask.trailing_zeros()).unwrap_or(0);
            mask &= mask - 1;
            // A single byte is its own proof. Otherwise a match may also overlap the one before.
            if N == 1 || (at >= fields.start && bytes[at..].first_chunk() == Some(&needle)) {
                fields.end(at);
            }
        }
    };
    let firsts = &bytes[..(bytes.len() + 1).saturating_sub(N)];
    let lasts = &bytes[(N - 1).min(bytes.len())..];
    let candidates = |first: &[u8; 64], last: &[u8; 64]| {
        let mask = equal_bytes(first, needle[0]);
        if N == 1 || mask == 0 { mask } else { mask & equal_bytes(last, needle[N - 1]) }
    };
    let (blocks, rest) = firsts.as_chunks();
    for (index, (first, last)) in blocks.iter().zip(lasts.as_chunks().0).enumerate() {
        confirm(64 * index, candidates(first, last));
    }
    if rest.is_empty() {
        // Every start has been looked at.
    } else if let (Some(first), Some(last)) = (firsts.last_chunk(), lasts.last_chunk()) {
        // Look at the last 64 starts and drop those seen before.
        confirm(firsts.len() - rest.len(), candidates(first, last) >> (64 - rest.len()));
    } else {
        confirm(0, equal_bytes_short(firsts, needle[0]) & equal_bytes_short(lasts, needle[N - 1]));
    }
    fields.finish()
}

/// Allocate contiguous borrowed field headers for a literal UTF-8 split.
///
/// # Safety
/// Each non-null input must cover its declared readable extent. The source bytes
/// must remain valid for every use of the returned fields. Free the header pointer once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_str_split(
    source: *const u8,
    source_len: i64,
    separator: *const u8,
    separator_len: i64,
) -> AlignStr {
    let empty = AlignStr {
        ptr: core::ptr::null(),
        len: 0,
    };
    let (Ok(n), Ok(m)) = (safe_len(source_len), safe_len(separator_len)) else {
        return empty;
    };
    if (source.is_null() && n != 0) || (separator.is_null() && m != 0) {
        return empty;
    }
    let Some(source) = (unsafe { split_input(source, n) }) else {
        return empty;
    };
    let Some(separator) = (unsafe { split_input(separator, m) }) else {
        return empty;
    };
    let bytes = source.as_bytes();
    match separator.as_bytes() {
        [] => split_scalar_fields(source),
        &[a] => split_short_fields(bytes, [a]),
        &[a, b] => split_short_fields(bytes, [a, b]),
        &[a, b, c] => split_short_fields(bytes, [a, b, c]),
        &[a, b, c, d] => split_short_fields(bytes, [a, b, c, d]),
        needle if needle.len() >= 32 => split_literal_fields(
            bytes,
            needle.len(),
            source.match_indices(separator).map(|(at, _)| at),
        ),
        needle => split_literal_fields(
            bytes,
            needle.len(),
            memchr::memmem::find_iter(bytes, needle),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::super::align_rt_free;
    use super::*;

    fn assert_fields(text: &str, sep: &str) {
        let expected: Vec<_> = text.split(sep).collect();
        let result = unsafe {
            align_rt_str_split(
                text.as_ptr(),
                text.len() as i64,
                sep.as_ptr(),
                sep.len() as i64,
            )
        };
        assert_eq!(result.len, expected.len() as i64);
        let fields =
            unsafe { std::slice::from_raw_parts(result.ptr.cast::<AlignStr>(), expected.len()) };
        for (got, want) in fields.iter().zip(expected) {
            assert_eq!((got.ptr, got.len), (want.as_ptr(), want.len() as i64));
        }
        unsafe { align_rt_free(result.ptr.cast_mut()) };
    }

    #[test]
    fn str_split_short_matches_restart_after_sparse_blocks() {
        for sep in ["ab", "aba", "abca"] {
            let last = sep.as_bytes()[sep.len() - 1] as char;
            for gap in 8..40 {
                for tail in 0..12 {
                    let text = format!(
                        "{sep}{}{last}xx{sep}{sep}{}",
                        "x".repeat(gap),
                        "z".repeat(tail)
                    );
                    assert_fields(&text, sep);
                }
            }
        }
    }

    #[test]
    fn block_masks_name_exactly_the_equal_bytes() {
        let bytes: Vec<u8> = (0..200u32).map(|i| (i * i * 7 + i / 3).to_le_bytes()[0] % 5 * 63).collect();
        for byte in [0, 63, 126, 189, 252, 1, 128] {
            let expected = |part: &[u8]| part.iter().enumerate()
                .fold(0u64, |mask, (at, &b)| mask | u64::from(b == byte) << at);
            for block in bytes.windows(64) {
                let block = block.first_chunk().expect("64 bytes");
                assert_eq!(equal_bytes(block, byte), expected(block));
            }
            for len in 0..64 {
                for part in bytes.windows(len.max(1)).map(|part| &part[..len]) {
                    assert_eq!(equal_bytes_short(part, byte), expected(part));
                }
            }
        }
    }

    #[test]
    fn str_split_agrees_with_std_around_blocks_of_starts() {
        let mut state = 9u32;
        for len in (0..140).chain([190, 191, 192, 193, 194, 195, 196, 256, 260]) {
            for density in [2, 3, 9, 40] {
                let text: String = (0..len).map(|_| {
                    state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    match state >> 16 { r if r % density != 0 => 'x', r if r % 3 == 0 => '\0', _ => 'a' }
                }).collect();
                for sep in ["a", "x", "\0", "aa", "xx", "ax", "x\0", "aaa", "axa", "xxx", "aaaa", "xaax", "xxxx"] {
                    assert_fields(&text, sep);
                }
            }
        }
    }

    #[test]
    fn str_split_matches_every_reference_header_through_growth() {
        for pattern in [
            "a",
            ":",
            "::",
            "aba",
            "aaab",
            "abca",
            "界",
            "x\0",
            "😊",
            "123456789012345678901234567890123",
        ] {
            for repeats in [0, 1, 2, 7, 15, 16, 17, 31, 32, 33, 129] {
                let text = format!("{0}β{0}{0}尾{0}", pattern.repeat(repeats));
                for sep in ["", pattern, ":", "界", "ab", "axca", "abba", "absent"] {
                    assert_fields(&text, sep);
                }
            }
        }
        let ascii = "ascii".repeat(33);
        let result =
            unsafe { align_rt_str_split(ascii.as_ptr(), ascii.len() as i64, std::ptr::null(), 0) };
        let fields =
            unsafe { std::slice::from_raw_parts(result.ptr.cast::<AlignStr>(), ascii.len() + 2) };
        for (got, want) in fields.iter().zip(ascii.split("")) {
            assert_eq!((got.ptr, got.len), (want.as_ptr(), want.len() as i64));
        }
        unsafe { align_rt_free(result.ptr.cast_mut()) };
        let empty_input = ascii.as_ptr().wrapping_add(5);
        let result = unsafe { align_rt_str_split(empty_input, 0, empty_input, 0) };
        assert_eq!(result.len, 2);
        let fields = unsafe { std::slice::from_raw_parts(result.ptr.cast::<AlignStr>(), 2) };
        assert!(fields.iter().all(|f| f.len == 0 && f.ptr == empty_input));
        unsafe { align_rt_free(result.ptr.cast_mut()) };
        let mut invalid = vec![b':'; 128];
        invalid.push(0xff);
        let result = unsafe { align_rt_str_split(invalid.as_ptr(), 129, invalid.as_ptr(), 1) };
        assert!(result.ptr.is_null() && result.len == 0);
    }
}
