//! Fast-path string primitives (`memcmp`-class) shared as ONE source, compiled TWICE.
//!
//! These four `align_rt_str_*` functions and their helpers are the
//! guarded set for the M14 Slice-2 runtime-bitcode LTO (`docs/impl/07-roadmap.md`). They live in
//! their own file so the driver's `build.rs` can compile exactly them — dependency-free (slice ops
//! only, no `align_hash`/`memchr`) — to a standalone LLVM-bitcode artifact that `alignc --rt-lto`
//! links into the program module, exposing the constant-length `x == "literal"` fast path to the
//! optimizer (probe: `str_eq` 2.1×). The identical file is also compiled into
//! `libalign_runtime.a` (`mod str_prims; pub use str_prims::*;` in `lib.rs`), so there is one
//! source of truth: the staticlib path and the bitcode path can never drift. A program with the bodies
//! compares a literal of up to 16 bytes without them (plan 455).
//!
//! `str_cmp` deliberately stays in `lib.rs` — the probe measured it *regressing* under a post-link
//! reoptimization (~0.72×), so it must remain an opaque call resolved from the `.a`, never a body
//! visible to the merged module's inliner.

/// Construct a `&[T]` from an FFI pointer and `i64` length, returning an empty slice if `len <= 0`,
/// `ptr` is null, or the total byte size would exceed `isize::MAX`. The single memory-safety guard
/// shared by every `memcmp`-class primitive here (moved verbatim from `lib.rs`).
///
/// # Safety
/// When it returns a non-empty slice, `ptr`/`len` must describe a valid, initialized `[T]` range
/// that stays valid for the borrow.
#[inline(always)]
pub unsafe fn safe_slice<'a, T>(ptr: *const T, len: i64) -> &'a [T] {
    let Ok(n) = isize::try_from(len) else { return &[] };
    if n <= 0 || ptr.is_null() { return &[] }
    let n = n as usize;
    let size = std::mem::size_of::<T>();
    if size > 0 && n > isize::MAX as usize / size { return &[] }
    unsafe { std::slice::from_raw_parts(ptr, n) }
}

/// Resolve equality of the two ranges before normalizing either one to an empty slice.
///
/// # Safety
/// Each nonnull pointer with a positive length representable as `isize` must
/// address that many initialized bytes readable for the duration of the call.
unsafe fn equal_bytes(
    a: *const u8,
    alen: i64,
    b: *const u8,
    blen: i64,
    compare: impl FnOnce(&[u8], &[u8]) -> bool,
) -> i32 {
    if alen != blen {
        return 0;
    }
    // Equal negative lengths must fail even for identical pointers. Empty views and
    // identical nonnegative views agree. On a narrow host, an oversized positive
    // length makes both safe_slice results empty regardless of the pointers.
    if alen <= 0 || a == b || isize::try_from(alen).is_err() {
        return i32::from(alen >= 0);
    }
    // Exactly one null would leave just one side empty. Otherwise both ranges
    // have the same positive length and need no substitute pointers.
    if a.is_null() || b.is_null() {
        return 0;
    }
    let (x, y) = unsafe { (safe_slice(a, alen), safe_slice(b, blen)) };
    i32::from(compare(x, y))
}

/// Equality with ASCII letters folded, a vector or a word at a time. The first and the last block
/// overlap when the length is between two block sizes.
#[inline]
pub(crate) fn ascii_case_equal(a: &[u8], b: &[u8]) -> bool {
    #[inline(always)]
    fn same<const N: usize>(a: &[u8; N], b: &[u8; N]) -> bool {
        #[inline(always)]
        fn lower(byte: u8) -> u8 {
            byte | u8::from(byte.wrapping_sub(b'A') < 26) << 5
        }
        let mut different = 0;
        for i in 0..N {
            different |= lower(a[i]) ^ lower(b[i]);
        }
        different == 0
    }
    #[inline(always)]
    fn same_ends<const N: usize>(a: &[u8], b: &[u8]) -> Option<bool> {
        let (first, last) = (same::<N>(a.first_chunk()?, b.first_chunk()?), same::<N>(a.last_chunk()?, b.last_chunk()?));
        Some(first & last)
    }
    if a.len() != b.len() {
        return false;
    }
    let (mut x, mut y) = (a, b);
    while let (Some((block, after)), Some((other, others))) = (x.split_first_chunk::<16>(), y.split_first_chunk()) {
        if !same(block, other) {
            return false;
        }
        (x, y) = (after, others);
    }
    if let (Some(a), Some(b)) = (a.last_chunk::<16>(), b.last_chunk()) {
        return same(a, b);
    }
    if let Some(equal) = same_ends::<8>(a, b) {
        return equal;
    }
    if let Some(equal) = same_ends::<4>(a, b) {
        return equal;
    }
    a.eq_ignore_ascii_case(b)
}

/// Byte-equality of two `str` views (M5). Returns 1 if equal, else 0.
///
/// # Safety
/// Each nonnull pointer with a positive length representable as `isize` must
/// address that many initialized bytes readable for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_str_eq(a: *const u8, alen: i64, b: *const u8, blen: i64) -> i32 {
    unsafe { equal_bytes(a, alen, b, blen, |x, y| x == y) }
}

/// `s.eq_ignore_ascii_case(other)` (M5, `core.string`) — 1 if the two byte runs are equal with ASCII
/// letters compared case-insensitively (non-ASCII bytes compare exactly), else 0. Not Unicode
/// case-folding (that stays package-level). Backed by [`ascii_case_equal`].
///
/// # Safety
/// Each nonnull pointer with a positive length representable as `isize` must
/// address that many initialized bytes readable for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_str_eq_ignore_case(aptr: *const u8, alen: i64, bptr: *const u8, blen: i64) -> i32 {
    unsafe { equal_bytes(aptr, alen, bptr, blen, ascii_case_equal) }
}

/// `s.starts_with(prefix)` (M5, `core.string`) — 1 if `s` begins with `prefix`'s bytes, else 0.
///
/// # Safety
/// Both `ptr`/`len` pairs must describe valid byte ranges for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_str_starts_with(hptr: *const u8, hlen: i64, pptr: *const u8, plen: i64) -> i32 {
    if plen <= 0 {
        return 1;
    }
    if plen > hlen {
        return 0;
    }
    // Resolve the empty-slice normalization together so constant-length comparisons
    // do not carry two conditional lengths and substitute pointers into LLVM.
    if hptr.is_null() || pptr.is_null() {
        return i32::from(hptr == pptr);
    }
    let (hay, pre) = unsafe {
        (
            safe_slice(hptr, plen),
            safe_slice(pptr, plen),
        )
    };
    (hay == pre) as i32
}

/// `s.ends_with(suffix)` (M5, `core.string`) — 1 if `s` ends with `suffix`'s bytes, else 0.
///
/// # Safety
/// Both `ptr`/`len` pairs must describe valid byte ranges for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_str_ends_with(hptr: *const u8, hlen: i64, sptr: *const u8, slen: i64) -> i32 {
    if slen <= 0 {
        return 1;
    }
    if slen > hlen {
        return 0;
    }
    // Keep the same nullable-pair normalization as starts_with, before tail arithmetic.
    if hptr.is_null() || sptr.is_null() {
        return i32::from(hptr == sptr);
    }
    // Compare the trailing `slen` bytes of the haystack against the suffix.
    let tail = unsafe { hptr.add((hlen - slen) as usize) };
    let (hay, suf) = unsafe {
        (
            safe_slice(tail, slen),
            safe_slice(sptr, slen),
        )
    };
    (hay == suf) as i32
}
