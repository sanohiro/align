//! Plan 497. A filter over bytes looks at a block of elements in vectors, and this moves the kept ones together. A
//! table says for each choice out of eight bytes which ones they are. `as usize` is of bytes, masks and numbers of bits.

const fn places() -> [[u8; 8]; 256] {
    let mut places = [[0; 8]; 256];
    let mut choice = 0;
    while choice < 256 {
        let (mut from, mut to) = (0, 0);
        while from < 8 {
            if choice >> from & 1 == 1 {
                places[choice][to] = from as u8;
                to += 1;
            }
            from += 1;
        }
        choice += 1;
    }
    places
}

#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
static PLACES: [[u8; 8]; 256] = places();

/// Write the values whose `kept` is one, and not zero, from `out[at]` on. Returns the place behind the last one.
///
/// # Safety
/// `values` and `kept` have `count` bytes, and `out` has room for as many from `at` on, all of which may be written.
/// `out` is apart from both.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_keep_bytes(out: *mut u8, at: i64, values: *const u8, kept: *const u8, count: i64) -> i64 {
    let Ok(count) = usize::try_from(count) else { return at };
    let start = unsafe { out.offset(at as isize) };
    let (mut done, mut end) = (0, 0);
    #[cfg(target_arch = "aarch64")]
    while count - done >= 16 {
        end += unsafe { keep_16(start.add(end), values.add(done), kept.add(done)) };
        done += 16;
    }
    #[cfg(target_arch = "x86_64")]
    if count >= 16 && std::arch::is_x86_feature_detected!("ssse3") {
        (done, end) = unsafe { keep_by_16(start, values, kept, count) };
    }
    while done < count {
        unsafe {
            *start.add(end) = *values.add(done);
            end += *kept.add(done) as usize;
        }
        done += 1;
    }
    at + end as i64
}

/// Each half is written as eight bytes, which end in front of the place of the last one of the sixteen.
#[cfg(target_arch = "aarch64")]
#[inline(always)]
unsafe fn keep_16(out: *mut u8, values: *const u8, kept: *const u8) -> usize {
    use core::arch::aarch64::*;
    unsafe {
        let bits = vreinterpretq_u8_u64(vdupq_n_u64(0x8040_2010_0804_0201));
        let chosen = vandq_u8(vreinterpretq_u8_s8(vnegq_s8(vld1q_s8(kept.cast()))), bits);
        let (low, high) = (vaddv_u8(vget_low_u8(chosen)), vaddv_u8(vget_high_u8(chosen)));
        let first = low.count_ones() as usize;
        vst1_u8(out, vtbl1_u8(vld1_u8(values), vld1_u8(PLACES[low as usize].as_ptr())));
        vst1_u8(out.add(first), vtbl1_u8(vld1_u8(values.add(8)), vld1_u8(PLACES[high as usize].as_ptr())));
        first + high.count_ones() as usize
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
unsafe fn keep_by_16(out: *mut u8, values: *const u8, kept: *const u8, count: usize) -> (usize, usize) {
    use core::arch::x86_64::*;
    let (mut done, mut end) = (0, 0);
    while count - done >= 16 {
        unsafe {
            let chosen = _mm_movemask_epi8(_mm_slli_epi16::<7>(_mm_loadu_si128(kept.add(done).cast()))) as usize;
            for half in [0, 8] {
                let choice = chosen >> half & 255;
                let places = _mm_loadl_epi64(PLACES[choice].as_ptr().cast());
                let value = _mm_loadl_epi64(values.add(done + half).cast());
                _mm_storel_epi64(out.add(end).cast(), _mm_shuffle_epi8(value, places));
                end += choice.count_ones() as usize;
            }
        }
        done += 16;
    }
    (done, end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kept_bytes_stand_together_in_their_order() {
        let places = places();
        assert_eq!((places[0], places[0b1010_0001]), ([0; 8], [0, 5, 7, 0, 0, 0, 0, 0]));
        let mut state = 88172645463325252u64;
        let mut random = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for count in (0..=80).chain([128, 200]) {
            for share in [0, 1, 50, 128, 250, 256] {
                let values: Vec<u8> = (0..count).map(|_| random() as u8).collect();
                let kept: Vec<u8> = (0..count).map(|_| (random() & 255 < share) as u8).collect();
                let wanted: Vec<u8> = values.iter().zip(&kept).filter(|(_, kept)| **kept == 1).map(|(value, _)| *value).collect();
                // The array ends right behind the room which the bytes need.
                let mut out = vec![0xee; 3 + count];
                let end = unsafe { align_rt_keep_bytes(out.as_mut_ptr(), 3, values.as_ptr(), kept.as_ptr(), count as i64) };
                assert_eq!(end as usize, 3 + wanted.len());
                assert_eq!((&out[..3], &out[3..end as usize]), (&[0xee; 3][..], &wanted[..]), "{count} {share}");
            }
        }
        // All choices of eight, in both halves.
        for choice in 0..65536usize {
            let kept: [u8; 16] = std::array::from_fn(|i| (choice >> i & 1) as u8);
            let values: [u8; 16] = std::array::from_fn(|i| 100 + i as u8);
            // Only these sixteen may be written.
            let mut out = [7; 20];
            let end = unsafe { align_rt_keep_bytes(out.as_mut_ptr(), 2, values.as_ptr(), kept.as_ptr(), 16) } as usize;
            let wanted = (0..16).filter(|i| choice >> i & 1 == 1).map(|i| 100 + i as u8);
            assert!(out[2..end].iter().copied().eq(wanted) && out[..2] == [7; 2] && out[18..] == [7; 2], "{choice}");
        }
    }
}
