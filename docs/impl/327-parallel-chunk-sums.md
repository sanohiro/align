# Contiguous integer sums inside parallel ranges

`malformed_virtual_chunks_matrix_fails_before_llvm` and the proof by the shape of a loop are gone since [plan 487](487-kernels-are-functions.md): `chunk_sum::direct_sum`
reads the function before it becomes one.

The existing `bench/par_map/source_consumer.align` reduces a virtual
chunk source by summing each slice and then its results. As in
[LLVM loop flattening](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.0/llvm/lib/Transforms/Scalar/LoopFlatten.cpp#L8-L35),
the inner and outer loops visit a single contiguous interval. The
chunk boundaries here can include a short tail. Combine only the work
inside a range already assigned by [A39](20-runtime-abi-ledger.md).
No source construct or ABI changes.

## Implementation closure

| Boundary | Proof and owner |
| --- | --- |
| Admission | In `align_mir`, prove a single ByValue slice of primitive integers, no captures or stages, same integer input element and scalar result. Require the entire canonical five-block slice sum including typed zero seed, increasing unit index, length guard, exact load, plain wrapping addition, stores, returns and no other operation, cleanup or exceptional edge. Ignore locations. Reject all other shapes. Exercise typed mutation controls in `chunk_sum_proof`. |
| Semantics | Each element is visited once in order. The zero identity and associativity modulo the scalar width make every grouping bit-identical. Index never exceeds length, including at i64::MAX. Nothing inside the certified callback can trap, allocate, observe chunk length separately, write through a view or exit early. No floating reassociation. |
| Identity | Only after normal callable and source validation, bind the proof to virtual `ParMapReduce` kernel IDs for which the callback definition belongs to this emission scope. Ignore transported available-externally bodies and declaration-only peers, even when peer MIR happens to be visible in a thin partition. No body-dependent decision across a peer ABI cache key. Whole, same-unit and monomorphized definitions use identical proofs. Check scoped and negative IR in `chunk_sum_kernel`, including duplicate sites followed by a malformed reduction reusing the same callback. Keep `malformed_virtual_chunks_matrix_fails_before_llvm` for materialization. |
| Range | Preserve the Plan 32 §11 logical count, width evaluation, stride, work estimate, dispatch, partial storage and join. Null, empty and nonpositive widths schedule nothing. Empty ranges keep the zero identity. For nonempty [lo, hi), check the first and last starts lo × width and (hi − 1) × width and both byte offsets before any pointer. Retain unsigned overflow, signed range, element extent and allocation-size guards. Positive width and the caller count ensure first ≤ last < count. Length is (last − first) + min(width, count − last), bounded by count. Never multiply hi by width. Pass one such view to the original callback and advance to hi. Preserve general per-chunk lowering everywhere else. |
| Lifetime | Same borrowed contiguous base, valid through the synchronous join. No change to construction, move, nulling, replacement, Drop or return, capture evaluation, branch, loop, match, else, ?, map_err or early cleanup. No new IR field, serialization or external state. Run driver `par_map` including fresh bases, arena, generics, invalid widths, materialization and wrapping across worker ranges. Exercise actual signed and unsigned sums with tails crossing worker ranges and extreme widths. |
| Cost | Pair identical Align source and baseline CPU release objects against one runtime. Verify results independently. Compare short and long inputs, narrow and wide chunks, tail, zero, invalid and maximum widths. Inspect emitted kernel shape and object size. |

## Local comparison

On Apple Silicon, compile the same `source_consumer.align` with only
the export prefixes changed, using `--profile release --target-cpu
baseline`. Link both reduce objects and one release runtime. Verify
both against an independent unsigned fold for 48 size/width pairs
including negative, zero and i64::MAX widths. With 1,048,577 i64s,
two runs of 16 alternating pairs each gave these ratios of median
wall times (old / new).

| Width | Run 1 | Run 2 |
| --- | ---: | ---: |
| 1 | 8.39 | 8.49 |
| 3 | 3.69 | 3.89 |
| 8 | 2.08 | 2.12 |
| 64 | 1.00 | 1.00 |
| 1,024 | 1.01 | 1.00 |
| i64::MAX | 1.01 | 1.00 |

Each of the three narrow sizes also won all pairs at 1,025 and
65,537 elements. The reduce object's text fell from 428 to 400 bytes.
These figures cover the synthetic consumer, not model throughput.
