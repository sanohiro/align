# Read the two or three digits of a JSON byte by branches

[Plan 434](434-json-integers-by-words.md) reads the digits of a JSON integer by words and has a
branch for a single digit only. A branch for each of two or three makes every list with other
lengths slower, as a trial of [plan 436](436-json-floats-by-words.md) showed. An `array<u8>` has no other lengths. Its elements took 6.2 ns, as long as
integers of three digits in an `i64`.

## Rule

| Boundary | Rule |
| --- | --- |
| Values, grammar, range, the place after a failure | Unchanged. |
| Fields of one byte | After the test for one digit, two and three digits are told apart by a branch each. A sign, a zero before another digit, a value beyond the field and an integer with fewer than four bytes up to the end of the text go to the reader of plan 434. |
| Wider fields | As before. The width of a list is known at compile time, that of a field of a record is one more branch which is always the same. |

## Owner

`json_integer_of_any_length_matches_checked_parse` compares every width with 128-bit arithmetic,
and `json_integer_fields_are_stored_at_their_width` holds the bytes next to a field, now also
after one, two and three digits of a byte.

9 mutations were each run against the JSON tests, and 8 are found. The other admits fields of two
bytes, which gives the same values.

## Decision

Keep. Apple M1, release runtime, best of six runs, the versions alternating, 10,000 elements
without a pattern.

| Nanoseconds for each | Before | After | Change |
| --- | ---: | ---: | ---: |
| `u8` from 0 to 255 | 6.2 | 4.5 | -28 % |
| `u8` from 97 to 122, a text as bytes | 6.1 | 3.6 | -41 % |
| `u8` from 0 to 31 | 6.3 | 4.2 | -33 % |
| `i8`, half of them negative | 8.2 | 7.1 | -13 % |

Lists and records of wider integers are within 0.4 % of the time before.

## Not kept

| Trial | Result |
| --- | --- |
| One loop for one digit and for the three of a byte. | `u8` as here, but every wider list 1 to 6 % slower. |
