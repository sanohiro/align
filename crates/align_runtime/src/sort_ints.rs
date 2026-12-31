//! `sort()` of integers and characters. Nobody can tell equal ones apart, so the order of the work is free:
//! small ranges are counted, what is nearly in order is mended, long arrays are moved byte by byte, and the
//! rest is compared.

/// Shorter arrays are compared: a pass over 256 counters costs more.
pub(crate) const COUNTED: usize = 128;
/// So many places from its own an element is still put there by moving its neighbours.
const NEAR: usize = 16;
/// More runs than this are not merged. Two rounds of merging cost as much as the passes of `move_by_digits`.
const RUNS: usize = 4;

trait Integer: Copy + Ord {
    /// How far it is above the least one.
    fn above(self, least: Self) -> u64;
    fn at(least: Self, above: u8) -> Self;
}

macro_rules! sorts {
    ($($integer:ident $unsigned:ident $symbol:ident)*) => {$(
        impl Integer for $integer {
            #[inline(always)]
            fn above(self, least: Self) -> u64 {
                u64::from(self.wrapping_sub(least) as $unsigned)
            }
            #[inline(always)]
            fn at(least: Self, above: u8) -> Self {
                least.wrapping_add(above as Self)
            }
        }

        /// # Safety
        /// `data` holds `count` integers which nothing else reads or writes during the call.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $symbol(data: *mut $integer, count: i64) {
            if let Ok(count) = usize::try_from(count)
                && count > 1
                && !data.is_null()
            {
                sort(unsafe { std::slice::from_raw_parts_mut(data, count) });
            }
        }
    )*};
}

sorts! {
    i8 u8 align_rt_sort_i8
    i16 u16 align_rt_sort_i16
    i32 u32 align_rt_sort_i32
    i64 u64 align_rt_sort_i64
    u8 u8 align_rt_sort_u8
    u16 u16 align_rt_sort_u16
    u32 u32 align_rt_sort_u32
    u64 u64 align_rt_sort_u64
}

#[inline(always)]
fn sort<T: Integer>(values: &mut [T]) {
    let count = values.len();
    if count < COUNTED || u32::try_from(count).is_err() {
        return values.sort_unstable();
    }
    if values.is_sorted() {
        return;
    }
    let (mut least, mut most, mut falls) = (values[0], values[0], 0u32);
    for pair in values.windows(2) {
        least = least.min(pair[1]);
        most = most.max(pair[1]);
        falls += u32::from(pair[1] < pair[0]);
    }
    let digits = most.above(least).checked_ilog2().map_or(0, |bit| bit as usize / 8 + 1);
    if digits <= 1 {
        return count_values(values, least);
    }
    let falling = falls as usize > count - count / 8;
    if falling {
        values.reverse();
    }
    if (falling || falls as usize <= count / 8) && mend(values) {
        return;
    }
    // Clearing and adding up the counters is work for each digit, and each digit is a pass.
    if count < 64 + 32 * digits * digits || few_different(values, digits) || !move_by_digits(values, least, digits) {
        values.sort_unstable();
    }
}

/// The same for whatever else can be copied, without the ways which need a number.
pub(crate) fn sort_unlike<T: Copy + Ord>(values: &mut [T]) {
    let count = values.len();
    if count < COUNTED {
        return values.sort_unstable();
    }
    let falls = values.windows(2).filter(|pair| pair[1] < pair[0]).count();
    let falling = falls > count - count / 8;
    if falling {
        values.reverse();
    }
    if falls != 0 && !((falling || falls <= count / 8) && mend(values)) {
        values.sort_unstable();
    }
}

/// Memory for `count` values, if there is any.
pub(crate) fn room<T>(count: usize) -> Option<Vec<T>> {
    #[cfg(test)]
    if tests::NO_MEMORY.get() {
        return None;
    }
    let mut room = Vec::new();
    room.try_reserve_exact(count).ok().map(|()| room)
}

/// Sorts what is nearly in order. An element which is `NEAR` its place is put there, any other begins a new
/// run, and the runs are merged. A last part in no order is sorted by itself. Answers `false` if all of that is
/// much work, and has only changed the order then.
#[inline(never)]
fn mend<T: Copy + Ord>(values: &mut [T]) -> bool {
    let count = values.len();
    let mut starts = [0; RUNS + 1];
    let (mut runs, mut moved) = (1, 0);
    for i in 1..count {
        let value = values[i];
        if value >= values[i - 1] {
            continue;
        }
        let run = starts[runs - 1];
        let mut at = i - 1;
        while at > run && values[at - 1] > value {
            at -= 1;
            if i - at > NEAR {
                break;
            }
        }
        if i - at <= NEAR {
            values.copy_within(at..i, at + 1);
            values[at] = value;
            moved += i - at;
        } else if runs < RUNS {
            starts[runs] = i;
            runs += 1;
        }
        // One element far before its place is moved by each one behind it.
        if i - at > NEAR && starts[runs - 1] != i || moved > 2 * i + 64 {
            let Some(last) = (1..runs).find(|&run| count - starts[run] <= count / 8) else { return false };
            values[starts[last]..].sort_unstable();
            runs = last + 1;
            break;
        }
    }
    starts[runs] = count;
    merge(values, &starts[..=runs])
}

/// Merges the runs which begin at `starts`, whose last one is the end. Answers `false` if there is no memory for
/// that, and has only changed the order then.
fn merge<T: Copy + Ord>(values: &mut [T], starts: &[usize]) -> bool {
    let [first, .., end] = *starts else { return true };
    let half = starts.len() / 2;
    let middle = starts[half];
    if starts.len() == 2 {
        return true;
    }
    if !merge(values, &starts[..=half]) || !merge(values, &starts[half..]) {
        return false;
    }
    // What is in its place already, before and behind
    let first = first + values[first..middle].partition_point(|&value| value <= values[middle]);
    if first == middle {
        return true;
    }
    let end = middle + values[middle..end].partition_point(|&value| value < values[middle - 1]);
    if values[end - 1] <= values[first] {
        values[first..end].rotate_left(middle - first);
        return true;
    }
    let Some(mut left) = room(middle - first) else { return false };
    left.extend_from_slice(&values[first..middle]);
    let (mut l, mut r, mut to) = (0, middle, first);
    while l < left.len() && r < end {
        let (a, b) = (left[l], values[r]);
        values[to] = if b < a { b } else { a };
        r += usize::from(b < a);
        l += usize::from(b >= a);
        to += 1;
    }
    values[to..to + left.len() - l].copy_from_slice(&left[l..]);
    true
}

/// Whether the same values come again and again, which comparisons need few steps for. Behind the first pass
/// they stand side by side, so every later one waits for the counter which it has just moved. A sample
/// says how many there are: of `n` draws from `d` values about `n * n / 2 / d` pairs are equal.
#[inline(never)]
fn few_different<T: Integer>(values: &[T], digits: usize) -> bool {
    let mut sample = [values[0]; 512];
    let sample = &mut sample[..(values.len() / 32).clamp(1, 512)];
    let step = values.len() / sample.len();
    sample.iter_mut().zip(values.iter().step_by(step)).for_each(|(to, from)| *to = *from);
    sample.sort_unstable();
    let (mut same, mut pairs) = (0, 0);
    for pair in sample.windows(2) {
        same = if pair[0] == pair[1] { same + 1 } else { 0 };
        pairs += same;
    }
    (sample.len() * sample.len() / 2).checked_div(pairs).is_some_and(|different| {
        different < values.len() && different.max(1).ilog2() < 3 * digits as u32 - 1
    })
}

/// All values are less than 256 above the least one, so how often each occurs is all there is to know.
#[inline(never)]
fn count_values<T: Integer>(values: &mut [T], least: T) {
    // The same counter twice in a row would wait for itself.
    let mut found = [[0u32; 256]; 4];
    let mut fours = values.chunks_exact(4);
    for four in &mut fours {
        for (found, value) in found.iter_mut().zip(four) {
            found[value.above(least) as usize & 0xff] += 1;
        }
    }
    let [first, others @ ..] = &mut found;
    for value in fours.remainder() {
        first[value.above(least) as usize & 0xff] += 1;
    }
    for others in others {
        first.iter_mut().zip(others).for_each(|(sum, found)| *sum += *found);
    }
    let mut rest = values;
    for (above, &count) in (0..=255).zip(first.iter()) {
        let (value, count) = (T::at(least, above), count as usize);
        // Most values occur a few times. A store of constant length spares the branch on how many.
        match rest.first_chunk_mut::<8>() {
            Some(eight) if count <= 8 => *eight = [value; 8],
            _ => rest[..count].fill(value),
        }
        rest = &mut rest[count..];
    }
}

/// Moves every value to the place of its digit, for each byte in which they differ, the lowest first.
/// Answers `false` if there is no memory for that, and has changed nothing then.
#[inline(never)]
fn move_by_digits<T: Integer>(values: &mut [T], least: T, digits: usize) -> bool {
    let count = values.len();
    let Some(mut spare) = room::<T>(count) else { return false };
    let mut places = [[0u32; 256]; 8];
    let places = &mut places[..digits.min(size_of::<T>())];
    for value in values.iter() {
        let mut above = value.above(least);
        for places in places.iter_mut() {
            places[above as usize & 0xff] += 1;
            above >>= 8;
        }
    }
    let home = values.as_mut_ptr();
    let (mut from, mut to) = (home, spare.as_mut_ptr());
    for (digit, places) in places.iter_mut().enumerate() {
        if places.iter().any(|&found| found as usize == count) {
            continue; // one digit for all
        }
        let mut next = 0;
        for place in places.iter_mut() {
            next += std::mem::replace(place, next);
        }
        for i in 0..count {
            // SAFETY: `from` and `to` are the two buffers of `count` values. `from` is written wholly, by the
            // caller or the pass before. The places are the sums of how often each digit occurs, so all
            // values together take each place below `count` once.
            unsafe {
                let value = *from.add(i);
                let place = &mut places[(value.above(least) >> (8 * digit)) as usize & 0xff];
                *to.add(*place as usize) = value;
                *place += 1;
            }
        }
        std::mem::swap(&mut from, &mut to);
    }
    if from != home {
        // SAFETY: as above, and the buffers are apart.
        unsafe { std::ptr::copy_nonoverlapping(from, home, count) };
    }
    true
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    thread_local! {
        /// Every request for memory fails.
        pub(crate) static NO_MEMORY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    fn check<T: Integer + std::fmt::Debug>(sort: unsafe extern "C" fn(*mut T, i64), from: fn(u64) -> T) {
        // Around each threshold: `COUNTED`, and `64 + 32 * d * d` for two to eight digits.
        let lengths = [0, 1, 2, 7, 33, 127, 128, 129, 191, 192, 193, 352, 575, 576, 863, 864, 1215, 1216, 1631, 1632, 2111, 2112, 5000];
        let mut state = 1u64;
        for count in lengths {
            for bits in (0..=64u32).filter(|bits| matches!(bits % 8, 0 | 1 | 7)) {
                let mut random = || {
                    state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    (state ^ (state >> 32)) & u64::MAX.checked_shr(64 - bits).unwrap_or(0)
                };
                let few = [random(), random(), random()];
                let mut inputs: Vec<Vec<u64>> = vec![(0..count).map(|_| random()).collect()];
                inputs.push((0..count).map(|_| few[random() as usize % 3]).collect());
                let step = (u64::MAX >> (64 - bits.max(1))) / count.max(1);
                let rising: Vec<u64> = (0..count).map(|i| i * step).collect();
                inputs.push(rising.iter().rev().copied().collect());
                // Nearly in order: neighbours swapped, one element at the wrong end, runs behind each other,
                // more runs than are merged, one element which all others pass, a last part in no order.
                if count > 40 {
                    let count = count as usize;
                    let mut near = rising.clone();
                    (3..count - 20).step_by(37).for_each(|i| near.swap(i, i + i % 17));
                    inputs.push(near.iter().rev().copied().collect());
                    inputs.push(near);
                    for (from, to) in [(0, count - 1), (count - 1, 0)] {
                        let mut moved = rising.clone();
                        let value = moved.remove(from);
                        moved.insert(to, value);
                        inputs.push(moved);
                    }
                    // New elements in no order behind those in order, once also behind a second run.
                    for start in [count - count / 10, count / 2] {
                        let mut added = rising.clone();
                        added.rotate_left(count - start);
                        (count - count / 10..count).for_each(|i| added[i] = random());
                        inputs.push(added);
                    }
                    for runs in [2, 3, 4, 5] {
                        inputs.push((0..count).map(|i| rising[i * runs % count]).collect());
                        inputs.push((0..count).map(|i| rising[(i + count / runs) % count]).collect());
                    }
                }
                for (form, input) in inputs.iter().enumerate() {
                    // Around the ends of the type too, where the least is far below zero.
                    for base in [0, 1 << 63, u64::MAX / 3] {
                        let mut values: Vec<T> = input.iter().map(|value| from(value.wrapping_add(base))).collect();
                        let mut expected = values.clone();
                        expected.sort();
                        unsafe { sort(values.as_mut_ptr(), values.len() as i64) };
                        assert!(values == expected, "{count} values of {bits} bits, form {form}");
                    }
                }
            }
        }
    }

    fn check_all() {
        check(align_rt_sort_i8, |x| (x ^ (x >> 56)) as i8);
        check(align_rt_sort_i16, |x| (x ^ (x >> 48)) as i16);
        check(align_rt_sort_i32, |x| (x ^ (x >> 32)) as i32);
        check(align_rt_sort_i64, |x| x as i64);
        check(align_rt_sort_u8, |x| (x ^ (x >> 56)) as u8);
        check(align_rt_sort_u16, |x| (x ^ (x >> 48)) as u16);
        check(align_rt_sort_u32, |x| (x ^ (x >> 32)) as u32);
        check(align_rt_sort_u64, |x| x);
    }

    /// Every way through: ranges from one value to all, lengths around each threshold, many values and few,
    /// input which is in order, falls, or nearly does either.
    #[test]
    fn integers_are_sorted_in_every_way() {
        check_all();
        // Nothing to sort, whatever the address.
        unsafe { align_rt_sort_i64(std::ptr::null_mut(), 5) };
        unsafe { align_rt_sort_i64(std::ptr::NonNull::dangling().as_ptr(), -1) };
    }

    #[test]
    fn integers_are_sorted_without_memory() {
        NO_MEMORY.set(true);
        check_all();
    }
}
