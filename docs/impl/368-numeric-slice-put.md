# Bulk numeric slice serialization

[Go's encodeFast](https://github.com/golang/go/blob/go1.25.0/src/encoding/binary/binary.go#L431-L553)
separates fixed scalar encodings from general marshaling. In align-media
`layers.ids`, one immutable i64 slice is already in the requested
byte order. Try composing [Plan 78](78-checked-byte-view-plan.md)'s
descriptor-only byte view with the existing buffer append.

## Closure matrix

| Path | Invariant and owner |
| --- | --- |
| Recognition | Top-level checked statements. Fresh `buffer.try_new(xs.len() * width)?`, fresh i64 zero index, unit increment, accepted break on equality or greater-or-equal against that same length and just one put of xs[index] into that buffer. Require a direct immutable by-value slice, native-order integer 16/32/64 or float 32/64 of the matching width. Exclude swapped order, computed values, mutable descriptors, effects or early exits inside the loop, different bounds or sources, owner reads and non-unit steps. Check positive and negative MIR in `fallible_buffer`. |
| Endian | Align emits only the host triple (`target_identity::resolved_triple`). Require the put order to equal the compilation host's native order, independent of target CPU tuning. When cross compilation becomes available this proof must use the resolved target or stay disabled. No new byte-view requirement or rejection on other targets. |
| Allocation | Evaluate the original [Plan 135](135-fallible-buffer-construction.md) constructor, alignment, pages and propagation first. Keep wrapping multiplication, validation and allocation failure order. Only after success and index initialization branch on three or more elements and length at most i64::MAX / width. Other lengths retain scalar checks. Nonempty slices must describe readable storage as required by the ABI. A valid fast-path input fits exactly. No growth or scratch and the source cannot alias fresh storage. |
| Body | Use SliceAsBytes, BufferAppend and the final index store only on the guarded edge. No conversion, NaN normalization, retained view or new owner. Preserve surrounding branches, early return, cleanup, ownership transfer, Drop, `?` and result. Same checked lowering for specialized and imported bodies. No new IR, ABI, cache or serialization format. Check complete bytes and final index, whole/per-unit and cache replay, raw failure and cleanup in `fallible_buffer`. |
| Measurement | Fixed-runtime native comparison using the original token loop, shifted slices, tiny inputs, model sizes, allocation rejection, bad index and upload failure. Exclude GPU execution. Compare object text, payload and peak requests. |

## Decision

Keep the guarded copy. A manual unconditional append cost about 2 ns
extra for the singleton. A three-element minimum avoids that overhead.
Use the same guarded-loop lowering as [Plan 367](367-array-prefix-copy.md).
The native owner probe records three scalar calls for lengths zero to
two combined, one append each for three i64s and four f64s, and no
writes on refusal at 24 bytes or invalid alignment. Include shifted
views, signed zero, a NaN payload and a subnormal in the byte checks.

The macOS arm64 release replay alternated 32 pairs with a fixed runtime
and a common deployment target of 11.0. This supersedes the original
comparison whose baseline objects reproduced at 27.2 and optimized
objects at 11.0.
For the original align-media ID loop, medians for 16, 256 and 15,360 IDs
went from 82.4 to 40.5 ns, 778 to 79.2 ns and 43.7 to 2.16 µs respectively.
Zero through two IDs differed by less than 1% in paired time. Object
text rose from 400 to 444 bytes. Both links checked 26 cases per arm,
including refused payload and header allocations. Requested bytes, peak
and allocation totals matched. A native observer replaced the GPU upload.
Timing includes serialization, a byte observation, result handling and
cleanup. No claim for device time or model execution.
