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
length of a block is a constant, so LLVM can compute it in vectors if the predicate has no branches, which
[plan 475](475-lists-of-characters-in-pipelines.md) is about. What is left behind the last whole block goes to the smaller
blocks and then to a plain loop. The same holds for inputs which are shorter than the first block:

| Bytes of the widest element | Lengths of a block |
| --- | --- |
| 1 | 128, 16, 8 |
| 2, 4 | 64, 16, 8 |
| 8 | 16, 4 |
| Texts, records | 16 |

LLVM unrolls a loop over eight elements before it looks for vectors and then keeps the branches of `&&` and `||`. A block of
sixteen stays a loop until then.

A `where` before it is part of the block: a rejected element decides nothing. If more stands behind it than
[plan 477](477-where-before-other-stages.md#rule) computes for nothing, each element has its test.

**The last block of little work overlaps.** If all callables together take at most 16 bytes of operands, one register, the last
block ends with the input and may begin inside the one before it. That needs less code and at 16 to 36 elements up to a third
less time. A longer predicate looks at each element once.

**Behind a block there is one branch,** on "decided or the last block". With two, LLVM makes a
[`switch`](https://github.com/llvm/llvm-project/blob/1ab49a973e210e97d61e5db6557180dcb92c3e98/llvm/lib/Transforms/Utils/SimplifyCFG.cpp#L5227-L5355)
out of the first one and the last comparisons of the predicate, and the loop has no vectors any more. The two are joined by a
`select` and not by `||`, since LLVM swaps the sides of that and tests the counter first.

**Blocks are also for what is no vector everywhere:** `==` of texts, `starts_with`, `ends_with`, a division of 64 bits by a literal
which is no power of two, `saturating_mul` of `i64`, `fma`, and `pow(2.0)`, which LLVM makes a product of. The lengths of two texts differ as a rule, so one test
for each element made `==` twice as slow.

**Much work has a test for each element.** That is a predicate which orders texts or searches in them, takes `%` of floats, or calls a
function of mathematics such as `exp`.

Rust looks at [four vectors at a time](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/core/src/slice/cmp.rs#L431-L455),
but only in `contains`; its `any` is a branch for each element. Highway does the same with
[`AnyOf`](https://github.com/google/highway/blob/09c104a2c48e2e7f60ddb7c76b1b608b7a288254/hwy/contrib/algo/find-inl.h#L172).
Both go on with single vectors and single elements behind the last block.

`any`, `all` and `reduce` with a callable which takes a whole record of an array or of a `soa` ended in an internal error of
the compiler. They load the record as `map`, `where` and `scan` do. `reduce` and `scan` over an array inside of a record
took the type of the accumulator for that of the element and were refused; `element_ty` now gives it for every source.

| Cell | Owner |
| --- | --- |
| Which callables may be left out | `only_calls_which_nobody_can_miss_are_left_out` |
| 26 forms of `any` and `all` over numbers of one to eight bytes, texts, records, columns, with `map` and `where`, in blocks of every length, with and without an overlap, and one after another, and `reduce` over records, for each length up to 300. The deciding element is nowhere, at every place up to length 40, and then first, second and last of each eight | `any_and_all_find_the_element_wherever_it_is` |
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
| `u8`, letters, digits and two signs, as in `base64url` | 4.8 / 4.5 | 4.7 / 2.8 | 8.2 / 4.0 | 12.9 / 8.0 | 63 / 58 | 240 / 230 |
| `i32`, five ranges | 4.4 / 5.1 | 7.6 / 8.6 | 14.3 / 15.2 | 33 / 35 | 300 / 307 | 1,200 / 1,210 |
| `i64`, `x % 1000 == 999` | 4.3 / 4.6 | 8.7 / 8.4 | 16.6 / 17.0 | 42 / 41 | 370 / 370 | 1,430 / 1,500 |
| `str`, `==` with a text of the same length | 4.8 / **7.1** | 9.9 / 8.6 | 17.1 / 16.4 | 40 / 40 | 380 / 385 | 1,500 / 1,510 |
| Record, two texts `==` | 6.0 / 6.0 | 13.6 / 15.5 | 27 / 30 | 81 / 86 | 730 / 753 | 3,500 / 3,610 |
| `str`, `<` | 21 / 21 | 76 / 72 | 152 / 146 | 406 / 393 | 3,987 / 3,879 | 15,920 / 15,490 |

The loop for the five texts of the fourth row has the same instructions as before, at another place in the machine code.

Long predicates over `i64`, cycles for one element without a hit, last block with an overlap / without:

| Predicate | 5 | 17 | 36 | 100 | 4,000 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Sum of eleven products with a literal | 2.25 / 2.44 | 1.31 / 0.90 | 0.89 / 0.76 | 0.73 / 0.67 | 0.64 / 0.55 |
| Polynomial of the fourth degree | 3.78 / 3.20 | 4.03 / 2.31 | 2.84 / 2.13 | 2.32 / 2.09 | 2.01 / 2.01 |
| Five ranges | 5.24 / 3.84 | 3.48 / 2.25 | 2.40 / 2.01 | 1.93 / 1.79 | 1.68 / 1.68 |
| Record, three fields | 3.25 / 3.64 | 3.13 / 2.13 | 2.09 / 1.78 | 1.65 / 1.52 | 1.41 / 1.39 |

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

Two more came with the inspection of `3d0488b0`, both valid:

| Finding | Fix |
| --- | --- |
| "However long the predicate is" contradicted the text below the table, and the overlap computed a long predicate twice: 17 numbers with a polynomial 5.6 → 10.6 ns | An overlap only for little work; the text above |
| `any_and_all_find_the_element_wherever_it_is` had only elements of eight bytes and more, so blocks of 128, 64 and 8 never ran, and it never tried the last element of a block | Elements of one, two and four bytes; the last of each eight |

One more came with the inspection of `480f3df3`, valid:

| Finding | Fix |
| --- | --- |
| All forms over elements of one, two and four bytes had little work, so blocks of 128, 64 and 8 ran only with an overlap | Four forms with more than 16 bytes of work |

Found beside it, older than this plan: `reduce` and `scan` over an array inside of a record were refused. Fixed with
`element_ty`.

## Left

- A predicate of another module is not known to be total. The interface of a module could say so.
- `any` and `all` of `json.scan` read every row, since a malformed one behind the hit is an error.
