# `put_*` in the program

Candidate 1 of the [survey](468-survey-of-generated-code.md#1-put_-in-the-program).

Each `put_*` was a call of the runtime which read and wrote the handle of the buffer in memory: 8.5 to 11 cycles for an
element, where a `Vec` of Rust takes 1.5 to 2.4.

Rust [compares length and capacity and stores in
place](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/alloc/src/vec/mod.rs#L1035-L1050),
with the growth in a function of its own. Go [keeps pointer, length and capacity in
registers](https://github.com/golang/go/blob/371ba8d4f3f1af045923d00f53984f48568b7818/src/cmd/compile/internal/ssagen/ssa.go#L3920-L3995)
and reads them again only where it grows.

## Rule

1. **A put is in the program.** If the bytes fit, they are stored behind the last one and the length moves. Otherwise
   `align_rt_buffer_put` is called; it grows the buffer, counts them and returns their place
   ([plan 470](470-pushes-in-the-program.md); it wrote them itself before). `len()` and `bytes()` are loads.
2. **A loop which only puts has a cursor** (`align_mir::cursor`). Address, length and room are loaded where the loop is
   entered and again after a put which has grown the buffer. In between they are in registers. Each put still writes
   the length into the handle, so the handle is right at every moment and nothing is owed at an exit.

The outermost loop which qualifies for a buffer has the cursor. It qualifies if its body names the slot of the buffer
only for `put_*`, `len()`, `bytes()` and `capacity()`. A call which borrows the buffer, `append`, a new buffer in the
slot, a drop and every statement which the plan does not know keep the plain put of rule 1. The plan reads the MIR and
does not change it. Since [plan 483](483-short-texts-in-the-program.md) `append` returns the length and refuses no cursor.

The cursor is sound because the handle in the slot is the only name of the buffer. While the loop may write it, no view
and no other borrow of it is valid, and a call which gets it names the slot.

## The handle

A handle had two lengths: the number of its bytes and a window for reads, which a put had to raise as well. The window is
now raised lazily: `Buffer::window` is the larger of both, and `storage_mut`, without which nothing becomes shorter,
writes it down first. The fields are private, so no part of the runtime can pass that by.

The handle and the bytes are two allocations. The accesses of a put, `len()` and `bytes()` carry TBAA tags which say so,
with a root of their own, so they say nothing about any other access. The cursor does not need them: it lives in slots
of the frame whose address nobody has. They save loads of the room between puts without a cursor.

| Cell | Owner |
| --- | --- |
| Layout of the handle in runtime and compiler | `the_layout_of_a_handle_matches_the_runtime` |
| Which loops have a cursor: widths, conditions, exits, loops in loops, two buffers, `len()` | `a_loop_which_only_puts_has_a_cursor` |
| Which have none: `append`, a borrow by a call, a new buffer, a buffer made in the loop | the same |
| A statement which names the slot, alone | the same |
| No load and no call while there is room; one call for growth | `a_loop_reads_the_handle_before_it_and_after_growth_only` |
| Bytes of all widths in both orders, without room, with some, with exactly enough, and with more | `puts_write_the_same_bytes_with_and_without_room` |
| The window of a read after puts of the program | `a_read_after_puts_has_the_whole_window` |
| No growth where the room was reserved, refused allocations, C functions beside it | `fallible_buffer` |
| Small buffers in the frame | `byte_storage` takes them before this rule; `bytes_ops` |
| Readers, HTTP, crypto, sockets and `pread` with the private fields | unit tests of `align_runtime` |

Three mistakes were put in and found: no reload after growth, a window which is not raised first, and a slot which is
admitted although another statement names it.

## Ledger of the review

One independent reader inspected the first commit, compared 1,222 generated programs and 121 more under other profiles
with the compiler before, and found no wrong result. Three findings of the lowest class:

| Finding | Closed by |
| --- | --- |
| The test for "no load while there is room" looks at the block of the store only, not at the test for room before it | [Plan 470](470-pushes-in-the-program.md), whose version of the test looks at the whole loop |
| [Plan 70](70-runtime-boundary-effects-plan.md) still refuses a fast path for `put_u8`; three plans name `BufferStorage::with_mut`, which is gone | Notes and names in plans 37, 70, 102 and 310 |
| The TBAA tags do not keep the cursor, as this document said | The text above and the comment |

## Measurements

Cycles for an element, `bench/areas`, 4,000 elements into a buffer without room at first:

| | Before | Now | Rust |
| --- | ---: | ---: | ---: |
| `put_u8` | 8.54 | 1.60 | 1.68 |
| `put_i32_le` | 9.70 | 1.99 | 2.02 |
| `put_f32_le` | 9.71 | 1.94 | 2.02 |
| `put_f64_be` | 10.95 | 2.35 | 2.39 |
| `put_u8`, room reserved | 9.04 | 1.29 | 1.53 |

For 16 elements a buffer is 1.2 to 2.1 times slower than Rust: its handle is on the heap.

Real programs, before and after in the same run, instructions and cycles:

| Workload | Instructions | Cycles |
| --- | ---: | ---: |
| align-media, `normalize` | -72.5 % | -72.2 % |
| align-media, `to_bytes` | -62.8 % | -61.7 % |
| align-media, `blend` | -63.6 % | -60.1 % |
| align-media, noise | -42.4 % | -19.6 % |
| align-media, finishing | -18.8 % | -16.4 % |
| align-media, guides, PNG, small PNG | -1.5, -2.7, -1.7 % | -1.9, -2.6, 0 % |
| align-voice, WAV | -46.1 % | -36.6 % |
| align-voice, sampling | 0 % | 0 % |
| align-llm, tokenizing code and Japanese | -4.2, -3.8 % | -1.5, -3.5 % |
| align-llm, text of tokens | -8.4 % | -7.3 % |
| align-llm, `--index`, sampler, `--select-tests` | -0.8, -4.0, -3.0 % | -1.1, -2.9, -2.7 % |
| align-llm, `--model-ir`, `--inspect-gguf` | -9.5, -9.8 % | -0.1, +0.5 % |

Machine code: align-llm +0.13 %, align-pipeline the same, the programs of align-media and align-voice -0.14 and
-0.03 %. What the programs write is the same.

Not measured: x86-64 and Linux. The three fields are the first ones there too.

## Left

- The test for room stays in the loop, so it has no vectors: 0.42 ns for an element in a C model against 0.18 ns with
  one test before the loop. That needs a second form of the loop, as [candidate 2](468-survey-of-generated-code.md#2-loops-of-wide-reads).
- `array_builder.push` and `write_char` can have a cursor in the same way.
