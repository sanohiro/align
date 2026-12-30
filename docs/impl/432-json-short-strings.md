# Find the end of a short JSON string without a branch on its length

**Current reader of longer strings:** [plan 441](441-json-text-in-one-pass.md) looks for the end of
one without an escape by itself, and writes the text of any other while it looks for the end.

Most strings of a JSON text are keys, names, words and numbers of an order: fewer than
sixteen bytes. The scan looked at the first eight bytes of each one at a time and then at a
block, so the processor had to guess where a string ends. A key of a record is as long as in
the record before and is guessed right. The length of a value has no pattern: an array of
words cost 15 to 17 ns a string where words of one length of four bytes cost 8. The rest of
the time went through memory. The place in the text was a field behind a pointer, and each
token waits for it: the end of one token was stored and loaded again before the next began.

## Rule

| Boundary | Rule |
| --- | --- |
| Text and failure | Unchanged. The grammar, the values, the views, the nodes of a document and what is refused are the same, and nothing is published before the whole text is read. |
| A string of at most a block | Where sixteen bytes follow the opening quote they are looked at as two words, and the first quote, backslash or control byte is counted, not branched on. A string which ends there ends here. No vector register is used: the count is wanted in a general one, where the next token waits for it. |
| Any other string | One which is longer, has an escape or begins in the last sixteen bytes of the text is read from its beginning by the scan of [plan 431](431-json-string-unescape.md), which is now out of line and starts with a block, not with single bytes. |
| The place in the text | The elements of an array of numbers, truth values or strings are read from a copy of the parser, whose place is written back at the end, also where the array is refused. |
| A document | `doc_nodes` writes the nodes in one loop instead of one call for each container. A container which has another open in it waits in its own node: its count and its width are there, and the node it is in is in place of the node after it, which is not known yet. There is no stack beside the nodes. |
| Depth | Unchanged. A value may lie in 128 containers, and an empty container is a value. |
| A number which is not converted | One which is skipped, or is a node of a document. `json_number_end` takes a place and gives the end. The digits of an integer and of an exponent are read one at a time, those of a fraction eight at a time. |
| Targets | All. Nothing here depends on one. |

## Owner

`json_short_run_ends_at_the_first_special` puts every byte at every place of a block, among
eleven kinds of bytes and before eleven, against a search of single bytes.

`json_doc_nodes_are_those_of_the_tree` writes 20,000 random trees, up to six containers deep,
with white space where the grammar allows it, and the nodes each must have from the tree
alone. It then damages each text eight times: a byte cut, put in or exchanged, or the end cut
off. Of these 160,000 texts 49,398 are still JSON; the walk of a skipped value, which keeps
no nodes, says which. Texts of 1 to 130 containers in one another fix the depth and the nodes
of each level.

`json_array_leaves_the_parser_where_it_stopped` holds the place after an array which is read
and after one which is refused.

`json_string_with_escapes_is_the_text_it_spells` and `json_number_one_pass_matches_span_then_round`
compare every path of a string and of a number with their references as before.

40 mutations of the look, the scan, the walk and the number were each run against the tests of
JSON, and 39 are found. The other one let a string of exactly sixteen bytes end in the short
look. It changes no result and saves a second look, so it is what the code now does.

The tests of the string file also ran on x86-64, with this file compiled apart from the crate,
which is not built for that target on this machine. x86-64 was not timed.

## Decision

Keep. Apple M1, release runtime, best of six runs, the versions alternating.

Nanoseconds for a string of an array of them, as `array<str>` in an arena (`json.decode`) or as
a document (`json.doc`):

| A string of the array | Before | After | Change |
| --- | ---: | ---: | ---: |
| 1 to 7 bytes, no pattern, decoded | 14.6 | 7.6 | -48 % |
| 1 to 7 bytes, no pattern, document | 15.0 | 7.6 | -50 % |
| 4 to 12 bytes, no pattern, decoded | 16.9 | 7.6 | -55 % |
| 8 to 40 bytes, no pattern, decoded | 20.1 | 16.0 | -20 % |
| none to 80 bytes, no pattern, decoded | 21.5 | 17.6 | -18 % |
| 4 bytes each, decoded | 7.7 | 7.7 | -1 % |
| 8 bytes each, decoded | 16.1 | 7.7 | -52 % |
| 12 bytes each, document | 16.0 | 7.7 | -52 % |
| 20 bytes each, decoded | 16.3 | 12.0 | -26 % |
| 40 bytes each, decoded | 18.0 | 12.9 | -28 % |
| 950 bytes each, decoded | 61.9 | 58.2 | -6 % |
| 5 bytes, a newline last, decoded | 19.5 | 19.9 | +2 % |
| 5 bytes, a newline last, document | 12.5 | 13.9 | +11 % |
| 28 bytes, two quotes and a newline, document | 21.4 | 22.6 | +5 % |
| a line of 79 bytes, a newline last, decoded | 36.5 | 31.5 | -14 % |
| 25 lines of code, 970 bytes, decoded | 802 | 787 | -2 % |

`json.doc`, in microseconds:

| Document | Before | After | Change |
| --- | ---: | ---: | ---: |
| 1000 users: seven keys, a name, an address, two tags | 142 | 102 | -28 % |
| 500 tools: a name, a description, a schema | 124 | 84.7 | -32 % |
| 2000 words with a count and a null | 105 | 83.8 | -20 % |
| 1000 log events: five fields and a request | 146 | 138 | -5 % |
| 2000 points of three integers | 90.9 | 89.1 | -2 % |
| 3000 pairs of coordinates | 99.3 | 83.1 | -16 % |
| 10,000 members with keys of 4 to 12 bytes, no pattern | 258 | 152 | -41 % |
| 1000 members with one key of 1 byte | 43.6 | 42.1 | -3 % |
| 1000 members with one key of 8 bytes | 65.3 | 43.4 | -34 % |
| 1000 members with one key of 20 bytes | 66.1 | 57.4 | -13 % |

One small document at a time, in nanoseconds:

| Document | Before | After | Change |
| --- | ---: | ---: | ---: |
| `{"id":7,"n":"ab"}` decoded | 44.6 | 45.2 | +1 % |
| `{"id":7,"n":"ab"}` as a document | 87.1 | 87.4 | 0 % |
| a log event of 63 bytes decoded | 81.5 | 73.9 | -9 % |
| a log event of 63 bytes as a document | 206 | 192 | -7 % |
| `"abc"` as a document | 34.2 | 35.2 | +3 % |
| `[1,2,3]` as a document | 52.0 | 48.5 | -7 % |

Records decoded into structs: -9 % where a field is a string, -6 % for 200 chat messages,
within 2 % for records of numbers with keys of 1 to 20 bytes.

A string with an escape in its first bytes is looked at twice, which costs a nanosecond or a
little more: +11 % for a document of strings of five bytes which all have one, +5 % for 28
bytes with three. The binary grows by 0.1 %.

## Not kept

| Trial | Result |
| --- | --- |
| Look at the first block with the vector scan of plan 431. | Strings without a pattern -9 %, four bytes +77 %: the mask crosses from a vector register to a general one before the next string can begin. |
| Go on from the byte which the short look stopped at. | Strings of 20 bytes +27 %, of 40 bytes +20 %: the load of the next block waits for the count. |
| The look alone, with the place still behind a pointer and one call for each container of a document. | Strings without a pattern -27 to -37 %, but members with one key of 1 to 4 bytes +4 to +12 %. |
| Read all digits eight at a time. | Coordinates -12 %, records of integers with three digits +10 %. |
