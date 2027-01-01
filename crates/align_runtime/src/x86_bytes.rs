//! x86-64 byte kernels. Callers check non-baseline features once per input.
//! Only complete input blocks are loaded. Scalar code owns every codec tail.
use core::arch::x86_64::*;

#[target_feature(enable = "ssse3")]
pub(super) unsafe fn find_ascii(text: &[u8], set: &[u8]) -> Option<usize> {
    let mut bits = [0u8; 16];
    for &b in set {
        bits[usize::from(b & 15)] |= 1 << (b >> 4);
    }
    // SAFETY: the table and every block have sixteen readable bytes.
    let rows = unsafe { _mm_loadu_si128(bits.as_ptr().cast()) };
    let positions = _mm_setr_epi8(1, 2, 4, 8, 16, 32, 64, -128, 0, 0, 0, 0, 0, 0, 0, 0);
    let hits = |block: &[u8; 16]| {
        // SAFETY: unaligned full block.
        let v = unsafe { _mm_loadu_si128(block.as_ptr().cast()) };
        // PSHUFB zeros non-ASCII lanes. Mask off the adjacent byte after the shift.
        let high = _mm_and_si128(_mm_srli_epi16(v, 4), _mm_set1_epi8(15));
        let hit = _mm_and_si128(_mm_shuffle_epi8(rows, v), _mm_shuffle_epi8(positions, high));
        _mm_movemask_epi8(_mm_cmpeq_epi8(hit, _mm_setzero_si128())) ^ 0xffff
    };
    let (blocks, tail) = text.as_chunks::<16>();
    for (i, block) in blocks.iter().enumerate() {
        let mask = hits(block);
        if mask != 0 {
            return Some(i * 16 + super::block_search::first_mark(u64::from(mask.cast_unsigned())));
        }
    }
    if !tail.is_empty() {
        // Overlap only bytes already rejected.
        let mask = hits(text.last_chunk()?);
        if mask != 0 {
            return Some(
                text.len() - 16 + super::block_search::first_mark(u64::from(mask.cast_unsigned())),
            );
        }
    }
    None
}

/// Wrapping subtraction puts the inclusive ASCII interval at -128..=-128+span.
#[target_feature(enable = "ssse3")]
#[inline]
fn between(v: __m128i, first: i8, last: i8) -> __m128i {
    let biased = _mm_add_epi8(v, _mm_set1_epi8(i8::MIN.wrapping_sub(first)));
    _mm_cmpgt_epi8(_mm_set1_epi8(i8::MIN + (last - first) + 1), biased)
}

#[target_feature(enable = "ssse3")]
pub(super) unsafe fn base64<'a>(input: &'a [u8], url: bool, out: &mut Vec<u8>) -> Option<&'a [u8]> {
    let (a, b) = if url { (45, 95) } else { (43, 47) };
    let (blocks, tail) = input.as_chunks::<16>();
    for block in blocks {
        // SAFETY: unaligned full block.
        let v = unsafe { _mm_loadu_si128(block.as_ptr().cast()) };
        let upper = between(v, 65, 90);
        let lower = between(v, 97, 122);
        let digit = between(v, 48, 57);
        let x = _mm_cmpeq_epi8(v, _mm_set1_epi8(a));
        let y = _mm_cmpeq_epi8(v, _mm_set1_epi8(b));
        let letters = _mm_or_si128(upper, lower);
        let other = _mm_or_si128(digit, _mm_or_si128(x, y));
        if _mm_movemask_epi8(_mm_or_si128(letters, other)) != 0xffff {
            return None;
        }
        let offset = |mask, delta| _mm_and_si128(mask, _mm_set1_epi8(delta));
        let alpha = _mm_or_si128(offset(upper, -65), offset(lower, 26 - 97));
        let special = _mm_or_si128(offset(x, 62 - a), offset(y, 63 - b));
        let values = _mm_add_epi8(
            v,
            _mm_or_si128(alpha, _mm_or_si128(special, offset(digit, 52 - 48))),
        );
        // Join pairs of sextets into 12 bits, then pairs of those into 24 bits.
        let pairs = _mm_maddubs_epi16(values, _mm_set1_epi16(0x0140));
        let words = _mm_madd_epi16(pairs, _mm_set1_epi32(0x0001_1000));
        let bytes = _mm_shuffle_epi8(
            words,
            _mm_setr_epi8(2, 1, 0, 6, 5, 4, 10, 9, 8, 14, 13, 12, -1, -1, -1, -1),
        );
        out.extend_from_slice(&_mm_cvtsi128_si64(bytes).to_le_bytes());
        out.extend_from_slice(&_mm_cvtsi128_si32(_mm_srli_si128(bytes, 8)).to_le_bytes());
    }
    Some(tail)
}

#[target_feature(enable = "ssse3")]
pub(super) unsafe fn hex<'a>(input: &'a [u8], out: &mut Vec<u8>) -> Option<&'a [u8]> {
    let (blocks, tail) = input.as_chunks::<16>();
    for block in blocks {
        // SAFETY: unaligned full block.
        let v = unsafe { _mm_loadu_si128(block.as_ptr().cast()) };
        let alpha = between(_mm_or_si128(v, _mm_set1_epi8(32)), 97, 102);
        if _mm_movemask_epi8(_mm_or_si128(alpha, between(v, 48, 57))) != 0xffff {
            return None;
        }
        let low = _mm_and_si128(v, _mm_set1_epi8(15));
        let nibbles = _mm_add_epi8(low, _mm_and_si128(alpha, _mm_set1_epi8(9)));
        let pairs = _mm_maddubs_epi16(nibbles, _mm_set1_epi16(0x0110));
        let bytes = _mm_packus_epi16(pairs, pairs);
        out.extend_from_slice(&_mm_cvtsi128_si64(bytes).to_le_bytes());
    }
    Some(tail)
}

/// Write directly into uncommitted builder storage. Only commit the length on success.
///
/// # Safety
/// `body` has `room` writable bytes disjoint from `text`.
pub(super) unsafe fn json_body(text: &[u8], body: *mut u8, room: usize) -> Option<usize> {
    let mut spare = room.checked_sub(text.len())?;
    let mut out = body;
    let mut pos = 0;
    // SAFETY: each byte has one reserved slot. Debit spare before writing any expansion.
    // SSE2 is baseline, and each vector read is confined to a complete block.
    unsafe {
        while pos < text.len() {
            let remaining = text.len() - pos;
            let count = remaining.min(16);
            let mut mask = if remaining >= 16 {
                super::json_escape_mask_sse2(text.as_ptr().add(pos))
            } else if text.len() >= 16 {
                // Discard flags from the already written portion of the last block.
                super::json_escape_mask_sse2(text.as_ptr().add(text.len() - 16)) >> (16 - count)
            } else {
                text[pos..].iter().rev().fold(0u16, |mask, &b| {
                    mask << 1 | u16::from(super::json_needs_escape(b))
                })
            };
            if mask == 0 && count == 16 {
                _mm_storeu_si128(out.cast(), _mm_loadu_si128(text.as_ptr().add(pos).cast()));
                pos += 16;
                out = out.add(16);
                continue;
            }
            let end = pos + count;
            let mut start = pos;
            while mask != 0 {
                let at = pos + super::block_search::first_mark(u64::from(mask));
                mask &= mask - 1;
                let byte = text[at];
                let letter = super::json_escape_letter(byte);
                spare = spare.checked_sub(if letter == 0 { 5 } else { 1 })?;
                core::ptr::copy_nonoverlapping(text.as_ptr().add(start), out, at - start);
                out = out.add(at - start);
                if letter == 0 {
                    const HEX: &[u8; 16] = b"0123456789abcdef";
                    out.cast::<[u8; 6]>().write([
                        b'\\',
                        b'u',
                        b'0',
                        b'0',
                        b'0' + (byte >> 4),
                        HEX[usize::from(byte & 15)],
                    ]);
                    out = out.add(6);
                } else {
                    out.cast::<[u8; 2]>().write([b'\\', letter]);
                    out = out.add(2);
                }
                start = at + 1;
            }
            core::ptr::copy_nonoverlapping(text.as_ptr().add(start), out, end - start);
            out = out.add(end - start);
            pos = end;
        }
    }
    Some(room - spare)
}
