# Read the cells of a CSV document in place

After [plan 386](386-csv-cells.md) a number of four columns took 30 to 48 ns in the two passes of
`pkg.csv.decode` together, a JSON integer 5. Each pass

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
| A number or a boolean | Read from its start. Where it ends, a comma, a line break or the end of the text must be. Where that fails and the cell starts with a quote, it is read from behind the quote, and the other quote must be where it ends. Anything else is looked at as a cell, as before: leading zeros which the second pass refuses, a float or a boolean next to the end of the text, an exponent in the first pass, and what is refused. |
| The first pass over an integer | Its digits are only counted while there are at most 4, 9 or 18 of them for a width of 2, 4 or 8 bytes, which are always in its range. Else it is read. One byte is always read. |
| The first pass over a float | Sixteen bytes are looked at together. The point is the first byte which is no digit, and the number ends at the second one. An exponent is looked at as a cell. |
| The second pass over a number | `integer` and `read` of the JSON decoder. `json_number` rounds as it does for a cell. |
| The place of the next cell | It waits for the end of this one. In the first pass no branch is taken on a sign, on the place of a point, on the two values of a boolean, or on the word or the block of a pair. One is taken on eight digits and more. The second pass reads numbers as JSON does, with a branch for a sign. |
| The end of a text | One block of sixteen bytes, then up to four pairs of them, then `memchr`. The quote behind a quoted text is found by words in the first block. |
| A quoted text | The search of its end counts the doubled quotes. Its length needs no second search. It is copied by blocks while there is room behind it, and a long part without a quote as a whole. |
| Tables of a header | As large as its columns. Only that part of them is written. |
| Other architectures | x86-64 has the block look with SSE2, any other one by bytes. The form by bytes is compared in the tests of every architecture. That of x86-64 was run in an emulated container and not timed. The byte classes of the JSON decoder are not shared: they look for quotes, backslashes and control bytes in 32 and more bytes. |

`Parser` has a flag for the line ending instead of the private tag, so there is no third value to
refuse. The entry point checks the tag as before.

## Owner

`cells_read_in_place_match_the_scalar_grammar` is new. For every text of up to five characters of
the grammar, all limits and one other byte at each place of up to 26 digits, both readers give what
the scalar grammar and the standard library give, or nothing. Eight endings are behind each text,
of which five end a cell, and the same number is looked at in quotes and with one quote. Common
spellings must be read in place.
`tables_of_every_type_match_the_scalar_readers` is new. It decodes 20,000 random tables of all
thirteen field types, with and without a header, reordered and extra columns, quotes and both line
endings, whose values are known. `headers_of_every_size_find_their_fields` and
`block_looks_find_the_first_needle` are new. The other owners of plan 386 hold the ends of cells,
doubled quotes with 0 to 40 bytes of room, statuses, probes and allocations.

Of 37 changes of single conditions, 36 are found by these tests. The last one showed a bound of the
copy which was not needed. It is gone.
The review of this plan added owners for the order of the limits and for
quoted header names, and ten more changes, all found.

## Decision

Keep. Apple M1, release runtime, best of five runs, the versions alternating.

| Cells, 2,000 rows | Before | After | Change |
| --- | ---: | ---: | ---: |
| Integers of up to 5 digits | 309.7 µs | 92.3 µs | -70 % |
| Integers of up to 14 digits | 237.9 µs | 113.3 µs | -52 % |
| Integers with signs | 294.9 µs | 114.5 µs | -61 % |
| Integers in quotes | 265.6 µs | 182.7 µs | -31 % |
| Decimals with 3 places, `f64` | 287.3 µs | 146.7 µs | -49 % |
| The same, `f32` | 285.5 µs | 145.0 µs | -49 % |
| The same, `f64` in quotes | 276.4 µs | 195.2 µs | -29 % |
| `f64` of 17 digits | 386.6 µs | 177.1 µs | -54 % |
| Texts of 13 to 18 bytes | 194.9 µs | 129.9 µs | -33 % |
| Texts of 20 to 45 bytes | 440.0 µs | 188.1 µs | -57 % |
| Texts of 160 bytes | 218.9 µs | 185.3 µs | -15 % |
| Quoted texts | 128.5 µs | 103.5 µs | -19 % |
| Quoted texts of 20 to 45 bytes | 204.6 µs | 153.9 µs | -25 % |
| Quoted texts of 160 bytes | 150.5 µs | 135.2 µs | -10 % |
| Quoted texts with doubled quotes | 577.0 µs | 252.8 µs | -56 % |
| Quoted texts of 160 bytes with one of them | 317.1 µs | 187.3 µs | -41 % |
| Four types | 170.6 µs | 87.7 µs | -49 % |
| Booleans and bytes | 197.4 µs | 77.6 µs | -61 % |
| Two of four columns read | 202.5 µs | 110.0 µs | -46 % |
| Four types, CRLF | 175.2 µs | 87.3 µs | -50 % |
| Texts of 68 KB with doubled quotes, 4 rows | 124.8 µs | 86.8 µs | -30 % |
| Texts of 68 KB, 4 rows | 127.9 µs | 128.6 µs | +1 % |
| A document of one row | 370 ns | 171 ns | -54 % |
| A document of ten rows | 1216 ns | 608 ns | -50 % |

The JSON readers, which share `json_number`, are the same within 1.4 % in 35 cases.

## Not kept

| Trial | Result |
| --- | --- |
| The numbers read in place by a second visitor of each cell. | Integers -57 %, but quoted texts 27 % slower than before. With one visitor they were 2 % faster at that point. |
| Both passes in the entry point. | 7 to 18 % slower than a function for each. |
| The point of a float found by the digits before it, and the end by those behind it. | Two loads of which one waits for the other: floats 13 to 27 % slower. |
| Both words of an integer looked at without a branch. | Integers of up to five digits 5 to 6 % slower, long ones 2 %. |
| The quote found by blocks instead of words. | Quoted texts 14 % slower. |
| A quoted number looked at as a cell, after both ways to read it had failed. | Quoted integers 15 % slower than before. |
| The quote before a number looked for first. | Quoted integers 40 % faster than now, but all others up to 5 % slower. |
| `memchr` behind the first sixteen bytes. | Texts of 20 to 45 bytes 46 % slower. |
| Doubled quotes copied by blocks only. | A text of 68 KB took 5.5 times as long. |
