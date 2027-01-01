# One table for groups of texts

`group_by` over a key of texts, `dict_encode` and `agg` ask for each row: which number has this text. A scan of up to four known texts came
first, then a `HashMap` of the standard library with the hash of each text, and `dict_encode` had a third way with 256 places. The
bound of four was measured on a Ryzen 9 with keys which came in turn.

On an Apple M1 the scan gained only for one text. With two to four in random order it was the slowest way of all, because no processor can
foresee which comparison will be the right one: 39 to 57 cycles for a row, and 17 to 22 with the map alone.

Now `text_table.rs` numbers all texts, in the same order as before.

## Rule

1. A text of up to 16 bytes is its first eight bytes, its last eight and its length. These are in the slot, so such a text is compared
   without its memory, and without a branch on its length behind the first one.
2. A slot of a longer text has its address and its length. Up to 96 bytes it is hashed and compared in steps of 16 bytes in the loop itself. Above
   that `wyhash` and `memcmp` are called.
3. Seven slots are a bucket with one word of marks, a byte for each. The word says in one step which slot may have the text, so nothing has to be
   foreseen. The highest bit of a mark is always set: the step may show a wrong slot, but never a free one and none behind the last.
4. Four buckets are on the stack. A column of up to 16 texts takes no memory. At most four of seven slots are used. A table which is full grows to
   what the whole column needs if its rest is like its beginning, but by two times at least and by sixteen at most, and above 65,536 buckets, which are 11 MiB, by two. So a wrong guess never costs more than that.
5. A loop for short texts and one for those up to 96 bytes call nothing, so all their values stay in registers. A new text leaves the loop, and a
   text of the other kind.
6. As long as each text is that of the first row, only these two are compared. Many columns have one text alone.
7. What a caller sees is unchanged: numbers by the first row, the view of the first row, nothing written behind `cap`, -1 if there are more, every
   header without an address or a length is the empty text. `align_rt_group_multi_cols` still refuses a broken header before it gives anything away.

The place of a text is used by nobody else and no caller can see it. So it needs no agreement with another part, as the names of JSON fields do
between the compiler and the runtime, and it is not a second hash of the language. `hash64`, `hash128` and the names of JSON fields keep `wyhash`, and
so do texts of more than 96 bytes here. Up to 96 it is the step of `wyhash`, a product folded, without its seed and its finish.

## What others do

- [hashbrown](https://github.com/rust-lang/hashbrown/blob/b904f429334da7da91aa10e3cabf43889e3cfc11/src/control/group/generic.rs#L97-L111), which is the
  `HashMap` of Rust, and [Abseil](https://github.com/abseil/abseil-cpp/blob/9f7cf656b81f6be9abea2b2c88a723248fbfd0da/absl/container/internal/hashtable_control_bytes.h#L425-L450)
  find a mark by the same subtraction, and say as well that it may show a wrong one. Their marks are in an array of their own. Here they lie
  before their slots, in the same lines of the cache.
- [DuckDB](https://github.com/duckdb/duckdb/blob/cab8beba77501f2ee5cd8e2ec3f6f1ce09fee244/src/include/duckdb/common/types/string_type.hpp#L36-L60) keeps texts
  of up to 12 bytes inside of their header, in every column.

## Closure

| Cell | Owner |
| --- | --- |
| Numbers and order for every length from 0 to 34, around 48 and 96 and for 200, texts which differ in one byte at each place, a table which grows, `room` at its limits | `text_table::tests::texts_get_the_numbers_of_a_map` |
| Headers without an address or with a negative length | `every_header_without_bytes_is_the_empty_text` |
| A mark never shows a free slot or one behind the last | `a_mark_is_found_in_taken_slots_alone` |
| `sum` over columns beside a list, `cap` one too small, enough, and one more; nothing behind it | `group_str_matches_a_map` |
| `dict_encode`: each capacity, the first address of a text, rows which are not aligned | `dict_encode_str_stops_at_each_capacity_in_order`, `dict_encode_str_promotion_preserves_prefixes` |
| `agg` over records and over columns, broken headers | `group_multi_*`, `borrowed_keys_compare_bytes_and_reject_malformed_headers_atomically` |
| Cost of a row | `group_str_probe`, by hand |

## Measured

Apple M1, cycles for a row, keys in random order. Before is the merge of #1497.

| Bytes of a key, rows, kinds | `sum` before | Now | `agg` of four before | Now | `dict_encode` before | Now |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 8, 4,000, 1 | 10.0 | 7.8 | 29 | 22 | 8.3 | 8.1 |
| 8, 4,000, 4 | 39 | 10.4 | 29 | 20 | 17 | 9.8 |
| 8, 4,000, 300 | 20 | 13.7 | 33 | 27 | 21 | 13.5 |
| 8, 200,000, 50,000 | 48 | 27 | 68 | 50 | 50 | 28 |
| 3, 4,000, 4 | 57 | 11.7 | 37 | 22 | 21 | 11.0 |
| 15, 4,000, 4 | 53 | 10.4 | 35 | 20 | 20 | 9.8 |
| 24, 4,000, 4 | 45 | 16.7 | 31 | 26 | 18 | 16 |
| 40, 4,000, 16 | 26 | 22 | 36 | 31 | 26 | 22 |
| 5 to 38, 4,000, 300 | 30 | 23 | 48 | 44 | 36 | 25 |
| 8, 16, 4 | 22 | 14 | 52 | 41 | 16 | 15 |
| 24, 16, 4 | 23 | 20 | 48 | 44 | 18 | 20 |
| 40, 16, 4 | 21 | 24 | 57 | 47 | 22 | 25 |
| 120, 4,000, 1 | 16 | 14 | 56 | 28 | 15 | 14 |
| 120, 4,000, 16 | 46 | 49 | 56 | 55 | 40 | 49 |
| 120, 200,000, 50,000 | 108 | 114 | 146 | 151 | 113 | 122 |

Columns in which every text is another one:

| Bytes of a key, rows | `sum` before | Now | `agg` before | Now | `dict_encode` before | Now |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 8, 16 | 37 | 25 | 50 | 58 | 63 | 26 |
| 8, 100 | 23 | 25 | 43 | 46 | 27 | 25 |
| 8, 1,000 | 21 | 26 | 37 | 48 | 24 | 27 |
| 8, 4,000 | 48 | 26 | 70 | 50 | 52 | 27 |
| 40, 1,000 | 26 | 34 | 41 | 55 | 28 | 36 |
| 40, 4,000 | 53 | 33 | 75 | 58 | 57 | 34 |
| 40, 200,000 | 70 | 70 | 106 | 137 | 72 | 75 |
| 120, 1,000 | 37 | 56 | 53 | 79 | 39 | 59 |
| 120, 200,000 | 86 | 137 | 122 | 194 | 89 | 144 |

Slower are some inputs of 16 rows, by up to 20 %: with keys of 40 bytes and more, and `agg` if all texts are different. Then keys of more than 96 bytes in which a few texts come again, by up to
23 %, and columns of about 1,000 rows which are all different, by 10 to 50 %: the map had room for 1,024 from the start. The worst is a long column of long texts which
are all different, 1.3 times for 40 bytes with `agg` and 1.6 times for 120: a table which grows has to read them again, because their slots have no room for a hash. x86-64 was not measured.
The code is plain Rust without vectors, so there is no form for a processor which could be missing.

`soa_group_texts` in [`bench/areas`](../../bench/areas/README.md) groups 4,000 words of which most are different: 54 cycles before, 40 now,
217 for a `HashMap` in Rust.

## Tried and left

- Slots one after the other, as in the table of `group_by` over numbers. 9.5 cycles for a few short keys, but 33 instead of 17 for 2,000: how far a
  search goes cannot be foreseen.
- Rows in groups of 64, with a loop each for the names, the search and the values. 13 to 19 cycles, and no better for long texts.
- A hash in the slot of a long text, and its address in the array of results. 27 instead of 16 cycles: each comparison waits for two reads in a row.
- Steps of 16 bytes also above 96 bytes. Slower from 128 bytes on. Only for longer texts a call pays: 64 is worse for 96 bytes.
- Twice or four times the buckets in a table which grows. With few kinds it is the same. If most texts are different, twice costs 63 cycles a row in
  `soa_group_texts`, which is more than the map, and four times 44.
- `wyhash` with a shorter way for up to 16 bytes. 10 % faster there and 5 to 10 % slower above, and the table does not need it any more. The names
  of JSON fields might.

## Left

- The bound of the integer keys and their two tables were not looked at.
- Texts of more than 96 bytes of which most are different.
