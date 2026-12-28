# Returning a sorted builder result directly

[MLIR's bottom-up traversal](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/mlir/lib/Dialect/Bufferization/Transforms/OneShotAnalysis.cpp#L992-L1025)
traces yielded values back within a region. Apply the existing
[Plan 332](332-iteration-sort-reuse.md) named source proof at two
additional sites. In align-llm model_ir.name_index the sort is returned
directly after binding an unrelated key view.

## Implementation closure

| Path | Invariant and owner |
| --- | --- |
| Reach | Extend only to a final explicit return or the function body's implicit tail. Demand the exact result type and the same direct, unstaged scalar sort, comparator or key sort as the named initializer. Reuse the straight-line declaration order and whole-function use counts. Never treat arbitrary inner block values, branch or loop results, wrappers or early exits as function tails. Keep previous named-initializer rules. Check buffer_donate named_sort_reuse, named_sort_exclusions and the MIR current_plan_sort_terminals_use_the_shared_donation_selector. |
| Storage | New return sites require a checked zero initial capacity for a fresh non-arena builder. Permit only its existing nonescaping operations before the unique build. No mutable frozen source, writes, second references, aliasing views, captures of the source, parameters, reassignment or arena donation. Preserve positive and dynamic reserve copies on direct returns. Test with otherwise eligible sources. Empty retains no payload. Ordinary heap growth from zero retains four slots for 1–4 elements and less than twice the length above four. Compare retained bytes as well as peak. |
| Transfer | Keep the owner armed until unrelated captures finish. Keep the existing single move and nulling before sorting, original length, stable ordering, scratch cleanup and return cleanup bit. No destructive action on an early exit before donation. Existing propagation, branch, loop, match, else and map_err paths keep their own owners. Exercise explicit and tail return, early exit, empty input, ties, caller replacement and disabled donation via named_sort_execution and the local native probe. |
| Boundaries | No new lowering or cleanup strategy. No change to validation, malformed input handling, generic specialization, interface data, ABI, Drop, cache, cross-unit assumptions or whole-program selection. Recompute from each checked body. Preserve the shared decision and rejection reasons. |
| Comparison | Compare exact positions and unchanged inputs, allocations, live bytes through return and release, function object text and timings including final free. Use one runtime. Check pre-reserved sparse controls separately. |

## Local decision

Keep the zero-start rule. Two native links per arm on macOS arm64
checked 2,826 cases each against bytewise stable positions, input
integrity and final free. Use one release runtime and the same C bridge
for both compilers. The observer counts resizes at the new requested
size and tracks peak live requests by replacing the old allocation.

Each of the two return forms saved one allocation, one free and eight
requested bytes per surviving i64 in all 280 nonempty cases. Their
Mach-O object text dropped from 2,900 to 2,788 bytes apiece. The 324
dynamic-reserve cases kept the same allocation trace totals, including
empty and sparse outputs.

| Valid positions in file order | Peak bytes before → after | Returned bytes before → after |
| ---: | ---: | ---: |
| 33 | 2,096 → 1,832 | 264 → 512 |
| 4,096 | 229,376 → 196,608 | 32,768 → 32,768 |
| 8,193 | 524,336 → 458,792 | 65,544 → 131,072 |

Retained capacity rose in 219 of 324 cases per direct form. There is
no new shrink step. Across 16 alternating pairs of thread CPU batches
including free, explicit return took 8.15% less time for eight file-order
positions and 3.2% less for 33. For 4,096 positions changes ranged from
2.8% faster shuffled to 1.1% slower ordered. The main gains are avoiding
the copy and lowering peak demand. These are isolated index builds.
