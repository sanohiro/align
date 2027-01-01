# Local builder headers beside ordinary operations

[Go's escape analysis](https://github.com/golang/go/blob/go1.25.0/src/cmd/compile/internal/escape/escape.go)
follows each allocation along the assignments that use it. Unrelated
operations in the function have no edge to it. Align's
[header proof](358-fused-builder-headers.md) instead rejected every
builder in a function containing any rvalue outside a short list. A
struct field, array element, `Result` or `?` was enough. Raw release IR
for twelve modules of the three consumers had 16 stack headers and
71 heap headers.

## Closure matrix

| Boundary | Proof and owner |
| --- | --- |
| Admission | For an rvalue with an explicit operand list, reject the slots whose header occurs among the operands. An rvalue without one still rejects every slot in the function. Reuse the exhaustive list in `loop_facts`, whose arms name every field. Add the byte, buffer, string, allocation, error and JSON document operations found in consumers. No I/O entries, their cost hides a header. Owner `stack_header_audit_rejects_only_the_wrapped_builder`. |
| Escape | No change to the requirement that every header load feeds an audited builder operation, to the ban on aliases, second stores and other builder-typed results, or to rejection at calls, captures, stores and returns. A header given to user code stays boxed without affecting others. Owners `stack_headers_survive_ordinary_operations`, `array_builder_crossing_user_call_stays_boxed`, `escaping_array_builder_keeps_boxed_header`, `stack_header_reassignment_keeps_live_storage_distinct`. |
| Cleanup | Existing stack finish and free entry points, selected per slot as before. More functions now reach them through `?`, early return, unfinished loop iterations and recursion. Owner `m12_array_builder::stack_headers_across_fallible_loops`, with unchanged requested live bytes. |
| Integration | Codegen decision only. No MIR, ABI, interface, runtime or cache format change. |

## Decision

Keep the operand audit. In the same twelve consumer modules, raw release
IR now has 60 stack headers and 27 heap headers. The rest are in
functions that also do file, network or tree operations, or hand the
builder to another function.

Matched macOS arm64 release objects at deployment target 11.0, baseline
CPU, runtime LTO and cache off, against one runtime archive. Kernels
copy the shape of align-llm `hex_u64`, align-media `preserve` and a
decoder using `?`. The observed link returned equal results for 300
inputs per kernel, with every malloc matched by a free. Each builder
constructed lost exactly one 56-byte (text) or 64-byte (array) request.
Median thread CPU over 24 alternating process pairs, including disposal:

| Kernel | Before ns | After ns | Paired change |
| --- | ---: | ---: | ---: |
| hex, 16 digits | 173.5 | 144.5 | −13.1% |
| hex, 2 digits | 69.5 | 40.3 | −38.1% |
| preserve, 32 handles | 153.9 | 119.5 | −20.9% |
| fallible decode, 1 element | 52.5 | 26.8 | −42.6% |
| fallible decode, 16 elements | 87.4 | 62.7 | −29.0% |
| fallible decode, error at the fourth element | 58.0 | 31.0 | −42.3% |
| four short builders on a cold branch, taken | 225.7 | 119.4 | −42.3% |
| same function, branch not taken | 3.50 | 3.75 | +6.1% |

At 4,096 elements the decoder measured +2.6% and an unreserved builder
+1.8%, winning 9 and 11 of 24 pairs. Their optimized loops are identical
in both arms, so read these as no change. The branch not taken pays for the
larger frame, 64 bytes per selected slot. Object text grew from 1,257 to
1,341 bytes. Recursive functions use the same extra stack per active call.
