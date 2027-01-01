//! Plan 417: a builder whose text begins in the bytes after its header.
use super::*;

const STORAGE: usize = 96;
const GUARD: usize = 32;
/// Storage for the texts which hold a name twice.
const WIDE: usize = 320;
const FILL: u8 = 0xa5;

/// A header, its storage and bytes after them which nothing may write.
#[repr(align(16))]
struct Block([u8; 64 + STORAGE + GUARD]);

/// The same with [`WIDE`] storage.
#[repr(align(16))]
struct Wide([u8; 64 + WIDE + GUARD]);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// A template in an arena: the finished text is a view of arena bytes.
    Arena,
    /// A template without one: the finished text is owned.
    Owned,
    /// `json.encode` without a limit.
    Json,
    /// `json.encode` which may emit this many bytes.
    Bounded(usize),
    /// A builder which is dropped before it is finished.
    Dropped,
}

/// The native storage events of this thread, which no other test moves.
fn events() -> u64 {
    #[cfg(feature = "alloc-count")]
    return RAW_STORAGE_EVENTS.with(core::cell::Cell::get);
    #[cfg(not(feature = "alloc-count"))]
    0
}

fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|at| b'a' + u8::try_from(at % 23).unwrap_or(0)).collect()
}

/// Write `len` bytes in pieces of `piece` and finish as `kind` does. The text, the allocations
/// and the bytes around the storage are what the rule table of the plan says.
fn run(kind: Kind, len: usize, piece: usize, storage: usize) {
    let case = format!("{kind:?} len {len} piece {piece} storage {storage}");
    let expected = pattern(len);
    let mut block = Block([FILL; 64 + STORAGE + GUARD]);
    let range = block.0.as_ptr_range();
    let arena = if kind == Kind::Arena { align_rt_arena_begin() } else { core::ptr::null_mut() };
    if !arena.is_null() {
        // The arena has its chunk before the text needs it.
        unsafe { align_rt_arena_alloc(arena, 1, 1) };
    }
    let out = block.0.as_mut_ptr();
    let reserved = i64::try_from(storage).unwrap_or(0);
    let b = unsafe {
        match kind {
            Kind::Arena | Kind::Owned | Kind::Dropped => align_rt_builder_init_stack(out, arena, 0, reserved),
            Kind::Json => align_rt_json_builder_init(out, 0, 0, reserved),
            Kind::Bounded(limit) => align_rt_json_builder_init(out, 1, i64::try_from(limit).unwrap_or(0), reserved),
        }
    };
    assert_eq!(b.cast::<u8>(), out, "{case}");
    let limit = if let Kind::Bounded(limit) = kind { limit } else { usize::MAX };
    let before = events();
    for part in expected.chunks(piece.max(1)) {
        unsafe { pushes_in_tests::builder_write(b, part.as_ptr(), i64::try_from(part.len()).unwrap_or(0)) };
    }
    let buf = unsafe { &(*b).buf };
    // The bytes of the storage which the builder may use.
    let room = storage.min(limit);
    // A bounded text keeps every piece which fits and none after the first which does not.
    let written = if len <= limit { len } else { expected.chunks(piece.max(1)).scan(0, |end, part| { *end += part.len(); Some(*end) }).take_while(|&end| end <= limit).last().unwrap_or(0) };
    assert_eq!((buf.len, buf.encode_failed), (written, len > limit), "{case}");
    assert!(buf.cap <= limit, "{case}: capacity {} above the limit", buf.cap);
    assert_eq!(buf.as_slice(), &expected[..written], "{case}");
    // The text stays in the storage exactly while it fits there, and costs nothing until then.
    assert_eq!(buf.borrowed, room != 0 && written <= room, "{case}");
    if buf.borrowed {
        assert_eq!(buf.ptr, unsafe { out.add(64) }, "{case}");
        assert_eq!(events(), before, "{case}: a text which fits its storage allocated");
    } else {
        assert!(buf.ptr.is_null() || !range.contains(&buf.ptr.cast_const()), "{case}");
    }
    // Nothing is written after the storage which was offered, nor after the limit within it.
    let untouched = 64 + room;
    assert!(block.0[untouched..].iter().all(|&byte| byte == FILL), "{case}: wrote after its storage");
    let borrowed = buf.borrowed;
    let before = events();
    let mut text = AlignStr { ptr: core::ptr::null(), len: -1 };
    let status = unsafe {
        match kind {
            Kind::Arena => { text = align_rt_builder_finish_stack(b); 0 }
            Kind::Owned => { text = align_rt_builder_into_string_stack(b); 0 }
            Kind::Json | Kind::Bounded(_) => align_rt_json_builder_finish(b, &mut text),
            Kind::Dropped => { align_rt_builder_free_stack(b); 0 }
        }
    };
    let finish_events = events() - before;
    match kind {
        Kind::Dropped => {
            // Storage is not freed; an allocation is, once.
            if cfg!(feature = "alloc-count") {
                assert_eq!(finish_events, u64::from(!borrowed), "{case}");
            }
        }
        _ if len > limit => {
            assert_eq!((status, text.ptr, text.len), (AL_INVALID, core::ptr::null(), 0), "{case}");
            if cfg!(feature = "alloc-count") {
                assert_eq!(finish_events, u64::from(!borrowed), "{case}");
            }
        }
        _ => {
            assert_eq!((status, text.len), (0, i64::try_from(len).unwrap_or(-1)), "{case}");
            if len == 0 {
                assert_eq!(text.ptr.is_null(), kind != Kind::Arena, "{case}");
            } else {
                // The text never lives in the storage, which ends with the frame.
                assert!(!range.contains(&text.ptr), "{case}: the text points into the storage");
                assert_eq!(unsafe { safe_slice(text.ptr, text.len) }, expected, "{case}");
            }
            if cfg!(feature = "alloc-count") {
                // An owned text is one allocation: the buffer, or a copy of exactly the text.
                let copies = u64::from(borrowed && len != 0 && kind != Kind::Arena);
                let frees = u64::from(!borrowed && (kind == Kind::Arena || len == 0));
                assert_eq!(finish_events, copies + frees, "{case}");
            }
            if kind != Kind::Arena {
                unsafe { align_rt_free(text.ptr.cast_mut()) };
            }
        }
    }
    if !arena.is_null() {
        unsafe { align_rt_arena_end(arena) };
    }
    assert!(block.0[untouched..].iter().all(|&byte| byte == FILL), "{case}: wrote after its storage");
}

#[test]
fn builder_storage_holds_text_until_outgrown() {
    let limits = [0, 1, STORAGE - 8, STORAGE, STORAGE + 8, 3 * STORAGE];
    let kinds = [Kind::Arena, Kind::Owned, Kind::Json, Kind::Dropped].into_iter().chain(limits.map(Kind::Bounded));
    for kind in kinds {
        for storage in [0, 1, 40, STORAGE] {
            for len in [0, 1, 39, 40, 41, STORAGE - 1, STORAGE, STORAGE + 1, 2 * STORAGE, 2 * STORAGE + 1, 5 * STORAGE + 7] {
                for piece in [1, 7, 40, STORAGE, len] {
                    run(kind, len, piece, storage);
                }
            }
        }
    }
}

/// Every writer of a builder keeps its bytes when the text leaves the storage in the middle of
/// what it writes.
#[test]
fn builder_storage_is_left_by_every_writer() {
    let descs = [JsonField { name_ptr: b"key".as_ptr(), name_len: 3, tag: 0x10008, offset: 0, sub: core::ptr::null(), opt_tag: -1 }];
    let value = -1_234_567_890_123_i64;
    const ESCAPED: &[u8] = "a\"\n界 tail of some length".as_bytes();
    // Long enough for the block writers of either target, with an escape in a later block.
    const LONG: &[u8] = b"0123456789abcdef0123456789abcdef0123456789\tabcdef0123456789abcdef";
    type Write = unsafe fn(*mut Builder, *const u8, *const JsonField);
    let writers: [(Write, &str); 12] = [
        (|b, _, _| unsafe { pushes_in_tests::builder_write_json_str(b, b"key".as_ptr(), 3) }, "\"key\""),
        (|b, _, _| unsafe { pushes_in_tests::builder_write_json_str(b, LONG.as_ptr(), LONG.len() as i64) }, "\"0123456789abcdef0123456789abcdef0123456789\\tabcdef0123456789abcdef\""),
        (|b, _, _| unsafe { pushes_in_tests::builder_write_f32(b, 0.1) }, "0.1"),
        (|b, _, _| unsafe { pushes_in_tests::json_builder_write_f64(b, 1.0e21) }, ""),
        (|b, _, _| unsafe { pushes_in_tests::json_builder_write_f32(b, -2.5) }, "-2.5"),
        (|b, _, _| unsafe { pushes_in_tests::builder_write_int(b, -1_234_567_890_123) }, "-1234567890123"),
        (|b, _, _| unsafe { pushes_in_tests::builder_write_uint(b, u64::MAX) }, "18446744073709551615"),
        (|b, _, _| unsafe { pushes_in_tests::builder_write_bool(b, 0) }, "false"),
        (|b, _, _| unsafe { pushes_in_tests::builder_write_char(b, u32::from('界')) }, "界"),
        (|b, _, _| unsafe { pushes_in_tests::builder_write_f64(b, -1.25e-7) }, "-0.000000125"),
        (|b, _, _| unsafe { pushes_in_tests::builder_write_json_str(b, ESCAPED.as_ptr(), ESCAPED.len() as i64) }, "\"a\\\"\\n界 tail of some length\""),
        (|b, base, descs| unsafe { align_rt_json_encode_object(b, base, descs, 1) }, "{\"key\":-1234567890123}"),
    ];
    for (write, spelled) in writers {
        // What the writer writes into a builder without storage; a spelling given here pins it.
        let mut plain = Block([FILL; 64 + STORAGE + GUARD]);
        let b = unsafe { align_rt_builder_init_stack(plain.0.as_mut_ptr(), core::ptr::null_mut(), 0, 0) };
        unsafe { write(b, (&raw const value).cast(), descs.as_ptr()) };
        let text = String::from_utf8(unsafe { (*b).buf.as_slice() }.to_vec()).expect("UTF-8");
        unsafe { align_rt_builder_free_stack(b) };
        assert!(!text.is_empty() && (spelled.is_empty() || text == spelled), "{text} is not {spelled}");
        let text = text.as_str();
        // The writer begins with from no room to all the room it needs and one byte more.
        for room in 0..=text.len() + 1 {
            let prefix = pattern(STORAGE - room.min(STORAGE));
            let mut block = Block([FILL; 64 + STORAGE + GUARD]);
            let b = unsafe { align_rt_builder_init_stack(block.0.as_mut_ptr(), core::ptr::null_mut(), 0, i64::try_from(STORAGE).unwrap_or(0)) };
            unsafe { pushes_in_tests::builder_write(b, prefix.as_ptr(), i64::try_from(prefix.len()).unwrap_or(0)) };
            unsafe { write(b, (&raw const value).cast(), descs.as_ptr()) };
            assert_eq!(unsafe { (*b).buf.borrowed }, room >= text.len(), "{text} with room for {room}");
            let owned = unsafe { align_rt_builder_into_string_stack(b) };
            assert_eq!(unsafe { safe_slice(owned.ptr, owned.len) }, [prefix.as_slice(), text.as_bytes()].concat(), "{text} with room for {room}");
            assert!(block.0[64 + STORAGE..].iter().all(|&byte| byte == FILL), "{text} with room for {room}");
            unsafe { align_rt_free(owned.ptr.cast_mut()) };
        }
    }
}

/// What is not storage is not used: no bytes, a negative count, and a count which the address
/// space cannot hold.
#[test]
fn builder_storage_admission() {
    let mut block = Block([FILL; 64 + STORAGE + GUARD]);
    let out = block.0.as_mut_ptr();
    for storage in [0, -1, i64::MIN] {
        let b = unsafe { align_rt_builder_init_stack(out, core::ptr::null_mut(), 0, storage) };
        assert!(unsafe { !(*b).buf.borrowed && (*b).buf.ptr.is_null() && (*b).buf.cap == 0 }, "{storage}");
        unsafe { align_rt_builder_free_stack(b) };
    }
    // A capacity which the storage cannot hold is allocated as before.
    for (capacity, borrowed) in [(0, true), (1, true), (96, true), (97, false), (4096, false)] {
        let b = unsafe { align_rt_builder_init_stack(out, core::ptr::null_mut(), capacity, 96) };
        let buf = unsafe { &(*b).buf };
        assert_eq!((buf.borrowed, buf.cap), (borrowed, if borrowed { 96 } else { usize::try_from(capacity).unwrap_or(0) }), "{capacity}");
        unsafe { align_rt_builder_free_stack(b) };
    }
    block.0.fill(FILL);
    for storage in [-1, i64::MIN, i64::MAX] {
        for mode in [0, 1] {
            assert!(unsafe { align_rt_json_builder_init(out, mode, 0, storage) }.is_null(), "{mode} {storage}");
        }
    }
    // A refused JSON builder leaves the bytes as they were.
    for (pointer, mode, max_bytes) in [(core::ptr::null_mut(), 0, 0), (unsafe { out.add(8) }, 0, 0), (out, 2, 0), (out, 0, 1)] {
        assert!(unsafe { align_rt_json_builder_init(pointer, mode, max_bytes, 96) }.is_null());
    }
    assert!(block.0.iter().all(|&byte| byte == FILL));
    // A negative limit fails at once and takes no storage.
    let b = unsafe { align_rt_json_builder_init(out, 1, -1, 96) };
    assert!(unsafe { (*b).buf.encode_failed && !(*b).buf.borrowed && (*b).buf.cap == 0 });
    let mut text = AlignStr { ptr: out, len: 7 };
    assert_eq!(unsafe { align_rt_json_builder_finish(b, &mut text) }, AL_INVALID);
    assert_eq!((text.ptr, text.len), (core::ptr::null(), 0));
}

/// Clearing an output which lies in the header or in the text would destroy what it is to
/// describe: such a finish is refused, changes nothing and may be tried again.
#[test]
fn builder_storage_refuses_an_output_inside_it() {
    for len in [0, 5, STORAGE] {
        let mut block = Block([FILL; 64 + STORAGE + GUARD]);
        let out = block.0.as_mut_ptr();
        let expected = pattern(len);
        let b = unsafe { align_rt_json_builder_init(out, 0, 0, i64::try_from(STORAGE).unwrap_or(0)) };
        unsafe { pushes_in_tests::builder_write(b, expected.as_ptr(), i64::try_from(len).unwrap_or(0)) };
        let before = block.0;
        for at in [0, 48, 56, 64, 72, 64 + STORAGE - 16, 64 + STORAGE - 8] {
            assert_eq!(unsafe { align_rt_json_builder_finish(b, out.add(at).cast()) }, AL_INVALID, "{len} at {at}");
            assert!(block.0 == before, "{len} at {at}");
        }
        let mut text = AlignStr { ptr: out, len: -1 };
        assert_eq!(unsafe { align_rt_json_builder_finish(b, &mut text) }, 0);
        assert_eq!(text.len, i64::try_from(len).unwrap_or(-1));
        assert_eq!(unsafe { safe_slice(text.ptr, text.len) }, expected);
        unsafe { align_rt_free(text.ptr.cast_mut()) };
    }
}

/// An owned text which never left the storage is an allocation of exactly its bytes. One which
/// did is the buffer it moved to. Either is the only allocation that is live.
#[cfg(feature = "alloc-count")]
#[test]
fn builder_storage_owned_text_is_exact() {
    let Some(_isolated) = crate::allocation_test::enter() else { return };
    align_rt_requested_live_reset();
    for len in [1, 5, STORAGE - 1, STORAGE, STORAGE + 1, 3 * STORAGE, 9 * STORAGE + 5] {
        for json in [false, true] {
            let mut block = Block([FILL; 64 + STORAGE + GUARD]);
            let (out, storage) = (block.0.as_mut_ptr(), i64::try_from(STORAGE).unwrap_or(0));
            let text = pattern(len);
            let mut owned = AlignStr { ptr: core::ptr::null(), len: 0 };
            let expected;
            unsafe {
                let b = if json { align_rt_json_builder_init(out, 0, 0, storage) } else { align_rt_builder_init_stack(out, core::ptr::null_mut(), 0, storage) };
                // Pieces, so that a longer text grows more than once.
                for piece in text.chunks(STORAGE) {
                    pushes_in_tests::builder_write(b, piece.as_ptr(), i64::try_from(piece.len()).unwrap_or(0));
                }
                let live = if len <= STORAGE { 0 } else { (*b).buf.cap };
                assert_eq!(align_rt_requested_live_bytes(), i64::try_from(live).unwrap_or(-1), "{len} {json}");
                expected = if len <= STORAGE { len } else { live };
                if json { assert_eq!(align_rt_json_builder_finish(b, &mut owned), 0) } else { owned = align_rt_builder_into_string_stack(b) }
            }
            assert_eq!(align_rt_requested_live_bytes(), i64::try_from(expected).unwrap_or(-1), "{len} {json}");
            unsafe { align_rt_free(owned.ptr.cast_mut()) };
            assert_eq!(align_rt_requested_live_bytes(), 0, "{len} {json}");
        }
    }
}

/// Plan 418: an integer is spelled as the standard formatter spells it whether it is written as
/// whole words, which needs room for a sign and sixteen digits, or digit by digit, and neither
/// way writes after the room it was given.
#[test]
fn builder_decimal_words_match_format_in_any_room() {
    let mut dense: Vec<i128> = (-100_000..=100_000).collect();
    let mut edges: Vec<i128> = vec![i128::from(i64::MIN), i128::from(i64::MAX), i128::from(u64::MAX), 1 << 63];
    for width in 1..=19 {
        let power = 10_i128.pow(width);
        for value in [power - 1, power, power + 1] {
            edges.extend([value, -value]);
        }
    }
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    for _ in 0..4096 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        // One to twenty digits, each count about as often as another.
        let value = i128::from(seed.rotate_left(29)) % 10_i128.pow(1 + u32::try_from(seed % 20).unwrap_or(0));
        edges.extend([value, -value]);
    }
    edges.retain(|&value| value >= i128::from(i64::MIN) && value <= i128::from(u64::MAX));
    dense.retain(|value| !edges.contains(value));
    let cases = dense.iter().map(|&value| (value, &[17, 40][..])).chain(edges.iter().map(|&value| (value, &[0, 1, 2, 5, 15, 16, 17, 18, 21, 40][..])));
    for (value, rooms) in cases {
        let expected = format!("ab:{value},");
        for &room in rooms {
            let mut block = Block([FILL; 64 + STORAGE + GUARD]);
            let storage = 3 + room;
            let b = unsafe { align_rt_builder_init_stack(block.0.as_mut_ptr(), core::ptr::null_mut(), 0, i64::try_from(storage).unwrap_or(0)) };
            unsafe {
                pushes_in_tests::builder_write(b, b"ab:".as_ptr(), 3);
                match (i64::try_from(value), u64::try_from(value)) {
                    (Ok(signed), _) => pushes_in_tests::builder_write_int(b, signed),
                    (_, Ok(unsigned)) => pushes_in_tests::builder_write_uint(b, unsigned),
                    _ => unreachable!("{value}"),
                }
                // The number stays in the storage exactly when it fits there.
                assert_eq!((*b).buf.borrowed, expected.len() - 1 <= storage, "{value} in {room}");
                assert!(block.0[64 + storage..].iter().all(|&byte| byte == FILL), "{value} in {room}: wrote after its room");
                pushes_in_tests::builder_write(b, b",".as_ptr(), 1);
                assert_eq!((*b).buf.as_slice(), expected.as_bytes(), "{value} in {room}");
                align_rt_builder_free_stack(b);
            }
        }
    }
}

/// Plan 418: a number after a piece which passed the limit is not written, though there is room
/// for it both in the storage and under the limit.
#[test]
fn builder_decimal_after_a_failure_writes_nothing() {
    let text = [b'x'; 40];
    for value in [0, 7, -12_345, 123_456_789_012] {
        let mut block = Block([FILL; 64 + STORAGE + GUARD]);
        let b = unsafe { align_rt_json_builder_init(block.0.as_mut_ptr(), 1, 40, i64::try_from(STORAGE).unwrap_or(0)) };
        unsafe {
            pushes_in_tests::builder_write(b, text.as_ptr(), 10);
            pushes_in_tests::builder_write(b, text.as_ptr(), 35);
            pushes_in_tests::builder_write_int(b, value);
            pushes_in_tests::builder_write(b, text.as_ptr(), 1);
            assert!((*b).buf.encode_failed && (*b).buf.cap - (*b).buf.len == 30, "{value}");
            assert_eq!((*b).buf.as_slice(), &text[..10], "{value}");
            assert!(block.0[64 + 10..].iter().all(|&byte| byte == FILL), "{value}: wrote after the failure");
            align_rt_builder_free_stack(b);
        }
    }
}

/// Plan 421: a piece of every length around the classes of the short copy arrives whole, after
/// every small offset, alone and between others, and nothing is written after it.
#[test]
fn builder_copies_a_piece_of_every_length() {
    let text: Vec<u8> = (0..200_u8).map(|i| b'0' + i % 75).collect();
    for len in (0..=140).chain([199, 200]) {
        let piece = &text[..len];
        for before in 0..=9 {
            for other in [0, 1, 2, 3, 5, 9, 17, 33, 65] {
                let written = before + 2 * other + len;
                let mut block = Box::new(Block([FILL; 64 + STORAGE + GUARD]));
                let storage = written.min(STORAGE);
                let b = unsafe { align_rt_builder_init_stack(block.0.as_mut_ptr(), core::ptr::null_mut(), 0, i64::try_from(storage).unwrap_or(0)) };
                let size = |n: usize| i64::try_from(n).unwrap_or(0);
                unsafe {
                    pushes_in_tests::builder_write(b, text.as_ptr(), size(before));
                    pushes_in_tests::builder_write(b, text.as_ptr(), size(other));
                    pushes_in_tests::builder_write(b, piece.as_ptr(), size(len));
                    pushes_in_tests::builder_write(b, text[7..].as_ptr(), size(other));
                    pushes_in_tests::builder_write(b, piece.as_ptr(), 0);
                    let expected = [&text[..before], &text[..other], piece, &text[7..7 + other]].concat();
                    assert_eq!((*b).buf.as_slice(), expected, "{before} {other} {len}");
                    assert!(block.0[64 + storage..].iter().all(|&byte| byte == FILL), "{before} {other} {len}: wrote after its room");
                    align_rt_builder_free_stack(b);
                }
            }
        }
    }
}

/// Plan 422: a string without a byte to escape and the name of a field are written with what is
/// around them in one step, which begins and ends inside the room they need.
#[test]
fn builder_frames_text_of_every_length() {
    let text: Vec<u8> = (0..150_u8).map(|i| b'A' + i % 26).collect();
    let size = |n: usize| i64::try_from(n).unwrap_or(0);
    let value = [7_i64, -8];
    for len in 0..=140 {
        let text = &text[..len];
        let string = [b"\"", text, b"\""].concat();
        let name = std::str::from_utf8(text).unwrap_or_default();
        let object = format!("{{\"{name}\":7,\"{name}\":-8}}").into_bytes();
        let field = |offset| JsonField { name_ptr: text.as_ptr(), name_len: size(len), tag: 8 | 1 << 16, offset, sub: core::ptr::null(), opt_tag: -1 };
        let fields = [field(0), field(8)];
        for (expected, write) in [
            (&string, Box::new(|b| unsafe { pushes_in_tests::builder_write_json_str(b, text.as_ptr(), size(len)) }) as Box<dyn Fn(*mut Builder)>),
            (&object, Box::new(|b| unsafe { align_rt_json_encode_object(b, value.as_ptr().cast(), fields.as_ptr(), 2) })),
        ] {
            for less in 0..=3 {
                let storage = expected.len().saturating_sub(less);
                let mut block = Box::new(Wide([FILL; 64 + WIDE + GUARD]));
                let b = unsafe { align_rt_builder_init_stack(block.0.as_mut_ptr(), core::ptr::null_mut(), 0, size(storage)) };
                write(b);
                assert_eq!(unsafe { (*b).buf.as_slice() }, expected, "{len} less {less}");
                assert_eq!(unsafe { (*b).buf.borrowed }, storage == expected.len(), "{len} less {less}");
                assert!(block.0[64 + storage..].iter().all(|&byte| byte == FILL), "{len} less {less}: wrote after its room");
                unsafe { align_rt_builder_free_stack(b) };
            }
            // Under a limit the last byte short of the text is a failure, and what is there stays.
            // Any shorter limit ends a short text at each of its places, between two frames too.
            let shortest = if len <= 20 { 0 } else { expected.len() - 1 };
            for limit in shortest..=expected.len() {
                let mut block = Box::new(Wide([FILL; 64 + WIDE + GUARD]));
                let b = unsafe { align_rt_json_builder_init(block.0.as_mut_ptr(), 1, size(limit), size(WIDE)) };
                write(b);
                let written = unsafe { (*b).buf.as_slice().to_vec() };
                assert_eq!(unsafe { (*b).buf.failed_limit() }, limit < expected.len(), "{len} under {limit}");
                assert!(expected.starts_with(&written) && (limit < expected.len()) == (written.len() < expected.len()), "{len} under {limit}");
                assert!(block.0[64 + limit..].iter().all(|&byte| byte == FILL), "{len} under {limit}: wrote after its limit");
                unsafe { align_rt_builder_free_stack(b) };
            }
        }
    }
}

/// Plan 422: the brace of an object comes with its first written field, or alone.
#[test]
fn json_object_opens_with_the_first_field_it_writes() {
    let field = |name: &'static [u8], opt_tag, offset| JsonField {
        name_ptr: name.as_ptr(),
        name_len: i64::try_from(name.len()).unwrap_or(0),
        tag: 8 | 1 << 16,
        offset,
        sub: core::ptr::null(),
        opt_tag,
    };
    let fields = [field(b"a", 0, 8), field(b"b", 16, 24), field(b"c", -1, 32)];
    for (count, present, expected) in [
        (0, [1, 1], "{}"),
        (1, [0, 1], "{}"),
        (1, [1, 0], "{\"a\":5}"),
        (2, [0, 0], "{}"),
        (2, [0, 1], "{\"b\":-6}"),
        (3, [0, 0], "{\"c\":7}"),
        (3, [1, 0], "{\"a\":5,\"c\":7}"),
        (3, [1, 1], "{\"a\":5,\"b\":-6,\"c\":7}"),
    ] {
        let row = [present[0], 5_i64, present[1], -6, 7];
        let mut b = builder_value(core::ptr::null_mut(), 0);
        unsafe { align_rt_json_encode_object(&mut b, row.as_ptr().cast(), fields.as_ptr(), count) };
        assert_eq!(b.buf.as_slice(), expected.as_bytes(), "{count} {present:?}");
    }
}

/// Plan 423: an integer field is read with exactly its width, beside bytes which are not zero.
#[test]
fn json_integer_fields_are_read_at_their_width() {
    for (width, values) in [
        (1_usize, [0_u64, 1, 0x7f, 0x80, 0xff]),
        (2, [0, 0x0102, 0x7fff, 0x8000, 0xffff]),
        (4, [0, 0x0102_0304, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff]),
        (8, [0, 0x0102_0304_0506_0708, 0x7fff_ffff_ffff_ffff, 0x8000_0000_0000_0000, u64::MAX]),
    ] {
        for value in values {
            for signed in [false, true] {
                // The field lies between bytes with every bit set, and with none.
                for around in [0xff_u8, 0] {
                    let mut row = [around; 24];
                    row[8..8 + width].copy_from_slice(&value.to_le_bytes()[..width]);
                    let shift = 64 - 8 * u32::try_from(width).unwrap_or(0);
                    let expected = if signed {
                        ((value << shift).cast_signed() >> shift).to_string()
                    } else {
                        value.to_string()
                    };
                    let field = JsonField {
                        name_ptr: b"n".as_ptr(),
                        name_len: 1,
                        tag: i32::try_from(width).unwrap_or(0) | i32::from(signed) << 16,
                        offset: 8,
                        sub: core::ptr::null(),
                        opt_tag: -1,
                    };
                    let mut b = builder_value(core::ptr::null_mut(), 0);
                    unsafe { align_rt_json_encode_object(&mut b, row.as_ptr(), &field, 1) };
                    assert_eq!(b.buf.as_slice(), format!("{{\"n\":{expected}}}").as_bytes(), "{width} {signed} {around}");
                    // The same as an element of an array of that width.
                    let mut b = builder_value(core::ptr::null_mut(), 0);
                    unsafe { align_rt_json_encode_scalar_array(&mut b, row[8..].as_ptr(), 1, field.tag) };
                    assert_eq!(b.buf.as_slice(), format!("[{expected}]").as_bytes(), "{width} {signed} {around}");
                }
            }
        }
    }
}

/// Plan 425: a float is written with room after it where the builder has that room, and as
/// exactly its text where it has not. Nothing is written after the storage or the limit.
#[test]
fn builder_writes_a_float_in_any_room() {
    let size = |n: usize| i64::try_from(n).unwrap_or(0);
    let canonical = |mut text: String| {
        if !text.contains(['.', 'n', 'N']) {
            text.push_str(".0");
        }
        text.into_bytes()
    };
    let doubles = [
        0.0, -0.0, 1.0, -7.0, 0.5, -123.456, 1.0 / 3.0, 0.1 + 0.2, 100.0 / 3.0, 1e-7, -1.5e-10, 2.5e-17, 9_007_199_254_740_993.0,
        1.234_567_890_123_456_7e17, 1e22, 1.7e25, f64::MAX, f64::MIN_POSITIVE, 5e-324, f64::INFINITY, f64::NEG_INFINITY, f64::NAN,
    ];
    let singles = [0.1_f32, -16_777_217.0, 3.402_823_5e38, 1e-45, 1.175_494_4e-38, 0.333_333_34, 7.5];
    /// Storage for the longest text after a first byte, its room and two bytes more.
    const LONG: usize = 1 + FLOAT_TEXT_LONGEST + FLOAT_TEXT_ROOM + 2;
    #[repr(align(16))]
    struct Long([u8; 64 + LONG + GUARD]);
    type Write = Box<dyn Fn(*mut Builder)>;
    let cases = doubles
        .iter()
        .map(|&value| (canonical(value.to_string()), Box::new(move |b| unsafe { pushes_in_tests::builder_write_f64(b, value) }) as Write))
        .chain(singles.iter().map(|&value| (canonical(value.to_string()), Box::new(move |b| unsafe { pushes_in_tests::builder_write_f32(b, value) }) as Write)));
    for (expected, write) in cases {
        let name = String::from_utf8_lossy(&expected).into_owned();
        // After a first byte, so that the text does not begin the storage.
        let whole = [b"<".as_slice(), &expected].concat();
        assert!(whole.len() + FLOAT_TEXT_ROOM + 2 <= LONG, "{name}");
        for storage in (0..=whole.len() + FLOAT_TEXT_ROOM + 2).rev() {
            let mut block = Box::new(Long([FILL; 64 + LONG + GUARD]));
            let b = unsafe { align_rt_builder_init_stack(block.0.as_mut_ptr(), core::ptr::null_mut(), 0, size(storage)) };
            unsafe { pushes_in_tests::builder_write_char(b, u32::from(b'<')) };
            write(b);
            assert_eq!(unsafe { (*b).buf.as_slice() }, whole, "{name} in {storage}");
            assert_eq!(unsafe { (*b).buf.borrowed }, storage >= whole.len(), "{name} in {storage}");
            assert!(block.0[64 + storage..].iter().all(|&byte| byte == FILL), "{name} in {storage}: wrote after its room");
            unsafe { align_rt_builder_free_stack(b) };
        }
        // Under a limit the text fits or nothing of it is kept, and the failure stays.
        for limit in [whole.len() + FLOAT_TEXT_ROOM, whole.len() + 1, whole.len(), whole.len() - 1, 1] {
            let mut block = Box::new(Long([FILL; 64 + LONG + GUARD]));
            let b = unsafe { align_rt_json_builder_init(block.0.as_mut_ptr(), 1, size(limit), size(LONG)) };
            unsafe { pushes_in_tests::builder_write_char(b, u32::from(b'<')) };
            write(b);
            let fits = limit >= whole.len();
            assert_eq!(unsafe { (*b).buf.failed_limit() }, !fits, "{name} under {limit}");
            assert_eq!(unsafe { (*b).buf.as_slice() }, if fits { &whole[..] } else { &whole[..1] }, "{name} under {limit}");
            assert!(block.0[64 + limit..].iter().all(|&byte| byte == FILL), "{name} under {limit}: wrote after its limit");
            // A second one ends at the limit, short of it by less than the room, or fails.
            write(b);
            let twice = [&whole[..], &expected].concat();
            let both = limit >= twice.len();
            assert_eq!(unsafe { (*b).buf.failed_limit() }, !both, "{name} under {limit}: twice");
            assert_eq!(
                unsafe { (*b).buf.as_slice() },
                if both { &twice[..] } else if fits { &whole[..] } else { &whole[..1] },
                "{name} under {limit}: twice"
            );
            assert!(block.0[64 + limit..].iter().all(|&byte| byte == FILL), "{name} under {limit}: twice wrote after its limit");
            unsafe { align_rt_builder_free_stack(b) };
        }
    }
}

/// An array of scalars as bytes, and how one of its elements is appended alone.
struct Scalars {
    name: String,
    tag: i32,
    width: usize,
    bytes: Vec<u8>,
    single: Box<dyn Fn(&mut BuilderBuf, &[u8])>,
    /// The text of an element, where it has one.
    text: Box<dyn Fn(&[u8]) -> Option<String>>,
    /// What the elements point to, which lives as long as they do.
    _keep: Vec<Vec<u8>>,
    /// For the strings: whether an element after the first is of those which are written in
    /// place where they fit.
    in_place: Option<Box<dyn Fn(&[u8]) -> bool>>,
}

/// The arrays of plans 427 and 430: every width of integer, the truth values, the floats and
/// the strings.
fn scalar_arrays() -> Vec<Scalars> {
    fn wide<const N: usize>(element: &[u8]) -> [u8; N] {
        element.try_into().unwrap_or([0; N])
    }
    let mut arrays = Vec::new();
    let numbers = [
        0, 1, 9, 10, 99, 100, 0x7f, 0x80, 255, 256, 999, 1_000, 9_999, 10_000, 0x7fff, 0x8000, 65_535, 99_999, 12_345_678, 99_999_999,
        100_000_000, 0x7fff_ffff, 0x8000_0000, u64::from(u32::MAX), 123_456_789_012, 9_999_999_999_999_999, 10_000_000_000_000_000,
        (1 << 63) - 1, 1 << 63, u64::MAX - 9, u64::MAX, 0xffff_ffff_ffff_ff85, 42,
        // Sixteen digits after a sign, the longest number which is written in place.
        0u64.wrapping_sub(9_999_999_999_999_999), 0u64.wrapping_sub(1_000_000_000_000_000), 7,
    ];
    for width in [1, 2, 4, 8] {
        for signed in [false, true] {
            let text = move |element: &[u8]| {
                Some(match (width, signed) {
                    (1, false) => u8::from_le_bytes(wide(element)).to_string(),
                    (1, true) => i8::from_le_bytes(wide(element)).to_string(),
                    (2, false) => u16::from_le_bytes(wide(element)).to_string(),
                    (2, true) => i16::from_le_bytes(wide(element)).to_string(),
                    (4, false) => u32::from_le_bytes(wide(element)).to_string(),
                    (4, true) => i32::from_le_bytes(wide(element)).to_string(),
                    (8, false) => u64::from_le_bytes(wide(element)).to_string(),
                    _ => i64::from_le_bytes(wide(element)).to_string(),
                })
            };
            arrays.push(Scalars {
                name: format!("{}{}", if signed { 'i' } else { 'u' }, 8 * width),
                tag: i32::try_from(width).unwrap_or(0) | i32::from(signed) << 16,
                width,
                bytes: numbers.iter().flat_map(|number| number.to_le_bytes()[..width].to_vec()).collect(),
                single: Box::new(move |buf, element| {
                    let mut all = [0; 8];
                    all[..width].copy_from_slice(element);
                    let raw = u64::from_le_bytes(all);
                    let shift = 64 - 8 * u32::try_from(width).unwrap_or(0);
                    if signed { builder_push_i64(buf, (raw << shift).cast_signed() >> shift) } else { builder_push_u64(buf, raw) }
                }),
                text: Box::new(text),
                _keep: Vec::new(),
                in_place: None,
            });
        }
    }
    arrays.push(Scalars {
        name: "bool".into(),
        tag: 1 << 8 | 1,
        width: 1,
        bytes: vec![1, 0, 0, 1, 1, 1, 0, 2, 0xff, 0, 0, 1, 0],
        single: Box::new(|buf, element| buf.extend_from_slice(if element[0] != 0 { b"true" } else { b"false" })),
        text: Box::new(|element| Some(if element[0] != 0 { "true" } else { "false" }.into())),
        _keep: Vec::new(),
        in_place: None,
    });
    let canonical = |text: String| if text.contains(['.', 'n', 'N']) { Some(text) } else { Some(text + ".0") };
    let doubles = [
        0.0, -0.0, 1.0, -7.0, 0.5, -123.456, 1.0 / 3.0, 0.1 + 0.2, 100.0 / 3.0, 1e-7, -1.5e-10, 2.5e-17, 9_007_199_254_740_993.0, 123_456.0,
        1.234_567_890_123_456_7e17, 1e22, 1.7e25, f64::MAX, 4e15, f64::MIN_POSITIVE, 2.0, 5e-324, 12.25, -1e300, 3.5,
    ];
    let singles = [0.1_f32, -16_777_217.0, 3.402_823_5e38, 0.0, 1e-45, 1.175_494_4e-38, 0.333_333_34, 7.5, -2.0, 1e10, 65_536.0];
    let double = |name: &str, values: &[f64]| Scalars {
        name: name.into(),
        tag: 2 << 8 | 8,
        width: 8,
        bytes: values.iter().flat_map(|value| value.to_le_bytes()).collect(),
        single: Box::new(|buf, element| json_push_f64(buf, f64::from_le_bytes(wide(element)))),
        text: Box::new(move |element| Some(f64::from_le_bytes(wide(element))).filter(|value| value.is_finite()).and_then(|value| canonical(value.to_string()))),
        _keep: Vec::new(),
        in_place: None,
    };
    let single = |name: &str, values: &[f32]| Scalars {
        name: name.into(),
        tag: 2 << 8 | 4,
        width: 4,
        bytes: values.iter().flat_map(|value| value.to_le_bytes()).collect(),
        single: Box::new(|buf, element| json_push_f32(buf, f32::from_le_bytes(wide(element)))),
        text: Box::new(move |element| Some(f32::from_le_bytes(wide(element))).filter(|value| value.is_finite()).and_then(|value| canonical(value.to_string()))),
        _keep: Vec::new(),
        in_place: None,
    };
    arrays.push(double("f64", &doubles));
    arrays.push(single("f32", &singles));
    // A value which is no JSON number fails the text where it stands.
    arrays.push(double("f64 with a NaN", &[1.5, 2.0, f64::NAN, 3.0]));
    arrays.push(double("f64 with an infinity", &[f64::INFINITY, 3.0]));
    arrays.push(double("f64 before an infinity", &[0.25, f64::NEG_INFINITY]));
    arrays.push(single("f32 with a NaN", &[1.5, 2.0, 0.1, f32::NAN, 3.0]));
    arrays.push(single("f32 with an infinity", &[1.5, f32::NEG_INFINITY]));
    // Strings, each a pointer and a length, with their JSON text: none, short ones, whole
    // blocks, and bytes to escape at the beginning, in a later block and at the end.
    const TEXTS: [(&str, &str); 20] = [
        ("\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"", r#""\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"""#),
        ("tab\tand\u{1b}escape in one block", r#""tab\tand\u001bescape in one block""#),
        ("\n", r#""\n""#),
        ("{\"name\":\"value\",\"list\":[1,2,3],\"text\":\"a\\nb\"}", r#""{\"name\":\"value\",\"list\":[1,2,3],\"text\":\"a\\nb\"}""#),
        ("\u{0}\u{1f}\u{7f}", "\"\\u0000\\u001f\u{7f}\""),
        ("sixteen bytes \"\n", r#""sixteen bytes \"\n""#),
        ("alpha", r#""alpha""#),
        ("", r#""""#),
        ("a \"quoted\" word", r#""a \"quoted\" word""#),
        ("x", r#""x""#),
        ("a line\nand another", r#""a line\nand another""#),
        ("exactly sixteen!", r#""exactly sixteen!""#),
        ("back\\slash", r#""back\\slash""#),
        ("a longer string of text, which is more than two blocks long", r#""a longer string of text, which is more than two blocks long""#),
        ("\u{1}", r#""\u0001""#),
        ("seventeen bytes!!", r#""seventeen bytes!!""#),
        ("a quote at the end of a text of more than a block \"", r#""a quote at the end of a text of more than a block \"""#),
        ("\ta tab first", r#""\ta tab first""#),
        ("\u{65e5}\u{672c}\u{8a9e}", "\"\u{65e5}\u{672c}\u{8a9e}\""),
        ("last", r#""last""#),
    ];
    // AArch64 and x86-64 write every string in place; the other targets a short one in which the look
    // before the copy finds no byte to escape.
    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
    let clean = |_: &[u8]| true;
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    let clean = json_copied_in_place;
    for (name, kind) in [("str", 3), ("string", 8)] {
        let keep: Vec<Vec<u8>> = TEXTS.iter().map(|(text, _)| text.as_bytes().to_vec()).collect();
        let pair = |element: &[u8]| {
            let [ptr, len]: [[u8; 8]; 2] = [wide(&element[..8]), wide(&element[8..])];
            unsafe { safe_slice(core::ptr::with_exposed_provenance(usize::from_le_bytes(ptr)), i64::from_le_bytes(len)) }
        };
        arrays.push(Scalars {
            name: name.into(),
            tag: kind << 8 | 16,
            width: 16,
            bytes: keep.iter().flat_map(|text| [text.as_ptr().expose_provenance().to_le_bytes(), text.len().to_le_bytes()].concat()).collect(),
            single: Box::new(move |buf, element| write_json_string(buf, pair(element))),
            text: Box::new(move |element| TEXTS.iter().find(|(text, _)| text.as_bytes() == pair(element)).map(|(_, json)| (*json).to_string())),
            _keep: keep,
            in_place: Some(Box::new(move |element| clean(pair(element)))),
        });
    }
    arrays
}

/// Plans 427 and 430: an array of numbers, of truth values or of strings is the text and the
/// state which a loop over single values leaves, in any storage and under any limit: the same
/// bytes, the same failure and as many elements read. Nothing is written after the storage or
/// the limit.
#[test]
fn json_scalar_array_is_a_loop_over_single_values() {
    /// Storage for the longest array here, which holds the longest texts of a float.
    const LONG: usize = 4096;
    #[repr(align(16))]
    struct Long([u8; 64 + LONG + GUARD]);
    let size = |n: usize| i64::try_from(n).unwrap_or(0);
    // `[`, each element after its comma unless the text has failed, and `]`: the loop which
    // an array had before it wrote its elements itself. It answers how many it read.
    let one_at_a_time = |buf: &mut BuilderBuf, array: &Scalars, count: usize| {
        let mut reads = 0;
        if buf.failed_limit() {
            return reads;
        }
        buf.push(b'[');
        for (index, element) in array.bytes.chunks_exact(array.width).take(count).enumerate() {
            if buf.failed_limit() {
                break;
            }
            if index > 0 {
                buf.push(b',');
            }
            if buf.failed_limit() {
                break;
            }
            reads += 1;
            (array.single)(buf, element);
        }
        if !buf.failed_limit() {
            buf.push(b']');
        }
        reads
    };
    let encode = |b: *mut Builder, array: &Scalars, count: usize| {
        JSON_LIST_SINGLES.with(|singles| singles.set(0));
        JSON_ENCODER_VALUE_READS.with(|reads| reads.set(0));
        unsafe { align_rt_json_encode_scalar_array(b, array.bytes.as_ptr(), size(count), array.tag) };
        JSON_ENCODER_VALUE_READS.with(core::cell::Cell::get)
    };
    let mut block = Box::new(Long([FILL; 64 + LONG + GUARD]));
    let mut other = Box::new(Long([FILL; 64 + LONG + GUARD]));
    for array in scalar_arrays() {
        let name = &array.name;
        let elements = array.bytes.len() / array.width;
        // No count is more than the array holds.
        let mut counts = [0, 1, 2, 3, 5, elements].map(|count| count.min(elements)).to_vec();
        counts.dedup();
        for count in counts {
            // The text is that of the standard formatter, as far as every element has one.
            let texts: Option<Vec<String>> = array.bytes.chunks_exact(array.width).take(count).map(&array.text).collect();
            let mut b = builder_value(core::ptr::null_mut(), 0);
            assert_eq!(encode(&mut b, &array, count), texts.as_ref().map_or_else(|| one_at_a_time(&mut BuilderBuf::new(0), &array, count), Vec::len), "{name} {count}");
            assert_eq!(b.buf.failed_limit(), texts.is_none(), "{name} {count}");
            if let Some(texts) = &texts {
                assert_eq!(String::from_utf8_lossy(b.buf.as_slice()), format!("[{}]", texts.join(",")), "{name} {count}");
            }
            let total = {
                let mut all = BuilderBuf::new(0);
                one_at_a_time(&mut all, &array, count);
                all.len() + 2
            };
            // The elements which are appended as single values under `limit`, in storage which
            // holds it: the first, and after its comma one of a kind which is not written in
            // place, or one which does not fit, where the text fails.
            let singles_under = |limit: usize, in_place: &dyn Fn(&[u8]) -> bool, texts: &[String]| {
                // The text begins with `<[`.
                let Some(mut free) = limit.checked_sub(2) else { return 0 };
                let mut singles = 0;
                for (index, (element, text)) in array.bytes.chunks_exact(array.width).zip(texts).enumerate() {
                    if index != 0 {
                        if in_place(element) && free > text.len() {
                            free -= text.len() + 1;
                            continue;
                        }
                        if free == 0 {
                            break;
                        }
                        free -= 1;
                    }
                    singles += 1;
                    if text.len() > free {
                        break;
                    }
                    free -= text.len();
                }
                singles
            };
            // The most free bytes an element in place asks for besides its text, on any target:
            // a string those of its comma, its quotes and the two stores of a block of it.
            let room = FLOAT_TEXT_ROOM.max(DECIMAL_WORDS_ROOM).max(3 + 32);
            assert!(total + room + 2 <= LONG, "{name} {count}");
            // Without a limit: from storage of every size, where the text moves out of it at
            // every place.
            for storage in (0..=total + room + 2).rev() {
                let expected = unsafe { align_rt_builder_init_stack(other.0.as_mut_ptr(), core::ptr::null_mut(), 0, size(storage)) };
                let b = unsafe { align_rt_builder_init_stack(block.0.as_mut_ptr(), core::ptr::null_mut(), 0, size(storage)) };
                unsafe {
                    pushes_in_tests::builder_write_char(expected, u32::from(b'<'));
                    pushes_in_tests::builder_write_char(b, u32::from(b'<'));
                    let reads = one_at_a_time(&mut (*expected).buf, &array, count);
                    assert_eq!(encode(b, &array, count), reads, "{name} {count} in {storage}");
                    assert_eq!((*b).buf.as_slice(), (*expected).buf.as_slice(), "{name} {count} in {storage}");
                    assert_eq!((*b).buf.failed_limit(), (*expected).buf.failed_limit(), "{name} {count} in {storage}");
                    assert!(block.0[64 + storage..].iter().all(|&byte| byte == FILL), "{name} {count} in {storage}: wrote after its room");
                    align_rt_builder_free_stack(b);
                    align_rt_builder_free_stack(expected);
                }
                block.0[..64 + storage].fill(FILL);
                other.0[..64 + storage].fill(FILL);
            }
            // Under every limit, in storage which holds the limit and in storage which the text
            // leaves under it.
            for limit in 0..=total + room + 2 {
                for storage in [LONG, 0, 24] {
                    let expected = unsafe { align_rt_json_builder_init(other.0.as_mut_ptr(), 1, size(limit), size(storage)) };
                    let b = unsafe { align_rt_json_builder_init(block.0.as_mut_ptr(), 1, size(limit), size(storage)) };
                    unsafe {
                        pushes_in_tests::builder_write_char(expected, u32::from(b'<'));
                        pushes_in_tests::builder_write_char(b, u32::from(b'<'));
                        let reads = one_at_a_time(&mut (*expected).buf, &array, count);
                        assert_eq!(encode(b, &array, count), reads, "{name} {count} under {limit} in {storage}");
                        if let (LONG, Some(in_place), Some(texts)) = (storage, &array.in_place, &texts) {
                            assert_eq!(JSON_LIST_SINGLES.with(core::cell::Cell::get), singles_under(limit, in_place, texts), "{name} {count} under {limit}: elements in place");
                        }
                        assert_eq!((*b).buf.as_slice(), (*expected).buf.as_slice(), "{name} {count} under {limit} in {storage}");
                        assert_eq!((*b).buf.failed_limit(), (*expected).buf.failed_limit(), "{name} {count} under {limit} in {storage}");
                        let kept = storage.min(limit);
                        assert!(block.0[64 + kept..].iter().all(|&byte| byte == FILL), "{name} {count} under {limit} in {storage}: wrote after its limit");
                        align_rt_builder_free_stack(b);
                        align_rt_builder_free_stack(expected);
                        block.0[..64 + kept].fill(FILL);
                        other.0[..64 + kept].fill(FILL);
                    }
                }
            }
        }
    }
}

/// Plan 428: the count of the digits of an integer is the length of its decimal text: for zero,
/// at every power of ten and of two, beside each, and for numbers of every length in bits.
#[test]
fn decimal_digits_counts_the_digits_of_the_text() {
    let mut numbers = vec![0, u64::MAX];
    let mut power = 1_u64;
    loop {
        numbers.extend([power - 1, power, power + 1]);
        let Some(next) = power.checked_mul(10) else { break };
        power = next;
    }
    for bit in 0..64 {
        numbers.extend([(1_u64 << bit) - 1, 1 << bit, (1 << bit) + 1]);
    }
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    for _ in 0..200_000 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        numbers.push(state >> (state % 64));
    }
    assert_eq!(numbers.len(), 2 + 3 * 20 + 3 * 64 + 200_000);
    for n in numbers {
        assert_eq!(decimal_digits(n), n.to_string().len(), "{n}");
    }
}

/// Texts with bytes to escape: every set of lanes of a half block, in either half, alone, after
/// a block without one and cut at every length below sixteen; every byte value at the places
/// where the blocks and the short ends meet; control bytes with and without a letter, to the
/// longest text a block has; two blocks after blocks without one, each without a byte to
/// escape, with one which has a letter or with one which has none, before ends of every kind;
/// and longer texts of every density.
fn escape_texts() -> Vec<Vec<u8>> {
    let dirty = [b'"', b'\\', b'\n', b'\t', b'\r', 0x08, 0x0c];
    let clean = [b'a', b' ', b'!', b'#', b'[', b']', 0x7f, 0x80, 0xff, b'z'];
    let mut texts = Vec::new();
    for bits in 0..256_usize {
        let half = |salt: usize| -> Vec<u8> {
            (0..8).map(|lane| if bits >> lane & 1 != 0 { dirty[(lane + salt + bits) % dirty.len()] } else { clean[(lane + salt) % clean.len()] }).collect()
        };
        texts.push([half(0), half(3)].concat());
        texts.push([half(1), vec![b'x'; 8]].concat());
        texts.push([vec![b'x'; 8], half(2)].concat());
        texts.push([vec![b'c'; 16], half(4), half(5), vec![b'd'; 16], half(6)].concat());
        for len in 1..16 {
            texts.push([half(len), half(bits % 7)].concat()[..len].to_vec());
        }
    }
    for byte in 0..=255_u8 {
        for (len, at) in [(1, 0), (3, 1), (5, 4), (9, 0), (15, 14), (16, 7), (16, 15), (17, 16), (31, 16), (33, 32), (40, 20)] {
            let mut text = vec![b'x'; len];
            text[at] = byte;
            texts.push(text);
        }
    }
    texts.extend([vec![0x01; 16], vec![0x1f; 40], vec![0x00; 7], vec![b'"'; 40], vec![b'\\'; 15], b"\x01\"\n\\x\x1f".to_vec(), Vec::new()]);
    // After a block with a byte to escape and one without: `pairs` times two blocks without
    // one, then two of which each is clean, has a quote or has a byte without a letter.
    let block = |kind: usize, at: usize| {
        let mut block = *b"0123456789abcdef";
        block[at] = [block[at], b'"', 0x1b][kind];
        block
    };
    for (first, second) in (0..3).flat_map(|first| (0..3).map(move |second| (first, second))) {
        for pairs in 0..2 {
            for end in [&b""[..], b"tail", b"a tail\n", b"sixteen bytes ok", b"more than a block\tof text"] {
                let mut text = [block(1, 3), block(0, 0)].concat();
                text.extend(core::iter::repeat_n(block(0, 0), 2 * pairs).flatten());
                text.extend([block(first, 15), block(second, 0)].concat());
                text.extend(end);
                texts.push(text);
            }
        }
    }
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state >> 40).unwrap_or(0)
    };
    for text in 0..240 {
        // One byte in `rare` is one to escape, and one such byte in nine has no letter.
        let rare = 1 + text % 12;
        texts.push((0..17 + next() % 80).map(|_| if next() % rare != 0 { clean[next() % clean.len()] } else if next() % 9 == 0 { 0x1b } else { dirty[next() % dirty.len()] }).collect());
    }
    texts
}

/// Plan 429: a JSON string is the text of the standard, with its quotes and as a body without
/// them: in storage of every size, where it stays exactly while it fits, and under every limit,
/// where it is written exactly when it fits and what is kept of one which does not is its
/// beginning. Nothing is written after the storage or the limit. A block is written a byte at a
/// time exactly where it holds a control byte which has no letter or has fewer than 32 bytes of
/// room besides the bytes after it.
#[test]
fn json_string_is_escaped_where_it_stays() {
    const LONG: usize = 1024;
    #[repr(align(16))]
    struct Long([u8; 64 + LONG + GUARD]);
    let size = |n: usize| i64::try_from(n).unwrap_or(0);
    let mut block = Box::new(Long([FILL; 64 + LONG + GUARD]));
    let texts = escape_texts();
    assert_eq!(texts.len(), 256 * (4 + 15) + 256 * 11 + 7 + 9 * 2 * 5 + 240);
    for text in &texts {
        let name = String::from_utf8_lossy(text).escape_debug().to_string();
        let mut body = Vec::new();
        for &byte in text {
            match byte {
                b'"' => body.extend(b"\\\""),
                b'\\' => body.extend(b"\\\\"),
                0x08 => body.extend(b"\\b"),
                b'\t' => body.extend(b"\\t"),
                b'\n' => body.extend(b"\\n"),
                0x0c => body.extend(b"\\f"),
                b'\r' => body.extend(b"\\r"),
                0..0x20 => body.extend(format!("\\u{byte:04x}").bytes()),
                _ => body.push(byte),
            }
        }
        // The blocks written a byte at a time where the text stays in `storage` bytes, after
        // `before` bytes and with `after` bytes kept for what follows it.
        #[cfg(target_arch = "aarch64")]
        let byte_blocks = |storage: usize, before: usize, after: usize| {
            let width = |byte: &u8| match byte {
                b'"' | b'\\' | 0x08 | b'\t' | b'\n' | 0x0c | b'\r' => 2,
                0..0x20 => 6,
                _ => 1,
            };
            let (mut written, mut blocks) = (before, 0);
            for (index, block) in text.chunks(16).enumerate() {
                let escaped: usize = block.iter().map(width).sum();
                let room = storage - after - written;
                let rest = text.len() - index * 16 - block.len();
                if block.iter().any(|byte| width(byte) == 6) || escaped != block.len() && room < rest + 32 {
                    blocks += 1;
                }
                written += escaped;
            }
            blocks
        };
        // The bytes before the first block with a byte to escape, which a caller may leave out.
        let clean = text.iter().position(|&byte| json_needs_escape(byte)).map_or(0, |at| at / 16 * 16);
        // A byte before the text and one after it, as in a document: the string, and its body
        // from the beginning and after its clean blocks.
        type Write<'a> = Box<dyn Fn(*mut Builder) + 'a>;
        let string: Write = Box::new(|b| unsafe { pushes_in_tests::builder_write_json_str(b, text.as_ptr(), size(text.len())) });
        let whole: Write = Box::new(|b| write_json_str_body(unsafe { &mut (*b).buf }, text, 0));
        let rest: Write = Box::new(|b| write_json_str_body(unsafe { &mut (*b).buf }, text, clean));
        for (form, quote, write) in [("string", &b"\""[..], string), ("body", &b""[..], whole), ("body after its clean blocks", &b""[..], rest)] {
            let full = [b"<", quote, &body, quote, b">"].concat();
            assert!(full.len() + 40 <= LONG, "{name}");
            let write = |b: *mut Builder| unsafe {
                pushes_in_tests::builder_write_char(b, u32::from(b'<'));
                write(b);
                pushes_in_tests::builder_write_char(b, u32::from(b'>'));
            };
            // More than the block writers ask for besides the text.
            for storage in 0..=full.len() + 40 {
                let b = unsafe { align_rt_builder_init_stack(block.0.as_mut_ptr(), core::ptr::null_mut(), 0, size(storage)) };
                #[cfg(target_arch = "aarch64")]
                JSON_ESCAPE_BYTE_BLOCKS.with(|blocks| blocks.set(0));
                write(b);
                let buf = unsafe { &(*b).buf };
                assert_eq!(buf.as_slice(), full, "{form} {name} in {storage}");
                assert!(!buf.failed_limit(), "{form} {name} in {storage}");
                assert_eq!(buf.borrowed, full.len() <= storage, "{form} {name} in {storage}");
                assert!(block.0[64 + storage..].iter().all(|&byte| byte == FILL), "{form} {name} in {storage}: wrote after its storage");
                #[cfg(target_arch = "aarch64")]
                if storage >= full.len() {
                    assert_eq!(JSON_ESCAPE_BYTE_BLOCKS.with(core::cell::Cell::get), byte_blocks(storage, 1 + quote.len(), quote.len()), "{form} {name} in {storage}");
                }
                unsafe { align_rt_builder_free_stack(b) };
                block.0[..64 + storage].fill(FILL);
            }
            for limit in 0..=full.len() + 2 {
                for storage in [LONG, 0, 24] {
                    let b = unsafe { align_rt_json_builder_init(block.0.as_mut_ptr(), 1, size(limit), size(storage)) };
                    write(b);
                    let buf = unsafe { &(*b).buf };
                    assert_eq!(buf.failed_limit(), full.len() > limit, "{form} {name} under {limit} in {storage}");
                    assert!(buf.cap <= limit, "{form} {name} under {limit} in {storage}");
                    if full.len() <= limit {
                        assert_eq!(buf.as_slice(), full, "{form} {name} under {limit} in {storage}");
                    } else {
                        assert!(full.starts_with(buf.as_slice()), "{form} {name} under {limit} in {storage}: kept {:?}", String::from_utf8_lossy(buf.as_slice()));
                    }
                    let kept = storage.min(limit);
                    assert!(block.0[64 + kept..].iter().all(|&byte| byte == FILL), "{form} {name} under {limit} in {storage}: wrote after its limit");
                    unsafe { align_rt_builder_free_stack(b) };
                    block.0[..64 + kept].fill(FILL);
                }
            }
        }
    }
}

/// Texts of every length around the steps of the copy, and numbers of every length and sign, by
/// the functions which a program calls: in every room, with and without a limit, after another
/// text and after a failure.
#[test]
fn builder_writes_texts_and_integers_in_any_room() {
    let text: Vec<u8> = (0..300).map(|at| b'!' + (at % 89) as u8).collect();
    let mut pieces: Vec<(Vec<u8>, Box<dyn Fn(*mut Builder)>)> = Vec::new();
    for len in (0..=70).chain([100, 127, 128, 129, 130, 191, 192, 193, 255, 256, 257, 300]) {
        let piece = text[..len].to_vec();
        let source = piece.clone();
        pieces.push((piece, Box::new(move |b| unsafe { pushes_in_tests::builder_write(b, source.as_ptr(), source.len() as i64) })));
    }
    let powers = (0..20).map(|digits| 10_u64.pow(digits));
    for value in powers.flat_map(|power| [power - 1, power, power + 1]).chain([1 << 63, u64::MAX]) {
        pieces.push((value.to_string().into(), Box::new(move |b| unsafe { pushes_in_tests::builder_write_uint(b, value) })));
        for signed in [value.cast_signed(), value.cast_signed().wrapping_neg()] {
            pieces.push((signed.to_string().into(), Box::new(move |b| unsafe { pushes_in_tests::builder_write_int(b, signed) })));
        }
    }
    for (piece, write) in &pieces {
        let want = [b"ab".as_slice(), piece].concat();
        for room in (2..want.len() + 24).filter(|room| room + 24 > want.len() || *room < 6) {
            for limited in [false, true] {
                let mut storage = vec![0xa5_u8; room + 32];
                let buf = if limited { BuilderBuf::new_bounded(room as i64) } else { BuilderBuf::new(0) };
                let mut b = Builder { buf: buf.in_storage(storage.as_mut_ptr(), room), arena: core::ptr::null_mut() };
                b.buf.extend_from_slice(b"ab");
                assert!(b.buf.borrowed);
                write(&mut b);
                assert_eq!(b.buf.borrowed, limited || want.len() <= room, "{} bytes in {room}", piece.len());
                let fits = !limited || want.len() <= room;
                assert_eq!(b.buf.failed_limit(), !fits, "{} bytes in {room}", piece.len());
                assert_eq!(b.buf.as_slice(), if fits { &want } else { b"ab".as_slice() }, "in {room}");
                b.buf.encode_failed = true;
                let len = b.buf.len();
                write(&mut b);
                assert_eq!(b.buf.len(), len, "a failed builder takes nothing");
                drop(b);
                assert!(storage[room..].iter().all(|&byte| byte == 0xa5), "behind {room}");
            }
        }
    }
}
