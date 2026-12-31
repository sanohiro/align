# One look at 64 bytes in a search for one byte

Candidate 4 of the [survey](456-survey-of-real-programs.md#4-one-look-at-64-bytes-in-a-search-for-one-byte).

`text.find("\n")` and `text.contains("x")` called memchr, which decides on the first sixteen bytes and then on every
block. The end of a line of source is 42 bytes away on average, so it fell into any of these, and nearly every search
had a branch which could not be foreseen.

## Rules

| Rule | Why |
| --- | --- |
| A needle of one byte in a text of at least 64 is looked for in the first 64 bytes at once, with one branch on the whole | The place inside comes from counting bits, not from a branch |
| Behind these, memchr goes on | It is good at long ways |
| Shorter texts and longer needles go where they went, in a function of its own | The entry then saves no registers. With them texts under 64 bytes took 5 to 26 % longer than without |
| The address goes into the load as it came | The next search of such a loop waits for this one. The choice between the text and an empty one before the load took a sixth of `--index` |
| ARM64 adds pairs of bytes three times, as simdjson does. The constant is read as volatile | LLVM otherwise sees that the bits never meet and writes three instructions for each of these additions: 8 % of `--index` |
| x86-64 joins four SSE2 masks. Other hosts go byte by byte | The same word of 64 bits |

The declared effects of both functions already allow reads of memory which is no argument, for the choice of a
processor in memchr.

## Measurements

Apple M1. `--index` of align-llm, CPU, `apps.py run 4`, all in turn:

| | CPU ms | |
| --- | ---: | ---: |
| Baseline `c455` | 5,192 | |
| Plan 459 | 4,229 | |
| This | 3,465 | -18.1 % against plan 459, -33.3 % against the baseline |

The computer was slower in this run than in others. An earlier run gave 4,208 and 3,116 ms, which is -25.9 %.

Set `short-search`, against the compiler with eight-byte trims, two runs:

| Loop | Change |
| --- | ---: |
| Ends of lines, four loops | -26 to -38 % |
| A comment in a line | -10 to -18 % |
| `contains` of one byte | -5 to -11 % |
| Texts under 64 bytes: a quote, none, two bytes | -1 to -14 % |
| `find_ten`, a needle of ten bytes | +1 to +4 % |

Tokenizing and the selection of tests do not change. The sampler takes 16.7 instead of 16.3 ms, which is within what
its runs differ. The index, the selected tests, the tokens, the text of tokens and the description of a model are the
same bytes as those of the baseline. x86-64 was tested but not timed: the only one here is emulated.

Searches are 26 % of `--index` now, instead of 48 %.

## Owners

| Rule | Owner |
| --- | --- |
| The word of 64 bits, every place, every other byte, on ARM64 and x86-64 | `a_look_at_64_bytes_marks_each_needle` |
| Both functions at every place of texts of 0 to 200 bytes, with the needle directly before and behind the text, and null texts | `a_byte_is_found_at_every_place_of_a_text` |
| Longer needles and texts against a search byte by byte | `str_search_simd_matches_scalar_oracle` |
| Results in programs | `str_find_*` in `m5` |
