# Exact-capacity array prefix copies

[Go's appendSlice lowering](https://github.com/golang/go/blob/go1.25.0/src/cmd/compile/internal/walk/assign.go#L448-L539)
separates the length and growth decision from the bulk transfer.
In align-llm native sampling, the large-limit arm sorts token IDs, then
pushes a runtime prefix into a new exact-capacity builder. The source
owner must remain independent. Try the [Plan 363](363-full-slice-append.md)
bulk operation with an explicit range check.

## Closure matrix

| Path | Rule and verification |
| --- | --- |
| Admission | Only checked HIR in ordinary statement blocks, including conditional arms. A fresh local scalar heap builder with explicit i64 local capacity, separate zero-initialized or zero-reset local index and the exact Plan 363 push loop. Require that same capacity as bound, and an indexed direct dynamic array local or parameter of matching element type. Exclude booleans, records, strings, fields, computed expressions, other writes or calls. Reject borrowed projections. The index must be a fresh local or a previous let in this block, distinct from the limit. Check positive and negative cases in `m12_array_builder`. |
| Evaluation | Lower construction and index initialization normally first. Thus negative/overflowing capacity and allocation failure occur before source reads. Borrow the array descriptor using ordinary array-to-slice rules. No transfer, source nulling, cleanup flag change or temporary owner. The fresh builder cannot alias the source. No mutation of array or bound within the loop. |
| Control | When the bound is positive and at most the source length, append the checked prefix with existing SubSlice and A73. Set the index to the bound. Fall back to the original loop for other lengths, preserving the first failing index, trap and previous updates. Keep original source spans. Join before subsequent statements. No special lowering of return, propagation, match, else, map_err, arena or cleanup. Test nested and reset forms, empty, partial, full, too long, negative, subsequent index use, source reuse and adjacent exits. |
| Integration | No new producer, ABI, serialized data or cache format. Same lowering after specialization and for imported bodies. Verify whole, per-unit and cache replay, array ownership and region checks in `m12_array_builder`, `fb_region` and named sort execution. |
| Measurement | Compare identical release sources and one fixed runtime for prefix alone and full candidate ranking, with byte and allocation observation. Include 129, 1024 and full limits, ties, periodic and random scores, and compare code size. No speed threshold in tests. |

## Decision

Keep the guarded append. Local macOS arm64 comparison used the same
sources and release runtime, cache and runtime LTO disabled, and
16 alternating compiler-output pairs. Both ordinary and allocation
observer links passed 163 cases per arm. Requests, peak requested bytes
and returned capacities matched. Timed calls include an element read
and freeing the result. They exclude model inference and token drawing.

Both outputs were remeasured at macOS deployment target 11.0. This replaces
the initial comparison whose baseline object hashes reproduced at
27.2 and whose optimized hashes reproduced at 11.0.

At 152,064 entries a standalone full prefix went from 317 to 25.5 µs.
Including ranking, the median paired change was −9.12% for periodic
scores and −3.22% for random scores. Returning 101,376 unmasked entries
gave −2.66%. With 152,064 entries the differences for complete ranking
at limits 129 and 1,024 were within 0.27%. Object text increased from
172 to 212 bytes for the standalone copy and from 1,752 to 1,776 for
the complete candidate source.

At 4,096 random entries the isolated copy fell from 8.38 to 0.46 µs.
Repeating full ranking across 16 fresh process pairs per limit (eight
timed pairs each) gave median changes per process pair of −3.33% at
limit 129 and −2.27% at full length. Two copies of the baseline ranged
from −19% to +21% across the same controls. No reliable ranking gain
at this size.
