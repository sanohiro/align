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

**Little work is done in blocks.** The predicate is computed for all elements of a block, without a branch, and one test
follows. The length of a block is a constant, so LLVM computes it in vectors. The last block ends with the input and may
begin inside the one before it. A second, smaller block takes inputs which are shorter than the first:

| Bytes of the widest element | Lengths of a block |
| --- | --- |
| 1 | 128, 32, 8 |
| 2, 4 | 64, 8 |
| 8 | 16, 4 |
| Texts, records | 16 |

A `where` before it is part of the block: a rejected element decides nothing.

**Much work has a test for each element.** That is a predicate which orders texts, searches in them, or is long. `==` of
texts is little work, because their lengths differ as a rule; one test for each element made it twice as slow.

Rust looks at [four vectors at a time](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/core/src/slice/cmp.rs#L431-L455),
but only in `contains`; its `any` is a branch for each element. Highway does the same with
[`AnyOf`](https://github.com/google/highway/blob/09c104a2c48e2e7f60ddb7c76b1b608b7a288254/hwy/contrib/algo/find-inl.h#L172).
Both go on with single vectors and single elements behind the last block. The overlapping block replaces that.

`any`, `all` and `reduce` with a callable which takes a whole record of an array ended in an internal error of the
compiler. They load the record as `map` and `where` do.

| Cell | Owner |
| --- | --- |
| Which callables may be left out | `only_calls_which_nobody_can_miss_are_left_out` |
| 14 forms of `any` and `all` over numbers, texts, records, columns, with `map` and `where`, for each length up to 300 and the deciding element at every place or nowhere | `any_and_all_find_the_element_wherever_it_is` |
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
| No hit, `where` and `any` | 4,000 | 1.53 | 1.67 | 2.07 |
| No hit, field of a record | 4,000 | 0.418 | 0.370 | 1.01 |
| No hit, `i64` | 16 | 0.827 | 0.515 | 1.51 |
| No hit, `i32` | 16 | 0.578 | 0.518 | 1.51 |

Without a hit a long input takes up to 9 % longer, which is the test of each block. A short one is faster for almost every
length up to 100, because it needs no loop for the rest: 31 numbers of eight bytes 5.4 ns before and 3.2 after.

The machine code of `any` over `i8` grows from 328 to 520 bytes, over `i64` it shrinks from 436 to 344. With two lengths for
`i8` it would be 260 to 380, and inputs of 8 to 15 or of 64 to 100 would be up to 2.5 times slower than before.

No program of align-llm, align-media, align-voice, align-pipeline or align-edit has `any` or `all`. Their machine code is
the same, and so is the work of a build. Not measured: x86-64 and Linux.

## Left

- A predicate of another module is not known to be total. The interface of a module could say so.
- `any` and `all` of `json.scan` read every row, since a malformed one behind the hit is an error.
