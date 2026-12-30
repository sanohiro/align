# Read the digits of a JSON float a word at a time

After [plan 435](435-short-decimal-rounding.md) most of the time of a float went into the end of
its digits. A block of eight was read at once, and every other digit by itself, with a branch
which asks whether it is the last. Where the lengths have no pattern, as in latitudes of five to
eight decimals or in shortest forms, one such branch of each number is guessed wrong.

[Plan 434](434-json-integers-by-words.md) reads the digits of an integer without such a branch.
That is worse for floats: many lists have one length only, `7.3` or `0.95`, and then the guess is
right and costs nothing.

## Rule

| Boundary | Rule |
| --- | --- |
| Values, grammar, the place after a failure | Unchanged. |
| Up to three digits before the point, up to two after it | A branch for each digit. The digits after a block of eight are read by the same rule. |
| Eight digits and more | A block of eight, as before, also before the point. |
| Between them | The word is shifted by the count of its digits, and the value by the power of ten for it. The length decides no branch. |
| Within eight bytes of the end of the text | Digit by digit. |
| JSON integers, a complete text, a number which is only skipped | As before. |

## Owner

`json_number_one_pass_matches_span_then_round` reads 400,000 numbers with up to 40 digits, behind
up to 39 zeros, on either side of the point at both widths, and compares them with the reader of a span and with the
standard library. It now also has the two bytes next to the digits, `/` and `:`, at the end of
the text, before more digits and before a blank with more digits. Without all of these, one of the
three ways to find the end of the digits could take a wrong byte for a digit unnoticed.

16 mutations of the reader were each run against the tests of numbers, and 15 are found. The
other is a third branch after the point, which only takes time.

## Decision

Keep. Apple M1, release runtime, best of six runs, the versions alternating.
Where a list has signs, half of its numbers are negative without a pattern;
[plan 435](435-short-decimal-rounding.md) says what the branch for a sign costs there.

| Nanoseconds for each | Before | After | Change |
| --- | ---: | ---: | ---: |
| `f64` as `7.3` | 7.7 | 7.2 | -8 % |
| `f64` as `7.3` with a sign | 10.6 | 10.2 | -4 % |
| as `0.95` | 8.3 | 7.3 | -11 % |
| a price of 1 to 3 digits and 2 decimals | 15.2 | 12.6 | -17 % |
| a latitude with a sign, 5 to 8 decimals | 21.6 | 16.6 | -23 % |
| 15 to 17 decimals with a sign, an embedding | 18.5 | 17.8 | -4 % |
| `f32` with a sign and 6 to 8 decimals | 17.3 | 13.8 | -20 % |
| `f32` as `-0.012345678` | 13.0 | 12.7 | -3 % |
| 1 to 8 digits on both sides of the point | 23.2 | 15.2 | -35 % |
| `1.2345678e-05` | 18.0 | 13.6 | -24 % |
| integer of 3 digits | 5.6 | 5.2 | -6 % |
| integer of 1 to 8 digits | 12.8 | 8.6 | -33 % |
| row of a latitude and a negative longitude | 64.4 | 54.1 | -16 % |
| row of an integer, a price and an `f32` | 66.5 | 58.2 | -13 % |

## Not kept

These trials were measured with a sign in exactly every second latitude and `0.012345678`, which
a branch always guesses. The reader which is kept has -30 % and -5 % for these two lists.

| Trial | Result, against the reader before this plan |
| --- | --- |
| Every digit after the point by words, as for integers. | Latitudes -21 %, but `7.3` +37 %, `0.95` +27 %, `0.012345678` +34 %. |
| The length of the number before is tried first, by a branch. | `7.3` still +27 %, `0.95` +16 %, and most other lists behind the row above. |
| One branch after the point. | `0.95` +21 to +24 %. |
| Three branches after the point. | Every list 1 to 9 % behind two branches. |
| Two branches before the point. | Lists of 1 to 3 and 1 to 8 digits 4 to 7 % ahead of three branches, but integers of three digits +23 %. |
| The word before the block of eight. | `0.012345678` +10 %. |
| Branches for two or three digits in the reader of integers. | Lists of three digits and of bytes about -30 %, those of other lengths +8 to +16 %, signed ones +28 %. |
