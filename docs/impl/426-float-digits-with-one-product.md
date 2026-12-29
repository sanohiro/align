# Find the digits of a float with one product

After [plan 425](425-float-digits-in-one-block.md) a float with digits after the point took
14 to 19 ns to write on AArch64, and more than half of that found the digits. The search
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
| n / 7 | 16.8 | 9.4 | 16.2 | 8.4 |
| Two decimals | 14.4 | 9.6 | 12.1 | 8.5 |
| n + 0.5 | 16.9 | 9.2 | 11.8 | 8.0 |
| Integers | 4.2 | 4.3 | 3.5 | 3.5 |
| Random digits, below one | 19.0 | 8.7 | 17.9 | 7.8 |
| Random digits and signs | 18.4 | 8.7 | 17.0 | 7.8 |
| Integers and fractions mixed | 19.2 | 11.0 | 18.4 | 10.4 |
| About 10^-10 | 19.0 | 8.7 | 11.2 | 7.8 |
| About 10^26 | 15.1 | 8.7 | 11.4 | 7.8 |

The writer of the other targets, forced on the same machine:

| Values | `f64` before | after | `f32` before | after |
| --- | ---: | ---: | ---: | ---: |
| n / 7 | 16.0 | 14.6 | 18.1 | 13.6 |
| Two decimals | 23.6 | 22.6 | 18.9 | 17.1 |
| n + 0.5 | 25.3 | 24.7 | 18.8 | 17.1 |
| Integers | 4.3 | 4.3 | 3.6 | 3.7 |
| Random digits, below one | 16.1 | 10.2 | 18.6 | 9.7 |
| Random digits and signs | 18.4 | 10.5 | 16.8 | 9.0 |
| Integers and fractions mixed | 18.9 | 14.2 | 19.3 | 12.9 |
| About 10^-10 | 24.5 | 24.5 | 22.3 | 20.1 |
| About 10^26 | 13.0 | 8.5 | 10.8 | 8.2 |

Its short decimals are still held back by the divisions which remove their zeros, which is
the block for x86-64 that the loop handoff carries. Compiled for x86-64 and run under
emulation, where times are no measurement, the same binary was faster for every kind of
value, from 26 to 19 ns for n / 7 and from 31 to 16 ns for random digits.

Variants which were measured and are not in the plan, in nanoseconds for a value:

| Variant | Result |
| --- | --- |
| A branch on whether there is a last digit, as before | 1.7 faster where every value takes it the same way, 2.4 to 4 slower where the digits are random. A select costs the same for every input. |
| The search out of line, its result in two registers | 0.8 slower, and 2 to 4 % in `json.encode`. Integers gain nothing from it. |
| The shift computed from the decimal exponent | 0.4 slower. |
| Two comparisons in place of the one with twice the half | 0.2 slower. |
| The source's second table, the power by the exponent of an `f32`, 2,048 bytes | 0.3 faster for an `f32` and nothing for an `f64`. Not taken for that. |

Mutation of the search, its tables and both writers' use of the result: 39 changes, 36
found by the owners. The three which were not change nothing: the two constants of the
logarithms give the same exponents with their last digit one lower over all 2,048 binary
exponents, and the lower half of the power changes no text of a power of two, where it has
since been left out.
