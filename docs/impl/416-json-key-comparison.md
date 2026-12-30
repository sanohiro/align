# Comparing a JSON key without a library call

**Current keys:** since [plan 438](438-json-rows-by-whole-keys.md) `starts_with_name` compares the
whole text between two values of a row, or a declared name. The key to skip is part of that text.
The test below asks for the closing quote of a declared name only.

The row decoder of [plan 412](412-json-rows-in-one-pass.md) takes a key by comparing the
text with the spelling it expects. `starts_with` on a slice of unknown length is a call of
`memcmp` through the linker stub: 9 % of the samples of 1,000 rows with three fields and
16 % where six keys are read for two fields.

## Rule

| Boundary | Rule |
| --- | --- |
| Comparison | `starts_with_name` compares a name of up to 32 bytes in two loads of 4, 8 or 16 bytes which may overlap, and one of up to three bytes by its first, middle and last byte. A longer name goes to the library. |
| Placement | Out of line. Inlined into the row decoder it was no faster on rows and slower on single records. |
| Not changed | Which keys are taken: the spelling must be followed by the closing quote. The lookup of a key which was not expected. |

## Owner

`json_key_name_comparison_of_every_length` compares names of 0 to 40 bytes with texts
which are equal, longer, shorter and different in each single byte, and takes a declared
and a skipped key only before its closing quote. It fails when the middle byte or the last
chunk is not compared, when a chunk is too short for its length, when 33 bytes take the
path of 32, and when the closing quote is not required.

## Decision

Keep. Apple M1, release build, best of 8 runs, the versions alternating.

| Case | Before | After |
| --- | ---: | ---: |
| 1,000 rows, three fields, as rows | 61.9 us | 59.3 us |
| The same as columns | 58.8 us | 56.1 us |
| 1,000 rows of six keys, two fields decoded, as rows | 97.8 us | 88.6 us |
| The same as columns | 94.0 us | 84.5 us |
| 1,000 rows with nested unknown values | 124.4 us | 109.0 us |
| 1,000 rows with two floats | 83.9 us | 80.3 us |
| Chat request, 1 message | 166 ns | 157 ns |
| Chat request, 100 messages | 5.25 us | 4.88 us |
| Chat reply | 364 ns | 351 ns |
| Record of three integers with keys of 12 to 17 bytes | 60 ns | 63 ns |

The last case moved by 5 % in either direction between builds which do not differ in the
code it runs. In one process the comparison of its three keys took 2.90 ns instead of
3.33 ns, and that of keys of 1 to 4 bytes 2.53 ns instead of 4.43 ns. A key above 32 bytes
took 4.67 ns instead of 3.15 ns.
