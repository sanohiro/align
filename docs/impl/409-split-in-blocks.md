# Find the separators of a block of text together

`text.split(",")` searched for one separator at a time. The search began again after
each match, which cost about 10 ns, more than the work on a short field.

## Sources read

The four numbered entries of the shortlist in `optimization-references.md` turned out
to be in the tree already (commit 3b9c1a11 and plans 331, 385 and 395), so the next cost
came from a survey of library calls on 3.5 KB of text.

| Source | What it does | Align | Trial |
| --- | --- | --- | --- |
| [simdjson bit masks](https://github.com/simdjson/simdjson/blob/v3.12.3/include/simdjson/arm64/simd.h#L451-L469) | Compares 64 bytes and packs the results into one 64-bit mask with pairwise additions. | JSON indexing does this; `split` did not. | This plan. |
| [memchr `find_raw`](https://github.com/BurntSushi/memchr/blob/2.7.4/src/arch/generic/memchr.rs#L143-L170) | Returns the first match. Its iterator calls it again from the next byte. | Used by `split`. Best for long stretches without a match. | Jumping over empty blocks with it was slower for fields of 35 to 120 bytes and is left out. |

## Rule

| Boundary | Rule |
| --- | --- |
| Separators of 1 to 4 bytes | The starts are looked at 64 at a time. A candidate has the first byte of the separator at its start and the last byte where the separator ends. |
| Confirmation | A single byte needs none. A longer candidate is compared in full and must not begin inside the match before it. |
| End of the text | Texts with at least 64 starts look at the last 64 again and drop those already seen. Shorter ones are read eight bytes at a time. Nothing is read outside the text and nothing is copied. |
| Longer separators | As before: `memmem`, or the standard search from 32 bytes. |
| Header storage | As before: one header when nothing matches, else room for 16, then doubling, bounded by what the rest of the text can hold. |
| Targets | NEON, SSE2, and a loop over bytes elsewhere. |

Owners are `block_masks_name_exactly_the_equal_bytes` and
`str_split_agrees_with_std_around_blocks_of_starts`, with the existing tests of plan
261. The mask test also ran as an x86-64 program and with the loop over bytes.

## Decision

Keep. Apple M1, release runtime, best of six runs, text of 3.5 KB unless noted.
Nanoseconds for one split, count and release.

| Case | Before | After |
| --- | ---: | ---: |
| 100 separators, one byte | 1,170 | 558 |
| 700 separators, one byte | 4,540 | 1,580 |
| 100 separators, `\r\n` | 1,670 | 711 |
| No separator | 225 | 234 |
| 13 bytes, 3 separators | 25 | 24 |
| 34 bytes, 6 separators | 43 | 34 |
| 3 separators, about 120 bytes apart | 44 | 44 |

Returning the positions through an iterator kept its state in memory and cost 4 ns
more for each match. The loop over a mask therefore writes the headers itself.

## Also tried

Sharing `BorrowState` of the move checker between saved copies until one is written.
A branch writes to its copy almost at once, so nearly all copies were still made: 0.4 %
of the align-llm compile time. Not kept.
