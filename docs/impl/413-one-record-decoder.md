# One decoder for every record

**Current keys:** [plan 438](438-json-rows-by-whole-keys.md) keeps the keys of every row of an array,
the first sixteen without an allocation.

After [plan 412](412-json-rows-in-one-pass.md) the rows of a root array were read by a new
decoder, and every other object by the old one: a single record, a record in a field, the
elements of an array in a field and the object of a union. The old one looked every key up by
hash, and `json.decode` into a record or a union first walked the whole text for its string
tokens. A chat request with one message took 366 ns.

## Rule

| Boundary | Rule |
| --- | --- |
| Objects | `parse_object` calls the row decoder of plan 412. Its callers and its cleanup of a partial record stay. |
| Keys | Without a row before, the next key is expected to be the declared field after the last one found, and its spelling is compared before any lookup. An array keeps the keys of a row only from the first key which was not expected; the keys before it were the declared fields in order. A guess is taken only when its exact spelling stands in the text, so no guess changes a result. |
| Arrays in a field | The same loop and row storage as a root array. Growth only doubles, because the share of the text which belongs to the array is not known. |
| Unknown values | The same iterative skip everywhere. It refuses a value more than 128 levels below the unknown value except directly in a row of a root array, exactly as the recursive skip did. |
| String tokens | No separate walk. Every token is checked where it is read or skipped, and the text must end after the value, so no token escapes the check. |
| Failure | A malformed token later in the text is found after earlier fields were written; what they own is released, as for any other error. `align_rt_json_decode` refuses a null destination. |
| Cleanup | Generated code and the row storage zero a destination before it is decoded, so cleanup visits every declared field and releases what it finds. The set of keys seen is no longer consulted, as it already was not after trailing text. The failure matrices with allocation counts, `json_union_cleanup_tests` and `json_owned_record_array_tests` are the owners. |
| Not changed | Accepted text, values, errors, `json.scan`, `json.doc`, arrays of scalars and strings. |

## Owners

`json_keys_in_any_order_after_any_row` builds 451 rows from the orders of three declared keys
with unknown, repeated, missing and escaped ones, computes the expected values from the keys
themselves, and decodes every row alone, after a valid row and between two, as a record, an
array and columns. It fails when the duplicate check is skipped for the third key.
`json_nested_record_array_of_many_rows` grows an array in a field to 100 rows. The limit of
128 has `json_skipped_value_depth_at_every_entry`: both sides of it for arrays and objects,
through a record, a record in a field, an element of an array in a field, the object of a
union and a scanned row, and no limit in a row of a root array.

A temporary test compared this decoder with the one before plan 412 on 1,202,400 results:
300,000 documents with up to three random edits, decoded as an array of a record with ten
kinds of fields, a flat array, columns and a single record, and deep values of 1 to 3,000
levels in six places. Status, row count and every value agreed; 163,980 were accepted.

## Decision

Keep. Apple M1, release build, best of the runs, the versions alternating.

| Case | Before 412 | 412 | Now |
| --- | ---: | ---: | ---: |
| Record of three integers | 156 ns | 156 ns | 61 ns |
| Chat request, 1 message | 366 ns | 366 ns | 170 ns |
| Chat request, 4 messages | 810 ns | 810 ns | 415 ns |
| Chat request, 100 messages | 11.8 us | 11.8 us | 5.3 us |
| Chat reply with one choice and usage | 765 ns | 765 ns | 361 ns |
| Root array of 1 row | 262 ns | 138 ns | 99 ns |
| Root array of 3 rows | 500 ns | 300 ns | 263 ns |
| Root array of 1,000 rows | 138 us | 62 us | 62 us |

| Variant | Result |
| --- | --- |
| Always keep the keys of the first row | One allocation for each array in a field: 182 ns for the request with one message |
| Start keeping keys with the row after a miss | The row after it misses again; 165 ns for that request, but 3 to 7 % slower columns |
