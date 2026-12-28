# Direct local index arrays

Proposed only. The tests below are acceptance criteria. No new lowering
or performance result is claimed. See the [restart instructions](optimization-loop-handoff.md).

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
| Storage | Read only the input length using the ordinary non-consuming load. Preserve checked stride and allocation failures before iteration. Use the counted factory's HeapAllocBuf and PtrStore proof, including zero length and final index. One i64-aligned payload, no header or stronger alignment. No user code, allocation, failure or early exit from allocation through initialization and binding. No inspection of the partial array. |
| Lifetime | Leave the builder's entry drop bit false. No builder instance to transfer or null. Publish a fully initialized MakeDynArray through the existing local binding and individual drop flag. No change to the input owner. Preserve all following moves, replacement, nulling, return, propagation, sort donation, branches, loop joins and early exit cleanup. Include this fill in `m12_array_builder::counted_builder_whole_units_and_cache`. Extend `buffer_donate` named-sort owners with this ascending fill followed by named sort. Verify single cleanup flag transfer and compare donation enabled and disabled, repeated construction, an early exit and visible final index. |
| Scope | Same lowering after generic specialization and materialization, no new public, IR, ABI, interface, validation or cache records. Verify original factory controls, full MIR tests and unaffected guards. Compare generated release objects for an isolated local fill and real sampling with a fixed runtime. Check complete order, ties, NaNs, masks, empty and large inputs, payload and header allocation counts, and text size. |
