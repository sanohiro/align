# Compare a text with a short literal in place

Three of four comparisons with `==` in the main program of align-llm have a literal on one side, 1,369 of
1,825. The optimizer takes the length of the literal into the inlined comparison of the runtime, but leaves
the call of `memcmp` for the bytes, because the comparison there is written for any length.

## Rule

Where the bodies of the runtime are linked into the program (`--rt-lto`, the default of `release` and `fast`), a comparison of two texts with `==` or `!=`, one of which has a constant length of at most 16 bytes, is
emitted as a comparison of the lengths and, if they are the same, of the bytes. The bytes are read as one
word of 1, 2, 4 or 8 bytes at the beginning, the greatest which is not longer than the text, and another of
the same size at the end, which may overlap the first. The two differences are joined, so there is one
branch for the length and one for the bytes. All other comparisons call `align_rt_str_eq` as before.

## Cells

| Cell | Rule and owner |
| --- | --- |
| Reads | Only after the lengths are found to be the same, and only bytes of the text. Loads have an alignment of one. `literals_of_every_length_see_every_byte`: lengths 0 to 19, each byte changed, the literal on both sides, an odd address, two literals, with and without the bodies. |
| Empty literal | The comparison of the lengths alone, in every profile. No pointer is read, so a view without an address is fine: the same owner, with an empty clone. |
| Limit | `only_a_longer_literal_calls_the_runtime`: 16 bytes in place, 17 by a call, and all but the empty one by a call without the bodies. |
| Order and ownership | Both operands are evaluated before, as they were. They stay borrowed. No allocation, no change of MIR or of a type. |
| ABI | No symbol and no signature changes. The bytes are only compared for equality, so the order of bytes in a word does not matter. |
| `match` on literals | Unchanged. [Plan 72](72-string-literal-match-plan.md) promises the call at the end of its tree. |
| Profiles | `small`, `tiny`, `dev` and `--no-rt-lto` keep the call. In place, the code of align-pipeline grew by 1.4 % (`small`), 1.7 % (`tiny`) and 1.5 % (`dev`). |
| Longer literals | The gates of `--rt-lto` which want to see the body of the runtime, also that of `thin_lto_sv.rs`, now use a literal of 18 bytes. |

## Measurements

Apple M1, `release`, set `text-literals`, microseconds for 1,000 comparisons, best of six runs of each
version in turn.

| Case | Before | After | Change |
| --- | ---: | ---: | ---: |
| Equal, 3 bytes | 4.042 | 3.666 | -9 % |
| Equal, 4 bytes | 1.625 | 1.250 | -23 % |
| Equal, 12 bytes | 1.708 | 1.416 | -17 % |
| Equal, 36 bytes, a call as before | 2.416 | 2.416 | 0 % |
| Another length | 3.417 | 3.417 | 0 % |
| Another text of the same length | 1.541 | 1.250 | -19 % |
| Chain of eight literals, mixed | 11.375 | 10.041 | -12 % |
| Chain of eight literals, none equal | 1.916 | 1.416 | -26 % |

| Program | Machine code before | After | Instructions of `emit-obj` before | After |
| --- | ---: | ---: | ---: | ---: |
| align-llm | 1,813,432 | 1,807,360 | 350.9 thousand million | 349.6 |
| align-pipeline | 705,960 | 701,204 | 113.5 thousand million | 113.8 |

## Sources

LLVM does the same with a `memcmp` of a constant length whose result is only compared with zero
([`ExpandMemCmp.cpp`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.0/llvm/lib/CodeGen/ExpandMemCmp.cpp)).
It is not reached here, because the length is not a constant where the optimizer meets the call.
