# Find the shortest digits of a float with one multiplication per boundary

Writing an `f64` such as 0.142857 took 57 ns with the standard formatter, which goes through
`fmt` and several small writes. The length of a text (`align_rt_f64_text_len`) was found by
writing it to a scratch buffer.

## Sources read

| Source | What it does | Align | Trial |
| --- | --- | --- | --- |
| [Schubfach in Drachennest](https://github.com/abolz/Drachennest/blob/e6714a39ad331b4489d0b6aaf3968635bff4eb5e/src/schubfach_64.cc#L875-L953), after Giulietti's paper | Scales the value and its two rounding boundaries by a power of ten kept to 128 bits, then chooses among at most four candidates. A table of 617 powers. | Used the standard formatter. | This plan. One function serves both widths, since a binary32 significand and scale lie inside the binary64 range. |
| [Zmij](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/zmij.cc#L1144-L1270) | One multiplication, and the last digit from the fraction. | As above. | Not tried. Its proof depends on more tables, and most of the remaining time here is outside the search. |

## Rule

| Boundary | Rule |
| --- | --- |
| Text | Unchanged, byte for byte: positional, the shortest digits which read back as the same value, of those the closest, and the upper one when two are equally close. An integer ends in `.0`. `inf`, `-inf` and `NaN` as before; JSON refuses them before formatting. |
| Difference from the source | Schubfach takes the even one of two equally close candidates. The standard formatter takes the upper one, for example for 2^-25, and so does Align. |
| Integers below 2^24 or 2^53 | Their digits are the value (plan 351). |
| Table | 9,872 bytes, computed by the compiler with exact integers. A program which writes no float does not link it. |
| Length first | The digits give the length. A builder reserves it and the text is written in place, eight digits at a time. The length query writes nothing. |
| Bounded builders | A number which does not fit leaves nothing behind and the failure is sticky. Before, the pieces which fitted were kept in the discarded buffer. |

Owners are `float_text_agrees_with_the_standard_formatter`, which covers every exponent of
both widths, the ignored `float_text_exhaustive`, and the existing tests of plans 47, 108,
109 and 351. The exhaustive run compared all 2^32 `f32` bit patterns and 800 million random
`f64` bit patterns with the standard formatter.

## Decision

Keep. Apple M1, release runtime, best of three runs, the versions alternating.
Microseconds for `json.encode` of 1,000 values.

| Values | `f64` before | after | `f32` before | after |
| --- | ---: | ---: | ---: | ---: |
| n / 7 | 56.4 | 22.8 | 44.8 | 19.4 |
| Two decimals | 59.0 | 30.6 | 57.9 | 29.1 |
| n + 0.5 | 38.2 | 25.8 | 39.0 | 26.2 |
| Integers | 9.9 | 10.6 | 9.9 | 10.7 |
| About 10^-10 | 67.3 | 26.8 | 60.0 | 23.6 |
| About 10^26 | 59.1 | 24.3 | 57.5 | 19.9 |

Integers cost 0.7 ns more. The test program became 4 KB smaller in spite of the table.
