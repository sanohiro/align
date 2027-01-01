# Survey of the generated code beside C and Rust, and candidates in order

The second survey of the [optimization loop](optimization-loop-handoff.md#how-the-loop-goes), and the first for
[what counts since 2026-12-31](optimization-loop-handoff.md#what-counts): the speed of the generated programs, `core`
and the code of the language before all else.

## Baseline

2026-12-31, Apple M1, macOS 27.2, `release` at the portable floor, compiler and runtime of `96f86aad`. 253 cases of
[`bench/areas`](../../bench/areas/README.md) in cycles for one element, beside `clang -O2` 22.1.8 and `rustc -O` 1.96.1:

```bash
python3 bench/areas/run.py --alignc $ALIGN_BENCH/toolchains/base2/alignc    # the baseline, two minutes
python3 bench/areas/run.py                                                 # the tree
```

The ratio is Align divided by the faster of the two controls, above 1 is slower. It is the mean over the long inputs
of an area. Short inputs of 16 elements are within 25 % of C, but for the rows which are named here.

| Area | Cases | Ratio | Where Align is slower | Where it is faster |
| --- | ---: | ---: | --- | --- |
| Pipelines over numbers | 92 | 0.91 | `any` with an early hit 26 to 200, sums of `i8` and `u8` as `i64` 3.3 to 3.9, `chunks` 1.2, a table by index 1.8 (as Rust) | `min` and `max` of floats, `where` and `sum` of floats 0.6, `any` without a hit 0.03 to 0.3 |
| `map_into` | 48 | 0.98 | nothing | clamped floats 0.6 |
| `to_array`, `scan`, `partition` | 13 | 0.99 | nothing | |
| `sort` | 18 | 2.6 | 100,000 elements 3 to 8, 1,000 1.1 to 1.6, texts 2.0 to 2.3 | |
| Arrays of records | 4 | 1.1 | `where` with `to_array` 2.7 | `where` and a field 0.4 |
| Columns, `group_by` | 6 | 0.9 | two `where` 1.9 to 2.9, `to_soa` 1.7 | `where` and a field 0.4, `group_by` 0.2 |
| Loops written by hand | 22 | 1.1 | rows of a matrix 2.6, clamped indices 2.2, a histogram 1.3 | |
| `vec`, `mask` | 6 | 1.25 | `sum_where` 2.4, `load` and `store` in a loop 1.5 | |
| Text | 19 | 0.6 | `contains` in short texts 2.1, `trim` 1.6, `<` of texts 1.3, `starts_with` 1.3 | searches 0.25 to 0.6, `split` 0.15 to 0.3, reading numbers 0.65, UTF-8 0.05 |
| `builder`, `template` | 4 | 0.8 | `write_char` 5.0 | numbers 0.25, `template` 0.4 |
| `buffer`, `bytes` | 8 | 4.5 | reads of four bytes in a loop 14 to 15, `put_*` 4.4 to 5.5, `append` 1.4 | |
| `array_builder` | 5 | 0.3 | records 3.7 | scalars 0.05 to 0.3 |
| Small arrays, arenas | 2 | 0.8 | | 0.7 to 0.9 |
| `par_map` | 4 | | 4,000 costly elements stay on one thread | a million costly elements 4.6 times as fast as one thread, cheap ones 2.8 times |

What was asked of the pipelines holds: a chain of stages is one loop without an array in between, each is as fast as the
loop in C, and each is vectorized for every width where C is. A lambda with variables around it leaves no call. The
exceptions are in the list below.

### Real programs

As in the [first survey](456-survey-of-real-programs.md#baseline), and the CPU work of align-media `3c5eeec` and
align-voice `524f132`, whose programs `apps.py` of the tools builds as well. Millions of cycles, compiler of plan 467:

| Workload | Cycles | Where they go |
| --- | ---: | --- |
| Finishing of a picture, 20 | 1,730 | `pow` 30 %, reads with checked and clamped indices 22 %, `put_*` 19 % |
| Guides, 40 | 400 | loads of headers through `borrow mut` |
| PNG, 100 and 100 small | 1,390, 1,200 | CRC of the program by a table of nibbles, compression |
| Noise, normalizing, bytes, blending, 100 each | 510, 710, 810, 840 | `put_*` about half |
| Sampling and WAV of align-voice | 270, 575 | one loop of floats; `put_*` |

### After plans 469 to 473

2026-12-31, the same machine, before 469 (`base2`) and after 473, in turns. The time of Align divided by the faster of C and
Rust, the geometric mean over all cases of an area, long and short:

| Area | Before | After |
| --- | ---: | ---: |
| Buffer | 2.86 | 1.08 |
| `array_builder` | 0.67 | 0.45 |
| Pipelines | 0.98 | 0.86 |
| `vec` | 1.07 | 1.00 |
| Columns | 0.88 | 0.85 |
| Builder | 0.68 | 0.64 |
| `sort` | 2.02 | 1.98 |

44 of 498 cases are faster by 10 % or more. Of nine which were slower by as much, two stayed so when they were measured again:
`pipeline_chunk_sums` with 4,000 numbers by 16 % and `texts_starts_with` by 15 %, both since plan 472. Functions like them have
the same loop with fewer instructions before it, so the address of the loop is the likely reason. That was not proved.

Real programs, cycles: align-media `normalize`, `blend` and `to_bytes` 59 to 64 % fewer, noise 20 %, finishing 16 %, guides 8 %, PNG the
same; align-voice WAV 30 %, sampling 7 %; align-llm text of tokens 7 %, tokenizing and the index 1.5 to 2.6 %. `version` and
`model_ir`, which run for some milliseconds, 3 % more with 0.1 % more and 9 % fewer instructions.

### After plans 474 to 479

2026-12-31, the same machine, before 469, after 473 and after 479, in turns, least of six rounds. New cases came in with the plans, so
the first two columns differ from those above:

| Area | Before 469 | After 473 | After 479 |
| --- | ---: | ---: | ---: |
| Pipelines | 0.94 | 0.84 | 0.73 |
| `sort` | 2.11 | 1.13 | 0.68 |
| Records | 1.03 | 1.03 | 0.96 |
| Columns | 0.84 | 0.85 | 0.74 |
| Text | 0.62 | 0.61 | 0.47 |
| `buffer` | 2.87 | 1.07 | 1.06 |
| `array_builder` | 0.67 | 0.45 | 0.45 |
| All 584 cases | 1.04 | 0.89 | 0.78 |

159 cases took 10 % more than the faster of C and Rust or worse before plan 469, and 88 do now. 62 cases are faster than after 473 by
10 % or more. Three which seemed slower stayed so when they were measured again, all with 16 elements: `map_into` with a predicate of
seven characters 0.58 → 0.77 cycles ([plan 475](475-lists-of-characters-in-pipelines.md#measured)), and `sort` and `sort_by_key` of
the same 16 numbers again and again 12.5 → 14.2 and 14.9 → 17.9 ([plan 478](478-elements-sorted-by-keys.md#measured)).

Real programs, cycles: the index of align-llm 6 % fewer, 8 % since before 469; all others as after 473.

### After plans 480 to 485

2027-01-01, the same machine, in turns, least of six rounds. 1.0 is the faster of C and Rust, and new cases came in again:

| Area | Before 469 | After 479 | After 485 |
| --- | ---: | ---: | ---: |
| Pipelines | 0.95 | 0.75 | 0.66 |
| `to_array` and others which collect | 1.07 | 1.07 | 0.74 |
| Records | 0.99 | 0.94 | 0.71 |
| Columns | 0.88 | 0.74 | 0.74 |
| `sort` | 2.10 | 0.79 | 0.68 |
| Text | 0.63 | 0.48 | 0.36 |
| Builder | 0.95 | 0.93 | 0.43 |
| Loops | 1.15 | 1.15 | 1.14 |
| `vec` | 1.16 | 1.06 | 1.09 |
| `par_map` | 1.16 | 1.16 | 1.17 |
| All 651 cases | 1.07 | 0.82 | 0.72 |

Before plan 469, 178 cases took 10 % more than the faster of C and Rust, 104 after 479, and 89 do now. Nothing became slower but for
the place in memory: `vec_helpers` took 0.26 and 0.51 cycles with the same machine code, by where the linker had put it.

Real programs: the same within the spread. Their instructions changed by -1.9 to +0.3 %, and `normalize` of align-media, 23 % fewer
cycles, has the same instructions as before.

What is behind C or Rust by most: the checks in loops (`vec_by_block` 4.2, `matrix_rows` 2.6, `blur` 2.2, a table 1.8, all candidate 5),
`contains` (2.0 to 3.2), `to_soa` (1.6), and `par_map` with 16 elements (1.8).

### After plans 486 to 490

2027-01-01, the same machine, in turns, the least of two measurements, now with LLVM 23. 1.0 is the faster of C, still built by
clang 22, and Rust:

| Area | Cases | After 485 | After 490 |
| --- | ---: | ---: | ---: |
| Pipelines | 229 | 0.66 | 0.66 |
| `map_into` | 100 | | 0.85 |
| `to_array` and others which collect | 36 | 0.74 | 0.71 |
| Records | 12 | 0.71 | 0.68 |
| Columns | 12 | 0.74 | 0.72 |
| `sort` | 85 | 0.68 | 0.68 |
| Text | 38 | 0.36 | 0.34 |
| Texts in pipelines | 10 | | 1.02 |
| Builder | 16 | 0.43 | 0.41 |
| `array_builder` | 14 | | 0.45 |
| Buffer | 16 | | 1.00 |
| Loops | 40 | 1.14 | 1.06 |
| `vec` | 33 | 1.09 | 1.00 |
| Memory | 4 | | 0.79 |
| `par_map` | 6 | 1.17 | 1.12 |
| All | 651 | 0.72 | 0.70 |

82 cases take 10 % more than the faster of C and Rust, 178 before plan 469. LLVM 22 and 23 are the same together;
[plan 490](490-llvm-23.md) has the cases which differ, and the real programs. Its 0.711 divides both compilers by the same runs of C and Rust,
the 0.70 here by those beside each.

What is behind by most, with many elements and then with 16. Nobody has measured what each can gain at most, which is the first step of its trial:

| | Case | Cycles for each element, and of the faster other one | Times |
| ---: | --- | --- | ---: |
| 1 | `matrix_rows`: the sum of each row of a matrix | 0.46, C 0.19 | 2.4 |
| 2 | `vec_sum_where`: a total under a mask | 0.37, 0.19 | 1.9, 1.4 |
| 3 | `table_lookup`: `xs[i]` for an index which comes from the elements | 1.02, 0.56 | 1.8, 1.7 |
| 4 | [`to_soa`](#15-to_soa-and-chunks) | 4.4, 2.7 | 1.6, 1.3 |
| 5 | `dot_wide` of `i8` and `sum_wide` of 16 bits | 0.10, 0.06 | 1.6, 1.5 |
| 6 | `any` with an early hit | 0.5, 0.3 for 16 elements | 1.6 |
| 7 | `builder_slices`, `buffer_append`, `buffer_put_sized` with 16: [16](#16-append-of-short-texts-to-a-buffer) | 41, 27 for an `append` | 1.3 to 1.7 |
| 8 | `starts_with` in a pipeline | 2.4, 1.5 | 1.5, 1.5 |
| 9 | [`chunks`](#15-to_soa-and-chunks) | 0.76, 0.53 | 1.4, 1.5 |
| 10 | `partition`, `sort_by_key`, `where` with `reduce` of 16 elements | 7.0, 4.7 | 1.4 to 1.5 |

### After plans 491 to 495

2027-01-01, the same machine and compilers, in turns. Cases of records, columns and loops are new, so "before" is measured again:

| Area | Cases | After 490 | After 495 |
| --- | ---: | ---: | ---: |
| Records | 22 | 0.89 | 0.87 |
| Columns | 14 | 0.59 | 0.54 |
| Loops | 43 | 1.08 | 1.05 |
| The other areas, each the same within 0.04 | 587 | | |
| All | 666 | 0.71 | 0.70 |

68 cases take 10 % more than the faster of C and Rust. The real programs take the same instructions within 0.2 %. Faster are the rows of a caller's
matrix (0.38 of the time before), `to_soa` (0.62), filtered records of many fields (0.66), arrays in an arena (0.75) and grouping by texts (0.77).

`repo_index` and the tokenizer of align-llm have nothing left for the compiler in what they spend most of their time in. The lookup of a pair of tokens, half of the
tokenizer, is a hash of 17 multiplications and a walk through six arrays, and its machine code has no superfluous instruction. Cutting a source into lines and trimming
them takes 16 ns a line, and Rust 37.

### After plans 496 to 499

2027-01-01, the best of three runs. All 672 cases have 0.70 times the cycles of the faster of C and Rust, and 63 take over 10 % more. Real programs beside
plan 495: tokens to text 3.5 % fewer instructions, tokenizing 1.8 %, the indexer 2.0 % more in 2.5 % fewer cycles, all others within 0.3 %.

### One pass through what is over 10 % behind

The owner asked for one pass through these cases, and to change of the language only what is far behind in a form which real programs use. The
sources of the six consumers have no `chunks`, `partition`, `to_soa` or `sum_where`, one `any`, two `where` and one `par_map`. They have loops
written by hand, about 2,200 `push`, 600 `put_*`, 24 `sort` and 14 `sort_by_key`. So of the language only loops count, and none is left to change:

| Cases | Times slower | Why it stays |
| --- | ---: | --- |
| `matrix_rows`, `loop_rows_of_caller` | 1.4, 1.1 | C joins `a * b + c` to one instruction (`-ffp-contract=on` is the default of clang). Without it the loops are the same. Align [does so only in `float(contract)`](../../draft.md) |
| 16 elements in `loop_*`, `pipeline_sum`, `min`, `map_sum`, `reduce`, `where_sum`, `dot`, 19 cases | 1.1 to 1.4 | One to three cycles for each call, 0.06 for each element |
| `vec_sum_where` | 1.9, 1.4 | The program says four elements in each round, and C takes sixteen. No consumer has it |
| `table_lookup` | 1.8, 1.7 | The check of an index which nothing bounds. Rust takes the same |
| `any_early` | 1.6, 1.4 | Three cycles for each call, to enter a loop of 16 elements. One consumer has it |
| `chunk_sums` | 1.4, 1.6 | The last chunk may be shorter, so the length of none is known. Two bodies would help. No consumer has it |
| `to_soa`, `partition`, filters of 16 elements | 1.1 to 1.6 | 30 to 70 cycles for each call, most of it the allocations. No consumer has them |
| `map_into` with a division, 16 | 1.1 | Five cycles for each call |
| `par_map` | 1.1 to 1.3 | Cycles of all threads, and Rust has one. By the clock it is faster from some thousand elements on |

The others belong to `core` and `std`: buffers (9 cases), sorting (15), `builder_slices`, `push` of wide records, and words of a text by a call. They are in the
[table of the libraries](500-survey-of-the-libraries.md).

### After plans 501 to 504

2027-01-01, the best of three runs. All 680 cases have 0.69 times the cycles of the faster of C and Rust, and 65 take over 10 % more. What changed is what
the plans meant to change: `builder_slices` 0.42 and short `put_*` 0.65 to 0.91 times the cycles of before. Three small cases seem slower,
`to_array_map` with 16 elements, `push` and `buffer_put_sized` with 4,000. They go back and forth between two values with the same compiler, and have
both with the one of plan 499.

Of the real programs beside plan 499 the indexer of align-llm takes 37 % fewer cycles and 10 % fewer instructions. All others have the same number of
instructions within 0.4 %.

## Candidates in order

The order is the effect on the small programs, times how sure it is, divided by work. A use in a real program counts in
favor. "Measured" is a ceiling of 2026-12-31. After each trial the row gets its result, and the order is looked at again.

| | Candidate | Where, times slower than C or Rust | Expected | Work, danger | Real programs |
| ---: | --- | --- | --- | --- | --- |
| 1 | [`put_*` in the program](#1-put_-in-the-program) | `buffer` 4.4 to 5.5 | **Done, [plan 469](469-puts-in-the-program.md):** 0.85 to 0.98; align-media up to 72 %, WAV 37 % fewer cycles | | |
| 2 | [Loops of wide reads](#2-loops-of-wide-reads) | `i32_le` and others in a loop, 14 to 15 | **Done, [plan 472](472-lengths-of-views.md):** 1.0 | | |
| 3 | [`any` and `all` stop early](#3-any-and-all-stop-early) | 26 to 200 with an early hit | **Done, [plan 473](473-any-and-all-stop-early.md), also after `where`, over texts and records:** as C and Rust; without a hit up to 9 % slower. Lists and ranges in every pipeline have vectors with [plan 475](475-lists-of-characters-in-pipelines.md): 2 to 14 times faster | | |
| 4 | [Sorting](#4-sorting) | 3 to 8, texts 2 | **Whole numbers done, [plan 474](474-integers-sorted-by-the-runtime.md):** as Rust or up to 5 times faster, nearly ordered input up to 5 times faster than before. **Texts done, [plan 476](476-texts-sorted-by-the-runtime.md):** 1,000 words 366 to 39 cycles each, a quarter of Rust. **Floats and keys done, [plan 478](478-elements-sorted-by-keys.md):** 1,000 records by a number 80 to 17 cycles each, half of Rust; `f64` 94 to 27. Comparators keep their promised calls, 1.3 to 6 times Rust | | |
| 5 | [Checked reads in nests of loops](#5-checked-reads-in-nests-of-loops) | 2.2 to 2.6 | **Done, [plan 489](489-one-check-for-a-nest.md):** a blur 17.7 to 8.8 cycles, a matrix by a vector 2.1 to 1.1, both as C; align-media up to 16 %, the sampler of align-llm 11 % fewer cycles | | |
| 6 | [Records into an `array_builder`](#6-records-into-an-array_builder) | 3.7 | **Done, [plan 470](470-pushes-in-the-program.md), with texts, conditional pushes and arenas:** 0.7 to 1.0; machine code of align-llm +0.8 % | | |
| 7 | [`write_char` in the program](#7-write_char-in-the-program) | 5.0 | **Done, [plan 483](483-short-texts-in-the-program.md), with literals of up to 32 bytes:** characters 7.5 to 1.3 cycles, rows of names and numbers 52 to 22; machine code of align-llm +2.7 % | | |
| 8 | [`load` and `store` of vectors without a check](#8-load-and-store-of-vectors-without-a-check) | 1.5 to 2.4 | **Done by [plan 472](472-lengths-of-views.md):** ten more small programs take the time of intrinsics in C. The eleventh, `vec_by_block`, counts places in blocks and takes 4.2 times as long: left, with 5 | | |
| 9 | [Records and columns through `where`](#9-records-and-columns-through-where) | 1.9 to 2.9 | **Reductions done, [plan 477](477-where-before-other-stages.md):** two `where` over a `soa` 2.6 to 0.9 cycles; `max` and `min` behind a `where` 4 to 0.2 and 0.4, a tenth of C. **Arrays done, [plan 484](484-filtered-arrays-without-branches.md):** `to_array`, `partition` and `scan` behind a `where` 9 to 13 cycles to 1 to 2, a sixth of C and Rust | | |
| 10 | [Short texts](#10-short-texts) | `contains` 2.1, `trim` 1.6, `<` 1.3, `starts_with` 1.3 | **`<` and `trim` done, [plan 479](479-first-bytes-and-ends-of-texts.md):** a third of Rust. **`contains` and `find` done, [plan 488](488-search-without-preparation.md):** words 31 to 14 cycles, lines 61 to 20, less than half of Rust | | `trim` is 25 % of `--index` before plan 459 |
| 11 | [`par_map` by the cost of its body](#11-par_map-by-the-cost-of-its-body) | One thread for 0.27 ms of work | **Done, [plan 486](486-par-map-by-its-time.md):** from 50 µs of work on, 4,000 costly elements 167 to 61 µs, eight very slow ones 2.4 s to 0.66; behind a `where` one pass instead of two. **[Plan 487](487-kernels-are-functions.md):** its loops are those of one thread, 10 to 1.4 cycles behind a `where`, a million elements 1.07 to 0.30 ms | | |
| 12 | [`noalias` and `captures(none)` on `borrow mut`](#12-noalias-and-capturesnone-on-borrow-mut) | Measured: guides 9 % cycles, 31 % instructions; tokenizing 1.4 % | The same | Small, but memory safety | align-media, align-llm |
| 13 | [`json.encode` reads the record in place](#13-jsonencode-reads-the-record-in-place) | | **Done, [plan 471](471-json-reads-the-record-in-place.md):** a build of align-llm 14 % fewer instructions, its machine code 2.6 % less; encoding takes the same time | | |
| 14 | [Short arrays in the frame](#14-short-arrays-in-the-frame) | `malloc` and `free` 40 cycles for an array of four | 9 % of tokenizing | Large | tokenizer |
| 15 | [`to_soa` and `chunks`](#15-to_soa-and-chunks) | 1.7 and 1.2 to 1.7 | As C | Medium | |
| 16 | [`append` of short texts to a buffer](#16-append-of-short-texts-to-a-buffer) | 1.4 | As Rust | Small, after 1 | |

Looked at again after plan 479. The next ones, with what the measurement and the reading of other sources added:

| | Candidate | Times slower now | Expected |
| ---: | --- | --- | --- |
| 1, done | [`sort_by` which compares one key](#17-sort_by-which-compares-one-key) | 6.2 with 100,000 | As `sort_by_key`: 99 to 13 cycles |
| 2, done | [Narrow counters](#18-narrow-counters) | 3.3 to 3.9, `count` as C | `count` and `sum` of bytes 5 to 10 times faster |
| 3, done | [7](#7-write_char-in-the-program) | 5.0 | As Rust |
| 4, done | [9](#9-records-and-columns-through-where), `to_array` | 3.3 | As C |
| 5, done | [Loops to unroll](#21-loops-to-unroll) | As C | `where` with `map` 2.1 to 1.2 |

And after plan 485:

| | Candidate | Times slower now | Expected |
| ---: | --- | --- | --- |
| 1, done | [11](#11-par_map-by-the-cost-of-its-body) | One thread for eight elements which take a second each | As many times faster as there are cores |
| 1, done | [11](#11-par_map-by-the-cost-of-its-body), `where` before `par_map` | 4 to 5 times one thread for 4,000 to 16,000 elements | Like one thread, and 2.7 times faster with 1,000,000 |
| 2, done | [10](#10-short-texts), `contains` | 2.0 to 3.2 | Half |
| 3, done | [5](#5-checked-reads-in-nests-of-loops) | 1.8 to 4.2 | As C |
| 4 | [15](#15-to_soa-and-chunks) | 1.6 | As C |
| 5 | [Records copied as a whole](#20-records-copied-as-a-whole) | Up to 2 | 11 fields in 40 bytes 4.7 to about 2 cycles |
| 6 | [Filtered bytes and `i32` in vectors](#19-filtered-bytes-and-i32-in-vectors) | As C | `u8` 1.0 to 0.4 cycles, lists of characters 3 to about 0.5 |
| 7 | [16](#16-append-of-short-texts-to-a-buffer), [12](#12-noalias-and-capturesnone-on-borrow-mut), [14](#14-short-arrays-in-the-frame) | 1.3 to 1.4 | |

### 1. `put_*` in the program

Each `put_*` is a call of the runtime which reads and writes a header in memory. Written into the program by hand in the
IR it takes 22 to 34 % of the cycles of the picture programs away. In a C model an element costs 2.6 ns through the
header in memory, 0.63 ns with the cursor in registers, 0.12 ns if the room is looked at once before the loop.
Rust [keeps the length out of memory for a loop whose length it
knows](https://github.com/rust-lang/rust/blob/16c1e12ad7d2c99998ff054021b22fd862b4ec96/library/alloc/src/vec/mod.rs#L4323),
and Go [keeps pointer, length and capacity in
registers](https://github.com/golang/go/blob/371ba8d4f3f1af045923d00f53984f48568b7818/src/cmd/compile/internal/ssagen/ssa.go#L3920-L3995)
and writes them back where it grows. `array_builder.push` of scalars is in the program already.

### 2. Loops of wide reads

`loop_facts.rs` makes a second form of a loop without checks, behind one test before it. It takes reads of one byte and of
elements, and no `raw.i32_le(i)`, no `i * 4`, no `i + 4 > raw.len()` as the end. HotSpot
[proves `scale * i + offset` for the whole range before the
loop](https://github.com/openjdk/jdk/blob/5de451f7486616f60b82f122e299e2aebc1ffbdf/src/hotspot/share/opto/loopPredicate.cpp#L42-L52),
and LLVM [cuts the range of the loop](https://github.com/llvm/llvm-project/blob/ca7933e47d3a3451d81e72ac174dcb5aa28b59d1/llvm/lib/Transforms/Scalar/InductiveRangeCheckElimination.cpp#L9-L43)
in a pass which `default<O2>` does not have. A failing test must keep the first loop as it is: a check which fails
earlier than today loses what was written before it.

Plan 472 found that LLVM lacked only the range of a length. What is left are loops whose end is `i + 4 > xs.len()` with
reads of `xs[i]` to `xs[i + 3]`: they have vectors and keep four checks.

### 3. `any` and `all` stop early

They look at all elements, because a predicate may have effects. A predicate without effects, traps and loops cannot
tell the difference. In blocks, with one test for each, the vectors stay. Plan 473 does that.

### 4. Sorting

`lower_array_sort` writes a merge sort from the bottom up into each program. Every merge has a branch which nobody can
foresee. The order of equal integers cannot be seen, that of records and texts can. Cycles for one element of a model
with 100,000 elements and new input each time (the benchmark sorts one input again and again, and the branch predictor
learns a small one):

| Elements | Now | Way | Then |
| --- | ---: | --- | ---: |
| `i64` | 155 | [`sort_unstable`](https://github.com/rust-lang/rust/tree/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/core/src/slice/sort/unstable) of the runtime | 33 |
| `i64`, `i32` | 155 | Radix from about 1,000 elements, after subtracting the least, as [DuckDB](https://github.com/duckdb/duckdb/tree/b9d35b2778576a838489ffd8770f54f8376ae69a/third_party/ska_sort) and [ClickHouse](https://github.com/ClickHouse/ClickHouse/blob/d14c03aebdd69f692978c47073a612d0ec0b5baf/src/Common/RadixSort.h) | 24, 12.5 |
| `u8` | | Count the values | 0.9 |
| Pairs of a key and a value | 175 | Radix | 28 |
| `str` | 556 | Skip the common head, sort the next eight bytes with the address, compare whole texts only if those are equal | 122 |

[Plan 474](474-integers-sorted-by-the-runtime.md) does this for `sort()` of whole numbers and `char`, [plan 476](476-texts-sorted-by-the-runtime.md) for texts, [plan 478](478-elements-sorted-by-keys.md) for floats and keys.

Sorted and reversed input must stay as cheap as it is, and short arrays must need no memory.

### 5. Checked reads in nests of loops

`x[(i + k - 4).max(0).min(n - 1)]` is always inside and is checked, and `a[i * 32 + k]` cannot be proved by LLVM once the
length is unknown. In a model of the filter of align-media the checks and the choice of the direction cost 4.1 to 5.5 ms
of which 1.1 to 1.5 are left without both. Cycles for one round without any check, 2027-01-01:

| | With checks | Without | C |
| --- | ---: | ---: | ---: |
| The filter of align-media along a row, places by `max(0).min(63)` | 3.2 | 1.9 | 2.6 |
| The same along a column | 2.9 | 2.1 | 2.6 |
| A blur with places by `max(0).min(n - 1)` | 17.7 | 8.8 | 8.1 |
| Counting `u8` into 256 places | 1.15 | 0.89 | 0.89 |
| A table for each `u8` | 1.03 | 0.86 | 0.84 |
| `xs[at[i]]`, which nothing can prove | 1.03 | 0.54 | 0.54 |
| A sum of vectors at `b * 4` for `b` below `xs.len() / 4` | 0.72 | 0.65 | 0.17 |
| Four neighbours in rows of 16 | 3.1 | 1.9 | 1.05 |
| The transposition of 128 by 128 | 1.6 | 1.2 | 1.2 |

`loop_facts` proves places of the form `a * i + b`. A place whose value has limits of its own does as well: a clamp, a `u8`, `& 255`,
`% k`. So does an end of the form `len / k`. [Plan 489](489-one-check-for-a-nest.md) asks for them in front of a whole nest. The sum of vectors would be as fast as C with more than one total, which
[plan 481](481-loops-which-subtract.md) had to switch off in LLVM 22, and [plan 490](490-llvm-23.md) switched on again. A loop which ends with `i == n` in place of `i >= n` was looked at: 709 loops of
align-media written the other way gain nothing.

### 6. Records into an `array_builder`

A push of a scalar is in the program, one of a record is a call with a copy.

### 7. `write_char` in the program

The same as 1 for a builder. An ASCII character is one byte. [Plan 483](483-short-texts-in-the-program.md) does this, for literals too.

### 8. `load` and `store` of vectors without a check

`xs.load(i)` behind `i + 4 > xs.len()` is checked again, and the check stands between the vectors.

### 9. Records and columns through `where`

`rows.where(p).to_array()` copies behind a branch which nobody can foresee, where `clang` copies always and moves the end.
A second `where` on a column does the same.

### 10. Short texts

Calls of the runtime for words of one to twelve letters. [Plan 479](479-first-bytes-and-ends-of-texts.md) looks at the first bytes and
the ends in the program. [Plan 488](488-search-without-preparation.md) searches a text of up to 64 bytes with one look at all places, and
the compiler prepares no searcher any more. `starts_with` is in the program already.

### 11. `par_map` by the cost of its body

Below 65,536 elements everything stayed on the caller, whatever an element cost. [Plan 486](486-par-map-by-its-time.md) lets the time of the first
elements decide.

The small programs count the cycles of all threads, so their rows for `par_map` say what the work costs and not when it is ready. The plan has
measurements by the clock.

The kernel of `par_map` was written in the code generator, apart from the loops of one thread, without what these had got since. With
[plan 487](487-kernels-are-functions.md) it is a function which the same lowering makes. It takes no columns of a `soa` yet, and stages behind the
`par_map` read an array.

### 12. `noalias` and `captures(none)` on `borrow mut`

[Plan 463](463-noalias-on-shared-borrows.md) did it for shared borrows. rustc gives both to [`&mut T` which is
`Unpin`](https://github.com/rust-lang/rust/blob/16c1e12ad7d2c99998ff054021b22fd862b4ec96/compiler/rustc_ty_utils/src/abi.rs#L350-L372),
and Swift to [`inout`](https://github.com/swiftlang/swift/blob/6228f6664b2322eb531f7f50b416650618600585/lib/IRGen/GenCall.cpp#L363-L377).
[Plan 69](69-loop-facts-plan.md) says that `borrow mut` never carries `noalias`. The matrix has to say why it may.
[Plan 493](493-noalias-on-parameters.md) does.

### 13. `json.encode` reads the record in place

Taken before the others: it pays for the code which plans 469 and 470 have added to a build of align-llm.

The record is loaded before the builder is made and stored behind it, so the pass which makes a block copy of the two does
not see them side by side. 5,184 bytes become 650 loads and stores. clang and rustc
[copy with `memcpy` from the start](https://github.com/rust-lang/rust/blob/16c1e12ad7d2c99998ff054021b22fd862b4ec96/compiler/rustc_codegen_ssa/src/traits/builder.rs#L517-L563).

And after plan 490. Rows 1, 2, 5 and 6 come from [the measurement](#after-plans-486-to-490), the others from the plans:

| | Candidate | Times slower now | Expected |
| ---: | --- | --- | --- |
| 1 | Sums of the rows of a matrix, and a total under a mask in `vec` | 2.4, 1.9 | **The matrix is done, [plan 498](498-views-apart-in-nests.md):** 0.46 to 0.26 cycles, C 0.18. No real program has the mask |
| 2 | [15](#15-to_soa-and-chunks) | 1.6, 1.4 | **`to_soa` done, [plan 494](494-arena-storage-without-zeros.md):** as C. LLVM 23 has the transposition in vectors, and zeros before it were the rest. `chunks` makes no array of slices, and is left at 1.4 |
| 3 | [Records copied as a whole](#20-records-copied-as-a-whole) | Up to 2 | **Done, [plan 495](495-records-copied-as-a-whole.md):** filtered records of 11 fields 3.3 to 2.2 cycles, as C. `push` is left |
| 4 | [Filtered bytes and `i32` in vectors](#19-filtered-bytes-and-i32-in-vectors) | As C | **Bytes done, [plan 497](497-filtered-bytes-in-blocks.md):** 1.0 to 0.43 cycles, one of five characters 1.3 to 0.54. `i32` gains only with several comparisons |
| 5 | Lookups in a table whose index is bounded | 1.8 | Nothing to do: the difference is the check of an index which nothing bounds, and Rust takes the same. With `table[x & 15]` of a constant array there is no check |
| 6 | Wide products of `i8`, and wide sums of 16 bits in short arrays. More totals for products of `i32`, which have as few as C | 1.5 to 1.6, `i32` 1.0 | As C, `i32` half |
| 7 | [16](#16-append-of-short-texts-to-a-buffer) is done, [plan 496](496-short-appends-to-buffers.md): 38 to 10 cycles. [14](#14-short-arrays-in-the-frame). [12](#12-noalias-and-capturesnone-on-borrow-mut) is done, [plan 493](493-noalias-on-parameters.md) | 1.3 to 1.7 | |
| 8 | `par_map` with `map`, `where`, `count`, `min` or `max` behind it without the array, and over a `soa` | Not measured | No array |

Plans 491 and 492 came from places which had been tuned on x86-64 alone, not from this list:

- [491](491-one-table-for-texts.md): `group_by`, `agg` and `dict_encode` with texts. 4,000 rows with four texts of 8 bytes 39 to 10 cycles a row.
- [492](492-constant-arrays-of-every-length.md): constant arrays of every length are read in place.

They left one thing for later: a shorter way through `wyhash` for the names of JSON fields, of up to 16 bytes.

### 14. Short arrays in the frame

[Candidate 10 of the first survey](456-survey-of-real-programs.md#10-short-arrays-of-unknown-length-in-the-frame).

### 15. `to_soa` and `chunks`

The transposition of two columns was not a vector loop ([plan 494](494-arena-storage-without-zeros.md)). `chunks` makes no array of slices any more, but each
chunk has a length which LLVM does not know, `min(rest, n)`.

### 16. `append` of short texts to a buffer

A call and a `memcpy` for each text.

### 17. `sort_by` which compares one key

`xs.sort_by(fn a, b { a.x < b.x })` is `xs.sort_by_key(fn a { a.x })`: both are stable, and nobody can tell how often a comparator
without effects is called. With `>` the key is turned over. Each other comparator keeps the merge sort, whose calls are promised.
[Plan 482](482-sort-by-without-merges.md) goes another way, since the language says that `sort_by` allocates no column of keys: `a > b` of
the elements calls the runtime, and all other comparators whose calls nobody can tell split the elements by pivots.

### 18. Narrow counters

`xs.where(p).count()` over bytes adds 64 bits for each element, in C as here: 0.49 cycles. A lane of a byte can count 255 elements before
it is full. The same holds for sums of `i8` and `u8` into a wide type. ClickHouse
[counts the bytes which are not zero in blocks of 64](https://github.com/ClickHouse/ClickHouse/blob/d14c03aebdd69f692978c47073a612d0ec0b5baf/src/Columns/ColumnsCommon.cpp#L26-L51).
[Plan 480](480-lanes-of-counts-and-sums.md) does this.

### 19. Filtered bytes and `i32` in vectors

Added by [plan 484](484-filtered-arrays-without-branches.md#left). `where` asks for 16 bytes at once, a table says how the kept ones move together.
The predicate is in vectors then too, which matters more for lists of characters.

Measured in C with 64 elements at a time, whose answers go to a small array, and a function which moves the kept ones together: `u8` 1.0
to 0.4 cycles, `i32` 1.0 to 0.8. Elements of eight bytes take 2.1, twice as long as one by one.

### 20. Records copied as a whole

LLVM takes the load of a record apart into its fields. Where a record is only moved, a copy of its bytes takes fewer and wider
registers. It concerns `to_array` and `partition` of records, `push`, sorting, and `a[i] = b[j]`.

### 21. Loops to unroll

LLVM leaves a small loop as it is unless it finds a reason of its own. `where` with `map` is one which would gain.
[Plan 485](485-loops-which-append-unrolled.md) does this.

## Looked at and left

| Idea | Why |
| --- | --- |
| `f64` to `u8` through the native width | On an M1 0.36 to 0.18 ms for a picture, but `f32` becomes slower, and Rust has the same code. Look at it again after 2 and 5 |
| `pow` with a constant exponent | An exact answer needs the library. The approximate one is a decision of its own |
| The upper half of a product from four small ones | LLVM 22 finds it |
| Loops at multiples of 16, 32 or 64 bytes | The 651 small programs take 0.9, 1.4 and 2.5 % longer, 40 to 101 of them by 8 % or more and 6 to 10 less, and their code grows by 5 to 24 % |
| The passes of LLVM for ranges in loops | Not in `default<O2>`, and the order of the passes is settled |

## For the owner

| Question | What it would bring | Why it needs a decision |
| --- | --- | --- |
| `apple-m1` as the floor on macOS | Every Mac which runs an ARM64 program has at least that. Sums of `i8` and `u8` as `i64` 3 to 4 times faster, because they need `sdot`. Sums of `i16` and `i32` as `i64` 1.3 to 1.9 times slower, the rest within the spread. Mixed, so not proposed today | The [settled floor](../open-questions.md) of ARM64 is `armv8-a` |
| Lambdas over whole rows of an `soa` (`cols.where(fn p { p.active && p.id > 500 })`), and columns as a source of `map_into` | Both are refused today. LLVM would drop the columns which are not read | The language grows |
| Pipelines in generic functions, and function values as stages | Refused as "not yet" | The same |
| A column of keys for `sort_by` with one key, where nobody can tell the calls | 100,000 records of 16 bytes by a number 23 ns to 5 to 8, as `sort_by_key` | The language says that it allocates none |
| Taken with [plan 482](482-sort-by-without-merges.md), to confirm: `sort_by` with `<` or `>` of the elements is `sort()` with its working storage | Falling texts a fifth of the time, floats a quarter | The settled contract is one buffer of elements at a time. `sort()` keeps that but for input nearly in order, where it takes up to half as much more, and for floats with both zeros, where it takes one bit for each |

## Errors to correct

The review before the merge of plans 456 to 489 saw two which are older than these:

- `bench/clang_ir_compare/kernels/k3_map_into.align` passes `check`, and `emit-llvm`, `run` and `build` refuse it with "failed HIR validation at the
  MIR boundary" (`body_only_metadata_is_valid` at `main`). It passes a slice of a local array to `out dst: slice<i64>`.
- A lambda of `par_map` in a lambda of `par_map` is checked twice, so each level doubles the functions: 1,024 at the ninth. Twelve levels take
  more than a minute and a half.

## Seen in the consumers

align-media computes the CRC of a PNG by a table of 16 entries, two steps for each byte. A table of 256 entries, or one of
the functions of the platform behind `std`, would take most of the 14 million cycles of a picture away.

Not read in this survey: Julia, Flang, x86-64 and Linux anywhere.
