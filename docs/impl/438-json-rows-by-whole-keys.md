# Compare the text between two values of a JSON row as a whole

A field of a row in a `json.decode` into `array<Record>` took 15 ns, of which reading an integer
was 5. More than half of the samples were in the row decoder itself. For each field it asked for
the comma, blanks, a quote, the name, a quote, blanks, a colon and blanks, one after the other,
looked the field up in the set of those seen, and at the end of the row walked all declared fields
for a missing one. The machine code also had

- the growth of the list of keys, which no row but the first needs, unrolled in the loop, with two
  vector registers stored and loaded around every call for it;
- the place in the text in memory, behind the pointer to the parser;
- the decoders of nested records, arrays and unions in the function which writes a number, with
  the stack frame of all of them.

## Rule

| Boundary | Rule |
| --- | --- |
| Accepted text, values, errors, what is released on a failure | Unchanged. |
| What is kept of a row | For each key the text from the end of the value before it to the start of its own: `{` or `,`, the key and `:`, with the blanks between them, and the declared field. It is a view of the document. |
| The next row | While its text has the same bytes at the same position, they mean the same key. One comparison replaces the tests of each part. More blanks after the colon are stepped over. |
| A row with all the keys of the row before | It has each declared field at most once and every required one, because that row had. No field is marked and none is looked for. |
| Any other key, and all behind it in the row | Read by its parts, as an object which is no row. The keys which matched are marked first. The declared field after the last one found is expected, then the name is looked up. The text of the key replaces that of the row before, and those behind it are forgotten. |
| Storage | Eight keys in the frame of the array decoder, more on the heap. An array in a field with a few short rows allocates nothing for them. |
| An object which is no row | No keys are kept, and the test for them is not compiled. |
| Values | `write_value` gets the place in the text by value and returns the place after it. Records, unions, arrays and owned strings are read by a function of their own. |

This replaces the keys of [plan 412](412-json-rows-in-one-pass.md) and the rule of
[plan 413](413-one-record-decoder.md) when to keep them.

## Owner

`json_rows_with_small_changes_match_each_row_alone` is new. It makes 20,000 arrays of up to seven
rows, each row from the one before by dropping, adding, repeating, swapping or respelling keys and
by changing the blanks around them, most with more than eight keys, for twelve declared fields. The
array gives the bytes which each row gives alone, and is refused where one of them is.
`json_rows_do_not_depend_on_the_row_before`, `json_keys_in_any_order_after_any_row` and
`json_rows_of_many_fields_check_each_row_alone` hold the pairs of rows as before.

16 mutations of the decoder were each run against the JSON tests. Three were missed at first: keys
behind a changed one which stay in the list, on the stack or on the heap, and an object which
begins with a comma. `json_rows_forget_the_keys_behind_a_changed_one` and one more broken row find
them now. The other four which are not found only read by parts what could be compared as a whole.

## Decision

Keep. Apple M1, release runtime, best of three to five runs, the versions alternating.

| Nanoseconds for each row | Before | After | Change |
| --- | ---: | ---: | ---: |
| three integers, one-letter names | 45.2 | 31.3 | -31 % |
| the same, names of 7 letters | 44.8 | 32.5 | -28 % |
| names of 20 letters | 46.9 | 34.1 | -27 % |
| a string and two integers | 46.5 | 33.1 | -29 % |
| `{"x": 1, "y": 2, "z": 3}`, one blank after each mark | 50.6 | 34.0 | -33 % |
| the same in lines with indentation | 61.7 | 38.3 | -38 % |
| `soa` of three `i32` | 43.0 | 29.7 | -31 % |
| keys in another order than the fields | 48.1 | 34.0 | -29 % |
| twelve integers | 180 | 117 | -35 % |
| four integers of a usage record | 65.5 | 46.0 | -30 % |
| an integer, a price and an `f32` | 58.0 | 43.7 | -25 % |
| three known and two unknown fields | 81.5 | 57.1 | -30 % |
| an optional field in every 32nd row | 51.4 | 36.5 | -29 % |
| two optional fields, each in half of the rows | 76.8 | 65.4 | -15 % |
| an object with an array of four records | 230 | 198 | -14 % |
| an object with an array of two | 132 | 126 | -4 % |
| an object with an array of one | 71.6 | 73.1 | +2 % |
| a chat message with long escaped text | 229 | 214 | -7 % |

A single object, which is no row, takes 10 % less: 36.9 instead of 41.0 ns for a point, 59.8
instead of 66.9 for an event. Arrays of numbers and `json.doc` are within 3 %. An array of one row
pays 1.5 ns for keys which no row uses.

## Not kept

| Trial | Result |
| --- | --- |
| Only the growth of the list out of the loop. | 3 to 7 % faster than before. With the place by value 4 to 9 %, with the nested decoders in a function of their own 6 to 12 %. The rest is the comparison as a whole, and 5 % the marks. |
| The keys in a vector. | Arrays of 1,000 rows as here, but arrays of two rows in a field 13 to 15 % slower than before, for the allocation. |
| Keys kept only from the second row. | Arrays of two rows +4 %, of four -4 % instead of -12 %. |
| One loop for keys which are known and those which are not. | 3 to 5 % slower for long arrays. |
