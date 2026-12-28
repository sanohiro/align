# Local text builder headers after write fusion

[Go's short string concatenations](https://github.com/golang/go/blob/go1.25.0/src/runtime/string.go#L28-L68)
suggest examining the total number of allocations for common small
arities. In align-voice path joins and align-media layer names,
[Plan 297](297-text-batching.md) combines adjacent writes but leaves
the removed calls' receiver loads in MIR. The escape check treats
such loads as unaudited. Even two strings can pay for a boxed header.

## Replacement prerequisite

Raw release IR for a mutable builder initialized twice in one slot
shows both stack initializers writing the same address before the
first Drop. Assignment evaluates its right side while the old value
is live. Reusing that header overwrites the old payload, then drops
the replacement. This also applies to array builders. Fusion must
not expose more callers to this existing lifetime error.

Require one direct constructor store per promoted slot, in addition
to all existing use checks. Any other store still rejects the slot.
Use separate boxed headers for replacement and retain the existing
evaluation and cleanup order. A new local in a loop retains the
existing scope cleanup on each iteration.

## Implementation closure matrix

| Boundary | Proof and owner |
| --- | --- |
| Formation and use | During checked HIR lowering record only direct local receivers of string or integer writes that produced a fresh load for this occurrence without a temporary owner. Associate the write result and receiver IDs privately in the lowering context. A local load has no runtime effect and its sole use here is the write. Never infer this from its type or position alone. No change to validation, generics, IR or serialization. |
| Fusion | Consult this record only for the removed operations of an already admitted pair or string/integer/string batch. Confirm the exact receiver load in this block. Remove that definition with the write, keeping value IDs stable and the same statement/line mask. Leave the final receiver, argument evaluations and their side effects in order. Preserve all existing barriers, including changed receivers, calls, stores, branches, loops, joins, early returns and error edges. Check adjacent, triple and barrier shapes with `text_batch`. |
| Replacement | Enforce a single constructor store in the shared stack proof. Reject multiple stores including distinct constructors in straight-line, branch and repeated assignments. Keep rejecting aliases and mixed stores. Update the previous count-only replacement check to `stack_header_reassignment_keeps_live_storage_distinct` with nonzero capacities for text (including a fused pair) and array builders. Verify boxed init, Drop and finish and run replacement through a loop in `text_batch`. Keep `m12_array_builder` including unfinished deep Drop. |
| Escape and cleanup | Preserve rejection of all unclassified uses and boxed fallback. No changes to allocation ABI, slot moves, replacement, source nulling, return flags, Drop or owned output. Test fused local initialization and finish in `proven_nonescaping_builder_headers_use_stack_storage`. Keep `unaudited_rvalue_wrapping_builder_rejects_stack_header`, the exact operand validator, `builder_byte_views`, `text_builder_params` and imported execution. No new stack path for escaped headers. |
| Measurement | Compare release objects linked to the same runtime with runtime LTO off. Count requested bytes and allocations including the header, verify every result and its disposal and time two to four writes, path joins, empty inputs and growth edges. Inspect code size and distinguish backing storage growth from header allocation. |

## Local comparison

Compare baseline CPU macOS arm64 release objects without runtime LTO
against the same runtime. The normal and allocation-observing links
each passed 550 cases per build. Count every positive request including
resizes. Each case lost one 56-byte request and the associated free.
The unchanged caller-owned stack path uses 64 bytes per selected
slot. Kernel text grew by 12 bytes in each of the four exports.

Median thread CPU in ns per call including disposal over twelve
alternating pairs. These are synthetic argument sizes drawn from
the indicated consumers.

| Shape | Before | After |
| --- | ---: | ---: |
| Voice concatenation, 19 + 12 bytes | 40.07 | 28.50 |
| Media concatenation, 26 + 7 bytes | 41.26 | 29.35 |
| LLM path, 25 bytes + slash + 37 bytes | 76.09 | 63.76 |
| Voice path, 6 bytes + slash + 11 bytes | 74.17 | 62.40 |

This experiment isolates the header. The 63-byte path still makes
two backing requests totaling 89 bytes. Reassigned slots deliberately
pay for independent headers. Their cost is outside these timings.
