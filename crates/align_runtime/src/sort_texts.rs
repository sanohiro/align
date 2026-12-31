//! Plan 476. `sort()` of texts by their bytes.
//!
//! Comparing two texts follows two pointers and branches on what it finds, and a sort does that 17 times for
//! each of 100,000 texts. Here eight bytes of each text are read once, and numbers are sorted. Only texts which are
//! the same there are looked at again, eight bytes further.

use crate::sort_ints::{mend, room, sort_unlike};
use crate::{AlignStr, safe_slice, text_order};
use std::mem::MaybeUninit;

/// So few texts are compared directly.
const FEW: usize = 12;
/// So often most texts may turn out to be the same in eight more bytes, before the rest of them is compared. Where one
/// text after the other ends, it would go on for as many times as there are texts.
const MOST: u32 = 2;

/// # Safety
/// `data` holds `count` texts which nothing else reads or writes during the call, and their bytes can be read.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_sort_str(data: *mut AlignStr, count: i64) {
    let Ok(count) = usize::try_from(count) else { return };
    if count < 2 || data.is_null() {
        return;
    }
    let texts = unsafe { std::slice::from_raw_parts_mut(data, count) };
    if texts.windows(2).all(|pair| less(&pair[1], &pair[0])) {
        return texts.reverse();
    }
    sort(texts);
}

/// What is sorted by a text.
pub(crate) trait Text: Copy {
    fn view(&self) -> AlignStr;
    /// Decides between equal texts, if somebody can tell them apart.
    fn place(&self) -> usize;
}

impl Text for AlignStr {
    fn view(&self) -> AlignStr {
        *self
    }
    fn place(&self) -> usize {
        0
    }
}

pub(crate) fn less<T: Text>(a: &T, b: &T) -> bool {
    unsafe { text_order(bytes(a), bytes(b)).then_with(|| a.place().cmp(&b.place())).is_lt() }
}

pub(crate) fn sort<T: Text>(texts: &mut [T]) {
    let count = texts.len();
    if count <= FEW {
        return by_rest(texts, 0);
    }
    if count <= 32 {
        if mend::<_, false>(texts, &mut [const { MaybeUninit::uninit() }; 32], less, sort) {
            return;
        }
        let mut order = [0; 32];
        let mut spare = [texts[0]; 32];
        return unsafe { by_heads(texts, &mut order[..count], &mut spare[..count], 0, 0) };
    }
    if u32::try_from(count).is_ok()
        && let Some(mut spare) = room(count)
    {
        if mend::<_, false>(texts, spare.spare_capacity_mut(), less, sort) {
            return;
        }
        if let Some(mut order) = room(count) {
            order.resize(count, 0);
            spare.extend_from_slice(texts);
            return unsafe { by_heads(texts, &mut order, &mut spare, 0, 0) };
        }
    }
    by_rest(texts, 0);
}

/// Compares the texts behind their first `from` bytes.
fn by_rest<T: Text>(texts: &mut [T], from: usize) {
    texts.sort_by(|a, b| unsafe {
        text_order(&bytes(a)[from..], &bytes(b)[from..]).then_with(|| a.place().cmp(&b.place()))
    });
}

/// # Safety
/// The bytes of the text can be read while the answer is in use.
#[inline(always)]
unsafe fn bytes<'a>(text: &impl Text) -> &'a [u8] {
    let text = text.view();
    unsafe { safe_slice(text.ptr, text.len) }
}

/// Sorts texts which share their first `known` bytes. `order` and `spare` are room for as many entries. So many
/// times before, eight bytes told less than half of the texts from these.
///
/// # Safety
/// The bytes of all texts can be read, and there are less than `2^32`.
unsafe fn by_heads<T: Text>(texts: &mut [T], order: &mut [u128], spare: &mut [T], known: usize, before: u32) {
    let from = shared(texts, known);
    // The next eight bytes, how many there are, and where the text is now. All differ.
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
        if end - start > 1 && alike as u32 != 9 {
            // Texts which end within these eight bytes are the same.
            texts[start..end].sort_unstable_by_key(T::place);
        } else if end - start > 1 {
            let (texts, next) = (&mut texts[start..end], from + 8);
            let times = before + u32::from(end - start > count / 2);
            if end - start <= FEW || times > MOST {
                by_rest(texts, next);
            } else {
                unsafe { by_heads(texts, &mut order[start..end], &mut spare[start..end], next, times) };
            }
        }
        start = end;
    }
}

/// How many bytes all texts share, of which `from` are known.
fn shared<T: Text>(texts: &[T], from: usize) -> usize {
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
    use crate::sort_ints::tests::MEMORY;

    /// Texts which are the same in many bytes, all or most of them, end within them, hold zeros or are each other's
    /// beginning, for lengths around each threshold and input which is in order or nearly so. Each view is there once,
    /// which the addresses tell.
    #[test]
    fn texts_are_sorted_in_every_way() {
        let mut state = 1u64;
        let mut random = |below: usize| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) as usize % below
        };
        let letters = |bytes: &[usize]| bytes.iter().map(|&byte| [0, 1, b'a', b'b', 255][byte]).collect::<Vec<u8>>();
        for form in 0..10 {
            for count in [0, 1, 2, 3, 8, 9, 31, 32, 33, 100, 127, 128, 129, 1000] {
                let texts: Vec<Vec<u8>> = (0..count)
                    .map(|_| match form {
                        0 => letters(&(0..random(4)).map(|_| random(5)).collect::<Vec<_>>()),
                        1 => letters(&(0..random(30)).map(|_| random(2) * 2).collect::<Vec<_>>()),
                        2 => format!("the same beginning of all {}", random(300)).into_bytes(),
                        3 => format!("{}{}", ["first/", "second/part/"][random(2)].repeat(3), random(1000)).into_bytes(),
                        4 => vec![b'a'; random(200)],
                        5 => [vec![0; random(20)], vec![b'a'; random(2)]].concat(),
                        6 => random(1 << 30).to_string().into_bytes(),
                        7 if random(50) == 0 => b"another".to_vec(),
                        7 => format!("most have the same beginning {}", random(1000)).into_bytes(),
                        8 => format!("{}{}", ["eight by", "none"][random(3) / 2], random(1000)).into_bytes(),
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
                let mut far = expected.clone();
                (1..count).step_by(60).for_each(|i| far.swap(i, random(count)));
                let mut lists = expected.clone();
                lists.rotate_left(count / 3);
                let mut before = expected.clone();
                before.rotate_right(count.min(12));
                for input in [views, nearly, added, falling, far, lists, before, expected.clone()] {
                    for requests in [usize::MAX, 0, 1, 2, 3] {
                        let mut expected = input.clone();
                        expected.sort();
                        // An empty text has no address in a program.
                        let view = |text: &&[u8]| AlignStr {
                            ptr: if text.is_empty() { std::ptr::null() } else { text.as_ptr() },
                            len: text.len() as i64,
                        };
                        let mut sorted: Vec<AlignStr> = input.iter().map(view).collect();
                        MEMORY.set(requests);
                        unsafe { align_rt_sort_str(sorted.as_mut_ptr(), count as i64) };
                        MEMORY.set(usize::MAX);
                        for (sorted, expected) in sorted.iter().zip(&expected) {
                            assert_eq!(unsafe { bytes(sorted) }, *expected, "form {form}, {count} texts");
                        }
                        let mut addresses: Vec<_> = sorted.iter().map(|text| text.ptr).collect();
                        let mut wanted: Vec<_> = input.iter().map(|text| view(text).ptr).collect();
                        addresses.sort();
                        wanted.sort();
                        assert!(addresses == wanted, "form {form}, {count} texts, a view is lost");
                    }
                }
            }
        }
        // Nothing to sort, whatever the address.
        unsafe { align_rt_sort_str(std::ptr::null_mut(), 5) };
        unsafe { align_rt_sort_str(std::ptr::NonNull::dangling().as_ptr(), -1) };
    }

    /// Each text is the beginning of the next one, so eight more bytes tell one text from the others at a time.
    #[test]
    fn beginnings_of_one_text_need_no_deep_stack() {
        let sort = || {
            let text = vec![b'a'; 16 * 3000];
            let view = |i: usize| AlignStr { ptr: text.as_ptr(), len: 16 * (i * 7 % 3000) as i64 };
            let mut texts: Vec<AlignStr> = (0..3000).map(view).collect();
            unsafe { align_rt_sort_str(texts.as_mut_ptr(), 3000) };
            assert!(texts.iter().zip(0..).all(|(text, i)| text.len == 16 * i));
        };
        std::thread::Builder::new().stack_size(128 << 10).spawn(sort).unwrap().join().unwrap();
    }
}
