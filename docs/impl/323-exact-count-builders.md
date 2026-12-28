# Counted fills with explicit capacity

[Plan 287](287-counted-array-builders.md) already emits a direct scalar
fill for a zero-capacity factory. The tokenizer in align-llm at
`525be941` uses the same by-value parameter for constructor capacity
and loop limit. The long-piece path calls its fill helper four times
at n and five times at 3n. This is 19n pushes for the same pattern.
[Rust's trusted-length extension](https://github.com/rust-lang/rust/blob/1.85.0/library/alloc/src/vec/mod.rs#L3430-L3450)
reserves once and writes directly. Here the loop body cannot exit
early or invoke user code.

## Implementation closure

| Boundary | Invariant and owner |
| --- | --- |
| Admission | Require the entire Plan 287 checked factory. Accept one further constructor input, a bare i64 by-value parameter identical by local ID and type to the tested bound. Prove the bound first. Do not equate expressions, different slots or equal runtime values. Keep region, alias, borrow, boolean, capture, calls, extra work, early exits, branch and loop joins, fallible and malformed paths unchanged. Run all of `m12_array_builder`. Move the matching-parameter fallback to positive coverage in `counted_builder_precision_and_storage`. Give `reserved_loop_keeps_the_handle_in_ssa_and_the_call_off_the_fast_edge` independent capacity and limit parameters so the Plan 256 owner still exercises runtime growth. |
| Count | For explicit parameter capacity, read that parameter at the constructor and pass it unchanged to the checked `HeapAllocBuf`. Unsigned comparison against the signed byte bound rejects negatives and overflowing products before allocation. Literal zero capacity still clamps a negative loop limit to zero. For zero count the allocator returns null. Preserve the size failure and allocation refusal diagnostics. Check raw IR and run zero, negative and oversize constructors in `counted_builder_explicit_capacity`. |
| Storage | One positive allocation at the original target stride. Use the same count for allocation, header test and result length. Keep one store for each index below the bound, then increment. No publication of uninitialized memory, extra Drop, move, replacement or new cleanup. Keep the original return bit and caller ownership. `counted_builder_returns_owned_storage` and `counted_builder_whole_units_and_cache` check whole, per-unit and cached concrete bodies. No new IR variant, ABI or interface identity. |
| Cost | Compare equal-capacity factories compiled from identical sources. Verify contents and destruction, short tails, large inputs and generated object sizes. Existing zero-capacity and unmatched factories serve as controls. |

## Linked fill

Export the unmodified `filled_i64` body from `tokenizer_qwen2.align`
before and after the change. Use release, cache off, baseline CPU and
the same release runtime on Apple M1. Link the two objects into one C
caller with a small LLVM bridge to expose the cleanup bit. Check every
element for sizes 0 through 4,097 and six values including the signed
extrema at each measured size. Both versions returned the same digest.
Each rejected −1, i64 minimum, the first overflowing byte product and
i64 maximum with the allocation size diagnostic in a child process.

Measure median thread CPU after a warm batch, alternating order over
twelve pairs. Include checking ownership, alignment, length and endpoints
and freeing the result. Repeat 200,000 times up to 16 elements and
floor(8,000,000 / n) times otherwise.

| Elements | Original ns | Direct ns |
| ---: | ---: | ---: |
| 0 | 6.83 | 6.15 |
| 1 | 18.09 | 15.70 |
| 7 | 35.79 | 22.60 |
| 16 | 53.03 | 19.58 |
| 256 | 589.87 | 49.69 |
| 1,025 | 2,288 | 151 |
| 65,536 | 148,298 | 5,630 |
| 131,072 | 325,499 | 17,016 |

Both paths reserve the same payload. The direct loop removes the
push checks and exposes four two-lane i64 stores per vector iteration
on this host. Mach-O kernel text went from 160 to 140 bytes. The
implicit-zero and separate-parameter capacity controls gave identical
objects across the change. These timings cover one fill. Tokenization was outside the measurement.
