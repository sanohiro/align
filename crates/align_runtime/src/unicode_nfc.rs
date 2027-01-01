//! Unicode 16 NFC. All temporary and result storage has one fallible owner.
use crate::unicode_data::{CCC, COMPOSITION, DECOMPOSITION, NFC_MASKS, NFC_PAGES};
use crate::{AL_CODE, AL_INVALID, AlignStr, align_rt_free, try_owned_alloc};
use core::{mem, ptr, slice};

#[derive(Clone, Copy)]
struct Unit {
    value: char,
    class: u8,
    ordinal: usize,
}

struct Allocation(*mut u8);
impl Allocation {
    fn new(size: usize) -> Result<Self, i32> {
        let pointer = try_owned_alloc(size);
        if pointer.is_null() {
            Err(AL_CODE + libc::ENOMEM)
        } else {
            Ok(Self(pointer))
        }
    }
    fn publish(mut self) -> *mut u8 {
        let pointer = self.0;
        self.0 = ptr::null_mut();
        pointer
    }
}
impl Drop for Allocation {
    fn drop(&mut self) {
        // SAFETY: this guard uniquely owns a compatible allocation or canonical null.
        unsafe { align_rt_free(self.0) };
    }
}

fn extent(count: usize, width: usize) -> Option<usize> {
    let bytes = count.checked_mul(width)?;
    (bytes <= usize::MAX / 2 && i64::try_from(bytes).is_ok()).then_some(bytes)
}

/// The first entry of each block of 256 scalars, for tables sorted by scalar. The casts are evaluated
/// at compile time and lossless: a scalar has 21 bits, and the last assertion bounds every index.
const PAGES: usize = 0x2fc;
macro_rules! page_starts {
    ($table:ident) => {{
        let mut starts = [0u16; PAGES + 1];
        let (mut page, mut index) = (0, 0);
        while page <= PAGES {
            while index < $table.len() && ($table[index].0 as usize) >> 8 < page {
                index += 1;
            }
            starts[page] = index as u16;
            page += 1;
        }
        assert!(index == $table.len() && index <= u16::MAX as usize);
        starts
    }};
}
static CCC_PAGES: [u16; PAGES + 1] = page_starts!(CCC);
static DECOMPOSITION_PAGES: [u16; PAGES + 1] = page_starts!(DECOMPOSITION);
static COMPOSITION_PAGES: [u16; PAGES + 1] = page_starts!(COMPOSITION);

/// The entries of `table` whose scalar shares the block of `value`.
fn page<'a, T>(table: &'a [T], starts: &[u16; PAGES + 1], value: char) -> &'a [T] {
    let page = usize::try_from(u32::from(value) >> 8).unwrap_or(PAGES);
    match starts.get(page..page + 2) {
        Some(&[start, end]) => &table[usize::from(start)..usize::from(end)],
        _ => &[],
    }
}

fn combining_class(value: char) -> u8 {
    if value < CCC[0].0 {
        return 0;
    }
    let entries = page(CCC, &CCC_PAGES, value);
    entries
        .binary_search_by_key(&value, |entry| entry.0)
        .map_or(0, |index| entries[index].1)
}

fn decompose(value: char, mut emit: impl FnMut(char) -> Result<(), i32>) -> Result<(), i32> {
    let code = u32::from(value);
    if value < DECOMPOSITION[0].0 {
        return emit(value);
    }
    let entries = page(DECOMPOSITION, &DECOMPOSITION_PAGES, value);
    if (0xac00..0xac00 + 11172).contains(&code) {
        let offset = code - 0xac00;
        emit(char::from_u32(0x1100 + offset / 588).ok_or(AL_INVALID)?)?;
        emit(char::from_u32(0x1161 + (offset % 588) / 28).ok_or(AL_INVALID)?)?;
        if !offset.is_multiple_of(28) {
            emit(char::from_u32(0x11a7 + offset % 28).ok_or(AL_INVALID)?)?;
        }
    } else if let Ok(index) = entries.binary_search_by_key(&value, |entry| entry.0) {
        for &part in entries[index].1 {
            emit(part)?;
        }
    } else {
        emit(value)?;
    }
    Ok(())
}

fn compose(left: char, right: char) -> Option<char> {
    let (a, b) = (u32::from(left), u32::from(right));
    if (0x1100..0x1100 + 19).contains(&a) && (0x1161..0x1161 + 21).contains(&b) {
        return char::from_u32(0xac00 + (a - 0x1100) * 588 + (b - 0x1161) * 28);
    }
    if (0xac00..0xac00 + 11172).contains(&a)
        && (a - 0xac00).is_multiple_of(28)
        && (0x11a8..0x11a7 + 28).contains(&b)
    {
        return char::from_u32(a + b - 0x11a7);
    }
    let entries = page(COMPOSITION, &COMPOSITION_PAGES, left);
    entries
        .binary_search_by_key(&(left, right), |entry| (entry.0, entry.1))
        .ok()
        .map(|index| entries[index].2)
}

// UAX #15 §9. A non-starter may require reordering even when NFC_QC is Yes.
// Test the complete input because even a class-zero character can compose.
fn nfc_starter(value: char) -> bool {
    let Ok(code) = usize::try_from(u32::from(value)) else {
        return false;
    };
    let Some(&page) = NFC_PAGES.get(code >> 8) else {
        return true;
    };
    NFC_MASKS[usize::from(page)][(code >> 6) & 3] & (1 << (code & 63)) == 0
}

/// The next part of `input` at or after `from` which normalization can change. `from` is zero or the
/// end of the previous part.
///
/// A starter that passes the quick check begins a new part: it never combines with earlier text and
/// no mark moves across it. A part therefore extends from the last such starter before a character
/// that fails the check up to the next such starter. The text between two parts stays unchanged.
fn next_changing(input: &str, from: usize) -> Option<(usize, usize)> {
    let mut start = from;
    let mut rest = input[from..].chars();
    loop {
        let at = input.len() - rest.as_str().len();
        let value = rest.next()?;
        if !nfc_starter(value) {
            break;
        }
        start = at;
        // Every scalar below U+0300 passes the check. Its first byte is below 0xcc, as are all
        // continuation bytes. Skip blocks of them, the last of which may end within a scalar.
        if value < '\u{300}' {
            let bytes = input.as_bytes();
            let mut skipped = at;
            while let Some(block) = bytes[skipped..].first_chunk::<16>()
                && block.iter().fold(true, |plain, &byte| plain & (byte < 0xcc))
            {
                skipped += block.len();
            }
            if skipped > at {
                start = input.floor_char_boundary(skipped - 1);
                rest = input[start..].chars();
                rest.next();
            }
        }
    }
    let end = rest.find(|&value| nfc_starter(value));
    Some((start, input.len() - rest.as_str().len() - end.map_or(0, char::len_utf8)))
}

fn copied(input: &str) -> Result<AlignStr, i32> {
    let len = i64::try_from(input.len()).map_err(|_| AL_INVALID)?;
    let output = Allocation::new(input.len())?;
    // SAFETY: fresh storage is disjoint and sized to this nonempty input.
    unsafe { ptr::copy_nonoverlapping(input.as_ptr(), output.0, input.len()) };
    Ok(AlignStr { ptr: output.publish(), len })
}

/// Order the marks of one decomposed part and compose it in place. Returns the remaining count.
fn compose_part(units: &mut [Unit]) -> usize {
    let mut start = 0;
    for index in 0..units.len() {
        if units[index].class == 0 {
            units[start..index].sort_unstable_by_key(|unit| (unit.class, unit.ordinal));
            start = index + 1;
        }
    }
    units[start..].sort_unstable_by_key(|unit| (unit.class, unit.ordinal));
    let mut written = 0;
    let mut starter: Option<usize> = None;
    let mut last_class = 0;
    for index in 0..units.len() {
        let unit = units[index];
        if let Some(position) = starter
            && (last_class == 0 || last_class < unit.class)
            && let Some(composed) = compose(units[position].value, unit.value)
        {
            units[position].value = composed;
            continue;
        }
        if unit.class == 0 {
            starter = Some(written);
        }
        last_class = unit.class;
        units[written] = unit;
        written += 1;
    }
    written
}

fn normalize(input: &str) -> Result<AlignStr, i32> {
    if input.is_empty() {
        return Ok(AlignStr {
            ptr: ptr::null(),
            len: 0,
        });
    }
    extent(input.len(), 1).ok_or(AL_INVALID)?;
    let first = if input.is_ascii() { None } else { next_changing(input, 0) };
    let Some(first) = first else {
        return copied(input);
    };
    let parts = || core::iter::successors(Some(first), |&(_, end)| next_changing(input, end));

    let mut count = 0usize;
    for (start, end) in parts() {
        for value in input[start..end].chars() {
            decompose(value, |_| {
                count = count.checked_add(1).ok_or(AL_INVALID)?;
                Ok(())
            })?;
        }
    }
    let scratch = Allocation::new(extent(count, mem::size_of::<Unit>()).ok_or(AL_INVALID)?)?;
    let pointer = scratch.0.cast::<Unit>();
    let mut filled = 0usize;
    let mut kept = 0usize;
    let mut length = input.len();
    for (start, end) in parts() {
        let part = filled;
        for value in input[start..end].chars() {
            decompose(value, |part| {
                // The same immutable table/count traversal supplies exactly count elements.
                // Keep the write guard even if a future table-generation change breaks that proof.
                if filled >= count {
                    return Err(AL_INVALID);
                }
                // SAFETY: malloc aligns Unit, admitted extent bounds this unique initialized slot.
                unsafe {
                    pointer.add(filled).write(Unit {
                        value: part,
                        class: combining_class(part),
                        ordinal: filled,
                    });
                }
                filled += 1;
                Ok(())
            })?;
        }
        // SAFETY: every element below `filled` was initialized; the unique guard outlives this slice.
        let units = unsafe { slice::from_raw_parts_mut(pointer, filled) };
        let remaining = compose_part(&mut units[part..]);
        let bytes: usize = units[part..part + remaining].iter().map(|unit| unit.value.len_utf8()).sum();
        length = (length - (end - start)).checked_add(bytes).ok_or(AL_INVALID)?;
        // The composed parts stay adjacent. The first unit of each records how many follow.
        units.copy_within(part..part + remaining, kept);
        units[kept].ordinal = remaining;
        kept += remaining;
    }
    let length = extent(length, 1).ok_or(AL_INVALID)?;
    let output = Allocation::new(length)?;
    // SAFETY: the fresh allocation is disjoint and has exactly `length` bytes.
    let target = unsafe { slice::from_raw_parts_mut(output.0.cast::<mem::MaybeUninit<u8>>(), length) };
    // SAFETY: the first `kept` units were initialized above and are no longer mutated.
    let mut units = unsafe { slice::from_raw_parts(pointer, kept) };
    let mut offset = 0usize;
    let mut write = |bytes: &[u8]| {
        target[offset..][..bytes.len()].write_copy_of_slice(bytes);
        offset += bytes.len();
    };
    let mut copied = 0usize;
    for (start, end) in parts() {
        write(&input.as_bytes()[copied..start]);
        let (part, others) = units.split_at(units[0].ordinal);
        for unit in part {
            write(unit.value.encode_utf8(&mut [0; 4]).as_bytes());
        }
        units = others;
        copied = end;
    }
    write(&input.as_bytes()[copied..]);
    if offset != length {
        return Err(AL_INVALID);
    }
    let len = i64::try_from(length).map_err(|_| AL_INVALID)?;
    Ok(AlignStr {
        ptr: output.publish(),
        len,
    })
}

/// Explicit NFC; errors leave canonical zero output after output-metadata admission.
///
/// # Safety
/// A nonnull aligned nonwrapping out span names writable AlignStr storage without a live
/// owner. No reference may forbid output writes, even if input overlaps it. An admitted
/// nonempty, disjoint input span names initialized readable bytes for the call duration.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn align_rt_unicode_nfc(
    out: *mut AlignStr,
    input: *const u8,
    input_len: i64,
) -> i32 {
    let address = out.addr();
    if out.is_null() || !address.is_multiple_of(mem::align_of::<AlignStr>()) {
        return AL_INVALID;
    }
    let Some(end) = address.checked_add(mem::size_of::<AlignStr>()) else {
        return AL_INVALID;
    };
    // SAFETY: the output span is admitted; caller supplies its writable provenance.
    unsafe {
        out.write(AlignStr {
            ptr: ptr::null(),
            len: 0,
        })
    };
    let Ok(length) = usize::try_from(input_len) else {
        return AL_INVALID;
    };
    if extent(length, 1).is_none() {
        return AL_INVALID;
    }
    let start = input.addr();
    let Some(input_end) = start.checked_add(length) else {
        return AL_INVALID;
    };
    if length > 0 && (input.is_null() || (start < end && address < input_end)) {
        return AL_INVALID;
    }
    let bytes = if length == 0 {
        &[]
    } else {
        // SAFETY: metadata/overlap admitted before making a reference; caller owns liveness.
        unsafe { slice::from_raw_parts(input, length) }
    };
    let Ok(text) = core::str::from_utf8(bytes) else {
        return AL_INVALID;
    };
    match normalize(text) {
        Ok(value) => {
            // SAFETY: output is still uniquely writable; transfer exactly one fresh owner.
            unsafe { out.write(value) };
            0
        }
        Err(code) => code,
    }
}

#[cfg(test)]
mod tests;
