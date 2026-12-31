//! `sort()` of integers and characters. Nobody can tell equal ones apart, so the order of the work is free:
//! small ranges are counted, long arrays are moved byte by byte, and the rest is compared.

/// Shorter arrays are compared: a pass over 256 counters costs more.
const COUNTED: usize = 128;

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
    // Comparisons are good at what is in order already, up or down.
    let falls = values.windows(2).take(16).filter(|pair| pair[1] < pair[0]).count();
    if count >= COUNTED && u32::try_from(count).is_ok() && falls != 0 && falls != 16 {
        let (mut least, mut most) = (values[0], values[0]);
        for &value in values.iter() {
            least = least.min(value);
            most = most.max(value);
        }
        let digits = most.above(least).checked_ilog2().map_or(0, |bit| bit as usize / 8 + 1);
        if digits <= 1 {
            return count_values(values, least);
        }
        // Clearing and adding up the counters is work for each digit, and each digit is a pass.
        if count >= 64 + 32 * digits * digits
            && !(digits >= 4 && few_different(values, digits))
            && move_by_digits(values, least, digits)
        {
            return;
        }
    }
    values.sort_unstable();
}

/// Whether the same values come again and again, which comparisons need few steps for. Behind the first pass
/// they stand side by side, so every later one waits for the counter which it has just moved. A sample
/// says how many there are: of `n` draws from `d` values about `n * n / 2 / d` pairs are equal.
#[inline(always)]
fn few_different<T: Integer>(values: &[T], digits: usize) -> bool {
    let mut sample = [values[0]; 512];
    let sample = &mut sample[..(values.len() / 32).clamp(1, 512)];
    let step = values.len() / sample.len();
    sample.iter_mut().zip(values.iter().step_by(step)).for_each(|(to, from)| *to = *from);
    sample.sort_unstable();
    let equal = sample.windows(2).filter(|pair| pair[0] == pair[1]).count();
    (sample.len() * sample.len() / 2).checked_div(equal).is_some_and(|different| {
        different < values.len() && 2 * (different.max(1).ilog2() as usize) < 7 * digits
    })
}

/// All values are less than 256 above the least one, so how often each occurs is all there is to know.
#[inline(always)]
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
#[inline(always)]
fn move_by_digits<T: Integer>(values: &mut [T], least: T, digits: usize) -> bool {
    let count = values.len();
    let mut spare: Vec<T> = Vec::new();
    if spare.try_reserve_exact(count).is_err() {
        return false;
    }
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
mod tests {
    use super::*;

    /// Every way through: ranges from one value to all, lengths around each threshold, input in order.
    #[test]
    fn integers_are_sorted_in_every_way() {
        fn check<T: Integer + std::fmt::Debug>(sort: unsafe extern "C" fn(*mut T, i64), from: fn(u64) -> T) {
            let mut state = 1u64;
            for count in [0, 1, 2, 7, 33, 127, 128, 129, 191, 192, 193, 352, 576, 2111, 2112, 5000] {
                for bits in 0..=64u32 {
                    let mut next = |i: u64| {
                        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                        let random = (state ^ (state >> 32)) & u64::MAX.checked_shr(64 - bits).unwrap_or(0);
                        [random, i, u64::MAX - i, random.wrapping_add(i << 20)]
                    };
                    let inputs: Vec<[u64; 4]> = (0..count).map(&mut next).collect();
                    for form in 0..4 {
                        // Around the ends of the type too, where the least is far below zero.
                        for base in [0, 1 << 63, u64::MAX / 3] {
                            let mut values: Vec<T> = inputs.iter().map(|input| from(input[form].wrapping_add(base))).collect();
                            let mut expected = values.clone();
                            expected.sort();
                            unsafe { sort(values.as_mut_ptr(), values.len() as i64) };
                            assert!(values == expected, "{count} values of {bits} bits, form {form}");
                        }
                    }
                }
            }
        }
        check(align_rt_sort_i8, |x| (x ^ (x >> 56)) as i8);
        check(align_rt_sort_i16, |x| (x ^ (x >> 48)) as i16);
        check(align_rt_sort_i32, |x| (x ^ (x >> 32)) as i32);
        check(align_rt_sort_i64, |x| x as i64);
        check(align_rt_sort_u8, |x| (x ^ (x >> 56)) as u8);
        check(align_rt_sort_u16, |x| (x ^ (x >> 48)) as u16);
        check(align_rt_sort_u32, |x| (x ^ (x >> 32)) as u32);
        check(align_rt_sort_u64, |x| x);
        // Nothing to sort, whatever the address.
        unsafe { align_rt_sort_i64(std::ptr::null_mut(), 5) };
        unsafe { align_rt_sort_i64(std::ptr::NonNull::dangling().as_ptr(), -1) };
    }
}
