# Find the digits of a float with one product

After [plan 425](425-float-digits-in-one-block.md) a float with digits after the point took
13 to 22 ns to write on AArch64, and about half of that found the digits. The search
was Schubfach: it scaled the value and both boundaries of its rounding interval, three
products of 64 by 128 bits, divided by ten, and chose between the shorter and the longer
decimal with a branch. A value with random digits takes that branch at random, 26 % of the
`f64` and 47 % of the `f32` of the benchmark.

## Sources read

| Source | What it does | Align | Trial |
| --- | --- | --- | --- |
| [Zmij, `to_decimal`](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/zmij.cc#L1144-L1270) | One product with ten to `-k - 1` puts the shorter candidate, 15 or 16 digits, in the whole part. The fraction and half the distance to the next float tell which whole number rounds to the float. Where neither does, the fraction gives the digit after them from a table. No division and no branch. | Three products, a division by ten and a branch between the candidates. | This plan. |
| [Zmij, the offsets of the digit](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/zmij.cc#L647-L665), [the shifts](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/zmij.cc#L301-L322) and [the powers of ten](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/zmij.h#L602-L646) | Powers of ten as 128 bits rounded down. A byte for each binary exponent holds the shift, so that it does not wait for the decimal exponent. Sixteen offsets turn the fraction into its rounded digit with one addition. | Powers rounded up, for one power more at the top and one fewer at the bottom. The shift was computed from the decimal exponent. | This plan. The table is built at compile time as before, rounded down. Built here, the source's 649 powers are those of exact integer arithmetic, and the 617 Align needs are compared with them by a sum. |
| [Zmij, the proof in Lean](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/test/Zmij.lean#L1368-L1375), [`table_digit_eq`](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/test/Zmij.lean#L1490-L1530) and [`correct`](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/test/Zmij.lean#L1768-L1777) | The regular `f64` path gives a shortest decimal which is correctly rounded. The digit is a nearest one, and the fraction lies in the middle of two digits only at a quarter and at three quarters, where the source takes the even digit: 2 and 8. | The text of Align is that of the Rust formatter, which takes the upper digit in the middle: 3 and 8. | The entry of the quarter is one more than the source's, which moves the quarter itself to the upper digit and nothing else. The proof then gives the nearest digit everywhere and the upper one in the middle. |
| [Zmij, the path of an `f32`](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/zmij.cc#L1204-L1228) and [`float-check`](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/test/float-check.cc) | The higher half of the power and 32 bits of the fraction are enough, which is shown by trying every `f32`, not by the proof. A second table holds the power by binary exponent. | The same product, kept in 64 bits. | This plan, without the second table, which was worth 0.3 ns here. The exhaustive owner compares every `f32` with the Rust formatter. |
| [Zmij, a power of two](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/zmij.cc#L1163-L1187) | A float whose next one below is half as far away has its own path, where the product is a shift. Its digit is rounded down in the middle. | A flag in the one search. | This plan, out of line. The digit is rounded up in the middle, and the higher half of the power is enough for both widths. There are 2,298 such floats, and the owner compares every one with the Rust formatter. |
| [Zmij, subnormal values](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/zmij.cc#L1419-L1438) | They go through the same search with the significand as it is, and come out with fewer digits. | The same. | Nothing to change: plan 425 pads them already. |

## Rule

| Boundary | Rule |
| --- | --- |
| Text | Unchanged, byte for byte, on every target. |
| The search | One for both ways of holding the digits and for every target. It returns the digits of the shorter candidate and the digit after them, zero when the candidate itself rounds to the float. |
| Scaling | By ten to `-k - 1`, where `k = floor(log10(2^scale))`, so the whole part has 15 or 16 digits for an `f64` and 6 to 8 for an `f32`, and half the distance to the next float is between a twentieth and a half. At most one whole number rounds to the float. |
| Which decimal | The whole number above when the fraction and the half reach one; the one below when the fraction is less than the half; otherwise the digit after them. The half is one more for an even significand, whose boundaries belong to it. |
| The digit | `(fraction * 10 + 2^63 + 6) >> 64`, read from sixteen offsets. It is the nearest digit, and the upper one in the middle. |
| Tables | 617 powers of ten of 128 bits, rounded down, 9,872 bytes as before. 2,048 bytes of shifts. Two tables of sixteen offsets. All are built at compile time, and building fails unless every power begins with its highest bit and is far enough below the next power of two. |
| A power of two | Out of line: a shift, a quarter of the distance below, and the digit no lower than the boundary below allows. |
| The writers | The block of plan 425 takes the result as it is. The writer of the other targets joins the last digit to the others with a select. The power of ten of the last digit which is not zero is chosen with a select too, so no branch depends on whether there is a last digit. |

## Owner

`float_text_agrees_with_the_standard_formatter` compares both ways of holding the digits
with the Rust formatter at every binary exponent, at a power of two, next to it and in
between, for random bits, for short decimals at every place of the point, and for subnormal
values. It now also compares 9,000 odd numbers over a power of two, decimals which end in 25
or 75 and so can lie in the middle of two digits, and five `f32` among which are three of
the ten whose digit needs the boundary that the offsets of an `f32` move.
`float_text_powers_of_ten_are_rounded_down` compares six powers with their values and the
whole table with the sum of the source's.
`float_text_offsets_round_to_the_closest_digit` compares the offsets with their formula at
every boundary, next to it and at 100,000 random fractions.
The ignored `float_text_exhaustive` compared every `f32` bit pattern and 800 million random
`f64` bit patterns with the Rust formatter, for both ways of holding the digits.
Outside the repository the same source was compared with the search before it: 3.2
thousand million random `f64` bit patterns and 160 million values built to lie in the middle
of two digits or of two floats gave the same text, for both ways of holding the digits, and
so did the writer of the other targets compiled for x86-64 and run under emulation.

## Decision

Keep. Apple M1, release runtime, best of six runs, the versions alternating. Microseconds
for `json.encode` of 1,000 values.

| Values | `f64` before | after | `f32` before | after |
| --- | ---: | ---: | ---: | ---: |
| n / 7 | 17.1 | 14.4 | 16.1 | 12.4 |
| Two decimals | 18.1 | 14.3 | 16.1 | 12.9 |
| n + 0.5 | 16.3 | 14.3 | 16.2 | 13.0 |
| Integers | 9.6 | 9.8 | 8.8 | 8.8 |
| About 10^-10 | 19.9 | 14.4 | 20.8 | 13.1 |
| About 10^26 | 20.1 | 15.3 | 17.8 | 13.9 |

1,000 records of two numbers and a string of one byte went from 52.5 us to 46.0 us.
Integers do not reach the search. The 2 % of an integer `f64` came back in every session
and with the search out of line as well; one value alone, below, does not show it, so it is
taken for the placement of the code around the search.

One value alone, 300,000 different ones written one after the other with room after them,
so that no branch can be learned. Nanoseconds for a value.

| Values | `f64` before | after | `f32` before | after |
| --- | ---: | ---: | ---: | ---: |
| n / 7 | 18.6 | 12.0 | 18.2 | 11.0 |
| Two decimals | 16.3 | 12.1 | 14.1 | 10.8 |
| n + 0.5 | 18.7 | 11.8 | 13.8 | 10.4 |
| Integers | 7.2 | 7.2 | 6.1 | 6.1 |
| Random digits, below one | 20.7 | 11.3 | 19.4 | 10.0 |
| Random digits and signs | 20.3 | 11.3 | 18.7 | 10.2 |
| Integers and fractions mixed | 21.2 | 13.1 | 20.2 | 12.7 |
| About 10^-10 | 20.7 | 11.3 | 13.4 | 10.1 |
| About 10^26 | 22.0 | 16.5 | 19.2 | 15.3 |

The writer of the other targets, forced on the same machine:

| Values | `f64` before | after | `f32` before | after |
| --- | ---: | ---: | ---: | ---: |
| n / 7 | 26.0 | 26.0 | 25.7 | 23.0 |
| Two decimals | 28.0 | 27.4 | 23.8 | 21.9 |
| n + 0.5 | 31.5 | 31.1 | 24.8 | 22.4 |
| Integers | 7.9 | 7.9 | 6.8 | 6.8 |
| Random digits, below one | 26.9 | 23.4 | 24.1 | 22.7 |
| Random digits and signs | 27.9 | 26.4 | 24.0 | 21.2 |
| Integers and fractions mixed | 27.4 | 24.7 | 24.5 | 22.8 |
| About 10^-10 | 38.0 | 38.7 | 33.4 | 32.4 |
| About 10^26 | 26.4 | 25.7 | 22.1 | 21.4 |

That writer gains little: what it does with the digits, the divisions which remove their
zeros and split them at the point, costs more than finding them, and is the block for
x86-64 that the loop handoff carries. Compiled for x86-64 and run under emulation, where
times are no measurement, it gave the same texts.

Both tables, and the variants below, were first measured into a buffer which the compiler
could see was never read. It left the stores out of both versions, and for an integer the
digits as well, so a value seemed to take 4 to 19 ns before and 4 to 11 after, and the other
writer seemed to gain up to 9 ns. The numbers here are from the same harness with the buffer
read afterwards; the times of `json.encode` above never depended on it.

Variants which were measured and are not in the plan, in nanoseconds for a value:

| Variant | Result |
| --- | --- |
| A branch on whether there is a last digit, as before | Within 0.3 where no value repeats, and 0.4 to 0.8 slower for a thousand values which do. A select costs the same for every input. |
| The search out of line, its result in two registers | 0.1 to 0.3 slower, and 2 to 4 % in `json.encode`. Integers gain nothing from it. |
| The shift computed from the decimal exponent | 0.2 to 0.5 slower. |
| Two comparisons in place of the one with twice the half | Within 0.3, slower more often than not. |
| The source's second table, the power by the exponent of an `f32`, 2,048 bytes | 0.3 to 0.6 faster for an `f32` and nothing for an `f64`. Not in this plan; it is a trial of its own, to be decided on `json.encode` of `f32`. |

Mutation of the search, its tables and both writers' use of the result: 39 changes, 36
found by the owners. The three which were not change no text. With their last digit one
lower, the two constants of the logarithms give the same shift over all 2,048 binary
exponents and the same decimal exponent for every value which is no power of two; for 2^-798
and 2^853 the exponent is one higher and the digits are cut one place earlier, which is the
same number and the same text. The lower half of the power changes no text of a power of
two, where it has since been left out.
