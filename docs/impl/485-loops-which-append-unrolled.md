# Loops which append are unrolled

Candidate 21 of the [survey](468-survey-of-generated-code.md#21-loops-to-unroll). `xs.where(p).map(f).to_array()` took 2.1 cycles for each
element after [plan 484](484-filtered-arrays-without-branches.md), and `xs.where(p).to_array()` one. The loop with the `map` counts, compares and
jumps for each element, which is a third of its instructions.

LLVM [unrolls a small loop for processors of
Apple](https://github.com/llvm/llvm-project/blob/release/22.x/llvm/lib/Target/AArch64/AArch64TargetTransformInfo.cpp#L5283-L5289) only if it stores
what it has loaded or the first operation on that. For `x86-64-v2`, Cortex-A72 and Neoverse it does two elements in each round, for `znver4` eight.

## Rule

A loop gets `llvm.loop.unroll.count` 4 on the jump back to its start if

1. it is one of those which plan 484 writes without a branch, for `to_array`, `sort`, `sort_by_key`, `sort_by`, and `par_map` in one thread,
2. its elements are numbers, `bool` or `char`,
3. all its callables, also those before the first `where`, compute without a loop and cannot end the program, and work with at most 128 bytes of
   operands together, and
4. its end is not a constant of 32 or less: then LLVM writes out all rounds.

The lowering of the pipeline knows all this and writes the header into `Function::unrolled`, beside `exceptional_edges`. The profiles `small` and
`tiny` leave the count out. All other loops are left to LLVM.

## Closure

| Cell | Owner |
| --- | --- |
| Which loops have the count, that it is 4, that each has a name of its own, and that LLVM follows it | `a_loop_which_appends_numbers_is_unrolled` |
| `small` and `tiny` have no count | `small_profiles_unroll_no_loops` |
| The header keeps its number when blocks are removed | `known_drop_flag_simplification_remaps_exceptional_edges` |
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

By the operations in the `map`, one half kept:

| | 2 | 4 | 8 | 16 | 24 | 32 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| One element in each round | 2.5 to 3.0 | 2.4 | 2.9 | 4.8 | 6.5 | 9.7 |
| Four | 1.3 to 1.8 | 1.8 | 2.6 | 4.4 | 6.1 | 10.5 |

The bound of 128 bytes is 16 operations on `i64`.

Not measured: x86-64. There a loop does four elements now and did two.

## Rejected

| Trial | Why |
| --- | --- |
| Two or eight elements in each round | Two: 1.45. Eight: as four, with 20 % more machine code |
| Unrolling `scan`, `partition` and records | The same time: the total, the two ends, or the bytes to write take it |
| A mark on the slow copy of a loop with checks, that it needs no vectors | [Plan 69](69-loop-facts-plan.md) keeps the loop with its checks beside the one without, and LLVM gives vectors to both. With `llvm.loop.vectorize.enable` false on 15 of them the machine code of the small programs was 3 % smaller and no loop faster |

## Left

What the checks of the loops cost, which was measured for this too, is in the
[survey](468-survey-of-generated-code.md#5-checked-reads-in-nests-of-loops).

## Review

One independent reading of the first commit, with 40 random programs in five profiles, found no wrong result. It found seven other things, all valid:

| Finding | Correction |
| --- | --- |
| `small` and `tiny` unrolled too: 104 to 252 bytes | They leave the count out |
| No bound for what is before the first `where`: a callable with a loop 412 to 1,808 bytes, three long ones 31 to 144 KB and 2.6 times the instructions of the build | Rule 3 |
| A division or a checked index before the `where` keeps the count in each round, so only the code grew | Rule 3 |
| No test looked at the count | The test reads the node and the stores after the optimization |
| LLVM does unroll for others than Apple | Said here |
| Literals of 5 to 16 elements had been written out, and were 3 to 10 % slower in a function which returns the array | Rule 4 |
| The survey said that `vec_by_block` takes the time of C and had old numbers for candidate 19, and the handoff counted 13 candidates as done instead of 12 | Corrected |

The first form recognized the jump by its shape in the MIR. The lowering decides now, which knows the callables, so that code is gone.
