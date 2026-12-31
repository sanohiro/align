# Loops which append are unrolled

Candidate 21 of the [survey](468-survey-of-generated-code.md#21-loops-to-unroll). `xs.where(p).map(f).to_array()` took 2.1 cycles for each
element after [plan 484](484-filtered-arrays-without-branches.md), and `xs.where(p).to_array()` one. The loop with the `map` counts, compares and
jumps for each element, which is a third of its instructions.

LLVM [unrolls a small loop for processors of
Apple](https://github.com/llvm/llvm-project/blob/release/22.x/llvm/lib/Target/AArch64/AArch64TargetTransformInfo.cpp#L5283-L5289) only if it stores
what it has loaded or the first operation on that. For others it does not do it at all.

## Rule

A loop gets `llvm.loop.unroll.count` 4 on the jump back to its start if its body

1. is one block,
2. writes one number, `bool` or `char` at the end of an array, and
3. moves that end if the number is to stay, and changes nothing else.

These are the loops which plan 484 writes for `to_array`, `sort`, `sort_by_key`, `sort_by`, and `par_map` in one thread. The jump is known by its
shape in the MIR, so no pass has to carry anything. All other loops are left to LLVM.

## Closure

| Cell | Owner |
| --- | --- |
| Which loops have the count, and each a name of its own | `a_loop_which_appends_numbers_is_unrolled` |
| The same elements for lengths 0 to 70, which have every rest after rounds of four | `a_filtered_array_has_the_kept_elements_in_their_order` of plan 484 |

The unit tests of `align_codegen_llvm` pass. The real programs have the same size of machine code, since none of them has such a loop. A
build takes the same instructions.

## Measured

Apple M1, cycles for one element of 50,000, the same for 1, 50 and 90 % kept:

| | Before | Now |
| --- | ---: | ---: |
| `where` and `map(x * 3 + 1)` of `i64` | 2.05 | 1.15 |
| `map(x * 3 + 1)` and `where` | 2.05 | 1.25 |
| Two `where`, one with a remainder, and `map` | 3.1 | 2.4 |
| `where` alone, or one operation behind it, which LLVM unrolls itself | 1.0 | 1.0 |

With 12 elements 3 to 6 % less. The small programs with new numbers at each call: `where` over `i32` and `i64` 2.18 to 1.72, with `map` 2.82 to
2.30. The machine code of a loop with a `map` grows by 160 to 250 bytes.

Not measured: x86-64, where no loop of this kind was unrolled.

## Rejected

| Trial | Why |
| --- | --- |
| Two or eight elements in each round | Two: 1.45. Eight: as four, with 20 % more machine code |
| Unrolling `scan`, `partition` and records | The same time: the total, the two ends, or the bytes to write take it |
| A mark on the slow copy of a loop with checks, that it needs no vectors | [Plan 69](69-loop-facts-plan.md) keeps the loop with its checks beside the one without, and LLVM gives vectors to both. With `llvm.loop.vectorize.enable` false on 15 of them the machine code of the small programs was 3 % smaller and no loop faster |

## Left

What the checks of the loops cost, which was measured for this too, is in the
[survey](468-survey-of-generated-code.md#5-checked-reads-in-nests-of-loops).
