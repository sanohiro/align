# Search without preparation

Candidate 10 of the [survey](468-survey-of-generated-code.md#10-short-texts), its last part. `contains` and `find` in short texts took two to three
times as long as Rust's. A searcher was chosen by the lengths of both texts, five of them, and each had a branch which nobody can foresee: on the
length, on the first place which looks right, on the block. To save the choice, the compiler prepared a searcher in front of
`xs.where(fn s { s.contains(n) })`: a type, two nodes, three runtime entries, two calls of `malloc`, and a switch.

Now one look at 64 places decides, for each length up to 64 bytes and each needle.

## Rule

1. Two bytes of the needle are looked for, its first and one `gap` behind it. A place counts if both are there. Four blocks of sixteen places
   overlap as the length wants, so the length is in their addresses and not in a branch. `gap` is the last byte of the needle, or as far as the
   text has room for it. If a place is wrong and both bytes are the same, as in `" = "`, the last byte which is another one takes the place of the
   second: a blank before and after a word is at every place of an indentation.
2. A needle of one or two bytes is found with that. A longer one is compared at the places which are left, in order.
3. A text of 1 to 16 bytes is read with two loads of sixteen bytes at addresses which are multiples of sixteen. Both have a byte of the text, so no
   load touches a page, or a granule of tagged memory, without one. Rust knows no such load, so it stands in `asm!`. The bytes which are not of the
   text are moved away or masked.
4. A longer text is searched in the same way, 64 places in each step. After four places which only looked right, if more than 256 bytes are left, the two
   bytes which texts have least are looked for instead: `Pair` of `memchr` picks them among the first sixteen, for 85 cycles. After 64 wrong places, and one more for each 128
   bytes, `memchr::memmem` takes the rest, so the work never grows with the product of the lengths. On x86-64, where it has vectors of 32 bytes, it
   takes the rest from 8,192 bytes on.
5. Nothing is prepared. `WhereStrContains`, `StrFinder`, `StrFinderNew`, `StrFinderFind`, the entries `align_rt_str_finder_*` and the switch
   `ALIGN_NEEDLE_HOIST` are gone. A `where` with `contains` is one like all others: in kernels of `par_map`, for any needle, and in loops written
   by hand.

## What others do

- Rust's `contains` looks for [the first and the last byte](https://github.com/rust-lang/rust/blob/60bd449fba2f480ef5cb27cf3acc80dbcadc2b11/library/core/src/str/pattern.rs#L1941-L1975)
  of needles of up to 32 bytes, after W. Muła. Texts shorter than a block and the needle are searched byte by byte, and `find` never uses it.
- Go reads eight bytes from a short text when [they do not cross a page](https://github.com/golang/go/blob/371ba8d4f3f1af045923d00f53984f48568b7818/src/internal/bytealg/equal_amd64.s#L132-L162),
  and otherwise the eight bytes which end with it.
- `memchr` ranks bytes by how often they occur and looks for [the two rarest](https://github.com/BurntSushi/memchr/blob/9a179612d1a534ccd33546b9b21b44cc4ab3dfa6/src/arch/all/packedpair/mod.rs#L149-L199)
  of the needle. To rank them first costs more than most short searches.

## Closure

| Cell | Owner |
| --- | --- |
| Each length up to 130, at each address modulo 16, with needles which begin before the text or end behind it | `short_texts_agree_with_a_scan_at_each_place_in_memory` |
| Texts and needles at both edges of a page whose neighbors cannot be read | `texts_at_the_edge_of_a_page` |
| Rare bytes, the search which takes the rest, up to 20,000 bytes | `long_texts_agree_with_a_scan` |
| NEON and SSE2 against bytes | `blocks_agree_with_their_form_without_vectors`, `a_look_at_64_bytes_marks_each_needle` |
| Null, negative and empty | `str_predicates_match_byte_semantics`, `str_search_simd_matches_scalar_oracle` |
| Pipelines, with needles of all kinds | `where_contains.rs`, `par_map_after_string_contains_filter_uses_stable_compaction` |
| Registry, exports | `runtime_abi_registry_matches_checked_in_declaration_golden`, `scripts/test-runtime-abi-exports.sh` |
| The manifest of a unit without the switch, version 5 | `golden_vector_semantic_to_byte`, `golden_vector_byte_to_semantic` |

Three wrong bounds were tried: the second load always sixteen behind the first, one place too many in a short text, and one behind the end of a long
one. The tests found each. The tests of the runtime pass on emulated x86-64; it was not timed.

## Measured

Apple M1, cycles for one text, mean over three to nine needles of 1 to 77 bytes, 4,000 different texts:

| Texts | Prepared | `contains` before | `contains` now | `find` now | Rust `contains` | Rust `find` |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Words of source text | 27 | 31 | 14 | 13 | 33 | 87 |
| Lines of source text | 34 | 61 | 20 | 19 | 45 | 189 |
| 1 to 12 letters | 30 | 31 | 12 | 11 | 47 | 60 |
| 65 to 128 bytes | 34 | 192 | 29 | 27 | 72 | 459 |
| 129 to 256 bytes | 46 | 219 | 42 | 40 | 117 | 624 |
| 257 to 1,024 bytes | 94 | 300 | 95 | 94 | 272 | 1,276 |
| 2 to 8 KB | 486 | 807 | 461 | 460 | 1,234 | 5,872 |

- With 16 texts, which the predictor of branches learns, "Prepared" takes 23 to 507 cycles, and now it is 10 to 388.
- `texts_contains` of the small programs: 1.8 and 3.4 times Rust's time, now 0.6 and 1.0. `text_find_word`: 0.43 and 0.36, now 0.11 and 0.29.
- A loop which cuts short lines at `,`, `, ` or `::=` with `find`: 28 to 22 cycles for each field. In 100 bytes of numbers which are always the
  same it is 16 % slower (`text_numbers_split`): the branches which are gone were learned there.
- A needle of 77 bytes with nothing rare in its first sixteen takes 185 cycles in texts of up to 1 KB and 810 in those of up to 8 KB. The prepared
  searcher took 91 and 552, and the search without one 2,150 and 2,610.
- Real programs give the same output. `--select-tests` 1.3 % fewer cycles, `--index` 0.8 % more with 1.2 % fewer instructions, the others within
  their noise. Their size is the same.
- The compiler, its tests and the benchmark of the preparation have 900 lines less.

## Tried and left

- `memchr`'s ranking before every search of a longer text: 80 cycles more for each, so up to twice the time for 257 to 1,024 bytes.
- No ranking, `memmem` after eight wrong places: 1 to 2 cycles less for lines, but 1,264 instead of 810 cycles for the long needle above.
- The place of a needle of one or two bytes by a fold over the four blocks. LLVM kept a loop over arrays in the frame, and `--index` had 5 % more
  instructions. One word with a bit for each of the 64 places needs neither, and all cases got 4 to 14 % faster.
- One load of 64 bytes for texts which end before the page does. It would save about six cycles of waiting in chains of `find`, but it touches
  granules of tagged memory which belong to others.

- `memmem` after 8 KB also on AArch64, looked at once more on 2027-01-01: on an Apple M1 a text of 4 to 256 KB takes 24 to 30 ns for each KB, with
  the needle at the end and without one, and `memmem` 31 to 35. So that bound stays one of x86-64, whose vectors are larger there.

## Left

`split` with separators of more than one byte and the search for one of several texts still use `memchr::memmem` for each.

## Review

One independent reader compared six million searches at the edges of pages and 3.7 million short ones with a plain scan, on both architectures,
and 400 calls of the entries with those before. All agreed. The tests pass again on both after the corrections.

| Finding | Correction |
| --- | --- |
| A needle whose first and last byte are the same took up to 14 times as long as before in a text with a run of that byte. `" = "`, `" as "`, `" && "` and `"    pub "` in lines of source text: 68 cycles before this plan, 103 with it | The second half of rule 1, now 48. In 65 to 128 bytes 78, 181, now 58; in 257 to 1,024 bytes 150, 268, 135. The other needles take 0 to 2 cycles more |
| The two rare bytes were chosen only after all places of the block, not after four, and not in the last 256 bytes | They are chosen at the fourth. Rule 4 says the rest |
| Documents 10, 13 and 17 and two comments named what is gone; a comment miscounted the exports | Corrected |

To compare both bytes before the search costs each short text 2 to 4 cycles, and so does a second search in the same function, which then needs more
registers. So they are compared at the first wrong place, and the second search is a function of its own.
