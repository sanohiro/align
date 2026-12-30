# A JSON field is written in one step

`json.encode` wrote each field of a record in two steps: the name with what is around it, then the
value. Each step looked for room, for an error before it and for the limit. In a list the end of a
record, the comma behind it and the end of the list were steps of their own. A field of an integer
took about 8 ns and one of a truth value 6 to 7, of which the value itself is less than half.

## Rule

| Boundary | Rule |
| --- | --- |
| Integer and `bool` | One look for room for the name, four bytes around it and 21 bytes, the longest value. Then name and value are written with no further question |
| No such room | The steps from before, which count exactly. So nothing grows earlier than it did, and a bounded builder fails if and only if the text is longer than its limit |
| `str` and `string` | The reservation of the string has the name in it, on every target. If the text has a byte to escape, AArch64 goes on in place and the others write the name and take their former way |
| Float, nested record, array, union | Name and value in two steps as before. A nested record writes its own fields by these rules |
| End of a record | `}` alone, or `},` and `}]` in a list, in one step. An empty list is `[]` in one step |
| A failed encoder | Reads no further value, and its finish returns no text |
| Unchanged | The text for every value, limits, descriptors, symbols and their signatures |

An array of records and a field which is one were two loops of the same form. They are one function now.

## Owner

| Cell | Owner |
| --- | --- |
| Integers of all signs, of one to twenty digits and of each width, truth values, options, texts with and without escapes, floats, a nested and an empty record, a wrong descriptor, names of 1 to 84 bytes. Lists of no, one, two and three records. Each with every room from nothing to 40 bytes too many, and under every such limit, in a storage whose next bytes must stay | `json_records_fill_every_room_and_keep_every_limit` |
| A builder which failed reads no value | `a_failed_encoder_reads_no_field_of_a_record`, for an array of numbers `r63_failed_encoder_stops_descriptor_traversal` |
| Texts and names of every length into exactly their room | `builder_frames_text_of_every_length`, `json_object_opens_with_the_first_field_it_writes`, as before |

The 142 tests of the runtime on JSON and builders pass here, 126 of them on emulated x86-64 as well, and
those of the last form but one on ARM64 Linux. The 29 driver tests on encoding pass.

## Sources read

| Source | What it does | Align |
| --- | --- | --- |
| Glaze 9.1.0, [`required_padding`](https://github.com/stephenberry/glaze/blob/v9.1.0/include/glaze/json/write.hpp#L537-L625) and [the writer of an object](https://github.com/stephenberry/glaze/blob/v9.1.0/include/glaze/json/write.hpp#L2653-L2759) | Knows the longest text of each type when it compiles, adds them up for a record, and looks for room once if every field is short. One string is enough for a look for each field | Reads descriptors at run time, so the sum would be one more walk or a new field of the ABI. One look for each field remains |
| yyjson 0.13.0, [`yyjson_write_minify`](https://github.com/ibireme/yyjson/blob/0.13.0/src/yyjson.c#L9376-L9448) | Looks once for each value and each key, with the longest length: six bytes for each one of a string | Name and value share one look. A string takes its real length, for the room of a bounded builder must not be larger than its limit |

## Decision

Keep. Apple M1, release runtime, set `json-encode-records`, ns for 200 records, best of eight runs, the
versions alternating.

| Records | Before | After | Change |
| --- | ---: | ---: | ---: |
| Four integers | 6,525 | 6,063 | -7 % |
| Integer, short text, truth value, float | 8,895 | 7,613 | -14 % |
| Four short texts | 5,896 | 4,713 | -20 % |
| Two small integers | 3,355 | 3,115 | -7 % |
| Four truth values | 5,390 | 3,918 | -27 % |
| An integer and two nested records | 9,433 | 8,981 | -5 % |
| An integer and three options | 3,920 | 3,606 | -8 % |
| Names of 23 to 25 bytes | 5,130 | 4,861 | -5 % |
| Four texts with one or two escapes | 8,718 | 7,740 | -11 % |
| Four texts of 33 to 180 bytes | 9,106 | 8,103 | -11 % |
| One record of an integer, text, truth value and float at a time | 15,326 | 15,011 | -2 % |
| One of two small integers | 8,463 | 8,386 | -1 % |
| One with options | 10,755 | 9,790 | -9 % |

## Not kept

| Trial | Result |
| --- | --- |
| Short values only, strings as before | Records of numbers up to 7 % faster than the form which is kept, but those of texts 9 % slower than before: the loop asked for one kind more |
| Strings in a function of their own | Records of texts 18 % slower than the form which is kept, those of numbers 3 to 5 % faster |
| Short values asked for before strings | Records of numbers and of texts 2 to 5 % slower, the others the same |
