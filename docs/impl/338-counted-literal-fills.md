# Counted fills with a proven nonnegative bound

The media guide raster's `empty()` pushes 3,145,728 zero bytes per
frame. Its capacity and equality guard use the same literal.
[Rust's byte fill specialization](https://github.com/rust-lang/rust/blob/1.96.0/library/alloc/src/vec/spec_from_elem.rs#L44-L57)
reserves once and initializes a contiguous range. Expose the existing
[Plan 287](287-counted-array-builders.md) store loop to LLVM for this
ordinary factory as well. Keep the pass independent of byte width,
fill value, vector size and backend.

## Implementation closure

| Boundary | Invariant and owner |
| --- | --- |
| Admission | Retain the complete scalar factory, immediate value, type, parameter, origin, index, increment and cleanup checks. Also accept matching nonnegative i64 literal capacity and bound. For equality require a nonnegative i64 literal bound or the exact [Plan 323](323-exact-count-builders.md) checked parameter capacity. Zero-capacity equality with an unconstrained parameter, negative limits, mismatched capacities, arithmetic, aliases, captures, early exits, joins, conversions, bool and region controls remain on ordinary lowering. Keep copy recognition separate. |
| Trip count | Continue to use the single checked allocation count for both the header and result. Matching explicit capacity fails before the loop if negative or oversized. For every admitted equality guard the counter starts at zero, increases by exactly one, reaches the bound without signed overflow and exits before another increment. Preserve the existing clamp for zero-capacity greater-or-equal fills. |
| Storage | No new allocator, return form, ABI, local owner, move or cleanup. Preserve the null empty result, one initialized element per successful iteration, no source nulling, the fresh result cleanup bit, normal Drop and failure precedence. Typed HIR, monomorphs, interfaces and per-unit compilation retain the same representations. |
| Verification | Extend `m12_array_builder` with direct and fallback IR cases and execution. Retain the matching parameter failure, storage, whole and unit owners. Compare same-source release objects, owned bytes, lengths and cleanup from zero through the guide raster size. Inspect the optimized loop, linked calls and object text. |

## Local results

Kept the widened proof. A single arm64 macOS baseline release object
contained nine factories, varying only the length from zero to 3 MiB.
The optimized IR lost all 32 builder calls. LLVM selected a memset for
the original media size, lowered to bzero. Object text fell from 1,516
to 436 bytes. The source bodies, caller and release runtime were fixed
across both compilers, with runtime LTO disabled.

Each version passed an untimed full-byte check, including the cleanup
bit, null empty result and release. The native caller then checked
length, ownership and endpoints and freed each result. Each side
warmed up before twelve alternating pairs. Median thread CPU ns per
call follow.

| Bytes | Before | After |
| ---: | ---: | ---: |
| 0 | 5.52 | 4.91 |
| 1 | 17.61 | 14.12 |
| 16 | 48.31 | 13.88 |
| 1,025 | 2,169.55 | 36.71 |
| 65,536 | 141,248.30 | 911.89 |
| 3,145,728 | 6,625,690.12 | 17,248.69 |

A separate run summed every output byte before release. At 3 MiB
the median moved from 6.81 to 0.202 ms, with 16 calls per sample.
These are repeated warm factory calls. Frame rendering and encoding
are outside the measurement.
