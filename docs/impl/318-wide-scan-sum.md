# Wide signed scan sums

Extend [the additive scan trial](315-scan-reduction.md) to i64.
[Scan::try_fold](https://github.com/rust-lang/rust/blob/1.91.0/library/core/src/iter/adapters/scan.rs#L51-L73)
passes each new prefix to a consumer. Compare this scalar fusion with
the [weighted form](https://github.com/aosp-mirror/platform_external_zlib/blob/android-15.0.0_r1/adler32_simd.c#L19-L29)
on the same input. Here the arithmetic wraps at 64 bits and the loop
counter already has that width.

## Closure

Retain all [Plan 315 eligibility and cleanup rules](315-scan-reduction.md#implementation-closure-matrix)
and [Plan 223 semantics](223-copy-record-scan.md). No new public surface,
MIR variant, ownership strategy, entry point or cache format.

| Boundary | Invariant and verification |
| --- | --- |
| Selection | Checked by-value addition of exactly two distinct formal parameters. Match signed i32 or i64 throughout the slice, seed, body, scan and result. Exclude stages, nonlocal input, captures, compound seeds, active arenas and retained prefixes. Keep malformed HIR rejection and ordinary branch, join and early-exit paths. Run `weighted_scan_shapes` in whole and per-unit mode, `record_scan_order_layout_and_replay` and MIR validators. |
| Loop and allocation | Evaluate source then seed once. Keep checked 8n for i64 and 4n for i32, even at zero. Preserve failure before the first element read, zero initialized length, single Drop and no escape. Keep index and remaining count i64. Narrow only i32 coefficients. Check `weighted_scan_ir`, `weighted_scan_execution` and MIR `weighted_scan` owners. |
| Cost | Compare ordinary sources at both widths and assembly, including short tails and unchanged indexed or arena controls. Keep materialization elsewhere. Report requested bytes separately from traffic. |

## Choice and evidence

Keep the i32 weighted reduction. For i64, carry two wrapping i64 values
through the collector. Start with the seed and zero. Add the next element
to the prefix, then add that prefix to the total. This needs neither
coefficient multiplication nor an extra trip-count branch. Empty input
returns zero. Both widths retain the full reservation but skip all prefix
buffer stores and reads.

Apple M1, release, baseline CPU, cache off. Export the same local-slice
function with a named add callback on each compiler and link the objects
to the same release runtime. Measure thread CPU ns per call with four
warmups and 24 rotating batches in each of three runs. The fourth arm
is a handwritten loop with a separate checked reservation wrapper.
Compare all arms with an unsigned oracle at six seeds, lengths 0–129 and
around the longer measurement points. Selected medians of run medians
follow.

| Elements | Materialized | Weighted trial | Direct prefix | Wrapped loop |
| ---: | ---: | ---: | ---: | ---: |
| 16 | 18.45 | 18.69 | 18.08 | 18.70 |
| 64 | 46.65 | 53.85 | 38.61 | 38.60 |
| 256 | 110.35 | 119.06 | 101.12 | 101.74 |
| 4,096 | 1,762 | 1,423 | 1,557 | 1,552 |
| 65,536 | 28,654 | 22,130 | 25,522 | 24,720 |
| 1,048,576 | 595,959 | 366,104 | 414,959 | 411,500 |

Weighted i64 won on long inputs but lost at 63–512 elements. The direct
prefix median beat materialization at all 26 lengths in this run. Treat
small differences as noise. Exported Mach-O text was 380, 224 and 228
bytes respectively for the three generated versions. These numbers
describe this kernel on this machine only.

A stub allocator checked one request and release at lengths 0–128 and
distinguished denied allocation from size failure in child processes.
Runtime LTO retained both failure edges and the release. The i32 kernel,
retained i64 array, active arena and indexed-result objects were unchanged.
