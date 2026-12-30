# Keep the blocks of an arena in a list through themselves

An arena begins in the frame of its function ([plan 424](424-arena-in-the-frame.md)). The first
request which does not fit there takes a block of 1 KiB from the C allocator. The arena owned its
blocks through a `Vec` of handles, whose storage was a second allocation for the first block, and
moved when there were more than four. An arena with one text of 300 bytes took 61 ns, of which this
was 17. The `Vec` also took 24 bytes of the 256 in the frame.

## Rule

| Boundary | Rule |
| --- | --- |
| A block | Begins with 16 bytes: the address of the block before it, and the size of its allocation. What it hands out follows, aligned to 16. |
| The list | An arena and a task group each hold the address of their last block, 8 bytes. `Blocks` owns the list, adds a block in one allocation, and releases all of them from the last to the first. |
| Sizes | As before 1, 4, 16 and 64 KiB for an arena and up to 16 KiB for a task group, now with the header. A block hands out 16 bytes less. A request which has a block of its own takes 16 bytes more. |
| The first block in the frame | 184 bytes instead of 168. The storage in the frame stays 256 bytes, and generated code does not change. |
| Failure | A size which no allocation can have ends in `align_rt_alloc_size_fail`. An allocator without memory ends the program as it did. |
| Zeros | A block for a request of zeros comes zeroed from the allocator, except for its header, which is not handed out. |
| Unchanged | Addresses stay stable. Alignment, the cursor, which request gets a block of its own, reset, end, resources, the order of cleanup in a task group. The ABI. |

`ArenaChunk` is gone, and so is `TgEntries` for the blocks of a task group, which kept the first
handle inline ([plan 371](371-task-chunk-storage.md)). Both users have the same list now.

## Owner

`arena_of_its_own_keeps_one_allocation_and_its_first_block` counts one allocation for each of six
blocks and their release, with `alloc-count`, and the live blocks in every build. The owners of plans
371, 395 and 424 hold growth, sizes, spills, alignment, zeros, reset and end as before:
`arena_blocks_grow_from_the_header_to_the_cap`,
`arena_alloc_large_spills_keep_the_small_cursor_and_reset_together`,
`tg_arena_growth_keeps_slots_live_across_spills` and the tests of `arena_frame_tests.rs`. In a
compiled program `arenas_in_the_frame_end_on_every_path_and_grow_out_of_it` fills the 184 bytes
exactly and exceeds them by one request.

Nine changes of single conditions of the list are all found by these tests. The library tests of the
runtime pass in a release and a debug build (957) and with `alloc-count` (1,012), on ARM64 Linux
(1,011), and in an emulated x86-64 container but for eight which its emulator cannot run.

## Sources read

| Source | What it does | Align |
| --- | --- | --- |
| bumpalo v3.19.0, [`ChunkFooter`](https://github.com/fitzgen/bumpalo/blob/v3.19.0/src/lib.rs#L300-L322) and [`dealloc_chunk_list`](https://github.com/fitzgen/bumpalo/blob/v3.19.0/src/lib.rs#L395-L401) | Each chunk ends with its layout, the cursor and the address of the chunk before it. One allocation for each chunk. | The same list. The cursor stays in the arena, where a request finds it without another load, and a large block leaves it alone. |
| protobuf, [`ArenaBlock`](https://github.com/protocolbuffers/protobuf/blob/3632bc283221b549fbf8b05a09909609515eee92/src/google/protobuf/serial_arena.h#L46-L100) and [`SerialArena::Free`](https://github.com/protocolbuffers/protobuf/blob/3632bc283221b549fbf8b05a09909609515eee92/src/google/protobuf/arena.cc#L392-L403) | Each block begins with the next one and its size, 16 bytes. | The same header. Taken. |
| LLVM, [`BumpPtrAllocatorImpl`](https://github.com/llvm/llvm-project/blob/1052795bf2d32b427c4c117d57c668e1787b1530/llvm/include/llvm/Support/Allocator.h#L330-L333) | Four handles inline, then an allocation for them. | Would take at least 32 bytes more of the frame. Not tried. |

## Decision

Keep. Apple M1, release runtime, best of twelve runs for the first table and of eight for the second,
the versions alternating. Nanoseconds for one `arena { }`, whose texts are made by `clone_in`.

| Block | Before | After | Change |
| --- | ---: | ---: | ---: |
| Empty | 3.8 | 3.5 | -8 % |
| 10 texts of 10 bytes | 61.0 | 60.7 | 0 % |
| 18 texts of 10 bytes, which fit into the frame now | 166 | 116 | -30 % |
| One text of 300 bytes | 61.2 | 43.7 | -29 % |
| 40 texts of 10 bytes | 248 | 234 | -6 % |
| 20 texts of 300 bytes | 2,321 | 2,307 | -1 % |
| 2,000 texts of 40 bytes | 24,875 | 25,558 | +3 % |
| 20 texts of 4,000 bytes | 27,067 | 27,060 | 0 % |
| One text of 100,000 bytes | 2,812 | 2,814 | 0 % |

| One JSON document in a new arena | Before | After | Change |
| --- | ---: | ---: | ---: |
| `json.doc` of a log event, whose nodes fit into the frame now | 117 | 62.5 | -47 % |
| `json.doc` of other small documents | | | 0 to -2 % |
| `json.doc` of a chat request | 302 | 291 | -4 % |

The 2,000 texts of 40 bytes were 1 to 4 % slower in six comparisons. The path of a request is the
same, and two builds of one source differ by as much. A task group of two tasks saves its second
handle, but its time follows the wake of a thread and says nothing: the same build took 240 to 880 ns.

## Not kept

| Trial | Result |
| --- | --- |
| 1,008 bytes for the first block, the largest which the tiny zone of the allocator of macOS has | The same |
| 512 bytes for the first block | One text of 300 bytes 1 ns faster, 2,000 texts +24 % |
