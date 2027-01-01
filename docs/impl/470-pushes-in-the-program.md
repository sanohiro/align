# Pushes in the program

Candidate 6 of the [survey](468-survey-of-generated-code.md#6-records-into-an-array_builder), for all elements and not for
records alone.

A push of a scalar was in the program while there was room ([plan 70](70-runtime-boundary-effects-plan.md)). It read the
handle for each element again. A push of a record or a text, and every push into a builder of an arena, was a call which
copied the element out of memory: 15 to 19 cycles, where a `Vec` of Rust takes 4 to 5.

Rust [stores the element behind the last one and calls only to
grow](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/alloc/src/vec/mod.rs#L1035-L1050),
whatever its size. Go [does the same for `append` and has the new slice in
registers](https://github.com/golang/go/blob/371ba8d4f3f1af045923d00f53984f48568b7818/src/cmd/compile/internal/ssagen/ssa.go#L3920-L3995).

## Rule

1. **Puts and pushes are one operation.** An owner is an address, a number of taken places and a number of places. If one
   is free, the element is stored at `address + taken * stride` and the number moves. Otherwise the runtime grows the
   owner, counts, and returns the place, which the program fills. The runtime never sees an element, so one function
   serves all of them. `push_bytes` and `push_str` are gone.
2. **A loop has a cursor for a builder** as for a buffer ([plan 469](469-puts-in-the-program.md)), under the same
   conditions. `len()` and reads of elements do not refuse it.
3. An element of up to 16 bytes is stored on both paths. A larger one is stored once behind them, which saves code.

## A builder of an arena

It keeps its elements in chunks and joins them in `build()`. Its address is the start of the last chunk less the places of
the chunks before it. So `address + taken * stride` is right with one number for all chunks, and the program does not have
to know which kind of builder it has. The address is made with `wrapping_sub` and is never read below the chunk.

A new chunk follows only a full one, so a chunk needs no length of its own.

## What a loop may do

A statement which the plan does not know refuses the loop. That was the case for `clone()`, and most loops which push
texts have one. The statements of texts, builders, arrays, arenas and JSON documents which do nothing but use their
operands are known now. Each has its fields written out in `named_slots`, so a new field does not compile before somebody
looks at it.

A new owner in the loop belongs to another slot, or the statement which stores it names the slot. It does not refuse the
others any more.

| Cell | Owner |
| --- | --- |
| Layout of both handles in runtime and compiler | `the_layout_of_a_handle_matches_the_runtime`, `scalar_push_fast_path_layout_matches_the_runtime` |
| One store and one call for each kind of element, one store behind both paths for a large one | `scalar_pushes_have_one_typed_fast_store_and_one_slow_call`, `texts_and_records_are_pushed_like_scalars` |
| Which loops have a cursor, with conditions, texts with `clone()`, arenas, an owner made in the loop | `a_loop_which_only_pushes_has_a_cursor` |
| Unknown statements before and after a push | the same |
| Nothing of the handle is read in the loop but after growth, for a put and for a record | `a_loop_reads_the_handle_before_it_and_after_growth_only` |
| Every kind of element through growth, heap and arena: widths, `bool`, `char`, texts, records with and without padding, `append` in between | `pushes_keep_every_element_through_growth` |
| Chunks of an arena, joined once, and after `append` | `region_array_builder_*` in `align_runtime` |
| Frames, transfer of ownership, unfinished builders, elements which own memory | `m12_array_builder`, `array_builder_transfer`, `fb_region`, `fixed_array_fields` |
| Refused allocations | `fallible_buffer`, unit tests of `align_runtime` |
| Declarations | `runtime_abi_registry_matches_checked_in_declaration_golden` |

Three mistakes were put in and found, each by a test of its own: a slot which another statement names, the address of a
chunk without the places before it, and a length which is read from the handle for each element.

## Measurements

Cycles for an element, `bench/areas`:

| | Elements | Before | Now | Rust |
| --- | ---: | ---: | ---: | ---: |
| Records of 16 bytes | 4,000 | 14.96 | 4.22 | 4.72 |
| | 16 | 30.9 | 21.5 | 17.2 |
| Three of four numbers | 4,000 | 5.84 | 2.28 | 2.32 |
| | 16 | 23.1 | 20.1 | 17.3 |
| Records into an arena | 4,000 | 19.3 | 2.79 | 4.10 |
| | 16 | 30.4 | 15.2 | 17.3 |

Loops which push a number for each element are vectors as before, 0.2 of the time of Rust. Puts are the same as with plan
469.

Real programs, before and after in the same run:

| Workload | Instructions | Cycles |
| --- | ---: | ---: |
| align-voice, sampling | -6.9 % | -1.6 % |
| align-llm, tokenizing code and Japanese, text of tokens | -0.8, -0.9, -0.9 % | within noise |
| All others | -0.3 to +0.5 % | within noise |

`to_bytes` of align-media takes 6.6 % more cycles with the same number of instructions. Its loop is the same but for one
register, and lies at another address.

What the programs write is the same.

**The price is code.** Machine code of align-llm +0.8 %, align-pipeline +0.1 %, the programs of align-media and
align-voice +0.2 and -0.1 %. Together with plan 469 a build of align-llm from nothing takes 1.8 % more instructions. Its
time, and builds after a change or without one, cannot be told apart from before. Nothing changes for align-pipeline.

Not measured: x86-64 and Linux.

## Left

- Sixteen elements in the heap are 1.2 times slower than Rust. Why was not looked into. The runtime initializes the
  header of a builder in a call, which Rust does not need.

## Review

An independent reader compared 594 generated programs and some written by hand in all profiles with the compiler before
plan 469, under a checking `malloc` and `leaks`. No program differed. Four findings:

| Finding | Fix |
| --- | --- |
| A record with a long inline array was stored as one value, which LLVM takes apart: with 256 numbers and a text the function had 2,340 bytes instead of 596 and took 2.3 times the instructions to compile, with 2,048 numbers seconds | A value above 64 bytes waits in a slot and is copied as a block, 640 bytes and 1 % more instructions. A push of 96 to 504 bytes takes the same time as with the stores, 23 % less than before this plan. `texts_and_records_are_pushed_like_scalars` and `pushes_keep_every_element_through_growth` have such a record now |
| The ABI ledger gave old numbers of its rows in seven places | They stand in its head only |
| Plan 469 described the call for growth as it was, and named a test which is gone | Corrected |
| The comment of `Rvalue::ArrayBuilderPush` described the old call | Corrected |
