# Filtered bytes in blocks

Candidate 19 of the [survey](468-survey-of-generated-code.md#19-filtered-bytes-and-i32-in-vectors). `bytes.where(p).to_array()` has no branch since
[plan 484](484-filtered-arrays-without-branches.md), but it asks one byte after another: where the next one goes depends on the answer.

## Rule

A loop over the elements goes in blocks of 64. For each block one loop writes the values and, as a byte of zero or one, whether each is kept, to the
frame. LLVM computes that in vectors. Then `align_rt_keep_bytes` moves the kept ones together: a table says for each choice out of eight bytes which ones they
are, and one instruction moves them. What is less than a block goes one by one as before.

This is so if

1. plan 484 writes the loop without branches, for `to_array`, `sort`, `sort_by_key`, `sort_by` and `par_map`, also for the part of each thread, but not for `scan`,
2. the elements of the new array are `u8` or `i8`,
3. those of the source are numbers or characters of at most four bytes, in an array or a slice, and not fields, columns, chunks or pairs,
4. all callables compute numbers and nothing else, as [plan 473](473-any-and-all-stop-early.md) says it: no division, table, text or loop, and
5. the length is not a constant below 64.

Eight bytes are written at a time, also where fewer are kept. They end at the latest where the last of the eight would go if all were kept. So nothing is written
behind the room for the elements looked at, and a source which gives its memory to the result has been read up to there. Without SSSE3 an x86-64 processor moves one
after another.

## Closure

| Cell | Owner |
| --- | --- |
| All choices out of 16, counts 0 to 80, 128 and 200, nothing written outside | `the_kept_bytes_stand_together_in_their_order`. Also run for x86-64 under emulation, with SSSE3 |
| Which loops | `bytes_are_filtered_in_blocks` |
| The same elements: lengths 0 to 200, none to all kept, `u8`, `i8`, from `i32`, `f32` and a field, two `where`, a `map`, every terminal, parts of several threads, an arena, a source which gives its memory away | `filtered_bytes_are_the_kept_ones_in_their_order` |
| The call in MIR | `RuntimeKey::KeepBytes` in the check of the producer, the row of the [ledger](20-runtime-abi-ledger.md) |

All unit tests of `align_mir`, `align_codegen_llvm` and the runtime pass, and 80 files of driver tests.

## Measured

Apple M1, cycles for one byte of a text of 4,000 bytes:

| | Before | Now | C, without a branch | Rust |
| --- | ---: | ---: | ---: | ---: |
| `c >= 97` | 1.02 | 0.42 | 1.02 | 2.80 |
| `c != 32`, then `c ^ 32` | 1.02 | 0.43 | 1.02 | 2.91 |
| One of five characters | 1.33 | 0.54 | 1.45 to 1.83 | 1.68 |
| Letters and `_`, 100,000 bytes | 1.22 | 0.50 | | 4.53 |

By length, with new random numbers each time:

| | 16 | 64 | 100 | 1,000 | 50,000 |
| --- | ---: | ---: | ---: | ---: | ---: |
| From `i16` | 3.2 → 3.2 | 1.5 → 1.0 | 1.3 → 1.0 | 1.1 → 0.6 | 1.0 → 0.5 |
| From `i32` | 6.9 → 6.9 | 2.9 → 2.4 | 2.4 → 2.1 | 1.8 → 1.3 | 1.3 → 0.8 |
| From `f32` | 3.9 → 4.3 | 1.9 → 1.3 | 1.7 → 1.4 | 1.3 → 0.8 | 1.2 → 0.6 |
| `u8`, a product of `i64` in the question | 3.6 → 3.6 | 2.1 → 1.5 | 1.8 → 1.5 | 1.4 → 1.0 | 1.3 → 0.9 |
| `u8`, eight operations on bytes | 5.0 → 5.0 | 3.3 → 1.1 | 3.1 → 1.7 | 2.8 → 0.7 | 2.7 → 0.5 |
| `u8`, a question in `f64` | 3.4 → 3.4 | 1.7 → 2.0 | 1.5 → 1.7 | 1.1 → 1.4 | 1.1 → 1.3 |

The last row is the price. A byte as an `f64` takes an eighth of its vectors.

No real program has such a loop. Times on x86-64 are not measured.

## Rejected

A trial in C with blocks of 64:

| Elements | Why |
| --- | --- |
| `i32` with one comparison | 1.00 → 0.89 cycles, and 1.03 → 1.35 for 20 elements |
| `i64` | 1.00 → 1.10 |

## Left

Each such pipeline has 128 bytes in the frame, without a bound for a function. That is as much as sixteen numbers.

`i32` with several comparisons: 2.1 → 1.3 in the same trial.
