# Small first block for every arena

**Current blocks:** [plan 442](442-arena-blocks-in-a-list.md) keeps them in a list through themselves.
The first block has 184 bytes, and the sizes of the others include a header of 16.

An `arena { }` with one small allocation took a 64 KiB block from the C
allocator, usually cleared to zero, and gave it back at the end. That costs
about 600 ns on macOS, more than the work in many such regions. Task groups
already start with 1 KiB and grow by four up to 16 KiB
([plan 326](326-task-arena.md)).

An arena is now one C allocation of 256 bytes: the header, and 176 bytes which
serve as its first block. A region which needs no more makes no other allocation.
After that come blocks of 1, 4 and 16 KiB and then 64 KiB each. A task group has
no first block in its header and keeps its limit of 16 KiB.

Both use one cursor which holds the address, size and offset of the active block.
The list of blocks only owns them, so its order no longer matters. A request from
64 KiB gets a block of its own and leaves the active block as it is, also when
that is the first one. A smaller request above the next size takes the smallest of
the sizes which holds it. Before, it took a block of exactly its own size, so the
header of a JSON document of medium size needed a second block.

The first block is never initialized, so a zeroed request clears exactly its own
range. Its pointer comes from the whole allocation, not from a reference to the
header, so borrowing the header does not affect it. Addresses stay stable, the
initialization contract of both allocation classes is unchanged, and the end of
the region still frees everything.

An arena which fills 64 KiB with small requests holds 85 KiB in blocks instead of
64 KiB. The pool of whole arenas described in the roadmap would keep memory per
thread and clear it again on reuse; it is less needed now and stays
unimplemented.

| Boundary | Owner |
| --- | --- |
| First block, 1 to 64 KiB, alignment, zeroing over used bytes, live bytes, reset, medium and large requests | `arena_blocks_grow_from_the_header_to_the_cap` |
| Large requests between small ones, reset | `arena_alloc_large_spills_keep_the_small_cursor_and_reset_together` |
| No cursor change for an empty request | `arena_alloc_zero_size_never_grows_chunk_count` |
| Block sizes of task groups | `tg_arena_growth_keeps_slots_live_across_spills` |

## Decision

Keep. Apple M1, release build, ns per region, smallest of seven or nine runs,
alternating builds, median of three repetitions. "1 KiB" is the first version of
this plan, with a separate header, block list and first block.

| Region | 64 KiB | 1 KiB | In the header |
| --- | ---: | ---: | ---: |
| One `heap.new` | 654 | 72 | 19 |
| 100 `heap.new` | 1107 | 401 | 403 |
| 1,000 `heap.new` | 4155 | 3793 | 3803 |
| 10,000 `heap.new` | 35960 | 36491 | 35575 |
| 200,000 `heap.new` | 710300 | 699725 | 700706 |
| `to_array` of 16 `i64` | 605 | 72 | 20 |
| `json.doc` of 7 bytes | 187 | 105 | 57 |
| `json.doc` of 301 numbers | 3157 | 3121 | 3108 |

`to_array` of 4,096 integers varies between 1007 and 1283 in every build.

Headers of 512 and 1024 bytes took 34 to 44 ns for one `heap.new`, because the C
allocator serves these sizes more slowly. A separate 4 KiB first block took 105 to
112 ns for the 16 integers and gained nothing for larger regions. A check for the
first block before the block list cost 5 % at 200,000 allocations and lost the
first block after a large request; the shared cursor does neither.
