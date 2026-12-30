# CSV cells

**Current cells:** [plan 439](439-csv-cells-in-place.md) reads numbers and booleans without looking
for the end of the cell first, and searches texts by blocks of sixteen bytes.

`pkg.csv.decode` reads the input twice: it validates every selected cell, then
allocates once and writes the columns. Each pass searched the end of a cell
byte by byte, and both passes converted every number.

* The end of a cell is searched 8 bytes at a time in the first 32 bytes, then
  with the vector search as before.
* A float is converted once, when it is written. The grammar alone decides its
  validity: overflow rounds to infinity and is allowed. The conversion is the
  one for JSON, which does not depend on the rounding mode of the caller.
* An integer is read in `u64` instead of checked `u128` steps. A group of fewer
  than 8 digits is widened with zeros, because the length differs from cell to
  cell. The same change made `str.parse_i64` slower for lengths that repeat, so
  that function keeps its loop.
* The two header tables use 16-bit entries (6 KiB), and the cells and hashes of
  the header are initialized for present columns only. Every call cleared
  56 KiB for these before.

| Boundary | Owner |
| --- | --- |
| Integer and float grammar, ranges, bits of the result | `numeric_cells_match_the_scalar_grammar_and_ranges`: the former scalar functions and the standard parser, all texts up to 6 characters of the grammar, and all limits |
| End of a cell | `quote_search_matches_scalar_offsets`, `unquoted_search_matches_first_special_byte` |
| Header identity, limits, one allocation, validated cells | existing `csv` unit owners |
| Source behavior | `pkg_csv` driver suite |

## Decision

Keep. Apple M1, release runtime, 4 columns, smallest of 30 runs, including the
arena.

| Cells | 4,000 rows before | After | 1 row before | After |
| --- | ---: | ---: | ---: | ---: |
| Integers up to 5 digits | 597 µs | 419 µs | 1.72 µs | 1.00 µs |
| Integers up to 14 digits | 1,196 µs | 485 µs | 1.85 µs | 1.28 µs |
| Decimals with 3 places | 959 µs | 558 µs | 1.94 µs | 1.27 µs |
| Text of 13 to 18 bytes | 631 µs | 403 µs | 2.00 µs | 1.20 µs |
| Quoted text | 360 µs | 255 µs | 1.85 µs | 1.16 µs |
| Quoted text with doubled quotes | 1,030 µs | 872 µs | 2.01 µs | 1.31 µs |
