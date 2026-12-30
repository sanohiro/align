use core::mem::MaybeUninit;

#[cfg(target_arch = "aarch64")]
use super::json_escape_map_neon;
use super::{copy_text, json_hex4, json_needs_escape};
#[cfg(target_arch = "x86_64")]
use super::{json_escape_mask_avx2, json_escape_mask_sse2};

/// Decode the escape at the beginning of a raw JSON fragment. A complete
/// surrogate pair consumes twelve source bytes and produces a single scalar.
/// A text has many short escapes or many characters of four digits: both are
/// read without a call, and no branch is taken on a digit.
#[inline(always)]
pub(super) fn json_escape_scalar(raw: &[u8]) -> Option<(char, usize)> {
    let [b'\\', code, ..] = *raw else { return None };
    let short = JSON_SHORT_ESCAPES[usize::from(code)];
    if short != 0 {
        // Each of them is one byte of UTF-8, which its seven bits say to the code after.
        return Some((char::from(short & 0x7f), 2));
    }
    if code != b'u' {
        return None;
    }
    let hi = json_hex4(raw, 2)?;
    if !(0xd800..=0xdbff).contains(&hi) {
        return Some((char::from_u32(hi)?, 6));
    }
    json_escaped_pair(raw, hi)
}

/// The character of the two escapes at the beginning of `raw`, of which the first one spells
/// the high surrogate `hi`.
fn json_escaped_pair(raw: &[u8], hi: u32) -> Option<(char, usize)> {
    if raw.get(6..8) != Some(b"\\u") {
        return None;
    }
    let lo = json_hex4(raw, 8)?;
    if !(0xdc00..=0xdfff).contains(&lo) {
        return None;
    }
    Some((char::from_u32(0x10000 + ((hi - 0xd800) << 10) + (lo - 0xdc00))?, 12))
}

/// What a short escape stands for, by the byte after its backslash; zero for every other
/// byte. An escaped slash is legal on input.
const JSON_SHORT_ESCAPES: [u8; 256] = {
    let mut table = [0; 256];
    let mut code = 0;
    while code < table.len() {
        table[code] = match code.to_le_bytes()[0] {
            b'"' => b'"',
            b'\\' => b'\\',
            b'/' => b'/',
            b'b' => 8,
            b'f' => 12,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            _ => 0,
        };
        code += 1;
    }
    table
};

/// This short escape keeps its spelling when it is encoded again. An escaped slash does not:
/// it is written as a slash.
#[inline]
pub(super) fn json_keeps_escape(code: u8) -> bool {
    code != b'/' && JSON_SHORT_ESCAPES[usize::from(code)] != 0
}

/// The UTF-8 bytes of a character, and how many of the four they are. They are made without
/// memory: bytes stored one by one are not loaded together until they have left the store
/// buffer.
#[inline(always)]
fn utf8_bytes(scalar: char) -> ([u8; 4], usize) {
    let code = u32::from(scalar);
    let low = |shift: u32| 0x80 | code >> shift & 0x3f;
    let (word, length) = match code {
        ..0x80 => (code, 1),
        0x80..0x800 => (0xc0 | code >> 6 | low(0) << 8, 2),
        0x800..0x1_0000 => (0xe0 | code >> 12 | low(6) << 8 | low(0) << 16, 3),
        _ => (0xf0 | code >> 18 | low(12) << 8 | low(6) << 16 | low(0) << 24, 4),
    };
    (word.to_le_bytes(), length)
}

/// The bits which [`json_special_lanes`] sets for one byte.
#[cfg(target_arch = "aarch64")]
const LANE_BITS: usize = 4;
#[cfg(target_arch = "x86_64")]
const LANE_BITS: usize = 1;

/// The bytes of a block which are a quote, a backslash or a control byte, the first one lowest.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[inline(always)]
fn json_special_lanes(block: &[u8; 16]) -> u64 {
    #[cfg(target_arch = "aarch64")]
    // SAFETY: the block is sixteen bytes, and NEON is in every AArch64 target.
    return unsafe { json_escape_map_neon(block.as_ptr()) };
    #[cfg(target_arch = "x86_64")]
    // SAFETY: the block is sixteen bytes, and SSE2 is in every x86-64 target.
    return u64::from(unsafe { json_escape_mask_sse2(block.as_ptr()) });
}

/// The quotes, backslashes and control bytes of a text, one after another. A text with many of
/// them has several in a block, and the block is looked at once for all of them.
struct JsonSpecials {
    /// Where the text is looked at next.
    at: usize,
    /// The bytes from `at` to `end` which are one of them, the one at `at` lowest.
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    hit: u64,
    /// The end of the blocks looked at, which follow one another whatever they hold: the
    /// address of a block does not wait for the escapes of the one before.
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    end: usize,
}

impl JsonSpecials {
    /// Nothing before `at` is looked at.
    #[inline(always)]
    fn from(at: usize) -> Self {
        Self {
            at,
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            hit: 0,
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            end: at,
        }
    }

    /// Go on at the end of a clean run. Its block is looked at again: where that is does not
    /// wait for the length of the run, which the next block would.
    #[inline(always)]
    fn after(run: JsonCleanRun) -> Self {
        Self {
            at: run.len,
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            hit: 0,
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            end: run.block,
        }
    }

    /// The clean run from `from` to `at`, which was found last.
    #[inline(always)]
    fn run(&self, from: usize, at: usize) -> JsonCleanRun {
        JsonCleanRun {
            len: at - from,
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            block: if self.hit != 0 { self.end - 16 } else { self.end }.saturating_sub(from),
        }
    }

    /// Pass the bytes of an escape, which are at most twelve.
    #[inline(always)]
    fn skip(&mut self, bytes: usize) {
        self.at += bytes;
        #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
        {
            self.hit = if bytes < 16 { self.hit >> (bytes * LANE_BITS) } else { 0 };
        }
    }

    /// Where the next of them is, which is then where the text is looked at next.
    #[inline(always)]
    fn next(&mut self, src: &[u8]) -> Option<usize> {
        #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
        while self.hit == 0 {
            // What is left of the block has none. The next one has some in a text with many
            // of them; after one without any, the blocks are passed in a loop which keeps
            // nothing but their count.
            let rest = src.get(self.end..)?;
            let mut found = rest.first_chunk().map(|block| (0, json_special_lanes(block)));
            if let Some((_, 0)) = found {
                let (blocks, _) = rest.as_chunks::<16>();
                #[cfg(target_arch = "aarch64")]
                {
                    found = blocks.iter().map(json_special_lanes).enumerate().skip(1).find(|&(_, lanes)| lanes != 0);
                }
                // Where the processor has blocks of twice the width, `first_json_special` has them,
                // and finds the block here.
                #[cfg(target_arch = "x86_64")]
                {
                    found = first_json_special(rest.get(16..)?).and_then(|clean| {
                        let index = 1 + clean / 16;
                        Some((index, json_special_lanes(blocks.get(index)?)))
                    });
                }
            }
            let Some((index, lanes)) = found else {
                self.end += rest.len() - rest.len() % 16;
                self.at = self.at.max(self.end);
                self.at += src.get(self.at..)?.iter().copied().position(json_needs_escape)?;
                return Some(self.at);
            };
            // An escape may have ended after the block before.
            let start = self.end + 16 * index;
            let past = self.at.saturating_sub(start);
            self.hit = if past < 16 { lanes >> (past * LANE_BITS) } else { 0 };
            self.at = self.at.max(start);
            self.end = start + 16;
        }
        #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
        {
            let clean = self.hit.trailing_zeros();
            self.hit >>= clean;
            self.at += usize::try_from(clean).ok()? / LANE_BITS;
            Some(self.at)
        }
        #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
        {
            self.at += first_json_special(src.get(self.at..)?)?;
            Some(self.at)
        }
    }
}

/// Write the text which `raw` spells into `dst`, which is exactly as long as that text.
pub(super) fn json_unescape_to(raw: &[u8], dst: &mut [u8]) -> Option<usize> {
    let (mut at, mut to) = (0, 0);
    let mut specials = JsonSpecials::from(0);
    while let Some(special) = specials.next(raw) {
        let run = special - at;
        let (from, into) = (raw.get(at..)?, dst.get_mut(to..)?);
        if run > from.len() || run > into.len() {
            return None;
        }
        match (from.first_chunk::<16>(), into.first_chunk_mut::<16>()) {
            // A run of a block or less is copied as a block, and what follows it is written
            // again. As one value, for two copies of bytes become one call with a length.
            (Some(from), Some(into)) if run <= 16 => *into = u128::from_ne_bytes(*from).to_ne_bytes(),
            // SAFETY: `run` bytes are left of both.
            _ => unsafe { copy_text(from.as_ptr(), into.as_mut_ptr(), run) },
        }
        to += run;
        let (scalar, consumed) = json_escape_scalar(raw.get(special..)?)?;
        let (text, length) = utf8_bytes(scalar);
        let into = dst.get_mut(to..)?;
        if let Some(into) = into.first_chunk_mut() {
            // The bytes after the character are written again.
            *into = text;
        } else if length <= into.len() {
            // SAFETY: the character has `length` bytes, and as many are left.
            unsafe { copy_text(text.as_ptr(), into.as_mut_ptr(), length) };
        } else {
            return None;
        }
        specials.skip(consumed);
        (at, to) = (special + consumed, to + length);
    }
    let (rest, into) = (raw.get(at..)?, dst.get_mut(to..)?);
    if rest.len() != into.len() {
        return None;
    }
    // SAFETY: what is left of the text is as long as what is left of the storage.
    unsafe { copy_text(rest.as_ptr(), into.as_mut_ptr(), rest.len()) };
    Some(dst.len())
}

/// The text which `raw` spells is `target`. No byte of it is written anywhere.
pub(super) fn json_string_equals(mut raw: &[u8], mut target: &[u8]) -> bool {
    // Every escape consumes strictly more bytes than its UTF-8 spelling.
    // Only a clean, byte-identical span can match at equal length.
    if raw.len() <= target.len() {
        return raw == target && first_json_special(raw).is_none();
    }
    let mut equal = || {
        while let Some(at) = first_json_special(raw) {
            let (run, escape) = raw.split_at_checked(at)?;
            let (scalar, consumed) = json_escape_scalar(escape)?;
            let (text, length) = utf8_bytes(scalar);
            target = target.strip_prefix(run)?.strip_prefix(text.get(..length)?)?;
            raw = escape.get(consumed..)?;
        }
        Some(raw == target)
    };
    equal() == Some(true)
}

/// Find a quote, backslash or raw C0 byte. Encoding and decoding use the same
/// byte classifier; only complete vectors are loaded.
#[inline]
pub(super) fn first_json_special(bytes: &[u8]) -> Option<usize> {
    let head = bytes.len().min(8);
    if let Some(at) = bytes[..head].iter().copied().position(json_needs_escape) {
        return Some(at);
    }
    let rest = &bytes[head..];
    #[cfg(target_arch = "x86_64")]
    if rest.len() >= 32 && is_x86_feature_detected!("avx2") {
        return unsafe { first_json_special_avx2(rest) }.map(|at| head + at);
    }
    #[cfg(target_arch = "x86_64")]
    let at = scan_json_blocks(
        rest,
        |block: &[u8; 16]| u64::from(unsafe { json_escape_mask_sse2(block.as_ptr()) }),
        1,
    );
    #[cfg(target_arch = "aarch64")]
    let at = scan_json_blocks(
        rest,
        |block: &[u8; 16]| unsafe { json_escape_map_neon(block.as_ptr()) },
        4,
    );
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    let at = rest.iter().copied().position(json_needs_escape);
    at.map(|at| head + at)
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[inline(always)]
fn scan_json_blocks<const N: usize>(
    bytes: &[u8],
    mask: impl Fn(&[u8; N]) -> u64,
    bits_per_byte: u32,
) -> Option<usize> {
    let (blocks, tail) = bytes.as_chunks::<N>();
    for (i, block) in blocks.iter().enumerate() {
        let hit = mask(block);
        if hit != 0 {
            return Some(i * N + usize::try_from(hit.trailing_zeros() / bits_per_byte).ok()?);
        }
    }
    tail.iter()
        .copied()
        .position(json_needs_escape)
        .map(|at| blocks.len() * N + at)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn first_json_special_avx2(bytes: &[u8]) -> Option<usize> {
    scan_json_blocks(
        bytes,
        |block: &[u8; 32]| u64::from(unsafe { json_escape_mask_avx2(block.as_ptr()) }),
        1,
    )
}

pub(super) struct JsonStringBody<'a> {
    pub(super) raw: &'a [u8],
    pub(super) escaped_len: Option<usize>,
}

/// The bytes of a word which are a quote, a backslash or a control byte. The top bit of the
/// first of them is set and no bit below it; the bytes after that one may borrow from it.
#[inline(always)]
fn json_special_bytes(word: u64) -> u64 {
    const EACH: u64 = 0x0101_0101_0101_0101;
    // With the bit of 2 turned a quote is 0x20, next to the control bytes, and 0x20 is not.
    let quote = word ^ (2 * EACH);
    let backslash = word ^ (0x5c * EACH);
    ((quote.wrapping_sub(0x21 * EACH) & !quote) | (backslash.wrapping_sub(EACH) & !backslash)) & (0x80 * EACH)
}

/// How many bytes of a block are before its first quote, backslash or control byte: sixteen
/// where there is none. The place of the string after this one waits for it: two words are in
/// the registers which it is counted in, and no branch is taken on the length, which has no
/// pattern.
#[inline(always)]
fn json_short_run(block: &[u8; 16]) -> usize {
    let (words, _) = block.as_chunks::<8>();
    let look = |at: usize| words.get(at).map_or(0, |word| json_special_bytes(u64::from_le_bytes(*word)));
    let (first, second) = (look(0), look(1));
    let (hit, before) = if first != 0 { (first, 0) } else { (second, 8) };
    before + usize::try_from(hit.trailing_zeros() / 8).unwrap_or(0)
}

/// The body of the string at `start`, or everything behind its quote where it is longer than a
/// block, has an escape or lies at the end of the text.
#[inline(always)]
pub(super) fn json_short_string(src: &[u8], start: usize) -> Option<Result<&[u8], &[u8]>> {
    let [b'"', rest @ ..] = src.get(start..)? else { return None };
    if let Some(block) = rest.first_chunk() {
        let clean = json_short_run(block);
        if rest.get(clean) == Some(&b'"') {
            return Some(Ok(rest.get(..clean)?));
        }
    }
    Some(Err(rest))
}

/// The string at `start` and where it ends. One of at most a block is read here, where
/// the caller has its place in a register.
#[inline(always)]
pub(super) fn json_string_span(src: &[u8], start: usize) -> Option<(JsonStringBody<'_>, usize)> {
    let rest = match json_short_string(src, start)? {
        Ok(raw) => return Some((JsonStringBody { raw, escaped_len: None }, start + raw.len() + 2)),
        Err(rest) => rest,
    };
    let clean = json_clean_run(rest);
    if *rest.get(clean.len)? == b'"' {
        return Some((JsonStringBody { raw: rest.get(..clean.len)?, escaped_len: None }, start + clean.len + 2));
    }
    let (raw, saved) = json_escaped_string(rest, clean)?;
    Some((JsonStringBody { raw, escaped_len: Some(raw.len() - saved) }, start + raw.len() + 2))
}

#[inline(always)]
pub(super) fn json_string_end(src: &[u8], start: usize) -> Option<usize> {
    json_string_span(src, start).map(|(_, end)| end)
}

/// The body of the string whose text begins with `src` and has its first quote or escape after
/// `clean`, and how many bytes its escapes are longer than what they spell.
#[inline(never)]
fn json_escaped_string(src: &[u8], clean: JsonCleanRun) -> Option<(&[u8], usize)> {
    let mut specials = JsonSpecials::after(clean);
    let (mut pos, mut saved) = (clean.len, 0);
    while *src.get(pos)? != b'"' {
        // A raw control fails the same escape check as a malformed backslash.
        // Each successful escape consumes more bytes than it emits, so the
        // total savings always fit within the prefix already scanned.
        let (scalar, consumed) = json_escape_scalar(&src[pos..])?;
        saved += consumed - scalar.len_utf8();
        specials.skip(consumed);
        // A text often ends after its last escape, which is seen without a block.
        pos = match src.get(specials.at) {
            Some(b'"') => specials.at,
            _ => specials.next(src)?,
        };
    }
    Some((&src[..pos], saved))
}

/// The text of a string which was read into storage in one pass.
pub(super) enum JsonText<'a> {
    /// The text is the first bytes of the room.
    Written(usize),
    /// The room was too small. Its first `written` bytes are the text before `rest`, which is
    /// what is left of the string and has a text of `more` bytes.
    Cut { written: usize, rest: &'a [u8], more: usize },
}

impl JsonText<'_> {
    pub(super) fn len(&self) -> usize {
        match *self {
            Self::Written(len) => len,
            Self::Cut { written, more, .. } => written + more,
        }
    }

    /// Bring the text to `dst`. It stays where it is if that is the room itself.
    ///
    /// # Safety
    /// `room` is the storage which the text was read into, and `dst` is valid for writing
    /// [`JsonText::len`] bytes. It either begins at `room` or does not overlap what was written.
    pub(super) unsafe fn put(self, room: *const u8, dst: *mut u8) -> Option<()> {
        let written = match self {
            Self::Written(written) | Self::Cut { written, .. } => written,
        };
        if room != dst.cast_const() {
            unsafe { copy_text(room, dst, written) };
        }
        if let Self::Cut { rest, more, .. } = self {
            json_unescape_to(rest, unsafe { core::slice::from_raw_parts_mut(dst.add(written), more) })?;
        }
        Some(())
    }
}

/// The beginning of a text up to its first quote, backslash or control byte. Both fields are
/// returned in registers.
#[derive(Clone, Copy)]
pub(super) struct JsonCleanRun {
    /// How long it is. The whole text where it has none of them.
    pub(super) len: usize,
    /// Where the block begins which has the first of them.
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    block: usize,
}

/// Look for the first quote, backslash or control byte of a text.
#[inline(never)]
pub(super) fn json_clean_run(src: &[u8]) -> JsonCleanRun {
    let mut specials = JsonSpecials::from(0);
    let len = specials.next(src).unwrap_or(src.len());
    specials.run(0, len)
}

/// The text of the string whose body begins with `src` and has its first escape after `clean`, and
/// how long the body is. The room is written while the end of the string is looked for. No byte behind
/// the room is touched, and what the bytes of it behind the text hold is not said.
#[inline(always)]
pub(super) fn json_escaped_text<'a>(
    src: &'a [u8],
    clean: JsonCleanRun,
    room: &mut [MaybeUninit<u8>],
) -> Option<(JsonText<'a>, usize)> {
    let mut specials = JsonSpecials::after(clean);
    let (mut pos, mut at, mut to) = (clean.len, 0, 0);
    loop {
        // The run before `pos` and, where one is there, the character of an escape.
        let (from, run) = (src.get(at..)?, pos - at);
        let last = src.get(pos) == Some(&b'"');
        let into = room.get_mut(to..)?;
        // Room for the run and a character, or for the block which a short run is copied as.
        if into.len() < run + 16 {
            if last && run <= into.len() {
                // SAFETY: the run lies in the source, and as many bytes are left of the room.
                unsafe { copy_text(from.as_ptr(), into.as_mut_ptr().cast(), run) };
                return Some((JsonText::Written(to + run), pos));
            }
            let (rest, saved) = json_escaped_string(from, specials.run(at, pos))?;
            return Some((JsonText::Cut { written: to, rest, more: rest.len() - saved }, at + rest.len()));
        }
        match from.first_chunk::<16>() {
            // SAFETY: the room has sixteen bytes more than the run.
            Some(block) if run <= 16 => unsafe {
                into.as_mut_ptr().cast::<[u8; 16]>().write(u128::from_ne_bytes(*block).to_ne_bytes());
            },
            // SAFETY: as above, and the run lies in the source.
            _ => unsafe { copy_text(from.as_ptr(), into.as_mut_ptr().cast(), run) },
        }
        to += run;
        if last {
            return Some((JsonText::Written(to), pos));
        }
        // A raw control byte fails here as a malformed escape does.
        let (scalar, consumed) = json_escape_scalar(src.get(pos..)?)?;
        let (text, length) = utf8_bytes(scalar);
        // SAFETY: the room has sixteen bytes more than the run, and four of them are written.
        unsafe { into.as_mut_ptr().add(run).cast::<[u8; 4]>().write(text) };
        to += length;
        specials.skip(consumed);
        at = pos + consumed;
        // A text often ends after its last escape, which is seen without a block.
        pos = match src.get(at) {
            Some(b'"') => at,
            _ => specials.next(src)?,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_scan_finds_the_first_special_byte_across_all_lanes() {
        // Short slices, full AVX2/NEON/SSE2 blocks, unaligned starts and partial tails.
        let mut storage = [b'x'; 171];
        for shift in [0, 1, 5, 15] {
            for n in [0, 1, 3, 4, 7, 8, 9, 15, 16, 17, 23, 24, 25, 31, 32, 33, 39, 40, 41, 63, 64, 65, 129] {
                let body = &mut storage[shift..shift + n];
                assert_eq!(first_json_special(body), None);
                for at in 0..n {
                    for byte in [0, 1, 0x1f, 0x20, b'"', b'\\', 0x7f, 0x80, 0xff] {
                        body[at] = byte;
                        let expected = body.iter().position(|&b| b < 32 || b == b'"' || b == b'\\');
                        assert_eq!(
                            first_json_special(body),
                            expected,
                            "shift={shift} len={n} at={at} byte={byte}"
                        );
                        body[at] = b'x';
                    }
                }
            }
        }
    }

    #[test]
    fn escaped_span_ends_at_the_first_unescaped_quote() {
        for n in [0, 1, 3, 4, 15, 16, 17, 31, 32, 63, 64, 65, 5000, 10_000] {
            let run = "x".repeat(n);
            for (escape, scalar) in [
                (r#"\""#, '"'), (r"\\", '\\'), (r"\n", '\n'), (r"\u0000", '\0'),
                (r"\u6771", '東'), (r"\uD83D\uDE42", '🙂'),
            ] {
                let token = format!("{run}{escape}{run}{escape}{run}");
                let src = format!(" [\"{token}\",0]");
                let (body, next) = json_string_span(src.as_bytes(), 2).unwrap();
                assert_eq!(body.raw, token.as_bytes());
                assert_eq!(body.escaped_len, Some(3 * n + 2 * scalar.len_utf8()));
                assert_eq!(&src[next..], ",0]");
            }
            let prefix = format!("\"\\n{run}");
            assert!(json_string_span(prefix.as_bytes(), 0).is_none());
            for c in 0..=0x1fu8 {
                let src = format!("{prefix}{}\"", char::from(c));
                assert!(json_string_span(src.as_bytes(), 0).is_none());
            }
        }
    }

    #[test]
    fn json_string_span_rejects_late_errors_after_a_clean_chunk_or_escape() {
        for n in [0, 4, 15, 16, 31, 32, 63, 64, 127] {
            let prefix = format!("\"{}", "a".repeat(n));
            for suffix in ["\u{1f}\"", "\\n\u{1f}\"", "\\uD800\\u0041\"", "\\", ""] {
                assert!(json_string_span(format!("{prefix}{suffix}").as_bytes(), 0).is_none());
            }
            let doc = format!("{prefix}\\uD83D\\uDE42\\\"z\"!");
            let (body, next) = json_string_span(doc.as_bytes(), 0).unwrap();
            assert_eq!(body.escaped_len, Some(n + 6));
            assert_eq!(body.raw.as_ptr(), doc.as_bytes()[1..].as_ptr());
            assert_eq!(&doc[next..], "!");
        }
    }

    /// The text of a JSON string from its opening quote at `start`, read a byte at a time: the
    /// characters it spells, whether it has an escape, and where it ends.
    fn spelled(src: &[u8], start: usize) -> Option<(Vec<u8>, bool, usize)> {
        if src.get(start) != Some(&b'"') {
            return None;
        }
        let hex = |at: usize| {
            let digits = src.get(at..at + 4)?;
            digits.iter().all(u8::is_ascii_hexdigit).then(|| u32::from_str_radix(str::from_utf8(digits).ok()?, 16).ok())?
        };
        let (mut at, mut text, mut escaped) = (start + 1, Vec::new(), false);
        loop {
            match *src.get(at)? {
                b'"' => return Some((text, escaped, at + 1)),
                b'\\' => {
                    escaped = true;
                    let (scalar, bytes) = match *src.get(at + 1)? {
                        b'"' => ('"', 2),
                        b'\\' => ('\\', 2),
                        b'/' => ('/', 2),
                        b'b' => ('\u{8}', 2),
                        b'f' => ('\u{c}', 2),
                        b'n' => ('\n', 2),
                        b'r' => ('\r', 2),
                        b't' => ('\t', 2),
                        b'u' => match hex(at + 2)? {
                            hi @ 0xd800..=0xdbff => {
                                let lo = (src.get(at + 6..at + 8)? == b"\\u").then(|| hex(at + 8))??;
                                let low = lo.checked_sub(0xdc00).filter(|low| *low < 0x400)?;
                                (char::from_u32(0x10000 + ((hi - 0xd800) << 10) + low)?, 12)
                            }
                            scalar => (char::from_u32(scalar)?, 6),
                        },
                        _ => return None,
                    };
                    text.extend_from_slice(scalar.encode_utf8(&mut [0; 4]).as_bytes());
                    at += bytes;
                }
                0..0x20 => return None,
                byte => {
                    text.push(byte);
                    at += 1;
                }
            }
        }
    }

    #[test]
    fn json_escapes_are_one_grammar() {
        // The escapes of two bytes, and the table of them.
        const SHORT: [(u8, char); 8] = [
            (b'"', '"'), (b'\\', '\\'), (b'/', '/'), (b'b', '\u{8}'), (b'f', '\u{c}'), (b'n', '\n'), (b'r', '\r'), (b't', '\t'),
        ];
        for code in 0..=u8::MAX {
            let short = SHORT.iter().find(|(escape, _)| *escape == code).map(|(_, scalar)| *scalar);
            assert_eq!(json_keeps_escape(code), short.is_some() && code != b'/', "{code}");
            assert_eq!(json_escape_scalar(&[b'\\', code]), short.map(|scalar| (scalar, 2)), "{code}");
            assert_eq!(json_escape_scalar(&[b'\\', code, b'0', b'0', b'4', b'1']).map(|(_, bytes)| bytes), if code == b'u' { Some(6) } else { short.map(|_| 2) });
            assert_eq!(char::from(JSON_SHORT_ESCAPES[usize::from(code)]), short.unwrap_or('\0'), "{code}");
            assert_eq!(json_escape_scalar(&[code, b'n']), (code == b'\\').then_some(('\n', 2)));
        }
        // Four digits in either case, and what is no digit at each place of them.
        for scalar in 0..=0xffffu32 {
            let want = char::from_u32(scalar).map(|scalar| (scalar, 6));
            for text in [format!("\\u{scalar:04x}"), format!("\\u{scalar:04X}")] {
                assert_eq!(json_escape_scalar(text.as_bytes()), want, "{text}");
                assert_eq!(json_escape_scalar(&text.as_bytes()[..5]), None, "{text}");
            }
        }
        for at in 2..6 {
            for byte in 0..=u8::MAX {
                // With no digit of them is this the half of a pair.
                let mut text = *b"\\u172B";
                text[at] = byte;
                assert_eq!(json_escape_scalar(&text).is_some(), byte.is_ascii_hexdigit(), "{at} {byte}");
            }
        }
        // Two halves: every first one with the ends of the second, and every second one.
        for hi in 0xd800..=0xdfffu32 {
            for lo in [0xdc00, 0xdfff, 0xdbff, 0xe000, 0x41, 0xd800u32] {
                for mid in ["\\u", "\\n", "\\U", "u\\", ""] {
                    let text = format!("\\u{hi:04x}{mid}{lo:04X}");
                    let pair = (mid == "\\u" && hi < 0xdc00 && (0xdc00..0xe000).contains(&lo))
                        .then(|| (char::from_u32(0x10000 + ((hi - 0xd800) << 10) + (lo - 0xdc00)).unwrap(), 12));
                    assert_eq!(json_escape_scalar(text.as_bytes()), pair, "{text}");
                    assert_eq!(json_escape_scalar(&text.as_bytes()[..text.len() - 1]), None, "{text}");
                }
            }
        }
        for lo in 0..=0xffffu32 {
            let text = format!("\\ud83d\\u{lo:04x}");
            assert_eq!(json_escape_scalar(text.as_bytes()).is_some(), (0xdc00..0xe000).contains(&lo), "{text}");
        }
        for scalar in (0..=u32::from(char::MAX)).filter_map(char::from_u32) {
            let (text, length) = utf8_bytes(scalar);
            assert_eq!(&text[..length], scalar.encode_utf8(&mut [0; 4]).as_bytes());
            assert!(text[length..].iter().all(|&byte| byte == 0));
        }
    }

    #[test]
    fn json_short_run_ends_at_the_first_special() {
        // Every byte at every place, before every kind of byte which may borrow from it or lend.
        for place in 0..16 {
            for byte in 0..=u8::MAX {
                for around in [b'a', b' ', b'!', b'#', b'[', b']', 0x7f, 0x80, 0xa2, 0xdc, 0xff] {
                    for after in [around, b'"', b'\\', 0, 0x1f, b' ', b'!', b'#', b']', 0x80, 0xff] {
                        let mut block = [around; 16];
                        block[place] = byte;
                        if let Some(next) = block.get_mut(place + 1) {
                            *next = after;
                        }
                        let want = block.iter().copied().position(json_needs_escape).unwrap_or(16);
                        assert_eq!(json_short_run(&block), want, "{block:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn json_specials_follow_one_another() {
        // A text of every length up to more than four blocks, with many, few and none of the
        // bytes: from each of its first 42 places, after escapes of every length and of more.
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut random = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut found = 0;
        for length in (0..=70).chain([95, 96, 97, 130]) {
            for rarity in [2, 4, 16, 64, u64::MAX] {
                let text: Vec<u8> = (0..length)
                    .map(|_| {
                        let draw = random();
                        if draw % rarity == 0 { [b'"', b'\\', 0, 0x1f][usize::try_from(draw >> 32).unwrap() % 4] } else { [b'x', 0x20, 0x7f, 0x80, 0xff, b'#', b'['][usize::try_from(draw >> 40).unwrap() % 7] }
                    })
                    .collect();
                for start in 0..=length.min(40) + 1 {
                    for skips in [&[2usize][..], &[6], &[12], &[1], &[2, 6, 12, 1, 3], &[16], &[17, 2], &[40, 1]] {
                        let mut specials = JsonSpecials::from(start);
                        let (mut at, mut turn) = (start, 0);
                        loop {
                            let want = text.get(at..).and_then(|rest| rest.iter().copied().position(json_needs_escape)).map(|clean| at + clean);
                            assert_eq!(specials.next(&text), want, "{text:?} from {start} at {at} after {skips:?}");
                            let Some(special) = want else { break };
                            let skip = skips[turn % skips.len()];
                            // Who goes on from this run alone, in the text from `at`, finds the same.
                            let run = specials.run(at, special);
                            assert_eq!(run.len, special - at);
                            let mut resumed = JsonSpecials::after(run);
                            specials.skip(skip);
                            resumed.skip(skip);
                            let next = text.get(special + skip..).and_then(|rest| rest.iter().copied().position(json_needs_escape));
                            assert_eq!(resumed.next(&text[at..]), next.map(|clean| run.len + skip + clean), "{text:?} from {at} after {skip}");
                            (at, turn, found) = (special + skip, turn + 1, found + 1);
                        }
                    }
                }
            }
        }
        assert!(found > 100_000, "{found}");
    }

    #[test]
    fn json_string_with_escapes_is_the_text_it_spells() {
        // Pieces of every kind, three in a row, with runs of every length around a block
        // between them and text of every such length after the string: the span, the length
        // and the bytes are those of a reader of single bytes, in storage of exactly the text.
        const PIECES: [&str; 23] = [
            "\\n", "\\\"", "\\\\", "\\/", "\\b\\f\\r\\t", "\\u0041", "\\u00e9", "\\u65E5", "\\ud83d\\ude42", "\\n\\n\\n\\n\\n\\n\\n\\n\\n",
            "\\u65e5\\u672c\\u8a9e", "\\x", "\\u12", "\\u12g4", "\\ud83d", "\\ud83d\\n", "\\ude42", "\\uD83D\\u0041", "\u{1f}", "\n", "\\",
            "\u{65e5}\u{672c}", "",
        ];
        let runs = ["", "a", "ab", "seven b", "fifteen bytes..", "sixteen bytes...", "seventeen bytes..", "thirty-three bytes of clean text."];
        let (mut texts, mut whole, mut cut) = (0, 0, 0);
        for (first, second, third) in PIECES.iter().flat_map(|a| PIECES.iter().flat_map(move |b| PIECES.iter().map(move |c| (a, b, c)))) {
            for (turn, run) in runs.iter().enumerate() {
                let between = runs[(turn + first.len() + third.len()) % runs.len()];
                let body = format!("{run}{first}{between}{second}{run}{third}{between}");
                for (shift, after) in [(0, ""), (1, ","), (5, ",\"fifteen more\"]"), (15, ",\"more than a block\"]")] {
                    let src = format!("{}\"{body}\"{after}", " ".repeat(shift));
                    let src = src.as_bytes();
                    let want = spelled(src, shift);
                    let got = json_string_span(src, shift);
                    assert_eq!(json_string_end(src, shift), want.as_ref().map(|(_, _, next)| *next), "{body}");
                    // The same in one pass, into rooms which hold the text and into smaller ones.
                    let rest = &src[shift + 1..];
                    let clean = json_clean_run(rest);
                    assert_eq!(clean.len, rest.iter().copied().position(json_needs_escape).unwrap_or(rest.len()), "{body}");
                    let length = want.as_ref().map_or(body.len(), |(text, ..)| text.len());
                    for size in [0, 1, length / 2, length.saturating_sub(1), length, length + 15, length + 16, length + 40] {
                        if rest[clean.len] == b'"' { break }
                        let mut room = vec![MaybeUninit::new(0xa5u8); size + 24];
                        let Some((text, raw)) = json_escaped_text(rest, clean, &mut room[..size]) else {
                            assert!(want.is_none(), "{body} in {size}");
                            continue;
                        };
                        let (wanted, _, next) = want.as_ref().expect("a string");
                        assert_eq!((text.len(), shift + raw + 2), (wanted.len(), *next), "{body} in {size}");
                        // SAFETY: every byte of the room was written above.
                        let written = room.iter().map(|byte| unsafe { byte.assume_init() });
                        assert!(written.skip(size).all(|byte| byte == 0xa5), "{body} in {size}");
                        if matches!(text, JsonText::Written(_)) { whole += 1 } else { cut += 1 }
                        let mut storage = vec![0xa5; wanted.len() + 24];
                        // SAFETY: the storage is apart from the room and holds the text.
                        assert_eq!(unsafe { text.put(room.as_ptr().cast(), storage.as_mut_ptr()) }, Some(()));
                        let (text, after) = storage.split_at(wanted.len());
                        assert!(text == &wanted[..] && after.iter().all(|&byte| byte == 0xa5), "{body} in {size}");
                    }
                    let (Some((text, escaped, next)), Some((token, end))) = (&want, &got) else {
                        assert!(want.is_none() && got.is_none(), "{body}");
                        // A string which does not end is none, whatever was read of it.
                        assert!(json_string_span(&src[..shift + 1 + body.len()], shift).is_none());
                        continue;
                    };
                    assert_eq!((token.raw, *end), (&src[shift + 1..next - 1], *next), "{body}");
                    assert_eq!(token.escaped_len, escaped.then_some(text.len()), "{body}");
                    // The bytes after the storage are as they were, and storage of another
                    // length is refused with nothing written after it.
                    let mut storage = vec![0xa5; text.len() + 40];
                    assert_eq!(json_unescape_to(token.raw, &mut storage[..text.len()]), Some(text.len()), "{body}");
                    assert_eq!(&storage[..text.len()], &text[..], "{body}");
                    assert!(storage[text.len()..].iter().all(|&byte| byte == 0xa5), "{body}");
                    for other in [text.len().wrapping_sub(1), text.len().wrapping_sub(4), text.len().wrapping_sub(16), text.len() + 1, text.len() + 17, 0] {
                        if other != text.len() && other <= storage.len() {
                            storage.fill(0xa5);
                            assert_eq!(json_unescape_to(token.raw, &mut storage[..other]), None, "{body} in {other}");
                            assert!(storage[other..].iter().all(|&byte| byte == 0xa5), "{body} in {other}");
                        }
                    }
                    // A name with one other byte, each place of them in turn, is another.
                    assert!(json_string_equals(token.raw, text), "{body}");
                    let mut other = text.clone();
                    if let Some(byte) = other.get_mut(texts % text.len().max(1)) {
                        *byte ^= 1;
                        assert!(!json_string_equals(token.raw, &other), "{body}");
                    }
                    texts += 1;
                }
            }
        }
        // The others of the 389,344 are no string.
        assert_eq!(texts, 79_132);
        assert!(whole > 200_000 && cut > 200_000, "{whole} {cut}");
        // A text which has none of the bytes is one run and no string.
        for length in 0..=70 {
            let text = vec![b'x'; length];
            assert_eq!(json_clean_run(&text).len, length);
            assert!(json_escaped_text(&text, json_clean_run(&text), &mut [MaybeUninit::uninit(); 100]).is_none());
        }
        // What is no escape is no text, in storage of any length.
        for raw in ["a\"b", "\u{1f}", "sixteen bytes...\\x", "sixteen bytes...\\u12", "\\ud83d", "a\\", "\\ud83d\\u0041 and more than a block of text"] {
            for length in 0..=raw.len() {
                assert_eq!(json_unescape_to(raw.as_bytes(), &mut vec![0; length]), None, "{raw} in {length}");
            }
        }
    }

    #[test]
    fn json_string_chunks_share_decoded_length_bytes_and_key_equality() {
        let prefix = "界".repeat(29);
        for (escape, decoded) in [
            (r#"\""#, "\""),
            (r"\\", "\\"),
            (r"\/", "/"),
            (r"\b", "\u{8}"),
            (r"\f", "\u{c}"),
            (r"\n", "\n"),
            (r"\r", "\r"),
            (r"\t", "\t"),
            (r"\u0000", "\0"),
            (r"\u6771", "東"),
            (r"\uD83D\uDE42", "🙂"),
        ] {
            let raw = format!("{prefix}{escape}{prefix}{escape}");
            let expected = format!("{prefix}{decoded}{prefix}{decoded}");
            let mut out = vec![0; expected.len()];
            assert_eq!(
                json_unescape_to(raw.as_bytes(), &mut out),
                Some(expected.len())
            );
            assert_eq!(out, expected.as_bytes());
            assert!(json_string_equals(raw.as_bytes(), &out));
            assert!(!json_string_equals(raw.as_bytes(), &out[..out.len() - 1]));
            out.push(0);
            assert!(!json_string_equals(raw.as_bytes(), &out));
        }
    }
}
