# Sequential integer chunk sums

[LLVM loop flattening](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Transforms/Scalar/LoopFlatten.cpp#L825-L890)
checks whether iteration spaces can be combined. Align knows more
before lowering. A final short chunk still covers exactly the
remaining suffix. The sum of zero-seeded wrapping sums is a single
sum in the same integer type. This applies to the sequential
`fresh_sum` in `bench/decode_storage/kernels.align`.
[Plan 327](327-parallel-chunk-sums.md) separately preserves parallel
worker ranges.

## Implementation closure matrix

| Boundary | Invariant and owner |
| --- | --- |
| Proof | Inspect checked HIR bodies in this unit before building MIR. Accept exactly a single by-value integer slice parameter, no captures, one direct unstaged sum of that parameter and matching integer return. Reject transported inline bodies, missing definitions, extra statements, conversions, traps, effects, projections and floats. Require a direct chunks source, one matching map without captures and the same-width builtin sum. Check signed and unsigned cases and rejection controls in `sequential_chunk_sum`. |
| Order and control | Reuse virtual chunk setup. Evaluate the source then width exactly once, including empty inputs, branch joins and early exits. A positive width visits every element of the original view exactly once. Otherwise use zero iterations. Never multiply a chunk index, round up the extent or read an empty base. Exercise tails, invalid and extreme widths and order in `virtual_sequential_consumer_matrix`. Keep `virtual_chunks_binary_tail_matrix` for trapping bodies. |
| Ownership and reporting | Preserve the original temporary release, slot and arena provenance, no intermediate array and no changes to construction, moves, replacement, returns, Drop or errors. Continue to record the virtual pipeline decision. Report the absence of allocated chunk headers for both scalar and subview loops. Pin the shared explanation in Plan 09 and `current_plan_renderer_table_is_exhaustive_and_exact`. No IR, interface, ABI, generic or cache format change. Use the normal validated unit definition set before codegen partitioning. Test owned temporaries, per-unit and whole builds in the sequential matrix and `current_plan_chunks_rows_follow_the_consumed_representation`. |
| Cost | Compare baseline CPU release exports against one runtime and an independent unsigned fold. Measure short, long and nonpositive widths with direct and biased controls and compare object text. |

## Local comparison

On macOS arm64, compile both arms with the baseline CPU release
profile and no runtime LTO. Link both to one release runtime. Compare
the i64 and u32 implementations with unsigned folds over 34 lengths
and 20 widths each, including null empty slices, wrapping extrema,
negative widths, zero and i64::MAX. The control that adds one per
chunk passed the same 680 cases. Both it and the plain slice sum
produced byte-identical control objects across builds.

Median thread CPU ratios (before / after) over twelve alternating
pairs for synthetic i64 slices are below. The 1,048,577-element
kernel took 108–110 µs for each tested positive width after the
change, within 1% of the corresponding plain slice sum.

| Length | Width 1 | 3 | 8 | 64 | 1,024 | i64::MAX |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 41 | 12.96 | 8.83 | 2.67 | 1.25 | 1.25 | 1.25 |
| 1,048,577 | 11.59 | 7.21 | 1.98 | 1.00 | 1.00 | 1.00 |

Chunked kernel text fell from 256 to 160 bytes for i64 and from
348 to 256 bytes for u32. No parallel scheduling change.
