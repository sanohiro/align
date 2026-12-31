//! Plan 476. `sort()` of texts by their bytes.
//!
//! Comparing two texts follows two pointers and branches on what it finds, and a sort does that 17 times for
//! each of 100,000 texts. Here eight bytes of each text are read once, and numbers are sorted. Only texts which are
//! the same there are looked at again, eight bytes further.

use crate::sort_ints::{COUNTED, room, sort_unlike};
use crate::{AlignStr, safe_slice};

/// So few texts are compared directly.
const FEW: usize = 8;

/// # Safety
/// `data` holds `count` texts which nothing else reads or writes during the call, and their bytes can be read.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_sort_str(data: *mut AlignStr, count: i64) {
    let Ok(count) = usize::try_from(count) else { return };
    if count < 2 || data.is_null() {
        return;
    }
    let texts = unsafe { std::slice::from_raw_parts_mut(data, count) };
    if count <= FEW {
        return by_rest(texts, 0);
    }
    if mended(texts) {
        return;
    }
    if count <= 32 {
        let mut order = [0; 32];
        let mut spare = [AlignStr { ptr: std::ptr::null(), len: 0 }; 32];
        return unsafe { by_heads(texts, &mut order[..count], &mut spare[..count], 0) };
    }
    if u32::try_from(count).is_ok()
        && let (Some(mut order), Some(mut spare)) = (room(count), room(count))
    {
        order.resize(count, 0);
        spare.extend_from_slice(texts);
        return unsafe { by_heads(texts, &mut order, &mut spare, 0) };
    }
    by_rest(texts, 0);
}

/// Compares the texts behind their first `from` bytes.
fn by_rest(texts: &mut [AlignStr], from: usize) {
    texts.sort_by(|a, b| unsafe { bytes(a)[from..].cmp(&bytes(b)[from..]) });
}

/// Sorts texts of which all are in their place, or in a short input a few are not. Answers `false` for others, and
/// has only changed their order then.
fn mended(texts: &mut [AlignStr]) -> bool {
    let count = texts.len();
    let mut left = if count < COUNTED { 2 + count / 32 } else { 0 };
    for i in 1..count {
        let text = texts[i];
        let behind = |other: &AlignStr| unsafe { bytes(other) > bytes(&text) };
        if !behind(&texts[i - 1]) {
            continue;
        }
        if left == 0 {
            return false;
        }
        left -= 1;
        let at = if i > 1 && behind(&texts[i - 2]) { texts[..i - 2].partition_point(|other| !behind(other)) } else { i - 1 };
        texts.copy_within(at..i, at + 1);
        texts[at] = text;
    }
    true
}

/// # Safety
/// The bytes of the text can be read while the answer is in use.
#[inline(always)]
unsafe fn bytes<'a>(text: &AlignStr) -> &'a [u8] {
    unsafe { safe_slice(text.ptr, text.len) }
}

/// Sorts texts which share their first `from` bytes. `order` and `spare` are room for as many entries.
///
/// # Safety
/// The bytes of all texts can be read, and there are less than `2^32`.
unsafe fn by_heads(texts: &mut [AlignStr], order: &mut [u128], spare: &mut [AlignStr], from: usize) {
    let from = shared(texts, from);
    // The next eight bytes, how many there are, and the place. All differ, and equal texts stay as they are.
    for (i, (order, text)) in order.iter_mut().zip(&*texts).enumerate() {
        let text = unsafe { bytes(text) };
        *order = u128::from(head(text, from)) << 64 | ((text.len() - from).min(9) as u128) << 32 | i as u128;
    }
    sort_unlike(order);
    for (spare, &order) in spare.iter_mut().zip(&*order) {
        *spare = texts[order as u32 as usize];
    }
    texts.copy_from_slice(spare);
    let count = texts.len();
    let mut start = 0;
    while start < count {
        let alike = order[start] >> 32;
        let mut end = start + 1;
        while end < count && order[end] >> 32 == alike {
            end += 1;
        }
        // Texts which end within these eight bytes are the same.
        if end - start > 1 && alike as u32 == 9 {
            let (texts, from) = (&mut texts[start..end], from + 8);
            // Where most are the same again, the same would go on for as long as the texts are.
            if end - start <= FEW || end - start > count / 2 {
                by_rest(texts, from);
            } else {
                unsafe { by_heads(texts, &mut order[start..end], &mut spare[start..end], from) };
            }
        }
        start = end;
    }
}

/// How many bytes all texts share, of which `from` are known.
fn shared(texts: &[AlignStr], from: usize) -> usize {
    let first = unsafe { bytes(&texts[0]) };
    let mut shared = first.len();
    for text in &texts[1..] {
        if shared == from {
            break;
        }
        let text = unsafe { bytes(text) };
        shared = shared.min(text.len());
        if first[from..shared] != text[from..shared] {
            shared = from + first[from..shared].iter().zip(&text[from..shared]).take_while(|(a, b)| a == b).count();
        }
    }
    shared
}

/// The eight bytes behind the first `from` as a number, with zeros behind the end.
#[inline(always)]
fn head(text: &[u8], from: usize) -> u64 {
    let left = text.len() - from;
    if let Some(eight) = text[from..].first_chunk() {
        return u64::from_be_bytes(*eight);
    }
    if left == 0 {
        return 0;
    }
    if let Some(eight) = text.last_chunk() {
        return u64::from_be_bytes(*eight) << (64 - 8 * left);
    }
    let value = if let (Some(first), Some(last)) = (text.first_chunk(), text.last_chunk()) {
        u64::from(u32::from_be_bytes(*first)) << (8 * (text.len() - 4)) | u64::from(u32::from_be_bytes(*last))
    } else {
        text.iter().fold(0, |value, &byte| value << 8 | u64::from(byte))
    };
    value << (64 - 8 * left)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sort_ints::tests::NO_MEMORY;

    /// Texts which are the same in many bytes, end within them, hold zeros or are each other's beginning, for
    /// lengths around each threshold and input which is in order or nearly so. Equal ones keep their order, which
    /// their addresses tell.
    #[test]
    fn texts_are_sorted_in_every_way() {
        let mut state = 1u64;
        let mut random = |below: usize| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) as usize % below
        };
        let letters = |bytes: &[usize]| bytes.iter().map(|&byte| [0, 1, b'a', b'b', 255][byte]).collect::<Vec<u8>>();
        for form in 0..8 {
            for count in [0, 1, 2, 3, 8, 9, 31, 32, 33, 100, 127, 128, 129, 1000, 4000] {
                let texts: Vec<Vec<u8>> = (0..count)
                    .map(|_| match form {
                        0 => letters(&(0..random(4)).map(|_| random(5)).collect::<Vec<_>>()),
                        1 => letters(&(0..random(30)).map(|_| random(2) * 2).collect::<Vec<_>>()),
                        2 => format!("the same beginning of all {}", random(300)).into_bytes(),
                        3 => format!("{}{}", ["first/", "second/part/"][random(2)].repeat(3), random(1000)).into_bytes(),
                        4 => vec![b'a'; random(200)],
                        5 => [vec![0; random(20)], vec![b'a'; random(2)]].concat(),
                        6 => random(1 << 30).to_string().into_bytes(),
                        _ => b"one".to_vec(),
                    })
                    .collect();
                let views: Vec<&[u8]> = texts.iter().map(|text| text.as_slice()).collect();
                let mut expected = views.clone();
                expected.sort();
                let mut nearly = expected.clone();
                (1..count).step_by(50).for_each(|i| nearly.swap(i, i - 1));
                let mut added = expected.clone();
                added[count - count.min(count / 10 + 1)..].reverse();
                let falling: Vec<&[u8]> = expected.iter().rev().copied().collect();
                for input in [views, nearly, added, falling, expected.clone()] {
                    for no_memory in [false, true] {
                        let mut expected = input.clone();
                        expected.sort();
                        // An empty text has no address in a program.
                        let view = |text: &&[u8]| AlignStr {
                            ptr: if text.is_empty() { std::ptr::null() } else { text.as_ptr() },
                            len: text.len() as i64,
                        };
                        let mut sorted: Vec<AlignStr> = input.iter().map(view).collect();
                        NO_MEMORY.set(no_memory);
                        unsafe { align_rt_sort_str(sorted.as_mut_ptr(), count as i64) };
                        NO_MEMORY.set(false);
                        for (sorted, expected) in sorted.iter().zip(&expected) {
                            assert_eq!(unsafe { bytes(sorted) }, *expected, "form {form}, {count} texts");
                            if !expected.is_empty() {
                                assert_eq!(sorted.ptr, expected.as_ptr(), "form {form}, {count} texts, equal ones");
                            }
                        }
                    }
                }
            }
        }
        // Nothing to sort, whatever the address.
        unsafe { align_rt_sort_str(std::ptr::null_mut(), 5) };
        unsafe { align_rt_sort_str(std::ptr::NonNull::dangling().as_ptr(), -1) };
    }
}
