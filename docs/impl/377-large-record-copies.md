# Block copies for large records

**Current clears:** [plan 444](444-large-clears.md) writes the zeros of a large record as a block too.

**Current rule:** [plan 495](495-records-copied-as-a-whole.md) also takes small records with many fields, and emits `memcpy` into fresh memory.

Lowering moves a record with one aggregate load and one aggregate store.
LLVM splits such a pair into its scalars, and its block-copy pass runs too
late to see it. The cost follows the number of scalars and is worst for long
inline arrays: a function that only returns its argument, an `i64` and 2,048
bytes, took 9 s to compile and 96 KB of code.
Records that hold several fixed columns and return by value have this shape.

After the return and parameter transport has settled
([Plan 71](71-aggregate-layout-transport-drop-state-plan.md)), replace such a
pair with a block copy at the store. Take it only when:

* the value is an aggregate of more than 64 bytes with a fixed size;
* the store is the only use of the load, and neither is volatile or atomic;
* both are in the same block;
* nothing between them writes memory or may fail to return. Lifetime markers
  of another local slot do not count as writes.

[Plan 378](378-large-result-exits.md) relaxes the last two for private slots,
including one lifetime end, and looks through cleanup pairs.
[Plan 403](403-aggregate-copy-memory-proof.md) replaces both rules by LLVM's own
memory analysis, and takes a load with several stores and with extractions of
small fields.

Emit `memcpy` when the source or the destination is a whole local slot of the
copied type, because the other side is then the same slot or a disjoint one.
Otherwise emit `memmove`: a load and store pair may overlap.

## Closure matrix

| Boundary | Rule and owner |
| --- | --- |
| Value semantics | The copy reads the source at the store. Any write to the source between, any call that may write it, and any restart of the source slot refuses. Owners `large_aggregate_copies_become_block_copies_only_when_the_source_is_unchanged` and `struct_by_value::long_records_keep_value_semantics`, on both sides of the size limit. |
| Result transport | Transport keeps the [Plan 67](67-caller-result-placement-plan.md) proof and the separate result storage. This rule may then copy that storage to a destination as a block, and LLVM may forward it under its own alias proof. Owner `target_mismatch_and_nonlocal_materialization_do_not_guess`. |
| Ownership and control | No change to MIR, moves, nulling, Drop, evaluation order, layout or ABI. |
| Refusal | An unmatched pair keeps its load and store. |

## Decision

Keep it. Apple M1, macOS arm64, LLVM 22, baseline CPU, release profile,
runtime LTO off. The baseline is this branch before the change. Compile
times are medians of three runs of the whole command.

| Object | Compile before | after | Text before | after |
| --- | ---: | ---: | ---: | ---: |
| return a 2,056-byte argument, 2,049 scalars | 8.95 s | 0.08 s | 96,480 | 112 |
| return an 8,200-byte argument, 1,025 scalars | 3.19 s | 0.04 s | 37,064 | 120 |
| four 72-word columns filled, returned, read | 0.36 s | 0.06 s | 2,560 | 696 |
| align-media `vace` | | | 160,040 | 155,664 |
| align-llm `safetensors` | | | 96,532 | 92,156 |

A recursive helper that takes and returns a record by value and changes one
word, nanoseconds per call, median of 14 alternating processes with equal
results:

| Record | Before | After | Change |
| --- | ---: | ---: | ---: |
| 72 bytes | 5.21 | 5.19 | 0% |
| 128 bytes | 6.50 | 5.75 | −12% |
| 192 bytes | 10.00 | 6.89 | −31% |
| 264 bytes | 17.41 | 10.05 | −42% |
| 512 bytes | 39.39 | 16.28 | −59% |
| 1,152 bytes | 101.98 | 34.04 | −67% |

Limits of 0, 33, 65 and 129 bytes gave the two consumer objects within 260
bytes of each other. The limit leaves short records to register promotion.

Other targets were not measured.
