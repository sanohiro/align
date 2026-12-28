# Large tagged storage in generated code

[Plan 376](376-small-tagged-values.md) later removed the 64-byte minimum and uses integer lanes for short payloads without padding.

Plan71 uses an alignment anchor and an array of S byte lanes for union
storage. Plan252 separately freezes the tag and the complete storage,
including inactive bytes. In a real 5,184-byte Result this exposes more
than five thousand individual scalar results to LLVM's SelectionDAG.
Large zero and aggregate copy sequences dominate lowering, especially
on error edges. Preserve byte lanes but group naturally aligned runs
into fixed vectors. Do not freeze a wide scalar in place of byte lanes:
a padding byte must never invalidate a neighboring active lane.

## Implementation closure matrix

| Boundary | Rule and acceptance |
| --- | --- |
| Formation | In the single shared union_shape constructor for sums, Option and Result, when S is a multiple of 8, at least 64 and max payload alignment is at least 8, use [S/8 x <8 x i8>] as the second member after [0 x Anchor] after the original u32 size check, if the vector store width and allocation stride are eight, the field offset stays zero, its target ABI size is exactly S and its alignment does not exceed the anchor. Otherwise keep [S x i8]. No runtime selection, host CPU, unproved alignment or allocation. Codegen `wide_tagged_storage` verifies selected and refused layouts, including equal widths with different alignment and a mixed-size tail, on the actual target. |
| Placement and freeze | No change to field order, byte offsets, ABI size, alignment, omission, reservation, discriminator, opaque-pointer GEP, initialized-before-publication or element-wise freeze. No use of inactive bytes. Retain separate tag and payload freezes for each construction or clone. Existing payload-map, storage, placement and freeze tests plus generated `wide_tagged_storage` tests with tag-only arms, partial writes, padding, nested tags, copy and owned payloads. |
| Transfer | This is a private LLVM type change and may affect argument/result registers. Use one exact type for callers, callees, address-taken thunks, return classifier and every compilation mode. Never a source extern type. Plan71 external --export object wrappers have a target-specific ABI: update independent LLVM harnesses with the compiler. Driver `owned_tagged_payloads::wide_tagged_export` checks both an argument and a return on such a wrapper. All objects in one program are produced by the same compiler, including package and local cache keys. Compiler fingerprint changes, no persisted LLVM body or interface reuse across versions. Plan71 §2.1 includes the compiler fingerprint, target and full reachable type graph. No change to source ABI, symbol or data layout. |
| Control | No change to ownership, provenance, moves, source nulling, assignment, Drop dispatch, aggregation, malformed input rejection or trap order. Driver `owned_tagged_payloads::wide_tagged_storage` exercises imported generic pass-through, conditional and loop joins, early exit, match, ? and else, repeated moves of heap-owning arms, scalar and array bytes in both successful and error cases. Reuse existing tagged resource and map_err owners. Include whole and per-unit builds, cache reruns and ThinLTO. |
| Measurement | Compare identical large result binaries (cold and warm), compile time, section sizes and executed output. Verify that the expensive LLVM node expansion is reduced. No release SLA, extra optimization pipeline or user annotation. Update Plan71's physical ledger and backend documentation on acceptance. |

## Local qualification

Apple M1, LLVM 22, release profile, baseline, per-unit native builds.
Use the driver fixture with 48 i64 words (indices 0 and 47 carry `i`
and `i + 9`, interior elements equal their indices), printing the last
word in main. Five alternating pairs with other builds running. Each
pair uses a new cache per compiler and runs a second time with that
cache. Compare 5b0cf37a and the grouped carrier candidate including
the single-use predicate change (no such calls in this source).

| Median | Original | Grouped |
| --- | ---: | ---: |
| Cold wall / user CPU (s) | 1.20 / 0.79 | 0.24 / 0.22 |
| Cold peak RSS (bytes) | 94,699,520 | 76,398,592 |
| Warm wall / user CPU (s) | 0.16 / 0.13 | 0.20 / 0.13 |
| Mach-O __text (bytes) | 211,556 | 207,404 |
| Whole file (bytes) | 462,920 | 463,016 |

Both print identical bytes. The change targets cold lowering. No warm
speedup or universal file size reduction is claimed. A separate LLVM
caller also round-tripped the exported pass-through with byval input,
sret output and both tags, checking the last word, flag and signed error.
