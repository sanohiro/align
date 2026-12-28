# Append runs to region array builders

[Plan 17](17-library-boundary-prerequisites.md) requires one final
compaction of initialized chunks. [Plan 287](287-counted-array-builders.md)
excludes region builders. Adapt the chunk loop in
[bytes 1.10.1](https://github.com/tokio-rs/bytes/blob/v1.10.1/src/buf/buf_mut.rs#L238-L255)
to element counts and retain the existing arena growth policy.
[Plan 297](297-text-batching.md) covers the separate string builder path.

## Implementation closure

| Boundary | Invariant and owner |
| --- | --- |
| Admission | Keep the A73 append signature, checked source count and byte extent. Null, nonpositive and oversized inputs stay inert. Zero stride retains checked logical growth, including overflow failure. Heap and stack still reserve once. `region_array_builder_rejects_invalid_ffi_layout_before_allocation` checks length, capacity, head, tail, arena block count and cursor after each rejected append. `array_builder_read_tests` and `builder_length_tests` cover zero stride and non-region builders. |
| Growth | Request one element only on an absent or full tail. Preserve explicit capacity, the four-element floor, doubling, allocation order, layout and failure boundaries. Stop each run at the signed length limit so the first excess element fails as before. `region_array_builder_append_preserves_push_chunks` compares exact per-chunk lengths and capacities against pushes. The `append-tail-overflow` case in `array_builder_read_failures` checks signed overflow with real tail space. |
| Copy | Require a stable readable source, disjoint from builder writes. Separate allocations in the same arena stay valid across growth. Bound by remaining elements and free tail slots. The checked source size bounds both source offset and copy length. The checked chunk size bounds the destination offset plus length. Raw byte copy preserves aggregate layout. Publish both lengths only after copying. Check reads at boundaries, a subsequent push and all final bytes in the same owner. |
| Lifetime | Keep the builder exclusive and all nested view provenance intact. No retained source range, move, source nulling, replacement, Drop, return, early exit, branch or loop join change. Same generic instances, interfaces, whole and per-unit calls, runtime ABI and cache rules. `fb_region` covers source admission and execution. `region_array_builder_compacts_empty_single_and_multi_chunk_values_once` owns final compaction and arena cleanup. |

## Linked comparison

Apple M1, Rust 1.96.1. Compare the existing release archive, an unchanged
`rustc -O` static library built from the same runtime source and a matched
build with the new region loop. Reuse the same release dependencies.
Link a C probe with `cc -O3 -Wl,-dead_strip`. Check all bytes before timing,
then read both ends and the length on each call. Time arena creation,
builder creation, append, build and cleanup together. The heap control
includes result release. Generate input byte `i` as `(73*i + (i >> 6)) % 256`.
Use four warmups per case and median thread CPU ns per call across 18 fresh
processes per arm, all six execution orders three times. The prefix case
includes two pushes before the 65-element append.

| Stride | Appended | Capacity | Calls per batch | Release | Rebuilt | Chunked |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 8 | 0 | 0 | 12,000 | 175.74 | 172.01 | 173.27 |
| 8 | 1 | 0 | 12,000 | 180.70 | 173.75 | 184.63 |
| 8 | 6 | 0 | 12,000 | 202.44 | 201.39 | 184.94 |
| 8 | 65 | 3 | 6,000 | 496.46 | 493.69 | 238.22 |
| 8 | 1,024 | 0 | 1,000 | 4,550.91 | 4,482.68 | 509.48 |
| 8 | 1,024 | 1,024 | 1,000 | 4,443.87 | 4,396.21 | 386.81 |
| 1 | 65,536 | 0 | 18 | 245,355 | 244,726 | 4,865 |
| 8 | 65,536 | 0 | 18 | 277,727 | 275,510 | 24,559 |
| 24 | 65,536 | 0 | 18 | 399,106 | 403,813 | 77,404 |
| 8 (heap) | 1,024 | 0 | 1,000 | 174.65 | 174.73 | 193.81 |

The linked Mach-O text grew by 48 bytes. A single-element region append
cost slightly more. Moving the heap control to the start of a separate
probe with 40,000 calls per batch gave 279.36, 291.45 and 258.26 ns
respectively. The direction of the heap difference depends on the run.
Keep the region change for bulk appends. These are local runtime results.

With both versions built by Cargo in release mode, a second run of the
same probe alternated the order over twelve process pairs. For 1,024
eight-byte elements, the median went from 4,558 to 513 ns without initial
capacity and from 4,460 to 395 ns with exact capacity. For 65,536 elements
the eight-byte case went from 279 to 25 µs and the 24-byte case from 427
to 74 µs. One element measured 191 vs 189 ns. The heap control measured
198 vs 206 ns.
