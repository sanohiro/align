# `any` and `all` stop early

Candidate 3 of the [survey](468-survey-of-generated-code.md#3-any-and-all-stop-early).

`any` and `all` called their predicate for every element, also after the first one had decided. With an early hit in 4,000
numbers that was 26 to 200 times slower than C and Rust, with one in 4,000 texts 1,000 times.

The language says that they do not short-circuit, so that the number of calls can be relied on. That can be seen only if
a call prints, stops the program or does not end.

## Rule

**The loop stops early if nobody can tell.** Every callable of the pipeline up to the end must have a result for each
input, must end, and must have no effect. `align_mir::early_exit` accepts a list of forms: numbers, texts and records which
are read, arithmetic, comparisons, `if`, `return`, locals, division by a positive literal, `len`, searches in texts, and calls
of functions of the module which pass the same check. Everything else is refused: other division, an index, a loop, recursion,
a call through a value, a function of another module. Those loops are as before, and the first two rules of [Sequential Effects and
Evaluation Order](../../draft.md) hold as they are written.

**Work on numbers is done in blocks.** The predicate is computed for all elements of a block, and one test follows. The
length of a block is a constant, so LLVM can compute it in vectors, however long the predicate is. The last block ends with
the input and may begin inside the one before it. Smaller blocks take inputs which are shorter than the first:

| Bytes of the widest element | Lengths of a block |
| --- | --- |
| 1 | 128, 16, 8 |
| 2, 4 | 64, 16, 8 |
| 8 | 16, 4 |
| Texts, records | 16 |

LLVM unrolls a loop over eight elements before it looks for vectors and then keeps the branches of `&&` and `||`. A block of
sixteen stays a loop until then.

A `where` before it is part of the block: a rejected element decides nothing.

**What cannot be a vector is done in blocks without an overlap.** That is `==` of texts, `starts_with`, `ends_with` and a
division. Each element is looked at once: what is left behind the last whole block goes to the smaller blocks and then to
a plain loop. The lengths of two texts differ as a rule, so one test for each element made `==` twice as slow.

**Much work has a test for each element.** That is a predicate which orders texts or searches in them.

Rust looks at [four vectors at a time](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/core/src/slice/cmp.rs#L431-L455),
but only in `contains`; its `any` is a branch for each element. Highway does the same with
[`AnyOf`](https://github.com/google/highway/blob/09c104a2c48e2e7f60ddb7c76b1b608b7a288254/hwy/contrib/algo/find-inl.h#L172).
Both go on with single vectors and single elements behind the last block. The overlapping block replaces that.

`any`, `all` and `reduce` with a callable which takes a whole record of an array or of a `soa` ended in an internal error of
the compiler. They load the record as `map`, `where` and `scan` do. `reduce` and `scan` over an array inside of a record
took the type of the accumulator for that of the element and were refused; `element_ty` now gives it for every source.

| Cell | Owner |
| --- | --- |
| Which callables may be left out | `only_calls_which_nobody_can_miss_are_left_out` |
| 17 forms of `any` and `all` over numbers, texts, records, columns, with `map` and `where`, in blocks of both kinds and one after another, and `reduce` over records, for each length up to 300. The deciding element is nowhere, at every place up to length 40, and then at every seventh and around each multiple of eight | `any_and_all_find_the_element_wherever_it_is` |
| Whole records of a `soa`, and numbers and records of an array inside of a record, reach `any`, `all`, `reduce` and `scan` | `every_source_hands_its_elements_to_a_reduction` |
| A predicate which prints or divides by zero is called for every element | `any_and_all_call_a_predicate_which_somebody_can_notice` |
| The loop of every other reduction has the shape which `chunk_sum` knows | `chunk_sum_proof_requires_the_complete_wrapping_loop` |

## Measured

Apple M1, cycles for one element, least of three runs in turns.

| Case | Elements | Before | After | C or Rust |
| --- | ---: | ---: | ---: | ---: |
| Early hit, `u8` | 4,000 | 0.034 | 0.002 | 0.002 |
| Early hit, `i64` | 4,000 | 0.263 | 0.002 | 0.002 |
| Early hit, `u16` | 4,000 | 0.065 | 0.003 | 0.038 |
| Early hit, order of texts | 4,000 | 23.0 | 0.025 | 0.020 |
| No hit, `i8` | 4,000 | 0.034 | 0.035 | 1.01 |
| No hit, `i32`, `f32` | 4,000 | 0.128 | 0.138 | 1.01 |
| No hit, `i64` | 4,000 | 0.263 | 0.278 | 1.01 |
| No hit, texts `==` | 4,000 | 1.18 | 1.29 | 2.38 |
| No hit, `where` and `any` | 4,000 | 1.53 | 1.37 | 2.02 |
| No hit, field of a record | 4,000 | 0.418 | 0.370 | 1.01 |
| No hit, `i64` | 16 | 0.827 | 0.515 | 1.51 |
| No hit, `i32` | 16 | 0.578 | 0.518 | 1.51 |

Without a hit a long input of numbers takes up to 9 % longer, which is the test of each block. A short one is faster for
almost every length, because it needs no loop for the rest: 31 numbers of eight bytes 5.8 ns before and 3.2 after.

Predicates which are not one comparison, nanoseconds for one call without a hit, before / after:

| Predicate | 5 | 17 | 36 | 100 | 1,000 | 4,000 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `u8`, letters, digits and two signs, as in `base64url` | 4.8 / 3.9 | 4.8 / 3.2 | 8.4 / 4.6 | 13.2 / 8.5 | 66 / 66 | 250 / 250 |
| `i32`, five ranges | 4.5 / 4.8 | 7.8 / **12.6** | 14.5 / 17.1 | 34 / 42 | 305 / 328 | 1,260 / 1,240 |
| `i64`, `x % 1000 == 999` | 4.3 / 4.5 | 8.8 / 8.3 | 16.9 / 16.3 | 44 / 39 | 388 / 373 | 1,460 / 1,480 |
| `str`, `==` with a text of the same length | 4.8 / 5.0 | 9.9 / 9.1 | 17.1 / 16.2 | 40 / 42 | 380 / 408 | 1,520 / 1,610 |
| Record, two texts `==` | 6.0 / 6.3 | 13.6 / 14.9 | 27 / 30 | 81 / 87 | 743 / 778 | 3,640 / 3,570 |
| `str`, `<` | 21 / 21 | 76 / 72 | 152 / 146 | 406 / 393 | 3,990 / 3,879 | 15,950 / 15,500 |

Several ranges beside each other stay branches in every block, because LLVM does not make a choice out of a right side
which chooses itself. `any_long` over `u8` takes 2.76 cycles before and 4.05 after at 36 elements. That is a matter of how
`&&` and `||` are lowered: [plan 475](475-lists-of-characters-in-pipelines.md) brings it to 0.45.

The machine code of `any` over `i8` grows from 328 to 440 bytes, over `i32` from 456 to 564, over `i64` it shrinks from 436
to 344.

No program of align-llm, align-media, align-voice, align-pipeline or align-edit has `any` or `all`. Their machine code is
the same, and so is the work of a build. Not measured: x86-64 and Linux.

## Review

One inspection of the commit `a71a2e6b`, five findings, all valid.

| Finding | Fix |
| --- | --- |
| A predicate of more than 32 nodes had a test for each element and lost its vectors: `bytes.any(not_base64url)` 243 → 2,561 ns for 4,000 bytes | The length of a predicate no longer counts. Blocks of sixteen, which LLVM computes in vectors although the predicate has branches |
| `any`, `all`, `reduce` over whole records of a `soa` still ended in an internal error | `element_ty` knows `soa`, `every_source_hands_its_elements_to_a_reduction` |
| "Up to 9 % slower" was wrong for work which cannot be a vector: 17 texts of the same length `==` +79 %, `x % 1000` +74 % | Blocks without an overlap for such work, the table above |
| No form with a test for each element was run; places around 64 and 128 were not tried; `reduce` over records had no owner | Four more forms, more places |
| Statements that every element is looked at were left in a comment, the language digest, the settled questions and the Little Aligner | Corrected |

Found beside it, older than this plan: `reduce` and `scan` over an array inside of a record were refused. Fixed with
`element_ty`.

## Left

- A predicate of another module is not known to be total. The interface of a module could say so.
- `any` and `all` of `json.scan` read every row, since a malformed one behind the hit is an error.
