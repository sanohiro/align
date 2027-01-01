# First bytes and ends of texts

Candidate 10 of the [survey](468-survey-of-generated-code.md#10-short-texts), without `contains`.

`a < b` called the runtime, which called `memcmp`. Two words of a list differ in the first letter in most cases. `trim` called the
runtime too, and returned most texts as they were.

## Rule

- **`<`, `<=`, `>` and `>=` of texts look at the first bytes in the program.** If they differ, that is the answer. The runtime gets
  the rest: an empty text, and two texts with the same first byte.
- **The runtime compares up to 32 bytes by words,** in at most four steps. The last word ends with the shorter text and may
  overlap the one before it. Longer texts go to `memcmp` at once.
- **`trim`, `trim_start` and `trim_end` look at the ends in the program.** A byte above the space is no white space, so a text
  with such bytes at its ends is returned as it is.
- **Both only in a program which has the bodies of the runtime,** as `==` with a short literal
  ([plan 455](455-short-literals-compared-in-place.md)). A build for development calls.

| Cell | Owner |
| --- | --- |
| Order for each two lengths up to 40, a lower and a higher byte at every place with the opposite behind it, no address, a negative length | `str_cmp_matches_byte_lexicographic_order` |
| All four operators over empty texts, the lowest and the highest first bytes and shared beginnings, and a literal in a pipeline, with the bodies and without | `texts_have_the_order_of_their_bytes` |
| White space, control characters which are none, and characters of several bytes at each end, with the bodies and without | `only_white_space_is_trimmed` |
| Both forms are in a program with the bodies, and in no other | `first_bytes_and_ends_are_looked_at_with_the_bodies` |
| The runtime trims behind every depth | `trims_find_the_first_byte_behind_every_depth_of_whitespace` |
| The call of the comparison stays and has its attributes | `gate2_str_cmp_stays_opaque_with_curated_attrs` |

## Measured

Apple M1 with other work beside it, cycles for one element, least of 15 runs, `bench/areas`:

| Case | Elements | Before | After | Rust |
| --- | ---: | ---: | ---: | ---: |
| `<` and `==` of neighbours | 16 | 17.4 | 5.5 | 10.7 |
| | 4,000 | 19.5 | 4.2 | 12.7 |
| `trim` | 16 | 8.1 | 2.4 | 6.0 |
| | 4,000 | 12.9 | 2.0 | 7.1 |

Nanoseconds for one element (3.2 cycles), least of 25 runs in turns:

| Case | 100 before | after | 4,000 before | after |
| --- | ---: | ---: | ---: | ---: |
| `where(x < "m").count()`, words | 5.17 | 0.82 | 4.67 | 0.85 |
| Neighbours, sorted words | 5.08 | 2.20 | 6.01 | 2.69 |
| The same six bytes | 6.97 | 2.71 | 5.24 | 2.55 |
| The same 30 bytes | 3.97 | 3.59 | 3.82 | 3.50 |
| The same 120 bytes | 6.18 | 6.07 | 5.87 | 5.88 |
| Paths which share 34 bytes | 5.12 | 5.44 | 4.45 | 4.70 |
| Largest word | 10.3 | 4.51 | 11.4 | 4.32 |
| Binary search for each word | 55.6 | 25.6 | 156 | 103 |
| `sort_by(a < b)`, words | 53.7 | 14.5 | 158 | 80.6 |
| `sort_by(a < b)`, paths | 61.3 | 64.2 | 149 | 137 |
| `trim`, nothing to trim | 3.46 | 0.87 | 4.76 | 0.72 |
| `trim`, lines with an indent | 3.44 | 2.85 | 4.73 | 4.87 |
| `trim`, a space at either end or none by chance | 3.73 | 3.16 | 7.67 | 6.45 |

Paths of one folder pay 0.3 ns for the look at a first byte which is the same.

align-llm is 0.3 % larger (16 KB). The outputs of all real programs are the same. Not measured: x86-64 and Linux.

## Sources

- DuckDB [compares a prefix of four bytes first](https://github.com/duckdb/duckdb/blob/b9d35b2778576a838489ffd8770f54f8376ae69a/src/include/duckdb/common/types/string_type.hpp#L201-L233)
  and calls `memcmp` for the rest. It has the prefix beside the length. Here it is a load.
- Go [compares by words on ARM64](https://github.com/golang/go/blob/371ba8d4f3f1af045923d00f53984f48568b7818/src/internal/bytealg/compare_arm64.s#L69-L117)
  up to 63 bytes, and ends with a word which overlaps.
- Rust [calls `memcmp`](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/core/src/slice/cmp.rs#L356)
  for every pair, and [trims byte by byte](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/core/src/slice/ascii.rs#L237-L249).

## Review

One inspection of the commit `783106e2`: no wrong result in three million compiled comparisons and trims at the ends of pages, and no input
which became slower.

| Finding | Fix |
| --- | --- |
| The next commit, `062f83bc`, shared the comparison with the sorts. That gave it a stack frame for short texts, and up to half of the gain was lost: neighbours which begin with a or b 2.0 → 4.3 ns | It is as it was here. The sorts call it |
| No test failed when the program never looked at the first bytes or the ends | `first_bytes_and_ends_are_looked_at_with_the_bodies` |

## Rejected

| Trial | Why |
| --- | --- |
| Words up to 64 bytes before `memcmp` | From 40 shared bytes on slower than `memcmp` at once: 5.4 to 4.5 ns with 60, 10.8 to 8.5 with 120 |
| Two words before `memcmp` for texts over 32 bytes | Paths of one folder 4.3 to 4.9 ns |
| Up to 32 bytes as one or two numbers of 16 bytes, without branches between them | A fifth to a third slower than up to four words, and slower in a sort too |
| One result behind all lengths, chosen without branches | 2.7 instead of 2.0 ns with three bytes |
