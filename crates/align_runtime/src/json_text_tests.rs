//! Where the text of a JSON string with escapes is written: in the free bytes of the arena, by way
//! of the frame, and past the end of either.

use super::*;

/// A JSON string whose text has `len` bytes, with an escape first, in the middle and last, or as
/// many as fit. The text is given beside it.
fn string_of(len: usize, dense: bool) -> (Vec<u8>, Vec<u8>) {
    let (mut src, mut text) = (vec![b'"'], Vec::new());
    for at in 0..len {
        if at == 0 || at + 1 == len || at == len / 2 || (dense && at % 7 < 3) {
            src.extend(b"\\n");
            text.push(b'\n');
        } else {
            let byte = b'a' + u8::try_from(at % 26).unwrap();
            src.push(byte);
            text.push(byte);
        }
    }
    src.push(b'"');
    (src, text)
}

fn text_of(value: &AlignStr) -> &[u8] {
    unsafe { core::slice::from_raw_parts(value.ptr, usize::try_from(value.len).unwrap()) }
}

/// Lengths around the free bytes of a new arena, the least which is written in place and the room
/// in the frame, also without the sixteen bytes which a run needs beside it.
const LENGTHS: [usize; 27] = [
    1, 2, 5, 15, 16, 17, 60, 100, ARENA_FIRST - 2, ARENA_FIRST - 1, ARENA_FIRST, ARENA_FIRST + 1, 255, 256,
    JSON_ARENA_ROOM - 17, JSON_ARENA_ROOM - 16, JSON_ARENA_ROOM - 15, JSON_ARENA_ROOM - 1, JSON_ARENA_ROOM, JSON_ARENA_ROOM + 1, 1000,
    JSON_TEXT_ROOM - 17, JSON_TEXT_ROOM - 16, JSON_TEXT_ROOM - 15, JSON_TEXT_ROOM, JSON_TEXT_ROOM + 1, 5000,
];

#[test]
fn an_escaped_string_takes_exactly_its_text_of_the_arena() {
    let (mut in_place, mut new_block) = (0, 0);
    // How much of the active block is left: what a new arena has, and blocks of 1,024 bytes and more.
    for (fill, left) in [(0, 0), (900, 0), (900, 1), (900, 20), (900, 511), (900, 512), (900, 513), (5000, 4095), (5000, 4096), (5000, 4500), (60_000, 0)] {
        for (len, dense) in LENGTHS.into_iter().chain([CHUNK - 1, CHUNK, CHUNK + 1]).flat_map(|len| [(len, false), (len, true)]) {
            let handle = align_rt_arena_begin();
            let arena = unsafe { &mut *handle };
            if fill > 0 {
                arena.alloc_uninit(fill, 1);
                let free = arena.bump.len - arena.bump.off;
                if left > 0 && free > left {
                    arena.alloc_uninit(free - left, 1);
                }
            }
            // The byte before the cursor belongs to somebody else.
            let mark = arena.alloc_uninit(1, 1);
            unsafe { mark.write(0xa5) };
            let (block, off, chunks) = (arena.bump.block, arena.bump.off, arena.chunks.len());
            let free = arena.bump.len - off;

            let (mut src, text) = string_of(len, dense);
            let end = src.len();
            src.extend(b",\"what follows\"]");
            let mut parser = JsonParser { src: &src, pos: 0, arena: handle };
            let value = parser.string_value().expect("a string");
            assert_eq!(parser.pos, end, "{len} into {free}");
            assert_eq!(text_of(&value), text, "{len} into {free}");
            assert_eq!(unsafe { mark.read() }, 0xa5);

            // One range of its length, where the arena would have placed any other of that length.
            let arena = unsafe { &mut *handle };
            assert!(arena.holds(value.ptr, len));
            if len <= free {
                assert_eq!((value.ptr, arena.bump.off, arena.chunks.len()), (unsafe { block.add(off) }.cast_const(), off + len, chunks));
                in_place += 1;
            } else {
                assert_eq!(arena.chunks.len(), chunks + 1, "{len} into {free}");
                if len >= CHUNK {
                    assert_eq!((arena.bump.block, arena.bump.off), (block, off));
                } else {
                    assert_eq!((value.ptr, arena.bump.off), (arena.bump.block.cast_const(), len));
                }
                new_block += 1;
            }
            // What is allocated next does not touch the text, and an allocation of zeros has them,
            // whatever was written behind the text.
            let zeros = arena.alloc_zeroed(64, 1);
            assert!(unsafe { core::slice::from_raw_parts(zeros, 64) }.iter().all(|&byte| byte == 0));
            unsafe { zeros.write_bytes(0xff, 64) };
            assert_eq!(text_of(&value), text);
            unsafe { align_rt_arena_end(handle) };
        }
    }
    assert!(in_place > 200 && new_block > 200, "{in_place} {new_block}");
}

#[test]
fn a_refused_string_leaves_the_arena_as_it_was() {
    for bad in ["\\x\"", "\\u12\"", "\\ud83d\"", "\n\"", "", "\\"] {
        for len in LENGTHS {
            for zeroed in [false, true] {
                let handle = align_rt_arena_begin();
                let arena = unsafe { &mut *handle };
                // A block of zeros stays one for whoever asks for zeros next.
                if zeroed { arena.alloc_zeroed(900, 1) } else { arena.alloc_uninit(900, 1) };
                let before = (arena.bump.block, arena.bump.off, arena.chunks.len());
                let (mut src, _) = string_of(len, true);
                src.pop();
                src.extend(bad.bytes());
                let mut parser = JsonParser { src: &src, pos: 0, arena: handle };
                assert!(parser.string_value().is_none(), "{len} {bad:?}");
                assert_eq!(parser.pos, 0);
                assert!(JsonParser::new(&src).owned_string_value().is_none(), "{len} {bad:?}");
                let arena = unsafe { &mut *handle };
                assert_eq!((arena.bump.block, arena.bump.off, arena.chunks.len()), before);
                let free = arena.bump.len - arena.bump.off;
                let zeros = arena.alloc_zeroed(free, 1);
                assert!(unsafe { core::slice::from_raw_parts(zeros, free) }.iter().all(|&byte| byte == 0));
                unsafe { align_rt_arena_end(handle) };
            }
        }
    }
    // Without an arena a string with an escape is none, and one without is still a view.
    let (src, _) = string_of(40, false);
    assert!(JsonParser::new(&src).string_value().is_none());
    let clean = b"\"a string without any escape\"";
    let value = JsonParser::new(clean).string_value().expect("a view");
    assert_eq!((value.ptr, text_of(&value)), (clean[1..].as_ptr(), &clean[1..clean.len() - 1]));
}

#[test]
fn an_owned_string_has_storage_of_its_text() {
    #[cfg(feature = "alloc-count")]
    let Some(_isolated) = crate::allocation_test::enter() else {
        return;
    };
    for (len, dense) in LENGTHS.into_iter().chain([20_000]).flat_map(|len| [(len, false), (len, true)]) {
        let (src, text) = string_of(len, dense);
        let clean = [b"\"", &vec![b'c'; len][..], b"\""].concat();
        for (src, text) in [(&src, &text[..]), (&clean, &clean[1..=len])] {
            #[cfg(feature = "alloc-count")]
            let before = (align_rt_alloc_count(), align_rt_free_count());
            let mut parser = JsonParser::new(src);
            let value = parser.owned_string_value().expect("a string");
            assert_eq!((parser.pos, text_of(&value)), (src.len(), text));
            assert!(!src.as_ptr_range().contains(&value.ptr));
            unsafe { align_rt_free(value.ptr.cast_mut()) };
            #[cfg(feature = "alloc-count")]
            assert_eq!((align_rt_alloc_count(), align_rt_free_count()), (before.0 + 1, before.1 + 1), "{len}");
        }
    }
    let value = JsonParser::new(b"\"\"").owned_string_value().expect("an empty string");
    assert_eq!((value.ptr.is_null(), value.len), (true, 0));
}
