# Decimal integers as whole words

[Plan 410](410-decimals-in-place.md) writes an integer from its last pair of digits to its
first, where it stays. The loop runs once for every two digits, so its end depends on the
number: where numbers of different lengths follow one another the processor mispredicts it.
In a template of 25 bytes with two integers that was 17 % of the samples.

## Rule

| Boundary | Rule |
| --- | --- |
| When | A number below 10^16 and at least 17 free bytes in the builder: a sign and sixteen digits. Anything else is written as before. |
| How | The digits of up to two, four or eight are computed as one word with the first digit of the word first. The word is shifted until the first digit of the number is first and stored whole. A number of nine to sixteen digits is two such words, the second ending where the number ends. |
| Sign | The byte of the sign is written first, and a number without one begins on it. |
| What is written after the digits | Bytes of the free room which are not part of the text and which the next write replaces. No store ends after the 17 bytes. |
| Limit | The capacity of a bounded builder never exceeds its limit, so room in the capacity is room under the limit. |

The class of two digits is a separate one because it is the table lookup of plan 410: without
it a record of three integers of one and two digits took 74 ns instead of 71 ns.

## Owner

`builder_decimal_words_match_format_in_any_room` writes 200,001 consecutive integers, both
neighbours of every power of ten of either sign, the ends of `i64` and `u64` and 8,192
random numbers of one to twenty digits into builders with room for 17 and 40 bytes, and the boundary and
random ones also into 0, 1, 2, 5, 15, 16, 18 and 21, and compares them with the standard
formatter and the bytes after the room with what they were. It fails with room for 16, with
seventeen digits written as words, with another constant of the division by 100, with the
second word one byte late, with either class boundary moved by one, and without the sign.
The owners of plan 217 use a builder without room and keep covering the other path.
`builder_decimal_after_a_failure_writes_nothing` covers a bounded builder with room left
whose text before the number did not fit.

## Decision

Keep. Apple M1, release build, best of 12 runs, the versions alternating.

| Case | Before | After |
| --- | ---: | ---: |
| `json.encode` of 1,000 records of an identifier of 7 digits, a time of 13 and a count of 1 to 3 | 48.8 us | 44.7 us |
| `json.encode` of 1,000 records of a short string and two integers of 1 to 4 digits | 48.2 us | 46.4 us |
| 1,000 times `write`, `write`, `write_int`, `write`, `write`, `write` | 24.8 us | 23.5 us |
| Template of 25 bytes with two integers | 40.0 ns | 39.1 ns |
| `json.encode` of a record of three integers of 1 and 2 digits | 71 ns | 71 ns |

Rejected: one path of eight digits for every number below 10^8 took 5.4 ns for a number of
three digits where the loop took 4.9 ns. Without the class of two digits the first case
took 42.7 us, and the last 74 ns.
