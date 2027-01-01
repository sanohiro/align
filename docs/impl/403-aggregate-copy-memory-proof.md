# Aggregate copies proved by LLVM's memory analysis

[Plan 377](377-large-record-copies.md) and [Plan 378](378-large-result-exits.md)
turn a loaded and stored aggregate of more than 64 bytes into one block copy. They
walked the instructions between the load and the store with their own list of
harmless ones. In the align-llm main program most large loads still failed that
walk: a result is matched on its tag and stored in another block, an owner is
cleared before its value arrives, a union is frozen as a whole. LLVM then splits
every such value into its fields. The optimized module had 53,000 `insertvalue`
and 97,000 address computations.

## Rules

All of this runs in `cpp/return_transport.cpp`, before LLVM's own passes, on
aggregates of more than 64 bytes.

| Step | Rule | Refused |
| --- | --- | --- |
| Copy | A load whose uses are plain stores and extractions of small fields disappears. Each store becomes a block copy, each extraction a load of the field. `MemorySSA` must find no write to the source between the load and each store. | Any other use; a volatile access; a possible write on any path, loops included |
| Result slot | The slot of a call result needs no question when its other uses come before the load in the same block. Its lifetime ends behind the last store of each path. | A captured slot; a second end; a pointer made from the slot by anything but a field address |
| Clear | A zero store over the moved owner, between the load and the only store, moves behind the copy. | Any read or write of the owner in between, or a destination which may overlap it |
| Region | Memory from a call with a fresh result keeps its value only up to the next call in the same block. LLVM assumes that a call cannot reach fresh memory which it was not given, but the end of an arena or task group releases it. | Another block; any call but an intrinsic in between |
| Union | The store of a frozen tagged value stores the original value, and only the tag when nothing else is set yet. Inactive bytes in memory are never read, and in byte lanes an undefined byte stays alone. | Integer lanes ([Plan 376](376-small-tagged-values.md)), other shapes |
| Build in place | A slot which is written in one block and then copied as a whole is replaced by the destination. | A read of the slot, any call, or any access to the destination in between; a destination not known at the first write |
| Read the original | A slot which holds a whole copy and is only read is replaced by the source while `MemorySSA` finds no write to the source before the read. A block copy out of the slot becomes a `memmove`: the slot overlapped nothing, the source may overlap the destination. | A write to the slot, a capture, the end of the source's lifetime or region |

The last two steps are needed for speed, not only for size: the first version
without them built, moved and read an inlined `Option<Rec>` through three copies
and took 17 ns where the scalar code took 6.

Ownership, Drop, tags, layouts and symbols are unchanged. The tables
`large_aggregate_copies_become_block_copies_only_when_the_source_is_unchanged` and
`slots_between_two_copies_disappear_only_when_nothing_can_tell` own the rules, with
an accepted and a refused case for each; the driver suites own the behaviour.

## Decision

Keep. Apple M1, `emit-obj` with the release profile, user seconds, two or more
alternating runs, identical diagnostics. Before is Plan 402.

| Program | Before | After | Code before | Code after |
| --- | ---: | ---: | ---: | ---: |
| align-llm main program, all units | 65.7 | 49.9 | 2,406,324 | 1,939,136 |
| align-pipeline main program | 18.5 | 18.3 | 904,120 | 898,312 |
| align-media `gpu-owner` | 4.0 | 3.9 | | |

Running time of 20 million calls with a record of 392 bytes, ns per call, median of
three alternating runs:

| Case | Before | After |
| --- | ---: | ---: |
| `Result<Rec, Error>` through `?` and `match` | 15.8 | 11.2 |
| Three records passed by value | 0.6 | 0.6 |
| `Option<Rec>` made and matched | 5.3 | 5.4 |
