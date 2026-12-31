# Elements sorted by keys, and floats

Last part of candidate 4 of the [survey](468-survey-of-generated-code.md#4-sorting): `sort_by_key`, and `sort()` of floats.
Whole numbers have [plan 474](474-integers-sorted-by-the-runtime.md) and texts [plan 476](476-texts-sorted-by-the-runtime.md).
Only `sort_by(cmp)` keeps the merge sort in the program: when it calls the comparator is promised.

The merge sort moved keys and elements together in every pass, and each step was a branch which nobody can foresee: 160 cycles
for one of 100,000 elements, where Rust takes 70.

## Rule

`xs.sort_by_key(f)` collects the elements, writes `f` of each beside them, once and in order, and calls one of

```text
align_rt_sort_by_int(data, keys, size, count)      i8 to u64 and char, as i64
align_rt_sort_by_float(data, keys, size, count)    f32 and f64, as f64
align_rt_sort_by_text(data, keys, size, count)     str, and views of string
```

`size` is the size of an element. Three functions are enough for all types, since a wider key stands where the narrow one did.
Only `u64` has its highest bit turned over. The elements stay where they are until their order is known:

1. The least key is subtracted, and the lowest bits which all keys share are left out. A float is a whole number first, whose
   order is that of the floats. An `f32` has 29 such bits, a price in quarters more.
2. Behind it goes the place of the element, both in one number of 64 bits. No two are the same, so any sort of them is stable.
   If the last bits of the key find no room, keys which are the same without them are sorted again by them. That is seldom, unless
   one key is far from all others.
3. These numbers are mended if they are nearly in order, moved byte by byte, or compared, as
   [whole numbers](474-integers-sorted-by-the-runtime.md) are. Only the bytes of the key are moved by.
4. Each element is copied once to where it belongs, and all are copied back.

| Input | Way |
| --- | --- |
| In order | Nothing is done |
| Every key smaller than the one before | The elements change places |
| Up to 20 keys | Insertion of pairs of a key and a place |
| 512 or more, of which a sample shows less than 1,024 different ones and at most every second different, over more than two bytes | Counted, below |
| Texts | As [texts](476-texts-sorted-by-the-runtime.md), with the place behind each. It decides where they are equal |
| Floats with a NaN among them | The merge sort of the program before, over pairs of a key and a place. NaN stands neither before nor behind anything, so what comes out depends on which are compared |

- Prices or numbers of groups are few different values which are spread over eight bytes. A pass for each byte would wait for the
  counter which the step before has moved: 18 ns for one of 100,000 records, where Rust takes 12. They are found in a table of 4,096
  slots instead. How often each occurs tells where its elements begin, and one pass puts every place there: 5.7 ns. More than 32
  steps for one key, or more than 1,024 different ones, and the keys are put back and sorted as above.
- `sort()` of floats turns the bits below the sign over for what is below zero, sorts whole numbers of that width and turns them
  back. The two zeros are equal, and everybody can tell them apart. If there are both, one bit for each zero says which one it was, and
  they are written again in that order at the end.
- Memory: the keys, 8 or 16 bytes for each element and the elements once more. With texts as keys it is 72 bytes for each element
  and with a NaN 40, where the merge sort took 40 and 24. The stack holds up to 2 KiB of that, and the table takes 50 KiB of it. The
  program ends if there is none, as it did.
- The element is moved as bytes. For the sizes 1, 2, 4, 8, 16, 24, 32, 40, 48 and 64 no copy is a call.

The switch `ALIGN_SORT_ADAPTIVE` and `bench/adaptive_sort`, which compared the merge sort with and without it, are gone: nothing is
left to switch.

The place behind the key is from [`sort_by_cached_key`](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/alloc/src/slice.rs#L312-L356)
of Rust, which sorts pairs of both and swaps the elements afterwards. The numbers for floats are those of
[DuckDB](https://github.com/duckdb/duckdb/blob/b9d35b2778576a838489ffd8770f54f8376ae69a/src/include/duckdb/common/radix.hpp#L49-L125).

## Closure

| Cell | Owner |
| --- | --- |
| Whole numbers: lengths around each threshold, ranges of 0 to 64 bits with and without room for the place, lowest bits which are the same, the ends of `i64`, elements of 1, 2, 4, 8, 12, 16, 24, 32, 48, 64 and 72 bytes, input in no order, in order, falling, both nearly, given up half-way, of few different values, of two lists; null addresses and negative lengths | `sort_keys::tests::elements_are_sorted_by_whole_numbers` |
| One or three keys far from all others, for elements of 40 bytes, with equal ones among them, so that thousands of keys are the same in all bits which find room | `a_far_key_leaves_no_room_for_the_places` |
| 1 to 1,500 different keys, too many which a sample does not see, and keys which all want one slot | `keys_which_come_again_are_counted` |
| Floats of both widths, with both zeros, as keys and alone | `elements_are_sorted_by_floats` |
| Texts as keys which are equal, begin each other or are empty | `elements_are_sorted_by_texts` |
| No memory for the faster ways | `small_elements_need_no_memory` |
| Each type of key meets its function and gives what `sort_by` gives with the same comparison, also with NaN; for elements of 8 and 24 bytes; the program allocates the result, the keys and what owns their bytes | `elements_are_sorted_by_keys_of_every_type` |
| A key is computed once for each element, in order, also of one and of none; captures, effects and early exits | `sort_adaptive`, `sort_by_key`, `sort_records` |
| `string` keys are freed once on every way | `sort_owned_keys` |
| Results which take the memory of their source, a key which is the element, regions | `buffer_donate`, `owned_temporaries` |
| Symbols, arguments, declarations and effects | `scripts/test-runtime-abi-exports.sh`, golden of the declarations, `runtime_abi` and `runtime_key` tests |
| `sort_by` is as before | `sort_comparator`, `sort_merge` |

60,000 random sorts three times gave the same as the programs before, of elements of 3, 8, 16, 24, 32, 40, 48, 56, 64 and 72 bytes, by
whole numbers, floats and texts, and of `f32` and `f64` alone.

## Measured

Apple M1, nanoseconds for one element, for 16 / 100 / 1,000 / 100,000 elements, with new input in each call and the work which writes
the keys. "Before" is the merge sort of a compiled program:

| Elements and keys | Before | Rust, `sort_by_key` | Now |
| --- | ---: | ---: | ---: |
| Positions, by `i64` below a million | 12 / 18 / 29 / 51 | 12 / 12 / 15 / 23 | 11 / 8.0 / 5.5 / 5.1 |
| By times in milliseconds, of a year | 12 / 18 / 28 / 52 | 11 / 12 / 15 / 23 | 11 / 8.0 / 7.5 / 6.8 |
| By 63 random bits | 13 / 18 / 28 / 52 | 13 / 12 / 16 / 23 | 12 / 9.3 / 10 / 8.4 |
| By 300 different numbers of 63 bits | 12 / 18 / 28 / 37 | 12 / 12 / 15 / 10 | 11 / 11 / 11 / 4.2 |
| By three | 11 / 13 / 14 / 22 | 10 / **5.2 / 3.3 / 2.8** | 10 / 9.3 / 5.2 / 4.6 |
| By `f64` | 13 / 20 / 36 / 64 | 14 / 14 / 18 / 24 | 11 / 9.6 / 11 / 11 |
| By 1,000 prices with one decimal | 13 / 21 / 36 / 51 | 13 / 14 / 17 / 12 | 11 / 8.5 / 14 / 9.8 |
| By `f32` | 14 / 21 / 35 / 65 | 14 / 14 / 17 / 25 | 12 / 9.7 / 11 / 11 |
| Records of 24 bytes, by `i64` below a million | 13 / 19 / 32 / 59 | 12 / 13 / 17 / 26 | 13 / 9.0 / 6.2 / 7.1 |
| Records of 64 bytes, by the same | 15 / 23 / 40 / 69 | 14 / 18 / 25 / 45 | 16 / 13 / 15 / 18 |
| By numbers below a million, and one `i64::MAX` | 12 / 18 / 31 / 54 | 13 / 13 / 17 / 24 | 12 / 9.8 / 14 / 21 |
| `f64` alone | 12 / 19 / 33 / 61 | 11 / 9.6 / 11 / 15 | 10 / 7.5 / 8.7 / 10 |
| `f32` alone | 11 / 19 / 33 / 61 | 10 / 9.9 / 11 / 14 | 9.6 / 7.1 / 6.5 / 5.6 |

Positions by texts, for 16 / 100 / 1,000 / 50,000:

| Texts | Before | Rust, `sort_by_key` | Now |
| --- | ---: | ---: | ---: |
| Paths | 41 / 80 / 130 / 224 | 37 / 48 / 66 / 102 | 34 / 26 / 37 / 50 |
| 4 to 12 random letters | 41 / 84 / 124 / 196 | 40 / 56 / 77 / 115 | 35 / 26 / 28 / 30 |
| 20 different words | 36 / 68 / 84 / 115 | 33 / 52 / 36 / 32 | 32 / 21 / 20 / 25 |

Input in some order, for 32 / 1,000 / 100,000 elements, positions by `i64` below a million, and `f64` alone:

| Input | Before | Rust | Now |
| --- | ---: | ---: | ---: |
| In order | 2.2 / 1.0 / 0.9 | 1.5 / 0.9 / 0.8 | 2.2 / 1.0 / 0.9 |
| Falling, with equal ones | 2.2 / 4.8 / 17 | 1.3 / 2.1 / 17 | 2.0 / 1.7 / 3.1 |
| 1 % swapped with their neighbour | 2.9 / 3.1 / 5.4 | 3.9 / 8.2 / 21 | **3.6** / 2.6 / 2.7 |
| 1 % swapped with a far one | 3.8 / 5.6 / 12 | 5.0 / 16 / 17 | **6.0** / 4.3 / 4.1 |
| The last 2 % anew | 3.4 / 4.3 / 7.0 | 4.0 / 4.9 / 5.4 | **4.8** / 2.9 / 3.0 |
| Two lists whose elements take turns | 4.5 / 3.8 / 7.3 | 4.9 / 4.9 / 4.8 | **6.1 / 5.5** / 5.8 |
| `f64` in order | 1.8 / 3.3 / 6.2 | 1.2 / 1.0 / 0.9 | **2.1** / 1.2 / 1.2 |
| Falling | 8.1 / 7.9 / 9.8 | 1.3 / 1.1 / 1.1 | 2.1 / 1.5 / 1.5 |
| The last 2 % anew | 2.3 / 3.9 / 7.0 | 6.2 / 10 / 15 | **4.2** / 2.7 / 2.8 |
| Two lists | 3.5 / 3.4 / 6.1 | 5.8 / 9.3 / 15 | **5.7 / 5.3** / 5.3 |

Short input which falls, without equal ones, for 4 / 8 / 16 / 20 elements:

| Elements and keys | Before | Rust | Now |
| --- | ---: | ---: | ---: |
| Positions, by `i64` | 11 / 6.1 / 3.7 / 3.0 | 4.7 / 5.1 / 7.2 / 8.5 | 9.5 / 4.3 / 2.6 / 2.5 |
| Records of 64 bytes, by `i64` | 14 / 7.9 / 5.4 / 4.6 | 13 / 9.8 / 12 / 13 | 16 / 9.8 / 6.3 / 5.0 |
| Positions, by texts | 21 / 12 / 8.8 / 8.8 | 12 / 18 / 37 / 47 | 16 / 10 / 7.3 / 7.2 |

Slower than before are

- 32 elements which are nearly in order, by 1 to 3 ns for each, and lists whose elements take turns;
- up to 16 records of 64 bytes by a quarter at most, and 16 numbers which are in order already, 2.9 to 3.9 ns: their keys are
  written first;
- 128 to 1,000 keys of 63 bits with a new last tenth, 5.5 to 7.5 ns;
- 16 texts which eight bytes do not tell apart, by a tenth to a quarter;
- up to 12 texts in order which share 24 bytes or more, 4.1 to 6.5 ns, and up to 12 which share 60, by a tenth;
- floats in order with a NaN among them, 100,000 from 9 to 19 ns, and four floats with a `-0.0`, 13 to 20 ns.

In programs (cycles for one element with the work which makes the input, some hundred different values, `bench/areas`): `f64` 1,000
from 94 to 27 and 100,000 from 111 to 18, 0.8 and 1.2 of Rust; records of 16 bytes by `i64` 1,000 from 80 to 17 and 100,000 from 117
to 13, half of Rust; the words of the benchmark by their trimmed text 1,000 from 376 to 54, a seventh. The same 16 numbers again and
again, which the branch predictor learns, take 18 in place of 15.

The code of one sort of records by `i64` shrinks from 2,936 to 420 bytes, by texts from 2,628 to 220, of floats from 824 to 112. A
program gets the runtime's sorts once: align-llm grows by 57 KB, 1.2 %, align-pipeline by 0.5 %. The outputs of the real programs
are the same. A build of align-llm takes 265.9 G instructions, 269.4 before. Not measured: x86-64 and Linux.

## Rejected

- Replacing few different keys by their ranks and moving by the bytes of those: 11.5 ns, and 5.7 with one pass over all ranks. The high
  byte of a rank has two values, so its pass waits for its counters again.

## Review

One inspection of the commit `c25bdbc8`: eight findings, all valid, no wrong result in 1.4 million random sorts, 206,000 of them under
the address sanitizer.

| Finding | Fix |
| --- | --- |
| Up to 20 falling keys took every step of the insertion, 3.0 → 7.9 ns, and 1,000 falling records of 64 bytes were copied twice, 2.7 → 8.4 | Order is looked for first, and falling elements change places: 2.6 and 3.0 |
| 9 to 16 texts whose first eight bytes are the same were slower, up to 1.7 times | Up to 12 are compared directly, by the words of [plan 479](479-first-bytes-and-ends-of-texts.md); 16 are left as above |
| One key far from the others made 100,000 of them seven times slower, since groups of thousands were compared | Such a group is moved by the bits which found no room: 40 → 22 ns, as Rust |
| The memory for texts and for NaN was not what the text said | Said above |
| `sort_merge` reached the merge sort no more, since its programs call the runtime now | They call `sort_by` |
| No unit test failed without the second sort of keys which find no room | `a_far_key_leaves_no_room_for_the_places` |
| `sort()` of floats made a second exclusive reference and then used the first | One comes from the other |
| Five statements in documents and tests about the merge sort, and the version of a manifest | Corrected |

One inspection of the commit `062f83bc` with these fixes: no wrong order in 75,000 rounds, 15,000 of them under the address sanitizer.

| Finding | Fix |
| --- | --- |
| Texts which share more than 32 bytes, and texts in order which share 24, were sorted slower than before the fix, up to 1.8 times: the comparison by words was in every loop of the sort and took its registers | Up to 32 bytes are compared behind a call, longer ones by `memcmp` as before. 12 keys which share 34 bytes 41 → 35 ns, 100 texts in order 7.8 → 6.3 |
| More than `2^32` elements with one key far from the others would get a wrong order, since the last bits of the key find no room behind the place either | Those are compared. Not tested: it takes more than 64 GB |
| A row for one far key held the numbers of keys without one | Measured again with exactly one |
| Elements of 40 bytes were claimed for the wrong test | Corrected |
