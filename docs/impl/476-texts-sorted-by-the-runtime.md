# Texts sorted by the runtime

Second part of candidate 4 of the [survey](468-survey-of-generated-code.md#4-sorting): `sort()` of `str`.
`sort_by_key` and floats keep the merge sort.

Every comparison of two texts read both headers, called `memcmp` and branched on the answer, which nobody can foresee:
17 of them for each of 100,000 texts, 680 cycles. Rust, which compares the same way but merges without a branch, takes 340.

## Rule

`xs.sort()` of texts collects the views as before and calls `align_rt_sort_str(data, count)`, which sorts them in place:

| Input | Way | Memory |
| --- | --- | --- |
| Up to 8 texts | Compared (`sort_by` of Rust, an insertion sort here) | None |
| In order, or up to 127 texts of which at most `2 + count / 32` are smaller than the one before them | Those few are put in their place, found by halving | None |
| The rest | By the next eight bytes, below | 32 bytes for each text; of the stack up to 32 texts |
| `2^32` texts or more, no memory | Compared | What `sort_by` of Rust takes |

1. The bytes which all texts share are skipped.
2. The next eight bytes of each text are read once, as a number whose highest byte is the first, with zeros behind the end of
   the text. With it go the number of bytes which are left, 9 for more than eight, and the place of the text: 16 bytes in all.
3. These numbers are sorted: nearly ordered ones are mended as [whole numbers](474-integers-sorted-by-the-runtime.md) are,
   others go to `sort_unstable`. No text is read.
4. The views are put in that order.
5. Texts with the same eight bytes and more behind them begin again at 1, eight bytes further. Up to 8 of them are compared
   instead, and so are more than half of the texts: where most stay the same, they would do so for as long as they are. So
   no text is looked at more than `log2(count)` times.

- The number of bytes tells `"a"` from `"a\0"`. Texts with the same number of up to eight bytes are equal.
- The place makes all numbers different, so any sort of them is stable. Nobody can tell equal texts apart, but the order is
  the one of before.
- `ALIGN_SORT_ADAPTIVE=off` still gives the merge sort.

The first bytes as a number are from
[DuckDB](https://github.com/duckdb/duckdb/blob/b9d35b2778576a838489ffd8770f54f8376ae69a/src/include/duckdb/common/sorting/sort_key.hpp#L236-L260),
the place behind the key from
[`sort_by_cached_key`](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/alloc/src/slice.rs#L312-L356)
of Rust, and bytes which are known to be the same are not read again in
[LLVM](https://github.com/llvm/llvm-project/blob/1ab49a973e210e97d61e5db6557180dcb92c3e98/llvm/lib/MC/StringTableBuilder.cpp#L94-L127)
either, which goes on one byte at a time.

`mend` of plan 474 also learned something: a last part in no order, up to an eighth of the elements, is sorted by itself and
merged. New elements at the end of a sorted list are the usual case of that.

| Cell | Owner |
| --- | --- |
| Texts which share many bytes, end within eight, hold zeros, begin each other or are all the same; lengths around each threshold; input in order, nearly, falling, with a new end; equal texts keep their order; no memory; a null address of an empty text, a negative length | `sort_texts::tests::texts_are_sorted_in_every_way` |
| The new end of whole numbers, behind one run and behind two | `sort_ints::tests::integers_are_sorted_in_every_way`, `integers_are_sorted_without_memory` |
| The program calls the runtime, copies no text and frees nothing | `string_sort_mir_keeps_shallow_storage` |
| Order in whole programs and over units, lifetimes of the texts | `sort_strings`, `ord_str` |
| Symbol, declaration and effects | `scripts/test-runtime-abi-exports.sh`, golden of the declarations |

## Measured

Apple M1, cycles for one text. `sort_words` of the benchmark sorts one input again and again, which the branch predictor
learns:

| Texts | Before | Now | Rust, `sort` |
| ---: | ---: | ---: | ---: |
| 16 | 91 | 35 | 62 |
| 1,000 | 366 | 39 | 157 |
| 100,000 | 676 | 91 | 337 |

A program of its own around the function, with new input in each call. "Before" is a model of the merge sort in Rust. For 8 /
32 / 1,000 / 100,000 texts:

| Texts | Before | Rust, `sort` | Now |
| --- | ---: | ---: | ---: |
| 4 to 12 random letters | 70 / 152 / 303 / 536 | 53 / 97 / 167 / 256 | 60 / 75 / 76 / 87 |
| 100 different words | 61 / 122 / 208 / 292 | 43 / 82 / 87 / 73 | 55 / 76 / 66 / 75 |
| Names of tensors | 64 / 115 / 301 / 550 | 47 / 79 / 169 / 268 | 61 / 74 / 95 / 150 |
| URLs | 71 / 128 / 325 / 629 | 51 / 96 / 209 / 313 | 65 / 107 / 141 / 243 |
| The same 40 bytes, then a number | 73 / 142 / 337 / 685 | 54 / 91 / 178 / 286 | 67 / 76 / 90 / 137 |
| 32 hexadecimal digits | 65 / 112 / 276 / 524 | 47 / 74 / 113 / 163 | 60 / 63 / 66 / 76 |
| 300 equal bytes, then one of 100 numbers | 186 / 343 / 670 / 2,126 | 135 / 216 / 442 / 795 | 150 / 214 / 191 / 230 |
| 0 to 199 times the same letter | 88 / **162 / 311** / 618 | 66 / 124 / 230 / 181 | 82 / **201 / 335** / 284 |

Input in some order, for 32 / 1,000 / 100,000 texts:

| Texts | Before | Rust, `sort` | Now |
| --- | ---: | ---: | ---: |
| Letters in order | 14.5 / 14.2 / 18.4 | 14.0 / 13.1 / 15.7 | **17.9 / 17.8 / 21.0** |
| 1 % swapped with their neighbour | 29 / 65 / 133 | 38 / 71 / 233 | 20 / 37 / 31 |
| Falling | 207 / 243 / 318 | 15 / 14 / 177 | 50 / 32 / 31 |
| The last 2 % anew | 49 / 85 / 157 | 41 / 41 / 57 | 24 / 55 / 60 |
| URLs in order | 23 / 29 / 22 | 22 / 23 / 20 | **28** / 30 / 21 |
| 1 % swapped | 44 / 69 / 153 | 52 / 94 / 290 | 30 / **75** / 126 |
| Falling | 152 / 221 / 358 | 22 / 26 / 219 | 79 / 121 / 221 |
| The last 2 % anew | 66 / 93 / 155 | 57 / 59 / 88 | 33 / **111** / 152 |

Slower than before are input in order, by 3 to 6 cycles; URLs which are nearly in order, by up to a fifth around 1,000; and
texts of which each is the beginning of the next, by up to 1.4 times between 16 and 1,000.

Whole numbers in order but for the last 2 %, nanoseconds, for 1,000 / 100,000 / 1,048,576: 6.2 / 11 / 13 with plan 474,
now 2.6 / 2.6 / 2.7. The merge sort before both took 3.5 / 4.7 / 6.2.

The code of one sort shrinks from 2,364 to 228 bytes. align-llm and align-pipeline are as large as before. A build of align-llm
takes the same number of instructions. The outputs of the real programs are the same. None of the timed ones spends a
visible part in sorting texts. Not measured: x86-64 and Linux.

## Rejected

- Going on with the next eight bytes while most texts stay the same, two or three times: up to 1.5 times slower where each text
  begins the next, and no faster for the other inputs.
- Counting on the first eight bytes for 8 texts or fewer: 80 cycles in place of 60.

## Left

- `sort_by_key` with whole numbers and texts as keys: the same pairs of key and place, candidate 4.
- Runs which fall. Rust turns them round without reading the texts again.
