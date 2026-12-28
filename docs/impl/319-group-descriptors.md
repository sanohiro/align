# Fused string group descriptors

[Plan 13 §8.3](13-string-array-allocation-short-input-audit.md#83-shipped-2026-07-16--write-single-str-group-and-dictionary-results-directly)
leaves two per-call copies in the fused array-of-records aggregate.
[DuckDB](https://github.com/duckdb/duckdb/blob/v1.4.0/src/common/row_operations/row_aggregate.cpp#L12-L26)
iterates aggregate descriptors directly from the row layout. Try borrowing
the stack table already supplied by LLVM. Keep row-major staging.

## Implementation closure

| Boundary | Invariant and owner |
| --- | --- |
| Inputs | Keep A33 and each C-layout offset, operation and output pointer. Reuse the existing shared descriptor slice. Validate lengths and null cases as before, including empty, zero descriptors and rejected capacity. Runtime `group_multi_str`. |
| Fold | Keep one key lookup per row and the first raw view for each distinct byte string. For every descriptor, read the selected unaligned i64 or contribute one without using the count offset. Preserve offset conversion, first-value seeds, wrapping sums, signed extrema, repeated fields, output order and aliases. Runtime `group_multi_str_fuses_aggregates_in_one_pass` and the descriptor boundary test. |
| Results | Keep all representatives and accumulators private until the entire scan succeeds. On insufficient capacity write nothing. At scatter retain the same null-column check and preceding key and column writes. The caller owns every output and represented bytes remain borrowed. All scratch drops on success or early exit. No change to moves, cleanup, control joins, generics, modes, caches or ABI. Driver `soa::group_by_agg_multi_type_checks` and its rejection controls. |
| Cost | Compare [A3](../../bench/group_by_reuse/kernel.align), a single descriptor and wider repeated aggregates. Check each key view and result column independently before timing. Include tiny and high-cardinality inputs. |

## Isolated comparison

Compare extracts of A33 from `79097baa` and this change in the same
executable on Apple M1 with Rust 1.100.1 and `rustc -O`. Use the
[reuse generator](../../bench/group_by_reuse/src/main.rs) with output
space for all rows. Cycle through sum(a), sum(b), max(c), min(d) and
count. Width four gives A3. Check every output against a first-seen
ordinal oracle, then time only the call, including private allocation
and teardown. Rotate a third variant that extends the accumulator on
insertion but loads a value before matching the operation on hits.
After two warmups, take the median of 51 paired thread CPU ratios in
each of three runs. The table gives the median change across runs.

| Rows | Possible keys | 1 column | 4 columns | 16 columns | 64 columns |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 1 | −26.5% | −32.0% | −34.2% | −34.3% |
| 8 | 4 | −14.0% | −14.6% | −20.2% | −28.8% |
| 256 | 32 | −2.7% | −4.2% | −9.9% | −18.1% |
| 8,192 | 100 | −3.6% | −3.0% | −8.0% | −14.8% |
| 8,192 | 8,192 | −0.4% | −1.3% | −9.9% | −17.6% |

The one-column high-cardinality case ranged from −0.5% to +0.4%.
At eight rows, A3 varied from −15.2% to −0.6%. A direct descriptor
loop retaining individual pushes regressed wide groups. Extending
from the exact-size iterator seeds a whole row at a time. The two
removed vectors requested 16 bytes per descriptor on this machine.
Caller output, code generation and whole-program cost are outside
these measurements.

## Linked comparison

Compile the same A3 kernel once. Link it separately against both static
release runtimes (Rust 1.96.1, Apple M1). Include all five output
allocations and drops. An untimed copy checks the returned count, first
key views, descriptor layout and values before cleanup. Native A33
controls also exercise short capacity and preallocated outputs. All 25
fixtures agreed. After two warmups alternate execution order within each
pair. Take the median paired thread CPU change, then the median of three
runs with 32 pairs each, or eight pairs for a million rows.

| Rows | Distinct keys | A3 time change | Range of run medians |
| ---: | ---: | ---: | ---: |
| 1 | 1 | −18.7% | −19.0% to −17.1% |
| 8 | 4 | −10.7% | −11.4% to −10.1% |
| 256 | 32 | −4.1% | −4.6% to −3.8% |
| 8,192 | 100 | −3.1% | −3.1% to −2.9% |
| 8,192 | 5,169 | −2.1% | −3.1% to −1.9% |
| 1,000,000 | 100 | −2.3% | −5.5% to −2.0% |
| 1,000,000 | 10,000 | −2.8% | −3.1% to +0.9% |
| 1,000,000 | 632,390 | −6.1% | −7.5% to −5.9% |

The 64-column native case at 8,192 rows improved by 15.4% and 17.5%
for 100 and 5,169 keys respectively. A single native column with 5,169
keys varied from −3.7% to +1.1%. Keep the descriptor walk and bulk
initialization. No gain is assumed for every input distribution.
