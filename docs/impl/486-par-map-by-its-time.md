# `par_map` by its time

Candidate 11 of the [survey](468-survey-of-generated-code.md#11-par_map-by-the-cost-of-its-body). `xs.par_map(f)` ran on one thread up to 65,536
elements of eight bytes, whatever `f` did: eight elements of 0.3 s each took 2.4 s. With a `where` it ran everything twice, first to count and then
to write.

Nobody knows before how long an element takes. OSS libraries let the program say it, or split first and pay for it: libgomp gives each thread the
[remaining iterations divided by the threads](https://github.com/gcc-mirror/gcc/blob/f590d8f20813e667cf0bf9258ed3f742062cb749/libgomp/iter.c#L294-L337) (`guided`), oneTBB
[starts with more parts than threads](https://github.com/uxlfoundation/oneTBB/blob/914f8cd7ae0219c2630b9077d9c8fb837a355082/include/oneapi/tbb/partitioner.h#L72-L75) and Rayon splits again
what another thread has stolen. [chili](https://docs.rs/chili/0.2.1/src/chili/lib.rs.html#435-482) shares only after a heartbeat of 100 µs. Here the
time of the first elements decides, and then the ranges are those of `guided`.

## Rule

1. The caller runs elements. It looks at the clock after 4096, 256 or one of them, by the weight below, and then after twice as many each time, until
   one part takes 2 µs.
2. After 5 µs it asks whether the others take 50 µs or more, at the speed of the last part. If so it shares them.
3. One thread for each 10 µs of remaining work takes part, at most all, and not more than there are elements.
4. Each takes a quarter of its share of what is left, but not less than 5 µs of work, or an eighth of its share of all if that is less.
5. The caller takes part too. At the end it looks for up to 10 µs whether the others are ready before it sleeps, and takes back the requests which no
   thread has begun.

The numbers are from the costs on an Apple M1: a look at the clock takes 26 ns, waking a thread 0.5 to 0.9 µs for the caller and 10 to 30 µs until
it runs.

The weight says how much an element is known to do, all stages and what they call together: 1 for up to 8 operations, 2 for up to 64, and 4 if there is
a loop, a recursion, a call into the runtime, a comparison of texts, or a function of another unit without its body. A copy of an array counts for
each of its elements.

An array with a `where` has room for all elements, like the one which a single thread writes. As long as no element is rejected, each range writes
its results at the places of its elements. After that it writes them into a buffer of at most 128 KiB, and they are copied when all ranges before it
are run and the place is known, by the thread which has run the last of those. So a stage and the function behind it run for an element once and one
after the other, as they do in one thread. [ParlayLib](https://github.com/cmuparlay/parlaylib/blob/51017699dcc421f80479cdb238d3092233ad0d26/include/parlay/internal/delayed/filter_op.h#L77-L91)
filters blocks into arrays of their own too.

[Plan 302](302-staged-parallel-sums.md) had added a sum without the array only for stages which surely end and cannot stop the program, because the
first pass ran all filters before the first mapped element. There is no such pass now. `par_map(f).sum()` of integers needs no array behind any stages.

## Closure

| Cell | Owner |
| --- | --- |
| A short input is one call of the kernel, without clock and without pool | `par_map_runs_a_short_input_with_one_call_and_without_a_clock`, `tiny_par_map_skips_pool_and_registered_tasks_use_workers` |
| Slow elements reach other threads, however few they are | `par_map_shares_slow_elements` |
| Each result is at its place, sums are complete, kept elements are in order, for one range, some of the caller, and shared ones | `par_map_writes_each_result_at_its_place`, `par_map_adds_the_sums_of_all_ranges`, `par_map_filter_keeps_the_order_across_ranges` |
| A helper which comes late touches no address of the caller; withdrawing leaves the jobs of others | `par_pool_queues_shared_descriptors_and_retires_late_helpers` |
| Progress when all threads are busy, and with one worker | `tg_wait_nested_par_map_does_not_deadlock`, `par_map_one_worker_skips_pool_initialization` |
| Results whose size does not fit end the program | `par_map_aborts_if_its_results_have_no_size` |
| The kernel returns its sum, or keeps what passes together | `par_map_reduction_range_kernel_returns_partials`, `staged_integer_sum_kernels`, `par_map_bool_workers_convert_bytes_at_the_element_boundary` |
| Sums behind stages which may stop the program, projections and searches in texts | `staged_integer_sums_need_no_array`, `current_plan_par_map_rows_follow_the_consumed_execution_form` |
| The weights | `par_map_runtime_call_carries_static_body_work_weight`, `current_plan_imported_parallel_body_is_short_only_if_its_end_is_known` |
| Signatures, exports, kernel names | `runtime_abi_registry_matches_checked_in_declaration_golden`, `scripts/test-runtime-abi-exports.sh`, `generated_identity_codec` |

A kernel is an `extern "C"` function and cannot unwind, so the code which carried a panic from one thread to another is gone.

## Measured

Apple M1, 8 cores, microseconds for one call, the median of calls one after another:

| | | 250 | 4,000 | 16,000 | 64,000 | 250,000 | 1,000,000 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 64 multiplications, sum | One thread | 10 | 167 | 669 | 2,688 | 10,523 | 42,535 |
| | Before | 10 | 167 | 669 | 2,682 | 2,891 | 8,961 |
| | Now | 11 | 61 | 184 | 582 | 1,950 | 7,811 |
| `where`, and 64 multiplications for one half | One thread | 6.1 | 99 | 388 | 1,539 | 6,040 | 24,421 |
| | Before | 6.3 | 102 | 397 | 1,567 | 1,747 | 5,445 |
| | Now | 6.2 | 64 | 143 | 368 | 1,216 | 4,531 |
| `where` and `x * 3 + 1` | One thread | 0.21 | 3.3 | 12.7 | 49 | 193 | 793 |
| | Before | 0.39 | 13.7 | 87 | 363 | 453 | 1,571 |
| | Now | 0.26 | 9.7 | 69 | 136 | 320 | 1,081 |
| One multiplication, sum | One thread | 0.08 | 1.3 | 5.2 | 20 | 80 | 326 |
| | Before | 0.09 | 1.3 | 5.1 | 20 | 50 | 136 |
| | Now | 0.08 | 1.3 | 5.3 | 21 | 39 | 115 |
| One multiplication, array | One thread | 0.09 | 0.9 | 3.6 | 12 | 48 | 210 |
| | Before | 0.08 | 0.8 | 3.5 | 12 | 48 | 155 |
| | Now | 0.08 | 0.8 | 3.5 | 13 | 49 | 178 |

Eight elements of 0.3 s: 2.4 s before, 0.66 s now. With 1 ms of sleep before each call, and with eight other busy programs, the order is the same.

`bench/par_map/run.sh`, a sum behind six operations: 1,000,000 elements take 0.19 ms, 3.5 times as fast as one thread of Rust and 1.2 times as fast as
Rayon; it was 0.39 ms and 0.7 times. 1,000 elements take 1 µs, Rayon 31.

The machine code of the ten functions above is 2,088 bytes instead of 3,024.

## What it costs

- A `where` in front of a short body is still slower than one thread. The kernel branches for each element, and what one thread runs has
  [no branch](484-filtered-arrays-without-branches.md) since plan 484. That is the next trial.
- An array of 8,000,000 results of one multiplication takes 2.9 ms and one thread 2.3 ms, before and now. One core of this processor fills the
  memory bandwidth alone, and more of them disturb each other. The time of the first elements does not show it.
- The caller reads the clock four to ten times before it shares, or for elements which are not worth it: 0.1 to 0.3 µs.

## Rejected

| Idea | Why |
| --- | --- |
| The caller never runs more than one thread's share of the rest before it looks at the clock again, so that few slow elements behind a quick first one do not stay with it | 16,000 short elements 3.6 to 6.7 µs, for the many looks |
| Other threads only if the bytes of an element are few for its time | The bandwidth of one core and of all differ by one on this processor and by ten on servers |

## Left

`par_map(f)` followed by `map`, `where`, `min`, `max` or `count` still writes the array, and so does a sum of floats, whose order is fixed.

## Review

An independent reader compared about 110,000 shared calls and 24 generated programs with one thread and found no wrong result. The findings:

| Finding | Correction |
| --- | --- |
| If a `where` rejects one early element and keeps the others, the caller moved nearly all results alone: 1,000,000 elements took 1.10 ms, and 0.38 ms before this plan | Ranges behind a rejected element are written into buffers and copied by all threads: 0.42 ms, and one thread takes 0.83 ms |
| A comparison of texts had the weight of an addition | It has none that is known |
| Array literals and copies of arrays were free | Each element counts |
| Up to five helpers were asked for one element | Not more than there are elements, and nobody for the last one |
| Slow elements behind 32,768 quick ones stayed with the caller, 65,537 elements of up to 4,000 multiplications 125 ms | The caller looks at the clock every 2 µs and not every 10 µs: 34 ms |
| A sum went through `usize` and would lose its upper half with 32 bits | It stays an `i64` |
| Six statements about counting first and scattering then, and about the old threshold | Rewritten |

Two slow elements still run one after the other, because the first one tells the time.

The first form of the buffers made 4,000 elements of 25 ns 35 µs slower, more than all their results are worth. The threads take the lock for every
range now, and one which finds it held slept in the kernel. They try for about a microsecond before they do that. Buffers of 32 KiB were a quarter
slower than those of 128 KiB, and 512 KiB as fast.
