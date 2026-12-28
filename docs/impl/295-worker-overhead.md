# Small worker claims and range scratch

Keep the [parallel plan](11-parallel-execution-optimization.md) and
[task publication protocol](180-structured-task-progress.md). Only
runtime-local descriptor and partial storage and wake frequency change.

The caller path previously allocated one vector for a reduction or two
for a filter, even when no output survived. Its only range starts at zero
and finishes before the kernel returns, so neither a vector nor an offset
lookup is needed. A nonempty filter still allocates its exact output.
For pooled filters, the count join ends all kernel access to the naturally
aligned u64 count column. Turn each validated count into its checked byte
offset in place before submitting the scatter phase. The scatter workers
borrow this immutable u64 column through their own join. Convert to native
width with a checked conversion, including on narrow targets. The threshold
and stable-compaction owners exercise nonzero and repeated offsets.
Singleton task claims avoid the batch vector allocation. Larger claims
keep the same batch size.

## Implementation closure

| Boundary | Invariant and regression owner |
| --- | --- |
| Task claims | Under the generation mutex take the first descriptor directly and drain only the remaining batch. Retire an empty helper atomically. Execute in FIFO order outside the lock. Publish the full count after all accesses and preserve the lowest-index error and panic. Runtime `tg_` owners exercise single and batched claims, retirement, late helpers, nested groups, cleanup and repeated waits. |
| Caller-only map | After existing stride, span and plan checks, back a single count or partial with a zeroed local u64. A single scatter starts at byte zero. Preserve the count limits, empty output, checked exact output allocation, stable order and native-width wrapping fold. Runtime `par_map_` owners cover malformed input, no survivors, widths, opaque sources and both sides of the threshold. `par_map_cold_start` guards the pool boundary. |
| Pooled map | Every claim still joins the barrier after the kernel or caught panic. Only the caller waits, on remaining == 0 under the same mutex. Register one wake per wait and clear the registration under that lock. Recheck the remaining count on every wake before observing results or resuming the earliest panic. Runtime `tg_wait_nested_par_map_does_not_deadlock` and threshold owners exercise caller assistance and completion. |
| Lifetime and interfaces | No change to capture formation, user moves, nulling, replacement, result slots, Drop or return on any branch, loop or early exit. No ABI, interface or codegen change across monomorphization or per-unit builds. Driver `task_group`, `par_map` and `par_map_captures` cover generated callers. Compare identical native kernels against both archives and check the outputs before timing. |

Use 8 and 524,288 consecutive i64s for sum and a filter retaining the
first half, plus 8 elements with no survivors. Include output release.
Time task group creation through teardown with 1, 8 and 32 independent
increments. Alternate archive order and report median elapsed time per
call. Pooled timings depend on scheduling and are local observations.

## Local comparison

Compare 3980c45d and candidate release archives on Apple M1, Rust 1.96.1.
Use identical native kernels, 50 warmup calls per case and the median of
40 alternating wall-time samples per archive. Include the stable filter
output check before timing, and check task outputs throughout.

| Input | Base ns | Candidate ns |
| --- | ---: | ---: |
| Sum, 8 | 21.45 | 7.97 |
| Filter, 8 | 56.58 | 30.15 |
| Filter, 8 with zero survivors | 36.34 | 10.69 |
| Sum, 524,288 | 48,947 | 49,070 |
| Filter, 524,288 | 152,613 | 152,375 |
| Task group, 1 | 2,017 | 1,908 |
| Task group, 8 | 11,171 | 9,982 |
| Task group, 32 | 35,297 | 26,191 |

Notifying only on the last completion increased the large filter median
in repeated trials. Coalescing notifications while the caller has a wake
pending retained earlier wakeup opportunities. The two large cases came
within 0.3% of baseline here. Worker scheduling varies between runs.

The text and dictionary measurements in Plans 293 and 296 used the same
release sources before this final notification adjustment. Their probes
do not call the scheduler.
