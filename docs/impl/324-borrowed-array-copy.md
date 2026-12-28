# Direct copies of borrowed scalar arrays

[The slice specialization in Rust](https://github.com/rust-lang/rust/blob/1.85.0/library/alloc/src/vec/spec_extend.rs#L50-L59)
[appends a contiguous run](https://github.com/rust-lang/rust/blob/1.85.0/library/alloc/src/vec/mod.rs#L2494-L2500).
At align-llm `525be941`, `tokenizer_qwen2.align` and
`native_cuda_generation.align` contain counted copies of token IDs and
bytes. Preserve independent storage while exposing that loop to LLVM.

## Implementation closure

| Boundary | Invariant and owner |
| --- | --- |
| Formation | Reuse the entire checked factory skeleton from [Plan 287](287-counted-array-builders.md) and [Plan 323](323-exact-count-builders.md). Keep their by-value admission separate. For a copy require one shared borrow of a dynamic array with the same primitive element type as the result. Require the direct length of that parameter for both constructor and test and its direct index at the induction local as the pushed value. Reject different locals, offsets, casts, extra statements, writes, early exits, captures, bool, mutable borrows, slices, regions and control joins. Driver `m12_array_builder::counted_builder_borrowed_copy` checks acceptance and near misses. |
| Borrow and lifetime | Load only the original bound place through existing borrowed lowering. No temporary owner. No move from the input, nulling, Drop or donation. No operation can mutate or release it. Only the private builder was in the two cleanup lists and its flag remains false. The new allocation is independent of the source. The returned array owns its payload with cleanup bit true, even at length zero. Exercise distinct writes, reuse, replacement and drops in `counted_builder_whole_units_and_cache`. |
| Extent and publication | Use the same operand for length and indexed reads. Allocate once with that unmodified length and target stride before loading elements. Preserve size and payload failure before reads. The only load and store are dominated by the existing nonnegative induction and exact bound test. Publish only after all elements are written. Keep ordinary paths for branches, early exits, errors, joins and malformed input. Inspect MIR and raw LLVM in `counted_builder_borrowed_copy`. |
| Allocation and compilation | Remove the private heap header and its test-only 64-byte accounting, including at zero. This also removes its possible allocation failure. As in Plan 287, no intervening callback, observable header or recoverable failure. Preserve the original payload request and owner. No new operation, ABI, interface or cache format. Checked concrete functions only, retaining whole-program, per-unit and cache replay coverage in `m12_array_builder`. |
| Cost | Compare identical u8 and i64 source bodies on short, empty, odd and long inputs. Check each byte, independent mutations and release, then measure linked calls. Inspect generated code without requiring a specific instruction. |

## Linked copy

Export the existing `copy_bytes` and `copy_i64` bodies on Apple M1 with
release, cache off and baseline CPU. Link both objects against one runtime
with an LLVM bridge for the borrowed descriptor and cleanup bit. Check
sizes 0 through 4,097 and the eight measured lengths. For both types the
4,106 checks per version agreed on contents, pointer separation, lifetime
and mutations in both directions.

Prepare the source outside the timer. Include destination ownership and
disjointness checks, endpoints and release. Use one warm batch followed by
twelve alternating pairs, 200,000 calls per batch up to 16 elements and
floor(8,000,000 / n) otherwise. Median thread CPU ns per call follow.

| Elements | u8 original | u8 direct | i64 original | i64 direct |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 21.42 | 6.88 | 21.96 | 6.85 |
| 1 | 33.34 | 16.58 | 33.65 | 16.66 |
| 7 | 44.42 | 17.63 | 44.14 | 19.48 |
| 16 | 79.36 | 20.62 | 62.68 | 19.57 |
| 256 | 581.81 | 22.32 | 587.75 | 52.74 |
| 1,025 | 2,234 | 41 | 2,339 | 175 |
| 65,536 | 141,004 | 1,042 | 143,468 | 8,211 |
| 131,072 | 283,881 | 1,795 | 284,603 | 17,583 |

Each direct copy was faster in all twelve pairs. The optimized loops
load and store four 16-byte vectors per iteration. Combined Mach-O text
of the two exports increased from 312 to 384 bytes. The timings reuse
the same source in a batch and describe hot copies only.
