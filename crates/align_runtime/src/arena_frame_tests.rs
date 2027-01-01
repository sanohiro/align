//! Plan 424: an arena whose header and first block lie in the frame of its function.
use super::*;

const GUARD: usize = 32;
const ROOM: usize = 1024;
const FILL: u8 = 0xa5;
const HEADER: usize = core::mem::size_of::<Arena>();

/// Bytes which nothing may write, then the storage, then such bytes again.
#[repr(align(16))]
struct Frame([u8; GUARD + ROOM + GUARD]);

impl Frame {
    fn new() -> Box<Self> {
        Box::new(Self([FILL; GUARD + ROOM + GUARD]))
    }

    fn storage(&mut self) -> *mut u8 {
        unsafe { self.0.as_mut_ptr().add(GUARD) }
    }

    /// Whether `len` bytes at `ptr` lie in the first `bytes` of the storage, after the header.
    fn holds(&self, bytes: usize, ptr: *const u8, len: usize) -> bool {
        let start = self.0.as_ptr().addr() + GUARD;
        ptr.addr() >= start + HEADER && ptr.addr() + len <= start + bytes
    }

    fn guards_are_whole(&self, bytes: usize) -> bool {
        self.0[..GUARD].iter().chain(&self.0[GUARD + bytes..]).all(|&byte| byte == FILL)
    }
}

/// The calls of the Rust allocator on this thread, where the build counts them.
fn allocator_calls() -> (u64, u64) {
    #[cfg(feature = "alloc-count")]
    return (global_alloc_count(), GLOBAL_DEALLOC_CALLS.with(core::cell::Cell::get));
    #[cfg(not(feature = "alloc-count"))]
    (0, 0)
}

/// The blocks of their own which the arenas of this thread hold, in every build.
fn live_blocks() -> isize {
    ARENA_BLOCKS_LIVE.with(core::cell::Cell::get)
}

fn size(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

#[test]
fn arena_in_a_frame_keeps_to_its_storage_and_frees_the_rest() {
    for bytes in [HEADER, HEADER + 1, HEADER + 8, 256, 512, ROOM] {
        for align in [1_usize, 8, 16] {
            let mut frame = Frame::new();
            let requests = 3 * ROOM / 8;
            let mut slots = Vec::with_capacity(requests);
            let before = allocator_calls();
            let blocks = live_blocks();
            let arena = unsafe { align_rt_arena_begin_frame(frame.storage(), size(bytes)) };
            assert_eq!(arena.cast::<u8>(), frame.storage(), "{bytes}");
            assert!(unsafe { (*arena).framed });
            // The first block takes requests until one does not fit, and none after that.
            let first = bytes - HEADER;
            let mut used = 0;
            let mut left_the_frame = false;
            for request in 0..requests {
                let len = 1 + request % 9;
                let ptr = unsafe { align_rt_arena_alloc(arena, size(len), size(align)) };
                assert_eq!(ptr.addr() % align, 0);
                if frame.holds(bytes, ptr, len) {
                    assert!(!left_the_frame, "{bytes}: back in the frame after a block of its own");
                    assert_eq!(allocator_calls(), before, "{bytes}: the first block needs no allocation");
                    assert_eq!((live_blocks(), unsafe { (*arena).blocks.len() }), (blocks, 0), "{bytes}: a block of its own");
                    used = ptr.addr() + len - (frame.storage().addr() + HEADER);
                } else {
                    let frame_start = frame.0.as_ptr().addr();
                    assert!(ptr.addr() + len <= frame_start || ptr.addr() >= frame_start + frame.0.len(), "{bytes}: in the guard");
                    left_the_frame = true;
                    assert_eq!(live_blocks() - blocks, isize::try_from(unsafe { (*arena).blocks.len() }).unwrap_or(0));
                    assert!(live_blocks() > blocks, "{bytes}");
                }
                let mark = request.to_le_bytes()[0];
                unsafe { core::ptr::write_bytes(ptr, mark, len) };
                slots.push((ptr, len, mark));
            }
            assert!(left_the_frame && used <= first, "{bytes}");
            // The first block is left only by a request which does not fit in the rest of it.
            assert!(used + 9 + align > first, "{bytes} {align}: {used} of {first}");
            for &(ptr, len, mark) in &slots {
                assert!(unsafe { core::slice::from_raw_parts(ptr, len) }.iter().all(|&byte| byte == mark));
            }
            assert!(frame.guards_are_whole(bytes), "{bytes}");
            unsafe { align_rt_arena_end(arena) };
            let after = allocator_calls();
            assert_eq!(after.0 - before.0, after.1 - before.1, "{bytes}: every block is freed, and the frame is not");
            assert_eq!(live_blocks(), blocks, "{bytes}: a block outlives its arena");
            assert!(frame.guards_are_whole(bytes), "{bytes}");
        }
    }
}

#[test]
fn arena_in_a_frame_without_room_for_a_header_gets_storage_of_its_own() {
    let mut frame = Frame::new();
    let storage = frame.storage();
    let short = size(HEADER - 1);
    for (storage, bytes) in [
        (storage, short),
        (storage, 0),
        (storage, -1),
        (storage, i64::MIN),
        (core::ptr::null_mut(), 256),
        (unsafe { storage.add(1) }, 256),
        (unsafe { storage.add(4) }, 256),
    ] {
        let before = allocator_calls();
        let blocks = live_blocks();
        let arena = unsafe { align_rt_arena_begin_frame(storage, bytes) };
        assert!(!unsafe { (*arena).framed }, "{bytes}");
        let start = frame.0.as_ptr().addr();
        assert!(arena.addr() + ARENA_BYTES <= start || arena.addr() >= start + frame.0.len(), "{bytes}");
        let ptr = unsafe { align_rt_arena_alloc(arena, 16, 8) };
        assert!(unsafe { &*arena }.holds(ptr, 16));
        let large = unsafe { align_rt_arena_alloc(arena, size(4 * ROOM), 8) };
        assert!(!large.is_null() && live_blocks() == blocks + 1, "{bytes}");
        unsafe { align_rt_arena_end(arena) };
        let after = allocator_calls();
        assert_eq!(after.0 - before.0, after.1 - before.1, "{bytes}");
        assert_eq!(live_blocks(), blocks, "{bytes}: a block outlives its arena");
        assert!(frame.guards_are_whole(0), "{bytes}: the storage was written");
    }
}

#[test]
fn arena_in_a_frame_returns_to_its_first_block_on_reset_and_reuse() {
    for bytes in [256, 512] {
        let mut frame = Frame::new();
        let blocks = live_blocks();
        for round in 0..3 {
            // A function begins the same slot again each time it reaches the block.
            let arena = unsafe { align_rt_arena_begin_frame(frame.storage(), size(bytes)) };
            for pass in 0..2 {
                let first = unsafe { align_rt_arena_alloc(arena, 16, 16) };
                assert!(frame.holds(bytes, first, 16), "{bytes} {round} {pass}");
                assert_eq!(first.addr(), (frame.storage().addr() + HEADER).next_multiple_of(16));
                let large = unsafe { align_rt_arena_alloc(arena, size(4 * ROOM), 8) };
                assert!(!frame.holds(bytes, large, 4 * ROOM));
                assert_eq!((unsafe { &*arena }.blocks.len(), live_blocks()), (1, blocks + 1));
                unsafe { align_rt_arena_reset(arena) };
                assert_eq!(live_blocks(), blocks, "{bytes}: a reset keeps a block of its own");
                let header = unsafe { &*arena };
                assert_eq!((header.bump.off, header.bump.len, header.blocks.len()), (0, bytes - HEADER, 0));
                assert!(header.framed);
            }
            unsafe { align_rt_arena_end(arena) };
            assert_eq!(live_blocks(), blocks);
            assert!(frame.guards_are_whole(bytes));
        }
    }
}

#[test]
fn arena_of_its_own_keeps_one_allocation_and_its_first_block() {
    let before = allocator_calls();
    let live = live_blocks();
    let arena = align_rt_arena_begin();
    let header = unsafe { &*arena };
    assert_eq!((header.framed, header.bump.len, HEADER + ARENA_FIRST), (false, ARENA_FIRST, ARENA_BYTES));
    let whole = unsafe { align_rt_arena_alloc(arena, size(ARENA_FIRST), 1) };
    assert_eq!(whole.addr(), arena.addr() + HEADER);
    #[cfg(feature = "alloc-count")]
    assert_eq!(allocator_calls().0 - before.0, 1);
    // A block of its own is one allocation more, which nothing else accompanies.
    for blocks in 1..=6 {
        unsafe { align_rt_arena_alloc(arena, size(CHUNK), 1) };
        assert_eq!(live_blocks() - live, isize::try_from(blocks).unwrap());
        #[cfg(feature = "alloc-count")]
        assert_eq!(allocator_calls().0 - before.0, 1 + u64::try_from(blocks).unwrap());
    }
    unsafe { align_rt_arena_reset(arena) };
    assert_eq!(unsafe { &*arena }.bump.len, ARENA_FIRST);
    unsafe { align_rt_arena_end(arena) };
    let after = allocator_calls();
    assert_eq!(after.0 - before.0, after.1 - before.1);
}
