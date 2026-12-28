# Repeated regex search over immutable text

A call to `find_at` inside an explicit loop can validate the same input on
every match. Keep the first check lazy. Save one byte of validation state
on the caller's stack per eligible search site, private to that invocation.
There is no lookup by address, handle or text length.

## Closure matrix

| Boundary | Decision | Owner |
| --- | --- | --- |
| Formation and stability | After checked HIR, accept only a direct `StrBorrow` of an immutable owned `string` binding, either an ordinary by-value parameter or a direct function-body let initialized outside all loops. The text bytes are immutable throughout the borrow under §12 of the draft. Exclude borrowed `str` even on immutable parameters. A read-only file mapping can observe writes to the underlying file. Reject mutable parameters, projections, inner bindings, temporary views and joined search expressions. | `std_regex::loop_search` generated IR and fallback controls |
| Control and ownership | Lift only the owned header load and its descriptor retype to the outer loop preheader. Emit a repeated search only for a unique dominating SSA view of an owned load, outside every cycle. Re-derive this from final MIR without trusting a flag or a caller-supplied scratch slot. Lower handle, text and start once in order, including any exits. Initialize the private byte to zero at function entry. Zero trips and skipped branches perform no validation. A conditional, match, else, propagation, map_err, nested loop or early return cannot escape the byte. Recursion has independent frames. The optimization leaves payload moves, copies, nulling, replacement and Drop unchanged. The output remains a Copy span. | `std_regex::loop_search_proof_rejects_changed_mir`, `loop_search_execution_and_later_invalid_start` |
| Native entry | Keep A21 checked. A140 `align_rt_regex_find_loop` takes the same arguments followed by a pointer to an exclusive byte initialized to zero, disjoint from input, handle and output. Only a successful UTF-8 check sets it to one. Reuse requires the same live immutable input. No pointer is retained. Preserve null, empty, negative and oversized length checks and zero the output as before. Invalid UTF-8 publishes no proof or match. Check offset bounds and character boundaries on every call and search the whole text, even when moving backwards. | `regex_tests::loop_search` and `std_regex` invalid offsets and anchors |
| Compilation | Derive from each local validated body after monomorphization, including imported bodies. No interface change. MIR and object identity distinguish the repeated call. Keep the checked entry for all unproved callers. Both declarations are indirect storage. | ABI declaration golden and `std_regex` whole-program and per-unit cases |

### Backing writes and safe search

Review found that a forged MIR view can retain the same descriptor while
a pointer store changes its backing bytes. Restrict reuse to repeat paths
containing only local scalar computation, descriptor reads and searches.
Reject pointer writes, calls with unknown effects, replacements and drops.
An emission test inserts an aliasing store and requires the checked call.

Independently, the flag must never authorize construction of a Rust
`str` from unchecked bytes. Search a byte slice with the same UTF-8
`regex-automata` meta engine and full input span used by `regex` 1.13.1.
Untrusted bytes must remain safe to search even with stale validation
state. Keep one compiled handle per pattern. Compare compilation limits,
Unicode boundaries, anchors, captures and replacement expansion with the
high-level API in the runtime owner. No engine state crosses the ABI.

This shares the generated-program comparison with plans 302 and 303.
One change keeps the shared scalar eligibility proof, compiler program
construction, generated caller tests and release comparison on the same
compiler and runtime pair. Separate integrations would repeat edits to the
same lowering and verification paths. This also applies if the combined
change exceeds 1,000 hand-written lines.

## Matched measurements for plans 301–303

Compare the same source with the release compiler and runtime before
(`251c9d13`) and after these changes on Apple M1 with baseline CPU selection.
Alternate old, new, new, old twice. The [original loop inputs](optimization-references.md#generated-loops)
and scalar oracle are unchanged. Each column reports the median of 60
batches of five calls in nanoseconds per element. Hand-fused controls and
direct branches stayed within 8% of their original times.

| Generated case | Before | After |
| --- | ---: | ---: |
| Choose square | 0.963 | 0.327 |
| Choose increment | 0.963 | 0.175 |
| Filter even, parallel square, sum | 0.841 | 0.108 |
| Increment, parallel square, sum | 0.309 | 0.105 |

Optimized LLVM drops the indirect call and both materializing calls.
The two sums now call `align_rt_par_map_reduce`, avoiding the 4 and 8 MiB
payloads calculated from the respective result counts. The choice body
grows from 108 to 312 bytes. Mach-O `__TEXT` for the eight-function probe
falls from 2,152 to 1,956 bytes. Median time to emit that object in ten
alternating warmed command runs was 48.13 and 48.36 ms.

For [repeated search](optimization-references.md#repeated-search-and-first-use),
each generated call compiles the pattern, clones the input into an owned
string, checks every span and returns the sum of start offsets. Check the
result against the arithmetic series. After a warmup run, take the median
of 28 batches of three calls per revision. The 64 KiB input took 9.350 ms
before and 0.395 ms after. At 4 KiB it took 92 and 37 microseconds. Short
cases varied across runs, so no short-input speedup is inferred. The scan
object's `__TEXT` grew from 512 to 520 bytes. These measurements describe
these kernels only.
