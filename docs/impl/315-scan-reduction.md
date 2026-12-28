# Sums of integer prefix scans

For an immediate `xs.scan(seed, add).sum()` on a local `slice<i32>`, MIR can
count how often each input contributes to the sum. It retains the checked
heap reservation and release while removing the prefix writes and reread.

## Exploratory measurements

The baseline generated a scalar prefix loop, one checked heap allocation,
a vectorized reread and a free.
For 65,536 i32s, storing and rereading the prefixes moves 512 KiB of logical
payload. Two hand-written Align loops estimate how much work could disappear.

* [Rust's Scan::try_fold](https://github.com/rust-lang/rust/blob/1.91.0/library/core/src/iter/adapters/scan.rs#L51-L73)
  feeds each result to the next fold. The fused loop keeps the prefix and
  total in registers. The prefix still depends on the previous iteration.
* [Chromium's zlib implementation](https://github.com/aosp-mirror/platform_external_zlib/blob/android-15.0.0_r1/adler32_simd.c#L19-L29)
  gives each input a weight equal to the number of prefixes containing it.
  For a slice of length n, compute `n * seed + Σ (n - i) * xs[i]` from i = 0
  through n − 1, wrapping at element width. Truncating the weights to that
  width is intentional. Empty input yields zero.

Median thread CPU time per call in µs. The last column adds a C wrapper
around the weighted kernel with the original checked byte count, runtime
allocation and release. It leaves the reserved payload untouched.

| Type | Length | Original | Fused | Weighted | Weighted with reservation |
| --- | ---: | ---: | ---: | ---: | ---: |
| i32 | 16 | 0.026 | 0.009 | 0.005 | 0.023 |
| i32 | 256 | 0.173 | 0.117 | 0.025 | 0.064 |
| i32 | 65,536 | 36.37 | 35.05 | 6.77 | 7.09 |
| i32 | 1,048,576 | 684.08 | 629.75 | 204.23 | 239.88 |
| i64 | 16 | 0.025 | 0.006 | 0.008 | 0.026 |
| i64 | 256 | 0.198 | 0.147 | 0.141 | 0.203 |
| i64 | 65,536 | 43.99 | 33.80 | 30.71 | 31.00 |
| i64 | 1,048,576 | 869.44 | 543.69 | 489.23 | 523.52 |

Apple M1, alignc 0.14.0 release, baseline CPU, cache off. Export one kernel
per object and link to the same static release runtime. For each width
verify all four arms against an unsigned C oracle with six seeds, lengths
0–129 and ±1 around 256, 4,096, 65,536 and 1,048,576, including the centers.
Use identical runtime data, four warmups and 24 batches rotating the order
of all four arms. Report the median of three run medians. Concurrent work
affected these results. At 65,536 i32s the weighted run medians ranged
from 6.65 to 11.27 µs, the original from 35.72 to 36.40 µs.

Mach-O text in original, fused and weighted order was 476, 196 and 368 bytes
for i32 and 380, 184 and 160 for i64. Weighted i32 also uses 32 literal
bytes and emits NEON `mla.4s` and `addv.4s`. Weighted i64 interleaves four
scalar multiply-adds. These are exported kernel sizes, excluding the C
wrapper, runtime and harness.

## Limits

[Plan 223](223-copy-record-scan.md) specifies materialization, heap or arena
ownership and hard failure on size overflow or allocation refusal.
[Plan 12 §8.5](12-pipeline-closure-memory-io-simd-audit.md#85-p2--remove-or-diagnose-redundant-materialization-only-with-the-right-proof)
requires equivalent ownership, cleanup and traps before removing an
unobserved temporary. The unallocated variants omit those failure paths.
The reservation control measures their cost on successful calls only.
The implementation below retains the full reservation.

## Implementation closure matrix

`weighted_scan::lower` selects a private `CollectKind::AdditiveScanSum`.
The collector still owns operand evaluation, planning, allocation, the
counted loop and the output header. This matrix covers i32. See
[Plan 318](318-wide-scan-sum.md) for the subsequent i64 implementation.
Both use existing MIR operations, runtime symbols and cache formats.

| Boundary | Implementation and proof | Verification |
| --- | --- | --- |
| Formation | Match an unstaged `ArraySum` directly over an unstaged `ArrayScan` in checked, monomorphized HIR. Require a bare local slice and equal signed i32 input, seed, accumulator and result types. Require no active arena. Reject malformed input at the existing HIR gates. | `scan_records::weighted_scan_shapes` in both lowering modes, `hir_body_validator_pipeline_terminals` and `scan_record_domain_and_metadata`. |
| Callback | `total_integer_callable` and `weighted_scan::addition_type` index only checked bodies from `program.fns`. Require two distinct by-value i32 parameters, zero captures and one tail or return expression adding those two local IDs once each in either order. This proves purity, totality and wrapping addition. A signature, inferred Pure or general total-integer proof alone is insufficient. | `weighted_scan_shapes` accepts named and lifted bodies. Check ordinary calls for repeated operands, subtraction, casts, division, helper calls, effects, extra statements and captures. |
| Operand order | Decide before emitting anything. Reuse `lower_array_collect` and `setup_source` to snapshot the source and length, then lower the i32 local or literal seed once even at zero length. Keep compound sources and seeds, including temporaries with owners, on the original path. No retry after lowering starts. | `scan_records::weighted_scan_execution` covers source and seed order, a temporary owner in the seed, early return, `?` and loop exit. Retain `lambda::pipeline_captures_snapshot_in_written_operand_order` and `current_plan_emits_no_row_before_a_selector_decision_is_reached`. |
| Plan and allocation | Keep the actual scan HIR node and span as the collector terminal. The existing selector records exactly one donation rejection and fresh output for a borrowed source. Preserve the measurement override, debug locations and ordinary/located parity. Reuse `HeapAllocBuf` with original i64 length and i32 element before any payload access. | `current_plan_donation_rows_are_the_decisions_consumed_by_collectors`, `weighted_scan_drops_an_empty_reservation_and_narrows_only_weights`, `explain_opt::current_plan_measurement_override_banner_is_exact_and_first` and `expr_depth::within_limit_chain_compiles_and_runs`. |
| Failure | `checked_allocation_mul` rejects negative lengths and lengths above `i64::MAX / 4` before the allocator. Retain the original fail-fast allocator. Keep the full byte count, including zero. | `scan_records::weighted_scan_ir` checks raw and optimized IR for the dominating unsigned guard, size-failure edge, one allocation of 4n bytes before input loads and one matching release on success. Retain `dynamic_allocation_sizes_are_checked_before_allocator_calls` and the direct allocation case of `json_owned_terminal_allocation_failpoints_abort_in_child_processes`. |
| Arithmetic and bounds | Reuse the increasing i64 loop over the captured bound. Load only at `0 <= i < n`. Compute `n - i` before truncating. Use ordinary wrapping i32 multiply and add for seed and contributions. Never mark payload arithmetic no-wrap. Zero returns zero without a load. | `weighted_scan_execution` compares a scalar wrapping oracle at zero, singleton, vector and unroll tails, mixed signs and extrema. `weighted_scan_ir` checks no prefix store or reread and no callback. `weighted_scan_coefficients_wrap_at_i32_boundaries` checks conceptual sparse inputs around 2³¹ and 2³² without allocating them. |
| Cleanup | Keep a private `MakeDynArray` with the reservation pointer and initialized length zero. Only `Stmt::DropValue` consumes it. Integer-array Drop frees field zero without element access. No pointer publication or path out of the arithmetic loop except completion. No move-in, move-out, replacement, source nulling or returned owner. Only the scalar crosses surrounding joins. | `weighted_scan_drops_an_empty_reservation_and_narrows_only_weights` inspects the zero-length header and sole Drop. `weighted_scan_execution` resets live accounting after preparing the input and checks one matching pair and peak 4n for nonempty calls, zero pairs for empty input and no residual bytes across loops, branches and early-return callers. |
| Fallback | Keep bound, returned, indexed, aliased or otherwise reused prefixes, pre/post stages, widths outside Plans 315 and 318, floats, fixed and owned arrays, explicit named and unnamed arenas and donated temporaries unchanged. Joins through `if`, `match`, `else`, `?`, `map_err` or loop results never establish eligibility. | `weighted_scan_shapes` checks the ordinary fill on these inputs. Retain `vectorize_shapes::k3_scan_does_not_vectorize`, `record_scan_lifetimes_and_cleanup` and `buffer_donate::donation_execution_matches_reference`. |
| Compilation | Use the same proof in whole-program and per-unit builds. A rechecked imported body can qualify. A declaration alone cannot. Preserve ordinary generic substitution, serialization and structural MIR identity. | `record_scan_order_layout_and_replay` covers a generic caller, available and unavailable callback bodies, cold and warm replay and an edit changing addition to subtraction. Check results and the selected MIR shape. |

## Generated code comparison

Compile the same source with the compiler at `08094e85` and the revised
compiler. Keep the target and oracle above. Export `original32` from each
object. On Mach-O, rename only the baseline export with
`llvm-objcopy --redefine-sym _original32=_before32 before.o relabeled.o`.
Link `relabeled.o` and the revised object into one executable against
one release runtime. Alternate calls to `before32` and `original32`.
Use four warmups and 24 timed batches per run. Take the median of three
run medians. These are thread CPU times for the exported function
including allocation and release.

```align
fn add(a: i32, x: i32) -> i32 = a + x

pub fn original32(xs: slice<i32>, seed: i32) -> i32 = xs.scan(seed, add).sum()
```

| Elements | Original (ns) | Weighted (ns) |
| ---: | ---: | ---: |
| 1 | 14.21 | 13.85 |
| 15 | 22.23 | 18.08 |
| 16 | 17.08 | 15.75 |
| 17 | 19.23 | 17.32 |
| 256 | 129.08 | 47.63 |
| 4,096 | 1,690.92 | 341.39 |
| 65,536 | 27,365.91 | 5,397.12 |
| 1,048,576 | 448,042 | 88,896 |

The Apple M1 release object uses NEON `mla.4s` and `addv.4s`.
Mach-O text shrank from 476 to 420 bytes and literals grew from 0 to
32 bytes. For 65,536 elements both kernels still request 256 KiB.
The optimized IR keeps the size failure, allocation and free calls
with and without `--rt-lto`. A separate native probe substituted
instrumented allocation functions for both objects. It verified a single
request of exactly four bytes per element and a matching free at lengths
0–128. Subprocesses distinguished refusal at 128 elements from size
failure at the first overflowing native length.

The i64, bound-result, indexed and explicit-arena control objects were
byte-identical in this initial i32 comparison.
Its scalar multiply showed a smaller gain at large sizes and no clear
benefit at 256 elements in the exploratory comparison.
