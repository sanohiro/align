# Widening a borrowed byte range

The identity-width path in align-llm's vision resize widens a row span
to i32 before filtering or appending. Compare
[OpenCV's contiguous conversion loop](https://github.com/opencv/opencv/blob/4.12.0/modules/core/src/convert.simd.hpp#L95-L122)
and its [u8 to i32 instantiation](https://github.com/opencv/opencv/blob/4.12.0/modules/core/src/convert.simd.hpp#L172-L176).
Use [Plan 323](323-exact-count-builders.md) only where the allocation
already precedes all reads. The input length is independent of the count.

## Implementation closure

| Boundary | Invariant and owner |
| --- | --- |
| Recognition | Require the checked factory, a single shared borrowed byte slice and by-value i64 offset and count parameters. The constructor capacity and bound must be that same count. Accept only integer widening of the slice's u8 read at offset plus the induction local, in either order. Keep other casts, widths, modes, initial capacities, joins, early returns, extra work and error propagation on their existing paths. Extend `m12_array_builder` positive and fallback IR cases. |
| Failure order | Use the existing checked allocation, then the existing per-element expression lowering inside the count test. A negative or overflowing capacity fails first. An empty count does not evaluate the offset or read the source. Preserve wrapping addition, byte range failure arguments and the checked read before each store. A range failure aborts without unwinding in either version. No speculative loads or new bounds assumptions. Check empty, negative, short, overflow and shifted cases with `m12_array_builder` and retain `runway_a2_binary_codec` guard coverage. |
| Storage | Reuse typed HIR, scalar allocation stride, independent ownership, initialized count, dynamic cleanup bit and normal Drop. No input move, nulling or cleanup, no partial publication, new IR, unsafe operation or ABI change. No generic, interface or cache representation change. Verify independent writes, replacement and the retained borrow across whole, unit and cache execution. |
| Measurement | Compare baseline arm64 release objects, time isolated conversions with one runtime and verify all elements, endpoints, source retention, disjointness and cleanup. Keep excess capacity as a control. |

## Local results

The arm64 macOS release build of `widened` from
`align-llm/src/vision_resize.align` at `525be941` kept the range
failure edge and lost all three builder calls. LLVM widened 16 bytes
to 16 i32 values per vector iteration. The isolated text grew from
176 to 296 bytes. Reserving one extra slot produced identical objects
before and after.

Link both versions to one runtime. For each function and version,
1,614 cases checked all bytes, lengths, ownership, source retention
and independent writes. Median thread CPU over 12 alternating pairs
at offset 3,073 fell from 411 to 11 µs for 196,608 values and from
6.60 to 0.20 ms for 3,145,728. Both improved in every pair. This
includes result checks at both ends and release. It excludes image
filtering and input generation.
