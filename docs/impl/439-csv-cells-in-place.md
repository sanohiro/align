# Read the cells of a CSV document in place

After [plan 386](386-csv-cells.md) a cell of `pkg.csv.decode` took 25 to 47 ns in its two passes
together, a JSON integer 5. Each pass

- searched the end of a cell, which for a number is where its digits end, and then read the same
  bytes again: digit by digit for a float, and once in each pass for an integer;
- found the type, the width and the place in the output of each cell again, in one function with
  the header and the other pass, whose values were in memory;
- kept the place in the text in memory.

The search of a text for its end looked at words of eight bytes, which the compiler moved to vector
registers and back for each word. The length of a text with doubled quotes was counted by another
search in each pass. And each call cleared 14 KiB of tables for up to 1,024 columns.

## Rule

| Boundary | Rule |
| --- | --- |
| Accepted text, values, statuses and their order, views and copies, one allocation, two passes | Unchanged. |
| A number or a boolean without quotes | Read from its start. Where it ends, a comma, a line break or the end of the text must be. Anything else is looked at as a cell, as before: leading zeros, a quoted number, one next to the end of the text, and what is refused. |
| The first pass over an integer | Its digits are only counted while they are fewer than the largest value of its width has. Else it is read. |
| The first pass over a float | Sixteen bytes are looked at together. The point is the first byte which is no digit, and the number ends at the second one. An exponent is looked at as a cell. |
| The second pass over a number | `integer` and `read` of the JSON decoder. `json_number` rounds as it does for a cell. |
| The place of the next cell | It waits for the end of this one. No branch is taken on a length which has no pattern: the signs, the point, the two values of a boolean, and the word or the block of a pair. |
| The end of a text | One block of sixteen bytes, then up to four pairs of them, then `memchr`. The quote behind a quoted text is found by words in the first block. |
| A quoted text | The search of its end counts the doubled quotes. Its length needs no second search. It is copied by blocks while there is room behind it, and a long part without a quote as a whole. |
| Tables of a header | As large as its columns. Only that part of them is written. |
| Other architectures | x86-64 has the block look with SSE2, any other one by bytes. Both were run against the same positions of each needle, x86-64 in an emulated container and not timed. |

`Parser` has a flag for the line ending instead of the private tag, so there is no third value to
refuse. The entry point checks the tag as before.

## Owner

`cells_read_in_place_match_the_scalar_grammar` is new. For every text of up to five characters of
the grammar, all limits and one other byte at each place of up to 26 digits, both readers give what
the scalar grammar and the standard library give, or nothing. Eight endings are behind each text,
of which five end a cell. Common spellings must be read in place.
`tables_of_every_type_match_the_scalar_readers` is new. It decodes 20,000 random tables of all
thirteen field types, with and without a header, reordered and extra columns, quotes and both line
endings, whose values are known. `headers_of_every_size_find_their_fields` and
`block_looks_find_the_first_needle` are new. The other owners of plan 386 hold the ends of cells,
doubled quotes with 0 to 40 bytes of room, statuses, probes and allocations.

Of 37 changes of single conditions, 36 are found by these tests. The last one showed a bound of the
copy which was not needed. It is gone.

## Decision

Keep. Apple M1, release runtime, best of five runs, the versions alternating.

| Cells, 2,000 rows | Before | After | Change |
| --- | ---: | ---: | ---: |
| Integers of up to 5 digits | 307.0 µs | 92.7 µs | -70 % |
| Integers of up to 14 digits | 237.8 µs | 112.8 µs | -53 % |
| Integers with signs | 291.7 µs | 114.9 µs | -61 % |
| Decimals with 3 places, `f64` | 287.1 µs | 145.3 µs | -49 % |
| The same, `f32` | 285.3 µs | 144.2 µs | -49 % |
| `f64` of 17 digits | 386.9 µs | 179.6 µs | -54 % |
| Texts of 13 to 18 bytes | 198.0 µs | 131.3 µs | -34 % |
| Texts of 20 to 45 bytes | 436.9 µs | 193.5 µs | -56 % |
| Texts of 160 bytes | 218.7 µs | 184.1 µs | -16 % |
| Quoted texts | 128.5 µs | 99.1 µs | -23 % |
| Quoted texts of 20 to 45 bytes | 204.5 µs | 155.0 µs | -24 % |
| Quoted texts with doubled quotes | 578.5 µs | 256.7 µs | -56 % |
| Quoted texts of 160 bytes with one of them | 317.3 µs | 182.2 µs | -43 % |
| Four types | 171.1 µs | 86.9 µs | -49 % |
| Booleans and bytes | 198.2 µs | 76.3 µs | -61 % |
| Two of four columns read | 202.7 µs | 112.3 µs | -45 % |
| Four types, CRLF | 175.5 µs | 87.2 µs | -50 % |
| Texts of 68 KB with doubled quotes, 4 rows | 103.1 µs | 78.1 µs | -24 % |
| Texts of 68 KB, 4 rows | 127.9 µs | 128.6 µs | +1 % |
| A document of one row | 369 ns | 169 ns | -54 % |
| A document of ten rows | 1215 ns | 602 ns | -50 % |

The JSON readers, which share `json_number`, are the same within 1.4 % in 35 cases.

## Not kept

| Trial | Result |
| --- | --- |
| The numbers read in place by a second visitor of each cell. | Integers -57 %, but quoted texts 27 % slower than before. With one visitor they are 2 % faster. |
| Both passes in the entry point. | 7 to 18 % slower than a function for each. |
| The point of a float found by the digits before it, and the end by those behind it. | Two loads of which one waits for the other: floats 13 to 27 % slower. |
| Both words of an integer looked at without a branch. | Integers of up to five digits 5 to 6 % slower, long ones 2 %. |
| The quote found by blocks instead of words. | Quoted texts 14 % slower. |
| `memchr` behind the first sixteen bytes. | Texts of 20 to 45 bytes 46 % slower. |
| Doubled quotes copied by blocks only. | A text of 68 KB took 5.5 times as long. |
