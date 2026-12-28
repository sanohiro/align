# Inline singleton task storage

A task group can overlap one upload or asset check with the caller's
work. [Plan 340](340-parallel-job-storage.md) shares the generation
with queued helpers. A first descriptor still grows its
[deque](https://github.com/rust-lang/rust/blob/1.96.0/library/alloc/src/collections/vec_deque/mod.rs#L2229-L2236).
Try [inline storage](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/include/llvm/ADT/SmallVector.h#L1186-L1207)
for one descriptor and separately for one result cleanup record.

## Implementation closure matrix

| Boundary | Invariant and owner |
| --- | --- |
| Registration | The generation mutex still protects registration index, pending descriptors, helpers, completion and retirement. The first pending item lives in a private option. On a second simultaneous pending item preserve FIFO order on transition to a deque. Keep allocated storage for that generation after draining. No scheduler, thread transfer, initialization, task or argument ABI changes. |
| Claim | An inline claim moves out exactly one descriptor. A deque uses the existing claim size and bulk drain with the same pending count as before. Keep empty retirement under lock and run callbacks outside the lock. Exercise both modes and the transition in `tg_claims_publish_batched_and_single_errors_in_order`, `tg_helper_retirement_and_late_helpers_preserve_claims`, `tg_single_task_progresses_before_wait_and_generations_reset`, `tg_wait_runs_all_tasks_pool_backed` and nested wait tests. |
| Ownership | Environment, result and error slots remain stationary in the caller's arena. Cleanup descriptors are caller-only group state across waits. Only after join invoke callbacks once in spawn order, including prior generations, errors, already-taken and uninitialized results. Keep lowest-index error and panic behavior, helper Arc retirement, empty waits, early exits and arena teardown. No new unsafe code, lifetime, Drop policy, HIR, MIR, cache, generic or interface change. Check `tg_owned_cleanup_survives_waits_and_follows_join_in_spawn_order`, `tg_end_joins_pending_work`, and the driver task suites. |
| Measurement | Compare pending and cleanup storage independently. Count requests and total requested bytes including larger owners, with workers occupied for repeatability. Time warm workers separately including group teardown. Compare singletons, bursts and repeated waits, with owned and plain results. |

Also compare two inline entries to test the cost of promoting
two-item bursts. The existing claim policy takes one item for any
pending count of one or two.

Compare cleanup spill into the original Vec with deque spill. Cleanup
records need ordered traversal only, since no callback runs before
group end.

## Local comparison

Compare release archives on macOS arm64 with eight workers. Count
caller-side requests including group construction and teardown,
with warmed workers occupied by a separate group. Pending-only storage
removed one allocation and 168 requested bytes from a singleton.
Cleanup-only storage with deque spill removed one allocation and
56 bytes from an owned singleton but enlarged every group by eight
bytes. Two inline entries also helped two-item bursts, at the cost
of 64 extra bytes over the selected shape for an owned singleton.

Keep one inline entry in each owner. Use the original deque for
pending overflow and the original vector for cleanup overflow.
The latter keeps the empty group at 88 requested bytes. An owned
singleton went from eight requests totaling 1,760 bytes to six
totaling 1,528 bytes. Thirty-two individual waits in one owned
group went from 20,888 to 15,512 bytes including resizes. With a
backlog of two or more tasks, deque growth still occurs and each
generation costs an additional 24 bytes. Probe text grew 692 bytes.

Time separate executables with unrestricted warmed workers. Use
one 40-pair run and four 28-pair repeats alternating launch order,
all with paired AB/BA samples. Median of the five per-run median
wall ratios (before / after) was 1.03 for a plain singleton, 1.24
for a string-shaped result and 1.10 for a window-shaped result.
Scheduling variance was substantial. The string-shaped singleton
ranged from 0.59 to 1.25. The median ratio was 0.97 for empty
groups and 0.92 for two string-shaped tasks in a burst. Select
this for the measured allocation reduction on singleton and
repeated-wait paths. No general latency guarantee.
