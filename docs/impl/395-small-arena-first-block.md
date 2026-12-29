# Small first block for every arena

An `arena { }` with one small allocation took a 64 KiB block from the C
allocator, usually cleared to zero, and gave it back at the end. That costs
about 600 ns on macOS, more than the work in many such regions. Task groups
already start with 1 KiB and grow by four up to 16 KiB
([plan 326](326-task-arena.md)).

All arenas now start with 1 KiB and grow by four. The largest ordinary block
stays 64 KiB for arenas and 16 KiB for task groups. A request which does not fit
still gets a block of its own size, and requests from 64 KiB still leave the
active block in place. Addresses stay stable, the initialization contract of both
allocation classes is unchanged, and the end of the region still frees
everything.

An arena which fills 64 KiB holds 85 KiB in four blocks instead of one block. The
pool of whole arenas described in the roadmap would keep memory per thread and
clear it again on reuse; it is less needed now and stays unimplemented.

| Boundary | Owner |
| --- | --- |
| Growth 1, 4, 16 KiB, large requests, live bytes, zeroing, reset | `arena_alloc_large_spills_keep_the_small_cursor_and_reset_together` |
| Stable addresses over many blocks | `arena_alloc_is_stable_across_chunks` |
| No block for an empty request | `arena_alloc_zero_size_never_grows_chunk_count` |
| Task groups | existing `tg_arena` owners |

## Decision

Keep. Apple M1, release build, ns per region, smallest of seven runs, alternating
builds, ranges over three or more repetitions.

| Region | 64 KiB | 1 KiB |
| --- | ---: | ---: |
| One `heap.new` | 690–800 | 73–83 |
| 100 `heap.new` | 1007–1149 | 409–440 |
| 1,000 `heap.new` | 4159–4214 | 3851–3877 |
| 10,000 `heap.new` | 39991–47054 | 36320–41994 |
| 200,000 `heap.new` | 738964–857981 | 719543–802956 |
| `to_array` of 16 `i64` | 547–696 | 74–84 |
| `to_array` of 4,096 `i64` | 1098–1274 | 1061–1326 |
| `json.doc` of 7 bytes | 186–213 | 107–115 |
| `pkg.auth.verify_hs256` | 2322 | 2134 |

A 4 KiB first block took 105 to 112 ns for the 16 integers and gained nothing for
larger regions.
