//! Numbers for different texts, in the order in which they come first: what `group_by` and `dict_encode` do with a column.
//! `as usize` is of lengths which came from a slice, of hashes, which a mask makes places, and of numbers of bits.

use super::{AlignStr, WY_SEED, safe_slice, wyhash};

/// What a slot knows of a text. One of up to 16 bytes is all here: its first and its last bytes and its length. A longer
/// one stays where it is: its address and its length.
#[derive(Clone, Copy)]
struct Name {
    a: u64,
    b: u64,
    /// The length, or [`LONG`].
    kind: u64,
}

const LONG: u64 = 17;
const KIND_BITS: u32 = 5;
const KINDS: u64 = (1 << KIND_BITS) - 1;

/// The longest text which is numbered without a call.
const NEAR: usize = 96;

impl Name {
    /// `None` for a longer text, and for a header without an address or with a negative length.
    ///
    /// # Safety
    /// The text can be read.
    #[inline(always)]
    unsafe fn of_short(text: AlignStr) -> Option<Name> {
        let (bytes, kind) = (text.ptr, text.len.cast_unsigned());
        if kind >= LONG || bytes.is_null() {
            return None;
        }
        let len = kind as usize;
        // SAFETY: each read ends with the text or before.
        let (a, b) = unsafe {
            if len >= 8 {
                (bytes.cast::<u64>().read_unaligned(), bytes.add(len - 8).cast::<u64>().read_unaligned())
            } else if len >= 4 {
                (bytes.cast::<u32>().read_unaligned().into(), bytes.add(len - 4).cast::<u32>().read_unaligned().into())
            } else if len > 0 {
                let at = |place: usize| u64::from(*bytes.add(place));
                (at(0) | at(len / 2) << 8, at(len - 1))
            } else {
                (0, 0)
            }
        };
        Some(Name { a, b, kind })
    }

    fn of_long(text: &[u8]) -> Name {
        Name { a: text.as_ptr() as u64, b: text.len() as u64, kind: LONG }
    }

    /// Where the search for a short name begins.
    #[inline(always)]
    fn place(&self) -> u64 {
        folded(self.a ^ FIRST, self.b ^ SECOND)
    }
}

// Two constants of wyhash 4.
const FIRST: u64 = 0x2d35_8dcc_aa6c_78a5;
const SECOND: u64 = 0x8bb8_4b93_962e_acc9;

/// Both halves of a product, so that each bit depends on all of `a` and `b`.
#[inline(always)]
fn folded(a: u64, b: u64) -> u64 {
    let product = u128::from(a) * u128::from(b);
    product as u64 ^ (product >> 64) as u64
}

/// Where each sixteen bytes of a text of more than 16 begin, and the last sixteen, as long as `go` wants the next.
#[inline(always)]
fn blocks(len: usize, mut go: impl FnMut(usize) -> bool) -> bool {
    let mut at = 0;
    while at + 16 < len {
        if !go(at) {
            return false;
        }
        at += 16;
    }
    go(len - 16)
}

/// The bytes of a text from `at` on.
///
/// # Safety
/// There are sixteen.
#[inline(always)]
unsafe fn block(text: *const u8, at: usize) -> [u64; 2] {
    unsafe { text.add(at).cast::<[u64; 2]>().read_unaligned() }
}

/// Where the search for a text of more than 16 bytes begins.
#[inline(always)]
fn long_place(text: &[u8]) -> u64 {
    if text.len() > NEAR {
        return wyhash(text, WY_SEED);
    }
    let mut place = text.len() as u64;
    blocks(text.len(), |at| {
        // SAFETY: the text has each of its blocks.
        let [a, b] = unsafe { block(text.as_ptr(), at) };
        place = folded(a ^ FIRST, b ^ SECOND ^ place);
        true
    });
    place
}

#[derive(Clone, Copy)]
struct Slot {
    a: u64,
    b: u64,
    /// The kind of the name, and above it the number.
    rest: u64,
}

impl Slot {
    #[inline(always)]
    fn is(&self, name: Name) -> bool {
        self.a == name.a && self.b == name.b && self.rest & KINDS == name.kind
    }

    /// Whether the text is this one. It has more than 16 bytes.
    ///
    /// # Safety
    /// The text of the slot can still be read.
    #[inline(always)]
    unsafe fn holds(&self, text: &[u8]) -> bool {
        if self.b != text.len() as u64 || self.rest & KINDS != LONG {
            return false;
        }
        let kept = self.a as *const u8;
        // SAFETY: both texts have this length.
        unsafe {
            if text.len() > NEAR {
                return core::slice::from_raw_parts(kept, text.len()) == text;
            }
            blocks(text.len(), |at| block(kept, at) == block(text.as_ptr(), at))
        }
    }
}

const SLOTS: usize = 7;

/// Seven slots, filled from the first on. A text is found in them without a branch on which one it is, because no
/// processor can foresee that: each taken slot has a byte in `marks`, bits of its place and the highest bit, always set.
#[derive(Clone, Copy)]
struct Bucket {
    marks: u64,
    slots: [Slot; SLOTS],
}

const FREE: Bucket = Bucket { marks: 0, slots: [Slot { a: 0, b: 0, rest: 0 }; SLOTS] };

#[inline(always)]
fn mark_of(place: u64) -> u64 {
    place >> 56 | 0x80
}

impl Bucket {
    /// The highest bit of each byte in `marks` which is `mark`. One above the lowest may be wrong, if its byte differs
    /// in the lowest bit alone. So it is never that of a free slot, which differs in the highest.
    #[inline(always)]
    fn with(&self, mark: u64) -> u64 {
        const EACH: u64 = 0x0101_0101_0101_0101;
        let other = self.marks ^ (mark * EACH);
        other.wrapping_sub(EACH) & !other & EACH << 7
    }

    #[inline(always)]
    fn is_full(&self) -> bool {
        self.marks >> (8 * (SLOTS - 1)) != 0
    }

    fn taken(&self) -> usize {
        8 - self.marks.leading_zeros() as usize / 8
    }
}

/// How many buckets need no memory.
const HERE: usize = 4;

/// So many buckets are about 11 MiB. Above that a table only doubles: it would cost too much to guess wrong.
const MANY: usize = 1 << 16;

struct Table {
    here: [Bucket; HERE],
    /// More of them each time, and empty as long as `here` is enough.
    large: Vec<Bucket>,
    len: usize,
}

impl Table {
    #[inline(always)]
    fn buckets(&self) -> &[Bucket] {
        if self.large.is_empty() { &self.here } else { &self.large }
    }

    fn buckets_mut(&mut self) -> &mut [Bucket] {
        if self.large.is_empty() { &mut self.here } else { &mut self.large }
    }

    /// The number of any text, and whether it is a new one.
    ///
    /// # Safety
    /// The text can be read, now and as long as the table is used. `new` is where a search for it began which did not
    /// find it. It is the text at `i` of `n`.
    #[inline(never)]
    unsafe fn number(&mut self, text: AlignStr, new: Option<u64>, i: usize, n: usize) -> (usize, bool) {
        let bytes: &[u8] = unsafe { safe_slice(text.ptr, text.len) };
        let short = unsafe { Name::of_short(AlignStr { ptr: bytes.as_ptr(), len: bytes.len() as i64 }) };
        let name = short.unwrap_or_else(|| Name::of_long(bytes));
        let place = new.unwrap_or_else(|| if name.kind == LONG { long_place(bytes) } else { name.place() });
        // SAFETY: the texts of all slots can be read.
        let right = |slot: &Slot| if name.kind == LONG { unsafe { slot.holds(bytes) } } else { slot.is(name) };
        if new.is_none() && let Some(number) = find(self.buckets(), place, right) {
            return (number, false);
        }
        // Four of seven slots are taken at most, so few buckets are full and the search for a free slot ends.
        if self.len == self.buckets().len() * 4 {
            // As many as if the rest of the column were like its beginning.
            self.grow(self.len.saturating_mul(n / i.max(1) + 1));
        }
        let number = self.len;
        put(self.buckets_mut(), Slot { a: name.a, b: name.b, rest: name.kind | (number as u64) << KIND_BITS }, place);
        self.len += 1;
        (number, true)
    }

    /// Make room for `texts`, within bounds: the beginning of a column may mislead.
    fn grow(&mut self, texts: usize) {
        let len = self.buckets().len();
        let most = (len * 16).min(MANY).max(len * 2);
        let mut next = vec![FREE; (texts / 4).clamp(len * 2, most).next_power_of_two()];
        for bucket in self.buckets() {
            for slot in &bucket.slots[..bucket.taken()] {
                let name = Name { a: slot.a, b: slot.b, kind: slot.rest & KINDS };
                let place = if name.kind == LONG {
                    // SAFETY: the texts of all slots can be read.
                    long_place(unsafe { core::slice::from_raw_parts(name.a as *const u8, name.b as usize) })
                } else {
                    name.place()
                };
                put(&mut next, *slot, place);
            }
        }
        self.large = next;
    }
}

fn put(buckets: &mut [Bucket], slot: Slot, place: u64) {
    let mask = buckets.len() - 1;
    let mut at = place as usize & mask;
    while buckets[at].is_full() {
        at = (at + 1) & mask;
    }
    let bucket = &mut buckets[at];
    let free = bucket.taken();
    bucket.marks |= mark_of(place) << (8 * free);
    bucket.slots[free] = slot;
}

/// The number in the slot which is `right`.
#[inline(always)]
fn find(buckets: &[Bucket], place: u64, right: impl Fn(&Slot) -> bool) -> Option<usize> {
    let mask = buckets.len() - 1;
    let mut at = place as usize & mask;
    loop {
        // SAFETY: a table has buckets, and no place is above the mask.
        let bucket = unsafe { buckets.get_unchecked(at) };
        let mut found = bucket.with(mark_of(place));
        while found != 0 {
            // SAFETY: only bytes of taken slots are found, and these are seven at most.
            let slot = unsafe { bucket.slots.get_unchecked(found.trailing_zeros() as usize / 8) };
            if right(slot) {
                return Some((slot.rest >> KIND_BITS) as usize);
            }
            found &= found - 1;
        }
        if !bucket.is_full() {
            return None;
        }
        at = (at + 1) & mask;
    }
}

/// Number `n` texts, and say how many different ones there are. `numbered` gets the place of each, its number and
/// whether it is new, and says whether to go on. If not, the answer is `None`.
///
/// # Safety
/// `text_at` gives a text which can be read until the end for each place below `n`.
#[inline(always)]
pub(super) unsafe fn number_texts(
    n: usize,
    text_at: impl Fn(usize) -> AlignStr,
    mut numbered: impl FnMut(usize, usize, bool) -> bool,
) -> Option<usize> {
    let mut table = Table { here: [FREE; HERE], large: Vec::new(), len: 0 };
    // SAFETY: the caller gives texts which can be read until the end.
    let bytes_at = |i| unsafe { let text = text_at(i); safe_slice::<u8>(text.ptr, text.len) };
    let mut i = 0;
    // A column often has one text alone, and then needs no table.
    if n > 1 && bytes_at(0) == bytes_at(1) {
        unsafe { table.number(text_at(0), None, 0, n) };
        if !numbered(0, 0, true) {
            return None;
        }
        let first = bytes_at(0);
        i = 1;
        while i < n && bytes_at(i) == first {
            if !numbered(i, 0, false) {
                return None;
            }
            i += 1;
        }
    }
    loop {
        // A loop for each way to find a text, which a new one leaves, and one for which it is not the way. The first
        // two call nothing, so all their values stay in registers.
        let buckets = table.buckets();
        let mut new = None;
        macro_rules! numbered_while {
            ($text:ident: $name:pat = $named:expr, $place:expr, $right:expr) => {
                while new.is_none() && i < n {
                    let $text = text_at(i);
                    let $name = $named else { break };
                    let place = $place;
                    match find(buckets, place, $right) {
                        Some(number) if numbered(i, number, false) => i += 1,
                        Some(_) => return None,
                        None => new = Some(place),
                    }
                }
            };
        }
        // SAFETY: as above, and a text of some length has an address here.
        unsafe {
            numbered_while!(text: Some(name) = Name::of_short(text), name.place(), |slot| slot.is(name));
            numbered_while!(text: Some(bytes) = long(text, NEAR), long_place(bytes), |slot| slot.holds(bytes));
            numbered_while!(text: Some(bytes) = long(text, isize::MAX as usize), long_place(bytes), |slot| slot.holds(bytes));
        }
        if i == n {
            return Some(table.len);
        }
        let (number, new) = unsafe { table.number(text_at(i), new, i, n) };
        if !numbered(i, number, new) {
            return None;
        }
        i += 1;
    }
}

/// The bytes of a text of more than 16 bytes, and of `most` at most.
///
/// # Safety
/// The text can be read.
#[inline(always)]
unsafe fn long<'a>(text: AlignStr, most: usize) -> Option<&'a [u8]> {
    let len = usize::try_from(text.len).ok()?;
    let fits = (LONG as usize..=most).contains(&len) && !text.ptr.is_null();
    // SAFETY: no text is longer than `isize::MAX`.
    fits.then(|| unsafe { core::slice::from_raw_parts(text.ptr, len) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn view(text: &[u8]) -> AlignStr {
        AlignStr { ptr: text.as_ptr(), len: text.len() as i64 }
    }

    /// The numbers, the places of the new ones and the answer.
    fn numbers(texts: &[AlignStr], room: usize) -> (Vec<usize>, Vec<usize>, Option<usize>) {
        let (mut all, mut new) = (Vec::new(), Vec::new());
        let count = unsafe {
            number_texts(texts.len(), |i| texts[i], |i, number, first| {
                assert_eq!(i, all.len());
                if first && number == room {
                    return false;
                }
                if first {
                    assert_eq!(number, new.len());
                    new.push(i);
                }
                all.push(number);
                true
            })
        };
        (all, new, count)
    }

    #[test]
    fn texts_get_the_numbers_of_a_map() {
        // Every length around each way to read a text. Texts of a length differ in one byte, at each place in turn.
        let mut texts: Vec<Vec<u8>> = vec![Vec::new()];
        for len in (1..=34).chain([47, 48, 49, 95, 96, 97, 98, 200]) {
            texts.push(vec![b'a'; len]);
            for place in 0..len {
                let mut text = vec![b'a'; len];
                text[place] = b'b';
                texts.push(text);
            }
        }
        let kinds = texts.len();
        // First in order, so that the table grows, then mixed and from other addresses.
        let again: Vec<_> = (0..3 * kinds).map(|i| texts[i * 7919 % kinds].clone()).collect();
        texts.extend(again);
        let views: Vec<_> = texts.iter().map(|text| view(text)).collect();
        let mut known = HashMap::new();
        let expected: Vec<_> = texts.iter().map(|text| { let next = known.len(); *known.entry(text).or_insert(next) }).collect();
        assert_eq!(numbers(&views, usize::MAX), (expected.clone(), (0..kinds).collect(), Some(kinds)));
        for room in [0, 1, 16, 17, kinds - 1] {
            assert_eq!(numbers(&views, room), (expected[..room].to_vec(), (0..room).collect(), None));
        }
    }

    #[test]
    fn every_header_without_bytes_is_the_empty_text() {
        let empty = [(std::ptr::null(), 0), (std::ptr::null(), 5), (std::ptr::null(), 40), (b"x".as_ptr(), 0), (b"x".as_ptr(), -1)];
        let mut texts: Vec<_> = empty.iter().map(|&(ptr, len)| AlignStr { ptr, len }).collect();
        texts.insert(2, view(b"\0"));
        texts.push(view(&[0; 17]));
        assert_eq!(numbers(&texts, 3), (vec![0, 0, 1, 0, 0, 0, 2], vec![0, 2, 6], Some(3)));
        assert_eq!(numbers(&[], 0), (vec![], vec![], Some(0)));
    }

    #[test]
    fn a_mark_is_found_in_taken_slots_alone() {
        for mark in 0x80..=0xff_u64 {
            for other in [mark, mark ^ 1, 0x80, 0xff] {
                for taken in 0..=SLOTS {
                    for place in 0..taken {
                        let mut bucket = FREE;
                        for slot in 0..taken {
                            bucket.marks |= (if slot == place { mark } else { other }) << (8 * slot);
                        }
                        let found = bucket.with(mark);
                        assert_ne!(found & 0x80 << (8 * place), 0);
                        assert_eq!(found.checked_shr(8 * taken as u32).unwrap_or(0), 0);
                        assert_eq!((bucket.taken(), bucket.is_full()), (taken, taken == SLOTS));
                    }
                }
            }
        }
    }
}
