# Counted buffer writes

Rely on the same principle as [Rust's exact-length Vec extension](https://github.com/rust-lang/rust/blob/1.85.0/library/alloc/src/vec/mod.rs#L3555-L3579).
Here a successful fallible constructor already guarantees enough space.
Use an initialized span and checked byte writes. Keep the runtime handle opaque.

## Implementation closure matrix

| Boundary | Proof and owner |
| --- | --- |
| Formation and construction | After normal HIR validation, select a fresh top-level `buffer.try_new(literal, ...)?` local. Preserve all constructor inputs, evaluation order, fallible allocation, exact capacity, alignment, page policy, success and error edges. No implicit allocation. Existing driver `fallible_buffer` and `aligned_buffer` owners. |
| Count and effects | Require zero-based i64 indices, positive literal bounds, a single leading break at the bound and a unit step. Count unconditional fixed-width puts in checked arithmetic, including nested loops. Restrict intervening work to scalar expressions, including byte reads and scalar `if` with no statements in its arms. No owner reads, aliases, captures or other calls. Reject additional exits, `match`, `else` unwrap, `?`, `map_err`, assignments or effects in the region. No partial selection on malformed or unrecognized shapes. Driver `fallible_buffer::counted_put` admission and fallback cases. |
| Storage and loop joins | Before the outer loop, initialize exactly the proved prefix with `append_filled` within the fresh reservation. No growth. Advance a private i64 cursor per put and use existing checked `BytesSet` with unchanged value, width and endian order. Preserve input range and arithmetic failure edges. Only a normal exit can observe the owner and every normal exit publishes exactly the original bytes and length. Driver `fallible_buffer::counted_put` mixed writes and nested loops. |
| Move and cleanup | No new owner. Preserve the original move-in, move-out, source nulling, Drop, replacement and return on all control paths. The temporary view ends at the loop. No type, ABI, MIR variant, interface or serialization changes. The same checked function body drives source, generic instantiation, imported bodies, whole and per-unit lowering. Existing `fallible_buffer` ownership, malformed-input and cache coverage. |

Compare generated release objects on the unchanged align-media normalization
loop and the equivalent indexed implementation. Verify all output bytes in
both arithmetic modes. Timing is local evidence only.

## Selection and measurement

Require at least 32 bytes. A probe of one to 4,096 i64 writes found that
one to three calls often cost less than preparing the buffer and borrowing
its view. The minimum admits at least four calls at the widest scalar width.
Bound recognition to eight nested loops and 32 expression levels. The usual
lowering handles deeper and dynamic loops. In particular, a product of
dynamic lengths can wrap, and a conditional return could expose a partially
written buffer. The pass makes no assumptions about such products or exits.

The witness is `normalize` from align-media `7a6c0c6021af`,
`src/vace_inputs.align`, operating on a deterministic 786,432-byte RGB input.
Compile its unmodified loop twice with `emit-obj --profile release
--target-cpu baseline` and distinct wrapper names. Link both objects against
the same runtime from `219b1fc4`. Compare each implementation with an indexed
reference over all 3,145,728 output bytes. Alternate old and new, taking the
median of 31 thread-CPU samples after four warmups, including allocation,
a full output hash and free. Repeat three times. The optimized LLVM IR uses
one prefix initialization and unaligned float stores, with no per-element
runtime put calls.

On Apple M1, Rust 1.96.1, LLVM 22, with concurrent builds, the medians
of those three runs were as follows.

| Arithmetic | Before | After |
| --- | ---: | ---: |
| Multiply by reciprocal | 6.0129 ms | 0.8706 ms |
| Divide | 6.1452 ms | 0.8522 ms |

The two comparison objects each had 1,832 bytes of `__TEXT`. In a separate
synthetic object exporting ten i64 write workloads, `__TEXT` increased from
3,232 to 3,748 bytes. The 4,096-element case took 31.24 µs and 4.18 µs
respectively. These observations apply to the measured kernels only.
