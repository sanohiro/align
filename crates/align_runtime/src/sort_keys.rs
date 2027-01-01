//! Plan 478. `sort_by_key`, and `sort()` of floats.
//!
//! The elements stay where they are while their keys are sorted. Each key is joined with the place of its element. Then
//! no two are the same, and any way to sort keeps elements of equal keys in their order. At last each element moves
//! once.
//!
//! A place is a `u32` where there are fewer than 2^32 elements, and a slot or a digit is smaller still, so `as usize` loses
//! nothing of them. Of a joined number it is followed by the mask of the place, which leaves out the key.

use crate::sort_ints::{self, FEW, move_by_digits, nearly, orderly, rounds, worth_moving};
use crate::sort_texts::{self, Text};
use crate::{AlignStr, panic_abort, safe_len};
use std::mem::MaybeUninit;

/// Elements of `size` bytes, as many as there are keys.
struct Elements {
    data: *mut u8,
    size: usize,
}

impl Elements {
    fn new(data: *mut u8, size: i64) -> Self {
        Self { data, size: safe_len(size).unwrap_or_else(|()| panic_abort("the size of a sorted element is not a length")) }
    }
}

/// # Safety
/// `data` holds `count` elements of `size` bytes, and `keys` as many keys. Nothing else reads or writes them during the
/// call. The keys have no meaning after it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_sort_by_int(data: *mut u8, keys: *mut i64, size: i64, count: i64) {
    if let Some(keys) = unsafe { several(keys, count) } {
        by_ints(Elements::new(data, size), keys);
    }
}

/// # Safety
/// As `align_rt_sort_by_int`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_sort_by_float(data: *mut u8, keys: *mut f64, size: i64, count: i64) {
    let Some(keys) = (unsafe { several(keys, count) }) else { return };
    let elements = Elements::new(data, size);
    if keys.iter().any(|key| key.is_nan()) {
        let mut order = room(keys.len());
        order.extend(keys.iter().copied().zip(0usize..));
        merge_sort(&mut order, |a, b| a.0 < b.0);
        return elements.arrange(order.iter().map(|&(_, place)| place));
    }
    let numbers = keys.as_mut_ptr().cast::<i64>();
    for (i, &key) in keys.iter().enumerate() {
        // SAFETY: a number is as large as the key it is written over, which was read and is not read again.
        unsafe { numbers.add(i).write(number(key)) };
    }
    // SAFETY: as above, and each is written.
    by_ints(elements, unsafe { std::slice::from_raw_parts_mut(numbers, count as usize) });
}

/// # Safety
/// As `align_rt_sort_by_int`, and the bytes of the texts can be read.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_sort_by_text(data: *mut u8, keys: *mut AlignStr, size: i64, count: i64) {
    let Some(keys) = (unsafe { several(keys, count) }) else { return };
    let (elements, count) = (Elements::new(data, size), keys.len());
    if keys.windows(2).all(|pair| !sort_texts::less(&pair[1], &pair[0])) {
        return;
    }
    if keys.windows(2).all(|pair| sort_texts::less(&pair[1], &pair[0])) {
        return elements.reverse(count);
    }
    let mut on_stack;
    let mut in_heap;
    let places = keys.iter().copied().zip(0usize..);
    let order = if count <= 32 {
        on_stack = [(keys[0], 0); 32];
        on_stack.iter_mut().zip(places).for_each(|(to, from)| *to = from);
        &mut on_stack[..count]
    } else {
        in_heap = room(count);
        in_heap.extend(places);
        &mut in_heap[..]
    };
    sort_texts::sort(order);
    elements.arrange(order.iter().map(|&(_, place)| place));
}

impl Text for (AlignStr, usize) {
    fn view(&self) -> AlignStr {
        self.0
    }
    fn view_mut(&mut self) -> &mut AlignStr {
        &mut self.0
    }
    fn place(&self) -> usize {
        self.1
    }
}

macro_rules! sorts {
    ($($float:ident $integer:ident $symbol:ident)*) => {$(
        /// # Safety
        /// `data` holds `count` floats which nothing else reads or writes during the call.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $symbol(data: *mut $float, count: i64) {
            let Some(floats) = (unsafe { several(data, count) }) else { return };
            if floats.iter().any(|float| float.is_nan()) {
                return merge_sort(floats, |a, b| a < b);
            }
            // The two zeros are the same for the sort, but not for everybody. Which one is where goes back at the end.
            let below = floats.iter().filter(|float| float.to_bits() == 1 << ($integer::BITS - 1)).count();
            let zeros = if below > 0 { floats.iter().filter(|&&float| float == 0.0).count() } else { 0 };
            let mut on_stack = [0u64; 8];
            let mut in_heap;
            let signs = if zeros <= 512 {
                &mut on_stack[..]
            } else {
                in_heap = room(zeros.div_ceil(64));
                in_heap.resize(zeros.div_ceil(64), 0);
                &mut in_heap[..]
            };
            if below < zeros {
                for (i, zero) in floats.iter().filter(|&&float| float == 0.0).enumerate() {
                    signs[i / 64] |= u64::from(zero.is_sign_negative()) << (i % 64);
                }
            }
            // The bits below the sign are turned over for what is below zero, and back again.
            let turn = |float: &mut $float| {
                let bits = float.to_bits() as $integer;
                *float = $float::from_bits((bits ^ (bits >> ($integer::BITS - 1)) & $integer::MAX) as _);
            };
            floats.iter_mut().for_each(turn);
            // SAFETY: both are as large, and all bits are allowed in both.
            sort_ints::sort(unsafe { std::slice::from_raw_parts_mut(floats.as_mut_ptr().cast::<$integer>(), floats.len()) });
            floats.iter_mut().for_each(turn);
            if below < zeros {
                let first = floats.partition_point(|&float| float < 0.0);
                for (i, zero) in floats[first..first + zeros].iter_mut().enumerate() {
                    *zero = if signs[i / 64] >> (i % 64) & 1 == 1 { -0.0 } else { 0.0 };
                }
            }
        }
    )*};
}

sorts! {
    f32 i32 align_rt_sort_f32
    f64 i64 align_rt_sort_f64
}

/// `None` if there is nothing to sort.
unsafe fn several<'a, T>(data: *mut T, count: i64) -> Option<&'a mut [T]> {
    let count = usize::try_from(count).ok().filter(|&count| count > 1 && !data.is_null())?;
    // SAFETY: the caller has as many.
    Some(unsafe { std::slice::from_raw_parts_mut(data, count) })
}

/// A number which stands among the others as `float` does. The two zeros have the same.
fn number(float: f64) -> i64 {
    let bits = (float + 0.0).to_bits() as i64;
    bits ^ (bits >> 63) & i64::MAX
}

fn by_ints(elements: Elements, keys: &mut [i64]) {
    let count = keys.len();
    if count <= FEW {
        if keys.is_sorted() {
            return;
        }
        if keys.windows(2).all(|pair| pair[1] < pair[0]) {
            return elements.reverse(count);
        }
        let mut order = [(0, 0); FEW];
        for (i, &key) in keys.iter().enumerate() {
            let mut at = i;
            while at > 0 && key < order[at - 1].0 {
                order[at] = order[at - 1];
                at -= 1;
            }
            order[at] = (key, i);
        }
        return elements.arrange(order[..count].iter().map(|&(_, place)| place));
    }
    let (mut least, mut most, mut differ, mut falls) = (keys[0], keys[0], 0, 0);
    for pair in keys.windows(2) {
        least = least.min(pair[1]);
        most = most.max(pair[1]);
        differ |= pair[0] ^ pair[1];
        falls += usize::from(pair[1] < pair[0]);
    }
    if falls == 0 {
        return;
    }
    if falls == count - 1 {
        return elements.reverse(count);
    }
    // The lowest bits are the same in all keys if these were floats of 32 bits, or are multiples of something.
    let same = differ.trailing_zeros();
    let above = |key: i64| (key.wrapping_sub(least) as u64) >> same;
    let bits = 64 - above(most).leading_zeros();
    if bits > 16
        && count >= 512
        && !orderly(count, falls)
        && sort_ints::different(keys) < MOST.min(count / 2)
        && let Some(order) = by_ranks(keys)
    {
        return elements.arrange(order.iter().map(|&place| place as usize));
    }
    let place_bits = 64 - (count as u64 - 1).leading_zeros();
    let place = |joined: u64| joined as usize & ((1 << place_bits) - 1);
    let missing = (bits + place_bits).saturating_sub(64);
    if missing == 0 {
        for (i, key) in keys.iter_mut().enumerate() {
            *key = (above(*key) << place_bits | i as u64) as i64;
        }
        // SAFETY: both are as large, and all bits are allowed in both.
        let order = unsafe { std::slice::from_raw_parts_mut(keys.as_mut_ptr().cast::<u64>(), count) };
        sort_joined(order, bits, place_bits, falls);
        return elements.arrange(order.iter().map(|&joined| place(joined)));
    }
    // There is no room for the last bits of the key. Few keys differ only in these, unless one is far from all others.
    let mut on_stack = [0; 32];
    let mut in_heap;
    let order = if count <= 32 {
        &mut on_stack[..count]
    } else {
        in_heap = room(count);
        in_heap.resize(count, 0);
        &mut in_heap[..]
    };
    for (i, (joined, &key)) in order.iter_mut().zip(&*keys).enumerate() {
        *joined = above(key) >> missing << place_bits | i as u64;
    }
    sort_joined(order, bits - missing, place_bits, falls);
    for alike in order.chunk_by_mut(|a, b| a >> place_bits == b >> place_bits) {
        if alike.len() > 1 && !alike.is_sorted_by_key(|&joined| keys[place(joined)]) {
            // They are the same in all bits above these. More than `2^32` places leave less room than there are.
            if missing + place_bits > 64 {
                alike.sort_unstable_by_key(|&joined| (keys[place(joined)], joined));
                continue;
            }
            for joined in alike.iter_mut() {
                let place = place(*joined);
                *joined = (above(keys[place]) & ((1 << missing) - 1)) << place_bits | place as u64;
            }
            let digits = missing.div_ceil(8) as usize;
            if !worth_moving(alike.len(), digits) || !move_by_digits(alike, digits, |joined| joined >> place_bits) {
                alike.sort_unstable();
            }
        }
    }
    elements.arrange(order.iter().map(|&joined| place(joined)));
}

/// So many different keys are counted.
const MOST: usize = 1024;

/// The places of the elements in their order, for keys which come again and again, such as prices. How often each
/// occurs tells where its elements begin. `None` if there are too many different ones or there is no memory, and nothing has changed then.
#[inline(never)]
fn by_ranks(keys: &mut [i64]) -> Option<Vec<u32>> {
    const SLOTS: usize = 4 * MOST;
    let count = u32::try_from(keys.len()).ok()?;
    let mut order = sort_ints::room(keys.len())?;
    let (mut table, mut times) = ([0i64; SLOTS], [0u32; SLOTS]);
    let (mut found, mut different) = ([0u16; MOST], 0);
    for i in 0..keys.len() {
        let key = keys[i];
        let first = (key as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) as usize >> (64 - SLOTS.ilog2());
        // Somebody may have chosen the keys so that they all want one slot.
        let slot = (first..first + 32).map(|slot| slot % SLOTS).find(|&slot| table[slot] == key || times[slot] == 0);
        let Some(slot) = slot.filter(|&slot| times[slot] > 0 || different < MOST) else {
            keys[..i].iter_mut().for_each(|slot| *slot = table[*slot as usize]);
            return None;
        };
        if times[slot] == 0 {
            (table[slot], found[different]) = (key, slot as u16);
            different += 1;
        }
        times[slot] += 1;
        keys[i] = slot as i64;
    }
    found[..different].sort_unstable_by_key(|&slot| table[slot as usize]);
    let mut next = 0;
    for &slot in &found[..different] {
        next += std::mem::replace(&mut times[slot as usize], next);
    }
    order.resize(keys.len(), 0);
    for (place, &slot) in (0..count).zip(&*keys) {
        let to = &mut times[slot as usize];
        order[*to as usize] = place;
        *to += 1;
    }
    Some(order)
}

/// Sorts keys of `bits` bits, each above its place, which has `place_bits` bits and is where it stands now. `falls` of
/// the keys are smaller than the one before.
fn sort_joined(order: &mut [u64], bits: u32, place_bits: u32, falls: usize) {
    let place = |joined: u64| joined as usize & ((1 << place_bits) - 1);
    let (count, digits) = (order.len(), bits.div_ceil(8) as usize);
    if orderly(count, falls) {
        if nearly(order, falls, rounds(count, digits), <[u64]>::sort_unstable) {
            return;
        }
        // It has changed the order half-way, and what follows looks only at the digits of the keys.
        for i in 0..count {
            while place(order[i]) != i {
                order.swap(i, place(order[i]));
            }
        }
    }
    if !worth_moving(count, digits) || !move_by_digits(order, digits, |joined| joined >> place_bits) {
        order.sort_unstable();
    }
}

/// Calls a method of `Elements` with their size as a constant, so that no copy of one is a call.
macro_rules! of_known_size {
    ($elements:ident.$method:ident($($argument:expr),*), |$size:ident| $otherwise:expr) => {
        match $elements.size {
            1 => $elements.$method::<1>($($argument),*),
            2 => $elements.$method::<2>($($argument),*),
            4 => $elements.$method::<4>($($argument),*),
            8 => $elements.$method::<8>($($argument),*),
            16 => $elements.$method::<16>($($argument),*),
            24 => $elements.$method::<24>($($argument),*),
            32 => $elements.$method::<32>($($argument),*),
            40 => $elements.$method::<40>($($argument),*),
            48 => $elements.$method::<48>($($argument),*),
            64 => $elements.$method::<64>($($argument),*),
            $size => $otherwise,
        }
    };
}

impl Elements {
    /// Puts the elements from `places` one after another. Each place is there once.
    fn arrange(self, places: impl ExactSizeIterator<Item = usize>) {
        let bytes = self.size * places.len();
        let mut on_stack = [const { MaybeUninit::<u64>::uninit() }; 256];
        let mut in_heap;
        let to = if bytes <= size_of_val(&on_stack) {
            on_stack.as_mut_ptr().cast::<u8>()
        } else {
            in_heap = room::<u64>(bytes.div_ceil(8));
            in_heap.as_mut_ptr().cast()
        };
        // SAFETY: both hold `bytes` bytes, and no place is beyond the elements. They are read and written as bytes.
        unsafe {
            of_known_size!(self.copy(to, places), |size| places.enumerate().for_each(|(i, place)| {
                std::ptr::copy_nonoverlapping(self.data.add(place * size), to.add(i * size), size);
            }));
            std::ptr::copy_nonoverlapping(to, self.data, bytes);
        }
    }

    unsafe fn copy<const SIZE: usize>(&self, to: *mut u8, places: impl Iterator<Item = usize>) {
        let (from, to) = (self.data.cast::<[MaybeUninit<u8>; SIZE]>(), to.cast::<[MaybeUninit<u8>; SIZE]>());
        places.enumerate().for_each(|(i, place)| unsafe { *to.add(i) = *from.add(place) });
    }

    /// Turns the order of all `count` elements over.
    fn reverse(self, count: usize) {
        // SAFETY: there are as many, and no two are swapped with themselves.
        unsafe {
            of_known_size!(self.swap(count), |size| (0..count / 2).for_each(|i| {
                std::ptr::swap_nonoverlapping(self.data.add(i * size), self.data.add((count - 1 - i) * size), size);
            }));
        }
    }

    unsafe fn swap<const SIZE: usize>(&self, count: usize) {
        unsafe { std::slice::from_raw_parts_mut(self.data.cast::<[MaybeUninit<u8>; SIZE]>(), count) }.reverse();
    }
}

fn room<T>(count: usize) -> Vec<T> {
    sort_ints::room(count).unwrap_or_else(|| panic_abort("out of memory"))
}

/// Sorts runs of 32 by insertion, and merges them. NaN is neither before nor behind anything, so there is no order. This
/// is what `sort_by` of the program does with the same comparison, and gives the same.
fn merge_sort<T: Copy>(values: &mut [T], less: impl Fn(&T, &T) -> bool) {
    let count = values.len();
    for run in values.chunks_mut(32) {
        for i in 1..run.len() {
            let value = run[i];
            let mut at = i;
            while at > 0 && less(&value, &run[at - 1]) {
                run[at] = run[at - 1];
                at -= 1;
            }
            run[at] = value;
        }
    }
    if count <= 32 {
        return;
    }
    let mut spare = room(count);
    let mut width = 32;
    while width < count {
        spare.clear();
        for pair in values.chunks(2 * width) {
            let (mut left, mut right) = pair.split_at(width.min(pair.len()));
            while let ([a, others @ ..], [b, more @ ..]) = (left, right) {
                let from_right = less(b, a);
                spare.push(if from_right { *b } else { *a });
                (left, right) = if from_right { (left, more) } else { (others, right) };
            }
            spare.extend_from_slice(left);
            spare.extend_from_slice(right);
        }
        values.copy_from_slice(&spare);
        width *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sort_ints::tests::MEMORY;

    type Sort<K> = unsafe extern "C" fn(*mut u8, *mut K, i64, i64);

    /// Elements which `make` tells from their number, sorted by `keys` as the standard library does.
    fn check<K: Copy + PartialOrd, E: Copy + PartialEq>(keys: &[K], sort: Sort<K>, make: impl Fn(usize) -> E) {
        let mut expected: Vec<usize> = (0..keys.len()).collect();
        expected.sort_by(|&a, &b| keys[a].partial_cmp(&keys[b]).unwrap());
        let mut elements: Vec<E> = (0..keys.len()).map(&make).collect();
        let size = size_of::<E>() as i64;
        unsafe { sort(elements.as_mut_ptr().cast(), keys.to_vec().as_mut_ptr(), size, keys.len() as i64) };
        let place = elements.iter().zip(&expected).position(|(element, &from)| *element != make(from));
        assert!(place.is_none(), "{} elements of {size} bytes, wrong at {place:?}", keys.len());
    }

    /// Input in no order, of few different values, in order, falling, both nearly, and lists behind each other.
    fn orders(count: usize, mut random: impl FnMut() -> u64) -> Vec<Vec<u64>> {
        let few = [random(), random(), random()];
        let values: Vec<u64> = (0..count).map(|_| random()).collect();
        let mut rising = values.clone();
        rising.sort();
        let falling: Vec<u64> = rising.iter().rev().copied().collect();
        let mut near = rising.clone();
        (1..count).step_by(40).for_each(|i| near.swap(i, i - 1));
        let mut far = falling.clone();
        (1..count).step_by(40).for_each(|i| far.swap(i, i * 7919 % count));
        // The last part in no order: what is nearly in order in front is moved, and then it is given up.
        let mut end = rising.clone();
        (count - count / 9..count).for_each(|i| end[i] = values[i]);
        end.swap(0, count.min(2) - 1);
        let mut middle = rising.clone();
        (count / 3..count / 3 + count / 9).for_each(|i| middle[i] = values[i]);
        let mut lists = rising.clone();
        lists.rotate_left(count / 3);
        let some = (0..count).map(|_| few[random() as usize % 3]).collect();
        vec![values, some, rising, falling, near, far, end, middle, lists]
    }

    const COUNTS: [usize; 19] = [1, 2, 3, 19, 20, 21, 32, 33, 64, 127, 128, 129, 192, 193, 352, 900, 2111, 2112, 3000];

    fn all(mut each: impl FnMut(&[u64], u32)) {
        let mut state = 1u64;
        for count in COUNTS {
            for bits in [0, 1, 8, 9, 23, 24, 40, 51, 52, 53, 54, 63, 64] {
                let random = || {
                    state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    (state ^ (state >> 32)) & u64::MAX.checked_shr(64 - bits).unwrap_or(0)
                };
                for order in orders(count, random) {
                    each(&order, bits);
                }
            }
        }
    }

    /// Keys with and without room for their place, whose lowest bits are the same or not, around the ends of the type,
    /// for elements of every size with a way of its own and of others.
    #[test]
    fn elements_are_sorted_by_whole_numbers() {
        all(|numbers, bits| {
            for (base, same) in [(0, 0), (i64::MIN, 0), (-7, 64 - bits)] {
                let shifted = |number: &u64| base.wrapping_add(number.checked_shl(same).unwrap_or(0) as i64);
                let keys: Vec<i64> = numbers.iter().map(shifted).collect();
                check(&keys, align_rt_sort_by_int, |i| i);
                check(&keys, align_rt_sort_by_int, |i| [i, 1, !i]);
                if bits % 8 == 0 {
                    check(&keys, align_rt_sort_by_int, |i| i as u8);
                    check(&keys, align_rt_sort_by_int, |i| i as u16);
                    check(&keys, align_rt_sort_by_int, |i| i as u32);
                    check(&keys, align_rt_sort_by_int, |i| [i as u32, 2, !i as u32]);
                    check(&keys, align_rt_sort_by_int, |i| [i, !i]);
                    check(&keys, align_rt_sort_by_int, |i| [i, 1, 2, !i]);
                    check(&keys, align_rt_sort_by_int, |i| [i, 1, 2, 3, 4, !i]);
                    check(&keys, align_rt_sort_by_int, |i| [i, 1, 2, 3, 4, 5, 6, !i]);
                    check(&keys, align_rt_sort_by_int, |i| [i, 1, 2, 3, 4, 5, 6, 7, !i]);
                }
            }
        });
        // Nothing to sort, whatever the address.
        for count in [-1, 0, 1] {
            unsafe { align_rt_sort_by_int(std::ptr::null_mut(), std::ptr::null_mut(), 8, count) };
        }
    }

    /// One key far from the others takes the room for the last bits of all, so many have the same bits above them.
    #[test]
    fn a_far_key_leaves_no_room_for_the_places() {
        for count in [2, 20, 21, 32, 33, 200, 3000, 40_000u64] {
            for (different, spread) in [(5, 1), (count / 3 + 1, 1), (count, 3), (count, 1 << 30)] {
                for far in [&[i64::MAX][..], &[i64::MIN], &[i64::MAX, i64::MIN, i64::MAX]] {
                    let mut keys: Vec<i64> = (0..count).map(|i| (i * 7919 % count % different * spread) as i64 - 100).collect();
                    for (i, &far) in far.iter().enumerate() {
                        keys[(i * 17 + 5) % count as usize] = far;
                    }
                    check(&keys, align_rt_sort_by_int, |i| i);
                    keys.sort();
                    keys.rotate_right(count as usize / 9);
                    check(&keys, align_rt_sort_by_int, |i| [i; 5]);
                }
            }
        }
    }

    /// Few different keys; too many which a sample does not see; and some which all want the same slot.
    #[test]
    fn keys_which_come_again_are_counted() {
        let golden = 0x9e37_79b9_7f4a_7c15u64;
        let inverse = (0..6).fold(golden, |x, _| x.wrapping_mul(2u64.wrapping_sub(golden.wrapping_mul(x))));
        assert_eq!(golden.wrapping_mul(inverse), 1);
        let wide = |i: u64| (i.wrapping_mul(0xbf58_476d_1ce4_e5b9) ^ (i << 40)) as i64;
        for count in [512, 3000, 20_000u64] {
            let any = |i: u64| i * 7919 % count;
            for different in [1, 2, 31, 32, 33, 300, 1000, 1023, 1024, 1025, 1500] {
                check(&(0..count).map(|i| wide(any(i) % different)).collect::<Vec<_>>(), align_rt_sort_by_int, |i| i);
                let one_slot = |i| inverse.wrapping_mul(any(i) % different) as i64;
                check(&(0..count).map(one_slot).collect::<Vec<_>>(), align_rt_sort_by_int, |i| i);
                let many_once = |i| wide(if any(i) % 2 == 0 { any(i) % different.min(5) } else { any(i) });
                check(&(0..count).map(many_once).collect::<Vec<_>>(), align_rt_sort_by_int, |i| i);
            }
        }
    }

    /// The two zeros are the same: elements of both keep their order, and `sort` moves each to where it was among them.
    #[test]
    fn elements_are_sorted_by_floats() {
        all(|numbers, bits| {
            let whole = |number: &u64| (*number as i64).wrapping_sub(1 << (bits.max(1) - 1)) as f64;
            let parts = |number: &u64| f64::from_bits(number.checked_shl(64 - bits).unwrap_or(0));
            let mut zeros = [0.0, -0.0, -1.5, 0.0, 2.5, -0.0].into_iter().cycle();
            let forms: [Vec<f64>; 3] = [
                numbers.iter().map(whole).collect(),
                numbers.iter().map(parts).collect(),
                numbers.iter().map(|_| zeros.next().unwrap()).collect(),
            ];
            for keys in forms {
                if keys.iter().any(|key| key.is_nan()) {
                    continue;
                }
                check(&keys, align_rt_sort_by_float, |i| i);
                let mut expected = keys.clone();
                expected.sort_by(|a, b| a.partial_cmp(b).unwrap());
                let mut sorted = keys.clone();
                // Without memory the program ends, so few floats ask for none.
                MEMORY.set(if keys.len() <= 32 { 0 } else { usize::MAX });
                unsafe { align_rt_sort_f64(sorted.as_mut_ptr(), sorted.len() as i64) };
                assert!(sorted.iter().zip(&expected).all(|(a, b)| a.to_bits() == b.to_bits()), "{} floats", keys.len());
                let mut expected: Vec<f32> = keys.iter().map(|&key| key as f32).collect();
                let mut sorted = expected.clone();
                expected.sort_by(|a, b| a.partial_cmp(b).unwrap());
                unsafe { align_rt_sort_f32(sorted.as_mut_ptr(), sorted.len() as i64) };
                MEMORY.set(usize::MAX);
                assert!(sorted.iter().zip(&expected).all(|(a, b)| a.to_bits() == b.to_bits()), "{} floats", keys.len());
            }
        });
    }

    #[test]
    fn elements_are_sorted_by_texts() {
        all(|numbers, bits| {
            let forms: [fn(&u64) -> Vec<u8>; 4] = [
                |number| number.to_string().into_bytes(),
                |number| format!("the same beginning of all {}", number % 300).into_bytes(),
                |number| vec![b'a'; *number as usize % 40],
                |number| number.to_be_bytes()[*number as usize % 8..].to_vec(),
            ];
            let texts: Vec<Vec<u8>> = numbers.iter().map(forms[bits as usize % 4]).collect();
            let keys: Vec<Key> = texts.iter().map(|text| Key(AlignStr { ptr: text.as_ptr(), len: text.len() as i64 })).collect();
            check(&keys, by_key, |i| i);
        });
    }

    /// A text which the standard library can sort by.
    #[derive(Clone, Copy)]
    struct Key(AlignStr);
    impl PartialEq for Key {
        fn eq(&self, other: &Key) -> bool {
            self.partial_cmp(other).is_some_and(|order| order.is_eq())
        }
    }
    impl PartialOrd for Key {
        fn partial_cmp(&self, other: &Key) -> Option<std::cmp::Ordering> {
            unsafe { crate::safe_slice(self.0.ptr, self.0.len).partial_cmp(crate::safe_slice(other.0.ptr, other.0.len)) }
        }
    }
    unsafe extern "C" fn by_key(data: *mut u8, keys: *mut Key, size: i64, count: i64) {
        unsafe { align_rt_sort_by_text(data, keys.cast(), size, count) };
    }

    /// Small elements move over the stack. Then only two faster ways need memory, and there is another one without.
    #[test]
    fn small_elements_need_no_memory() {
        all(|numbers, bits| {
            if numbers.len() <= 1024 && bits < 54 {
                for requests in [0, 1] {
                    MEMORY.set(requests);
                    let keys: Vec<i64> = numbers.iter().map(|&number| number as i64).collect();
                    check(&keys, align_rt_sort_by_int, |i| i as u16);
                    MEMORY.set(usize::MAX);
                }
            }
        });
    }
}
