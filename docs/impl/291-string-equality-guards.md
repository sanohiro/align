# Dynamic string equality guards

Extend [Plan251](251-string-predicate-specialization.md)'s paired
normalization to byte and ASCII-case equality. Both use the same
`str_prims.rs` in the static library and the guarded runtime bitcode.
With two dynamic inputs, the previous byte equality code on arm64 retained
a sign branch, two conditional lengths, two substitute pointers and a second
length comparison under LLVM 22. Resolve the pair before forming either slice.

## Implementation closure

| Boundary | Invariant and owner |
| --- | --- |
| Length and pointer admission | Different lengths and equal negative lengths are unequal. Empty pairs and equal nonnegative views are equal. For equal positive lengths representable by `isize`, one null fails and two nulls agree. Preserve the two empty slices for an equal positive length beyond `isize::MAX` on narrow hosts. Runtime `str_equality_range_matrix` checks both entry points, signed extrema, pointer combinations and length precedence. |
| Byte access | Retain `safe_slice` on both exact admitted ranges. Compare bytes or fold ASCII letters only. The same matrix checks offsets, overlap, distinct storage, embedded NUL, high bytes and changed bytes against Rust slice predicates. |
| Control and ownership | All paths return 0 or 1. The two views stay borrowed for the call. No allocation, retained pointer, move, drop, replacement, user control flow, MIR or type change. The unsafe contract still requires valid initialized nonempty ranges. |
| ABI and code generation | Keep Plan20 signatures, effects, four guarded symbols, Plan70 admission and digest-based invalidation. No new external call, feature or inline policy. Existing driver `rt_lto` owners cover artifact and fallback. Generic, imported and whole-program callers keep identical semantics. |
| Evidence | Compare standalone Rust objects and alternating native probes with dynamic equal and unequal lengths, same-view, byte and ASCII-case controls. Local results do not qualify R109's linked application target. |

## Local qualification

The 2026-12-28 comparison of `9b616bd5` and the shared guard on macOS arm64
(Apple M1, rustc 1.96.1, LLVM 22) used the driver's standalone Rust flags
`-O -Ccodegen-units=1 -Cpanic=abort`. Both object and bitcode retain the four
definitions and only the `memcmp` import. The two predicates together shrink
from 272 to 232 arm64 code bytes, the four-function object from 452 to 412.
A smaller null-only variant (392 bytes) retained both sign branches and was
slower on both mixed inputs in the initial alternating comparison.

An independent LLVM 22.1.8 reduction links the bitcode into three wrappers
for dynamic byte equality, dynamic ASCII-case equality and equality against
`"sample"`. Strip target string attributes on the runtime definitions,
internalize them, run default O2 and lower with `llc -O2 -mcpu=generic`.
The three wrappers' combined `__text` drops from 352 to 308 bytes and
`tbz`/`tbnz` on bit 63 from two to zero. The literal's instructions stay
the same. Negative lengths still fail.

The native medians below use milliseconds across 12 paired samples with
reversed order on alternate runs. Each sample calls the standalone object
2,097,152 times over 4,096 passes of 512 rows. Each input starts at 1–64
bytes, with one extra byte for a length mismatch. The mixed set includes empty pairs, equal and
changed bytes, case changes, length mismatches and identical pointers.
Check each row against Rust slices before timing and the sum afterward.

| Input | Byte before | Byte after | ASCII-case before | ASCII-case after |
| --- | ---: | ---: | ---: | ---: |
| Mixed | 7.859 | 7.106 | 44.349 | 34.685 |
| Equal bytes in separate storage | 10.027 | 9.215 | — | — |
| Last byte changed | 10.362 | 9.381 | — | — |
| Case changes only | — | — | 77.160 | 62.126 |
| Different lengths | 2.934 | 2.868 | 2.940 | 2.868 |
| Identical view | 2.803 | 2.922 | 2.868 | 2.873 |

The identical-view byte control took 4.2% longer locally. The mixed
workload and separate-storage comparisons drove the choice of guard.
