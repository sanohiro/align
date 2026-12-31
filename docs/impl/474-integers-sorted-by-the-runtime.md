# Integers sorted by the runtime

First part of candidate 4 of the [survey](468-survey-of-generated-code.md#4-sorting): `sort()` of whole numbers and `char`.
Texts and `sort_by_key` keep the merge sort.

`sort()` wrote a stable merge sort into each program. Every step of a merge is a branch which nobody can foresee: 90
cycles for one element of 100,000, where Rust takes 12 to 34. Equal integers cannot be told apart, so nothing asks for a
stable sort, or for one certain order of the comparisons.

## Rule

`xs.sort()` of `i8` to `u64` and `char` collects the elements as before and calls `align_rt_sort_<type>(data, count)`. The
function sorts in place. It chooses by what it finds:

| Input | Way | Memory |
| --- | --- | --- |
| Up to 127 elements, or the first 17 rise or fall | `sort_unstable` of Rust, which finds ordered input in one pass | None |
| All values less than 256 above the least | How often each value occurs is counted, and written back | 4 KiB of the stack |
| `64 + 32 * d * d` elements or more, for values which differ in `d` bytes | One pass for each byte, the lowest first, which moves every value to the place of its digit | One more array, and 8 KiB of the stack |
| As above with four bytes or more, but the same values again and again | `sort_unstable` | 4 KiB of the stack |
| The rest, more than `2^32 - 1` elements, no memory for the array | `sort_unstable` | None |

- The least value is subtracted, so bytes which all values share cost nothing, and signed numbers need no other way.
- With few different values the values of one digit stand side by side behind the first pass. Then every step waits for the
  counter which the step before has moved: 65 cycles in place of 27. A sample of one element in 32, 512 at most, says how many
  different ones there are.
- Counted values are written eight at a time, whatever their number. The branch on the number was missed 256 times: 30
  cycles for one of 256 elements, now 9 to 11.
- `ALIGN_SORT_ADAPTIVE=off` still gives the merge sort for all.

Eight functions and not one with a width, so that a program holds only what it uses.

Subtracting the least is from [ClickHouse](https://github.com/ClickHouse/ClickHouse/blob/d14c03aebdd69f692978c47073a612d0ec0b5baf/src/Common/RadixSort.h)
and [DuckDB](https://github.com/duckdb/duckdb/tree/b9d35b2778576a838489ffd8770f54f8376ae69a/third_party/ska_sort), which use
the same digits of eight bits. `sort_unstable` is
[that of the standard library](https://github.com/rust-lang/rust/tree/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/core/src/slice/sort/unstable).

| Cell | Owner |
| --- | --- |
| Every way through, for each type: lengths around each threshold, ranges of 0 to 64 bits, input which rises, falls and nearly rises, values around the ends of the type, no memory and a negative length | `sort_ints::tests::integers_are_sorted_in_every_way` |
| Each type of Align meets the function of its width and sign, and the only memory of the program is the result | `whole_numbers_and_characters_are_sorted_by_the_runtime` |
| Results which take the memory of their source, regions, sources which are read later | `buffer_donate`, `owned_temporaries` |
| Symbols, declarations and effects | `scripts/test-runtime-abi-exports.sh`, golden of the declarations |
| Floats, texts, keys and comparators sort as before | `sort_adaptive`, `sort_merge`, `sort_strings`, `sort_comparator`, `sort_records` |

## Measured

Apple M1, cycles for one element with the work which makes the input. New input in each call, by the new cases with
`k=fresh:i64`; the old cases sort one input again and again, which the branch predictor learns. The inputs have some hundred
different values.

| Case | Elements | Before | After | Rust, `sort_unstable` |
| --- | ---: | ---: | ---: | ---: |
| `i64` | 16 | 30.2 | 30.5 | 30.3 |
| `i64` | 100 | 49.9 | 20.8 | 20.7 |
| `i64` | 1,000 | 75.6 | 23.7 | 23.2 |
| `i64` | 100,000 | 91.8 | 14.3 | 13.6 |
| `i32` | 100,000 | 90.9 | 12.3 | 12.0 |
| `i16` | 1,000 | 74.6 | 12.4 | 22.2 |
| `u8` | 1,000 | 72.8 | 7.5 | 20.9 |
| `u8` | 100,000 | 89.8 | 2.5 | 11.4 |
| `i64` below 1,024 | 1,000 | 75.1 | 16.2 | 22.6 |
| The same `i64` again and again | 100,000 | 98.3 | 2.5 | 15.9 |

A program of its own around the function, cycles for one element:

| Input | Elements | `sort_unstable` | Here |
| --- | ---: | ---: | ---: |
| `i64`, all different | 100,000 | 34.3 | 27.3 |
| `i32`, all different | 100,000 | 33.9 | 14.1 |
| `i32`, all different | 1,000,000 | 38.7 | 14.4 |
| `i64` below 1,000,000 | 100,000 | 35.1 | 12.6 |
| `i64`, 20,000 different ones | 100,000 | 34.0 | 35.2 |
| `i64`, 200 different ones | 100,000 | 14.1 | 14.8 |
| `i64`, 2,000 different ones, the worst which was found | 4,096 | 27.4 | 33.0 |
| Sorted already | any | 1.1 | 1.1 |

The code of one sort shrinks from 1,084 to 120 bytes, and a program with any gets 7 to 9 KB of the runtime. align-llm, with 12
of them, is 2.8 KB smaller, align-pipeline 0.5 KB larger. A build of align-llm takes 1 % fewer instructions. The outputs
of the real programs are the same. None of the timed ones spends a visible part in sorting integers. Not measured: x86-64
and Linux.

## Left

- `sort_by_key` with keys of whole numbers, and texts: candidate 4.
- Floats, until their order is specified.
