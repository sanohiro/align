# Large JSON document node storage

**Current staging:** the vector which the arena takes over is filled as
[plan 433](433-small-json-documents.md) says. Its rules of adoption are the ones below.

[simd-json's parser](https://github.com/simd-lite/simd-json/blob/v0.15.1/src/lib.rs#L741-L746)
keeps a [typed vector in its tape](https://github.com/simd-lite/simd-json/blob/v0.15.1/src/value/tape.rs#L9-L19).
Compare retaining Align's completed staging vector with copying it into
a fresh arena spill. Keep the existing immutable input, node format,
navigation rules and arena lifetime.

## Implementation closure

| Boundary | Invariant and verification |
| --- | --- |
| Validation | Build the vector locally through the existing parser. Validate input length, UTF-8, depth, escapes, trailing bytes, node count and checked node byte size before any arena mutation. Errors leave the output zeroed and drop the temporary once. Check `json_doc_failures_publish_only_invalid_and_recover`, late errors in `json_doc_large_storage`, driver `json_doc_error`. |
| Move in | For at least one CHUNK of initialized nodes, compare (a) retaining only dense vectors with unused bytes bounded by both 1/8 live bytes and one CHUNK and (b) shrinking spare capacity before adoption. Check actual capacity. Preserve the existing copy order for small or ineligible inputs. No change to byte alignment or the node count visible to readers. Compare boundary counts and sparse shapes. |
| Stable access | Obtain the read pointer from the final Vec after any resizing. Move its handle once into an arena chunk with no mutable byte-storage access. Allocate the tape header first on adoption and insert the typed owner immediately before the active byte block. Moving the outer array never moves node storage. No exposed capacity, typed-to-byte Vec conversion, per-arena field or change to the bump cursor on insertion. Cover pointer identity, live lengths, multiple tapes across growth, dirty/zeroed allocations, escaping and navigation in `json_doc_large_storage`. Also run `arena_alloc`, `tg_arena_growth_keeps_slots_live_across_spills`, `json_doc_` and driver `json_doc_keys`, `json_doc_encode`. |
| Release | The tape borrows immutable input independently. Copy handles remain bounded by both regions. Publish only after the owner and header are ready. No owner move-out, replacement or source nulling. Reset clears all chunks, end drops all remaining chunks, both through ordinary typed Rust Drop. Check reset, reuse and end on the same arena, including mixed sizes and malformed input. Count live requests after each phase. |
| Compiler | Private storage only. No type, ABI, error, cleanup, monomorphization, interface, artifact or cache change. Existing whole-program and per-unit calls, returns, branch and loop joins, propagation, mapping and early exits all use the same runtime entry and caller-owned arena. |
| Comparison | Measure requests, peak and retained bytes, and alternating parse/touch/release timings. Include small options, 64 KiB boundaries, vocabulary objects and scored rows as in [Plan 309](309-json-strides.md), two documents and invalid suffixes. Separate peak from cumulative requests and check retained slack before adoption. |

## Separate resource list trial

The initial chunk design changes the fast path and destructor of every
arena. Also test isolating adoption in the existing list of external
resources. Keep byte chunks and the bump allocator completely unchanged.

| Boundary | Invariant and verification |
| --- | --- |
| Mappings | Replace the private mapping pair with a tagged mapping or sealed typed vector. Keep the original address and length, successful mapping registration point, validation failure unmap, empty files and mapping alternatives. Drain in insertion order on reset and end. Only the mapping case calls munmap, exactly once. A node vector contains offsets alone and Drop never dereferences the input. In `json_doc_large_storage`, record actual munmap arguments and result per thread. Assert one successful call per registered address and length in order across mixed storage, reset, reuse and end. Run `fs_read_file_view_` for empty and invalid views. |
| Nodes | Same validation and adoption rule. Allocate the header before insertion. Retain the moved typed vector in the separate list instead of inserting before the active chunk. Neither the byte allocator nor the chunk cursor can access it. Verify list growth and earlier handles as above. Check extra descriptor capacity on maps, adopted nodes and empty arenas. |

## Decision and local comparison

Use the separate resource list and shrink large successful vectors.
Do not retain excess capacity. Fall back to the original copy if
shrinking leaves slack. The allocator can move the vector when shrinking.
This removes a separate destination and explicit copy, with no guarantee
of in-place resize. The dense-only policy missed both large consumer
shapes. Both typed bump-chunk variants slowed repeated reset of a
one-node null document. The shrink variant took 172 ns against 135 ns
and remained 28–29% slower in four reversed runs.

Compare release static archives on macOS arm64 in two persistent native
processes. Warm up four alternating pairs, then take the median of 16
paired thread CPU ratios including parse, root and last-child probes and
release. Reset reuses the arena. End includes opening a new one. Check all
rows and materialization independently. Exclude input creation and I/O.
These are synthetic document shapes, not application timings.

| Document | Before / after reset | Before / after end | Peak live requested bytes through parse, before → after |
| --- | ---: | ---: | ---: |
| null | 1.004 | 0.997 | 65,784 → 65,784 |
| 10 options | 0.994 | 1.010 | 66,232 → 66,232 |
| 4,096 nodes | 1.121 | 1.124 | 196,796 → 131,352 |
| 4,097 nodes | 1.036 | 1.032 | 262,348 → 131,368 |
| 151,000 vocabulary entries | 1.205 | 1.214 | 13,286,348 → 8,388,664 |
| 256,300 scored rows | 1.057 | 1.062 | 29,145,356 → 16,777,272 |
| Both large documents together | 1.080 | 1.066 | 33,977,376 → 21,675,048 |
| Late invalid vocabulary suffix | 1.002 | 1.000 | 8,388,664 → 8,388,664 |

A reversed 20-pair check put null and options within 1% and retained
the wins on both large shapes. The separate allocation observer counts
a resize as a replacement request. Peaks exclude allocator-internal
overlap, rounding, RSS and source bytes. On this target each resource
descriptor occupies 24 bytes versus 16 per mapping before. A first
adopted vector starts a 96-byte list, kept through reset. Vocabulary
parsing adds one resize and 92 cumulative requested bytes, including
the list and saving four alignment bytes. All 22 cases return to zero
live requests at end. Linked probe text grows by 668 bytes.
