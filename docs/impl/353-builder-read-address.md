# Direct initialized scalar builder reads

[Plan 209](209-builder-copy-reads.md) authenticates one immediate
Copy read. Test a specialization of its A44 address selection in
LLVM lowering. The [List indexer](https://github.com/dotnet/runtime/blob/v9.0.0/src/libraries/System.Private.CoreLib/src/System/Collections/Generic/List.cs#L130-L140)
uses an unsigned check against initialized length. Align also has
chunked storage, a signed length ceiling and a variable element size.

## Implementation closure matrix

| Boundary | Proof and owner |
| --- | --- |
| Formation and evaluation | Preserve checked HIR, MIR, read reservation, index evaluation once and validation before lowering. Restrict the direct path to authenticated integer, float, bool and char element types with a positive native stride. Local builders and reads through shared or mutable borrow parameters use the same rule. Keep records, zero-size types and remaining admitted layouts on A44. View-bearing elements still fail Plan 209 validation. Check `builder_copy_read_mir_matrix`, `builder_copy_read_native_layout` and driver `builder_copy_reads::formation_and_domains`. |
| Native header | The A44 precondition requires a live aligned header with valid storage and no concurrent mutation, or null. Branch to A44 on null before any header load. Reuse the push layout offsets for initialized length, stride, arena and data. Both header allocation modes use these offsets. Check `scalar_push_fast_path_layout_matches_the_runtime` and extend `builder_copy_read_header_selection`. |
| Address selection | Only take the direct path for a null arena field, matching stride, unsigned length at most i64::MAX divided by stride and unsigned index below length. This excludes every negative index, signed length overflow and invalid byte offset. The native invariant proves nonempty heap storage has a readable data pointer through length, irrespective of spare capacity. Only here load data and compute the byte offset. Every other case calls A44 with the original operands, preserving length-before-bounds failure, chunk traversal and offset checks. Use a dynamic i64 index in `builder_copy_read_native_layout` to check the guards, index times stride, byte GEP and A44 fallback with the original index. Extend `builder_copy_reads::formation_and_domains` with two distinct values and nonzero ordinals across scalar widths, exercising heap and arena storage. Keep `array_builder_read_tests` and native bounds controls. |
| Copy, control and lifetime | Join pointer values locally then immediately use the existing alignment-one load and boolean conversion. No retained address, speculative payload load, new metadata, error edge or cleanup. Keep read effects for discarded values. Ordinary construction, moves, replacement, return, source nulling, Drop and allocation are unchanged. Index branches, joins, loops, early exits and error propagation precede selection. Check `builder_copy_reads::evaluation_and_control` and `lifetime_and_growth`. |
| Units and timing | No exported symbol, layout, IR variant, generic, cache or serialization change. Check `builder_copy_reads::imports_and_cache`. Compare identical generated kernels with one runtime for paired span lookup and copying initialized samples. Check all elements, A44 traffic, code size and thread CPU for heap and arena controls before accepting. |

## Decision after measurement

Keep A44 for all reads. Both experiments below were removed before
shipping. The matrix above describes the proposed specialization.
The proposed owner extensions were unnecessary once it was rejected.

On macOS arm64, link baseline CPU release objects without runtime LTO
against the same runtime. Compare a combined guard (eight alternating
pairs) with a second trial branching to A44 on arena storage before
the numeric checks (twelve pairs). Each trial passed 656 cases on
both builds, including heap, single-chunk and growing arena storage.
Count A44 calls separately from timings. Heap calls disappeared for
the tested reads. Arena calls remained one per read.

Median paired change in thread CPU per invocation, including result
construction and disposal. The copy uses the overlapping windows of
align-voice speech streaming. The paired lookup models the two
initialized reads in align-llm expert tracing, excluding hashing.

| Shape | Combined | Arena first |
| --- | ---: | ---: |
| Copy 5,200 codes from offset 4,400, heap | −0.6% | −0.4% |
| Same copy, one arena chunk | +28.6% | +14.1% |
| Same copy, multiple chunks | +5.7% | +5.2% |
| 958 shuffled pairs, heap | −15.3% | −15.8% |
| Same pairs, one arena chunk | +28.9% | +14.7% |
| Same pairs, multiple chunks | +7.9% | +3.4% |
| 8,192 reads during heap growth | −11.0% | −10.2% |

The paired kernel grew from 288 bytes of text to 384 and 392 bytes.
The earlier branch reduced the penalty without removing it. Revisit
if the storage mode can be proved before entering the loop.
