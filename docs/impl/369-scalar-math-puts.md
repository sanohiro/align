# Counted buffer stores with scalar math

[Rust's exact-length extension](https://github.com/rust-lang/rust/blob/1.85.0/library/alloc/src/vec/mod.rs#L3430-L3450)
separates the known output count from the calculation producing each
element. The same distinction applies to [Plan 305](305-buffer-put.md).
In align-media, VACE and Anima evaluate scalar powers in fixed trip
counts. Anima and UMT5 spell the reservation as count times width.

## Closure matrix

| Boundary | Invariant and owner |
| --- | --- |
| Construction | Only widen the capacity proof on a fresh fallible buffer. In addition to literals accept a bounded tree of positive i64 literal products using checked multiplication at each node. No folding at runtime or on overflow, no reassociation. Keep constructor, alignment, pages, failure order, cleanup and all length checks. Preserve the existing minimum and exact proven prefix. |
| Effects | Count a scalar MathOp only if every operand passes the existing bounded scalar check after HIR validation. No owner read, early exit, effect, user call or divergent branch. Preserve evaluation order, float bit patterns, math mode and indexed bounds checks. No change to loop exits, result propagation, joins, move, Drop, return, ABI or cache. |
| Checks | Extend `fallible_buffer` for plain and product capacities, scalar powers in lets and writes, nonconstant, overflow, under-reservation and disallowed operands. Check actual bytes and frees in whole and per-unit construction. Run the existing cache and math owners. No new serialized metadata, IR or compiler layer. |
| Timing | Compare the original VACE, Anima and UMT5 loops with one runtime. Inspect optimized math and put calls, linked text and native bytes. Exclude device and model execution. |

## Decision

Keep both admission changes. On macOS arm64 (deployment target 27.2 on both arms), release objects built
from the original align-media loops and linked to one fixed runtime
matched the C oracle for 2,537 cases per compiler, including all bytes,
capacity, length and cleanup flag. The two power sites retain llvm.pow.f64.
Each loop loses the repeated runtime put and gains one append_filled.

| CPU kernel | Before | After | Median paired change | Object text |
| --- | ---: | ---: | ---: | ---: |
| VACE timestep | 1,538 ns | 1,245 ns | −19.315% | 324 → 396 B |
| Anima sigma | 11,593 ns | 9,311 ns | −19.775% | 308 → 380 B |
| UMT5 mask | 1,632 ns | 467 ns | −71.368% | 284 → 332 B |

Each arm includes construction, writing, hashing the complete output and
release. All 32 alternating pairs favored the new compiler for each
kernel. A dead-stripped library exporting the three kernels with the same
static runtime grew from 203,388 to 203,800 bytes of text.
