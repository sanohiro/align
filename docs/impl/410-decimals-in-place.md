# Write decimal integers where they stay

An integer was formatted in a temporary of 20 bytes and then copied into the builder. The
copy has a length known only at run time, so each number called `memmove`; that was a third
of the time to encode an array of integers.

## Rule

| Boundary | Rule |
| --- | --- |
| Appending an integer | Count the digits, reserve exactly the sign and the digits, and write them from the last pair to the first in the storage of the builder. |
| Digit count | One for zero, otherwise the integer base-10 logarithm plus one. |
| Small numbers | No separate path. It was slower than the common one. |
| Bounded builders | The reservation fails as the append did: nothing is written and the failure is sticky. |
| Text, integer, text in one call | An unbounded builder reserves all three first. A bounded one commits each piece which fits, as before. |

Plan 217 introduced the pairs of digits; its temporary and its path for -999 to 999 are
gone. Its owners compare 308,365 values with the standard formatter and every bounded
capacity around the exact one, and they now cover this code.

## Decision

Keep. Apple M1, release runtime, best of three runs, the two versions alternating.

| Case | Before | After |
| --- | ---: | ---: |
| `json.encode` of 1,000 integers, 1 digit | 17.9 us | 10.7 us |
| 2 digits | 16.1 us | 8.3 us |
| 3 digits | 11.8 us | 9.4 us |
| 5 digits | 14.1 us | 9.9 us |
| 1 to 7 digits mixed | 17.0 us | 10.1 us |
| 19 digits | 20.4 us | 14.8 us |
| `write_int` and a comma, 500 times | 7.2 us | 4.4 us |
| `write`, `write_int`, `write`, 1,000 times | 16.0 us | 12.1 us |
| `template "id={n} ok"`, 1,000 times | 33.9 us | 29.0 us |

Zeroing the reserved bytes first, to write them through a slice, called `memset` and lost
the whole gain. The writes therefore go through the pointer.
