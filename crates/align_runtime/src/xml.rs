use super::block_search::{find, find_before, first_mark, marks};
use super::{AL_INVALID, AlignStr, align_rt_alloc, align_rt_free, align_rt_realloc, owned_str_copy, starts_with_name, validate_utf8};
use core::{
    mem::{self, MaybeUninit},
    ptr,
};

const XML_MAGIC: u64 = 0x414c_584d_4c52_4452;
const MAX_DEPTH: usize = 256;
const MAX_ATTRIBUTES: usize = 256;

/// No event yet, or none left.
const EVENT_NONE: u32 = 0;
const EVENT_START: u32 = 1;
/// The start of an empty element, whose end is the next event.
const EVENT_EMPTY: u32 = 2;
const EVENT_END: u32 = 3;
const EVENT_TEXT: u32 = 4;
const EVENT_CDATA: u32 = 5;

/// The output of a call which has nothing to give.
const EMPTY: AlignStr = AlignStr { ptr: ptr::null(), len: 0 };

/// What is decoded in a text, in a CDATA section and in the value of an attribute.
const IN_TEXT: [u8; 2] = *b"&\r";
const IN_CDATA: [u8; 1] = *b"\r";
const IN_VALUE: [u8; 4] = *b"&\r\n\t";

#[cfg(test)]
struct XmlWork {
    name_bytes: core::cell::Cell<usize>,
    normalize_passes: core::cell::Cell<usize>,
}

#[cfg(test)]
impl XmlWork {
    fn name_bytes(&self) -> usize {
        self.name_bytes.get()
    }

    fn set_name_bytes(&self, value: usize) {
        self.name_bytes.set(value);
    }

    fn normalize_passes(&self) -> usize {
        self.normalize_passes.get()
    }

    fn set_normalize_passes(&self, value: usize) {
        self.normalize_passes.set(value);
    }

    fn reset(&self) {
        self.name_bytes.set(0);
        self.normalize_passes.set(0);
    }
}

#[cfg(test)]
std::thread_local! {
    static XML_WORK: XmlWork = const { XmlWork {
        name_bytes: core::cell::Cell::new(0),
        normalize_passes: core::cell::Cell::new(0),
    } };
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Span {
    start: usize,
    end: usize,
}

impl Span {
    fn of(self, bytes: &[u8]) -> Option<&[u8]> {
        bytes.get(self.start..self.end)
    }
}

/// One attribute of the current start event. `next` authenticates it for the call which reads it.
#[repr(C)]
#[derive(Clone, Copy)]
struct AttributeSpan {
    name: Span,
    value: Span,
    tag: u64,
}

/// One open element. `next` authenticates it when the element ends.
#[repr(C)]
#[derive(Clone, Copy)]
struct OpenName {
    name: Span,
    tag: u64,
}

/// The fixed fields of a reader.
#[repr(C)]
#[derive(Clone, Copy)]
struct State {
    magic: u64,
    input: *mut u8,
    len: usize,
    /// Where the next event begins: at first the root, and the end of the input behind it.
    cursor: usize,
    /// The name of the element which starts or ends, or the raw text.
    current: Span,
    depth: u16,
    attr_count: u16,
    event: u32,
}

/// The entries of the two arrays below `depth` and `attr_count` are written, the others are not.
#[repr(C)]
pub struct XmlReader {
    state: State,
    state_tag: u64,
    open_names: [MaybeUninit<OpenName>; MAX_DEPTH],
    attrs: [MaybeUninit<AttributeSpan>; MAX_ATTRIBUTES],
}

fn range_end(address: usize, size: usize) -> Option<usize> {
    address.checked_add(size)
}

fn ranges_overlap(a_start: usize, a_end: usize, b_start: usize, b_end: usize) -> bool {
    a_start < b_end && b_start < a_end
}

/// A product with an odd number and a rotation are bijections of the word, so a change of one word
/// always changes the result. No word waits for another one.
#[inline(always)]
fn tag_words<const N: usize>(words: [u64; N]) -> u64 {
    let mut turn = 0;
    words.into_iter().fold(0xcbf2_9ce4_8422_2325, |tag, word| {
        turn += 11;
        tag ^ word.wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(turn)
    })
}

#[inline(always)]
fn word(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

// The tags authenticate private fields without touching historic input bytes. They are invariant
// checksums, not a security boundary: callers cannot construct `xml.reader`, while raw corruption of
// any one field must still fail before a view or cursor action uses it. Fields whose tag matches are
// those which the last call has written, and that writes valid ones only.
//
// The tag of the state covers the fixed fields. Each open element and each attribute has its own
// tag, which is checked by the call that reads the entry, so that no call depends on the depth of
// the document or on the number of attributes.
#[inline(always)]
fn state_tag(state: &State) -> u64 {
    tag_words([
        word(state.input.addr()),
        word(state.len),
        word(state.cursor),
        word(state.current.start),
        word(state.current.end),
        u64::from(state.depth) | u64::from(state.attr_count) << 16 | u64::from(state.event) << 32,
    ])
}

#[inline(always)]
fn open_name_tag(index: usize, name: Span) -> u64 {
    tag_words([word(index), word(name.start), word(name.end)])
}

/// The place of the element name binds the entry to its element: entries of earlier elements stay in
/// the array.
#[inline(always)]
fn attribute_tag(element: usize, index: usize, name: Span, value: Span) -> u64 {
    tag_words([
        word(element),
        word(index),
        word(name.start),
        word(name.end),
        word(value.start),
        word(value.end),
    ])
}

fn pointer_shape<T>(value: *const T) -> Option<(usize, usize)> {
    if value.is_null() {
        return None;
    }
    let start = value.addr();
    if !start.is_multiple_of(mem::align_of::<T>()) {
        return None;
    }
    Some((start, range_end(start, mem::size_of::<T>())?))
}

fn input_shape(input: *const u8, len: i64) -> Option<(usize, usize, usize)> {
    let len = usize::try_from(len).ok()?;
    if len > isize::MAX.unsigned_abs() {
        return None;
    }
    if len == 0 {
        return input.is_null().then_some((0, 0, 0));
    }
    if input.is_null() {
        return None;
    }
    let start = input.addr();
    let end = range_end(start, len)?;
    Some((start, end, len))
}

fn xml_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

#[inline(always)]
fn skip_space(bytes: &[u8], mut pos: usize) -> usize {
    while bytes.get(pos).is_some_and(|byte| xml_space(*byte)) {
        pos += 1;
    }
    pos
}

fn next_char(bytes: &[u8], pos: usize) -> Option<(char, usize)> {
    let first = *bytes.get(pos)?;
    let width = match first {
        0x00..=0x7f => return Some((char::from(first), pos + 1)),
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return None,
    };
    let end = pos.checked_add(width)?;
    let ch = core::str::from_utf8(bytes.get(pos..end)?)
        .ok()?
        .chars()
        .next()?;
    Some((ch, end))
}

fn xml_char(ch: char) -> bool {
    matches!(u32::from(ch), 0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF)
}

/// Whether valid UTF-8 has only characters of [`xml_char`]. No part of a document can hold another
/// one, so all of it is looked at together. What is left to find is a control byte, and U+FFFE or
/// U+FFFF, whose three bytes no other characters have in them. No branch is taken on a byte, so that
/// the loops are vectorized.
fn characters_allowed(bytes: &[u8]) -> bool {
    let (control, lead) = bytes.iter().fold((false, false), |(control, lead), &byte| {
        let refused = (byte < 0x20) & (byte != b'\t') & (byte != b'\n') & (byte != b'\r');
        (control | refused, lead | (byte == 0xef))
    });
    // Most documents have no character whose first byte is that of the two.
    let refused = lead && {
        let (second, third) = (bytes.get(1..).unwrap_or_default(), bytes.get(2..).unwrap_or_default());
        bytes.iter().zip(second).zip(third).fold(false, |found, ((&first, &second), &third)| {
            found | ((first == 0xef) & (second == 0xbf) & (third >= 0xbe))
        })
    };
    !(control || refused)
}

fn name_start(ch: char) -> bool {
    matches!(
        u32::from(ch),
        0x3A | 0x41..=0x5A | 0x5F | 0x61..=0x7A | 0xC0..=0xD6 | 0xD8..=0xF6
            | 0xF8..=0x2FF | 0x370..=0x37D | 0x37F..=0x1FFF | 0x200C..=0x200D
            | 0x2070..=0x218F | 0x2C00..=0x2FEF | 0x3001..=0xD7FF | 0xF900..=0xFDCF
            | 0xFDF0..=0xFFFD | 0x10000..=0xEFFFF
    )
}

fn name_char(ch: char) -> bool {
    name_start(ch)
        || matches!(u32::from(ch), 0x2D | 0x2E | 0x30..=0x39 | 0xB7 | 0x300..=0x36F | 0x203F..=0x2040)
}

const NAME_START: u8 = 1;
const NAME_CHAR: u8 = 2;
/// A byte of a character which is not ASCII.
const NAME_WIDE: u8 = 4;

/// What each byte is in a name.
static NAME_CLASSES: [u8; 256] = {
    let mut classes = [0; 256];
    let mut byte = 0;
    while byte < classes.len() {
        classes[byte] = match byte {
            0x3a | 0x41..=0x5a | 0x5f | 0x61..=0x7a => NAME_START | NAME_CHAR,
            0x2d | 0x2e | 0x30..=0x39 => NAME_CHAR,
            0x80.. => NAME_WIDE,
            _ => 0,
        };
        byte += 1;
    }
    classes
};

/// The end of the name which starts at `start`.
#[inline(always)]
fn name_end(bytes: &[u8], start: usize) -> Option<usize> {
    #[inline(never)]
    fn wide(bytes: &[u8], pos: usize, allowed: fn(char) -> bool) -> Option<usize> {
        next_char(bytes, pos).and_then(|(ch, next)| allowed(ch).then_some(next))
    }
    let class = |pos: usize| bytes.get(pos).map_or(0, |&byte| NAME_CLASSES[usize::from(byte)]);
    let mut pos = match class(start) {
        NAME_WIDE => wide(bytes, start, name_start)?,
        class if class & NAME_START != 0 => start + 1,
        _ => return None,
    };
    loop {
        match class(pos) {
            0 => break,
            NAME_WIDE => match wide(bytes, pos, name_char) {
                Some(next) => pos = next,
                None => break,
            },
            _ => pos += 1,
        }
    }
    #[cfg(test)]
    XML_WORK.with(|work| work.set_name_bytes(work.name_bytes().saturating_add(pos - start)));
    Some(pos)
}

/// A number which differs for nearly all names which do.
#[inline(always)]
fn name_key(name: &[u8]) -> u64 {
    let (first, last) = match (name.first_chunk(), name.last_chunk()) {
        (Some(first), Some(last)) => (u64::from_le_bytes(*first), u64::from_le_bytes(*last)),
        _ => match (name.first_chunk(), name.last_chunk()) {
            (Some(first), Some(last)) => (u64::from(u32::from_le_bytes(*first)), u64::from(u32::from_le_bytes(*last))),
            // The first, the middle and the last byte are all there are.
            _ => {
                let byte = |at: usize| u64::from(name.get(at).copied().unwrap_or(0));
                (byte(0) | byte(name.len() / 2) << 8, byte(name.len().saturating_sub(1)))
            }
        },
    };
    (first ^ last.rotate_left(29) ^ word(name.len())).wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

/// The names of the attributes of one element, as far as it is read.
struct AttributeNames {
    names: [MaybeUninit<(Span, u64)>; MAX_ATTRIBUTES],
    len: usize,
    /// A bit for six bits of each key. Where that of a new name is not set, it is a new one.
    seen: u64,
}

impl AttributeNames {
    /// Whether there is room for `name` and it is a new one.
    #[inline(always)]
    fn insert(&mut self, bytes: &[u8], name: Span, key: u64) -> bool {
        let bit = 1 << (key >> 58);
        if self.seen & bit != 0 && self.has(bytes, name, key) {
            return false;
        }
        let Some(slot) = self.names.get_mut(self.len) else {
            return false;
        };
        slot.write((name, key));
        self.len += 1;
        self.seen |= bit;
        true
    }

    #[inline(never)]
    fn has(&self, bytes: &[u8], name: Span, key: u64) -> bool {
        // SAFETY: `insert` has written the names below `len`.
        let names = unsafe { self.names[..self.len].assume_init_ref() };
        names.iter().any(|&(other, other_key)| other_key == key && other.of(bytes) == name.of(bytes))
    }
}

impl Attributes for AttributeNames {
    #[inline(never)]
    fn value_end(&self, bytes: &[u8], start: usize, quote: u8) -> Option<usize> {
        value_end(bytes, start, quote)
    }

    #[inline(never)]
    fn take(&mut self, bytes: &[u8], name: Span, _value: Span) -> bool {
        self.insert(bytes, name, name.of(bytes).map_or(0, name_key))
    }
}

/// The attributes of the current element in a reader.
struct AttributeSpans<'a> {
    spans: &'a mut [MaybeUninit<AttributeSpan>; MAX_ATTRIBUTES],
    len: u16,
    /// The place of the element name.
    element: usize,
}

impl Attributes for AttributeSpans<'_> {
    /// The value has been checked: a quote in it would be a reference.
    #[inline(never)]
    fn value_end(&self, bytes: &[u8], start: usize, quote: u8) -> Option<usize> {
        Some(find(bytes, start, quote))
    }

    #[inline(never)]
    fn take(&mut self, _bytes: &[u8], name: Span, value: Span) -> bool {
        let index = usize::from(self.len);
        let Some(slot) = self.spans.get_mut(index) else {
            return false;
        };
        slot.write(AttributeSpan { name, value, tag: attribute_tag(self.element, index, name, value) });
        self.len += 1;
        true
    }
}

/// The character of the reference at `start`, where an ampersand is, and the place after it.
#[inline(always)]
fn parse_reference(bytes: &[u8], start: usize) -> Option<(char, usize)> {
    let body = start + 1;
    let digits = match bytes.get(body..)? {
        [b'a', b'm', b'p', b';', ..] => return Some(('&', body + 4)),
        [b'l', b't', b';', ..] => return Some(('<', body + 3)),
        [b'g', b't', b';', ..] => return Some(('>', body + 3)),
        [b'a', b'p', b'o', b's', b';', ..] => return Some(('\'', body + 5)),
        [b'q', b'u', b'o', b't', b';', ..] => return Some(('"', body + 5)),
        [b'#', digits @ ..] => digits,
        _ => return None,
    };
    let (ch, len) = match digits {
        [b'x', digits @ ..] => parse_character::<16>(digits).map(|(ch, len)| (ch, len + 1))?,
        _ => parse_character::<10>(digits)?,
    };
    Some((ch, body + 1 + len))
}

/// The character whose number `text` starts with, and how many bytes that and its semicolon have.
#[inline(never)]
fn parse_character<const RADIX: u32>(text: &[u8]) -> Option<(char, usize)> {
    let mut value = 0u32;
    let mut len = 0;
    while let Some(digit) = text.get(len).and_then(|&byte| char::from(byte).to_digit(RADIX)) {
        value = value.checked_mul(RADIX)?.checked_add(digit)?;
        len += 1;
    }
    if text.get(len) != Some(&b';') {
        return None;
    }
    // No digit at all is a zero, which is no character of a document.
    let ch = char::from_u32(value)?;
    xml_char(ch).then_some((ch, len + 1))
}

/// The end of the text which starts at `start`: the next tag, or the end of the document.
#[inline(always)]
fn text_end(bytes: &[u8], start: usize) -> Option<usize> {
    let end = find(bytes, start, b'<');
    let mut pos = start;
    loop {
        pos = find_before(bytes, pos, end, *b"&]");
        if pos == end {
            return Some(end);
        }
        if bytes[pos] == b'&' {
            pos = parse_reference(bytes, pos)?.1;
        } else if bytes[pos..].starts_with(b"]]>") {
            return None;
        } else {
            pos += 1;
        }
    }
}

/// The end of the value which starts at `start`: its quote, or the end of the document, where the
/// tag cannot end.
#[inline(always)]
fn value_end(bytes: &[u8], start: usize, quote: u8) -> Option<usize> {
    let end = find(bytes, start, quote);
    let mut pos = start;
    loop {
        pos = find_before(bytes, pos, end, *b"<&");
        if pos == end {
            return Some(end);
        }
        if bytes[pos] == b'<' {
            return None;
        }
        pos = parse_reference(bytes, pos)?.1;
    }
}

/// The place after the comment at `start`.
fn parse_comment(bytes: &[u8], start: usize) -> Option<usize> {
    const OPEN: &[u8] = b"<!--";
    let mut pos = start + OPEN.len();
    if bytes.get(start..pos) != Some(OPEN) {
        return None;
    }
    // The first two hyphens must be those of the end.
    loop {
        pos = find(bytes, pos, b'-') + 1;
        if *bytes.get(pos)? == b'-' {
            return (bytes.get(pos + 1) == Some(&b'>')).then_some(pos + 2);
        }
    }
}

/// The text of the CDATA section at `start` and the place after it.
fn parse_cdata(bytes: &[u8], start: usize) -> Option<(Span, usize)> {
    const OPEN: &[u8] = b"<![CDATA[";
    let content = start + OPEN.len();
    if bytes.get(start..content) != Some(OPEN) {
        return None;
    }
    let mut end = content;
    loop {
        end = find(bytes, end, b']');
        if end == bytes.len() {
            return None;
        }
        if bytes[end..].starts_with(b"]]>") {
            return Some((Span { start: content, end }, end + 3));
        }
        end += 1;
    }
}

struct StartTag {
    name: Span,
    end: usize,
    empty: bool,
}

/// What a pass over a document does with an attribute.
trait Attributes {
    /// The end of the value which starts at `start`: its quote, or the end of the document.
    fn value_end(&self, bytes: &[u8], start: usize, quote: u8) -> Option<usize>;
    /// Take the next attribute of the element, or refuse it.
    fn take(&mut self, bytes: &[u8], name: Span, value: Span) -> bool;
}

/// The start tag whose name begins at `start`.
#[inline(always)]
fn parse_start_tag(bytes: &[u8], start: usize, attributes: &mut impl Attributes) -> Option<StartTag> {
    let mut pos = name_end(bytes, start)?;
    let name = Span { start, end: pos };
    loop {
        let before = pos;
        pos = skip_space(bytes, pos);
        match bytes.get(pos)? {
            b'>' => return Some(StartTag { name, end: pos + 1, empty: false }),
            b'/' => return (bytes.get(pos + 1) == Some(&b'>')).then_some(StartTag { name, end: pos + 2, empty: true }),
            _ if pos == before => return None,
            _ => {}
        }
        let end = name_end(bytes, pos)?;
        let name = Span { start: pos, end };
        pos = skip_space(bytes, end);
        if bytes.get(pos) != Some(&b'=') {
            return None;
        }
        pos = skip_space(bytes, pos + 1);
        let quote = *bytes.get(pos)?;
        if !matches!(quote, b'\'' | b'"') {
            return None;
        }
        let value = Span { start: pos + 1, end: attributes.value_end(bytes, pos + 1, quote)? };
        if !attributes.take(bytes, name, value) {
            return None;
        }
        pos = value.end + 1;
    }
}

/// The place after the end tag whose name begins at `start` and must be `name`.
#[inline(always)]
fn parse_end_tag(bytes: &[u8], start: usize, name: &[u8]) -> Option<usize> {
    if !starts_with_name(bytes.get(start..)?, name) {
        return None;
    }
    // A longer name has another byte here.
    let pos = skip_space(bytes, start + name.len());
    (bytes.get(pos) == Some(&b'>')).then_some(pos + 1)
}

fn parse_decl_value<'a>(bytes: &'a [u8], pos: &mut usize, name: &[u8]) -> Option<&'a [u8]> {
    if !bytes.get(*pos..)?.starts_with(name) {
        return None;
    }
    *pos = skip_space(bytes, *pos + name.len());
    if bytes.get(*pos) != Some(&b'=') {
        return None;
    }
    *pos = skip_space(bytes, *pos + 1);
    let quote = *bytes.get(*pos)?;
    if !matches!(quote, b'\'' | b'"') {
        return None;
    }
    let start = *pos + 1;
    let end = find(bytes, start, quote);
    *pos = end + 1;
    (end < bytes.len()).then(|| &bytes[start..end])
}

/// The place after the XML declaration at `start`.
fn parse_xml_declaration(bytes: &[u8], start: usize) -> Option<usize> {
    let mut pos = start + 5;
    if !bytes.get(pos).is_some_and(|byte| xml_space(*byte)) {
        return None;
    }
    pos = skip_space(bytes, pos);
    if parse_decl_value(bytes, &mut pos, b"version")? != b"1.0" {
        return None;
    }
    let mut stage = 0u8;
    loop {
        let before = pos;
        pos = skip_space(bytes, pos);
        let rest = bytes.get(pos..)?;
        if rest.starts_with(b"?>") {
            return Some(pos + 2);
        }
        if pos == before {
            return None;
        }
        if stage == 0 && rest.starts_with(b"encoding") {
            if !parse_decl_value(bytes, &mut pos, b"encoding")?.eq_ignore_ascii_case(b"UTF-8") {
                return None;
            }
            stage = 1;
        } else if stage <= 1 && rest.starts_with(b"standalone") {
            if !matches!(parse_decl_value(bytes, &mut pos, b"standalone")?, b"yes" | b"no") {
                return None;
            }
            stage = 2;
        } else {
            return None;
        }
    }
}

fn initial_content_start(bytes: &[u8]) -> Option<usize> {
    let start = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { 3 } else { 0 };
    if bytes[start..].starts_with(b"<?xml") {
        parse_xml_declaration(bytes, start)
    } else {
        Some(start)
    }
}

/// Check a whole document and give the place of its root.
fn validate_document(bytes: &[u8]) -> Option<usize> {
    if bytes.is_empty() || !validate_utf8(bytes) || !characters_allowed(bytes) {
        return None;
    }
    let mut pos = initial_content_start(bytes)?;
    let mut open = [const { MaybeUninit::<Span>::uninit() }; MAX_DEPTH];
    let mut depth = 0usize;
    let mut attributes = AttributeNames { names: [const { MaybeUninit::uninit() }; MAX_ATTRIBUTES], len: 0, seen: 0 };
    let mut root = None;
    while pos < bytes.len() {
        if bytes[pos] != b'<' {
            if depth > 0 {
                pos = text_end(bytes, pos)?;
                continue;
            }
            // Only spaces are outside of the root.
            let next = skip_space(bytes, pos);
            if next == pos {
                return None;
            }
            pos = next;
            continue;
        }
        match bytes.get(pos + 1)? {
            b'/' => {
                depth = depth.checked_sub(1)?;
                // SAFETY: the start tags have written the names below the depth.
                let name = unsafe { open[depth].assume_init() };
                pos = parse_end_tag(bytes, pos + 2, name.of(bytes)?)?;
            }
            b'!' => {
                pos = match parse_comment(bytes, pos) {
                    Some(end) => end,
                    None if depth > 0 => parse_cdata(bytes, pos)?.1,
                    None => return None,
                };
            }
            _ => {
                if depth == 0 && root.is_some() {
                    return None;
                }
                (attributes.len, attributes.seen) = (0, 0);
                let tag = parse_start_tag(bytes, pos + 1, &mut attributes)?;
                root.get_or_insert(pos);
                // An empty element also counts for the greatest depth.
                let slot = open.get_mut(depth)?;
                if !tag.empty {
                    slot.write(tag.name);
                    depth += 1;
                }
                pos = tag.end;
            }
        }
    }
    root.filter(|_| depth == 0)
}

/// Write the decoded text of `span` to the start of `output` and give it. It is never longer than
/// the span, because no character is longer than its reference.
#[inline(always)]
fn normalize_into<'a, const N: usize>(bytes: &[u8], span: Span, needles: [u8; N], output: &'a mut [MaybeUninit<u8>]) -> Option<&'a [u8]> {
    #[cfg(test)]
    XML_WORK.with(|work| work.set_normalize_passes(work.normalize_passes() + 1));
    let line = if needles.contains(&b'\n') { b' ' } else { b'\n' };
    let mut pos = span.start;
    let mut written = 0;
    while pos < span.end {
        // A block is copied as a whole where there is room for it. What it has behind the first byte
        // to decode or the text is written again or is no part of the output.
        let block = bytes.get(pos..).and_then(|rest| rest.first_chunk::<16>());
        let room = output.get_mut(written..).and_then(|rest| rest.first_chunk_mut::<16>());
        let next = if let (Some(block), Some(room)) = (block, room) {
            room.write_copy_of_slice(block);
            let marks = marks(block, needles);
            span.end.min(pos + if marks == 0 { block.len() } else { first_mark(marks) })
        } else {
            let next = find_before(bytes, pos, span.end, needles);
            output.get_mut(written..written + (next - pos))?.write_copy_of_slice(&bytes[pos..next]);
            next
        };
        written += next - pos;
        pos = next;
        if pos == span.end || !needles.contains(&bytes[pos]) {
            continue;
        }
        if bytes[pos] == b'&' {
            let (ch, next) = parse_reference(bytes, pos)?;
            let mut encoded = [0; 4];
            let encoded = ch.encode_utf8(&mut encoded).as_bytes();
            output.get_mut(written..written + encoded.len())?.write_copy_of_slice(encoded);
            written += encoded.len();
            pos = next;
        } else {
            output.get_mut(written)?.write(line);
            written += 1;
            pos += 1 + usize::from(bytes[pos..span.end].starts_with(b"\r\n"));
        }
    }
    // SAFETY: each byte below `written` was written before that was moved behind it.
    Some(unsafe { output.get(..written)?.assume_init_ref() })
}

/// Decode a text of a document into an allocation of its own.
#[inline(always)]
unsafe fn publish_owned<const N: usize>(bytes: &[u8], span: Span, needles: [u8; N], out: *mut AlignStr) -> i32 {
    let first = find_before(bytes, span.start, span.end, needles);
    if first == span.end {
        unsafe { out.write(owned_str_copy(&bytes[span.start..span.end])) };
        return 0;
    }
    unsafe { publish_normalized(bytes, span, needles, out) }
}

/// The same for a text with something to decode, in one pass over it. A short one is decoded on the
/// stack, a long one in an allocation of the length of the span, which is then cut to that of the
/// result.
#[inline(never)]
unsafe fn publish_normalized<const N: usize>(bytes: &[u8], span: Span, needles: [u8; N], out: *mut AlignStr) -> i32 {
    let mut short = [const { MaybeUninit::uninit() }; 256];
    if let Some(output) = short.get_mut(..span.end - span.start) {
        let Some(text) = normalize_into(bytes, span, needles, output) else {
            return AL_INVALID;
        };
        unsafe { out.write(owned_str_copy(text)) };
        return 0;
    }
    let Ok(raw) = i64::try_from(span.end - span.start) else {
        return AL_INVALID;
    };
    let allocation = align_rt_alloc(raw);
    // SAFETY: the allocation has this many bytes, and nothing else knows it.
    let output = unsafe { core::slice::from_raw_parts_mut(allocation.cast::<MaybeUninit<u8>>(), span.end - span.start) };
    let Some(len) = normalize_into(bytes, span, needles, output).and_then(|text| i64::try_from(text.len()).ok()) else {
        unsafe { align_rt_free(allocation) };
        return AL_INVALID;
    };
    unsafe { out.write(AlignStr { ptr: align_rt_realloc(allocation, len), len }) };
    0
}

/// The state of a reader whose fixed fields are as the last call has written them, and the addresses
/// of the reader.
///
/// # Safety
/// `reader` must be null, misaligned or name a live reader.
#[inline(always)]
unsafe fn checked_state(reader: *const XmlReader) -> Option<(State, usize, usize)> {
    let (start, end) = pointer_shape(reader)?;
    // The fields are read without forming a Rust reference: the stored input may still name an
    // overlapping range, and that must be rejected before any reference or slice exists.
    let state = unsafe { ptr::addr_of!((*reader).state).read() };
    let tag = unsafe { ptr::addr_of!((*reader).state_tag).read() };
    if state.magic != XML_MAGIC || tag != state_tag(&state) {
        return None;
    }
    let input = state.input.addr();
    (!ranges_overlap(start, end, input, range_end(input, state.len)?)).then_some((state, start, end))
}

/// The same for a call with an output, which must overlap neither the reader nor its input.
///
/// # Safety
/// As for [`checked_state`].
#[inline(always)]
unsafe fn checked_output(reader: *const XmlReader, out: *mut AlignStr) -> Option<State> {
    let (reader_start, reader_end) = pointer_shape(reader)?;
    let (out_start, out_end) = pointer_shape(out)?;
    if ranges_overlap(reader_start, reader_end, out_start, out_end) {
        return None;
    }
    let (state, ..) = unsafe { checked_state(reader) }?;
    let input = state.input.addr();
    (!ranges_overlap(out_start, out_end, input, range_end(input, state.len)?)).then_some(state)
}

/// The document of a reader.
///
/// # Safety
/// `state` is that of a live reader, which the slice must not outlive.
#[inline(always)]
unsafe fn document<'a>(state: &State) -> &'a [u8] {
    unsafe { core::slice::from_raw_parts(state.input, state.len) }
}

/// Write the state and its tag.
///
/// # Safety
/// `reader` names a live or a new reader which the call holds alone.
#[inline(always)]
unsafe fn seal(reader: *mut XmlReader, state: State) {
    unsafe {
        ptr::addr_of_mut!((*reader).state).write(state);
        ptr::addr_of_mut!((*reader).state_tag).write(state_tag(&state));
    }
}

/// Write a view of the input.
///
/// # Safety
/// `out` is writable and `span` is one of the document.
#[inline(always)]
unsafe fn publish_view(state: &State, span: Span, out: *mut AlignStr) -> i32 {
    let Ok(len) = i64::try_from(span.end - span.start) else {
        return AL_INVALID;
    };
    unsafe { out.write(AlignStr { ptr: state.input.add(span.start), len }) };
    0
}

#[unsafe(no_mangle)]
/// Parse one owned UTF-8 XML buffer and publish its reader shell.
///
/// # Safety
///
/// `input` must be null exactly when `len` is zero or name a live runtime allocation of `len`
/// bytes. `out` must name writable, aligned pointer storage and must not overlap `input`.
pub unsafe extern "C" fn align_rt_xml_parse(
    input: *mut u8,
    len: i64,
    out: *mut *mut XmlReader,
) -> i32 {
    let Some((out_start, out_end)) = pointer_shape(out) else {
        return AL_INVALID;
    };
    let Some((input_start, input_end, input_len)) = input_shape(input, len) else {
        return AL_INVALID;
    };
    if input_len != 0 && ranges_overlap(out_start, out_end, input_start, input_end) {
        return AL_INVALID;
    }
    unsafe { out.write(ptr::null_mut()) };
    if input_len == 0 {
        return -1;
    }
    let bytes = unsafe { core::slice::from_raw_parts(input, input_len) };
    let Some(root) = validate_document(bytes) else {
        unsafe { align_rt_free(input) };
        return -1;
    };
    let Ok(shell_size) = i64::try_from(mem::size_of::<XmlReader>()) else {
        unsafe { align_rt_free(input) };
        return AL_INVALID;
    };
    let reader = align_rt_alloc(shell_size).cast::<XmlReader>();
    let state = State {
        magic: XML_MAGIC,
        input,
        len: input_len,
        cursor: root,
        current: Span::default(),
        depth: 0,
        attr_count: 0,
        event: EVENT_NONE,
    };
    unsafe {
        seal(reader, state);
        out.write(reader);
    }
    0
}

/// Read the next event of a document which [`validate_document`] has checked. `None` where it is
/// not as it was then, or where the open element is damaged.
///
/// # Safety
/// `reader` names a live reader which the call holds alone, and `state` is its state.
#[inline(always)]
unsafe fn next_event(reader: *mut XmlReader, state: &mut State) -> Option<i32> {
    let ended = state.event == EVENT_END;
    state.attr_count = 0;
    if state.event == EVENT_EMPTY {
        state.event = EVENT_END;
        return Some(2);
    }
    if ended && state.depth == 0 {
        // Only spaces and comments are behind the root.
        state.cursor = state.len;
    }
    let bytes = unsafe { document(state) };
    loop {
        let pos = state.cursor;
        let Some(&first) = bytes.get(pos) else {
            state.event = EVENT_NONE;
            state.current = Span::default();
            return Some(0);
        };
        if first != b'<' {
            let end = find(bytes, pos, b'<');
            state.cursor = end;
            state.current = Span { start: pos, end };
            state.event = EVENT_TEXT;
            return Some(3);
        }
        match bytes.get(pos + 1)? {
            b'/' => {
                state.depth = state.depth.checked_sub(1)?;
                let index = usize::from(state.depth);
                // SAFETY: the start tags have written the entries below the depth.
                let open = unsafe { ptr::addr_of!((*reader).open_names).cast::<OpenName>().add(index).read() };
                if open.tag != open_name_tag(index, open.name) {
                    return None;
                }
                state.cursor = parse_end_tag(bytes, pos + 2, open.name.of(bytes)?)?;
                state.current = Span { start: pos + 2, end: pos + 2 + (open.name.end - open.name.start) };
                state.event = EVENT_END;
                return Some(2);
            }
            b'!' => {
                if let Some(end) = parse_comment(bytes, pos) {
                    state.cursor = end;
                    continue;
                }
                let (content, end) = parse_cdata(bytes, pos)?;
                state.cursor = end;
                if content.start == content.end {
                    continue;
                }
                state.current = content;
                state.event = EVENT_CDATA;
                return Some(3);
            }
            _ => {
                let start = pos + 1;
                // SAFETY: no other reference to the entries exists, and the input does not overlap them.
                let spans = unsafe { &mut *ptr::addr_of_mut!((*reader).attrs) };
                let mut attributes = AttributeSpans { spans, len: 0, element: start };
                let tag = parse_start_tag(bytes, start, &mut attributes)?;
                state.cursor = tag.end;
                state.current = tag.name;
                state.attr_count = attributes.len;
                state.event = EVENT_EMPTY;
                if !tag.empty {
                    let index = usize::from(state.depth);
                    // SAFETY: as for the attributes.
                    let open = unsafe { &mut *ptr::addr_of_mut!((*reader).open_names) };
                    open.get_mut(index)?.write(OpenName { name: tag.name, tag: open_name_tag(index, tag.name) });
                    state.depth += 1;
                    state.event = EVENT_START;
                }
                return Some(1);
            }
        }
    }
}

#[unsafe(no_mangle)]
/// Advance a validated XML reader by one event.
///
/// # Safety
///
/// `reader` must name a live reader shell returned by [`align_rt_xml_parse`].
pub unsafe extern "C" fn align_rt_xml_next(reader: *mut XmlReader) -> i32 {
    let Some((mut state, ..)) = (unsafe { checked_state(reader) }) else {
        return -1;
    };
    let Some(event) = (unsafe { next_event(reader, &mut state) }) else {
        return -1;
    };
    unsafe { seal(reader, state) };
    event
}

#[unsafe(no_mangle)]
/// Publish the current element name as a borrowed input view.
///
/// # Safety
///
/// `reader` must name a live reader shell and `out` must name writable, aligned `AlignStr`
/// storage disjoint from both the shell and its input allocation.
pub unsafe extern "C" fn align_rt_xml_name(reader: *const XmlReader, out: *mut AlignStr) -> i32 {
    let Some(state) = (unsafe { checked_output(reader, out) }) else {
        return AL_INVALID;
    };
    if !matches!(state.event, EVENT_START | EVENT_EMPTY | EVENT_END) {
        unsafe { out.write(EMPTY) };
        return AL_INVALID;
    }
    unsafe { publish_view(&state, state.current, out) }
}

#[unsafe(no_mangle)]
/// Return the number of attributes on the current start event.
///
/// # Safety
///
/// `reader` must name a live reader shell returned by [`align_rt_xml_parse`].
pub unsafe extern "C" fn align_rt_xml_attribute_count(reader: *const XmlReader) -> i64 {
    match unsafe { checked_state(reader) } {
        Some((state, ..)) if matches!(state.event, EVENT_START | EVENT_EMPTY) => i64::from(state.attr_count),
        _ => -1,
    }
}

/// The state of a reader and one attribute of its current start event. The output stays untouched
/// where the reader or that attribute is damaged, and is empty where there is no such attribute.
///
/// # Safety
/// As for [`align_rt_xml_attribute_name`].
#[inline(always)]
unsafe fn attribute(reader: *const XmlReader, out: *mut AlignStr, index: i64) -> Option<(State, AttributeSpan)> {
    let state = unsafe { checked_output(reader, out) }?;
    // Only a start event has attributes.
    let index = usize::try_from(index).ok().filter(|&index| index < usize::from(state.attr_count));
    let Some(index) = index else {
        unsafe { out.write(EMPTY) };
        return None;
    };
    // SAFETY: the start event has written the entries below the count.
    let attr = unsafe { ptr::addr_of!((*reader).attrs).cast::<AttributeSpan>().add(index).read() };
    (attr.tag == attribute_tag(state.current.start, index, attr.name, attr.value)).then_some((state, attr))
}

#[unsafe(no_mangle)]
/// Publish one current attribute name as a borrowed input view.
///
/// # Safety
///
/// `reader` must name a live reader shell and `out` must name writable, aligned `AlignStr`
/// storage disjoint from both the shell and its input allocation.
pub unsafe extern "C" fn align_rt_xml_attribute_name(
    reader: *const XmlReader,
    out: *mut AlignStr,
    index: i64,
) -> i32 {
    match unsafe { attribute(reader, out, index) } {
        Some((state, attr)) => unsafe { publish_view(&state, attr.name, out) },
        None => AL_INVALID,
    }
}

#[unsafe(no_mangle)]
/// Decode one current attribute value into a newly allocated owned string.
///
/// # Safety
///
/// `reader` must name a live reader shell and `out` must name writable, aligned `AlignStr`
/// storage disjoint from both the shell and its input allocation.
pub unsafe extern "C" fn align_rt_xml_attribute_value(
    reader: *const XmlReader,
    out: *mut AlignStr,
    index: i64,
) -> i32 {
    match unsafe { attribute(reader, out, index) } {
        Some((state, attr)) => unsafe {
            out.write(EMPTY);
            publish_owned(document(&state), attr.value, IN_VALUE, out)
        },
        None => AL_INVALID,
    }
}

#[unsafe(no_mangle)]
/// Decode the current text event into a newly allocated owned string.
///
/// # Safety
///
/// `reader` must name a live reader shell and `out` must name writable, aligned `AlignStr`
/// storage disjoint from both the shell and its input allocation.
pub unsafe extern "C" fn align_rt_xml_text(reader: *const XmlReader, out: *mut AlignStr) -> i32 {
    let Some(state) = (unsafe { checked_output(reader, out) }) else {
        return AL_INVALID;
    };
    unsafe { out.write(EMPTY) };
    match state.event {
        EVENT_TEXT => unsafe { publish_owned(document(&state), state.current, IN_TEXT, out) },
        EVENT_CDATA => unsafe { publish_owned(document(&state), state.current, IN_CDATA, out) },
        _ => AL_INVALID,
    }
}

#[unsafe(no_mangle)]
/// Free one XML reader and its consumed source allocation.
///
/// # Safety
///
/// `reader` must be null or name a live shell returned by [`align_rt_xml_parse`] that has not
/// already been freed.
pub unsafe extern "C" fn align_rt_xml_free(reader: *mut XmlReader) {
    if reader.is_null() {
        return;
    }
    let Some((state, ..)) = (unsafe { checked_state(reader) }) else {
        super::panic_abort("xml.reader: malformed private shell");
    };
    unsafe {
        ptr::addr_of_mut!((*reader).state.magic).write(0);
        align_rt_free(state.input);
        align_rt_free(reader.cast::<u8>());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe fn owned(bytes: &[u8]) -> *mut u8 {
        if bytes.is_empty() {
            return ptr::null_mut();
        }
        let allocation = align_rt_alloc(i64::try_from(bytes.len()).unwrap());
        unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), allocation, bytes.len()) };
        allocation
    }

    unsafe fn parse(bytes: &[u8]) -> Result<*mut XmlReader, i32> {
        let input = unsafe { owned(bytes) };
        let mut reader = ptr::null_mut();
        let status = unsafe { align_rt_xml_parse(input, bytes.len() as i64, &mut reader) };
        if status == 0 { Ok(reader) } else { Err(status) }
    }

    fn view_len(len: i64) -> usize {
        usize::try_from(len).unwrap_or_else(|_| panic!("successful XML view has invalid length {len}"))
    }

    unsafe fn borrowed_view(
        reader: *const XmlReader,
        f: unsafe extern "C" fn(*const XmlReader, *mut AlignStr) -> i32,
    ) -> String {
        let mut out = AlignStr {
            ptr: ptr::null(),
            len: 0,
        };
        assert_eq!(unsafe { f(reader, &mut out) }, 0);
        let bytes = unsafe { core::slice::from_raw_parts(out.ptr, view_len(out.len)) };
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    unsafe fn owned_view(
        reader: *const XmlReader,
        f: unsafe extern "C" fn(*const XmlReader, *mut AlignStr) -> i32,
    ) -> String {
        let mut out = AlignStr {
            ptr: ptr::null(),
            len: 0,
        };
        assert_eq!(unsafe { f(reader, &mut out) }, 0);
        let bytes = if out.len == 0 {
            &[][..]
        } else {
            unsafe { core::slice::from_raw_parts(out.ptr, view_len(out.len)) }
        };
        let value = String::from_utf8(bytes.to_vec()).unwrap();
        unsafe { align_rt_free(out.ptr as *mut u8) };
        value
    }

    unsafe fn owned_value(reader: *const XmlReader, index: i64) -> String {
        let mut out = AlignStr {
            ptr: ptr::null(),
            len: 0,
        };
        assert_eq!(
            unsafe { align_rt_xml_attribute_value(reader, &mut out, index) },
            0
        );
        let bytes = if out.len == 0 {
            &[][..]
        } else {
            unsafe { core::slice::from_raw_parts(out.ptr, view_len(out.len)) }
        };
        let value = String::from_utf8(bytes.to_vec()).unwrap();
        unsafe { align_rt_free(out.ptr as *mut u8) };
        value
    }

    #[test]
    fn document_profile_and_event_stream_are_exact() {
        unsafe {
            let reader = parse(b"\xEF\xBB\xBF<?xml version='1.0' encoding='utf-8' standalone='yes'?><!--p--><a x='1\r\n&amp;&#13;'>left&amp;y&#33;<!--g--><![CDATA[<&\r]]><b/>right</a>").unwrap();
            assert_eq!(align_rt_xml_next(reader), 1);
            assert_eq!(borrowed_view(reader, align_rt_xml_name), "a");
            assert_eq!(align_rt_xml_attribute_count(reader), 1);
            let mut attr_name = AlignStr {
                ptr: ptr::null(),
                len: 0,
            };
            assert_eq!(align_rt_xml_attribute_name(reader, &mut attr_name, 0), 0);
            assert_eq!(
                core::slice::from_raw_parts(attr_name.ptr, view_len(attr_name.len)),
                b"x"
            );
            assert_eq!(owned_value(reader, 0), "1 &\r");
            assert_eq!(align_rt_xml_next(reader), 3);
            assert_eq!(owned_view(reader, align_rt_xml_text), "left&y!");
            assert_eq!(align_rt_xml_next(reader), 3);
            assert_eq!(owned_view(reader, align_rt_xml_text), "<&\n");
            assert_eq!(align_rt_xml_next(reader), 1);
            assert_eq!(borrowed_view(reader, align_rt_xml_name), "b");
            assert_eq!(align_rt_xml_next(reader), 2);
            assert_eq!(borrowed_view(reader, align_rt_xml_name), "b");
            assert_eq!(align_rt_xml_next(reader), 3);
            assert_eq!(owned_view(reader, align_rt_xml_text), "right");
            assert_eq!(align_rt_xml_next(reader), 2);
            assert_eq!(borrowed_view(reader, align_rt_xml_name), "a");
            assert_eq!(align_rt_xml_next(reader), 0);
            assert_eq!(align_rt_xml_next(reader), 0);
            align_rt_xml_free(reader);
        }
    }

    #[test]
    fn ascii_scalars_preserve_xml_character_checks() {
        for byte in 0u8..=0x7f {
            let bytes = [b'x', byte];
            assert_eq!(next_char(&bytes, 1), Some((char::from(byte), 2)));
        }
        assert_eq!(next_char(b"x", 1), None);
        for bytes in [&b"\x80"[..], b"\xc2", b"\xe0\x80\x80", b"\xf4\x90\x80\x80"] {
            assert_eq!(next_char(bytes, 0), None);
        }
        for source in ["<a>\0</a>", "<a x='\x01'/>", "<a><!--\x0b--></a>", "<a><![CDATA[\x1f]]></a>"] {
            unsafe { assert_eq!(parse(source.as_bytes()), Err(-1), "{source:?}") };
        }
    }

    /// The decoded text of a part of a document, between other bytes of every kind.
    fn normalized<const N: usize>(text: &[u8], needles: [u8; N]) -> Vec<u8> {
        for around in [&b""[..], b"\n&\r\n\t&\r\n\t&\r\n\t&\r", b"abcdefghijklmnopqr"] {
            let bytes = [around, text, around].concat();
            let span = Span { start: around.len(), end: around.len() + text.len() };
            let mut out = AlignStr { ptr: ptr::null(), len: 0 };
            assert_eq!(unsafe { publish_owned(&bytes, span, needles, &mut out) }, 0);
            let found = if out.len == 0 { &[][..] } else { unsafe { core::slice::from_raw_parts(out.ptr, view_len(out.len)) } };
            let found = found.to_vec();
            unsafe { align_rt_free(out.ptr.cast_mut()) };
            if around.len() == 18 { return found; }
            // Every room which is large enough gives the same, and a smaller one nothing.
            for room in found.len()..=text.len() {
                assert_eq!(normalize_into(&bytes, span, needles, &mut vec![MaybeUninit::uninit(); room]), Some(&found[..]));
            }
            if let Some(room) = found.len().checked_sub(1) {
                assert_eq!(normalize_into(&bytes, span, needles, &mut vec![MaybeUninit::uninit(); room]), None);
            }
        }
        unreachable!()
    }

    #[test]
    fn literal_runs_are_kept_in_every_kind_of_text() {
        for run in ["abc雪é".repeat(17), "x".repeat(16), "abcdefghijklmno".to_string(), "é".to_string(), String::new()] {
            let input = format!("{run}\t{run}\n{run}\r\n{run}&amp;&#9;&#10;&#13;{run}\r");
            assert_eq!(normalized(input.as_bytes(), IN_TEXT), format!("{run}\t{run}\n{run}\n{run}&\t\n\r{run}\n").as_bytes());
            assert_eq!(normalized(input.as_bytes(), IN_CDATA), format!("{run}\t{run}\n{run}\n{run}&amp;&#9;&#10;&#13;{run}\n").as_bytes());
            assert_eq!(normalized(input.as_bytes(), IN_VALUE), format!("{run} {run} {run} {run}&\t\n\r{run} ").as_bytes());
        }
    }

    #[test]
    fn unicode_names_and_text_are_preserved() {
        unsafe {
            let reader = parse("<要素 属性='値'>雪&amp;☃</要素>".as_bytes()).unwrap();
            assert_eq!(align_rt_xml_next(reader), 1);
            assert_eq!(borrowed_view(reader, align_rt_xml_name), "要素");
            assert_eq!(align_rt_xml_next(reader), 3);
            assert_eq!(owned_view(reader, align_rt_xml_text), "雪&☃");
            align_rt_xml_free(reader);
        }
    }

    #[test]
    fn invalid_profile_matrix_rejects_before_publication() {
        for source in [
            "",
            "text",
            "<a>",
            "<a></b>",
            "<a/><b/>",
            "<a x='1' x='2'/>",
            "<a>&custom;</a>",
            "<a>&#0;</a>",
            "<a>]]></a>",
            "<a><!-- a--b --></a>",
            "<!DOCTYPE a><a/>",
            "<?pi x?><a/>",
            "<?xml version='1.1'?><a/>",
            "<?xml encoding='UTF-8' version='1.0'?><a/>",
            "<?xml version='1.0' encoding='UTF-16'?><a/>",
            "<?xml version='1.0' standalone='maybe'?><a/>",
            "<?xml version='1.0' standalone='yes' encoding='UTF-8'?><a/>",
            "<?xml version='1.0' extra='x'?><a/>",
            "<a><?xml version='1.0'?></a>",
            "<a><!--ends-with---></a>",
            "<a x='&missing;'/>",
            "<a x='&#x110000;'/>",
            "<a\u{b}/>",
            "<?xml version='1.0' encoding='UTF-8' encoding='UTF-8'?><a/>",
            "<?xml version='1.0' standalone='yes' standalone='yes'?><a/>",
            "<![CDATA[x]]><a/>",
            "<a/><![CDATA[x]]>",
            "<a/><![CDATA[]]>",
            "<a>&#;</a>",
            "<a>&#x;</a>",
            "<a>&#4294967361;</a>",
            "<a>&#x100000041;</a>",
            "<a x='1",
            "<a x='1'",
            "<\u{b7}/>",
            "<a \u{300}='1'/>",
            "<a\u{d7}/>",
            "<a b\u{d7}='1'/>",
            "<a></a\u{d7}>",
        ] {
            unsafe { assert_eq!(parse(source.as_bytes()), Err(-1), "{source:?}") };
        }
    }

    #[test]
    fn declaration_name_reference_and_cloud_response_profiles_are_accepted() {
        for source in [
            "<?xml version = \"1.0\"?><a/>",
            "\u{feff}<?xml version='1.0' encoding='UtF-8' standalone='no'?><a/>",
            "<a\u{b7}\u{300}\u{203f} b\u{36f}='1'/>",
            "<\u{c0}\u{37f}\u{200c}\u{10000} a-b.c='&#9;&#xA;&#13;&quot;&apos;&lt;&gt;&amp;'/>",
            "<ListBucketResult xmlns='http://s3.amazonaws.com/doc/2006-03-01/'><Name>bucket</Name><KeyCount>1</KeyCount><Contents><Key>a&amp;b</Key></Contents></ListBucketResult>",
            "<EnumerationResults ServiceEndpoint='https://example.blob.core.windows.net/' ContainerName='c'><Blobs><Blob><Name>a</Name></Blob></Blobs><NextMarker /></EnumerationResults>",
        ] {
            unsafe {
                let reader = parse(source.as_bytes()).unwrap_or_else(|status| {
                    panic!("valid profile rejected with {status}: {source:?}")
                });
                align_rt_xml_free(reader);
            }
        }
    }

    #[test]
    fn parse_shape_rejection_never_takes_ownership() {
        unsafe {
            let mut sentinel = 1usize as *mut XmlReader;
            let mut byte = 0u8;
            assert_eq!(
                align_rt_xml_parse(ptr::null_mut(), -1, &mut sentinel),
                AL_INVALID
            );
            assert_eq!(sentinel.addr(), 1);
            assert_eq!(
                align_rt_xml_parse(ptr::null_mut(), 1, &mut sentinel),
                AL_INVALID
            );
            assert_eq!(sentinel.addr(), 1);
            assert_eq!(
                align_rt_xml_parse(usize::MAX as *mut u8, 2, &mut sentinel),
                AL_INVALID
            );
            assert_eq!(sentinel.addr(), 1);
            assert_eq!(align_rt_xml_parse(&mut byte, 0, &mut sentinel), AL_INVALID);
            assert_eq!(sentinel.addr(), 1);
            let alias = (&mut sentinel as *mut *mut XmlReader).cast::<u8>();
            assert_eq!(align_rt_xml_parse(alias, 1, &mut sentinel), AL_INVALID);
            assert_eq!(sentinel.addr(), 1);
            assert_eq!(
                align_rt_xml_parse(ptr::null_mut(), 0, ptr::null_mut()),
                AL_INVALID
            );
            assert_eq!(
                align_rt_xml_parse(ptr::null_mut(), 0, 1usize as *mut *mut XmlReader),
                AL_INVALID
            );
            assert_eq!(align_rt_xml_parse(ptr::null_mut(), 0, &mut sentinel), -1);
            assert!(sentinel.is_null());
        }
    }

    #[test]
    fn getter_output_phases_are_distinct() {
        unsafe {
            let reader = parse(b"<a attribute='long-enough-for-output-alias'/>").unwrap();
            let mut out = AlignStr {
                ptr: 1usize as *const u8,
                len: 7,
            };
            assert_eq!(align_rt_xml_name(reader, &mut out), AL_INVALID);
            assert!(out.ptr.is_null());
            assert_eq!(out.len, 0);

            (*reader).state.magic = 0;
            out = AlignStr {
                ptr: 2usize as *const u8,
                len: 9,
            };
            assert_eq!(align_rt_xml_name(reader, &mut out), AL_INVALID);
            assert_eq!(out.ptr.addr(), 2);
            assert_eq!(out.len, 9);
            (*reader).state.magic = XML_MAGIC;

            macro_rules! malformed_field {
                ($field:ident, $bad:expr) => {{
                    let saved = (*reader).state.$field;
                    (*reader).state.$field = $bad;
                    out = AlignStr {
                        ptr: 2usize as *const u8,
                        len: 9,
                    };
                    assert_eq!(align_rt_xml_name(reader, &mut out), AL_INVALID);
                    assert_eq!((out.ptr.addr(), out.len), (2, 9));
                    (*reader).state.$field = saved;
                }};
            }
            malformed_field!(len, 0);
            malformed_field!(cursor, (*reader).state.len + 1);
            malformed_field!(depth, 257);
            malformed_field!(attr_count, 257);
            malformed_field!(event, EVENT_CDATA + 1);

            let input = (*reader).state.input;
            let len = (*reader).state.len;
            (*reader).state.input = reader.cast::<u8>();
            (*reader).state.len = 1;
            out = AlignStr {
                ptr: 4usize as *const u8,
                len: 13,
            };
            assert_eq!(align_rt_xml_name(reader, &mut out), AL_INVALID);
            assert_eq!((out.ptr.addr(), out.len), (4, 13));
            (*reader).state.input = input;
            (*reader).state.len = len;

            let input_before = core::slice::from_raw_parts(input, len).to_vec();
            assert_eq!(
                align_rt_xml_name(reader, input.cast::<AlignStr>()),
                AL_INVALID
            );
            assert_eq!(core::slice::from_raw_parts(input, len), input_before);

            assert_eq!(align_rt_xml_next(reader), 1);
            malformed_field!(current, Span { start: 1, end: 99 });
            malformed_field!(current, Span { start: 2, end: 3 });
            malformed_field!(event, EVENT_START);

            let alias = reader.cast::<AlignStr>();
            assert_eq!(align_rt_xml_name(reader, alias), AL_INVALID);
            assert_eq!((*reader).state.magic, XML_MAGIC);

            out = AlignStr {
                ptr: 6usize as *const u8,
                len: 17,
            };
            assert_eq!(
                align_rt_xml_attribute_name(reader, &mut out, -1),
                AL_INVALID
            );
            assert!(out.ptr.is_null());
            assert_eq!(out.len, 0);
            align_rt_xml_free(reader);
        }
    }

    #[test]
    fn malformed_utf8_cursor_boundary_is_rejected_without_unchecked_decoding() {
        unsafe {
            let reader = parse("<a>雪</a>".as_bytes()).unwrap();
            assert_eq!(align_rt_xml_next(reader), 1);
            (*reader).state.cursor += 1;
            assert_eq!(align_rt_xml_next(reader), -1);
            (*reader).state.cursor -= 1;
            align_rt_xml_free(reader);
        }
    }

    /// A document whose only text and value have a reference which is none any more.
    unsafe fn parse_and_damage(length: usize) -> *mut XmlReader {
        let run = "x".repeat(length);
        unsafe {
            let reader = parse(format!("<e v='{run}&amp;'>{run}&amp;</e>").as_bytes()).unwrap();
            let bytes = core::slice::from_raw_parts_mut((*reader).state.input, (*reader).state.len);
            bytes.iter_mut().filter(|byte| **byte == b'm').for_each(|byte| *byte = b'n');
            reader
        }
    }

    #[test]
    fn a_text_which_cannot_be_decoded_any_more_is_not_published() {
        for length in [0, 300] {
            unsafe {
                let reader = parse_and_damage(length);
                for event in [1, 3] {
                    assert_eq!(align_rt_xml_next(reader), event);
                    let mut out = AlignStr { ptr: ptr::dangling(), len: 9 };
                    let status = if event == 1 { align_rt_xml_attribute_value(reader, &mut out, 0) } else { align_rt_xml_text(reader, &mut out) };
                    assert_eq!((status, out.ptr.is_null(), out.len), (AL_INVALID, true, 0), "{length} {event}");
                }
                align_rt_xml_free(reader);
            }
        }
    }

    #[test]
    fn a_change_of_any_field_of_the_state_is_rejected() {
        unsafe {
            let reader = parse(b"<a x='v'>t<b/></a>").unwrap();
            loop {
                let state = (*reader).state;
                for bit in 0..64 {
                    let flip = |value: usize| value ^ 1 << bit;
                    let mut changed = vec![
                        State { magic: state.magic ^ 1 << bit, ..state },
                        State { input: state.input.map_addr(flip), ..state },
                        State { len: flip(state.len), ..state },
                        State { cursor: flip(state.cursor), ..state },
                        State { current: Span { start: flip(state.current.start), ..state.current }, ..state },
                        State { current: Span { end: flip(state.current.end), ..state.current }, ..state },
                    ];
                    if bit < 16 {
                        changed.push(State { depth: state.depth ^ 1 << bit, ..state });
                        changed.push(State { attr_count: state.attr_count ^ 1 << bit, ..state });
                    }
                    if bit < 32 {
                        changed.push(State { event: state.event ^ 1 << bit, ..state });
                    }
                    for (index, changed) in changed.into_iter().enumerate() {
                        (*reader).state = changed;
                        let mut out = AlignStr { ptr: 2usize as *const u8, len: 9 };
                        assert_eq!(align_rt_xml_next(reader), -1, "field {index}, bit {bit}");
                        assert_eq!(align_rt_xml_attribute_count(reader), -1, "field {index}, bit {bit}");
                        for getter in [align_rt_xml_name, align_rt_xml_text] {
                            assert_eq!(getter(reader, &mut out), AL_INVALID, "field {index}, bit {bit}");
                        }
                        for getter in [align_rt_xml_attribute_name, align_rt_xml_attribute_value] {
                            assert_eq!(getter(reader, &mut out, 0), AL_INVALID, "field {index}, bit {bit}");
                        }
                        assert_eq!((out.ptr.addr(), out.len), (2, 9), "field {index}, bit {bit}");
                    }
                }
                if state.current.start != state.current.end {
                    (*reader).state = State { current: Span { start: state.current.end, end: state.current.start }, ..state };
                    assert_eq!(align_rt_xml_next(reader), -1);
                }
                (*reader).state = state;
                if align_rt_xml_next(reader) == 0 { break; }
            }
            align_rt_xml_free(reader);
        }
    }

    #[test]
    fn each_getter_has_its_events() {
        unsafe {
            let reader = parse(b"<a><b x='1'/>t<![CDATA[c]]><c y='2'></c></a>\n").unwrap();
            // The event, and whether there are a name, a text and how many attributes.
            for (event, name, text, attributes) in [
                (1, true, false, 0), (1, true, false, 1), (2, true, false, -1), (3, false, true, -1), (3, false, true, -1),
                (1, true, false, 1), (2, true, false, -1), (2, true, false, -1), (0, false, false, -1), (0, false, false, -1),
            ] {
                assert_eq!(align_rt_xml_next(reader), event);
                assert_eq!(align_rt_xml_attribute_count(reader), attributes);
                let check = |status: i32, out: AlignStr, valid: bool| {
                    assert_eq!((status, out.ptr.is_null(), out.len > 0), if valid { (0, false, true) } else { (AL_INVALID, true, false) });
                };
                let mut out = AlignStr { ptr: 2usize as *const u8, len: 9 };
                check(align_rt_xml_name(reader, &mut out), out, name);
                out = AlignStr { ptr: 2usize as *const u8, len: 9 };
                check(align_rt_xml_text(reader, &mut out), out, text);
                if text { align_rt_free(out.ptr.cast_mut()); }
                for index in [-1, 0, 1, 256, i64::MAX] {
                    out = AlignStr { ptr: 2usize as *const u8, len: 9 };
                    check(align_rt_xml_attribute_name(reader, &mut out, index), out, (0..attributes).contains(&index));
                    out = AlignStr { ptr: 2usize as *const u8, len: 9 };
                    check(align_rt_xml_attribute_value(reader, &mut out, index), out, (0..attributes).contains(&index));
                    if (0..attributes).contains(&index) { align_rt_free(out.ptr.cast_mut()); }
                }
            }
            // A state whose input is the reader itself, although its tag is right.
            let state = (*reader).state;
            seal(reader, State { input: reader.cast(), len: 1, ..state });
            assert_eq!((align_rt_xml_next(reader), align_rt_xml_attribute_count(reader)), (-1, -1));
            seal(reader, state);
            align_rt_xml_free(reader);
        }
    }

    #[test]
    fn damaged_entries_are_rejected_by_the_call_that_reads_them() {
        unsafe {
            let reader = parse(b"<ab xy='vw' zz='\"' q='1'><cd>t</cd></ab>").unwrap();
            assert_eq!(align_rt_xml_next(reader), 1);
            let original = (*reader).attrs[0].assume_init();
            let other = (*reader).attrs[1].assume_init();
            type Damage = fn(&mut AttributeSpan);
            let damages: [Damage; 5] = [
                |attr| attr.name.start += 1,
                |attr| attr.name.end -= 1,
                |attr| attr.value.start += 1,
                |attr| attr.value.end -= 1,
                |attr| attr.tag ^= 1,
            ];
            let reject = |reader: *mut XmlReader, label: &str| {
                type Getter = unsafe extern "C" fn(*const XmlReader, *mut AlignStr, i64) -> i32;
                for getter in [align_rt_xml_attribute_name as Getter, align_rt_xml_attribute_value] {
                    let mut out = AlignStr { ptr: 2usize as *const u8, len: 9 };
                    assert_eq!(getter(reader, &mut out, 0), AL_INVALID, "{label}");
                    assert_eq!((out.ptr.addr(), out.len), (2, 9), "{label}");
                }
                // The other entries stay readable.
                assert_eq!(owned_value(reader, 1), "\"", "{label}");
            };
            for (index, damage) in damages.into_iter().enumerate() {
                damage((*reader).attrs[0].assume_init_mut());
                reject(reader, &format!("damage {index}"));
                (*reader).attrs[0].write(original);
            }
            (*reader).attrs[0].write(other);
            reject(reader, "another entry of the same element");
            (*reader).attrs[0].write(original);
            assert_eq!(owned_value(reader, 0), "vw");

            assert_eq!(align_rt_xml_next(reader), 1);
            assert_eq!(align_rt_xml_next(reader), 3);
            assert_eq!(align_rt_xml_next(reader), 2);
            let open = (*reader).open_names[0].assume_init();
            for damaged in [
                OpenName { name: Span { start: open.name.start + 1, ..open.name }, ..open },
                OpenName { name: Span { end: open.name.end - 1, ..open.name }, ..open },
                OpenName { tag: open.tag ^ 1, ..open },
                (*reader).open_names[1].assume_init(),
            ] {
                (*reader).open_names[0].write(damaged);
                assert_eq!(align_rt_xml_next(reader), -1);
                (*reader).open_names[0].write(open);
            }
            assert_eq!(align_rt_xml_next(reader), 2);
            assert_eq!(align_rt_xml_next(reader), 0);
            align_rt_xml_free(reader);
        }
    }

    #[test]
    fn an_entry_of_an_earlier_element_is_not_readable() {
        unsafe {
            let reader = parse(b"<a><b x='1'/><c y='2'/></a>").unwrap();
            assert_eq!(align_rt_xml_next(reader), 1);
            assert_eq!(align_rt_xml_next(reader), 1);
            let stale = (*reader).attrs[0];
            assert_eq!(align_rt_xml_next(reader), 2);
            assert_eq!(align_rt_xml_next(reader), 1);
            (*reader).attrs[0] = stale;
            let mut out = AlignStr { ptr: 2usize as *const u8, len: 9 };
            assert_eq!(align_rt_xml_attribute_name(reader, &mut out, 0), AL_INVALID);
            assert_eq!((out.ptr.addr(), out.len), (2, 9));
            align_rt_xml_free(reader);
        }
    }

    #[test]
    fn cursor_getters_do_not_rescan_historic_names_and_owned_views_take_one_pass() {
        let root = "r".repeat(8192);
        let children = "<b/>".repeat(100);
        let source = format!("<{root} a='&amp;'>{children}&amp;</{root}>");
        unsafe {
            let reader = parse(source.as_bytes()).unwrap();
            XML_WORK.with(XmlWork::reset);
            assert_eq!(align_rt_xml_next(reader), 1);
            assert_eq!(
                XML_WORK.with(XmlWork::name_bytes),
                root.len() + 1,
                "the start event scans only its root and one attribute name"
            );

            XML_WORK.with(XmlWork::reset);
            for _ in 0..50 {
                assert_eq!(borrowed_view(reader, align_rt_xml_name), root);
                assert_eq!(align_rt_xml_attribute_count(reader), 1);
                let mut out = AlignStr {
                    ptr: ptr::null(),
                    len: 0,
                };
                assert_eq!(align_rt_xml_attribute_name(reader, &mut out, 0), 0);
            }
            assert_eq!(XML_WORK.with(XmlWork::name_bytes), 0);

            assert_eq!(owned_value(reader, 0), "&");
            assert_eq!(XML_WORK.with(XmlWork::normalize_passes), 1);

            XML_WORK.with(XmlWork::reset);
            for _ in 0..100 {
                assert_eq!(align_rt_xml_next(reader), 1);
                assert_eq!(align_rt_xml_next(reader), 2);
            }
            assert_eq!(
                XML_WORK.with(XmlWork::name_bytes),
                100,
                "only each newly encountered one-byte child name may be scanned"
            );
            assert_eq!(align_rt_xml_next(reader), 3);
            assert_eq!(owned_view(reader, align_rt_xml_text), "&");
            assert_eq!(XML_WORK.with(XmlWork::normalize_passes), 1);
            align_rt_xml_free(reader);
        }
    }

    #[test]
    fn forced_attribute_key_collision_confirms_bytes() {
        let bytes = b"a b a c";
        let name = |start: usize| Span { start, end: start + 1 };
        let mut names = AttributeNames { names: [const { MaybeUninit::uninit() }; MAX_ATTRIBUTES], len: 0, seen: 0 };
        assert!(names.insert(bytes, name(0), 7));
        assert!(names.insert(bytes, name(2), 7));
        assert!(!names.insert(bytes, name(4), 7));
        // The same bit of `seen`, but another key.
        assert!(names.insert(bytes, name(6), 8));
        assert_eq!(names.len, 3);
    }

    #[test]
    fn depth_and_attribute_limits_are_inclusive() {
        let mut depth_256 = String::new();
        for _ in 0..MAX_DEPTH {
            depth_256.push_str("<a>");
        }
        for _ in 0..MAX_DEPTH {
            depth_256.push_str("</a>");
        }
        let mut depth_257 = String::from("<a>");
        depth_257.push_str(&depth_256);
        depth_257.push_str("</a>");
        // An empty element counts too.
        let empty = |depth: usize| format!("{}<b/>{}", "<a>".repeat(depth), "</a>".repeat(depth));
        unsafe {
            for source in [&depth_256, &empty(MAX_DEPTH - 1)] {
                let reader = parse(source.as_bytes()).unwrap();
                align_rt_xml_free(reader);
            }
            for source in [&depth_257, &empty(MAX_DEPTH)] {
                assert_eq!(parse(source.as_bytes()), Err(-1));
            }
        }

        let attrs_256 = (0..MAX_ATTRIBUTES)
            .map(|i| format!(" a{i}='x'"))
            .collect::<String>();
        let valid = format!("<a{attrs_256}/>");
        let invalid = format!("<a{attrs_256} overflow='x'/>");
        unsafe {
            let reader = parse(valid.as_bytes()).unwrap();
            align_rt_xml_free(reader);
            assert_eq!(parse(invalid.as_bytes()), Err(-1));
        }
    }

    #[derive(Debug, PartialEq)]
    enum Event {
        Start(String, Vec<(String, String)>),
        End(String),
        Text(String),
    }

    /// All events of a document as the reader gives them.
    fn read(source: &str) -> Option<Vec<Event>> {
        let mut events = Vec::new();
        unsafe {
            let reader = match parse(source.as_bytes()) {
                Ok(reader) => reader,
                Err(status) => {
                    assert_eq!(status, -1, "{source:?}");
                    return None;
                }
            };
            loop {
                events.push(match align_rt_xml_next(reader) {
                    1 => {
                        let attributes = (0..align_rt_xml_attribute_count(reader)).map(|index| {
                            let mut name = AlignStr { ptr: ptr::null(), len: 0 };
                            assert_eq!(align_rt_xml_attribute_name(reader, &mut name, index), 0);
                            let name = core::slice::from_raw_parts(name.ptr, view_len(name.len));
                            (String::from_utf8(name.to_vec()).unwrap(), owned_value(reader, index))
                        });
                        Event::Start(borrowed_view(reader, align_rt_xml_name), attributes.collect())
                    }
                    2 => Event::End(borrowed_view(reader, align_rt_xml_name)),
                    3 => Event::Text(owned_view(reader, align_rt_xml_text)),
                    0 => break,
                    status => panic!("{status} for a document which was accepted: {source:?}"),
                });
            }
            assert_eq!(align_rt_xml_next(reader), 0);
            align_rt_xml_free(reader);
        }
        Some(events)
    }

    const SPACES: [char; 3] = [' ', '\t', '\n'];

    fn model_name(text: &str) -> Option<(&str, &str)> {
        let end = text.find(|ch| !name_char(ch)).unwrap_or(text.len());
        text.starts_with(name_start).then(|| text.split_at(end))
    }

    fn model_text(mut raw: &str, value: bool) -> Option<String> {
        let mut text = String::new();
        while let Some(ch) = raw.chars().next() {
            raw = &raw[ch.len_utf8()..];
            if ch != '&' {
                text.push(if value && SPACES.contains(&ch) { ' ' } else { ch });
                continue;
            }
            let (name, rest) = raw.split_once(';')?;
            raw = rest;
            text.push(match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "apos" => '\'',
                "quot" => '"',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let (radix, digits) = number.strip_prefix('x').map_or((10, number), |digits| (16, digits));
                    if !digits.chars().all(|digit| digit.is_digit(radix)) { return None; }
                    char::from_u32(u32::from_str_radix(digits, radix).ok()?).filter(|&ch| xml_char(ch))?
                }
            });
        }
        Some(text)
    }

    /// The part behind a name, an equals sign and a quoted text, and that text.
    fn model_quoted(text: &str) -> Option<(&str, &str)> {
        let text = text.trim_start_matches(SPACES).strip_prefix('=')?.trim_start_matches(SPACES);
        let quote = text.chars().next().filter(|quote| matches!(quote, '\'' | '"'))?;
        text[1..].split_once(quote)
    }

    fn model_declaration(text: &str) -> Option<&str> {
        let mut rest = text;
        for (name, values, required) in [("version", &["1.0"][..], true), ("encoding", &["utf-8"], false), ("standalone", &["yes", "no"], false)] {
            let next = rest.trim_start_matches(SPACES);
            if next.len() == rest.len() { continue; }
            let Some(next) = next.strip_prefix(name) else {
                if required { return None; }
                continue;
            };
            let (value, next) = model_quoted(next)?;
            let value = if name == "encoding" { value.to_ascii_lowercase() } else { value.to_string() };
            if !values.contains(&value.as_str()) { return None; }
            rest = next;
        }
        if rest.len() == text.len() { return None; }
        rest.trim_start_matches(SPACES).strip_prefix("?>")
    }

    /// The same by the letter of the grammar: line ends first, then one production after another.
    fn model(source: &str) -> Option<Vec<Event>> {
        let source = source.replace("\r\n", "\n").replace('\r', "\n");
        let mut rest = source.strip_prefix('\u{feff}').unwrap_or(&source);
        if !rest.chars().all(xml_char) { return None; }
        if let Some(declaration) = rest.strip_prefix("<?xml") { rest = model_declaration(declaration)?; }
        let mut events = Vec::new();
        let mut open: Vec<&str> = Vec::new();
        while !rest.is_empty() {
            if let Some(comment) = rest.strip_prefix("<!--") {
                rest = comment.split_once("--")?.1.strip_prefix('>')?;
            } else if let Some(section) = rest.strip_prefix("<![CDATA[") {
                let (text, next) = section.split_once("]]>")?;
                if open.is_empty() { return None; }
                if !text.is_empty() { events.push(Event::Text(text.to_string())); }
                rest = next;
            } else if let Some(tag) = rest.strip_prefix("</") {
                let (name, next) = tag.split_once('>')?;
                let name = name.trim_end_matches(SPACES);
                if open.pop()? != name { return None; }
                events.push(Event::End(name.to_string()));
                rest = next;
            } else if let Some(tag) = rest.strip_prefix('<') {
                let (name, mut tag) = model_name(tag)?;
                if open.is_empty() && !events.is_empty() || open.len() == MAX_DEPTH { return None; }
                let mut attributes: Vec<(String, String)> = Vec::new();
                loop {
                    let next = tag.trim_start_matches(SPACES);
                    if let Some(next) = next.strip_prefix('>') {
                        events.push(Event::Start(name.to_string(), attributes));
                        open.push(name);
                        rest = next;
                        break;
                    }
                    if let Some(next) = next.strip_prefix("/>") {
                        events.push(Event::Start(name.to_string(), attributes));
                        events.push(Event::End(name.to_string()));
                        rest = next;
                        break;
                    }
                    let (name, next_tag) = model_name(next)?;
                    let (value, next_tag) = model_quoted(next_tag)?;
                    let known = attributes.iter().any(|(other, _)| other == name);
                    if next.len() == tag.len() || known || value.contains('<') || attributes.len() == MAX_ATTRIBUTES { return None; }
                    attributes.push((name.to_string(), model_text(value, true)?));
                    tag = next_tag;
                }
            } else {
                let (text, next) = rest.split_at(rest.find('<').unwrap_or(rest.len()));
                if open.is_empty() {
                    if !text.trim_matches(SPACES).is_empty() { return None; }
                } else {
                    if text.contains("]]>") { return None; }
                    events.push(Event::Text(model_text(text, false)?));
                }
                rest = next;
            }
        }
        (open.is_empty() && !events.is_empty()).then_some(events)
    }

    #[test]
    fn documents_and_damaged_ones_are_read_as_the_grammar_says() {
        const NAMES: [&str; 8] = ["a", "b:c", "Key", "LastModified", "a-name.of_more-than:16", "\u{8981}\u{7d20}", "\u{e9}t\u{e9}", "x1"];
        const TEXTS: [&str; 24] = [
            "x", "&lt;", "&amp;", "&gt;", "&apos;", "&quot;", "&#9;", "&#13;", "&#x10FFFF;", "&#0065;", "\r", "\r\n", "\n", "\t", "]", "]]", ">", "\u{96ea}", "\u{fffd}",
            "\u{ff08}", "-", "a text of more than sixteen bytes", " ", "more than thirty-two bytes of text without anything to decode in them, and then some",
        ];
        const EDITS: [&str; 22] = ["<", ">", "&", ";", "]", "]]>", "'", "\"", "/", "!", "-", "--", "=", " ", "\u{1}", "\u{ffff}", "\u{fffe}", "#", "&#", "?", "<!--", "a"];
        let mut state = 7u32;
        let mut random = |below: usize| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            usize::try_from(state >> 16).unwrap() % below
        };
        let mut accepted = 0;
        for round in 0..30_000 {
            let mut source = String::new();
            if random(4) == 0 { source.push('\u{feff}'); }
            if random(3) == 0 {
                source += ["<?xml version='1.0'?>", "<?xml version=\"1.0\" encoding=\"UTF-8\"?>", "<?xml\tversion = '1.0' encoding='utf-8' standalone='yes' ?>", "<?xml version='1.0' standalone='no'?>"][random(4)];
            }
            let mut open = Vec::new();
            let mut parts = 1 + random(24);
            loop {
                parts = parts.saturating_sub(1);
                let space = |random: &mut dyn FnMut(usize) -> usize| ["", "", "", " ", "\r\n  "][random(5)];
                match if open.is_empty() { 4 + random(4) } else { random(11) } {
                    0..=3 => for _ in 0..=random(4) { source += TEXTS[random(TEXTS.len())]; },
                    4 => source += [" ", "\n", "\t\r\n"][random(3)],
                    5 => source += ["<!---->", "<!-- a - b -->", "<!--<a>&-->", "<!-- a comment of more than sixteen bytes - and one of more than thirty-two -->"][random(4)],
                    6 | 7 if parts > 0 => {
                        let name = NAMES[random(NAMES.len())];
                        source += "<";
                        source += name;
                        let mut names = NAMES.to_vec();
                        for _ in 0..random(5) {
                            source += [" ", "  ", "\n"][random(3)];
                            source += names.swap_remove(random(names.len()));
                            source += space(&mut random);
                            source += "=";
                            source += space(&mut random);
                            let quote = ["'", "\""][random(2)];
                            source += quote;
                            for _ in 0..random(4) { source += TEXTS[random(TEXTS.len())]; }
                            source += quote;
                        }
                        source += space(&mut random);
                        let empty = random(4) == 0;
                        source += if empty { "/>" } else { ">" };
                        if !empty { open.push(name); } else if open.is_empty() { break; }
                    }
                    8 => {
                        source += "<![CDATA[";
                        for _ in 0..random(4) { source += [TEXTS[random(TEXTS.len())], "&", "<", "]]"][random(4)]; }
                        source += "]]>";
                    }
                    _ => if let Some(name) = open.pop() {
                        source += "</";
                        source += name;
                        source += space(&mut random);
                        source += ">";
                        if open.is_empty() { break; }
                    },
                }
                if parts == 0 && open.is_empty() { break; }
            }
            source += ["", "", "\n", "<!-- end -->\r\n"][random(4)];
            for _ in 0..round % 3 {
                let places: Vec<usize> = source.char_indices().map(|(place, _)| place).chain([source.len()]).collect();
                let start = random(places.len());
                let end = (start + random(3)).min(places.len() - 1);
                source.replace_range(places[start]..places[end], [EDITS[random(EDITS.len())], ""][random(2)]);
            }
            let want = model(&source);
            accepted += usize::from(want.is_some());
            assert_eq!(read(&source), want, "{source:?}");
        }
        assert!((12_000..25_000).contains(&accepted), "{accepted}");
    }

    #[test]
    fn a_refused_character_is_found_at_every_place() {
        assert_eq!((0..=255u8).filter(|&byte| NAME_CLASSES[usize::from(byte)] == NAME_WIDE).count(), 128);
        for byte in 0..0x80u8 {
            let class = NAME_CLASSES[usize::from(byte)];
            assert_eq!((class & NAME_START != 0, class & NAME_CHAR != 0), (name_start(byte.into()), name_char(byte.into())), "{byte}");
        }
        let characters: Vec<char> = (0..0x21).chain([0x7f, 0x80, 0xfff, 0x1000, 0xd7ff, 0xe000, 0xfeff, 0xffbf]).chain(0xfff0..0x1_0001).filter_map(char::from_u32).collect();
        for length in [0, 1, 15, 31, 32, 33, 63, 64, 65, 130] {
            for place in 0..=length {
                for &ch in &characters {
                    let text = format!("{}{ch}{}", "x".repeat(place), "\u{ff08}".repeat(length - place));
                    assert_eq!(characters_allowed(text.as_bytes()), xml_char(ch), "{text:?}");
                }
            }
        }
    }

    #[test]
    fn a_name_is_one_attribute_among_many() {
        let mut state = 1u32;
        for count in [2usize, 3, 8, 40, 256] {
            for round in 0..200 {
                let mut names: Vec<String> = (0..count).map(|index| {
                    state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    // Names which have the first and the last bytes in common.
                    format!("{}{index}{}", ["a", "attribute-", "data-with-a-prefix-"][usize::try_from(state >> 16).unwrap() % 3], ["", "x", "-with-a-suffix"][round % 3])
                }).collect();
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let (place, distance) = (usize::try_from(state >> 16).unwrap() % count, 1 + round % (count - 1));
                let element = |names: &[String]| format!("<e {}/>", names.iter().map(|name| format!("{name}='1' ")).collect::<String>());
                assert_eq!(read(&element(&names)), model(&element(&names)));
                assert!(read(&element(&names)).is_some());
                names[(place + distance) % count] = names[place].clone();
                assert_eq!(read(&element(&names)), None, "{names:?}");
            }
        }
    }

    #[cfg(feature = "alloc-count")]
    #[test]
    fn allocation_ownership_is_exact_for_parse_getters_and_drop() {
        let Some(_isolated) = crate::allocation_test::enter() else { return; };
        unsafe {
            let alloc_before = super::super::align_rt_alloc_count();
            let free_before = super::super::align_rt_free_count();
            let reader = parse(b"<a empty='' full='x'>text</a>").unwrap();
            assert_eq!(super::super::align_rt_alloc_count() - alloc_before, 2);
            assert_eq!(super::super::align_rt_free_count() - free_before, 0);

            let alloc_before_borrowed = super::super::align_rt_alloc_count();
            let free_before_borrowed = super::super::align_rt_free_count();
            assert_eq!(align_rt_xml_next(reader), 1);
            assert_eq!(borrowed_view(reader, align_rt_xml_name), "a");
            assert_eq!(align_rt_xml_attribute_count(reader), 2);
            let mut attr_name = AlignStr {
                ptr: ptr::null(),
                len: 0,
            };
            assert_eq!(align_rt_xml_attribute_name(reader, &mut attr_name, 0), 0);
            assert_eq!(
                super::super::align_rt_alloc_count() - alloc_before_borrowed,
                0
            );
            assert_eq!(
                super::super::align_rt_free_count() - free_before_borrowed,
                0
            );
            let alloc_before_empty = super::super::align_rt_alloc_count();
            assert_eq!(owned_value(reader, 0), "");
            assert_eq!(super::super::align_rt_alloc_count() - alloc_before_empty, 0);

            let alloc_before_full = super::super::align_rt_alloc_count();
            let free_before_full = super::super::align_rt_free_count();
            assert_eq!(owned_value(reader, 1), "x");
            assert_eq!(super::super::align_rt_alloc_count() - alloc_before_full, 1);
            assert_eq!(super::super::align_rt_free_count() - free_before_full, 1);

            let alloc_before_repeat = super::super::align_rt_alloc_count();
            let free_before_repeat = super::super::align_rt_free_count();
            assert_eq!(owned_value(reader, 1), "x");
            assert_eq!(
                super::super::align_rt_alloc_count() - alloc_before_repeat,
                1
            );
            assert_eq!(super::super::align_rt_free_count() - free_before_repeat, 1);

            assert_eq!(align_rt_xml_next(reader), 3);
            let alloc_before_text = super::super::align_rt_alloc_count();
            let free_before_text = super::super::align_rt_free_count();
            assert_eq!(owned_view(reader, align_rt_xml_text), "text");
            assert_eq!(super::super::align_rt_alloc_count() - alloc_before_text, 1);
            assert_eq!(super::super::align_rt_free_count() - free_before_text, 1);

            let free_before_drop = super::super::align_rt_free_count();
            align_rt_xml_free(reader);
            assert_eq!(super::super::align_rt_free_count() - free_before_drop, 2);

            // A decoded text has one allocation of its own length, whatever that of its source is.
            super::super::align_rt_requested_live_reset();
            for length in [1usize, 250, 251, 252, 253, 5000] {
                let reader = parse(format!("<a>&amp;{}</a>", "x".repeat(length - 1)).as_bytes()).unwrap();
                assert_eq!((align_rt_xml_next(reader), align_rt_xml_next(reader)), (1, 3));
                let alloc_before = super::super::align_rt_alloc_count();
                let bytes_before = super::super::align_rt_requested_live_bytes();
                let mut out = AlignStr { ptr: ptr::null(), len: 0 };
                assert_eq!(align_rt_xml_text(reader, &mut out), 0);
                assert_eq!(super::super::align_rt_alloc_count() - alloc_before, 1);
                assert_eq!(super::super::align_rt_requested_live_bytes() - bytes_before, i64::try_from(length).unwrap());
                assert_eq!(out.len, i64::try_from(length).unwrap());
                align_rt_free(out.ptr.cast_mut());
                align_rt_xml_free(reader);
            }

            // One which cannot be decoded is given back.
            let reader = parse_and_damage(300);
            assert_eq!(align_rt_xml_next(reader), 1);
            let (alloc_before, free_before) = (super::super::align_rt_alloc_count(), super::super::align_rt_free_count());
            let mut out = EMPTY;
            assert_eq!(align_rt_xml_attribute_value(reader, &mut out, 0), AL_INVALID);
            assert_eq!(super::super::align_rt_alloc_count() - alloc_before, 1);
            assert_eq!(super::super::align_rt_free_count() - free_before, 1);
            align_rt_xml_free(reader);

            let alloc_before_invalid = super::super::align_rt_alloc_count();
            let free_before_invalid = super::super::align_rt_free_count();
            assert_eq!(parse(b"<a>"), Err(-1));
            assert_eq!(
                super::super::align_rt_alloc_count() - alloc_before_invalid,
                1
            );
            assert_eq!(super::super::align_rt_free_count() - free_before_invalid, 1);

            let alloc_before_empty_parse = super::super::align_rt_alloc_count();
            let free_before_empty_parse = super::super::align_rt_free_count();
            assert_eq!(parse(b""), Err(-1));
            assert_eq!(
                super::super::align_rt_alloc_count() - alloc_before_empty_parse,
                0
            );
            assert_eq!(
                super::super::align_rt_free_count() - free_before_empty_parse,
                0
            );
        }
    }
}
