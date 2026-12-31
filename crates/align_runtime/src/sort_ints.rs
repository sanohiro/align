//! `sort()` of integers and characters. Nobody can tell equal ones apart, so the order of the work is free:
//! small ranges are counted, what is nearly in order is mended, long arrays are moved byte by byte, and the
//! rest is compared.

use std::mem::MaybeUninit;

/// Shorter arrays are compared: a pass over 256 counters costs more.
pub(crate) const COUNTED: usize = 128;
/// Up to here `sort_unstable` puts one element after the other in its place.
pub(crate) const FEW: usize = 20;
/// More runs than this are never merged.
const RUNS: usize = 8;

pub(crate) trait Integer: Copy + Ord {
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

pub(crate) fn sort<T: Integer>(values: &mut [T]) {
    let count = values.len();
    if count <= FEW {
        return sort_few(values);
    }
    if u32::try_from(count).is_err() {
        return values.sort_unstable();
    }
    if count >= COUNTED && values.is_sorted() {
        return;
    }
    // The first value which is larger than the one before ends this.
    if values.is_sorted_by(|value, next| value >= next) {
        return values.reverse();
    }
    let (mut least, mut most, mut falls) = (values[0], values[0], 0u32);
    for pair in values.windows(2) {
        least = least.min(pair[1]);
        most = most.max(pair[1]);
        falls += u32::from(pair[1] < pair[0]);
    }
    let digits = most.above(least).checked_ilog2().map_or(0, |bit| bit as usize / 8 + 1);
    if digits <= 1 && count >= COUNTED {
        return count_values(values, least);
    }
    if nearly(values, falls as usize, rounds(count, digits), sort) {
        return;
    }
    if !worth_moving(count, digits)
        || few_different(values, digits)
        || !move_by_digits(values, digits, |value| value.above(least))
    {
        values.sort_unstable();
    }
}

/// The same for whatever else can be copied, without the ways which need a number.
pub(crate) fn sort_unlike<T: Copy + Ord>(values: &mut [T]) {
    if values.len() <= FEW {
        return sort_few(values);
    }
    let falls = values.windows(2).filter(|pair| pair[1] < pair[0]).count();
    if !nearly(values, falls, rounds(values.len(), usize::MAX), sort_unlike) {
        values.sort_unstable();
    }
}

/// That is fast for what is nearly in order, and slow for what falls.
fn sort_few<T: Copy + Ord>(values: &mut [T]) {
    if values.windows(2).all(|pair| pair[1] <= pair[0]) {
        values.reverse();
    } else {
        values.sort_unstable();
    }
}

/// Whether `move_by_digits` is faster than comparing. Clearing and adding up the counters is work for each digit, and each
/// digit is a pass.
pub(crate) fn worth_moving(count: usize, digits: usize) -> bool {
    digits <= 8 && count >= COUNTED.max(64 + 32 * digits * digits) && u32::try_from(count).is_ok()
}

/// So many rounds of merging cost as much as sorting. One is as much as four passes, or as six rounds of comparing.
pub(crate) fn rounds(count: usize, digits: usize) -> usize {
    if worth_moving(count, digits) { digits / 4 } else { count.ilog2() as usize / 6 }
}

/// Whether `falls` of `count` values which are smaller than the one before are so few, or so many, that `nearly` is
/// worth a try. Short arrays are compared in so little time that only a few places are.
pub(crate) fn orderly(count: usize, falls: usize) -> bool {
    falls >= count - count / 8 || falls <= count / if count < COUNTED { 16 } else { 8 }
}

/// Sorts values of which only `falls` are smaller than the one before, or almost all. Answers `false` if that is not
/// so or needs more than `rounds` rounds of merging, and has only changed the order then.
pub(crate) fn nearly<T: Copy + Ord>(values: &mut [T], falls: usize, rounds: usize, sort: impl Fn(&mut [T])) -> bool {
    let count = values.len();
    if falls == 0 {
        return true;
    }
    if !orderly(count, falls) {
        return false;
    }
    let falling = falls >= count - count / 8;
    if falling {
        values.reverse();
        if falls == count - 1 || values.is_sorted() {
            return true;
        }
    }
    let mut on_stack = [const { MaybeUninit::uninit() }; COUNTED];
    let mut in_heap;
    let taken = if count <= COUNTED {
        &mut on_stack[..count]
    } else {
        in_heap = room(count);
        let Some(room) = &mut in_heap else { return false };
        &mut room.spare_capacity_mut()[..count]
    };
    if mend::<T, true>(values, taken, |a, b| a < b, sort) {
        return true;
    }
    let falls = values.windows(2).filter(|pair| pair[1] < pair[0]).count();
    if falls >= RUNS.min(1 << rounds) {
        return false;
    }
    let mut starts = [0; RUNS + 1];
    let runs = (1..count).filter(|&i| values[i] < values[i - 1]).chain([count]);
    starts[1..].iter_mut().zip(runs).for_each(|(start, run)| *start = run);
    merge(values, &starts[..falls + 2], taken);
    true
}

/// Memory for `count` values, if there is any.
pub(crate) fn room<T>(count: usize) -> Option<Vec<T>> {
    #[cfg(test)]
    {
        let requests = tests::MEMORY.get();
        tests::MEMORY.set(requests.saturating_sub(1));
        if requests == 0 {
            return None;
        }
    }
    let mut room = Vec::new();
    room.try_reserve_exact(count).ok().map(|()| room)
}

/// Sorts what is nearly in order. An element near its place is put there. Others are taken out, sorted, and put back
/// from behind. `taken` is room for as many elements as there are. Answers `false` if much is out of order, and has only
/// changed the order then. Numbers are compared for next to nothing, which decides how hard this tries.
#[inline(never)]
pub(crate) fn mend<T: Copy, const NUMBERS: bool>(
    values: &mut [T],
    taken: &mut [MaybeUninit<T>],
    less: impl Fn(&T, &T) -> bool,
    sort: impl Fn(&mut [T]),
) -> bool {
    let count = values.len();
    let Some(first) = values.windows(2).position(|pair| less(&pair[1], &pair[0])) else { return true };
    let near = if NUMBERS { 8 } else { 2 };
    // `values[..kept]` is in order, and `taken[..i - kept]` is what stood between it and the next element.
    let (mut i, mut kept) = (first + 1, first + 1);
    // How many were put before the last one, and how many were taken out, one after another.
    let (mut put, mut row) = (0, 0);
    // At how many in a row to look back, and how much of that is left.
    let (mut look, mut again) = (8, count);
    let (mut falls, mut puts) = (0, 0);
    while i < count {
        let value = values[i];
        if !less(&value, &values[kept - 1]) {
            values[kept] = value;
            (i, kept, put, row) = (i + 1, kept + 1, 0, 0);
            continue;
        }
        let out = i - kept;
        falls += usize::from(row == 0);
        if out > 4 + i / 2 || puts > 16 + i / 4 || !NUMBERS && falls > 2 + i / 8 {
            // SAFETY: every element which left `values[..i]` was written there.
            values[kept..i].copy_from_slice(unsafe { taken[..out].assume_init_ref() });
            return false;
        }
        i += 1;
        if row == 0 {
            let end = kept.saturating_sub(near);
            let mut at = kept - 1;
            while at > end && less(&value, &values[at - 1]) {
                at -= 1;
            }
            if at > end || at == 0 {
                puts += 1;
                if put < 8 {
                    values.copy_within(at..kept, at + 1);
                    (kept, put) = (kept + 1, put + 1);
                } else {
                    // The same few larger ones stand before their place.
                    taken[out..].iter_mut().zip(&values[at..kept]).for_each(|(taken, larger)| _ = taken.write(*larger));
                    (kept, put) = (at + 1, 0);
                }
                values[at] = value;
                continue;
            }
            look = 8;
        }
        taken[out].write(value);
        row += 1;
        if row < look {
            continue;
        }
        look *= 2;
        // Are not these too small, but a few before them too large? The last eight are looked at again then.
        let least = values[i - 8..i].iter().copied().reduce(|a, b| if less(&b, &a) { b } else { a }).unwrap_or(value);
        let from = kept.saturating_sub(row);
        if again >= 8 && (from == 0 || !less(&least, &values[from - 1])) {
            let right = from + values[from..kept].partition_point(|value| !less(&least, value));
            taken[out - 7..].iter_mut().zip(&values[right..kept]).for_each(|(taken, larger)| _ = taken.write(*larger));
            (i, kept, row, again) = (i - 8, right, 0, again - 8);
            if kept == 0 {
                values[0] = values[i];
                (i, kept) = (i + 1, 1);
            }
        }
    }
    // SAFETY: as above.
    let taken = unsafe { taken[..count - kept].assume_init_mut() };
    if !taken.is_empty() {
        sort(taken);
        put_back::<T, NUMBERS>(values, kept, taken, less);
    }
    true
}

/// Merges `values[..kept]` and `others`, which are as many as there is room for behind.
fn put_back<T: Copy, const NUMBERS: bool>(values: &mut [T], mut kept: usize, others: &[T], less: impl Fn(&T, &T) -> bool) {
    let mut to = values.len();
    if NUMBERS && others.len() > kept / 32 {
        let mut left = others.len();
        while left > 0 && kept > 0 {
            let (value, other) = (values[kept - 1], others[left - 1]);
            let larger = less(&other, &value);
            to -= 1;
            values[to] = if larger { value } else { other };
            kept -= usize::from(larger);
            left -= usize::from(!larger);
        }
        return values[..left].copy_from_slice(&others[..left]);
    }
    for other in others.iter().rev() {
        let mut step = 1;
        while step <= kept && less(other, &values[kept - step]) {
            step *= 2;
        }
        let from = (kept + 1).saturating_sub(step);
        let at = from + values[from..kept - step / 2].partition_point(|value| !less(other, value));
        to -= kept - at + 1;
        values.copy_within(at..kept, to + 1);
        values[to] = *other;
        kept = at;
    }
}

/// Merges the runs which begin at `starts`, of which the last one is the end. `taken` is room for all.
fn merge<T: Copy + Ord>(values: &mut [T], starts: &[usize], taken: &mut [MaybeUninit<T>]) {
    let half = starts.len() / 2;
    let (first, middle, end) = (starts[0], starts[half], starts[starts.len() - 1]);
    if starts.len() > 2 {
        merge(values, &starts[..=half], taken);
        merge(values, &starts[half..], taken);
        let right = taken[..end - middle].write_copy_of_slice(&values[middle..end]);
        put_back::<T, true>(&mut values[first..end], middle - first, right, |a, b| a < b);
    }
}

/// Whether the same values come again and again, which comparisons need few steps for. Behind the first pass
/// they stand side by side, so every later one waits for the counter which it has just moved.
fn few_different<T: Integer>(values: &[T], digits: usize) -> bool {
    let different = different(values);
    different < values.len() && different.max(1).ilog2() < 3 * digits as u32 - 1
}

/// About how many different values there are, from a sample: of `n` draws from `d` values about `n * n / 2 / d` pairs
/// are equal.
#[inline(never)]
pub(crate) fn different<T: Copy + Ord>(values: &[T]) -> usize {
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
    (sample.len() * sample.len() / 2).checked_div(pairs).unwrap_or(usize::MAX)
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

/// Moves every value to the place of its digit, for each of the lowest `digits` bytes of its number, the lowest first.
/// Answers `false` if there is no memory for that, and has changed nothing then.
#[inline(never)]
pub(crate) fn move_by_digits<T: Copy>(values: &mut [T], digits: usize, number: impl Fn(T) -> u64) -> bool {
    let count = values.len();
    let Some(mut spare) = room::<T>(count) else { return false };
    let mut places = [[0u32; 256]; 8];
    let places = &mut places[..digits];
    for value in values.iter() {
        let mut number = number(*value);
        for places in places.iter_mut() {
            places[number as usize & 0xff] += 1;
            number >>= 8;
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
                let place = &mut places[(number(value) >> (8 * digit)) as usize & 0xff];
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
        /// So many requests for memory succeed.
        pub(crate) static MEMORY: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
    }

    fn check<T: Integer + std::fmt::Debug>(requests: usize, sort: unsafe extern "C" fn(*mut T, i64), from: fn(u64) -> T) {
        // Around each threshold: `COUNTED`, and `64 + 32 * d * d` for two to eight digits.
        let lengths = [0, 1, 2, 7, 20, 21, 33, 127, 128, 129, 191, 192, 193, 352, 575, 576, 863, 864, 1215, 1216, 1631, 1632, 2111, 2112, 5000];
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
                inputs.push((0..count).rev().map(|i| i / 3 * step).collect());
                // Nearly in order: neighbours swapped, some swapped with one far away, elements at the wrong end,
                // so many that they are looked at again or not, a last part in no order, runs behind each other, more
                // of them than are merged.
                // The range of the values does not matter there.
                if count > 40 && matches!(bits, 9 | 64) {
                    let count = count as usize;
                    let mut near = rising.clone();
                    (3..count - 20).step_by(37).for_each(|i| near.swap(i, i + i % 17));
                    inputs.push(near.iter().rev().copied().collect());
                    inputs.push(near);
                    let mut far = rising.clone();
                    (5..count - 20).step_by(41).for_each(|i| far.swap(i, random() as usize % count));
                    inputs.push(far);
                    for moved in [1, 2, 5, 9, 12, 20] {
                        for at in [0, 3, count / 2] {
                            let mut before = rising.clone();
                            before[at..].rotate_right(moved);
                            inputs.push(before);
                            let mut behind = rising.clone();
                            behind[at..].rotate_left(moved);
                            // Something small between those which are too large.
                            behind.swap(at, count - moved / 2 - 1);
                            inputs.push(behind);
                        }
                    }
                    // New elements in no order behind those in order, once also behind a second run.
                    for start in [count - count / 10, count / 2] {
                        let mut added = rising.clone();
                        added.rotate_left(count - start);
                        (count - count / 10..count).for_each(|i| added[i] = random());
                        inputs.push(added);
                    }
                    for runs in 2..=10 {
                        inputs.push((0..count).map(|i| rising[i * runs % count]).collect());
                        inputs.push((0..count).map(|i| rising[(i + count / runs) % count]).collect());
                    }
                }
                for (form, input) in inputs.iter().enumerate() {
                    // Around the ends of the type too, where the least is far below zero.
                    for base in [0, 1 << 63] {
                        let mut values: Vec<T> = input.iter().map(|value| from(value.wrapping_add(base))).collect();
                        let mut expected = values.clone();
                        expected.sort();
                        MEMORY.set(requests);
                        unsafe { sort(values.as_mut_ptr(), values.len() as i64) };
                        assert!(values == expected, "{count} values of {bits} bits, form {form}");
                    }
                }
            }
        }
    }

    fn check_all(requests: usize) {
        check(requests, align_rt_sort_i8, |x| (x ^ (x >> 56)) as i8);
        check(requests, align_rt_sort_i16, |x| (x ^ (x >> 48)) as i16);
        check(requests, align_rt_sort_i32, |x| (x ^ (x >> 32)) as i32);
        check(requests, align_rt_sort_i64, |x| x as i64);
        check(requests, align_rt_sort_u8, |x| (x ^ (x >> 56)) as u8);
        check(requests, align_rt_sort_u16, |x| (x ^ (x >> 48)) as u16);
        check(requests, align_rt_sort_u32, |x| (x ^ (x >> 32)) as u32);
        check(requests, align_rt_sort_u64, |x| x);
    }

    /// Every way through: ranges from one value to all, lengths around each threshold, many values and few,
    /// input which is in order, falls, or nearly does either.
    #[test]
    fn integers_are_sorted_in_every_way() {
        check_all(usize::MAX);
        // Nothing to sort, whatever the address.
        unsafe { align_rt_sort_i64(std::ptr::null_mut(), 5) };
        unsafe { align_rt_sort_i64(std::ptr::NonNull::dangling().as_ptr(), -1) };
    }

    #[test]
    fn integers_are_sorted_without_memory() {
        check_all(0);
        // A later request fails.
        for requests in [1, 2] {
            check(requests, align_rt_sort_i64, |x| x as i64);
        }
    }
}
