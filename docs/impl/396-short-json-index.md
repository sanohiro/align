# JSON record index for short input

The index was removed by [plan 412](412-json-rows-in-one-pass.md).

`json.decode` into an array of records finds `{ } [ ] :` outside strings in blocks
of 64 bytes. The rest of the input went through a loop over single bytes, so a
reply shorter than 64 bytes never used the vector code. The index also reserved
one entry per 12 bytes, and a short document grew it twice.

Copy the rest into a block padded with spaces and run it through the same block
code. A space never matches, and the state carried out of this block is not used.
The scalar loops of the AVX2 and NEON versions are gone; the scalar reference
stays for tests and other targets. Reserve one entry per byte up to 64 entries,
and one per 12 bytes above 768 bytes.

| Boundary | Owner |
| --- | --- |
| Positions equal the scalar reference for every length from 0 to 130 and across block seams | `json_decode_index_simd_matches_scalar_oracle` |
| The AVX2 version | The same test, run on x86-64 in a container with only these functions |
| Records, invalid input | `json_record_array_grammar_tests`, driver targets `json_record_array_grammar`, `json_owned_record_array` and `m5_owned_json` |

## Decision

Keep. Apple M1, release build, ns per call, smallest of 25 runs, median of four
alternating repetitions. A record has two integers, or an integer, a string and
a bool.

| Records | Integers before | after | With string before | after |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 229 | 186 | 323 | 258 |
| 3 | 524 | 394 | 576 | 493 |
| 10 | 999 | 895 | 1364 | 1275 |
| 30 | 2698 | 2633 | 3610 | 3614 |
| 100 | 7915 | 7880 | 11287 | 11270 |
| 10,000 | 780945 | 772932 | 1104306 | 1104371 |

A version which chose between the input and the padded block inside the main loop
lost 1.3 % on 10,000 records with strings, so the main loop reads the input only.
