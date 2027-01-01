# Keep the first task arena descriptor inline

**Current descriptors:** [plan 442](442-arena-blocks-in-a-list.md) has none. Each block names the one
before it, for task groups and arenas alike.

[LLVM's bump allocator](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/include/llvm/Support/Allocator.h#L292-L294)
uses a SmallVector of slab handles. The first [task arena](326-task-arena.md)
slot used a vector allocation just for chunk metadata. Task groups
never register mappings or document resources. Compare a singleton
descriptor as in [Plan 359](359-singleton-task-storage.md) with an
inline active Vec and a separate list of previous blocks.

## Closure matrix

| Path | Invariant and owner |
| --- | --- |
| Formation | Keep the opaque group and private cursor. Start with an empty `TgEntries<ArenaChunk, Vec<ArenaChunk>>` and a private cursor. Reject invalid inputs and preserve the aligned zero-size sentinel before touching storage. Task chunks start zeroed. Ordinary arenas retain both initialization classes and resource handling. |
| Allocation | A private trait exposes an ordered slice of descriptors and a push operation for ordinary arenas and task groups. Borrow only descriptors. Keep the absolute alignment and checked fresh capacity calculation. Use the active base, length and unused-suffix guarantee. Move only Vec handles. Never copy or free live payloads. |
| Growth | Keep 1/4/16 KiB floors and 64 KiB spill threshold. On a second block, promote both descriptors to a Vec. A spill leaves any active block and cursor intact. A large first request becomes active. Obtain the pointer from the installed allocation. Both stores keep the active block last. Check sizes, alignment, the unchanged first base before reading old slots and before passing a previous result to a worker, growth, spills and a large first block in `tg_arena_growth_keeps_slots_live_across_spills`, `arena_alloc` and `named_arena_loops`. |
| Wait and cleanup | Only the caller touches descriptors. Workers keep stable payload pointers. No owner transfer, replacement or change to nulling. Wait preserves all blocks across generations. End joins and invokes owned cleanup in spawn order before dropping chunks, including implicit joins and errors. Check `tg_`, `task_progress`, `task_group`, `task_owned_captures` and `task_owned_results`. |
| Scope and evidence | No language, generic, interface, IR, ABI, cache or source control flow change. Compare release ABI probes for allocation requests, frees, alignment, payloads, live group timings and linked text. Include empty, singleton, spill, growth, repeated waits and uneven work. |

## Decision

Keep the singleton descriptor. The separate active Vec saved a
lookup but lost in all four generated one-worker tests. Reserving
exactly two descriptors on promotion added a resize for a third.
An extra alignment fast path also cost time on growth.

On macOS arm64 the header shrank from 88 to 72 bytes. For one task
with 24/24/16-byte slots a parked-worker probe counted five allocations
requesting 1,384 bytes instead of six requesting 1,528. The extended
probe's linked text grew by 724 bytes. With one worker, 24 alternating
pairs timed just opening, allocating and freeing storage. Median time
fell from 83.8 to 63.8 ns for one task and from 246 to 229 ns for 16.
For 17 through 2,048 tasks the paired time penalty reached 2.2%.
Ordinary arena controls over 32 pairs ranged from −2.5% to +3.4%.

The same generated Align object was linked against each release
runtime, with 24 pairs of fresh processes for each workload and pool
size. Output checksums agreed. Singleton and owned-result groups gave
median paired speedups of 1.06–1.08× with both one and eight workers.
Eight waits in one group gave 0.96× with one worker and 1.02× with
eight. A reduced four-task media check gave 1.01× and 1.13×. Timings
include registration, waiting and cleanup. The pool runs alongside a
helping caller. A separate live C probe gave 0.78× for a short
singleton with one worker. Claim only the small-group storage saving.
