# Short texts in the program

Candidate 7 of the [survey](468-survey-of-generated-code.md#7-write_char-in-the-program), for literals too: the consumers write no
characters, but align-llm alone 3,100 literals, all but 169 of them of up to 32 bytes.

Every write into a `builder` was a call: 7.5 cycles for a character, where Rust takes 1.5 to 5. Rust [reserves, writes and counts in
the program](https://github.com/rust-lang/rust/blob/20ddd01716a87c0fcf06ae4752d85a4abc15bcdf/library/alloc/src/string.rs#L1460-L1470), and
[calls only to grow](https://github.com/rust-lang/rust/blob/20ddd01716a87c0fcf06ae4752d85a4abc15bcdf/library/alloc/src/raw_vec/mod.rs#L677-L705).
A buffer and an `array_builder` do so here since plans [469](469-puts-in-the-program.md) and [470](470-pushes-in-the-program.md).

## Rule

1. `write_char` and `write` of a literal of 1 to 32 bytes check the room and store. A character of which only the program knows
   when it runs that it has more than one byte, and what does not fit, goes to the runtime. The literals of a template and of `json.encode` are written the same way. The room of a bounded encoder never
   passes its limit, so the program need not know the limit.
2. A loop has a [cursor](469-puts-in-the-program.md) for a builder under the same conditions as for a buffer. What the runtime writes does
   not refuse one any more, for all three owners: `write_int`, `write` of any other text, `append`, `append_filled`.
3. **Where the runtime writes, the length goes in and out in registers.** The functions `align_rt_builder_write*` and `align_rt_json_builder_write_*` take the length
   as their last argument, and return the length after the write. `align_rt_json_encode_object` and `align_rt_builder_pop_comma` do not: the
   length is read from the header after them. `append` returns it as well, for a cursor. The header is right at every moment, but nobody
   reads the length from it.
4. The length of all three owners is not beside their address or their room.
5. Two adjacent texts, and a text, a number and a text, are no longer one call.

## Why the length is not read

With 1 and 2 alone a loop which writes a literal and a number got slower, 6.2 to 7.3 ns. A write ends with a store of the length, and
the next one began with a load of it: the time of that round trip is the time of the loop, whatever else is saved. LLVM made it worse with
one load for two words, the length and the room behind it. Such a load cannot take its bytes from the store before and waits until that
one is in the cache.

Rule 4 alone ends the double loads, but not the chain: 9.2 ns. The same loop in C with the length in registers took 5.

Then the batches lost their reason. They saved a call, and each of their pieces read the length of the one before. In registers three
calls are faster than one, also for texts which are not literals.

## Closure

| Cell | Owner |
| --- | --- |
| Which loops have a cursor: literals at the limit and above, all writes of the runtime, conditions, two builders, a loop inside, a builder which something else may touch | `a_loop_which_only_writes_has_a_cursor`, `a_loop_which_only_puts_has_a_cursor`, `a_loop_which_only_pushes_has_a_cursor` |
| One call for each write, where there is no room | `a_short_text_calls_the_runtime_only_without_room` |
| Nothing reads the length of the header in a loop | `a_loop_of_writes_keeps_the_length_in_a_register` |
| The same text: literals of 1 to 34 bytes behind 0 to 280 taken ones, so with room, without and at the end of the frame, in a loop and outside; characters around each change of width | `writes_give_the_same_text_with_and_without_room` |
| Every limit of a bounded encoder | `literals_keep_the_limit_of_an_encoder` |
| Puts and pushes between appends, in the heap and in an arena, a buffer which appends itself | `puts_write_the_same_bytes_with_and_without_room`, `pushes_keep_every_element_through_growth` |
| Each function returns the length which it leaves in the header | all unit tests of the writers, through `pushes_in_tests` |
| Layout and declarations in compiler and runtime | `the_layout_of_a_handle_matches_the_runtime`, `runtime_abi_registry_matches_checked_in_declaration_golden`, `scripts/test-runtime-abi-exports.sh` |

All unit tests of `align_runtime`, `align_mir` and `align_codegen_llvm` pass, and 28 driver tests around buffers, builders, templates, JSON
and logs. Two of them had failed before and are repaired: the inventory of the exports did not know the ten sorts of [plan
474](474-integers-sorted-by-the-runtime.md), and the source of `owned_json_encoders_read_the_record_where_it_is` did not compile.

## Measured

Apple M1, cycles for one element, for 16 or 100 and for 4,000 elements:

| | Before | Now | Rust |
| --- | ---: | ---: | ---: |
| One character, in turn from a text | 8.1, 7.5 | 1.7, 1.3 | 5.2, 1.5 |
| Characters of a slice | 7.6, 7.6 | 2.1, 1.7 | 6.4, 2.5 |
| Escape two of the characters | 7.5, 7.6 | 2.9, 2.9 | 6.6, 3.4 |
| Words with a separator | 21.7, 24.4 | 13.0, 13.1 | 47.7, 27.0 |
| Numbers with a separator | 16.7, 14.6 | 10.8, 8.0 | 64, 59 |
| A row of names, numbers and texts | 54.8, 52.3 | 20.2, 22.5 | 90, 63 |
| `template` with a number and a word | 92.5, 98.2 | 70.1, 78.2 | 202, 224 |
| Pieces of one to three characters | 4.9, 4.3 | 4.6, 4.0 | 6.2, 2.6 |

Nanoseconds for one write in a loop: a literal of 12 bytes 3.3 → 1.2, 24 bytes 4.0 → 1.7, 32 bytes 4.7 → 2.3; a literal of 24 bytes and a
number 6.0 → 4.3; a text, a number and a text 10.3 → 7.7; two texts 5.3 → 4.7. Puts and pushes take the time they took.

The real programs write the same, and take the same time: none of the workloads builds much text.

**The price is code.** Machine code of align-llm +2.7 %, align-pipeline +1.6 %, align-media and align-voice +0.1 and +0.3 %. A build of
align-llm from nothing takes about 1.7 % more instructions. Its time cannot be told apart.

Not measured: x86-64 and Linux.

## Rejected

| Trial | Why |
| --- | --- |
| No cursor where the runtime writes at every turn | Without rule 3 a literal and a number were a little faster so, and a row of names and numbers took 40 cycles in place of 22. With it there is no difference |
| Literals of up to 16 bytes only | 24 bytes 1.7 → 4 ns. It would save 0.4 % of the code of align-llm |
| Batches for texts which are no literals | 10.3 ns against 7.7 |
| The runtime for functions which are [cold](../../crates/align_mir/src/cold.rs) | No program has a literal there |
| The new length from the program behind a put which grew | LLVM adds up once for both paths, and the fast one jumps there: 0.1 cycles for each put |

## Left

- The header of a template could begin in the program. Then LLVM knows that the first literal has room.
- Pieces of one to three bytes which are no literals, with [candidate 16](468-survey-of-generated-code.md#16-append-of-short-texts-to-a-buffer).

## Review

One independent reader found no wrong text, no memory error and no error in the ABI.

| Finding | Correction |
| --- | --- |
| `write` of other texts than literals from 65 bytes on took up to 1.4 times as long as before: the length is returned, so the copy is no jump at the end any more | Texts of up to 256 bytes are copied without a call. 100 bytes 14.6 cycles before this plan, 15.7 with it, now 10.6; 200 bytes 22.6, 23.6, 16.0. Behind a literal and before a character 100 bytes 35 to 19 |
| A loop which only appends stored the length twice, once in the runtime and once in the program | The program stores it only behind the writes of a builder, whose next write needs it in a register. 400 bytes 39 to 35 cycles, shorter ones as before |
| Documents 24, 47, 454, `string.md` and the open questions described the functions before this plan | Corrected or marked |
| Rules 1 and 3 said more than holds | Corrected above |

The real programs give the same output, with -0.4 to +0.2 % instructions: few of their texts are that long.

`bench/string_builder/kernel.align` compiles with no version of this branch, because `reduce` takes no owned accumulator. That is older than this
plan and left.
