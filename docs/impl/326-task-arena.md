# Task group arena sizing

A single task in `align-llm/src/native_cuda_load.align`,
`align-voice/src/assets.align` or `align-media/src/video.align` can
reserve 64 KiB just to hold captures and result slots. Other groups
include four verification tasks in `video_model.align` and eight bands
in `vision_resize.align`. Payloads owned through a slot retain their
separate allocation. The small block only holds the slot itself.

[Protobuf v29.3](https://github.com/protocolbuffers/protobuf/blob/v29.3/src/google/protobuf/arena.h#L104-L114)
grows arena blocks geometrically to a ceiling while admitting larger
individual requests. Use a 1 KiB first block for private task storage.
On a miss, quadruple the active block length up to 16 KiB. The existing
checked size plus alignment can always raise the capacity. Keep the
[spill rule](304-library-and-compiler-costs.md) at 64 KiB throughout.
A leading large request still becomes the active block. Its next miss
uses the 16 KiB floor. A subsequent spill leaves an existing active
block and its growth policy intact.

## Implementation closure

| Boundary | Invariant and verification |
| --- | --- |
| Requests | Keep A45, null and negative rejection, task alignment normalization, zero-size dangling pointer and unchanged cursor. Keep absolute alignment, checked new capacity and fresh zeroing. Test `tg_arena_growth_keeps_slots_live_across_spills` including high alignment and a request above the initial floor. |
| Growth | Change only the fresh block floor for `align_rt_tg_alloc`. No change to ordinary zeroed or uninitialized allocation, mappings, reset, failure or deallocation. Verify the initial, intermediate and capped capacities and a retained spill cursor in the same owner. Run `arena_alloc` and `arena_allocation_classes_initialize_only_by_contract`. |
| Lifetimes | Only the caller allocates. Moving handles keeps buffers stable during publication and across waits. Join before consuming any result. Group end still joins before dropping untaken results and releasing every block. Read a first-generation slot after spills, growth and a second nonempty join in the new owner. Run `tg_`, including `tg_wait_runs_all_tasks_pool_backed` and `tg_owned_cleanup_survives_waits_and_follows_join_in_spawn_order`, and driver `task_group`. |
| Cost | Compare the same native calls linked to both release archives. Check slots and alignment before timing. Separate group storage from worker submission. Include empty, one, four and eight tasks, growth and saturation, a large spill and ordinary arena controls. Sum logical chunk lengths for requested backing, excluding handles, allocator rounding and resident memory. |

Keep [publication and claiming](295-worker-overhead.md) and
[worker demand](307-runtime-batching.md). No change to capture or
result layout, moves, source nulling, replacement, return or Drop on
branches, loop joins, `match`, `else`, `?`, `map_err` and early exits.
Generic, whole-program and per-unit callers retain the same ABI and
cache rules.

## Local comparison

On Apple Silicon, two release archives with the same C caller passed
19 paired checks. After two warmup batches, 32 alternating pairs timed
group creation, slot allocation and teardown on the calling thread.
Median nanoseconds per group fell from 578 to 82 for one 32/32/16-byte
task and 641 to 130 for eight 56/32-byte tasks. Both layouts request
1 KiB of backing instead of 64 KiB at 8-byte aligned starts. Empty and
ordinary controls moved within 3%.

With two 32-byte slots per task the median at 32, 256 and 1,024 tasks
fell from 834 to 415, 2,731 to 2,455 and 9,756 to 9,171 ns. At 1,024
tasks this costs 69 KiB in six blocks instead of one 64 KiB block.
Doubling to 64 KiB cost 127 KiB and slowed that case by 7%. A fixed
1 KiB cost 22% more time. A fixed 4 KiB and quadrupling to 64 KiB
were close to the original time there. The smaller growth ceiling
also limits the excess after a large first request.

A separate wall-clock run with trivial tasks and actual publication
and join won 30/32 pairs for one task, 21/32 for eight and 15/32 for
32. At 32 the median paired change was +3.4%. The storage improvement
does not establish a throughput win for larger scheduled groups.
