# JSON numbers in one pass

**Current integers:** [plan 434](434-json-integers-by-words.md) reads their digits by words,
which the trials below refused, except for [those of a byte](437-json-bytes-by-branches.md). **Current rounding:** [plan 435](435-short-decimal-rounding.md)
has a shorter step for the usual powers of ten. **Current digits of a float:**
[plan 436](436-json-floats-by-words.md).

A JSON float was read twice: `number_span` walked its bytes for the grammar, then the
significand reader of [plan 330](330-decimal-significands.md) walked the span again. In an
array of 1,536 `f64`, which took 29 ns for each number, the two had 70 % of the samples. The element
loop of [plan 414](414-short-arrays-on-the-stack.md) then appended each value through a
slice of a length it did not know, which is a call of `memmove`: 19 % of what remained.

## Rule

| Boundary | Rule |
| --- | --- |
| Floats | `json_number::read` checks the grammar while it gathers the significand. Up to nineteen digits are an exact significand, which goes to the same integer Eisel-Lemire step as before. A longer number, and one whose rounding that step leaves open, is read again from its span by the reader of plan 330. |
| Grammar | The same: `-?int(.digits)?([eE][+-]?digits)?`, no zero before another digit. A text which is not a number leaves the cursor where it was. A number beyond the finite range is refused with the cursor after it. |
| Rounding | As [plan 47](47-json-numeric-contract.md) requires, no native floating multiply or divide. An integer through 2^24 or 2^53 with no scale is converted exactly. |
| Exponent | Gathered up to 10^8, after which only its digits are checked: beyond it every number of nineteen digits is zero or infinite. |
| Arrays of scalars | One loop for each element width, staged as arrays of that width (`scalar_array`), so that an element is stored without a call. The stage is still 64 bytes on the stack and the publication one exact allocation. |
| Not changed | Integers. `number_span` for a number which is skipped, and the readers of a span: `json.doc`, CSV and the command line. Accepted text, values and errors. |

## Owners

`json_number_one_pass_matches_span_then_round` reads 400,030 texts at both widths: signs,
digit runs around the eight digits of a block and the nineteen of a significand, leading
zeros, thirty exponents, what may follow a number, and values between two neighbours or at
an end of the finite range. Refusal, end and bits equal those of `number_span` followed by
the span reader, and the bits equal those of the standard library. It fails when twenty
digits count as exact, when the fraction is not counted, when a leading zero passes and when
the exponent is cut at 100. Dropping the limit of the exact integer fails
`r63_numeric_host_rounding_independence`.

The second reading after an open rounding has no fixture. With an exact significand the
Eisel-Lemire step leaves the rounding open only where 64 bits of a product are all ones
outside the exponents -27 to 55, and the reader before took the same path for such a text.

`json_integer_of_any_length_matches_checked_parse` holds the integer readers to the checked
parser of the standard library for up to 40 digits. It was written for the trials below.

The temporary comparisons of plans 413 and 414 were run again against the runtime before
them: 1,202,400 results of records and 600,000 of arrays, a sixth of them arrays of floats,
were equal.

## Decision

Keep. Apple M1, release build, best of 10 runs, the versions alternating.

| Case | Before | After |
| --- | ---: | ---: |
| Record with an array of 1,536 `f64` | 45.9 us | 19.1 us |
| Record with an array of 1,536 `f32` | 48.1 us | 18.5 us |
| Root array of 16 `f64` | 396 ns | 245 ns |
| Root array of 3 `f64` | 106 ns | 71 ns |
| Record of three arrays of 2 or 3 elements | 229 ns | 181 ns |
| 100 rows, each with an array of 3 strings and one of 3 floats | 17.0 us | 14.0 us |
| 1,000 rows with two floats | 104.5 us | 83.7 us |
| The same rows decoded and encoded | 188.6 us | 168.1 us |
| Root array of 1,000 `i64` of up to 5 digits | 10.6 us | 9.0 us |
| Rows of integers and strings, single records | the same | the same |

The one pass took the array of `f64` to 21.4 us and the loops for each width to 19.1 us.

## Trials not kept

| Trial | Result |
| --- | --- |
| Fraction: count the digits of eight bytes by a mask, shift them and convert, instead of whole blocks and single digits | 1,536 `f64` 18.8 to 28.7 us |
| Integers the same way | 1,000 short integers 8.9 to 10.7 us |
| Integers: count by the mask, then a loop without checks | 8.9 to 11.5 us |
| Integers: no overflow check below nineteen digits | 9.0 to 10.1 us; 18 digits 23.6 to 18.5 us |
| Integers: up to two blocks of eight digits before the checked loop | 18 digits 23.2 to 8.5 us and 13 digits 16.4 to 10.3 us, but 5 digits 8.9 to 9.4 us and a record of three small integers 59 to 64 ns. Plan 330 refused a probe on short integers for the same cost. It needs a way to know a long integer without probing every short one. |
