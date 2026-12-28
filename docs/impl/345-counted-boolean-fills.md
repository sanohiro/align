# Direct boolean array fills

The prompt score verifier in align-llm fills an array with `false` for
each set of tasks. [Plan 287](287-counted-array-builders.md) left
boolean fills on the builder path because payload bytes must be
canonical. Use the existing [Plan 70](70-runtime-boundary-effects-plan.md)
zero extension at array stores, like
[rustc's conversion to memory form](https://github.com/rust-lang/rust/blob/1.96.0/compiler/rustc_codegen_llvm/src/builder.rs#L547-L552).

LLVM 22 [requires matching stores for non-byte loads](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/docs/LangRef.rst#load-instruction).
A byte store followed by an i1 load is invalid. A slice can alias
fixed storage, a column or a dynamic array. All three must agree.
Use the byte storage contract of [the backend](05-backend-llvm.md)
for addressable boolean elements. Keep standalone scalar values,
stack slots, struct scalar fields and call parameters as i1.

## Implementation closure

| Boundary | Invariant and owner |
| --- | --- |
| Recognition | Require the full counted fill proof and a checked boolean literal or by-value boolean parameter. Preserve the constructor and bound checks. Reject boolean copies from arrays and slices and all predicates, calls, casts, additional work, exits, error propagation and joins as before. Extend `m12_array_builder` direct and fallback cases. |
| Element storage | Preserve MIR types, byte stride and alignment one. Share LLVM conversion of scalar i1 to i8 by zero extension and of i8 to i1 by truncation. Keep `PtrStore`, `SliceIndex` and scoped variants paired. Retain the semantic type for TBAA and the original metadata on the actual memory instructions. Check load, truncation and store dependencies and metadata in `m12_array_builder` and `map_into`. Preserve aggregate and zero-sized element handling. |
| Fixed storage | Lower boolean arrays consistently to [N x i8] in function, record, capture, local and global layouts, including zero length. Keep whole copies, clone reconstruction, field views, region builder snapshots and per-unit transport in this type. Convert `StoreIndex`, `Index` and constant arrays. Test mutable fixed and slice aliases, pooled constants and record fields via `m12_array_builder` and `builder_copy_reads`. Run `fixed_array_fields`, `sema_and_codegen_struct_layout_agree` and `bool_and_tag_storage_forms_are_pinned`. Preserve scalar call ABI, C layout exclusions and existing compiler cache invalidation. |
| Builders and borrows | Retain canonical scalar pushes and convert builder copy reads after a byte load at alignment one. Pin the dependency in `builder_copy_read_native_layout` and exercise JSON in `bool_fast_push_keeps_canonical_bytes_for_json`. A checked indexed Copy bool never supplies a borrowed element pointer to a scalar call. Reject a forged direct bool element place during preflight. Keep projected scalar fields in their original form. |
| Columns | Pair `StoreColumn` with `IndexColumn`, row gather and projected slices. Include generated column batch scalar append, row and nullable payloads. Preserve column offsets, presence bits, scalar field types and view lifetimes. Check projected slice and row reads in `soa` and byte loads and stores in `column_batch_mir_contract_fails_closed_before_llvm`. Packed codec bits and raw storage remain independent. |
| Parallel | Convert worker inputs before invoking a function or testing a predicate. Write bytes after mapping on both regular and filtered outputs. Keep captures, counters, reductions and masks in their original types. Add `par_map` boolean input and output controls, including filtered scatter. |
| Lifetime | Apply the Plan 287 initialization and cleanup proof unchanged. The count uses checked allocation at byte stride, including explicit-capacity failure and default negative limits. No reads before initialization, source nulling, additional Drop, ownership transfer, interface changes or special treatment of generic bodies. Existing malformed-input validation still applies. Extend `counted_builder_whole_units_and_cache` for empty results, both values and replacement. |
| Measurement | Compare baseline arm64 release objects and all output bytes with one runtime. Check length, nullness, cleanup, negative limits, tiny task counts and tails. Time alternating calls and retain a computed predicate as the ordinary builder control. |

## Local results

Compile the verifier's `false` fill, a `true` variant and a computed
predicate for baseline arm64 macOS release without runtime LTO. Link
both versions with one runtime. Each function passed 271 cases per
version, including direct inspection of every byte. The predicate
object was unchanged. The two constant fills lost six builder calls
and became byte fills. Their combined text fell from 308 to 164 bytes.

In 12 alternating pairs, median thread CPU for 64 flags fell from
214 to 18 ns for false and 224 to 18 ns for true. A single false flag
fell from 22 to 17 ns. The predicate stayed near 225 ns at 64.
The timed calls include length, ownership and endpoint checks and
release. They exclude prompt evaluation.
