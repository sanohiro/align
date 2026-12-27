# Indexed array lengths and dynamic prefix evaluation

At `6df0d33b` the release compiler on arm64 emits a length clamp and an
extra bounds failure for a loop over `rows[i].cells[j]` ending at
`rows[i].cells.len()`. The indexed field has its own scalar load, outside
Plan69's borrowed header helper. Plans196 and 205 already authenticate that
this is an initialized length. The loop is representative of indexed arrays
in media's pose records and LLM's case IDs. Voice also reads indexed text
fields, which are outside the array optimization.

## Implementation closure matrix

| Boundary | Invariant and owner |
| --- | --- |
| Length fact | Apply Plan69's existing half-open `[0, 2^63)` range to the scalar i64 length load of an authenticated indexed owning scalar or AoS array. Keep the exact field type check and the nonempty path. No range on element data, by-value extracts or layout lookalikes. No alias metadata, caching, assumption or speculative load is added. Driver `loop_facts::g1_len_range_on_indexed_array_fields` covers both array classes and a signed element. Existing G1 controls cover JSON nodes and by-value extracts. |
| Evaluation and traps | Keep Plan273's guard, reservation, typed path and physical field resolution before this load. The new owner checks that a loop scanning the selected array loses its redundant inner trap while the outer guard and an independently indexed read retain their traps. Codegen `borrowed_element_guard` and driver `indexed_array_field_copy_reads::producer_and_bounds` reject malformed evidence. |
| Storage and control | No change to formation, move, nulling, replacement, cleanup, allocation, access order or returns. Driver `indexed_array_field_length` covers empty fields, branch and loop joins, error propagation, early exits and owner retirement. `indexed_array_field_copy_reads` covers chained record fields, generic and imported reads. Existing whole and per-unit lowering share this scalar load. Compiler identity invalidates caches. Interfaces, MIR, runtime ABI and ownership stay unchanged. |
| Measurement | Compare matched optimized IR and native results on the scan above. Recheck R97's dynamic call and R109's residuals against the original LLM source. Keep Plan70's inline policy. Report local code shape separately from consumer acceptance and latency. |

## Local qualification

Use the `get` and `scan` functions in the new owner as both exports to
`emit-llvm --stage optimized` and `emit-obj` with `--profile release
--target-cpu baseline`. On Apple M1 with LLVM 22.1.8 the scan loses one
`llvm.smax.i64`, two `llvm.umin.i64` and the inner bounds failure. Its
outer failure remains. Both failures remain in `get`. The arm64 object
loses the sign clamp and its text shrinks from 260 to 232 bytes.

A native probe checked 529,935 cases per object, comparing sums, signed
values and the index/length pair at the failure hook. It exercised lengths
0 through 1,024, each valid scalar index, adjacent invalid indices, both
i64 extremes, an empty outer array and invalid outer indices. Nine
alternating pairs then scanned one row repeatedly with identical checksums.
Medians in nanoseconds per call include the exported call overhead.

| Cells | Calls per sample | Baseline | Candidate |
| ---: | ---: | ---: | ---: |
| 8 | 12,500,000 | 4.67 | 4.37 |
| 134 | 746,268 | 37.25 | 34.95 |
| 1,024 | 97,656 | 274.87 | 279.90 |

The longest scan was 1.8% slower in this sample. The code shape is the
regression criterion. In media's `guide_pose` at `7a6c0c6`, all three
optimized indexed field lengths gain the fact. The loop uses a fixed limit
and all four bounds failure sites remain.

For LLM at `6958b50e`, run the same release/baseline `emit-llvm` on
`src/main.align`. None of the 213 raw units uses this indexed array length
load. Baseline optimized IR across 1,769 Align functions contains 765
signed i64 less-than-zero comparisons, 1,494 direct bounds failures and
682 direct range failures. These IR counts do not measure the linked
arm64 bit-63 target or product latency.

R97 retains one direct `starts_with` call in
`native_cuda_responses.streaming`, zero `ends_with` calls and 418
`str_eq` calls. On the raw response unit, LLVM 22 `opt -O2
-pass-remarks-missed=inline` reports cost 50 against threshold 45 for the
dynamic prefix. Combining the two length exits still costs 50. An explicit
pointer-equality fast path costs 55. Combining null and length exits in
three other local probes costs 60. All five probes retain the call. Keep
the existing primitive and inliner policy. The original zero-prefix
acceptance remains open.
