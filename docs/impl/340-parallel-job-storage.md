# Queue the existing parallel descriptors

[Rayon ArcJob](https://github.com/rayon-rs/rayon/blob/a15dff94a08c603da9c913d09521043930df05f1/rayon-core/src/job.rs#L177-L220)
shares a single body across multiple worker jobs. Align's range work and
task generations already have an Arc. Each queued helper also allocates
a boxed closure, including under the queue lock for maps. Try storing
the Arc directly as a typed variant. Also check whether a shared
dispatch point retains unused runtime code in single-operation callers.
An alternative is a safe Arc trait object with a consuming receiver.
Neither needs pointer erasure through unsafe code.

## Implementation closure

| Boundary | Invariant and owner |
| --- | --- |
| Formation | Share the existing range and task generation descriptors. Enqueue one strong reference per helper. No payload, environment, result, input, output, capture or scratch copy. Keep test-only arbitrary jobs separate. Check no per-job Rust allocation with pre-reserved FIFO storage and check the production slot size. Dispatch a queued range job with no caller participation, then an exhausted helper sharing that descriptor. Assert the output, barrier completion and single surviving reference. Dispatch a joined task generation helper and check retirement and exact task counts. |
| Claim and return | Keep reservation, demand, FIFO order, notification and worker limits. Pop and mark busy under the pool lock, execute outside it, release exactly one job even on unwind. Supply the pool's immutable limit as the existing worker count. Preserve measurement panic capture, pending and idle reporting. Check `par_pool_` with and without `task-group-probe`. |
| Lifetime | Keep [Plan 180](180-structured-task-progress.md) publication and [Plan 307](307-runtime-batching.md) batching. A late map helper must observe range exhaustion before any address use. A late task helper retires against its own generation without accessing released slots. Preserve caller participation, nested work, first registered failure, defensive end, output cleanup and resets. Check `par_map_`, `tg_`, `par_map_cold_start` and `task_progress`. |
| Scope | No new raw operations, scheduler state, ownership ABI, validation, source semantics, control joins, generics, interfaces or code generation. No new hidden work for a single-threaded program. Measure pool and caller controls, queue cost and linked text separately on matched release archives. |

## Decision and local measurements

Use the trait object. On Apple M1, link just the map or task registration
entry from matched release archives with dead stripping. An enum kept both
runners alive, adding 3,620 or 2,304 bytes of Mach-O `__text` respectively.
The consuming Arc keeps the other runner out and adds 656 or 1,008 bytes.
The FIFO still takes two words per job. A growth allocation can still occur,
as can the first platform condition variable allocation.

For the isolated measurement reserve the queue, warm notifications and
set the pool limit to zero. Enqueue one task helper at a time, pop outside
the submission loop and run each against an already drained generation.
Verify retirement and the surviving reference count. A separate counting
build measured one 16-byte allocation per such helper before and zero
after. Helpers can serve several tasks. The saving is per queued helper.

Release tests without counters, 400,000 helpers per sample, 20 alternating
pairs after two warmups. Times include resetting the helper count once per
batch. Compare against `c5dc9c4b`.

| Batch | Before ns/helper | After | Median paired change |
| ---: | ---: | ---: | ---: |
| 1 | 40.66 | 33.91 | −16.7% |
| 4 | 37.32 | 27.68 | −25.6% |
| 8 | 35.94 | 26.82 | −25.4% |
| 32 | 33.96 | 25.99 | −23.3% |

Run 13 runtime ABI controls with real workers in two series of 100
alternating process pairs. Map, filter and reduce median paired wall
changes range from −1.6% to +0.9%. Task scheduling is noisy. Eight tasks
moved by −12.5% and −0.6%, 32 by +5.5% and −3.2%. Keep the allocation
and queue savings without assuming an end-to-end throughput gain.
