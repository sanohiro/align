# Read the digits of a JSON integer a word at a time

**Current bytes:** [plan 437](437-json-bytes-by-branches.md) reads the two and three digits of a
field of one byte by branches.

`json.decode` read an integer one digit after the other, with a branch on each. How many digits
an integer has seldom follows a pattern, so the branch which ends it is guessed wrong about
once for each number: an element of 1 to 8 digits took 12.7 ns and one which always has 3
digits 6.7.

[Plan 415](415-json-numbers-in-one-pass.md) tried this and measured 1,000 short integers 20 %
slower. The place in the text then lay in memory, behind the pointer to the parser, and each
number waited for it to be stored and loaded. Since [plan 432](432-json-short-strings.md) it is
in a register.

## Rule

| Boundary | Rule |
| --- | --- |
| Accepted text and values | Unchanged: `-?int`, no zero before another digit, within the range of the field. The sign of a zero is still taken for `u8`, `u16` and `u32`, and refused for `u64`. |
| Digits | A word of eight bytes gives the digits it begins with and their number without a branch. A second and a third word are read only after a full one. Nineteen digits fit in 64 bits whatever they are. |
| One digit | Read first, behind a branch. A table of flags or classes has nothing else, and there the branch is always right. |
| Sign | A branch, marked as rare. A choice without a branch would make the place of the digits wait for the byte which could be a sign. |
| The rest | Twenty digits, and a text which ends within the word, are read digit by digit with checks, in a function of its own. It gets the text and the place by value, so that the place of the caller stays in its register. |
| Range | One comparison of the magnitude with the largest one of the field. Two readers for `i64` and `u64` and a check of the range after them are gone. |
| Storage | A field is stored by one store of its width, not by a call which copies as many bytes as the width says. |
| A refused integer | Leaves the cursor where it was, also where the field cannot hold it. It was moved past the digits before, as it still is past a float beyond the finite range. Nothing reads it after a failure. |

## Owner

`json_integer_of_any_length_matches_checked_parse` reads 200,000 texts of up to 40 digits, and
the ends of every field with the numbers next to them, for the eight integer fields. What
follows the digits are the bytes just below and above them, letters, bytes above ASCII, and
nothing. Value and end are those of the parser of the standard library with the rules of JSON.

`json_integer_fields_are_stored_at_their_width` reads a record with an integer of each width
between bytes which must stay as they were.

32 mutations of the reader and the stores were each run against the tests of JSON, and 30 are
found. The other two give the same results: one does without the branch for a single digit, the
other stops after twenty zeros of a number which is refused for the first of them. Three stores
wider or narrower than their field and two bytes next to the digits taken for digits were not
found at first; the second test and the last texts of the first are there for them.

## Decision

Keep. Apple M1, release runtime, best of four to six runs, the versions alternating.

| Nanoseconds for each | Before | After | Change |
| --- | ---: | ---: | ---: |
| element of 1 to 8 digits, in no order | 12.7 | 7.1 | -44 % |
| of 1 to 4 digits | 13.4 | 7.7 | -43 % |
| of 1 digit | 5.1 | 2.6 | -50 % |
| of 3 digits | 6.7 | 6.5 | -2 % |
| of 10 digits | 13.2 | 8.1 | -38 % |
| of 13 digits, a time in milliseconds | 16.2 | 8.2 | -49 % |
| of 19 digits | 24.3 | 10.5 | -57 % |
| `i32` of 1 to 8 digits, a third below zero | 13.7 | 8.1 | -40 % |
| `u8` | 6.5 | 6.2 | -5 % |
| row of three coordinates of 1 to 3 digits | 63.5 | 49.1 | -23 % |
| row of four counts and times | 87.8 | 65.6 | -25 % |
| row of an integer, a `bool`, a float and a class | 76.6 | 67.7 | -12 % |
| row of an integer and two optional ones | 62.0 | 48.7 | -22 % |
| row of a string and two integers | 52.9 | 46.7 | -12 % |
| row of three integers and long names | 55.9 | 46.0 | -18 % |
| document `{"id":7,"n":"ab"}` | 45.2 | 41.7 | -8 % |
| document of 63 bytes, a log event | 73.3 | 67.1 | -8 % |

Strings, `json.doc` and floats are read as before and are within 1 %.

## Not kept

| Trial | Result |
| --- | --- |
| The place stays behind the pointer to the parser, for the sake of the slow reader. | Elements of 1 to 8 digits -15 %, of 3 digits +41 %, of 1 digit +81 %. |
| Choose the first digit without a branch on the sign. | -30 %, +15 % and -1 %: each number waits for one more load. |
| No branch for a single digit. | Tables of 1 digit +23 %, rows of three coordinates 2 % faster than with it. |
| Fifteen digits at most. | 19 digits +20 %: they are looked at twice. |
