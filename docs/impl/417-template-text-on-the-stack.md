# The text of a template begins on the stack

A template and `json.encode` build their text in a builder whose header is a slot of the
frame, and whose bytes were allocated: 32 at the first write, then doubled. A text of 60
bytes was an allocation and a reallocation; a template in an arena then copied its bytes
into the arena and freed them. In a template of 25 bytes with two integers the allocator
took 41 % of the samples, in a record of three integers encoded as JSON more than half.

## Rule

| Boundary | Rule |
| --- | --- |
| Storage | The entry slot of a template is its 64-byte header followed by 256 bytes. `align_rt_builder_init_stack` and `align_rt_json_builder_init` take the count of those bytes as a fourth argument, and the text begins there. A builder of a local, and any header with a count of zero, is as before. |
| One slot | Between the initialization of a template and its finish the generated code calls only the writers of that builder: no user code and no other template. The templates of a function are therefore never live together, and share one slot. Before, each had 64 bytes of its own. |
| Growth | The first write which does not fit allocates as before, twice the storage or what is needed, and moves the text there. From then on nothing differs. |
| Arena finish | Copies the text into the arena, as before. A text which fits its storage was never allocated. |
| Owned finish | An allocated text is transferred as before. A text still in its storage is copied into an allocation of exactly its length, which is the only one it ever had. An empty text owns nothing. |
| Limit | A bounded `json.encode` takes no more of the storage than its limit, so its capacity never exceeds the limit and still answers for it. A negative limit fails at once and takes none. |
| Never | The storage is not freed, not reallocated, and no finished text points into it. |

## Closure matrix

`BuilderBuf.borrowed` says that the pointer addresses storage of the caller. It is set only by
`in_storage`, and cleared by the one growth which leaves the storage.

| Cell | Implementation | Owner |
| --- | --- | --- |
| Construction, unbounded | `in_storage` where no capacity above the storage is asked for | `builder_storage_admission`, `builder_storage_holds_text_until_outgrown` |
| Construction, bounded | Capacity is the smaller of storage and limit; a failed builder takes none | the same, with limits of 0, 1, below, at and above the storage |
| Refused JSON admission | Null output, misalignment, an unknown mode, a limit in mode 0, a negative count, a count no object can have: null, with the bytes untouched | `builder_storage_admission` |
| Every writer, across the end of the storage | All of them reserve through `reserve_with_slack` and `grow`; none holds the pointer across a reservation | `builder_storage_is_left_by_every_writer`: thirteen writers, each begun with from no room to one byte more than it needs |
| Growth out of the storage | Allocate, copy the initialized bytes, clear the flag | text and allocation events in `builder_storage_holds_text_until_outgrown` |
| Sticky failure of a limit | Fails without growing; the storage stays as written | the same, pieces of 1, 7, 40, 96 bytes and one write |
| Arena finish | `builder_finish_value` copies, then drops without a free | the same: the view lies outside the slot, no allocation event for a text which fits |
| Owned finish | `into_raw_parts` copies exactly the text | the same, and `builder_storage_owned_text_is_exact` for the requested bytes |
| Failed JSON finish, unfinished Drop | `Drop` frees only an allocation | the same: one free for an allocated text, none for a borrowed one |
| Bytes after the storage, and after the limit within it | Capacity is never above either | a guard after the slot and the unused storage are compared in every case |
| Shared slot, `if`, `match`, `?`, loops | A template is initialized and finished in one run of generated code; the limit of `json.encode` branches between them and joins before the finish | `gen_template` refuses to begin a template while another holds the slot, so a lowering which nests them fails to compile the first program that does; `internal_template_builders_always_use_stack_headers`; the 121 driver targets, which build templates and encode JSON in every such position |
| The count passed is the count the slot has | 256 for the slot of the templates, zero for the header of a local builder | `builder_storage_counts_match_their_slots` |
| Output of a JSON finish inside the slot | Refused before anything is written, also where it lies in a text still in the storage | `builder_storage_refuses_an_output_inside_it` |
| Per-unit and whole-program compilation, cache | Both signatures change with the compiler; the cache key holds its build identity, and `alignc` refuses a runtime which it was not built with | `runtime_abi_registry_matches_checked_in_declaration_golden`, the ABI ledger |
| Allocation accounting | The copy of an owned text is counted as the growth of a builder is, by `align_rt_realloc` | `builder_storage_owned_text_is_exact` |

The allocation events and the requested bytes are counted only with the `alloc-count` feature:
`scripts/cargo.sh test -p align_runtime --lib --features alloc-count -- builder_storage`.
Without it the same tests compare the text, where it lies and the bytes around it.

Not changed: a `builder` of a local keeps its 64-byte header and allocated text, and a
builder which crosses a call stays boxed. Both would need storage which lives as long as
the value, and one slot for each.

The frame of a function with a template is 256 bytes larger where it has one template, and
smaller where it has more than five. That holds also where the template is only reached on
an error, so a recursive function which has one reaches less deep on the same stack.

## Decision

Keep. Apple M1, release build, best of 10 runs, the versions alternating.

| Case | Before | After |
| --- | ---: | ---: |
| `json.encode` of a record of three integers, 59 bytes | 100 ns | 72 ns |
| `json.encode` of a chat request of 4 messages, 390 bytes | 411 ns | 276 ns |
| Template of 25 bytes with two integers, in an arena | 52.2 ns | 40.0 ns |
| The same without an arena | 52.2 ns | 40.4 ns |
| The same in an arena of its own | 69.6 ns | 55.8 ns |
| `json.encode` of 100 records, about 6 kB | 13.1 us | 12.9 us |
| `json.encode` of 1,000 records, 33 kB | 47.9 us | 48.0 us |

Decoding did not move. What is left of the short template is the calls of its writers, the
copies of a few bytes each, and in the last case the arena, which allocates its header and
its first block.
