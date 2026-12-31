# Lists of characters and ranges in pipelines

Found by the inspection of [plan 473](473-any-and-all-stop-early.md#review), from the group "pipelines" of the
[survey](468-survey-of-generated-code.md).

`text.bytes().where(fn c { c == 32 || c == 9 || c == 10 || c == 13 }).count()` had no vectors: `||` was lowered to a branch for
each comparison. LLVM removes such a branch only if one comparison is behind it, and makes a
[`switch`](https://github.com/llvm/llvm-project/blob/1ab49a973e210e97d61e5db6557180dcb92c3e98/llvm/lib/Transforms/Utils/SimplifyCFG.cpp#L5227-L5355)
out of comparisons of one value with several literals or short ranges. A loop with a `switch` gets
[no vectors](https://github.com/llvm/llvm-project/blob/1ab49a973e210e97d61e5db6557180dcb92c3e98/llvm/lib/Transforms/Vectorize/LoopVectorizationLegality.cpp#L1591)
on ARM64 and x86-64. C and Rust have the same loss. The library of Rust writes
[`|` and not `||`](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/core/src/num/mod.rs#L883-L885)
between the ranges of `is_ascii_alphanumeric`.

## Rule

**A function may have two forms.** The one with branches is what the program says: the right side of `&&` and `||` and the
arms of an `if` are evaluated where they are needed. The computed form evaluates both sides and both arms, and chooses. A
loop can have vectors only with the second, and a loop which has none is faster with the first. So the loop decides
(`align_mir::computed`):

- **The computed form is for loops which could have vectors.** All callables of the pipeline compute numbers, and nobody can
  tell that a call is missing (the check of [plan 473](473-any-and-all-stop-early.md#rule)). A `where` stands only before
  `count`, `sum`, `min`, `max`, `any` and `all`: behind one, `to_array`, `reduce` and the others need to know how many elements
  are left.
- **Everybody else calls the form with branches:** a loop, an `if`, `scan`, `partition`, the key and the comparator of a
  sort, a function value, another unit. If both are wanted, the function exists twice, the second one as `name$computed` and
  only inside of the unit.
- **What is skipped may take 128 bytes of operands,** eight registers. A multiplication of 64 bits counts four times, since no
  common processor has it in vectors. Functions which are called count with what they compute.
- **Only values are computed without need.** An arm or a right side with a binding or a `return` stays behind its branch.

The limit is measured. With 32 bytes three ranges over `f64` lose their vectors, 13.3 instead of 2.5 cycles. Without one a
predicate whose first comparison is almost always false took up to 5 times longer.

| Cell | Owner |
| --- | --- |
| Which function has which form, for each kind of loop and caller, and the limit | `a_loop_which_could_have_vectors_gets_the_computed_form` |
| Lists and ranges in a lambda, a named function, over a field, through calls, as a local before an `if`, and in `any` have vectors; `where` with `to_array` and a loop keep the `switch`, also if they share the function | `a_list_of_characters_is_computed_where_a_pipeline_calls_it` |
| A right side which prints, divides or reads an array is evaluated only where the left does not decide; nested forms with `!`, `if` and calls have the same value in both forms, also in `par_map` | `a_right_side_which_somebody_can_notice_is_left_out` |
| Both forms in the unit of the function and in one which imports it | `a_function_in_both_forms_is_one_function_to_other_units` |

## Measured

Apple M1 with other work beside it, cycles for one element, least of 18 runs in turns. "First" is the rule of the commit
`d8276844`, which the review below refused.

| Case | Elements | Before | First | Now | C or Rust |
| --- | ---: | ---: | ---: | ---: | ---: |
| `where` and `count`, four characters | 100,000 | 1.75 | 0.78 | 0.78 | 2.00 |
| `where` and `count`, seven characters | 100,000 | 2.72 | 0.85 | 0.85 | 2.73 |
| `where` and `count`, seven characters | 100 | 2.89 | 0.98 | 0.98 | 2.88 |
| `where` and `sum`, seven characters | 100,000 | 3.40 | 1.64 | 1.64 | |
| `where` and `count`, five ranges of `f64` | 100,000 | 13.3 | 2.50 | 2.50 | |
| `any`, three short ranges and two values of `u8` | 4,000 | 2.66 | 0.18 | 0.18 | 2.01 |
| `where` and `count`, three ranges of a field of a record | 4,000 | 1.16 | 1.07 | 1.07 | 1.07 |
| `hit := …` over seven characters, then `if hit` | 100,000 | 0.17 | 3.13 | 0.17 | 3.52 |
| `where(x > 1000 && …)` with three polynomials of `i64`, rarely true | 100,000 | 1.00 | 4.64 | 1.00 | |
| The same over `i32` | 100,000 | 1.00 | 1.44 | 1.44 | |
| The same over `i32`, true for a half | 100,000 | 9.75 | 1.42 | 1.42 | |
| `where` and `to_array`, letters | 100,000 | 3.60 | 4.14 | 3.53 | 4.38 |
| `where` and `reduce`, letters | 1,000 | 2.51 | 3.94 | 2.51 | |
| Loop which finds words with a function of a pipeline | 1,000 | 2.77 | 3.19 | 2.77 | |
| `map` with `if` over seven characters | 4,000 | 0.18 | 0.18 | 0.18 | 3.48 |
| The same | 16 | 0.58 | 0.58 | 0.77 | 3.41 |

Two cases pay for it: a predicate over 32 bits which is almost always decided by its first comparison, and `map` with `if`
over 16 bytes, where LLVM now takes 64 bytes in a turn and enters the loop for the rest 3 cycles later.

The machine code of align-llm, align-media, align-voice and align-pipeline is the same to the byte: their pipelines have no
such predicate. A build of align-llm does the same work, 269.4 G instructions (269.7 before). Not measured: x86-64 and Linux.

## Review

One inspection of the commits `3d0488b0` and `d8276844`: six findings, all valid, no wrong result in about 6,900 random
functions. Two concern [plan 473](473-any-and-all-stop-early.md#review). The other four have one cause: the rule looked at the
function, but only its caller knows whether a value or a branch is wanted.

| Finding | Fix |
| --- | --- |
| `hit := a \|\| b …; if hit { 1 } else { 0 }` in a `map` lost its vectors, 0.18 → 3.0 cycles | The computed form chooses between the arms too, so no branch is left |
| The limit of 16 nodes held for each right side, so a chain of `&&` computed any amount without need, up to 5.3 times slower | One limit for the function, in bytes of operands |
| A predicate which a pipeline and a loop share made the loop up to 1.9 times slower | Two forms |
| `where` before `to_array` and `reduce` was slower with ranges of characters, since it branches on each of them | These call the form with branches |

Found while fixing them: `sort_by`, `scan`, `partition` and `json.scan` were not counted as callers.

## Left

- `count` over bytes takes 0.5 to 0.9 cycles, because every lane is widened to 64 bits at once. Sums of one byte in blocks
  of 255 would take less than 0.1. The same holds for `sum` of `i8` and `u8` into a wide type.
- A predicate of another module which is not inlined has only the form with branches.
- `where` before `to_array` has branches. Without vectors it could still write every element and move on only for those
  which are kept: a candidate of the [survey](468-survey-of-generated-code.md).
