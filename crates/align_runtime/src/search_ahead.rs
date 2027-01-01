//! Plan 502. The places of a byte in a text, found ahead for the searches of a loop over its lines. `as usize` is
//! of places in the text or the list, which are between zero and its length, and of numbers of bits.

use crate::block_search::marks_of_64;

/// Places for a whole block have to be left when one is looked at.
const PLACES: usize = 192;
/// So many blocks at once at most. The first time it is one, since a loop may end with the first line.
const BLOCKS: i64 = 16;

/// The list in the frame of a program. Codegen knows the first four fields, and sets `at`, `count`, `to` and `blocks` to
/// zero and `last` to -1 in front of the loop.
#[repr(C)]
pub struct SearchAhead {
    /// The next place in the list, and how many there are.
    at: i64,
    count: i64,
    /// What the program took last. No place between this and the next one of the list is left out.
    last: i64,
    /// The places are counted from here.
    from: i64,
    byte: i64,
    /// All places between `last` and this are in the list.
    to: i64,
    blocks: i64,
    places: [u32; PLACES],
}

pub const SEARCH_AHEAD_BYTES: usize = size_of::<SearchAhead>();
const _: () = assert!(SEARCH_AHEAD_BYTES == 7 * 8 + 4 * PLACES && PLACES >= 128);

/// The first `byte` of the list's text from `start` on, as a distance from there, or -1. The program calls this when the
/// next place of the list is not the answer.
///
/// # Safety
/// The text can be read, and is the same as in all calls since the list was empty. `list` is one which these calls and the
/// program have kept.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_str_find_next(text: *const u8, len: i64, list: *mut SearchAhead, start: i64) -> i64 {
    let Ok(size) = usize::try_from(len) else { return -1 };
    if size == 0 || start < 0 || start >= len || text.is_null() {
        return -1;
    }
    // SAFETY: a text of this length, and a list which nobody else has.
    let (text, list) = unsafe { (core::slice::from_raw_parts(text, size), &mut *list) };
    let mut scan = start;
    if start > list.last && start <= list.to {
        while let Some(&place) = list.places.get(list.at as usize).filter(|_| list.at < list.count) {
            let place = list.from + i64::from(place);
            list.at += 1;
            if place >= start {
                list.last = place;
                return place - start;
            }
        }
        scan = list.to;
    } else {
        list.blocks = 0;
    }
    list.last = start - 1;
    let byte = list.byte as u8;
    while scan < len {
        list.from = scan;
        list.blocks = (list.blocks * 2).clamp(1, BLOCKS);
        let (end, count) = mark(text, scan as usize, byte, list.blocks, &mut list.places);
        (scan, list.to, list.count) = (end as i64, end as i64, count as i64);
        if count > 0 {
            let place = list.from + i64::from(list.places[0]);
            (list.at, list.last) = (1, place);
            return place - start;
        }
        // Where the byte is seldom, `memchr` is as fast or faster.
        if list.blocks == BLOCKS {
            scan = memchr::memchr(byte, &text[end..]).map_or(len, |at| scan + at as i64);
        }
    }
    (list.at, list.count, list.to) = (0, 0, len);
    -1
}

/// Note the places of `byte` in some blocks of 64 bytes from `from` on. Returns where the last one ends, and their count.
/// The count of places in a block has no pattern, so the first four are written in any case, as simdjson does.
#[inline(always)]
fn mark(text: &[u8], from: usize, byte: u8, blocks: i64, places: &mut [u32; PLACES]) -> (usize, usize) {
    let (mut at, mut count) = (from, 0);
    for _ in 0..blocks {
        let rest = &text[at..];
        let (mut marks, size) = match rest.first_chunk::<64>() {
            Some(block) => (marks_of_64(block, byte), 64),
            None => (marks_of_end(text, rest, byte), rest.len()),
        };
        let Some(room) = places[count..].first_chunk_mut::<64>() else { break };
        let found = marks.count_ones() as usize;
        for group in room.as_chunks_mut::<4>().0.iter_mut().take(found.div_ceil(4).max(1)) {
            for place in group {
                *place = (at - from) as u32 + marks.trailing_zeros();
                marks &= marks.wrapping_sub(1);
            }
        }
        (at, count) = (at + size, count + found);
        if size < 64 {
            break;
        }
    }
    (at, count)
}

/// The marks of the last bytes of a text, less than 64.
#[inline(always)]
fn marks_of_end(text: &[u8], rest: &[u8], byte: u8) -> u64 {
    if rest.is_empty() {
        return 0;
    }
    if let Some(block) = text.last_chunk::<64>() {
        return marks_of_64(block, byte) >> (64 - rest.len());
    }
    let mut block = [!byte; 64];
    block[..rest.len()].copy_from_slice(rest);
    marks_of_64(&block, byte)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty(byte: u8) -> SearchAhead {
        SearchAhead { at: 0, count: 0, last: -1, from: 0, byte: i64::from(byte), to: 0, blocks: 0, places: [0; PLACES] }
    }

    /// As the program does it.
    fn next(text: &[u8], list: &mut SearchAhead, start: usize) -> i64 {
        let start = start as i64;
        if list.at < list.count {
            let place = list.from + i64::from(list.places[list.at as usize]);
            if place >= start && start > list.last {
                list.at += 1;
                list.last = place;
                return place - start;
            }
        }
        // SAFETY: the text is a slice, and the list is only used with it.
        unsafe { align_rt_str_find_next(text.as_ptr(), text.len() as i64, list, start) }
    }

    fn plain(text: &[u8], start: usize) -> i64 {
        text[start..].iter().position(|&byte| byte == b'\n').map_or(-1, |at| at as i64)
    }

    /// Texts of every length up to 200 and some long ones, with the byte seldom, often and everywhere: line by line, and with
    /// jumps in both directions.
    #[test]
    fn places_found_ahead_are_those_of_plain_searches() {
        let mut random = 7_u64;
        let mut draw = |below: u64| {
            random = random.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
            (random >> 33) % below
        };
        for len in (0..200).chain([1_000, 1_087, 5_000, 9_999]) {
            for often in [1, 2, 9, 40, 300, 4_000] {
                let text: Vec<u8> = (0..len).map(|_| if draw(often) == 0 { b'\n' } else { b'\x0b' + draw(200) as u8 }).collect();
                let (mut list, mut at) = (empty(b'\n'), 0);
                while at < len {
                    let found = next(&text, &mut list, at);
                    assert_eq!(found, plain(&text, at), "{len} {often} {at}");
                    if found < 0 {
                        // Again, and in front of the end.
                        assert_eq!(next(&text, &mut list, len - 1), plain(&text, len - 1));
                        break;
                    }
                    at += found as usize + 1;
                }
                let mut list = empty(b'\n');
                for _ in 0..if len > 0 { 60 } else { 0 } {
                    at = match draw(4) {
                        0 => draw(len as u64) as usize,
                        1 => at.saturating_sub(draw(70) as usize),
                        _ => at + draw(90) as usize,
                    } % len;
                    assert_eq!(next(&text, &mut list, at), plain(&text, at), "{len} {often} {at}");
                }
            }
        }
    }

    #[test]
    fn nothing_is_read_outside_of_a_text() {
        let mut list = empty(b'\n');
        let text = [b'\n'; 65];
        for (pointer, len, start) in [(core::ptr::null(), 5, 0), (text.as_ptr(), 0, 0), (text.as_ptr(), -1, 0), (text.as_ptr(), 5, 5), (text.as_ptr(), 5, -1)] {
            // SAFETY: nothing of the text may be read.
            assert_eq!(unsafe { align_rt_str_find_next(pointer, len, &mut list, start) }, -1);
        }
        for start in 0..65 {
            assert_eq!(next(&text[..start + 1], &mut empty(b'\n'), start), 0);
            assert_eq!(next(&text[..start], &mut empty(b'\n'), 0), if start == 0 { -1 } else { 0 });
        }
    }
}
