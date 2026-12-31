//! What a program does around the slow paths of its pushes and puts, for the unit tests: take the place, and fill it.

use super::*;

/// `b.push(v)` of an element which is the `elem_size` bytes at `source`.
pub(super) unsafe fn row(b: *mut ArrayBuilder, source: *const u8) {
    unsafe {
        let place = align_rt_array_builder_push(b);
        if (*b).elem_size != 0 {
            core::ptr::copy_nonoverlapping(source, place, (*b).elem_size);
        }
    }
}

/// `b.push(v)` of a scalar of up to eight bytes.
pub(super) unsafe fn word(b: *mut ArrayBuilder, bits: u64) {
    assert!(unsafe { (*b).elem_size } <= 8);
    unsafe { row(b, bits.to_le_bytes().as_ptr()) };
}

/// `b.push(s)` of an owned `string`, which the builder frees from then on.
pub(super) unsafe fn text(b: *mut ArrayBuilder, ptr: *const u8, len: i64) {
    assert_eq!(unsafe { (*b).elem_size }, core::mem::size_of::<AlignStr>());
    unsafe { row(b, (&AlignStr { ptr, len } as *const AlignStr).cast()) };
    LIVE_ARRAY_BUILDER_STRINGS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
}

/// `b.put_*_le(v)` of the low `width` bytes of `bits`.
pub(super) unsafe fn put(b: *mut Buffer, bits: u64, width: usize) {
    unsafe { core::ptr::copy_nonoverlapping(bits.to_le_bytes().as_ptr(), align_rt_buffer_put(b, width as i64), width) };
}
