# Count the digits of an integer from its length in bits

A builder counts the digits of an integer before it writes them, so that they are written
where they stay. The count came from the logarithm of the standard library, which for 64
bits divides by 10^10 and then by 10^5 where the number is that large, and counts what is
left. Compiled for AArch64 it has no branch but the one for zero: both divisions are made
for every number, as multiplications whose results are chosen afterwards, and the count of
what is left waits for them. Every integer a builder writes pays for that chain, about
1.5 ns: an integer in a template, a JSON integer field, an element of a JSON array, and a
float which is a whole number, written or printed. An integer which is printed does not;
`print` writes its digits from the last.

## Rule

| Boundary | Rule |
| --- | --- |
| Text | Unchanged. |
| The count | The length in bits times 1233 / 4096, which is the logarithm of two, gives the count or one less; the number is then compared with the power of ten of that many digits. A count of leading zeros, a multiplication, a load from 20 powers of ten and a comparison, the same for every number. |
| Zero | The table holds zero in the place of 10^0, so that zero has its one digit without a case of its own. |
| Width | One function for 64 bits. A narrower integer is widened first, as before. |
| A byte in an array | Has three digits at most, which two comparisons count. The array of plan 427 knows the width of its elements; the table cost a `u8` array 3 % where the standard logarithm had folded to as much. |

## Owner

`decimal_digits_counts_the_digits_of_the_text` compares the count with the length of the
decimal text for zero, for every power of ten and of two with the numbers before and after
it, for the largest number, and for 200,000 random numbers of every length in bits.
The owners of the integers a builder writes (plan 418), of the JSON integer fields (plan
423), of the arrays (plan 427) and of the float text compare whole texts which depend on it.

Mutation of the count and of the case of a byte: 11 changes, 9 found by these owners. The
two which were not move the constant of the logarithm by one, and change nothing: every
constant from 1229 to 1279 counts all numbers of 64 bits alike.

## Decision

Keep. Apple M1, release runtime, best of six runs, the versions alternating. Nanoseconds for
an element of `json.encode` of an array of 1,000.

| Elements | Before | After | |
| --- | ---: | ---: | ---: |
| `i64` below 1,000 | 4.5 | 3.0 | -33 % |
| `i64` of 1 to 4 digits | 3.9 | 2.5 | -34 % |
| `i64` of 1 to 8 digits | 4.8 | 3.3 | -32 % |
| `i64` below 100,000 | 5.4 | 3.8 | -29 % |
| `i64` of 13 digits | 8.0 | 6.3 | -21 % |
| `i64` of every size, with signs | 7.5 | 5.8 | -23 % |
| `i64` of 16 digits | 8.3 | 6.7 | -20 % |
| `i32` below 100,000 | 4.5 | 3.8 | -17 % |
| `u16` | 3.3 | 3.3 | -1 % |
| `u8` | 2.1 | 1.8 | -12 % |
| `f64`, whole numbers | 8.6 | 6.8 | -20 % |
| `f64`, n / 7 | 11.9 | 11.4 | -4 % |
| `f32`, n / 7 | 10.8 | 10.5 | -2 % |

Microseconds for `json.encode` of 1,000 records and for a template over them:

| Document | Before | After | |
| --- | ---: | ---: | ---: |
| Three integers of 7, 13 and up to 3 digits | 33.0 | 27.5 | -17 % |
| A string and two integers | 24.9 | 23.0 | -7 % |
| A template with a string and an integer | 14.4 | 13.6 | -5 % |
| Templates with two or three integers | 27.9 to 31.6 | 26.4 to 29.8 | -5 to -6 % |
| Two floats and a string | 46.0 | 45.8 | 0 % |

The gain is about 1.5 ns for an `i64` of any size, as the chain of the standard logarithm
is the same for every number.
