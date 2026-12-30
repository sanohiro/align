# Begin an arena in the frame of its function

**Current header:** [plan 442](442-arena-blocks-in-a-list.md) made it 72 bytes long, so the first block
has 184.

An `arena { }` took 256 bytes from the C allocator for its header and first block
([plan 395](395-small-arena-first-block.md)) and gave them back at its end. An empty block
cost 17 ns, and a block with one template 39 ns of which the allocator had a third.

## Rule

| Boundary | Rule |
| --- | --- |
| Storage | The entry block of a function holds 256 bytes, aligned to 16, for each of its first eight arenas in the order of their values. The header takes 88 of them and the first block the other 168. |
| Beyond eight | `align_rt_arena_begin`, as before: one allocation of the same 256 bytes. A frame is bounded, so the count of blocks does not decide how deep a recursion reaches. |
| Begin | `align_rt_arena_begin_frame(storage, bytes)` writes the header and returns `storage`. Null or unaligned storage, and a count which holds no header, give an arena of its own and leave the storage unwritten. |
| End | `align_rt_arena_end` for both. The header says whether it lies in a frame; then only the other blocks and resources are released. |
| Reset | Returns to the first block of the size the header records. |
| A block in a loop or a recursion | The slot is one per call of the function. The end of a block precedes the next begin of it. |
| Generated code | Passes the slot to the begin and to nothing else, and neither reads nor writes it. |

## Why the frame outlives the arena

`docs/language-spec.md` settles that the capability of an arena is scoped to its block: it
cannot be returned, stored in an aggregate, passed to FFI, captured by or sent to a
parallel worker, or constructed by a program. A sequential closure may capture it, and
the environment of that closure is local to the block as well. Every path out of the block, including
`return` and `?`, lowers to `ArenaEnd` of that value (`emit_exit_cleanup`), and a `break`
out of a loop from inside an arena is rejected. A task group inside the block is joined
before the end. The handle is one SSA value, so the begin and each end name the same slot
without a table in the compiler: the end reads the header.

## Closure matrix

| Cell | Implementation | Owner |
| --- | --- | --- |
| Formation of the handle, `region` parameters, captures | Unchanged: a pointer to the header. | `fb_region` (37 tests) |
| Begin in a slot, slots distinct, in the entry block, bound of eight | `arenas_in_frame`, `Rvalue::ArenaBegin` | `arenas_begin_in_the_frame_up_to_their_bound` |
| First block inside the storage, nothing outside it written, blocks of its own after it, all of them freed and the storage not | `align_rt_arena_begin_frame`, `Arena::open`, `align_rt_arena_end` | `arena_in_a_frame_keeps_to_its_storage_and_frees_the_rest` |
| Storage which is null, unaligned, short, negative | Falls back to an arena of its own | `arena_in_a_frame_without_room_for_a_header_gets_storage_of_its_own` |
| Reset, and the same slot begun again | `align_rt_arena_reset`, recorded size | `arena_in_a_frame_returns_to_its_first_block_on_reset_and_reuse` |
| An arena of its own: one allocation, first block, freed at its end | `align_rt_arena_begin` | `arena_of_its_own_keeps_one_allocation_and_its_first_block`, `arena_blocks_grow_from_the_header_to_the_cap` |
| `return`, `?` with and without an error, the end of the block | Unchanged MIR | `arenas_in_the_frame_end_on_every_path_and_grow_out_of_it`, which counts the 26 ends in the IR of its fixture, and `named_and_anonymous_arenas_keep_the_same_return_and_question_cleanup` |
| A recursion of 3,000 calls, a block in a loop, a block inside a block, ten blocks | One slot per call | the same driver test: `kept` and `nested_kept` read a text which the runtime wrote into the block after the call below and after the inner block; the slots of one function are distinct in `arenas_begin_in_the_frame_up_to_their_bound` |
| A first block which fills exactly, by one request more, by 100,000 | Shared cursor of plan 395 | the runtime test above for every size; `grown` of the driver test reads the first text after 5,000 more |
| A named arena passed to a function | The callee allocates through the handle | the same driver test, `fb_region` |
| Generic instances, lifted closures, units compiled alone | The slot belongs to the function which holds the block; no ABI between functions changes | the 121 driver targets |
| Resources of an arena (file views, document nodes) | Released before the header is dropped, in both kinds | existing owners of `release_resources` |
| Declaration | No `noalias`, no `captures`, no memory claim; registry, golden and ledger | `runtime_abi_registry_is_complete_and_unique`, the declaration golden |
| Allocation parity | No call of the allocator and no block of its own for an arena which stays in its first block; every block of its own is freed at the end | the runtime tests above: the count of live blocks in every build, the calls of the allocator under `alloc-count` |

`align_rt_arena_alloc` keeps `noalias` on its result. A pointer into the first block now
lies in an `alloca` of the caller, so the result is not disjoint from every object the
caller can name. The attribute is kept because three things hold together, and it must go
if one of them stops holding:

- generated code names the slot where it is made and where the arena begins, and neither
  reads nor writes it (`arenas_begin_in_the_frame_up_to_their_bound` counts the uses);
- the bodies of the arena functions are not visible to LLVM, since only pure scalar and
  argument-reading functions are admitted to the merged runtime, so no access of the
  runtime through the slot is ever beside an access through an allocation;
- LLVM does not move an access through an allocation past `align_rt_arena_end`, as it
  could not while the first block was freed there.

A function with a block can no longer be the source of a tail call marked by LLVM after
the begin, since the slot escapes; Align promises none.

## Limits

A frame grows by 256 bytes for each of at most eight blocks of its function, used or not.
A recursion through a function with a block reaches less deep by that much per call.

The handle of the arena of plan 395 had 176 bytes in its first block and now has 168: the
header records the size of the first block and where it lies.

## Decision

Keep. Apple M1, release build, ns for one block, best of five runs, the builds
alternating.

| Block | Before | After |
| --- | ---: | ---: |
| Empty | 16.6 | 3.8 |
| One `heap.new` | 19.4 | 7.6 |
| `to_array` of 16 `i64` | 21.7 | 8.6 |
| `clone` of 5 bytes | 29.4 | 17.5 |
| A builder of a short text | 37.1 | 25.3 |
| A template | 39.1 | 27.0 |
| `json.encode` of three integers | 58.9 | 46.8 |
| `json.doc` of 7 bytes | 58.7 | 45.9 |
| One block inside another | 59.1 | 34.9 |
| 10 `heap.new` | 54.1 | 42.1 |
| `to_array` of 24 to 60 `i64` | 74.5 | 62.0 |
| 100 `heap.new` | 420.5 | 404.2 |

A template for each of 1,000 records, each in a block of its own, takes 31.3 us instead of
43.9 us.

Slots of 512 and 1,024 bytes were measured too. They take `to_array` of 24 and 40 `i64`
from 62 ns to 10 and 14 ns, and 1,024 bytes also 60 and 100 of them to 19 and 28 ns: the
first block of its own costs about 50 ns. They are not taken here, because every frame
with a block would grow by that much. A larger slot for a function which is on no cycle of
calls is a separate decision.
