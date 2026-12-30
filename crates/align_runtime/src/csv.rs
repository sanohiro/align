use super::{align_rt_alloc_size_fail, eight_decimal_digits, json_number, safe_len, soa_column_start, validate_utf8, AlignStr, Arena};
use align_hash::{wyhash, WyHashStream};
use core::{mem, ptr, slice, str};

const STATUS_OK: i32 = 0;
const STATUS_INVALID: i32 = 1;
const STATUS_LIMIT: i32 = 2;
const STATUS_BAD_ABI: i32 = -1;
const HEADER_PRESENT: i32 = 0;
const HEADER_ABSENT: i32 = 1;
const EOL_CRLF: i32 = 0;
const EOL_LF: i32 = 1;
const HEADER_CAP: usize = 1024;
const HEADER_TABLE_CAP: usize = HEADER_CAP * 2;

const KIND_INT: u32 = 0;
const KIND_BOOL: u32 = 1;
const KIND_FLOAT: u32 = 2;
const KIND_STR: u32 = 3;
const KIND_CHAR: u32 = 4;

#[cfg(test)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Probe {
    descriptors: u64,
    header_comparisons: u64,
    conversions: u64,
    allocations: u64,
}

#[cfg(test)]
std::thread_local! {
    static PROBE: std::cell::Cell<Probe> = const { std::cell::Cell::new(Probe {
        descriptors: 0,
        header_comparisons: 0,
        conversions: 0,
        allocations: 0,
    }) };
}

#[cfg(test)]
fn probe_update(update: impl FnOnce(&mut Probe)) {
    PROBE.with(|probe| {
        let mut value = probe.get();
        update(&mut value);
        probe.set(value);
    });
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CsvField {
    pub name_ptr: *const u8,
    pub name_len: i64,
    pub name_hash: u64,
    pub tag: i32,
    pub reserved: i32,
}

/// The text of a cell without the quotes around it.
#[derive(Clone, Copy, Default)]
struct Cell {
    start: usize,
    end: usize,
    /// How many quotes in it are doubled. It has no others.
    doubled: usize,
}

impl Cell {
    fn decoded_len(self) -> usize {
        self.end - self.start - self.doubled
    }

    /// The decoded text in parts, each of them up to a doubled quote with the first of the two.
    fn chunks(self, src: &[u8], mut f: impl FnMut(&[u8])) {
        let mut at = self.start;
        for _ in 0..self.doubled {
            let quote = next_quote(src, at);
            f(&src[at..=quote]);
            at = quote + 2;
        }
        f(&src[at..self.end]);
    }

    fn hash(self, src: &[u8]) -> Option<u64> {
        let mut stream = WyHashStream::for_len(0, self.decoded_len());
        let mut valid = true;
        self.chunks(src, |chunk| valid &= stream.update(chunk));
        valid.then(|| stream.finish()).flatten()
    }

    fn equals(self, src: &[u8], expected: &[u8]) -> bool {
        self.decoded_len() == expected.len() && DecodedBytes::new(self, src).eq(expected.iter().copied())
    }

    fn equals_cell(self, src: &[u8], other: Cell) -> bool {
        self.decoded_len() == other.decoded_len() && DecodedBytes::new(self, src).eq(DecodedBytes::new(other, src))
    }

    /// Write the decoded text to `dst` and give the place after it.
    ///
    /// # Safety
    /// `dst` has room up to `dst_end`, and that is enough for the decoded text. What is there behind
    /// the text may be overwritten.
    unsafe fn copy_decoded(self, src: &[u8], dst: *mut u8, dst_end: *mut u8) -> *mut u8 {
        let (mut from, mut to) = (self.start, dst);
        while from < self.end {
            // A block is copied as a whole where there is room for it. What it has behind a doubled
            // quote or the cell is written again or is behind the text.
            if let Some(block) = src.get(from..).and_then(|rest| rest.first_chunk::<16>())
                && dst_end.addr() - to.addr() >= block.len()
            {
                unsafe { ptr::copy_nonoverlapping(block.as_ptr(), to, block.len()) };
                let clean = before_quote(block);
                if clean < block.len() {
                    to = unsafe { to.add(clean + 1) };
                    from += clean + 2;
                    continue;
                }
            }
            // Up to the first of two quotes, or to the end of the cell.
            let quote = next_quote(src, from);
            let run = &src[from..self.end.min(quote + 1)];
            unsafe { ptr::copy_nonoverlapping(run.as_ptr(), to, run.len()) };
            to = unsafe { to.add(run.len()) };
            from = quote + 2;
        }
        unsafe { dst.add(self.decoded_len()) }
    }
}

struct DecodedBytes<'a> {
    src: &'a [u8],
    pos: usize,
    end: usize,
}

impl<'a> DecodedBytes<'a> {
    fn new(cell: Cell, src: &'a [u8]) -> Self {
        Self { src, pos: cell.start, end: cell.end }
    }
}

impl Iterator for DecodedBytes<'_> {
    type Item = u8;

    fn next(&mut self) -> Option<Self::Item> {
        let byte = *self.src.get(self.pos..self.end)?.first()?;
        self.pos += if byte == b'"' { 2 } else { 1 };
        Some(byte)
    }
}

struct Parser<'a> {
    src: &'a [u8],
    pos: usize,
    crlf: bool,
}

/// How many bits of the word of [`marks`] stand for a byte.
const MARK_BITS: u32 = if cfg!(target_arch = "aarch64") { 4 } else { 1 };

/// A word whose lowest set bit is that of the first byte equal to one of `needles`. It is zero
/// where there is none.
#[inline(always)]
fn marks<const N: usize>(block: &[u8; 16], needles: [u8; N]) -> u64 {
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

/// The byte of the lowest set bit of [`marks`].
#[inline(always)]
fn first_mark(marks: u64) -> usize {
    usize::try_from(marks.trailing_zeros() / MARK_BITS).unwrap_or(0)
}

/// The first of `needles` in up to four pairs of blocks, or how many bytes these have. No branch is
/// taken on the block of a pair.
#[inline(always)]
fn blocks<const N: usize>(input: &[u8], needles: [u8; N]) -> Result<usize, usize> {
    let mut searched = 0;
    for pair in input.as_chunks::<16>().0.as_chunks::<2>().0.iter().take(4) {
        let [first, second] = pair.map(|block| marks(&block, needles));
        if first | second != 0 {
            let (marks, before) = if first != 0 { (first, 0) } else { (second, 16) };
            return Ok(searched + before + first_mark(marks));
        }
        searched += 32;
    }
    Err(searched)
}

/// How many bytes of a block are before its first quote: sixteen where there is none. This is by
/// words, because the place of the next look waits for it.
#[inline(always)]
fn before_quote(block: &[u8; 16]) -> usize {
    const ONES: u64 = 0x0101_0101_0101_0101;
    let look = |word: Option<&[u8; 8]>| {
        let different = word.map_or(0, |word| u64::from_le_bytes(*word)) ^ (ONES * u64::from(b'"'));
        // A borrow can only mark bytes above an equal one, so the lowest mark is always exact.
        different.wrapping_sub(ONES) & !different & (ONES << 7)
    };
    let (words, _) = block.as_chunks::<8>();
    let (first, second) = (look(words.first()), look(words.get(1)));
    json_number::before_mark_of_two(first, second)
}

/// The first quote from `at` on, or the end of the text.
#[inline(always)]
fn next_quote(src: &[u8], at: usize) -> usize {
    #[inline(never)]
    fn far(src: &[u8], at: usize) -> usize {
        let rest = src.get(at..).unwrap_or_default();
        match blocks(rest, [b'"']) {
            Ok(index) => at + index,
            Err(searched) => memchr::memchr(b'"', &rest[searched..]).map_or(src.len(), |index| at + searched + index),
        }
    }
    match src.get(at..).and_then(|rest| rest.first_chunk()).map(before_quote) {
        Some(clean @ 0..16) => at + clean,
        Some(_) => far(src, at + 16),
        None => far(src, at),
    }
}

/// The first comma, line break or quote from `at` on, or the end of the text.
#[inline(always)]
fn next_unquoted_boundary(src: &[u8], at: usize) -> usize {
    let rest = src.get(at..).unwrap_or_default();
    if let Some(block) = rest.first_chunk() {
        let marks = marks(block, [b',', b'\r', b'\n', b'"']);
        if marks != 0 {
            return at + first_mark(marks);
        }
        return unquoted_boundary_far(src, at + 16);
    }
    unquoted_boundary_far(src, at)
}

#[inline(never)]
fn unquoted_boundary_far(src: &[u8], mut at: usize) -> usize {
    let rest = src.get(at..).unwrap_or_default();
    match blocks(rest, [b',', b'\r', b'\n', b'"']) {
        Ok(index) => return at + index,
        Err(searched) => at += searched,
    }
    // Bound lookahead when an invalid quote precedes a distant separator (or vice versa).
    for chunk in src[at..].chunks(256) {
        let delimiter = memchr::memchr3(b',', b'\r', b'\n', chunk).unwrap_or(chunk.len());
        if let Some(quote) = memchr::memchr(b'"', &chunk[..delimiter]) {
            return at + quote;
        }
        at += delimiter;
        if delimiter < chunk.len() { return at; }
    }
    src.len()
}

impl<'a> Parser<'a> {
    fn new(src: &'a [u8], crlf: bool) -> Self {
        Self { src, pos: if src.starts_with(&[0xef, 0xbb, 0xbf]) { 3 } else { 0 }, crlf }
    }

    /// The place after the selected line ending at `pos`. A lone or another line ending, and text
    /// behind a quoted cell, are errors.
    #[inline(always)]
    fn after_eol(&self, pos: usize) -> Result<usize, i32> {
        match (self.crlf, self.src.get(pos), self.src.get(pos + 1)) {
            (false, Some(b'\n'), _) => Ok(pos + 1),
            (true, Some(b'\r'), Some(b'\n')) => Ok(pos + 2),
            _ => Err(STATUS_INVALID),
        }
    }

    /// Parses one record. `visit` gets the number of each cell and the place where it starts, and
    /// gives the place where it ends. A trailing line ending does not synthesize an extra empty
    /// record.
    #[inline(always)]
    fn record(&mut self, mut visit: impl FnMut(&Self, usize, usize) -> Result<usize, i32>) -> Result<Option<usize>, i32> {
        let src = self.src;
        let mut pos = self.pos;
        if pos == src.len() {
            return Ok(None);
        }
        let mut ordinal = 0usize;
        loop {
            pos = visit(self, ordinal, pos)?;
            ordinal = ordinal.checked_add(1).ok_or(STATUS_INVALID)?;
            if src.get(pos) == Some(&b',') {
                pos += 1;
                continue;
            }
            self.pos = if pos < src.len() { self.after_eol(pos)? } else { pos };
            return Ok(Some(ordinal));
        }
    }

    /// The cell which starts at `pos` and the place after it.
    #[inline(always)]
    fn cell(&self, mut pos: usize) -> Result<(Cell, usize), i32> {
        let src = self.src;
        if src.get(pos) == Some(&b'"') {
            pos += 1;
            let start = pos;
            let mut doubled = 0;
            loop {
                pos = next_quote(src, pos);
                if pos == src.len() { return Err(STATUS_INVALID); }
                if src.get(pos + 1) == Some(&b'"') {
                    doubled += 1;
                    pos += 2;
                    continue;
                }
                return Ok((Cell { start, end: pos, doubled }, pos + 1));
            }
        }
        // A line break which is not the selected one is an error behind the cell.
        let end = next_unquoted_boundary(src, pos);
        if src.get(end) == Some(&b'"') {
            return Err(STATUS_INVALID);
        }
        Ok((Cell { start: pos, end, doubled: 0 }, end))
    }
}

fn field_shape(tag: i32) -> Option<(u32, bool, usize)> {
    let bits = u32::try_from(tag).ok()?;
    let signed = bits >> 16;
    let kind = (bits >> 8) & 0xff;
    let width = usize::try_from(bits & 0xff).ok()?;
    if bits & 0xff00_0000 != 0 || signed > 1 {
        return None;
    }
    match (kind, width, signed) {
        (KIND_INT, 1 | 2 | 4 | 8, 0 | 1)
        | (KIND_BOOL, 1, 0)
        | (KIND_FLOAT, 4 | 8, 0)
        | (KIND_STR, 16, 0)
        | (KIND_CHAR, 4, 0) => Some((kind, signed != 0, width)),
        _ => None,
    }
}

fn field_width(tag: i32) -> Option<usize> {
    field_shape(tag).map(|(_, _, width)| width)
}

/// The first `len` entries of a table on the stack, all zero. The rest is not touched.
fn zeroed<T: Copy + Default, const N: usize>(table: &mut [mem::MaybeUninit<T>; N], len: usize) -> &mut [T] {
    let Some(part) = table.get_mut(..len) else { align_rt_alloc_size_fail() };
    part.fill(mem::MaybeUninit::new(T::default()));
    // SAFETY: each entry of it was just written.
    unsafe { part.assume_init_mut() }
}

/// The place of a hash in a table whose length is a power of two.
fn header_slot(hash: u64, table: &[u16]) -> usize {
    usize::try_from(hash & 0xffff).unwrap_or(0) & (table.len() - 1)
}

/// The descriptor of a physical column, if the target has one.
#[inline(always)]
fn selected_field(selected: &[u16], ordinal: usize) -> Option<usize> {
    usize::from(*selected.get(ordinal)?).checked_sub(1)
}

fn source_identifier(bytes: &[u8]) -> bool {
    let Some((&first, rest)) = bytes.split_first() else { return false };
    if !(first == b'_' || first.is_ascii_alphabetic())
        || !rest.iter().all(|b| *b == b'_' || b.is_ascii_alphanumeric())
    {
        return false;
    }
    !matches!(bytes,
        b"as" | b"arena" | b"break" | b"else" | b"extern" | b"false" | b"fn" | b"if" |
        b"import" | b"loop" | b"match" | b"module" | b"mut" | b"pub" | b"return" |
        b"task_group" | b"template" | b"true" | b"unsafe")
}

fn descriptor_name(field: &CsvField) -> Result<&[u8], i32> {
    let n = safe_len(field.name_len).map_err(|()| STATUS_BAD_ABI)?;
    if n == 0 || field.name_ptr.is_null() || n > isize::MAX.unsigned_abs() {
        return Err(STATUS_BAD_ABI);
    }
    let start = field.name_ptr.addr();
    start.checked_add(n).filter(|end| *end >= start).ok_or(STATUS_BAD_ABI)?;
    Ok(unsafe { slice::from_raw_parts(field.name_ptr, n) })
}

fn validate_descriptors(fields: &[CsvField]) -> Result<(), i32> {
    for field in fields {
        #[cfg(test)]
        probe_update(|probe| probe.descriptors += 1);
        let name = descriptor_name(field)?;
        if !source_identifier(name) || wyhash(name, 0) != field.name_hash { return Err(STATUS_BAD_ABI); }
        if field_width(field.tag).is_none() { return Err(STATUS_BAD_ABI); }
        if field.reserved != 0 { return Err(STATUS_BAD_ABI); }
    }
    Ok(())
}

fn decoded_ascii(cell: Cell, src: &[u8]) -> Option<&[u8]> {
    (cell.doubled == 0).then(|| &src[cell.start..cell.end])
}

/// `-?[0-9]+(.[0-9]+)?([eE][+-]?[0-9]+)?`. Every such text has a value: conversion rounds overflow to
/// infinity.
fn float_shape(bytes: &[u8]) -> bool {
    // Consume a nonempty run of digits.
    fn digits(bytes: &[u8]) -> Option<&[u8]> {
        let end = bytes.iter().position(|byte| !byte.is_ascii_digit()).unwrap_or(bytes.len());
        (end > 0).then(|| &bytes[end..])
    }
    let shape = || {
        let mut rest = digits(bytes.strip_prefix(b"-").unwrap_or(bytes))?;
        if let Some(fraction) = rest.strip_prefix(b".") {
            rest = digits(fraction)?;
        }
        if let [b'e' | b'E', exponent @ ..] = rest {
            rest = digits(match exponent { [b'+' | b'-', digits @ ..] => digits, _ => exponent })?;
        }
        Some(rest.is_empty())
    };
    shape() == Some(true)
}

/// The value of a nonempty run of ASCII digits, or `None` for another byte or a value above `u64`.
/// Lengths vary from cell to cell, so a short group is widened instead of read by digit.
fn parse_digits(mut digits: &[u8]) -> Option<u64> {
    const SCALES: [u64; 8] = [1, 10, 100, 1_000, 10_000, 100_000, 1_000_000, 10_000_000];
    if digits.is_empty() { return None; }
    if digits.len() > 19 {
        let first = digits.iter().position(|&byte| byte != b'0').unwrap_or(digits.len());
        digits = &digits[first..];
    }
    // Every 19-digit magnitude fits u64. Only a twentieth digit can overflow.
    let (digits, last) = match digits.split_at_checked(19) {
        Some((digits, &[last])) if last.is_ascii_digit() => (digits, Some(last)),
        Some((_, [_, ..])) => return None,
        _ => (digits, None),
    };
    let mut value = 0u64;
    let (groups, tail) = digits.as_chunks::<8>();
    for &group in groups {
        value = value * 100_000_000 + eight_decimal_digits(group)?;
    }
    if !tail.is_empty() {
        let word = match (tail.first_chunk::<4>(), tail.last_chunk::<4>()) {
            // Both halves hold the same bytes where they overlap.
            (Some(first), Some(last)) => {
                u64::from(u32::from_le_bytes(*first)) | u64::from(u32::from_le_bytes(*last)) << (8 * (tail.len() - 4))
            }
            _ => tail.iter().rev().fold(0, |word, &byte| word << 8 | u64::from(byte)),
        };
        let missing = 8 * (8 - tail.len());
        let group = word << missing | 0x3030_3030_3030_3030 >> (64 - missing);
        value = value * SCALES[tail.len()] + eight_decimal_digits(group.to_le_bytes())?;
    }
    match last {
        Some(last) => value.checked_mul(10)?.checked_add(u64::from(last - b'0')),
        None => Some(value),
    }
}

/// The bits of an integer in the low `width` bytes.
fn parse_integer(bytes: &[u8], signed: bool, width: usize) -> Option<u64> {
    let digits = bytes.strip_prefix(b"-").filter(|_| signed);
    let magnitude = parse_digits(digits.unwrap_or(bytes))?;
    let mask = u64::MAX >> (64 - width * 8);
    let limit = match (signed, digits) {
        (false, _) => mask,
        (true, None) => mask >> 1,
        (true, Some(_)) => (mask >> 1) + 1,
    };
    let value = if digits.is_some() { magnitude.wrapping_neg() } else { magnitude };
    (magnitude <= limit).then_some(value & mask)
}

/// The parts of a tag which [`field_shape`] has checked.
#[inline(always)]
fn known_shape(tag: i32) -> (u32, bool, usize) {
    let [width, kind, signed, _] = tag.to_le_bytes();
    (u32::from(kind), signed != 0, usize::from(width))
}

/// Whether a cell without quotes ends at `at`, or an error follows it.
#[inline(always)]
fn ends_cell(src: &[u8], at: usize) -> bool {
    matches!(src.get(at), None | Some(b',' | b'\r' | b'\n'))
}

/// The boolean which starts at `start` and the place after it. No branch is taken on the value,
/// which has no pattern.
#[inline(always)]
fn boolean(src: &[u8], start: usize) -> Option<(bool, usize)> {
    let word = u64::from_le_bytes(*src.get(start..)?.first_chunk()?);
    let yes = word & 0xffff_ffff == u64::from(u32::from_le_bytes(*b"true"));
    let no = word & 0xff_ffff_ffff == u64::from_le_bytes(*b"false\0\0\0");
    (yes | no).then_some((yes, start + 5 - usize::from(yes)))
}

/// The end of a cell whose number ends at `end`. `None` where the cell goes on.
#[inline(always)]
fn after_number<const QUOTED: bool>(src: &[u8], end: usize) -> Option<usize> {
    if QUOTED && src.get(end) != Some(&b'"') {
        return None;
    }
    let end = end + usize::from(QUOTED);
    ends_cell(src, end).then_some(end)
}

/// The end of the cell which starts at `start` and is a number or a boolean. `None` where the text
/// has to be looked at as a cell: it may be such a value or none.
#[inline(always)]
fn number_end(src: &[u8], start: usize, shape: (u32, bool, usize)) -> Option<usize> {
    // Out of line, so that the place of a number without quotes does not wait for its first byte.
    #[inline(never)]
    fn quoted(src: &[u8], start: usize, shape: (u32, bool, usize)) -> Option<usize> {
        (src.get(start) == Some(&b'"')).then(|| number_end_at::<true>(src, start + 1, shape))?
    }
    number_end_at::<false>(src, start, shape).or_else(|| quoted(src, start, shape))
}

#[inline(always)]
fn number_end_at<const QUOTED: bool>(src: &[u8], start: usize, (kind, signed, width): (u32, bool, usize)) -> Option<usize> {
    let end = match kind {
        KIND_INT if signed || src.get(start) != Some(&b'-') => {
            // Fewer digits than the largest value of the width has are always in its range.
            let end = match width {
                1 => json_number::byte_end(src, start, if signed { 127 } else { 255 }),
                2 => json_number::digits_end(src, start, 4),
                4 => json_number::digits_end(src, start, 9),
                _ => json_number::digits_end(src, start, 18),
            };
            match end {
                Some(end) => end,
                None if !QUOTED && src.get(start) == Some(&b'"') => return None,
                None => json_number::integer(src, start, width, signed)?.1,
            }
        }
        KIND_FLOAT => json_number::float_end(src, start)?,
        KIND_BOOL => boolean(src, start)?.1,
        _ => return None,
    };
    after_number::<QUOTED>(src, end)
}

/// Read the number or the boolean which is the cell at `start` into `dst` and give the end of the
/// cell. `None` as for [`number_end`].
///
/// # Safety
/// `dst` has room for a value of the shape.
#[inline(always)]
unsafe fn read_number(src: &[u8], start: usize, shape: (u32, bool, usize), dst: *mut u8) -> Option<usize> {
    #[inline(never)]
    unsafe fn quoted(src: &[u8], start: usize, shape: (u32, bool, usize), dst: *mut u8) -> Option<usize> {
        (src.get(start) == Some(&b'"')).then(|| unsafe { read_number_at::<true>(src, start + 1, shape, dst) })?
    }
    unsafe { read_number_at::<false>(src, start, shape, dst).or_else(|| quoted(src, start, shape, dst)) }
}

/// # Safety
/// As for [`read_number`].
#[inline(always)]
unsafe fn read_number_at<const QUOTED: bool>(src: &[u8], start: usize, (kind, signed, width): (u32, bool, usize), dst: *mut u8) -> Option<usize> {
    let end = match (kind, width) {
        (KIND_INT, _) if signed || src.get(start) != Some(&b'-') => {
            let (value, end) = json_number::integer(src, start, width, signed)?;
            // The low bytes of the value, in the order of the target.
            let [a, b, c, d, ..] = value.to_le_bytes();
            unsafe {
                match width {
                    1 => *dst = a,
                    2 => ptr::write_unaligned(dst.cast(), u16::from_le_bytes([a, b])),
                    4 => ptr::write_unaligned(dst.cast(), u32::from_le_bytes([a, b, c, d])),
                    _ => ptr::write_unaligned(dst.cast(), value),
                }
            }
            end
        }
        (KIND_FLOAT, 4) => {
            let (value, end) = json_number::read::<f32>(src, start)?;
            unsafe { ptr::write_unaligned(dst.cast(), value) };
            end
        }
        (KIND_FLOAT, 8) => {
            let (value, end) = json_number::read::<f64>(src, start)?;
            unsafe { ptr::write_unaligned(dst.cast(), value) };
            end
        }
        (KIND_BOOL, _) => {
            let (value, end) = boolean(src, start)?;
            unsafe { *dst = u8::from(value) };
            end
        }
        _ => return None,
    };
    after_number::<QUOTED>(src, end)
}

/// Whether a cell holds a value of a field which is no text.
fn validate_cell(cell: Cell, src: &[u8], field: &CsvField) -> bool {
    let Some((kind, signed, width)) = field_shape(field.tag) else { return false };
    let Some(bytes) = decoded_ascii(cell, src) else {
        return kind == KIND_CHAR && cell.decoded_len() == 1;
    };
    match kind {
        KIND_INT => parse_integer(bytes, signed, width).is_some(),
        KIND_BOOL => matches!(bytes, b"true" | b"false"),
        KIND_FLOAT => float_shape(bytes),
        KIND_CHAR => str::from_utf8(bytes).ok().and_then(|s| { let mut chars = s.chars(); let one = chars.next()?; chars.next().is_none().then_some(one) }).is_some(),
        _ => false,
    }
}

unsafe fn write_cell(cell: Cell, src: &[u8], field: &CsvField, dst: *mut u8, text: &mut (*mut u8, *mut u8)) -> Option<()> {
    let (kind, signed, width) = field_shape(field.tag)?;
    match kind {
        KIND_INT => {
            let value = parse_integer(decoded_ascii(cell, src)?, signed, width)?;
            match width {
                1 => unsafe { ptr::write(dst, u8::try_from(value).ok()?) },
                2 => unsafe { ptr::write_unaligned(dst.cast::<u16>(), u16::try_from(value).ok()?) },
                4 => unsafe { ptr::write_unaligned(dst.cast::<u32>(), u32::try_from(value).ok()?) },
                8 => unsafe { ptr::write_unaligned(dst.cast::<u64>(), value) },
                _ => return None,
            }
        }
        KIND_BOOL => unsafe { *dst = u8::from(decoded_ascii(cell, src)? == b"true") },
        KIND_FLOAT => {
            let bytes = decoded_ascii(cell, src)?;
            match width {
                4 => unsafe { ptr::write_unaligned(dst.cast::<f32>(), json_number::rounded(bytes)) },
                8 => unsafe { ptr::write_unaligned(dst.cast::<f64>(), json_number::rounded(bytes)) },
                _ => return None,
            }
        }
        KIND_STR => {
            let len = cell.decoded_len();
            let data = if cell.doubled > 0 {
                let start = text.0;
                text.0 = unsafe { cell.copy_decoded(src, start, text.1) };
                start.cast_const()
            } else {
                unsafe { src.as_ptr().add(cell.start) }
            };
            unsafe { ptr::write_unaligned(dst.cast::<AlignStr>(), AlignStr { ptr: data, len: i64::try_from(len).ok()? }) };
        }
        KIND_CHAR => {
            let value = if cell.doubled > 0 {
                if cell.decoded_len() != 1 { return None; }
                u32::from(b'"')
            } else {
                let s = str::from_utf8(&src[cell.start..cell.end]).ok()?;
                let mut chars = s.chars();
                let one = chars.next()?;
                if chars.next().is_some() { return None; }
                u32::from(one)
            };
            unsafe { ptr::write_unaligned(dst.cast::<u32>(), value) };
        }
        _ => return None,
    }
    Some(())
}

fn column_layout(fields: &[CsvField], rows: usize) -> Option<(usize, usize)> {
    let mut off = 0usize;
    let mut max_align = 1usize;
    for (index, field) in fields.iter().enumerate() {
        let width = field_width(field.tag)?;
        off = soa_column_start(off, width, index == 0)?;
        off = off.checked_add(rows.checked_mul(width)?)?;
        max_align = max_align.max(width);
    }
    Some((off, max_align))
}

unsafe fn checked_slice<'a, T>(raw: *const T, count: i64) -> Result<&'a [T], i32> {
    let n = safe_len(count).map_err(|()| STATUS_BAD_ABI)?;
    if n == 0 || raw.is_null() || !raw.addr().is_multiple_of(mem::align_of::<T>()) {
        return Err(STATUS_BAD_ABI);
    }
    let bytes = n.checked_mul(mem::size_of::<T>()).filter(|n| *n <= isize::MAX.unsigned_abs()).ok_or(STATUS_BAD_ABI)?;
    raw.addr().checked_add(bytes).ok_or(STATUS_BAD_ABI)?;
    Ok(unsafe { slice::from_raw_parts(raw, n) })
}

/// Which field each cell of a record is for.
struct Source<'a> {
    fields: &'a [CsvField],
    /// The number of the field plus one for each column of a source with a header.
    selected: Option<&'a [u16]>,
    columns: usize,
}

impl<'a> Source<'a> {
    /// The field of a cell and its number, or `None` for a column which is not selected.
    #[inline(always)]
    fn field(&self, ordinal: usize) -> Result<Option<(usize, &'a CsvField)>, i32> {
        let index = match self.selected {
            Some(selected) => match selected_field(selected, ordinal) { Some(index) => index, None => return Ok(None) },
            None => ordinal,
        };
        Ok(Some((index, self.fields.get(index).ok_or(STATUS_INVALID)?)))
    }
}

/// The number of rows and the bytes of all texts with doubled quotes.
#[inline(never)]
fn count_rows(mut parser: Parser, source: &Source, max_rows: i64) -> Result<(usize, usize), i32> {
    let src = parser.src;
    let mut rows = 0usize;
    let mut normalized = 0usize;
    loop {
        let columns = parser.record(|parser, ordinal, start| {
            let Some((_, field)) = source.field(ordinal)? else { return Ok(parser.cell(start)?.1) };
            let shape = known_shape(field.tag);
            #[cfg(test)]
            probe_update(|probe| probe.conversions += 1);
            if shape.0 == KIND_STR {
                let (cell, end) = parser.cell(start)?;
                if cell.doubled > 0 {
                    normalized = normalized.checked_add(cell.decoded_len()).ok_or(STATUS_LIMIT)?;
                }
                return Ok(end);
            }
            if let Some(end) = number_end(src, start, shape) {
                return Ok(end);
            }
            let (cell, end) = parser.cell(start)?;
            validate_cell(cell, src, field).then_some(end).ok_or(STATUS_INVALID)
        })?;
        let Some(columns) = columns else { return Ok((rows, normalized)) };
        if columns != source.columns { return Err(STATUS_INVALID); }
        if i64::try_from(rows).map_or(true, |n| n >= max_rows) { return Err(STATUS_LIMIT); }
        rows = rows.checked_add(1).ok_or(STATUS_LIMIT)?;
    }
}

/// Write the rows which [`count_rows`] has checked. `None` where a row is not as it was then.
///
/// # Safety
/// `base` begins the columns of `column_layout` for `rows` rows, whose places are `offsets` for a
/// source with a header. `text` begins the place for the texts with doubled quotes and ends it.
#[inline(never)]
unsafe fn fill_rows(mut parser: Parser, source: &Source, offsets: &[usize], rows: usize, base: *mut u8, mut text: (*mut u8, *mut u8)) -> Option<()> {
    let src = parser.src;
    for row in 0..rows {
        // The columns of a source without a header come in order. The sums are those of
        // `column_layout`.
        let mut absent_off = 0usize;
        let columns = parser.record(|parser, ordinal, start| {
            let Some((index, field)) = source.field(ordinal)? else { return Ok(parser.cell(start)?.1) };
            let shape = known_shape(field.tag);
            let width = shape.2;
            let col = if source.selected.is_some() {
                *offsets.get(index).ok_or(STATUS_BAD_ABI)?
            } else {
                let current = soa_column_start(absent_off, width, ordinal == 0).ok_or(STATUS_BAD_ABI)?;
                absent_off = current + rows * width;
                current
            };
            let dst = unsafe { base.add(col + row * width) };
            if let Some(end) = unsafe { read_number(src, start, shape, dst) } {
                return Ok(end);
            }
            let (cell, end) = parser.cell(start)?;
            unsafe { write_cell(cell, src, field, dst, &mut text) }.ok_or(STATUS_BAD_ABI)?;
            Ok(end)
        });
        if columns != Ok(Some(source.columns)) {
            return None;
        }
    }
    (parser.pos == src.len() && text.0 == text.1).then_some(())
}

/// Typed RFC-4180 CSV direct-fill entry point. Validation and counting complete before the sole
/// arena allocation; pass two only writes values already proven valid.
///
/// # Safety
/// Raw arguments must satisfy the private compiler/runtime ABI documented by A123.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_csv_decode_soa_v1(
    input: *const u8,
    input_len: i64,
    fields: *const CsvField,
    n_fields: i64,
    arena: *mut Arena,
    header: i32,
    line_ending: i32,
    max_rows: i64,
    out: *mut AlignStr,
) -> i32 {
    if out.is_null() || !out.addr().is_multiple_of(mem::align_of::<AlignStr>()) || arena.is_null()
        || !arena.addr().is_multiple_of(mem::align_of::<Arena>())
    {
        return STATUS_BAD_ABI;
    }
    unsafe { ptr::write(out, AlignStr { ptr: ptr::null(), len: 0 }) };
    if !matches!(header, HEADER_PRESENT | HEADER_ABSENT) || !matches!(line_ending, EOL_CRLF | EOL_LF) || max_rows < 0 {
        return STATUS_INVALID;
    }
    let fields = match unsafe { checked_slice(fields, n_fields) } { Ok(v) => v, Err(e) => return e };
    if let Err(e) = validate_descriptors(fields) { return e; }
    let input_len = match safe_len(input_len) { Ok(n) => n, Err(()) => return STATUS_BAD_ABI };
    if input_len > 0 && input.is_null() { return STATUS_BAD_ABI; }
    if input.addr().checked_add(input_len).is_none() { return STATUS_BAD_ABI; }
    let src = if input_len == 0 { &[][..] } else { unsafe { slice::from_raw_parts(input, input_len) } };
    if !validate_utf8(src) { return STATUS_BAD_ABI; }

    // The tables are initialized for present columns only. Two of them hold a number plus one, which
    // fits because it is at most `HEADER_CAP`; zero is a free entry.
    let mut physical = [const { mem::MaybeUninit::<Cell>::uninit() }; HEADER_CAP];
    let mut hashes = [const { mem::MaybeUninit::<u64>::uninit() }; HEADER_CAP];
    let mut header_table = [const { mem::MaybeUninit::<u16>::uninit() }; HEADER_TABLE_CAP];
    let mut selected = [const { mem::MaybeUninit::<u16>::uninit() }; HEADER_CAP];
    let mut offsets = [const { mem::MaybeUninit::<usize>::uninit() }; HEADER_CAP];
    let mut source = Source { fields, selected: None, columns: fields.len() };
    let mut parser = Parser::new(src, line_ending == EOL_CRLF);
    if header == HEADER_PRESENT {
        let header_count = match parser.record(|parser, ordinal, start| {
            let slot = physical.get_mut(ordinal).ok_or(STATUS_LIMIT)?;
            let (cell, end) = parser.cell(start)?;
            slot.write(cell);
            Ok(end)
        }) {
            Ok(Some(n)) => n,
            Ok(None) => return STATUS_INVALID,
            Err(e) => return e,
        };
        // SAFETY: a successful record visits the ordinals below its column count in order.
        let physical = unsafe { physical[..header_count].assume_init_ref() };
        // At most half of it is used, so each search ends at a free entry.
        let header_table = zeroed(&mut header_table, (2 * header_count).next_power_of_two());
        for i in 0..header_count {
            if physical[i].decoded_len() == 0 { return STATUS_INVALID; }
            let hash = match physical[i].hash(src) { Some(h) => h, None => return STATUS_INVALID };
            hashes[i].write(hash);
            let mut slot = header_slot(hash, header_table);
            loop {
                let Some(prior) = usize::from(header_table[slot]).checked_sub(1) else {
                    header_table[slot] = u16::try_from(i + 1).unwrap_or_else(|_| align_rt_alloc_size_fail());
                    break;
                };
                // SAFETY: the table holds only ordinals whose hash was written before.
                if hash == unsafe { hashes[prior].assume_init() } {
                    #[cfg(test)]
                    probe_update(|probe| probe.header_comparisons += 1);
                    if physical[i].equals_cell(src, physical[prior]) {
                        return STATUS_INVALID;
                    }
                }
                slot = (slot + 1) & (header_table.len() - 1);
            }
        }
        if fields.len() > HEADER_CAP { return STATUS_INVALID; }
        let selected = zeroed(&mut selected, header_count);
        for (field_index, field) in fields.iter().enumerate() {
            let name = match descriptor_name(field) { Ok(v) => v, Err(e) => return e };
            let mut slot = header_slot(field.name_hash, header_table);
            let found = loop {
                let Some(candidate) = usize::from(header_table[slot]).checked_sub(1) else {
                    break None;
                };
                // SAFETY: the table holds only ordinals whose hash was written before.
                if unsafe { hashes[candidate].assume_init() } == field.name_hash {
                    #[cfg(test)]
                    probe_update(|probe| probe.header_comparisons += 1);
                    if physical[candidate].equals(src, name) {
                        break Some(candidate);
                    }
                }
                slot = (slot + 1) & (header_table.len() - 1);
            };
            let Some(found) = found else {
                return STATUS_INVALID;
            };
            selected[found] = u16::try_from(field_index + 1).unwrap_or_else(|_| align_rt_alloc_size_fail());
        }
        source = Source { fields, selected: Some(selected), columns: header_count };
    }

    let data_start = parser.pos;
    let (rows, normalized) = match count_rows(parser, &source, max_rows) { Ok(counts) => counts, Err(e) => return e };
    let (columns_bytes, align) = match column_layout(fields, rows) { Some(v) => v, None => return STATUS_LIMIT };
    let total = match columns_bytes.checked_add(normalized) { Some(n) if n <= isize::MAX.unsigned_abs() => n, _ => return STATUS_LIMIT };
    if rows == 0 { return STATUS_OK; }
    #[cfg(test)]
    probe_update(|probe| probe.allocations += 1);
    let base = unsafe { (&mut *arena).alloc_zeroed(total, align) };
    let offsets = zeroed(&mut offsets, if header == HEADER_PRESENT { fields.len() } else { 0 });
    if header == HEADER_PRESENT {
        let mut off = 0usize;
        for (index, field) in fields.iter().enumerate() {
            let width = field_width(field.tag).unwrap_or_else(|| align_rt_alloc_size_fail());
            off = soa_column_start(off, width, index == 0).unwrap_or_else(|| align_rt_alloc_size_fail());
            offsets[index] = off;
            off = off.checked_add(rows.checked_mul(width).unwrap_or_else(|| align_rt_alloc_size_fail()))
                .unwrap_or_else(|| align_rt_alloc_size_fail());
        }
    }

    let fill = Parser { src, pos: data_start, crlf: line_ending == EOL_CRLF };
    let text = unsafe { (base.add(columns_bytes), base.add(total)) };
    if unsafe { fill_rows(fill, &source, offsets, rows, base, text) }.is_none() {
        align_rt_alloc_size_fail()
    }
    unsafe { ptr::write(out, AlignStr { ptr: base.cast_const(), len: rows as i64 }) };
    STATUS_OK
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{align_rt_arena_begin, align_rt_arena_end};

    struct TestArena(*mut Arena);

    impl TestArena {
        fn new() -> Self { Self(align_rt_arena_begin()) }
    }

    impl Drop for TestArena {
        fn drop(&mut self) { unsafe { align_rt_arena_end(self.0) } }
    }

    fn field(name: &'static [u8], tag: i32) -> CsvField {
        CsvField {
            name_ptr: name.as_ptr(),
            name_len: name.len() as i64,
            name_hash: wyhash(name, 0),
            tag,
            reserved: 0,
        }
    }

    unsafe fn decode(input: &[u8], fields: &[CsvField], header: i32, eol: i32, max: i64) -> (i32, AlignStr, TestArena) {
        let arena = TestArena::new();
        let mut out = AlignStr { ptr: 1usize as *const u8, len: -1 };
        let status = unsafe {
            align_rt_csv_decode_soa_v1(
                input.as_ptr(), input.len() as i64, fields.as_ptr(), fields.len() as i64,
                arena.0, header, eol, max, &mut out,
            )
        };
        (status, out, arena)
    }

    fn reset_probe() { PROBE.with(|probe| probe.set(Probe::default())) }
    fn probe() -> Probe { PROBE.with(std::cell::Cell::get) }

    fn reference_shape(bytes: &[u8], float: bool) -> bool {
        if bytes.is_empty() { return false; }
        let mut p = usize::from(bytes[0] == b'-');
        let int_start = p;
        while p < bytes.len() && bytes[p].is_ascii_digit() { p += 1; }
        if p == int_start { return false; }
        if float && p < bytes.len() && bytes[p] == b'.' {
            p += 1;
            let frac = p;
            while p < bytes.len() && bytes[p].is_ascii_digit() { p += 1; }
            if p == frac { return false; }
        }
        if float && p < bytes.len() && matches!(bytes[p], b'e' | b'E') {
            p += 1;
            if p < bytes.len() && matches!(bytes[p], b'+' | b'-') { p += 1; }
            let exp = p;
            while p < bytes.len() && bytes[p].is_ascii_digit() { p += 1; }
            if p == exp { return false; }
        }
        p == bytes.len()
    }

    fn reference_integer(bytes: &[u8], signed: bool, width: usize) -> Option<u64> {
        if !reference_shape(bytes, false) { return None; }
        let negative = bytes[0] == b'-';
        if negative && !signed { return None; }
        let start = usize::from(bytes[0] == b'-');
        let mut magnitude = 0u128;
        for &b in &bytes[start..] {
            magnitude = magnitude.checked_mul(10)?.checked_add(u128::from(b - b'0'))?;
        }
        let bits = width * 8;
        if signed {
            let max = (1u128 << (bits - 1)) - 1;
            if negative {
                if magnitude > max + 1 { return None; }
                let value = (0u128.wrapping_sub(magnitude)) & ((1u128 << bits) - 1);
                u64::try_from(value).ok()
            } else {
                (magnitude <= max).then(|| u64::try_from(magnitude).ok()).flatten()
            }
        } else {
            let max = (1u128 << bits) - 1;
            (magnitude <= max).then(|| u64::try_from(magnitude).ok()).flatten()
        }
    }

    #[test]
    fn numeric_cells_match_the_scalar_grammar_and_ranges() {
        fn check(text: &[u8]) {
            for width in [1, 2, 4, 8] {
                for signed in [false, true] {
                    assert_eq!(parse_integer(text, signed, width), reference_integer(text, signed, width),
                        "{:?} {signed} {width}", text.escape_ascii().to_string());
                }
            }
            assert_eq!(float_shape(text), reference_shape(text, true), "{:?}", text.escape_ascii().to_string());
            if float_shape(text) {
                let text = str::from_utf8(text).unwrap();
                assert_eq!(json_number::rounded::<f64>(text.as_bytes()).to_bits(), text.parse::<f64>().unwrap().to_bits(), "{text}");
                assert_eq!(json_number::rounded::<f32>(text.as_bytes()).to_bits(), text.parse::<f32>().unwrap().to_bits(), "{text}");
            }
        }
        const ALPHABET: [u8; 8] = *b"-+.eE07:";
        for length in 0..=6 {
            for mut code in 0..8usize.pow(length) {
                let mut text = vec![0; usize::try_from(length).unwrap()];
                for byte in &mut text {
                    *byte = ALPHABET[code % 8];
                    code /= 8;
                }
                check(&text);
            }
        }
        for power in 0..=64 {
            for offset in -2i128..=2 {
                let value = (1i128 << power) + offset;
                for zeros in ["", "0", "0000000", "0000000000000000000000"] {
                    check(format!("{zeros}{value}").as_bytes());
                    check(format!("-{zeros}{value}").as_bytes());
                }
            }
        }
        // One other byte at each place of each length, with neighbours of the digits and high bytes.
        for length in 1..=22 {
            for position in 0..length {
                for byte in [b'/', b':', b' ', 0, 0x80, 0xb0, 0xff] {
                    let mut text = vec![b'1'; length];
                    text[position] = byte;
                    check(&text);
                }
            }
        }
        for text in ["1e400", "-1e400", "007.50", "-0.0", "1e-400", "00000000000000000000001.5e3", "340282350000000000000000000000000000001"] {
            check(text.as_bytes());
        }
    }

    #[test]
    fn quote_search_matches_scalar_offsets() {
        // Bytes other than a quote are all field data here, including separators and NUL.
        const ALPHABET: [u8; 4] = [b'"', b'a', b'\n', 0];
        fn check(input: &[u8]) {
            for at in 0..=input.len().min(9) {
                let found = input[at..].iter().position(|&byte| byte == b'"');
                assert_eq!(next_quote(input, at), found.map_or(input.len(), |index| at + index), "{at} {input:?}");
            }
        }
        for length in 0..=7 {
            for mut code in 0..4usize.pow(length) {
                let mut input = vec![0; usize::try_from(length).unwrap()];
                for byte in &mut input {
                    *byte = ALPHABET[code % 4];
                    code /= 4;
                }
                check(&input);
            }
        }
        for length in [7, 8, 9, 15, 16, 17, 31, 32, 33, 47, 48, 49, 63, 64, 65, 143, 144, 145, 146, 255, 65536] {
            let mut input = vec![b'x'; length];
            assert_eq!(next_quote(&input, 0), length);
            for offset in [0, 1, length / 2, length - 1] {
                input[offset] = b'"';
                assert_eq!(next_quote(&input, 0), offset);
                input[offset] = b'x';
            }
        }
    }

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
                    assert_eq!(before_quote(&block), first(b"\"").unwrap_or(16), "{block:?}");
                }
            }
        }
        assert_eq!(marks(&[b'x'; 16], *b",\r\n\""), 0);
    }

    #[test]
    fn unquoted_search_matches_first_special_byte() {
        const ALPHABET: [u8; 6] = [b',', b'\r', b'\n', b'"', b'x', 0];
        let special = |byte: &u8| ALPHABET[..4].contains(byte);
        for length in 0..=6 {
            for mut code in 0..6usize.pow(length) {
                let mut input = vec![0; usize::try_from(length).unwrap()];
                for byte in &mut input {
                    *byte = ALPHABET[code % 6];
                    code /= 6;
                }
                for at in 0..=input.len() {
                    let found = input[at..].iter().position(special);
                    assert_eq!(next_unquoted_boundary(&input, at), found.map_or(input.len(), |index| at + index), "{at} {input:?}");
                }
            }
        }
        let offsets = [0, 1, 7, 8, 9, 15, 16, 17, 31, 32, 33, 47, 48, 49, 143, 144, 145, 255, 256, 399, 400, 401, 511, 512, 65535];
        let mut input = vec![b'x'; 65536];
        assert_eq!(next_unquoted_boundary(&input, 0), input.len());
        for &left in &offsets {
            for &first in &ALPHABET[..4] {
                input[left] = first;
                assert_eq!(next_unquoted_boundary(&input, 0), left);
                for &right in offsets.iter().filter(|&&right| right > left) {
                    for &second in &ALPHABET[..4] {
                        input[right] = second;
                        assert_eq!(next_unquoted_boundary(&input, 0), left);
                    }
                    input[right] = b'x';
                }
                input[left] = b'x';
            }
        }
        for length in [7, 8, 9, 15, 16, 17, 31, 32, 33, 47, 48, 49, 143, 144, 145, 399, 400, 401, 65536] {
            assert_eq!(next_unquoted_boundary(&input[..length], 0), length);
        }
    }

    /// What a cell visitor has seen of one record: number, start, end and doubled quotes.
    type Cells = Vec<(usize, usize, usize, usize)>;

    fn record_cells(parser: &mut Parser) -> (Result<Option<usize>, i32>, Cells) {
        let mut cells = Vec::new();
        let status = parser.record(|parser, ordinal, start| {
            let (cell, end) = parser.cell(start)?;
            cells.push((ordinal, cell.start, cell.end, cell.doubled));
            Ok(end)
        });
        (status, cells)
    }

    #[test]
    fn unquoted_record_spans_and_refusals_cross_search_boundaries() {
        for length in [1, 15, 16, 17, 255, 256, 271, 272, 273, 65536] {
            for crlf in [false, true] {
                let ending = if crlf { b"\r\n".as_slice() } else { b"\n".as_slice() };
                for suffix in [b"".as_slice(), b",", b",tail", ending] {
                    let mut input = vec![b'x'; length];
                    input[length / 2] = 0;
                    input.extend_from_slice(suffix);
                    let mut parser = Parser::new(&input, crlf);
                    let mut expected = vec![(0, 0, length, 0)];
                    if suffix.starts_with(b",") { expected.push((1, length + 1, input.len(), 0)); }
                    assert_eq!(record_cells(&mut parser), (Ok(Some(expected.len())), expected));
                    assert_eq!(parser.pos, input.len());
                    assert_eq!(record_cells(&mut parser), (Ok(None), vec![]), "no phantom final record");
                }
                let wrong_ending = if crlf { b"\n".as_slice() } else { b"\r\n".as_slice() };
                for (suffix, visited) in [(b"\"tail\n".as_slice(), false), (b"\r", true), (b"\rx", true), (wrong_ending, true)] {
                    let mut input = vec![b'x'; length];
                    input.extend_from_slice(suffix);
                    let cells = if visited { vec![(0, 0, length, 0)] } else { vec![] };
                    assert_eq!(record_cells(&mut Parser::new(&input, crlf)), (Err(STATUS_INVALID), cells));
                }
            }
        }
    }

    #[test]
    fn quoted_record_spans_and_refusals_cross_search_boundaries() {
        for length in [0, 1, 15, 16, 17, 31, 32, 33, 63, 64, 65, 65536] {
            for crlf in [false, true] {
                let ending = if crlf { b"\r\n".as_slice() } else { b"\n".as_slice() };
                for doubled in 0..3 {
                    let mut input = vec![b'"'];
                    input.extend(std::iter::repeat_n(b'x', length));
                    for _ in 0..doubled { input.extend_from_slice(b"\"\"\r\n,\0"); }
                    let end = input.len();
                    input.extend_from_slice(b"\",tail");
                    input.extend_from_slice(ending);
                    let mut parser = Parser::new(&input, crlf);
                    let expected = vec![(0, 1, end, doubled), (1, end + 2, end + 6, 0)];
                    assert_eq!(record_cells(&mut parser), (Ok(Some(2)), expected), "length={length}, crlf={crlf}");
                    assert_eq!(parser.pos, input.len());
                    assert_eq!(record_cells(&mut parser), (Ok(None), vec![]), "no record after final EOL");

                    for (suffix, visited) in [(b"".as_slice(), false), (b"\"\"", false), (b"\"x", true)] {
                        let mut invalid = input[..end].to_vec();
                        invalid.extend_from_slice(suffix);
                        let cells = if visited { vec![(0, 1, end, doubled)] } else { vec![] };
                        assert_eq!(record_cells(&mut Parser::new(&invalid, crlf)), (Err(STATUS_INVALID), cells));
                    }
                }
            }
        }
    }

    /// What is read in place is what the scalar grammar gives, whatever ends the cell and wherever
    /// the text ends. Common spellings are read in place.
    #[test]
    fn cells_read_in_place_match_the_scalar_grammar() {
        let shapes = [1, 2, 4, 8].into_iter().flat_map(|width| [(KIND_INT, false, width), (KIND_INT, true, width)]);
        let shapes: Vec<_> = shapes.chain([(KIND_FLOAT, false, 4), (KIND_FLOAT, false, 8), (KIND_BOOL, false, 1)]).collect();
        let check = |text: &[u8]| {
            let mut read = 0;
            for (index, behind) in [b",12345678901234567890".as_slice(), b"\n1234567890.1234567890", b"\r\n-5,\"x\"          ", b",", b"", b"x,111111111111111111111", b"\",111111111111111111111", b" ,111111111111111111111"].into_iter().enumerate() {
                let mut src = b"1,".to_vec();
                src.extend_from_slice(text);
                src.extend_from_slice(behind);
                let end = 2 + text.len();
                for &(kind, signed, width) in &shapes {
                    let want = match kind {
                        KIND_INT => reference_integer(text, signed, width),
                        KIND_BOOL => matches!(text, b"true" | b"false").then(|| u64::from(text == b"true")),
                        _ if !reference_shape(text, true) => None,
                        _ if width == 4 => str::from_utf8(text).ok().and_then(|text| text.parse::<f32>().ok()).map(|value| u64::from(value.to_bits())),
                        _ => str::from_utf8(text).ok().and_then(|text| text.parse::<f64>().ok()).map(f64::to_bits),
                    };
                    let label = || format!("{:?} {kind} {signed} {width}", src.escape_ascii().to_string());
                    // Only the first five end the cell.
                    let ends = want.is_some() && index < 5;
                    let found = number_end(&src, 2, (kind, signed, width));
                    assert!(found.is_none_or(|found| ends && found == end), "{} {found:?}", label());
                    let mut value = [0; 8];
                    let written = unsafe { read_number(&src, 2, (kind, signed, width), value.as_mut_ptr()) };
                    assert!(written.is_none_or(|found| ends && found == end), "{} {written:?}", label());
                    if written.is_some() {
                        assert_eq!(Some(u64::from_le_bytes(value)), want, "{}", label());
                    }
                    if index < 3 { read += usize::from(found.is_some()) + usize::from(written.is_some()); }
                    // The same number in quotes, one of them, and an ending behind the quote.
                    let mut src = b"1,\"".to_vec();
                    src.extend_from_slice(text);
                    for (quoted, end) in [(false, end + 1), (true, end + 2)] {
                        if !quoted && behind.starts_with(b"\"") { continue; }
                        src.truncate(3 + text.len());
                        if quoted { src.push(b'"'); }
                        src.extend_from_slice(behind);
                        let label = || format!("{:?} {kind} {signed} {width}", src.escape_ascii().to_string());
                        let found = number_end(&src, 2, (kind, signed, width));
                        assert!(found.is_none_or(|found| quoted && ends && found == end), "{} {found:?}", label());
                        let mut value = [0; 8];
                        let written = unsafe { read_number(&src, 2, (kind, signed, width), value.as_mut_ptr()) };
                        assert!(written.is_none_or(|found| quoted && ends && found == end), "{} {written:?}", label());
                        if written.is_some() {
                            assert_eq!(Some(u64::from_le_bytes(value)), want, "{}", label());
                        }
                        if index < 3 { read += usize::from(found.is_some()) + usize::from(written.is_some()); }
                    }
                }
            }
            read
        };
        const ALPHABET: [u8; 7] = *b"-.e05:/";
        for length in 0..=5 {
            for mut code in 0..7usize.pow(length) {
                let mut text = vec![0; usize::try_from(length).unwrap()];
                for byte in &mut text { *byte = ALPHABET[code % 7]; code /= 7; }
                check(&text);
            }
        }
        for power in 0..=64 {
            for offset in -2i128..=2 {
                for zeros in ["", "0", "00000000"] {
                    check(format!("{zeros}{}", (1i128 << power) + offset).as_bytes());
                    check(format!("-{zeros}{}", (1i128 << power) + offset).as_bytes());
                }
            }
        }
        // One other byte at each place, and a point there, for every length across three words.
        for length in 1..=26 {
            for position in 0..length {
                for byte in *b"/:. -+e,\"\0\x80\xb0\xb9\xff" {
                    for lead in ["", "-"] {
                        let mut text = lead.as_bytes().to_vec();
                        text.extend((0..length).map(|at| b'1' + at % 9));
                        text[lead.len() + usize::from(position)] = byte;
                        if !text.contains(&b',') && !text.contains(&b'"') { check(&text); }
                    }
                }
            }
        }
        // Three endings, a look and a value each, without quotes and with them. A float of sixteen
        // digits before the point has the value only.
        for (text, shapes) in [("true", 1), ("false", 1), ("7", 10), ("-7", 6), ("200", 9), ("-31000", 5), ("123456789", 6), ("12345678901234567", 3), ("0.5", 2), ("-73.985428", 2), ("0.12345678901234567", 2), ("1234567.125", 2), ("123456789.25", 2), ("-12345678901234.5", 2)] {
            assert_eq!(check(text.as_bytes()), 12 * shapes, "{text}");
        }
        for text in ["truf", "tru", "True", "falsf", "fals", "true ", "false0", "t", ""] {
            assert_eq!(check(text.as_bytes()), 0, "{text}");
        }
    }

    /// Tables of cells whose texts and values are known, quoted or not, with and without a header,
    /// against the values the scalar readers give.
    #[test]
    fn tables_of_every_type_match_the_scalar_readers() {
        const TAGS: [i32; 13] = [0x0001, 0x10001, 0x0002, 0x10002, 0x0004, 0x10004, 0x0008, 0x10008, 0x0204, 0x0208, 0x0101, 0x0404, 0x0310];
        const NAMES: [&[u8]; 6] = [b"a", b"b", b"c", b"d", b"e", b"f"];
        const TEXTS: [&str; 26] = [
            "0", "7", "42", "-3", "-0", "127", "200", "007", "-128", "65535", "-32768", "2147483647", "4294967295", "9223372036854775807",
            "true", "false", "0.5", "-73.985428", "1.5e3", "0.12345678901234567", "x", "\"", "Smith, J", "say \"hi\" to \"all\"\r\n", "", "a text of more than sixteen bytes",
        ];
        fn value(tag: i32, text: &str) -> Option<Vec<u8>> {
            let width = usize::try_from(tag & 0xff).ok()?;
            Some(match (tag >> 8) & 0xff {
                0 => reference_integer(text.as_bytes(), tag >> 16 != 0, width)?.to_le_bytes()[..width].to_vec(),
                1 => vec![u8::from(match text { "true" => true, "false" => false, _ => return None })],
                2 if !reference_shape(text.as_bytes(), true) => return None,
                2 if width == 4 => text.parse::<f32>().ok()?.to_le_bytes().to_vec(),
                2 => text.parse::<f64>().ok()?.to_le_bytes().to_vec(),
                4 if text.chars().count() == 1 => u32::from(text.chars().next()?).to_le_bytes().to_vec(),
                4 => return None,
                _ => text.as_bytes().to_vec(),
            })
        }
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut random = move |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            usize::try_from(seed % u64::try_from(below).unwrap()).unwrap()
        };
        let (mut accepted, mut refused) = (0, 0);
        for round in 0..20_000 {
            let columns = 1 + random(NAMES.len());
            let tags: Vec<i32> = (0..columns).map(|_| TAGS[random(TAGS.len())]).collect();
            let fields: Vec<CsvField> = NAMES.iter().zip(&tags).map(|(name, &tag)| field(name, tag)).collect();
            let (present, crlf) = (random(2) == 0, random(2) == 0);
            let ending = if crlf { "\r\n" } else { "\n" };
            // The physical order of the fields, with columns of no field between them.
            let mut order: Vec<Option<usize>> = (0..columns).map(Some).collect();
            let mut input = String::new();
            if present {
                for at in (1..columns).rev() { order.swap(at, random(at + 1)); }
                for _ in 0..random(3) { order.insert(random(order.len() + 1), None); }
                let names = order.iter().enumerate().map(|(at, column)| match column {
                    Some(column) => str::from_utf8(NAMES[*column]).unwrap().to_string(),
                    None => format!("other{at}"),
                });
                input = names.collect::<Vec<_>>().join(",") + ending;
            }
            let rows = random(4);
            let mut want = Some(vec![Vec::new(); columns]);
            for row in 0..rows {
                let mut cells: Vec<String> = order.iter().map(|&column| {
                    // Mostly a text which fits the field.
                    let mut text = TEXTS[random(TEXTS.len())];
                    for _ in 0..60 {
                        let Some(column) = column else { break };
                        if value(tags[column], text).is_some() || (round % 8 == 0 && random(40) == 0) { break; }
                        text = TEXTS[random(TEXTS.len())];
                    }
                    if let Some(column) = column {
                        match (value(tags[column], text), &mut want) {
                            (Some(bytes), Some(want)) => want[column].push(bytes),
                            _ => want = None,
                        }
                    }
                    if text.contains(['"', ',', '\n']) || random(4) == 0 { format!("\"{}\"", text.replace('"', "\"\"")) } else { text.to_string() }
                }).collect();
                // One cell too few or too many.
                if round % 8 == 1 && random(8) == 0 {
                    want = None;
                    if cells.len() > 1 && random(2) == 0 { cells.pop(); } else { cells.push(String::new()); }
                }
                input += &cells.join(",");
                // An empty last record would be none.
                if row + 1 < rows || random(2) == 0 || cells == [""] { input += ending; }
            }
            let header = if present { HEADER_PRESENT } else { HEADER_ABSENT };
            let eol = if crlf { EOL_CRLF } else { EOL_LF };
            let (status, out, _arena) = unsafe { decode(input.as_bytes(), &fields, header, eol, 10) };
            let Some(want) = want else {
                assert_eq!((status, out.ptr), (STATUS_INVALID, ptr::null()), "{input:?} {tags:x?}");
                refused += 1;
                continue;
            };
            accepted += 1;
            assert_eq!((status, out.len), (STATUS_OK, i64::try_from(rows).unwrap()), "{input:?} {tags:x?}");
            let mut off = 0usize;
            for (column, &tag) in tags.iter().enumerate() {
                let width = usize::try_from(tag & 0xff).unwrap();
                off = off.next_multiple_of(if column == 0 { 1 } else { width });
                for (row, want) in want[column].iter().enumerate() {
                    let cell = unsafe { out.ptr.add(off + row * width) };
                    let got = if tag == 0x0310 {
                        let text = unsafe { *cell.cast::<AlignStr>() };
                        unsafe { slice::from_raw_parts(text.ptr, usize::try_from(text.len).unwrap()) }
                    } else {
                        unsafe { slice::from_raw_parts(cell, width) }
                    };
                    assert_eq!(got, want, "{input:?} {tags:x?} {column} {row}");
                }
                off += rows * width;
            }
        }
        assert!(accepted > 10_000 && refused > 500, "{accepted} {refused}");
    }

    #[test]
    fn normalized_cells_match_scalar_chunks_and_lengths() {
        fn check(raw: &[u8]) {
            // Independent byte walk. The parser makes no cell of a text with a single quote.
            let mut decoded = Vec::new();
            let mut p = 0;
            while p < raw.len() {
                decoded.push(raw[p]);
                p += if raw[p] != b'"' { 1 } else if raw.get(p + 1) == Some(&b'"') { 2 } else { return };
            }
            // Quotes outside the selected extent must never participate in discovery.
            for (lead, tail) in [("\"!", "!\""), ("\"!", "\""), ("\"!", "\",\"\",\"\",\"\",\"\",\"\",")] {
                let src = [lead.as_bytes(), raw, tail.as_bytes()].concat();
                let cell = Cell { start: 2, end: 2 + raw.len(), doubled: raw.len() - decoded.len() };
                let mut actual = Vec::new();
                cell.chunks(&src, |chunk| actual.extend_from_slice(chunk));
                assert_eq!(actual, decoded, "raw={raw:?}");
                assert_eq!(cell.decoded_len(), decoded.len());
                assert_eq!(cell.hash(&src), Some(wyhash(&decoded, 0)));
                assert!(cell.equals(&src, &decoded));
                let mut different = decoded.clone();
                different.push(b'!');
                assert!(!cell.equals(&src, &different));
                different.remove(0);
                assert!(different == decoded || !cell.equals(&src, &different));
                assert!(cell.equals_cell(&src, cell));
                // Without room behind the text, and with some.
                for room in [0, 1, 15, 16, 40] {
                    let mut copied = vec![0xa5; 1 + decoded.len() + room + 1];
                    let begin = unsafe { copied.as_mut_ptr().add(1) };
                    let end = unsafe { cell.copy_decoded(&src, begin, begin.add(decoded.len() + room)) };
                    assert_eq!(end.addr() - begin.addr(), decoded.len());
                    assert_eq!(&copied[1..=decoded.len()], decoded);
                    assert_eq!((copied[0], copied[copied.len() - 1]), (0xa5, 0xa5));
                }
            }
        }
        const ALPHABET: [u8; 4] = [b'"', b'x', b'\n', 0];
        for length in 0..=7 {
            for mut code in 0..4usize.pow(length) {
                let mut raw = vec![0; usize::try_from(length).unwrap()];
                for byte in &mut raw { *byte = ALPHABET[code % 4]; code /= 4; }
                check(&raw);
            }
        }
        for length in [15, 16, 17, 31, 32, 33, 255, 256, 65536] {
            for tail in [b"".as_slice(), b"\"", b"\"x", b"\"\"", b"\"\"\"", b"\"\"tail"] {
                let mut raw = vec![b'x'; length];
                raw.extend_from_slice(b"\"\"\"\"\r\n,\0");
                raw.extend(std::iter::repeat_n(b'y', length));
                raw.extend_from_slice(tail);
                check(&raw);
            }
        }
    }

    #[test]
    fn long_normalized_text_preserves_exact_bytes_and_arena_extent() {
        let fields = [field(b"note", 0x0310)];
        for length in [0, 15, 16, 17, 4096, 65536] {
            let mut expected = "é\0\r\n,".as_bytes().to_vec();
            expected.extend(std::iter::repeat_n(b'x', length));
            expected.extend_from_slice(b"\"\"tail\"");
            let mut input = b"note\n\"".to_vec();
            for &byte in &expected {
                input.push(byte);
                if byte == b'"' { input.push(byte); }
            }
            input.extend_from_slice(b"\"\n");
            reset_probe();
            let (status, out, _arena) = unsafe { decode(&input, &fields, HEADER_PRESENT, EOL_LF, 1) };
            assert_eq!((status, out.len), (STATUS_OK, 1));
            let note = unsafe { *out.ptr.cast::<AlignStr>() };
            assert_eq!(note.len, i64::try_from(expected.len()).unwrap());
            assert_eq!(note.ptr, unsafe { out.ptr.add(mem::size_of::<AlignStr>()) });
            assert_eq!(unsafe { slice::from_raw_parts(note.ptr, expected.len()) }, expected);
            assert_eq!(probe().allocations, 1);
        }
    }

    #[test]
    fn absent_decodes_columns_and_normalizes_only_doubled_quotes() {
        let fields = [field(b"score", 0x10008), field(b"ok", 0x0101), field(b"note", 0x0310)];
        let input = b"-7,true,clean\n42,false,\"say \"\"hi\"\"\"";
        let (status, out, _arena) = unsafe { decode(input, &fields, HEADER_ABSENT, EOL_LF, 2) };
        assert_eq!(status, STATUS_OK);
        assert_eq!(out.len, 2);
        let base = out.ptr;
        assert_eq!(unsafe { *base.cast::<i64>() }, -7);
        assert_eq!(unsafe { *base.add(8).cast::<i64>() }, 42);
        assert_eq!(unsafe { *base.add(16) }, 1);
        assert_eq!(unsafe { *base.add(17) }, 0);
        let notes = unsafe { slice::from_raw_parts(base.add(32).cast::<AlignStr>(), 2) };
        assert_eq!(unsafe { slice::from_raw_parts(notes[0].ptr, usize::try_from(notes[0].len).unwrap_or_default()) }, b"clean");
        assert_eq!(unsafe { slice::from_raw_parts(notes[1].ptr, usize::try_from(notes[1].len).unwrap_or_default()) }, b"say \"hi\"");
        assert!(notes[0].ptr.addr() >= input.as_ptr().addr() && notes[0].ptr.addr() < input.as_ptr().addr() + input.len());
        assert!(notes[1].ptr.addr() >= out.ptr.addr());
    }

    #[test]
    fn present_reorders_fields_and_skips_extra_conversion() {
        let fields = [field(b"score", 0x0008), field(b"symbol", 0x0310)];
        let input = b"ignored,symbol,score\nnot-a-number,AX,9\n";
        let (status, out, _arena) = unsafe { decode(input, &fields, HEADER_PRESENT, EOL_LF, 1) };
        assert_eq!(status, STATUS_OK);
        assert_eq!(unsafe { *out.ptr.cast::<i64>() }, 9);
        let symbol = unsafe { *out.ptr.add(16).cast::<AlignStr>() };
        assert_eq!(unsafe { slice::from_raw_parts(symbol.ptr, usize::try_from(symbol.len).unwrap_or_default()) }, b"AX");
    }

    #[test]
    fn bom_empty_and_selected_line_endings_are_exact() {
        let fields = [field(b"x", 0x0008)];
        let (status, out, _arena) = unsafe { decode(&[0xef, 0xbb, 0xbf], &fields, HEADER_ABSENT, EOL_LF, 0) };
        assert_eq!((status, out.ptr, out.len), (STATUS_OK, ptr::null(), 0));
        for (input, eol, expected) in [
            (&b"1\n2"[..], EOL_LF, STATUS_OK),
            (&b"1\r\n2"[..], EOL_CRLF, STATUS_OK),
            (&b"1\r\n2"[..], EOL_LF, STATUS_INVALID),
            (&b"1\n2"[..], EOL_CRLF, STATUS_INVALID),
        ] {
            let (status, _, _arena) = unsafe { decode(input, &fields, HEADER_ABSENT, eol, 2) };
            assert_eq!(status, expected, "{input:?} eol={eol}");
        }
    }

    #[test]
    fn conversion_header_and_limit_errors_leave_zero_output() {
        let fields = [field(b"x", 0x10001)];
        for (input, header, max, expected) in [
            (&b"+1"[..], HEADER_ABSENT, 1, STATUS_INVALID),
            (&b"128"[..], HEADER_ABSENT, 1, STATUS_INVALID),
            (&b"1\n2"[..], HEADER_ABSENT, 1, STATUS_LIMIT),
            (&b"x\nx"[..], HEADER_PRESENT, 1, STATUS_INVALID),
            (&b"x,x\n1,2"[..], HEADER_PRESENT, 1, STATUS_INVALID),
        ] {
            let (status, out, _arena) = unsafe { decode(input, &fields, header, EOL_LF, max) };
            assert_eq!(status, expected, "{input:?}");
            assert!(out.ptr.is_null());
            assert_eq!(out.len, 0);
        }
    }

    #[test]
    fn malformed_private_abi_and_option_precedence() {
        let good = field(b"x", 0x0008);
        let mut bad = good;
        bad.name_hash ^= 1;
        let arena = TestArena::new();
        let mut out = AlignStr { ptr: ptr::null(), len: 0 };
        assert_eq!(unsafe { align_rt_csv_decode_soa_v1(ptr::null(), 0, &bad, 1, arena.0, HEADER_ABSENT, EOL_LF, -1, &mut out) }, STATUS_INVALID);
        assert_eq!(unsafe { align_rt_csv_decode_soa_v1(ptr::null(), 0, &bad, 1, arena.0, HEADER_ABSENT, EOL_LF, 0, &mut out) }, STATUS_BAD_ABI);
        assert_eq!(unsafe { align_rt_csv_decode_soa_v1(b"\xff".as_ptr(), 1, &good, 1, arena.0, HEADER_ABSENT, EOL_LF, 1, &mut out) }, STATUS_BAD_ABI);

        for (header, eol, max) in [(-1, EOL_LF, 0), (2, EOL_LF, 0), (HEADER_ABSENT, -1, 0), (HEADER_ABSENT, 2, 0)] {
            assert_eq!(unsafe {
                align_rt_csv_decode_soa_v1(ptr::null(), 0, &good, 1, arena.0, header, eol, max, &mut out)
            }, STATUS_INVALID);
        }
        assert_eq!(unsafe {
            align_rt_csv_decode_soa_v1(ptr::null(), 1, &good, 1, arena.0, HEADER_ABSENT, EOL_LF, 1, &mut out)
        }, STATUS_BAD_ABI);
        assert_eq!(unsafe {
            align_rt_csv_decode_soa_v1(ptr::null(), 0, ptr::null(), 1, arena.0, HEADER_ABSENT, EOL_LF, 0, &mut out)
        }, STATUS_BAD_ABI);
        assert_eq!(unsafe {
            align_rt_csv_decode_soa_v1(ptr::null(), 0, &good, -1, arena.0, HEADER_ABSENT, EOL_LF, 0, &mut out)
        }, STATUS_BAD_ABI);

        let mut aligned_out = mem::MaybeUninit::<AlignStr>::uninit();
        let unaligned_out = unsafe { aligned_out.as_mut_ptr().cast::<u8>().add(1).cast::<AlignStr>() };
        assert_eq!(unsafe {
            align_rt_csv_decode_soa_v1(ptr::null(), 0, &good, 1, arena.0, HEADER_ABSENT, EOL_LF, 0, unaligned_out)
        }, STATUS_BAD_ABI);
        let unaligned_arena = unsafe { arena.0.cast::<u8>().add(1).cast::<Arena>() };
        assert_eq!(unsafe {
            align_rt_csv_decode_soa_v1(ptr::null(), 0, &good, 1, unaligned_arena, HEADER_ABSENT, EOL_LF, 0, &mut out)
        }, STATUS_BAD_ABI);
    }

    #[test]
    fn scalar_edges_and_lexical_twins_are_exact() {
        for (tag, accepted, rejected) in [
            (0x10001, &b"-128"[..], &b"-129"[..]),
            (0x10002, &b"32767"[..], &b"32768"[..]),
            (0x10004, &b"-2147483648"[..], &b"-2147483649"[..]),
            (0x10008, &b"9223372036854775807"[..], &b"9223372036854775808"[..]),
            (0x0001, &b"255"[..], &b"256"[..]),
            (0x0002, &b"65535"[..], &b"65536"[..]),
            (0x0004, &b"4294967295"[..], &b"4294967296"[..]),
            (0x0008, &b"18446744073709551615"[..], &b"18446744073709551616"[..]),
        ] {
            let fields = [field(b"value", tag)];
            assert_eq!(unsafe { decode(accepted, &fields, HEADER_ABSENT, EOL_LF, 1) }.0, STATUS_OK);
            assert_eq!(unsafe { decode(rejected, &fields, HEADER_ABSENT, EOL_LF, 1) }.0, STATUS_INVALID);
        }

        let i64_fields = [field(b"value", 0x10008)];
        let (_, out, _arena) = unsafe { decode(b"-9223372036854775808", &i64_fields, HEADER_ABSENT, EOL_LF, 1) };
        assert_eq!(unsafe { *out.ptr.cast::<i64>() }, i64::MIN);
        let u64_fields = [field(b"value", 0x0008)];
        let (_, out, _arena) = unsafe { decode(b"18446744073709551615", &u64_fields, HEADER_ABSENT, EOL_LF, 1) };
        assert_eq!(unsafe { *out.ptr.cast::<u64>() }, u64::MAX);

        for (tag, input, expected_bits) in [
            (0x0204, &b"1.25e2"[..], u64::from(125.0f32.to_bits())),
            (0x0204, &b"1e999"[..], u64::from(f32::INFINITY.to_bits())),
            (0x0208, &b"-2.5E-1"[..], (-0.25f64).to_bits()),
            (0x0208, &b"1e-999"[..], 0.0f64.to_bits()),
        ] {
            let fields = [field(b"value", tag)];
            let (status, out, _arena) = unsafe { decode(input, &fields, HEADER_ABSENT, EOL_LF, 1) };
            assert_eq!(status, STATUS_OK, "{input:?}");
            let bits = if tag == 0x0204 {
                u64::from(unsafe { *out.ptr.cast::<f32>() }.to_bits())
            } else {
                unsafe { *out.ptr.cast::<f64>() }.to_bits()
            };
            assert_eq!(bits, expected_bits, "{input:?}");
        }
        for input in [&b"+1.0"[..], &b".5"[..], &b"1."[..], &b"NaN"[..], &b"inf"[..]] {
            let fields = [field(b"value", 0x0208)];
            assert_eq!(unsafe { decode(input, &fields, HEADER_ABSENT, EOL_LF, 1) }.0, STATUS_INVALID);
        }

        let bool_fields = [field(b"value", 0x0101)];
        assert_eq!(unsafe { decode(b"true", &bool_fields, HEADER_ABSENT, EOL_LF, 1) }.0, STATUS_OK);
        assert_eq!(unsafe { decode(b"True", &bool_fields, HEADER_ABSENT, EOL_LF, 1) }.0, STATUS_INVALID);
        let char_fields = [field(b"value", 0x0404)];
        let (_, out, _arena) = unsafe { decode("🦀".as_bytes(), &char_fields, HEADER_ABSENT, EOL_LF, 1) };
        assert_eq!(unsafe { *out.ptr.cast::<u32>() }, u32::from('🦀'));
        assert_eq!(unsafe { decode("ab".as_bytes(), &char_fields, HEADER_ABSENT, EOL_LF, 1) }.0, STATUS_INVALID);
        let (_, out, _arena) = unsafe { decode(b"\"\"\"\"", &char_fields, HEADER_ABSENT, EOL_LF, 1) };
        assert_eq!(unsafe { *out.ptr.cast::<u32>() }, u32::from('"'));
    }

    #[test]
    fn csv_grammar_and_header_boundaries_are_closed() {
        let strings = [field(b"value", 0x0310)];
        for (input, expected) in [
            (&b"plain"[..], &b"plain"[..]),
            (&b"\"a,b\""[..], &b"a,b"[..]),
            (&b"\"a\nb\""[..], &b"a\nb"[..]),
            (&b"\"a\"\"b\""[..], &b"a\"b"[..]),
            (&b"a\0b"[..], &b"a\0b"[..]),
            (&b"\xef\xbb\xbfplain"[..], &b"plain"[..]),
        ] {
            let (status, out, _arena) = unsafe { decode(input, &strings, HEADER_ABSENT, EOL_LF, 1) };
            assert_eq!(status, STATUS_OK, "{input:?}");
            let value = unsafe { *out.ptr.cast::<AlignStr>() };
            assert_eq!(unsafe { slice::from_raw_parts(value.ptr, usize::try_from(value.len).unwrap_or_default()) }, expected);
        }
        for input in [&b"\"unterminated"[..], &b"a\"b"[..], &b"\"a\"x"[..], &b"a\rb"[..]] {
            assert_eq!(unsafe { decode(input, &strings, HEADER_ABSENT, EOL_LF, 1) }.0, STATUS_INVALID, "{input:?}");
        }

        let numeric = [field(b"x", 0x0008)];
        for (input, expected) in [
            (&b"x\n1"[..], STATUS_OK),
            (&b"X\n1"[..], STATUS_INVALID),
            (&b"x,x\n1,2"[..], STATUS_INVALID),
            (&b",extra\n1,2"[..], STATUS_INVALID),
            (&b"y\n1"[..], STATUS_INVALID),
        ] {
            assert_eq!(unsafe { decode(input, &numeric, HEADER_PRESENT, EOL_LF, 1) }.0, expected, "{input:?}");
        }

        let header = |count: usize| {
            let mut bytes = Vec::new();
            for index in 0..count {
                if index != 0 { bytes.push(b','); }
                if index == 0 { bytes.extend_from_slice(b"x"); }
                else { bytes.extend_from_slice(format!("extra_{index}").as_bytes()); }
            }
            bytes
        };
        let mut at_cap = header(HEADER_CAP);
        at_cap.push(b'\n');
        at_cap.extend_from_slice(b"1");
        for _ in 1..HEADER_CAP { at_cap.extend_from_slice(b",ignored"); }
        assert_eq!(unsafe { decode(&at_cap, &numeric, HEADER_PRESENT, EOL_LF, 1) }.0, STATUS_OK);
        assert_eq!(unsafe { decode(&header(HEADER_CAP + 1), &numeric, HEADER_PRESENT, EOL_LF, 0) }.0, STATUS_LIMIT);

        // The limit of a header comes before what is wrong in the first cell above it. That of the
        // rows comes after everything in the first row above it, and before the next one.
        for tail in [&b",\"x"[..], &b",a\"b"[..]] {
            let input = [header(HEADER_CAP), tail.to_vec()].concat();
            assert_eq!(unsafe { decode(&input, &numeric, HEADER_PRESENT, EOL_LF, 0) }.0, STATUS_LIMIT);
        }
        let two = [field(b"x", 0x0008), field(b"y", 0x0008)];
        for (input, fields, mode, expected) in [
            (&b"x\n1\n2,3"[..], &numeric[..], HEADER_PRESENT, STATUS_INVALID),
            (&b"x\n1\n2\n3,4"[..], &numeric[..], HEADER_PRESENT, STATUS_LIMIT),
            (&b"1,2\n3"[..], &two[..], HEADER_ABSENT, STATUS_INVALID),
            (&b"1,2\n3,4"[..], &two[..], HEADER_ABSENT, STATUS_LIMIT),
            (&b"1\nx"[..], &numeric[..], HEADER_ABSENT, STATUS_INVALID),
            (&b"1\n2\nx"[..], &numeric[..], HEADER_ABSENT, STATUS_LIMIT),
        ] {
            assert_eq!(unsafe { decode(input, fields, mode, EOL_LF, 1) }.0, expected, "{input:?}");
        }

        // Quoted names, a comma and a doubled quote in one of them.
        let quoted = [field(b"note", 0x0310), field(b"symbol", 0x0310)];
        let input = b"\"symbol\",\"a,\"\"b\"\"\",\"note\"\r\n\"A,B\",1,\"say \"\"hi\"\"\r\nnow\"";
        let (status, out, _arena) = unsafe { decode(input, &quoted, HEADER_PRESENT, EOL_CRLF, 1) };
        assert_eq!((status, out.len), (STATUS_OK, 1));
        let texts = unsafe { slice::from_raw_parts(out.ptr.cast::<AlignStr>(), 2) };
        let texts = texts.iter().map(|text| unsafe { slice::from_raw_parts(text.ptr, usize::try_from(text.len).unwrap()) });
        assert!(texts.eq([&b"say \"hi\"\r\nnow"[..], &b"A,B"[..]]));
        let input = b"\"no\"\"te\",symbol,\"no\"\"te\"\r\n1,2,3";
        assert_eq!(unsafe { decode(input, &quoted[1..], HEADER_PRESENT, EOL_CRLF, 1) }.0, STATUS_INVALID);
    }

    /// The tables of a header have the size of its columns. Whatever that is, each name is found, a
    /// second one is refused, and so is a field without a column.
    #[test]
    fn headers_of_every_size_find_their_fields() {
        for count in (1..=70).chain([127, 128, 129, 1023, 1024]) {
            let names: Vec<String> = (0..count).map(|index| format!("name_{index}")).collect();
            let values: Vec<String> = (0..count).map(|index| (index * 7).to_string()).collect();
            let run = |names: &[String], fields: &[CsvField]| {
                let input = format!("{}\n{}\n{}", names.join(","), values.join(","), values.join(","));
                unsafe { decode(input.as_bytes(), fields, HEADER_PRESENT, EOL_LF, 2) }
            };
            let all: Vec<CsvField> = names.iter().rev().map(|name| CsvField {
                name_ptr: name.as_ptr(),
                name_len: i64::try_from(name.len()).unwrap(),
                name_hash: wyhash(name.as_bytes(), 0),
                tag: 0x0004,
                reserved: 0,
            }).collect();
            let (status, out, _arena) = run(&names, &all);
            assert_eq!((status, out.len), (STATUS_OK, 2), "{count}");
            let got = unsafe { slice::from_raw_parts(out.ptr.cast::<u32>(), 2 * count) };
            assert!(got.iter().copied().eq((0..count).rev().flat_map(|index| [u32::try_from(index * 7).unwrap(); 2])), "{count}");
            for (first, second) in [(0, count - 1), (count / 2, count - 1), (0, count / 3)] {
                if first == second { continue; }
                let mut twice = names.clone();
                twice[second].clone_from(&names[first]);
                assert_eq!(run(&twice, &all[count - 1 - first..count - first]).0, STATUS_INVALID, "{count} {first} {second}");
                assert_eq!(run(&twice, &[field(b"other", 0x0004)]).0, STATUS_INVALID);
            }
            assert_eq!(run(&names, &[field(b"other", 0x0004)]).0, STATUS_INVALID, "{count}");
        }
    }

    #[test]
    fn descriptor_vectors_and_malformed_records_are_exact() {
        for (name, hash) in [
            (&b"a"[..], 0x28d2_0533_09d2_8531),
            (&b"_"[..], 0xa648_b00f_869d_e2d5),
            (&b"field_1025"[..], 0x3009_310c_4017_8c99),
            (&b"common_prefix_0001"[..], 0x9451_6051_bd42_91e2),
            (&b"score"[..], 0x1300_a50c_fadb_78d9),
        ] {
            assert_eq!(wyhash(name, 0), hash, "{name:?}");
        }
        let arena = TestArena::new();
        let mut out = AlignStr { ptr: ptr::null(), len: 0 };
        let good = field(b"value", 0x0008);
        let mut bad_reserved = good;
        bad_reserved.reserved = 1;
        let mut bad_tag = good;
        bad_tag.tag = 0;
        for bad in [
            bad_reserved,
            bad_tag,
            field(b"fn", 0x0008),
            field(b"bad-name", 0x0008),
            field(b"9bad", 0x0008),
            field(b"bad\0name", 0x0008),
            field("méchant".as_bytes(), 0x0008),
        ] {
            assert_eq!(unsafe {
                align_rt_csv_decode_soa_v1(ptr::null(), 0, &bad, 1, arena.0, HEADER_ABSENT, EOL_LF, 0, &mut out)
            }, STATUS_BAD_ABI);
        }
        assert_eq!(unsafe {
            align_rt_csv_decode_soa_v1(ptr::null(), 0, &good, 0, arena.0, HEADER_ABSENT, EOL_LF, 0, &mut out)
        }, STATUS_BAD_ABI);
        let misaligned = unsafe { (&good as *const CsvField).cast::<u8>().add(1).cast::<CsvField>() };
        assert_eq!(unsafe {
            align_rt_csv_decode_soa_v1(ptr::null(), 0, misaligned, 1, arena.0, HEADER_ABSENT, EOL_LF, 0, &mut out)
        }, STATUS_BAD_ABI);
    }

    #[test]
    fn probes_pin_descriptor_conversion_and_allocation_work() {
        let fields = [field(b"score", 0x10008), field(b"name", 0x0310)];
        reset_probe();
        let (status, _, _arena) = unsafe {
            decode(b"extra,name,score\nignored,A,1\nignored,B,2", &fields, HEADER_PRESENT, EOL_LF, 2)
        };
        assert_eq!(status, STATUS_OK);
        let measured = probe();
        assert_eq!(measured.descriptors, 2);
        assert_eq!(measured.conversions, 4, "the unselected extra column is not converted");
        assert_eq!(measured.allocations, 1);
        assert!(measured.header_comparisons <= fields.len() as u64 * 3);

        reset_probe();
        let (status, _, arena) = unsafe {
            decode(b"extra,name,score\nignored,A,bad", &fields, HEADER_PRESENT, EOL_LF, 1)
        };
        assert_eq!(status, STATUS_INVALID);
        assert_eq!(probe().allocations, 0);
        assert_eq!(unsafe { ((*arena.0).chunks.len(), (*arena.0).bump.off) }, (0, 0));
    }
}
