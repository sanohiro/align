# Read an array of records in one pass

**Current keys:** [plan 438](438-json-rows-by-whole-keys.md) compares the text between two values
of a row as a whole.

`json.decode` into `array<Record>` or `soa<Record>` read the text four times. It checked the
UTF-8, walked the whole grammar to count the rows, recorded the places of `{ } [ ] :` with
SIMD, and then found the fields of each row through those places. The third and fourth pass
existed so that text which is not wanted need not be read, but the second pass had read it
already. In a profile the walk, with the strings and numbers it read, had about a quarter of
the samples, building the index 9 % and comparing keys through it another 8 %.

## Rule

| Boundary | Rule |
| --- | --- |
| Rows | After the UTF-8 check, one cursor reads the rows. Each token is checked once, where it is converted or skipped. The index and the walk which counted rows are gone, and with them the limit of 4 GiB on the text. |
| Keys | A row is compared with the exact spelling, quotes included, of the keys of the row before, one ordinal at a time. Only a key which differs is read as a string, matched by its decoded name and remembered. A declared field may appear once, whatever was remembered. |
| Unknown values | Directly in a row they are skipped with an explicit list of the open containers, so there is no limit of depth, as before. In a declared nested record the limit of 128 stays. |
| Accepted text | Exactly the text accepted before, with the same values. |
| Failure | Nothing is published. A syntax error in a later row is now found after the rows before it were converted, so what they own is released, as it always was for a wrong type. The arena keeps the escaped strings of those rows until it ends, as before for a wrong type. |
| `array<Record>` | The rows are written into the storage which the array will own. It grows by the share of the text already read, from two to eight times and only twice above 64 MiB, and the unused part is given back. |
| `soa<Record>` | The columns are staged on the heap by the same rule, because their final places depend on the number of rows, and then copied to one exact allocation in the arena. |
| Not changed | `json.scan` and `json.doc`. A single object and an object in a field followed in [plan 413](413-one-record-decoder.md). |

[Plan 187](187-indexed-json-array-grammar.md) checked the complete grammar before anything was
allocated, and the specification of owned record arrays repeated that order. A program could
not see it: the result of a malformed document is the same error, and nothing is published.
The specification now says that rows are allocated as they are read and released on either
kind of failure. The matrix of plan 187 for accepted and refused text stays the owner.

## Source

[simdjson On-Demand](https://github.com/simdjson/simdjson/blob/v3.12.3/doc/ondemand_design.md)
converts values while a cursor moves forward, and
[looks for the next key](https://github.com/simdjson/simdjson/blob/v3.12.3/include/simdjson/generic/ondemand/value_iterator-inl.h#L209)
where the previous search ended, which is cheap when the order is the expected one. It moves
over an index of all tokens built by SIMD, and does not check what it skips. Align must refuse
malformed text in skipped values too, so every token is read anyway and an index saves
nothing. [Mison](https://www.vldb.org/pvldb/vol10/p1118-li.pdf#page=7), the source of the
previous version, has the same precondition. The order of the keys is worth guessing in both,
and that part is kept.

## Owners

`json_record_array_grammar_tests` keeps the grammar matrix, the depth of 4,096 and the
failures with exact counts of allocations and releases. New is
`json_rows_do_not_depend_on_the_row_before`: 20 rows with keys which are equal, reordered,
escaped, prefixes of each other, repeated or broken, in every pair, give what each row gives
alone. The runtime JSON owners and all driver targets are unchanged.

A temporary test changed 400,000 documents by up to three random edits and decoded each into
a record with nine kinds of fields, a flat record and columns, with both versions. The
status, the number of rows and all values agreed in all 1,200,000 results, of which 196,520
were accepted.

## Decision

Keep. Apple M1, release build, best of the runs, the versions alternating.

| 1,000 rows | Before | After |
| --- | ---: | ---: |
| `array`, one string and two integers | 138 us | 62 us |
| `soa`, the same | 121 us | 57 us |
| `array`, two of six fields | 180 us | 98 us |
| `soa`, two of six fields | 174 us | 94 us |
| `array`, two fields beside nested unknown values | 211 us | 120 us |
| `array`, two floats and a string | 174 us | 103 us |
| Decode and encode three fields | 181 us | 107 us |

| Three fields | `array` before | after | `soa` before | after |
| --- | ---: | ---: | ---: | ---: |
| 0 rows | 62 ns | 25 ns | 53 ns | 38 ns |
| 1 row | 264 ns | 138 ns | 248 ns | 190 ns |
| 3 rows | 513 ns | 300 ns | 479 ns | 358 ns |
| 30 rows | 3,838 ns | 1,942 ns | 3,643 ns | 1,926 ns |
| 1,000,000 rows | 132 ms | 65 ms | 123 ms | 60 ms |

The largest resident set of the program with a million rows went from 474 to 388 MB.

| Variant | Result |
| --- | --- |
| `array` through a `Vec` which doubles, copied at the end | 3 to 8 % slower than writing into the final storage, 507 MB |
| `soa` in two passes, the first of which only counts the rows | 98 us instead of 57 us |
