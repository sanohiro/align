# The text of a local builder on the stack

A local `builder` which does not escape has its header in the frame
([plan 358](358-fused-builder-headers.md), [plan 375](375-builder-header-operand-audit.md)),
and its text began as an allocation of 32 bytes which grew by doubling. A text of 200 bytes
written in small pieces was four allocations and three copies before the finish. [Plan 417](417-template-text-on-the-stack.md)
gave the runtime a text which begins in storage after the header; only templates used it.

Of 680 functions with a `builder()` in Align and its five consumers 604 have one, 42 have two
and the largest number is nine.

## Rule

| Boundary | Rule |
| --- | --- |
| Which builder | One whose header is in the frame and which names no capacity. MIR passes the constant zero for it. |
| How many | The first eight of a function, in the order of their slots. Each has 256 bytes of its own, so that is at most 2 KiB more of a frame. |
| A named capacity, also one which the compiler derives from a run of writes that ends in the finish | As before: a buffer of that size, which the string takes over without a copy. |
| `array_builder`, a builder which crosses a call | As before. |

## Closure matrix

| Cell | Implementation | Owner |
| --- | --- | --- |
| Which slots | `stack_header_plan` decides it after the slots are final, from the definition which the slot stores; a slot with a second store is boxed already | `builder_storage_counts_match_their_slots`: with and without a capacity, nine builders, of which the last slot goes without, an array builder beside them |
| The slot has the bytes which are passed | One function, `header_storage`, gives both numbers | the same, line by line |
| Text leaves the storage; finish; drop; failure | Runtime of plan 417 | the `builder_storage_*` tests of the runtime; `builder_storage_in_the_frame_matches_a_boxed_builder` for twelve lengths around the ends of 256 and 512 |
| `bytes()` and `len()` of a text in the storage | They read the pointer and the length of the buffer. A view does not outlive its builder or a write to it: `alignc` rejects each of the four ways to try | the same, reading after every write; `builder_bytes_each_write_ends_only_its_own_views`, `builder_bytes_move_finish_replacement_and_escape` |
| Loops | The slot is initialized again only after the builder of the previous iteration was finished or dropped, as its header is | the same and `stack_headers_across_fallible_loops` |
| Early return and `?` | The builder is dropped in place; storage is not freed | the same, a builder abandoned at every length, with no requested bytes live at the end |
| Recursion | Each call has its own frame | the same, 201 calls deep |
| Per-unit compilation, artifacts, interfaces | A decision of code generation within one function. No MIR, ABI or interface change | the 121 driver targets |

## Decision

Keep. Apple M1, release build, best of six runs, the versions alternating.

| Case | Before | After |
| --- | ---: | ---: |
| Five words with separators, 40 bytes | 88.3 ns | 60.9 ns |
| 25 words, 200 bytes | 354.4 ns | 238.4 ns |
| 50 words, 400 bytes | 662.1 ns | 443.7 ns |
| 500 words, 4,000 bytes | 4.84 us | 4.64 us |
| Sixteen digits one by one | 84.8 ns | 77.5 ns |
| A name, two integers and two signs, 15 bytes | 40.2 ns | 38.4 ns |
| `builder(64)` | 26.8 ns | 26.7 ns |

Rejected: 128 bytes, with which 200 and 400 bytes took 247 ns and 532 ns; and storage for a
builder with a named capacity, whose finish then copies: 30.2 ns instead of 26.7 ns.

A recursive function with a builder reaches less deep on the same stack by 256 bytes for
each call and builder.
