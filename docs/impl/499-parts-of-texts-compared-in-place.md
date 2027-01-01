# `starts_with` and `ends_with` of a short literal in place

[Plan 455](455-short-literals-compared-in-place.md) compares a text with a short literal in the program. `s.starts_with("pub ")` was left to the inlined
body of the runtime, which asks whether a pointer is null, compares the bytes with `memcmp`, and makes an `i32` of the answer.

## Rule

As for `==`: with the bodies of the runtime in the program, and a part of a known length of at most 16 bytes, the program asks whether the text is long
enough, and then compares one or two words at the beginning or at the end of the text. An empty part is true by the length alone, in every profile. All
others call the runtime. Both use `same_bytes_if`.

## Closure

| Cell | Owner |
| --- | --- |
| Parts of 0 to 18 bytes, each byte changed, a text one byte too short, as long, longer and empty, in an allocation of its own size, with and without the bodies | `parts_of_every_length_see_their_own_bytes` |
| The limit of 16 bytes, and the call without the bodies | `only_a_longer_part_calls_the_runtime` |
| Order, ownership, ABI, profiles | As in plan 455: nothing changes |

## What others do

Rust compares the slices, and LLVM expands the `memcmp` of a known length whose result is only compared with zero
([`ExpandMemCmp.cpp`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.0/llvm/lib/CodeGen/ExpandMemCmp.cpp)).

## Measured

Apple M1, cycles for each text of `ws.where(fn w { w.starts_with("ab") }).count()`:

| | Before | Now | Rust |
| --- | ---: | ---: | ---: |
| 16 texts | 2.73 | 1.70 | 1.89 |
| 4,000 texts | 2.24 | 1.30 | 1.64 |

The consumers have about 280 such calls with a literal. Their programs take the same time. The indexer of align-llm has 2.1 % more instructions in 0.5 % fewer
cycles: both words are compared before the branch.
