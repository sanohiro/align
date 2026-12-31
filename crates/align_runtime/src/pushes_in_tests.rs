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

/// The writes of a builder as a program calls them: with the length before, for the length after.
macro_rules! writes {
    ($($name:ident = $native:ident($($argument:ident: $ty:ty),*);)*) => {$(
        pub(super) unsafe fn $name(b: *mut Builder, $($argument: $ty),*) {
            unsafe {
                let end = $native(b, $($argument,)* initialized_builder_len((*b).buf.len));
                assert_eq!(end, initialized_builder_len((*b).buf.len), "{}", stringify!($native));
            }
        }
    )*};
}

writes! {
    builder_write = align_rt_builder_write(ptr: *const u8, len: i64);
    builder_write_json_str = align_rt_builder_write_json_str(ptr: *const u8, len: i64);
    builder_write_int = align_rt_builder_write_int(v: i64);
    builder_write_uint = align_rt_builder_write_uint(v: u64);
    builder_write_bool = align_rt_builder_write_bool(v: i32);
    builder_write_char = align_rt_builder_write_char(c: u32);
    builder_write_f64 = align_rt_builder_write_f64(x: f64);
    builder_write_f32 = align_rt_builder_write_f32(x: f32);
    json_builder_write_f64 = align_rt_json_builder_write_f64(x: f64);
    json_builder_write_f32 = align_rt_json_builder_write_f32(x: f32);
}
