# Task completion guard reuse experiment

[Tokio's blocking workers](https://github.com/tokio-rs/tokio/blob/e3b89bbefa7564e2eba2fb9f849ef7bf87d60fad/tokio/src/runtime/blocking/pool.rs#L475-L486)
release the queue lock around user code and reuse the guard on return.
In [structured tasks](180-structured-task-progress.md), each claimant
locks again immediately after publishing its batch. Try carrying that
guard to the next pending claim or empty-queue decision. Use the returned
guard for helper retirement or the calling thread's join predicate.

## Closure matrix

| Case | Invariant and owner |
| --- | --- |
| Registration and retirement | Retain the same generation Arc, single mutex, helper reservation, queue order, batch sizes and pending ownership. Empty observation and helper decrement stay under the same guard. Do not touch a descriptor after completion. Test delayed helpers, pre-wait progress, late registration, batch and singleton claims with the `tg_` runtime owners. |
| Execution | Drop the guard before callbacks and nested work, then reacquire for result publication. No new allocation, no change to task, error or slot ownership. Keep the smallest registration index, panic handling and notification. Do not run payload destructors under a newly held lock. Verify `tg_wait_returns_first_errored_slot_by_index`, nested group and parallel map owners. |
| Join | Wait in the existing predicate loop using the empty-queue guard, unlock before unwinding or returning an error address. No concurrent producer during join. All completed writes synchronize before waiting caller cleanup. Preserve generation reset, unawaited Drop and cleanup order. Check `task_progress`, `task_group`, `task_owned_captures` and `task_owned_results`. |
| Measurement | Compare caller lock counts for fixed pending work separately from release wall time on real pools. Check slot allocation, errors, cleanup and order, including partial failure, small groups, uneven tasks and repeated waits. No new public behavior, ABI, type, MIR, compiler or cache changes. |

## Decision

Retain the original locking. A macOS arm64 release ABI probe parked
helpers for the count pass. Across 21 shapes at each of two pool sizes,
the first trial took one caller lock per claim plus one per nonempty
wait, down from two of each. Empty waits stayed lock-free. For 32 short
tasks in one wait this was 22 to 11 with one worker and 66 to 33 with
eight. Allocation and other lock counts matched.

With live workers, 32 alternating pairs gave 1.06–1.15× paired speedups
on short tasks with a one-worker pool and a helping caller. Eight-worker
timings varied. For example the 32-task case changed from 0.85× in the
initial 12 pairs to 1.21× in the repeat.

With one worker, the uneven eight-task group consistently lost. One in
four tasks did 4,096 dependent steps, the rest did 24. The baseline to
trial time ratios were 0.915×, 0.965× and 0.945× over 12, 32 and 64
pairs. The trial won just 5 of the last 64 pairs. Identical baseline
links gave 1.004×. Releasing between batches and keeping the guard only
on final completion or an empty claim still gave 0.967× over 64 pairs.
Reusing only the empty claim guard gave 0.961× over 32 pairs. The lock
count reduction does not justify this scheduling-sensitive regression.
