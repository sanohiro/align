# Batch literal delimiter scans and string appends

[Plan 483](483-short-texts-in-the-program.md) took the batched appends out again, the triple too: with the length in registers
separate calls are faster. What follows about pairs is history.

## Implementation closure

This batch refines ordinary checked operations without changing source
spelling or public types. Use existing loop and byte access checks for scans
and the established Plan61, Plan70 and Plan293 append strategy.
Plans 298–300 share the same compiler and runtime source identity, ownership
checks and paired release qualification. The combined diff can exceed 1,000
lines because each operation needs positive and rejection controls and ABI
owners. One integrated candidate avoids testing mismatched archives or
splitting an ABI producer from its consumer. Each optimization can be
measured independently.

| Boundary | Rule and regression owner |
| --- | --- |
| Selection | Recognize literal one-byte ASCII searches on one str local. Each immutable intermediate has one comparison and its conditional assignment only. Admit forward min with length fallback and initial length, or reverse max with -1 fallback and initial -1. Require contiguous effect-free statements and an independent accumulator. Reject other uses, mismatches, effects and malformed shapes. MIR text batching tests and generated text driver. |
| Execution | Emit one ordinary byte loop over the same borrowed view with a compile-time membership table. Check the index before each read, including the backward decrement. Preserve empty and miss values, start/end hits, embedded NUL, duplicates, UTF-8 offsets and terminal control flow. No retained input, heap scratch, speculation across control flow or change to caller evaluation. Cross-check positions and substring results against an independent oracle. |
| Pair | Preserve str/int/str preference. Two writes through the same resolved builder can share an append. Accept only original movable operand materialization, preserve source locations and reject intervening observations, stores, calls, branches or different receivers. Keep checks and effects of each piece for bounded encoders. Runtime builder tests, MIR fusion tests and generated text driver. |
| ABI | Internal BuilderWritePair, A77 void(ptr,ptr,i64,ptr,i64), builder and two byte views in source order. Same exclusive mutation and disjoint-from-builder input lifetime as the triple. Inputs may overlap one another. Borrow for the call. Null builder is inert. Apply existing slice normalization, checked capacity, allocator and sticky failure. IndirectStorage, conservative escapes 0/1/3, no release or parameter attributes. Validate the builder, borrowed text inputs and unit result before MIR publication and emission. The builder_text_writes_require_exact_operands_and_result owner mutates every operand and result for single, pair and triple writes. Key, printer, producers, facts, lowering, declaration golden, runtime export checks and Plan20 agree. |
| Integration | Operate after source validation. No change to public HIR, owners, moves, nulling, Drop, replacement, loop and branch joins, propagation, generic instantiation, per-unit interfaces or persisted schemas. Same lowering in both modes. Fresh compiler and runtime identities invalidate old artifacts. Use imported examples, mutation controls and paired native results. |
