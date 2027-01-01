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
| Shorter texts and longer needles go where they went, in a function of its own with the C convention | The entry then needs no frame and jumps there. With one, the loop of ten searches in a line was 4 % slower than before the plan. Now it is 6 % faster |
| The address goes into the load as it came | The next search of such a loop waits for this one. The choice between the text and an empty one before the load took a sixth of `--index` |
| ARM64 adds pairs of bytes three times, as simdjson does. The constant is read as volatile | LLVM otherwise sees that the bits never meet and writes three instructions for each of these additions: 8 % of `--index` |
| x86-64 joins four SSE2 masks. Other hosts go byte by byte | The same word of 64 bits |

The declared effects of both functions already allow reads of memory which is no argument, for the choice of a
processor in memchr. They also say `nosync`, and LLVM counts a volatile access as synchronization. The program sees no
body of these functions, and the constant never changes, so nothing follows from that.

A `contains` in `where`, whose needle is prepared before the loop, still asks memchr: its texts are elements of an
array, mostly short. Big-endian ARM64 would read the bits in the wrong order, as `marks` does; Align has no such target.

## Measurements

Apple M1. `--index` of align-llm, CPU, `apps.py run 5`, all in turn:

| | CPU ms | |
| --- | ---: | ---: |
| Baseline `c455` | 5,176 | |
| Plan 459 | 4,509 | |
| This | 3,213 | -28.8 % against plan 459, -37.9 % against the baseline |

Two runs before the last fix gave -18.1 and -25.9 % against plan 459. What makes them differ is not known.

Set `short-search`, against the compiler with eight-byte trims, best of five. Every loop also searches the end of its
line, and that part alone is the first row. 86 % of the lines have less than 64 bytes without the space around them.

| Loop | ns for a line, before | after |
| --- | ---: | ---: |
| The end of the line | 16.9 | 10.9 |
| And a trim, three loops | 17.6 to 18.7 | 11.4 to 12.4 |
| And one byte in the line, three loops | 20.6 to 21.5 | 17.7 to 17.8 |
| And two bytes in the line | 21.8 | 17.1 |
| And one byte, then another | 30.3 | 26.5 |
| And a trim and ten single bytes | 80.8 | 76.0 |

A search in a short text costs up to 3 ns more in these loops than before, if the first row is taken off, and 0.2 ns
where ten follow one another. Its branches no longer wait beside those of the search for the line.

Tokenizing, the selection of tests and the sampler do not change. The index, the selected tests, the tokens, the text
of tokens and the description of a model are the same bytes as those of the baseline. x86-64 was tested but not timed: the only one here is emulated.

Searches are 26 % of `--index` now, instead of 48 %.

## Owners

| Rule | Owner |
| --- | --- |
| The word of 64 bits, every place, every other byte, on ARM64 and x86-64 | `a_look_at_64_bytes_marks_each_needle` |
| Both functions at every place of texts of 0 to 200 bytes, with the needle directly before and behind the text; null texts and needles, and negative lengths | `a_byte_is_found_at_every_place_of_a_text` |
| Longer needles and texts against a search byte by byte | `str_search_simd_matches_scalar_oracle` |
| Results in programs | `str_find_*` in `m5` |
