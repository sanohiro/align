# Write the digits of a float as one block

Writing a float took 20 to 28 ns after [plan 411](411-shortest-float-digits.md), of which
the search for the digits was 7 to 9 ns. The rest removed the zeros at the end of a short
decimal with up to four divisions, counted the digits, divided them by a power of ten found
at run time to split them at the point, and wrote each side in a loop over pairs whose
length depends on the value.

## Sources read

| Source | What it does | Align | Trial |
| --- | --- | --- | --- |
| [Zmij, `to_bcd_4x4` and `to_unshuffled_digits`](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/zmij.cc#L723-L765), NEON by Dougall Johnson | Sixteen digits in one vector register: each step multiplies by a reciprocal and leaves the quotient beside the remainder, for all halves at once. | Two words of eight digits, each from divisions by 10,000, 100 and 10, after a division by 10^8. | This plan, for AArch64. |
| [Zmij, `to_digits`](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/zmij.cc#L905-L940) | The zeros at the end are counted in the digits, as the leading zeros of a mask. | Removed by dividing the number, 8, 4, 2 and 1 digits at a time. | This plan. |
| [Zmij, `write`](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/zmij.cc#L1403-L1500) and [its layouts](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/zmij.cc#L498-L560) | The search returns 15 or 16 digits and the last one apart. All sixteen are stored, the part after the point is moved one byte, and the length comes from a table. Bytes after the text are written. Large and small values are written with an exponent. | One number of up to 17 digits; every byte written belongs to the text; always positional, up to 343 bytes. | This plan takes the split of the last digit, the block and the move. Align has no exponent form, so the length is computed and the zeros of a long text are filled apart. The table of layouts is not needed for that. |
| [Zmij, `to_decimal`](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/zmij.cc#L1144-L1270) | No branch between the shorter and the longer result. | One branch, which a value with random digits takes at random: 26 % of the `f64` of the benchmark and 47 % of the `f32`. | Not in this plan. A search with selects in place of that branch was tried here and lost 2 to 3 ns on predictable values without gaining on the others, because it lengthens the chain every value waits for. Worth a plan of its own with the method of the source. |

## Rule

| Boundary | Rule |
| --- | --- |
| Text | Unchanged, byte for byte, on every target. |
| Targets | AArch64 holds the digits as a block. Every other target keeps the writer of plan 411, and no byte it writes lies outside the text. A block for x86-64 is a plan of its own: it needs SSE2 steps and a measurement on that target. |
| The search | For a block it returns the digits without the last one, and the last one apart, zero when there is none. An `f64` then has 15 or 16 digits, completed to 16 by the last one; an `f32` has 6 to 8, which fill a half with it or go one digit into the second half; a subnormal value with fewer is padded with zeros. The result is two scalars, which return in registers. |
| The block | Sixteen characters in a vector register, with the count of zeros which end them. |
| Length | `2 + max(first, 0) + max(-end, 1)` and the sign, where `first` and `end` are the powers of ten of the first digit and of the last one which is not zero. No digit is counted. |
| Writing with room | Needs 16 free bytes after the text. The block is stored whole; a value of one or more stores it again from its first place after the point, one byte further; a value below one stores it after `0.` and its zeros. The two differ only in where they store, so no branch separates them. An integer too large for its own digits stores the block and fills zeros. |
| Writing without room | Into 407 bytes of the frame, then copied: the text of exactly its length. `align_rt_f32_text_write` and `align_rt_f64_text_write` always write so, whatever capacity they are given, and a builder does where fewer than 16 bytes follow the text. |
| The sign | Stored always and overwritten by the text of a value which has none, so the sign of a value is no branch. On every target. |
| Integers below 2^24 or 2^53 | As before (plan 351). |
| Bounded builders | As before: a number which does not fit leaves nothing behind and the failure is sticky. The room is never asked of a limit. |

## Owner

`float_text_agrees_with_the_standard_formatter` writes each value both ways, into bytes which
must stay as they were after the text and after its room. On AArch64 it does so for the
block and for the writer of the other targets.
`float_text_block_holds_sixteen_digits` compares the block with the decimal text of 20,576
pairs of halves, with the count of zeros, and with the block from every place on.
`builder_writes_a_float_in_any_room` writes 29 values, the longest texts among them, into a
builder with every count of free bytes from none to more than the room, and under limits
which fit with the room, by one byte, exactly, and not. Under each limit it writes the value
a second time, which ends at the limit, short of it by less than the room, or fails, and
compares the text and the bytes after the limit again.
`package_float_helpers_preserve_bits_and_measure_canonical_text` gives a capacity larger than
the text and finds the bytes after the text untouched.
The ignored `float_text_exhaustive` compared every `f32` bit pattern and 800 million random
`f64` bit patterns with the standard formatter, for both ways of holding the digits.
Every text these owners see is also held to the longest one, 343 bytes, which the bytes of
a text written without room and of a printed line are sized by at compile time.

No workflow runs these owners on AArch64. The ARM64 leg of the pull-request workflow runs
the process and admission filters of the runtime's library tests only, and the nightly suite
is x86-64, where the block is not compiled. That is so for every NEON kernel of the runtime,
so it is one decision for the owner, recorded in the
[loop handoff](optimization-loop-handoff.md#waiting-for-an-owner-decision), and not closed
here: the owners run where the block is written, on Apple silicon.

## Decision

Keep. Apple M1, release runtime, best of six runs, the versions alternating. Microseconds
for `json.encode` of 1,000 values.

| Values | `f64` before | after | `f32` before | after |
| --- | ---: | ---: | ---: | ---: |
| n / 7 | 22.2 | 16.8 | 18.9 | 15.8 |
| Two decimals | 29.2 | 17.7 | 28.6 | 15.8 |
| n + 0.5 | 24.7 | 16.0 | 24.6 | 15.9 |
| Integers | 10.0 | 9.4 | 10.2 | 8.7 |
| About 10^-10 | 26.0 | 19.6 | 22.8 | 20.6 |
| About 10^26 | 23.9 | 19.9 | 19.7 | 17.5 |

1,000 records of two numbers and a string of one byte went from 65.5 us to 52.6 us.

One value alone, 300,000 different ones written one after the other into a buffer, so that
no branch can be learned. Nanoseconds for a value.

| Values | `f64` before | after | `f32` before | after |
| --- | ---: | ---: | ---: | ---: |
| n / 7 | 26.5 | 18.6 | 26.5 | 18.4 |
| Two decimals | 28.8 | 16.2 | 24.4 | 14.1 |
| n + 0.5 | 32.0 | 18.3 | 25.6 | 13.6 |
| Integers | 8.3 | 7.1 | 8.3 | 6.1 |
| Random digits, below one | 27.2 | 20.8 | 24.7 | 19.9 |
| Random digits and signs | 29.3 | 20.2 | 25.9 | 18.7 |
| About 10^-10 | 39.0 | 20.9 | 34.0 | 13.2 |
| About 10^26 | 27.4 | 23.0 | 23.0 | 19.8 |

The writer of the other targets, forced on the same machine, is within 2 % of what it was
for these, and 5 % faster where the signs are random.

Three things were tried and are not in the plan.

| Trial | Result |
| --- | --- |
| The block as two words on the targets without the vector register, measured on the same machine | An `f64` gained up to 24 % and lost nothing, an `f32` with random digits lost 18 to 27 %. Those targets keep their writer. An x86-64 machine was not at hand; under emulation two copies of the same code differed by more than the trial did. |
| The search with selects in place of its branch | 2 to 3 ns slower for values whose branch is predicted, and no faster for the others. |
| The result of the search as three fields | Returned through memory, which cost 2 to 3 % on both ways of writing. |
