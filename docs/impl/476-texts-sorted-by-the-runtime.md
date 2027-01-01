# Texts sorted by the runtime

Second part of candidate 4 of the [survey](468-survey-of-generated-code.md#4-sorting): `sort()` of `str`.
Floats and `sort_by_key` followed with [plan 478](478-elements-sorted-by-keys.md).

Every comparison of two texts read both headers, called `memcmp` and branched on the answer, which nobody can foresee:
17 of them for each of 100,000 texts, 680 cycles. Rust, which compares the same way but merges without a branch, takes 340.

## Rule

`xs.sort()` of texts collects the views as before and calls `align_rt_sort_str(data, count)`, which sorts them in place:

| Input | Way | Memory |
| --- | --- | --- |
| Every text smaller than the one before it | Turned round | None |
| Up to 12 texts | Compared (`sort_by` of Rust, an insertion sort here) | None |
| Nearly in order | Texts out of order are taken out, sorted and put back, as [whole numbers](474-integers-sorted-by-the-runtime.md) are, but only a text next to its place is put there at once. It gives up behind one text in eight, or if half is taken out | 16 bytes for each text, and up to 8 more for those taken out; of the stack up to 32 texts |
| The rest | By the next eight bytes, below | 16 bytes for each text; of the stack up to 32 texts |
| `2^32` texts or more, no memory | Compared | What `sort_by` of Rust takes |

1. The bytes which all texts share are skipped.
2. The next eight bytes of each text are read once, as a number whose highest byte is the first, with zeros behind the end of
   the text. With it go the number of bytes which are left, 9 for more than eight, and the place of the text: 16 bytes in all.
3. These numbers are sorted by `sort_unstable`. No text is read.
4. The views are put in that order. Each one takes the memory of a number, from behind, and then goes to its place. A bit of its length
   says meanwhile whether it was the same as the one before it.
5. Texts with the same eight bytes and more behind them begin again at 1, eight bytes further. Up to 12 of them are compared
   instead. So are more than half of the texts when that happens the third time. Where each text is the beginning of the next,
   eight more bytes tell one text from the others, and it would go on for as many times as there are texts.

- The number of bytes tells `"a"` from `"a\0"`. Texts with the same number of up to eight bytes are equal.
- The place makes all numbers different, so any sort of them will do. Equal texts may change places, which nobody can tell.

The first bytes as a number are from
[DuckDB](https://github.com/duckdb/duckdb/blob/b9d35b2778576a838489ffd8770f54f8376ae69a/src/include/duckdb/common/sorting/sort_key.hpp#L236-L260),
the place behind the key from
[`sort_by_cached_key`](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/alloc/src/slice.rs#L312-L356)
of Rust, and bytes which are known to be the same are not read again in
[LLVM](https://github.com/llvm/llvm-project/blob/1ab49a973e210e97d61e5db6557180dcb92c3e98/llvm/lib/MC/StringTableBuilder.cpp#L94-L127)
either, which goes on one byte at a time.

| Cell | Owner |
| --- | --- |
| Texts which share many bytes, all or most of them, end within eight, hold zeros, begin each other or are all the same; lengths around each threshold; input in order, nearly, falling, with a new end or beginning, with far ones swapped, of two lists; no memory from the first to the fourth request on; every view is still there; a null address of an empty text, a negative length | `sort_texts::tests::texts_are_sorted_in_every_way` |
| 3,000 texts, each the beginning of the next, on a small stack | `sort_texts::tests::beginnings_of_one_text_need_no_deep_stack` |
| Nearly ordered input of every kind | `sort_ints::tests::integers_are_sorted_in_every_way`, which has the same walk |
| The program calls the runtime, copies no text and frees nothing | `string_sort_mir_keeps_shallow_storage` |
| Order in whole programs and over units, lifetimes of the texts | `sort_strings`, `ord_str` |
| Symbol, declaration and effects | `scripts/test-runtime-abi-exports.sh`, golden of the declarations |

## Measured

Apple M1, cycles for one text. `sort_words` of the benchmark sorts one input again and again, which the branch predictor
learns:

| Texts | Before | Now | Rust, `sort` |
| ---: | ---: | ---: | ---: |
| 16 | 91 | 40 | 62 |
| 1,000 | 366 | 39 | 157 |
| 100,000 | 676 | 91 | 337 |

A program of its own around the function, with new input in each call, nanoseconds for one text (3.2 cycles). "Before" is the
merge sort of a compiled program. For 8 / 32 / 1,000 / 100,000 texts:

| Texts | Before | Rust, `sort` | Now |
| --- | ---: | ---: | ---: |
| 4 to 12 random letters | 39 / 63 / 117 / 200 | 22 / 31 / 52 / 79 | 29 / 25 / 22 / 27 |
| 20 different words | 26 / 49 / 80 / 112 | 14 / 25 / 27 / 23 | 18 / 21 / 17 / 21 |
| Names of tensors | 26 / 50 / 115 / 204 | 16 / 24 / 53 / 83 | 20 / 21 / 25 / 43 |
| URLs of 20 hosts | 28 / 55 / 122 / 232 | 17 / 30 / 65 / 99 | 21 / 31 / 37 / 66 |
| URLs of one host, and one in 1,000 which is none | 28 / 54 / 119 / 227 | 17 / 26 / 51 / 85 | 21 / 22 / 39 / 51 |
| 60 of 100 URLs of one host | 28 / 54 / 112 / 206 | 17 / 27 / 49 / 86 | 22 / 28 / 35 / 50 |
| The same 40 bytes, then a number | 30 / 59 / 133 / 244 | 18 / 29 / 59 / 99 | 25 / 23 / 23 / 48 |
| 32 hexadecimal digits | 26 / 49 / 107 / 196 | 16 / 23 / 35 / 51 | 20 / 17 / 16 / 21 |
| 300 equal bytes, then one of 100 numbers | 72 / 114 / 228 / 616 | 39 / 63 / 136 / 217 | 45 / 62 / 53 / 62 |
| 0 to 199 times the same letter | 35 / **64** / 122 / 190 | 22 / 40 / 77 / 56 | 28 / **82** / 112 / 102 |
| 0 to 299 times 16 letters of one text | 217 / 523 / 921 / – | 163 / 353 / 813 / – | 189 / 387 / 834 / – |

Input in some order, for 32 / 1,000 / 100,000 texts:

| Texts | Before | Rust, `sort` | Now |
| --- | ---: | ---: | ---: |
| Letters in order | 7.1 / 6.5 / 7.5 | 4.4 / 4.1 / 4.9 | 5.6 / 5.4 / 6.5 |
| 1 % swapped with their neighbour | 12 / 14 / 18 | 12 / 22 / 73 | 6.9 / 6.8 / 8.5 |
| Falling | 7.2 / 6.5 / 8.7 | 4.6 / 4.3 / 5.2 | 5.6 / 5.6 / 6.6 |
| One new text at the end | 17 / 23 / 29 | 9.1 / 8.3 / 8.4 | 8.3 / 5.7 / 6.6 |
| The last 2 % anew | 17 / 27 / 35 | 9.2 / 13 / 17 | 8.3 / 8.5 / 9.6 |
| Two lists in order | 37 / 27 / 32 | 13 / 13 / 16 | 19 / 17 / 17 |
| URLs in order | 9.9 / 10 / 10 | 6.7 / 6.8 / 5.8 | 8.1 / 8.7 / 6.0 |
| 1 % swapped | 17 / 18 / 24 | 16 / 28 / 94 | 10 / 11 / 14 |
| Falling | 9.9 / 10 / 10 | 6.8 / 7.1 / 6.0 | 8.2 / 9.3 / 6.5 |
| One new URL at the end | 22 / 28 / 30 | 13 / 12 / 12 | 11 / 8.9 / 6.1 |
| The last 2 % anew | 22 / 32 / 37 | 13 / 18 / 27 | 11 / 12 / 10 |
| Two lists in order | 34 / 31 / 38 | 21 / 22 / 26 | 21 / 21 / 18 |
| Four | 38 / 35 / **49** | 21 / 34 / 49 | 29 / 35 / **54** |

Slower than before are 9 to 100 texts of the same letter, by up to 1.5 times, and URLs in four lists: 1,000 by 1.2 times and
100,000 by 1.4, 1.1 in another run.

With [plan 482](482-sort-by-without-merges.md#review) the views and the numbers share their memory, 16 bytes for each text where it was
32 to 61. Nearly ordered numbers are not mended any more. Everything takes the same time or up to 6 % less, but four lists take longer
from 100,000 texts on, 17 → 21 ns, and 23 → 30 with a million.

The code of one sort shrinks from 2,364 to 228 bytes. align-llm is 1.9 KB larger and align-pipeline 0.2 KB. A build of align-llm
takes the same number of instructions. The outputs of the real programs are the same. None of the timed ones spends a
visible part in sorting texts. Not measured: x86-64 and Linux.

## Review

One inspection of the commits `d28c0084` and `95d785df`: seven findings, all valid, no wrong result in 60,000 random sorts and
nothing wrong in memory safety. Two concern [plan 474](474-integers-sorted-by-the-runtime.md#review).

| Finding | Fix |
| --- | --- |
| Falling texts were 1.3 to 4.7 times slower than before, and the table said faster: its "Before" was a model without the short cut of [plan 304](304-library-and-compiler-costs.md) | They are turned round; "Before" is a compiled program |
| Nearly ordered texts were slower in more cases than stated: one swap in 128 or more, 1 % in 100,000 (60 → 100 cycles), two lists | The walk of plan 474, for every length |
| One text without the common beginning made all others compared: 30 → 133 ns | Only the second time that most stay the same without a common beginning |
| Memory is 48 bytes and not 32 for some input; "no text is looked at more than `log2(count)` times" is wrong; "Floats, texts, … sort as before" in plan 474 | Corrected |
| The tests let all requests for memory fail, never a later one alone | From each of the first four on |

One inspection of the commit `8ec6aec0`, which changed both plans after the first one: six findings, all valid. Nothing was lost
or in the wrong order in 151,641 sorts with an address sanitizer, and in 3.6 million where requests for memory fail.

| Finding | Fix |
| --- | --- |
| **Texts of which each is the beginning of the next used as much stack as there are texts: a program with 50,000 of them died** | At the third time that most texts stay the same, they are compared |
| The same input took up to 2.8 times as long as the merge sort before | The same |
| Lists of whole numbers in order: slower than stated and than before | [Plan 474](474-integers-sorted-by-the-runtime.md#review) |
| More kinds of input than stated are slower than before | Listed in both plans |
| Memory, the places an element is moved at once, limits | Corrected in both plans |
| No test reached the deep stack | `beginnings_of_one_text_need_no_deep_stack` |

## Rejected

- Going on four or six times while most texts stay the same: no input gains more than 5 %, and texts of the same letter take
  1.2 times as long.
- Counting on the first eight bytes for 8 texts or fewer: 80 cycles in place of 60.

## Left

- Lists which fall behind others. Rust turns them round without reading the texts again.
