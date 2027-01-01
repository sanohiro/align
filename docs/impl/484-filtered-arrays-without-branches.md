# Filtered arrays without branches

Candidate 9 of the [survey](468-survey-of-generated-code.md#9-records-and-columns-through-where), its last part: `to_array` and the other
collecting terminals behind a `where`, and `partition`.

`xs.where(p).to_array()` had a branch for each element. If nobody can foresee it, every second element costs a wrong guess: 9 to 13 cycles
for each element where half are kept, and clang and Rust take the same. The small programs of the survey did not show it. They give the same
4,000 elements again and again, and an M1 learns them.

## Rule

1. Each element is written at the end of the new array. The end moves by one if the element is kept. Otherwise the next one is written
   over it. Several `where` are joined with `and`.
2. This is so for `to_array`, `sort`, `sort_by_key` and `sort_by` behind a `where`, for `par_map` where it runs in one thread because its
   source has columns, and for each `partition`, which writes every element into both arrays. The other loops of `par_map` count the kept
   elements first and have branches. A `scan` keeps its old value for a rejected element, so each element waits for the one before. It is
   written like this only if its function is one addition, `&`, `|`, `^` or multiplication of integers with the old value.
3. **Only what nobody can notice runs for a rejected element:** the callables behind the first `where` are known to end, to print nothing
   and to have a result for every input, and take at most the 128 bytes of work of [plan 477](477-where-before-other-stages.md). What is
   in front of the first `where`, and that `where` itself, runs for each element anyway and may be anything.
4. The element is only copied, and takes at most 64 bytes in the array and has at most eight parts: numbers, and two for a text. For
   `partition` it is half of both. A row which is put together from a `soa` has at most six columns.
5. All other loops keep their branches.

No write is outside of the new array: it has room for as many elements as the source, and the end is never behind the number of the
element. The same holds where the source gives its own memory to the result, since an element is read before anything is written at its
place or in front of it.

## Closure

| Cell | Owner |
| --- | --- |
| Which loops: kinds of stages and their order, work, trapping callables, sizes with padding, parts, owned fields, columns, functions of `scan` | `a_small_element_is_written_although_it_may_be_rejected` |
| Both forms of a function, for each terminal | `a_loop_which_could_have_vectors_gets_the_computed_form` |
| No branch but the end of the loop | `a_filtered_array_has_no_branch_for_an_element` |
| The same elements in the same order: lengths 0 to 70, none to all kept, `u8` to records of 80 bytes, texts, columns, every terminal of rule 2, sources which give their memory away | `a_filtered_array_has_the_kept_elements_in_their_order` |
| What prints or stops the program is called for the same elements | `a_filtered_array_calls_what_somebody_can_notice` |

All unit tests of `align_mir` pass, and 20 driver tests around pipelines, sorting, `soa` and `partition`. One of them, on lists of
characters, had fixed the `switch` of this loop and now asks that there is none. The real programs write the same. None of them has such a
loop.

## Measured

Apple M1, cycles for one element of 100,000, new random numbers each time:

| | 1 % kept | 10 % | 50 % | 90 % |
| --- | ---: | ---: | ---: | ---: |
| `u8` | 1.2 → 1.0 | 2.7 → 1.0 | 9.3 → 1.0 | 2.4 → 1.0 |
| `i64` | 1.4 → 1.1 | 2.7 → 1.0 | 9.4 → 1.0 | 2.6 → 1.1 |
| `f64` | 1.4 → 1.0 | 3.7 → 1.0 | 13.3 → 1.0 | 3.6 → 1.0 |
| `i64` with `map(x * 3 + 1)` | 1.2 → 2.1 | 2.6 → 2.1 | 9.1 → 2.1 | 2.6 → 2.0 |
| `i64` with `scan` | 1.2 → 2.1 | 2.6 → 2.1 | 9.0 → 2.1 | 2.6 → 2.1 |
| `partition` of `i64` | 1.5 → 1.3 | 3.0 → 1.3 | 10.2 → 1.3 | 3.0 → 1.3 |
| Records of 16 bytes | 1.2 → 1.0 | 2.6 → 1.1 | 9.3 → 1.2 | 2.9 → 1.4 |
| Records of 32 bytes | 1.3 → 1.6 | 2.8 → 1.7 | 9.9 → 2.2 | 3.8 → 2.6 |
| Records of 64 bytes | 2.2 → 3.1 | 3.5 → 3.5 | 11.1 → 4.6 | 6.5 → 5.8 |
| Rows of five columns | 1.4 → 2.6 | 3.3 → 2.6 | 11.4 → 2.8 | 4.5 → 3.1 |
| Five characters out of a text | 3.9 → 3.7 | | 13.9 → 2.6 | |

C with a branch takes the times of before, and written like the new loop those of now. With 16 elements half of them kept: `i64` 11 to 2.6
cycles, `partition` 17 to 7.

The small programs of the survey, 4,000 elements which are always the same: `where` over `i64` 1.36 to 1.04, over `f64` 2.0 to 1.04, over
records 7.0 to 2.3, words 3.6 to 1.4, `partition` 2.1 to 1.6. Their new cases `fresh_where`, `fresh_where_few`, `fresh_where_map` and
`fresh_partition` see other numbers at each call: 12.5 to 2.2 where half are kept, a sixth of C and of Rust. With 2 % kept 1.85 to 2.06.

The machine code of the measured loops is a quarter smaller.

**The price:** where hardly anything is kept, a branch is always right, and a loop which writes much for nothing is slower. Cycles for one
element of 50,000, before and now:

| | 1 % kept | 10 % | 50 % | 90 % |
| --- | ---: | ---: | ---: | ---: |
| `scan` with `a + x` of `i64` | 1.3 → 2.7 | 2.1 → 2.5 | 7.4 → 2.3 | 2.2 → 2.1 |
| `scan` with `a * x` of `i32` | 1.2 → 4.3 | 1.9 → 4.1 | 7.1 → 4.0 | 2.8 → 4.0 |
| Records of 4 fields, 16 bytes | 1.2 → 2.1 | 1.5 → 2.1 | 7.4 → 2.2 | 3.3 → 2.4 |
| Records of 6 fields, 32 bytes | 1.2 → 2.2 | 1.9 → 2.3 | 8.5 → 2.6 | 3.1 → 3.0 |
| Records of 8 fields, 64 bytes | 2.1 → 2.9 | 2.7 → 3.1 | 9.5 → 4.0 | 5.4 → 4.8 |

It is 1.2 for a row of five columns. A `map` with two roots and a division of `f64` takes 3.7 more where 1 % is
kept and 1.4 where it is 10 %.

Not measured: x86-64.

## Rejected

| Trial | Why |
| --- | --- |
| Records of 128 bytes | 1 % kept: 2.7 → 7.4 cycles, 90 %: 12 → 11 |
| Rows with any number of columns | Each is a load and a store: 33 columns, 1 % kept, 1.9 → 35 cycles, and half of them kept 23 → 33 |
| A limit in bytes for rows | 33 columns of one byte have 33 bytes |
| Any function in a `scan` | `a + x` of `f64` takes 5.1 cycles for each element, kept or not: 1.4 → 5.1 where 1 % is kept, 3.5 → 5.1 where it is 10 or 90 %. A division was slower for every part |
| Records with more parts | 8 fields of several widths, one of them a text, in 48 bytes, 1 % kept: 1.5 → 4.2, 90 % 4.5 → 5.1 |

## Left

Each is a candidate of its own in the [survey](468-survey-of-generated-code.md#candidates-in-order).

- **The loop with a `map` takes two cycles, and one when it is unrolled four times.** LLVM [unrolls a small loop for processors of
  Apple](https://github.com/llvm/llvm-project/blob/release/22.x/llvm/lib/Target/AArch64/AArch64TargetTransformInfo.cpp#L5283-L5289) only if it
  stores what it has loaded, or the first operation on that. A loop needs a hint for this.
- **Elements of one and four bytes in vectors.** With a table of 256 ways to move the kept lanes together, C took 0.31 cycles for a `u8` and
  0.65 for an `i32`. For `i64` that is slower than one by one.
- **Records with fields of several widths are copied field by field**, because LLVM takes the load of a record apart. 11 fields in 40 bytes
  take 4.7 cycles, 8 equal ones in 32 bytes 1.8 to 2.5.
- A push behind an `if` in a loop written by hand keeps its branch.

## Review

One inspection of the commit `7133c2df`: five findings, all valid. It compared 54 programs with random pipelines, which gave the same as
before.

| Finding | Fix |
| --- | --- |
| A `scan` with floats, a division or several operations is slower for most parts which are kept, up to ten times where it is 1 % | Only with one operation on integers. `appends` is told that the terminal is a `scan` |
| `par_map` over an array runs loops with branches, but `forms` gave them the computed functions: 0.87 → 1.43 ns | `forms` asks what the lowering asks, `par_map_parallelizable` |
| The limit of 64 bytes added up the fields. A record with 55 bytes of fields takes 104 | The size is that of the layout |
| A record of 27 fields in 48 bytes lost 5 cycles, not 1.2 | At most eight parts. The price above is measured again |
| `sort_by_key`, `sort_by` and the `par_map` in one thread had no test, and `scan` only one of `i64` | They are in the two driver tests, with a `scan` of floats |
