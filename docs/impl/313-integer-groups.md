# Integer group scratch and reduction

[DuckDB](https://github.com/duckdb/duckdb/blob/v1.4.0/src/execution/aggregate_hashtable.cpp#L426-L473)
resolves one group for a constant column. Align has already established
the range in its density check. [ClickHouse](https://github.com/ClickHouse/ClickHouse/blob/v24.8.1.2684-lts/src/Common/HashTable/FixedHashMap.h#L52-L73)
uses zero for empty cells where the mapped domain permits it. Compare
these ideas independently with a blockwise range scan against
[the existing distribution](../../bench/group_by/README.md).

| Boundary | Invariant and owner |
| --- | --- |
| Input | Keep normalization, empty result, null output, negative capacity and zero capacity checks. Never write a partial result. Exercise poisoned tails and insufficient capacities in `integer_group_scratch`. |
| Range | Keep widened span comparisons, early sparse escape, dense offsets and order. Check both i64 limits, gaps and early and late outliers in `integer_group_scratch` and `group_sum_dense_and_sparse_paths_agree`. |
| Fold | One-key inputs seed from row zero. Read each remaining value once in order, preserve wrapping sum and signed extremes. Only count can use zero for absence. Counts lie in 1..=n. Check all four terminals against an ordered oracle in `integer_group_scratch` and `group_min_max_count_aggregate_by_key`. |
| Storage | Scratch stays private to the call. Release it on success and all failures. Keep caller output capacity and lifetimes, native signatures, independent output columns, generated code, checked types, ownership, Drop, interface and cache rules unchanged. Run driver `soa` in addition to native owners. |

## Local comparison

The first four rows keep individual span checks. Checking the remaining
range once per 64 rows lets LLVM accumulate minima and maxima independently
of the sparse bailout. Checking only at batch ends cost about 10% for
16 rows with a distant second key. In separate trials a count of nonzero
slots after accumulation beat maintaining a distinct-key counter per row
on the million-row, 100-key case. Keep the extra sequential pass. A
nonempty count uses one accumulator and no occupancy array on the dense
path. An insufficient positive output capacity can now require finishing
that pass. A single group needs neither scratch array for any terminal.
These savings exclude caller-owned columns.

Apple M1, Rust 1.96.1, release runtime against `08094e85`. Alternate
native calls to both dynamic libraries on the same columns. Check both
output prefixes. Take median thread CPU time over three runs of seven
pairs per case after warmup. Generate one million keys with a wrapping
u64 LCG starting at 43, multiplier 6364136223846793005 and increment 1.
Use `((state >> 16) % range) - 50` in signed arithmetic and the full
state as signed value. Ranges are possible key counts.

| Operation | Before (ms) | After (ms) |
| --- | ---: | ---: |
| Count, one key | 2.990 | 0.392 |
| Sum, one key | 2.844 | 0.560 |
| Count, range 100 | 1.275 | 0.895 |
| Sum, range 100 | 1.457 | 1.108 |
| Count, range 10,000 | 1.392 | 0.914 |
| Count, range 1,000,000 | 8.542 | 5.885 |
| Count, range 2 with second key replaced by i64 minimum | 1.983 | 1.986 |
| Count, range 2 with last key replaced by i64 maximum | 2.904 | 2.509 |
| Count, constant except for last key at maximum dense offset | 3.336 | 3.337 |

The early outlier took 72.8 vs 73.0 ns for 16 rows. Linking all four
operations against each static archive with dead stripping added 2,160
bytes to Mach-O `__text` in this build.
