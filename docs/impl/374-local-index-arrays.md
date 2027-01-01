# Direct local index arrays

[Rust's trusted-length extension](https://github.com/rust-lang/rust/blob/1.96.1/library/alloc/src/vec/mod.rs#L4014-L4033)
reserves once and writes the exact number of elements. In align-llm's
native sampler, the first builder creates the positions of a score
array. The existing [counted factory](287-counted-array-builders.md)
requires a whole function. [Plan 367](367-array-prefix-copy.md)
handles the second builder, after sorting.

## Closure matrix

| Boundary | Invariant and verification |
| --- | --- |
| Checked shape | Match four adjacent statements inside a checked block, including a branch or loop. A new heap i64 builder reserved for the length of a direct dynamic array local, a fresh zero i64 index, Plan 287's exact push loop with that index as its value and the same local length as bound, then a fresh local binding of its build. Require distinct exact slots, no projected borrow, and both slots in drop_locals and drop_individual_locals, and no false individual cleanup span fact for either initializer. Reject any mismatch, extra evaluation, assignments, other exits, owning element or region. Check `m12_array_builder::local_index_fill` and the existing malformed HIR owners `scalar_inspection_and_capacity_records_reject_forged_operands`, `hir_body_validator_loop_and_break` and `checked_hir_body_fact_replay_covers_cleanup_and_function_effects`. |
| Builder reuse | Reject any assignment to the builder slot in its declaring block. The declaration's store is elided, so a repeated assignment would otherwise be the only constructor store and [Plan 358](358-fused-builder-headers.md) would give two live headers one stack slot. Check `local_index_fill` and, for live builder bytes and allocation balance, `local_index_fill_lifetimes`. |
| Other proofs | A fresh `HeapAllocBuf` and the array made from it are disjoint from parameters, as the builder they replace was. Keep byte guard removal after a fill in `local_index_fill_keeps_byte_guard_proofs`. |
| Storage | Read only the input length using the ordinary non-consuming load. Preserve checked stride and allocation failures before iteration. Use the counted factory's HeapAllocBuf and PtrStore proof, including zero length and final index. One i64-aligned payload, no header or stronger alignment. No user code, allocation, failure or early exit from allocation through initialization and binding. No inspection of the partial array. |
| Lifetime | Leave the builder's entry drop bit false. No builder instance to transfer or null. Publish a fully initialized MakeDynArray through the existing local binding and individual drop flag. No change to the input owner. Preserve all following moves, replacement, nulling, return, propagation, sort donation, branches, loop joins and early exit cleanup. Include this fill in `m12_array_builder::counted_builder_whole_units_and_cache`. Extend `buffer_donate` named-sort owners with this ascending fill followed by named sort. Verify single cleanup flag transfer and compare donation enabled and disabled, repeated construction, an early exit and visible final index. |
| Scope | Same lowering after generic specialization and materialization, no new public, IR, ABI, interface, validation or cache records. Verify original factory controls, full MIR tests and unaffected guards. Compare generated release objects for an isolated local fill and real sampling with a fixed runtime. Check complete order, ties, NaNs, masks, empty and large inputs, payload and header allocation counts, and text size. |

## Decision

Keep the direct fill. The first trial had an unrelated empty builder in
the guarded kernel change from a stack to a heap header, because the new
allocation was not an operation the header proof knew.
[Plan 375](375-builder-header-operand-audit.md) removes that coupling
and is the baseline here. It also keeps both ranking headers on the
stack, so this change removes no heap request.

Matched macOS arm64 release objects at deployment target 11.0, baseline
CPU, runtime LTO and cache off, with one runtime archive. Both arms
passed 213 cases on the ordinary and allocation-observed links, including
ties, masks, signed zeros and NaNs, with equal allocation traces. Median
thread CPU over 16 alternating pairs, including one result read and
disposal:

| Kernel | Elements | Before | After | Paired change |
| --- | ---: | ---: | ---: | ---: |
| IDs alone | 1 | 23.6 ns | 22.2 ns | −18.8% |
| IDs alone | 8 | 45.5 ns | 21.2 ns | −52.4% |
| IDs alone | 129 | 396 ns | 47.4 ns | −87.3% |
| IDs alone | 4,096 | 10.5 µs | 0.62 µs | −94.0% |
| IDs alone | 152,064 | 389 µs | 21.4 µs | −94.8% |
| Ranking, periodic scores, limit 129 | 152,064 | 4.77 ms | 4.09 ms | −13.9% |
| Ranking, random scores, limit 129 | 152,064 | 12.11 ms | 11.70 ms | −2.1% |
| Ranking, random scores, all | 152,064 | 11.73 ms | 11.44 ms | −2.5% |
| Ranking, masked scores, allowed only | 152,064 | 9.41 ms | 8.94 ms | −3.1% |

Generation itself is about 0.37 ms of the ranking at this size, close to
the random-score differences. The larger periodic change is not explained
by it and varied with order, as did 4,096 random scores (−1.7% and −8.1%,
winning 10 and 9 pairs). Limits up to 128 take the unchanged insertion path,
where the same harness showed −5.9% and −1.7%, a measure of its noise.
Object text went from 164 to 180 bytes for IDs alone and from 1,784 to
1,776 for ranking. Consumer sampling was not run.
