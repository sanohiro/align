# Group byte puts in validated scalar loops

[FFmpeg's bit writer](https://github.com/FFmpeg/FFmpeg/blob/n8.0/libavcodec/put_bits.h#L192-L235)
collects partial output and emits a complete word when full. In
align-media's VAE RGB conversion a failed finite-value check can exit
before any conversion. Pre-filling an entire reserved output as in
[Plan 305](305-buffer-put.md) would touch the rest of a frame even
on an early error. Try packing complete words in a private scalar.

## Closure matrix

| Boundary | Invariant and verification |
| --- | --- |
| Admission | Checked HIR, fresh local fallible unfilled buffer with immediate propagation, zero i64 index let and exact Plan 305 single loop. Capacity and limit are the same immutable local byte slice length divided by the same positive i64 literal. Require a direct by-value parameter or ordinary local, no borrowed projection. Retain original evaluation and validation. |
| Body | Scalar lets and one unconditional u8 put to this owner. Allow only statement guards with a scalar condition, empty else, and immediate return of a payload-free error variant wrapped in Err. No other early exits, effects, loops, calls, owner observations, moves, writes or aliases. Keep scalar order, checked byte reads, finite tests and casts. Reject mismatched, unknown or malformed shapes. |
| Output | A valid length after successful allocation is nonnegative and exact. Pack every complete group of eight in source order by shifting an unsigned 64-bit word left by eight and OR-ing a zero-extended byte. Emit a big-endian word via the existing checked put. Emit remaining bytes in order with scalar puts. No host endian assumptions. No writes beyond the original length, prefilling, pointer exposure, growth or extra heap allocation. |
| Control | A normal break publishes all bytes, capacity and final index. An error abandons only pending scalar bits. An unobserved fresh owner drops through the original return edge. Preserve constructor errors, cleanup, moves, source nulling, result tags, ordinary control flow and unsupported fallback. No change to ABI, IR variants, interfaces, validation, generic instantiation or cache. |
| Admission tests | `fallible_buffer::packed_put_admission` checks the positive loop and rejects owner reads in a guard, offset or error payload, early success with the owner, another put, a different limit source or divisor, and a changed index. `validate_hir_tests::fallible_buffer_hir_contract` covers malformed constructors. |
| Native and cache tests | `fallible_buffer_whole_unit_control_and_cleanup` checks high bytes, tails and final index, faults before and after one word, allocation refusal, exact call counts and cleanup. Include an eligible helper in `fallible_buffer_cache_identity` and require the big-endian word put in fresh, hit and reverted MIR. |
| Timing | Compare the consumer loop with the same release runtime, compiler settings and target, including malformed input, nonfinite inputs, text, allocations and CPU time. |

## Decision

Pack full words only. Round the stable count down to a multiple of
eight. Starting at that limit, use the original scalar puts directly.
The count uses a checked local slice and the same positive constant
divisor throughout. Before that limit emit one big-endian put on each
eighth byte. An error disposes of the partially filled buffer and any
pending bits without a flush. A separate post-loop tail also worked,
but LLVM unrolled all seven possible remaining puts. That added 332
bytes of object text. The inline tail added 60 bytes (688 to 748).

In the original align-media RGB loop on arm64 macOS, 24 alternating
pairs used a fixed release runtime, baseline CPU, no runtime LTO and
deployment target 11.0. Each side passed 1,076 allocation-observed and
616 ordinary cases. The observed cases included 259 payload or header
refusals. No resize or leaked allocation occurred. Times include a full
output checksum and cleanup. They exclude device and model execution.

| Input, 786,432 channels | Before | Packed | Median paired change |
| --- | ---: | ---: | ---: |
| Normalized | 2.62 ms | 1.43 ms | −44.8% |
| Ramp | 2.72 ms | 1.47 ms | −46.6% |
| Frequent clamping | 7.80 ms | 7.31 ms | −6.9% |
| Invalid first channel | 125.5 ns | 125.3 ns | −0.2% |
| Invalid middle channel | 3.85 ms | 3.66 ms | −5.6% |
| Invalid last channel | 7.77 ms | 7.33 ms | −5.9% |
