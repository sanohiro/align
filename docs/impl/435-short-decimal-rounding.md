# Round a short decimal without the cases it cannot have

An element of a `json.decode` into `array<f64>` such as `0.95` took 12.2 ns, about 200
instructions, and a third of the samples were in `minimal_lexical::lemire::compute_float`. That
function rounds any significand and any power of ten. Nearly every number in a document has a
power between -27 and 18, and there it can neither overflow nor become subnormal, and the
product with 128 bits of the power always decides.

The reader of a float was also a function which got the parser by a pointer. The place in the
text went through memory twice for each number, as it did for integers before
[plan 434](434-json-integers-by-words.md).

## Rule

| Boundary | Rule |
| --- | --- |
| Values | Unchanged: the nearest value of the width, a half to the even one, whatever the rounding mode of the caller ([plan 47](47-json-numeric-contract.md)). No native floating multiply or divide. |
| Power of ten from -27 to 18 | `near`: the word of the significand times 64 bits of the power, the second 64 bits only where a carry could reach the bits which are kept, and one test for a half. No test for zero, infinite and subnormal results. |
| A half | The rest of the product is exactly zero. A product with a power up to 5^27 is exact. One with a power from 5^-27 is less than one off in the last of its 128 bits, and a number which is not half way is off by more than a thousand. The bounds on the power which the general function checks are not needed. |
| Another power, a zero, twenty digits and more | As before. |
| Who uses it | JSON floats of both widths, and the reader of a complete text for `pkg.csv`, `json.doc`, the command line and `str`. |
| The place in the text | Handed over and back by value: the reader is part of its caller. |
| A sign | A branch, so that the place of the digits does not wait for the byte which could be one. |

## Sources read

| Source | What it does | Here |
| --- | --- | --- |
| [fast_float 8.0.2, `compute_float`](https://github.com/fastfloat/fast_float/blob/v8.0.2/include/fast_float/decimal_to_binary.h#L100-L200) | The step of the pinned dependency: every power, then tests for a subnormal, a half within bounds on the power, a carry and an infinite result. | The same product and the same table. Of the tests only that for a half is left. |
| [yyjson 0.12.0, `read_num`](https://github.com/ibireme/yyjson/blob/0.12.0/src/yyjson.c#L4139-L4300) | First a native multiply or divide where significand and power are exact, then the product for powers whose results are normal, and any possible half to the slow reader. | The native operation depends on the rounding mode, which plan 47 rules out. A half is decided at once: `0.5` and `12.25` are such products, and prices have many of them. |

## Owner

`json_near_rounding_matches_the_standard_library` asks for every power from -29 to 20 and both
widths: significands of every length, more than 30,000 which are half way between two values
with their neighbours, and the ends of the range. `json_number_one_pass_matches_span_then_round` and
`r63_numeric_host_rounding_independence` hold the readers around it as before.

23 mutations of the rounding, the sign and the calls were each run against the tests of
numbers, and 18 are found. Three of the others only take the time: without the short step in
either reader, and without the look at the digit after a sign, which is asked for again. Two
showed that the bounds on the power, and a rest of one, cannot decide anything. Both are gone.

## Decision

Keep. Apple M1, release runtime, best of five or six runs, the versions alternating.

| Nanoseconds for each | Before | After | Change |
| --- | ---: | ---: | ---: |
| `f64` as `7.3` | 14.1 | 7.7 | -45 % |
| as `0.95` | 12.2 | 8.2 | -32 % |
| a price, `412.75` | 21.6 | 15.3 | -29 % |
| a latitude, 5 to 8 decimals | 25.2 | 20.0 | -21 % |
| 15 to 17 decimals, an embedding | 21.0 | 16.7 | -21 % |
| `f32` with 6 to 8 decimals | 20.2 | 15.2 | -25 % |
| `f32` as `0.012345678` | 13.4 | 10.5 | -22 % |
| 1 to 8 digits on both sides of the point | 29.3 | 23.2 | -21 % |
| `1.2345678e-05` | 23.3 | 18.0 | -23 % |
| integer of 3 digits | 8.3 | 5.5 | -33 % |
| integer of 1 to 8 digits | 17.3 | 12.7 | -26 % |
| row of a latitude and a longitude | 71.3 | 64.6 | -9 % |
| row of an integer, a price and an `f32` | 73.7 | 66.7 | -10 % |
| row of two floats in `pkg.csv` | 80.6 | 78.1 | -3 % |
| `as_f64` of a price in `json.doc` | 19.5 | 17.2 | -12 % |
| `as_f64` of 13 decimals | 21.0 | 19.5 | -7 % |

## Not kept

| Trial | Result |
| --- | --- |
| The reader stays a function which returns the value and the place in registers. | 1 to 8 % behind the reader as a part of its caller. |
| A sign without a branch. | 5 to 14 % slower, also where every second number has one. |
