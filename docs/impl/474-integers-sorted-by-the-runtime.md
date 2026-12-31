# Integers sorted by the runtime

First part of candidate 4 of the [survey](468-survey-of-generated-code.md#4-sorting): `sort()` of whole numbers and `char`.
Texts followed with [plan 476](476-texts-sorted-by-the-runtime.md). `sort_by_key` keeps the merge sort.

`sort()` wrote a stable merge sort into each program. Every step of a merge is a branch which nobody can foresee: 90
cycles for one element of 100,000, where Rust takes 12 to 34. Equal integers cannot be told apart, so nothing asks for a
stable sort, or for one certain order of the comparisons.

## Rule

`xs.sort()` of `i8` to `u64` and `char` collects the elements as before and calls `align_rt_sort_<type>(data, count)`. The
function sorts in place. It chooses by what it finds:

| Input | Way | Memory |
| --- | --- | --- |
| In order | Nothing | None |
| Up to 20 elements | Turned round if every step falls, else `sort_unstable` of Rust | None |
| 128 elements or more, less than 256 above the least | How often each value occurs is counted, and written back | 4 KiB of the stack |
| Nearly in order, or turned round nearly so: at most one step in eight goes the wrong way, below 128 elements one in 16 if they rise | What is out of order is taken out, sorted and put back, as below | A little more than two arrays at most; of the stack up to 128 elements |
| Lists in order behind each other, if merging them takes less than the next rows: two or more from 64 elements on, but for long arrays of values which differ in less than four bytes; eight at most | Merged | One more array |
| Up to 127 elements | `sort_unstable` | None |
| `64 + 32 * d * d` elements or more, for values which differ in `d` bytes | One pass for each byte, the lowest first, which moves every value to the place of its digit | One more array, and 8 KiB of the stack |
| As above, but the same values again and again | `sort_unstable` | 4 KiB of the stack |
| The rest, more than `2^32 - 1` elements, no memory for the array | `sort_unstable` | None |

- The least value is subtracted, so bytes which all values share cost nothing, and signed numbers need no other way.
- With few different values the values of one digit stand side by side behind the first pass. Then every step waits for the
  counter which the step before has moved: 65 cycles in place of 27. A sample of one element in 32, 512 at most, says how many
  different ones there are: `n * n / 2 / d` of the pairs among `n` elements are equal. Below `2^(3 * d - 1)` different values
  of `d` bytes comparisons are faster.
- Nearly ordered input is the usual one: times, numbers which are given in turn, a sorted list with new elements at its end.
  One walk keeps what is in order. An element up to seven places from its own is put there. Any other is taken out. If the same
  few elements stand before their place eight times, they are taken out instead. If eight are taken out one after another, but
  no more of those before them are larger, those go and the eight are looked at again. What was taken out is sorted by the
  same function and merged from behind. The walk gives up where more than half is taken out or a quarter was put in its place.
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
| Every way through, for each type: lengths around each threshold, ranges of 0 to 64 bits, three different values, input which rises, falls or nearly does, elements at the wrong end, swapped with a far one, or new at the end, two to ten lists, values around the ends of the type, a negative length | `sort_ints::tests::integers_are_sorted_in_every_way` |
| The same where every request for memory fails, or all after the first or second | `sort_ints::tests::integers_are_sorted_without_memory` |
| Each type of Align meets the function of its width and sign, and the only memory of the program is the result | `whole_numbers_and_characters_are_sorted_by_the_runtime` |
| Results which take the memory of their source, regions, sources which are read later | `buffer_donate`, `owned_temporaries` |
| Symbols, declarations and effects | `scripts/test-runtime-abi-exports.sh`, golden of the declarations |
| Floats, keys and comparators sort as before | `sort_adaptive`, `sort_merge` (floats of every length around the merge), `sort_strings`, `sort_comparator`, `sort_records` |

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
| `i64` below 1,024 | 1,000 | 75.1 | 17.5 | 22.6 |
| The same `i64` again and again | 100,000 | 98.3 | 2.7 | 15.9 |
| Sums of steps of which one in twenty is negative | 1,000 | 10.5 | 7.9 | 20.7 |
| The same | 100,000 | 14.9 | 8.9 | 31.6 |

A program of its own around the function, `i64`, nanoseconds for one element, for 64 / 1,000 / 100,000 elements. "Before" is
the merge sort of a compiled program:

| Input | Before | `sort` of Rust | `sort_unstable` | Here |
| --- | ---: | ---: | ---: | ---: |
| In order | 1.7 / 0.7 / 0.7 | 0.5 / 0.4 / 0.3 | 0.5 / 0.3 / 0.3 | 0.4 / 0.1 / 0.2 |
| In order but for the first two | 2.8 / 2.0 / 2.7 | 2.6 / 0.7 / 0.3 | 3.1 / 5.1 / 8.2 | 1.6 / 1.3 / 1.2 |
| 1 % swapped with their neighbour | 3.2 / 2.2 / 3.1 | 2.3 / 4.6 / 14 | 3.5 / 5.4 / 8.3 | 1.4 / 1.4 / 1.4 |
| 10 % swapped with their neighbour | 3.7 / 2.8 / 3.8 | 4.1 / 5.9 / 9.8 | 3.4 / 5.3 / 8.8 | 3.3 / 2.0 / 2.1 |
| Five pairs swapped, anywhere | 6.8 / 3.5 / 4.3 | 6.5 / 6.2 / 5.6 | 4.2 / 5.7 / 8.8 | 4.5 / 1.9 / 1.4 |
| 1 % replaced by random values | 3.4 / 3.6 / 7.8 | 3.1 / 5.9 / 20 | 3.4 / 5.9 / 10 | 2.0 / 1.9 / 2.0 |
| 10 % anywhere | 5.7 / 7.5 / 13 | 5.9 / 7.3 / 11 | 4.4 / 6.9 / 11 | 4.9 / 5.3 / 5.0 |
| The last 2 % anew | 3.4 / 3.4 / 4.6 | 2.1 / 2.8 / 3.4 | 3.5 / 6.1 / 10 | 1.4 / 1.6 / 1.6 |
| The last 10 % anew | 4.7 / 4.8 / 8.1 | 3.5 / 3.8 / 4.4 | 4.1 / 6.7 / 11 | 4.0 / 4.1 / 4.1 |
| Two lists in order | 6.7 / 5.6 / 6.8 | 4.4 / 3.3 / 3.2 | 4.7 / 7.1 / 11 | 5.0 / 4.2 / 4.1 |
| Four | 10 / 8.7 / 9.6 | 6.5 / 6.1 / 6.0 | 5.1 / 6.8 / 11 | 7.3 / 5.3 / 5.4 |
| Eight | 13 / 12 / 13 | 8.7 / 9.1 / 9.0 | 5.3 / 6.9 / 10 | 5.5 / 4.4 / 5.2 |
| Two lists whose elements take turns | 3.1 / 3.0 / 4.0 | 3.5 / 3.2 / 3.2 | 3.5 / 6.1 / 10 | **4.3 / 4.3 / 4.5** |
| Four | 5.0 / 4.0 / 5.0 | 5.2 / 6.1 / 6.0 | 3.3 / 5.5 / 10 | 4.7 / **5.9 / 7.2** |
| Eight | 5.4 / 4.9 / 5.4 | 5.8 / 9.1 / 9.0 | 3.3 / 5.6 / 10 | 3.7 / 4.5 / **6.8** |
| Up to the middle, then down | 6.2 / 5.6 / 6.7 | 4.9 / 3.3 / 3.3 | 4.2 / 6.0 / 11 | 4.5 / **6.6 / 8.0** |
| Falling | 1.8 / 0.9 / 0.9 | 0.5 / 0.5 / 0.5 | 0.4 / 0.4 / 0.5 | 0.5 / 0.4 / 0.4 |
| Falling but for one pair | 8.2 / 7.8 / 9.9 | 3.8 / 3.4 / 3.4 | 3.3 / 5.5 / 9.7 | 1.2 / 0.9 / 0.9 |
| 63 random bits | 15 / 27 / 49 | 9.7 / 11 / 14 | 5.2 / 7.1 / 10 | 5.4 / 7.4 / 7.3 |
| 24 random bits | 15 / 26 / 49 | 9.5 / 10 / 14 | 5.3 / 6.9 / 10 | 5.5 / 3.8 / 3.2 |
| The numbers below the length, shuffled | 14 / 26 / 49 | 9.5 / 10 / 14 | 5.2 / 7.0 / 10 | 5.4 / 3.8 / 6.2 |
| Two different values of 24 bits | 9.0 / 9.3 / 13 | 7.4 / 1.6 / 1.5 | 2.8 / 1.2 / 1.2 | 3.1 / 1.6 / 1.5 |
| 90 % one value, the rest of 24 bits | 5.2 / 6.9 / 13 | 6.1 / 2.0 / 2.5 | 2.2 / 1.4 / 1.8 | 2.9 / 2.3 / 2.3 |

Slower than before is input which goes up and then down, 127 elements of which 10 % are swapped with their neighbour (3.2 →
3.9), and lists whose elements take turns, one of each after the other: every branch of the merge before was foreseen there.

Shuffled numbers of a length which is a power of two have 256 places for the next element which lie in the same sets of the
cache. Gathering eight or sixteen elements for each place before they are written brings 13 ns to 7.8, but takes 1.6 to 2.0
times longer for every other input. Rejected.

Taking out what is not in order is the idea of
[drop-merge sort](https://github.com/emilk/drop-merge-sort/blob/ccef37cca71d2b538b1f17856a458f5cd74dfaf0/src/dmsort.rs#L98-L150). Behind
eight dropped elements it takes out all kept ones which are larger than those eight, so eight small elements behind a long
list take out the list. Here no more go than were dropped one after another.

The code of one sort shrinks from 1,084 to 120 bytes, and a program with any gets 7 to 12 KB of the runtime. align-llm, with 12
of them, and align-pipeline are 0.5 KB larger. A build of align-llm takes 1 % fewer instructions. The outputs
of the real programs are the same. None of the timed ones spends a visible part in sorting integers. Not measured: x86-64
and Linux.

## Review

One inspection of the commit `2f13e278`, five findings, all valid. It found nothing wrong in memory safety, order and MIR.

| Finding | Fix |
| --- | --- |
| Nearly ordered input took 2 to 10 times longer than with the merge sort before, because only the first 17 elements were looked at | Such input is mended, the table above |
| Few different values of two or three bytes took up to 8.6 times longer than `sort_unstable`: the sample was taken from four bytes on, and could not tell less than 256 different ones | The sample counts all equal pairs, for every width, and the limit follows measurements |
| No test let the memory run out, reached the sample for five to eight bytes, or had the lengths around 864, 1,216 and 1,632 | `integers_are_sorted_without_memory`, three different values, the lengths |
| Tests of the merge sort used whole numbers and no longer reached it | They sort floats |
| A comment stood at the wrong function, two described the merge sort for all | Corrected |

The inspection of the commits `d28c0084` and `95d785df` (all findings in [plan 476](476-texts-sorted-by-the-runtime.md#review)) found
three more here, all valid. The first two are why `mend` was written again: before, it began a run at each element far from its
place and gave up behind the fourth.

| Finding | Fix |
| --- | --- |
| A few elements far from their place: 2 to 2.5 times slower than the merge sort before (five pairs in 1,000: 3.5 → 8.3 ns), and the table said 4.4 | They are taken out; the table is of a compiled program |
| 24 to 127 elements nearly in order, 8 to 16 which fall, and 1,000 which fall were slower too | The walk begins at 21 elements; input which falls is seen first and not walked over again |
| "Floats, texts, keys and comparators sort as before" was no longer true for texts | Corrected |

The inspection of the commit `8ec6aec0` ([plan 476](476-texts-sorted-by-the-runtime.md#review)) found that merging lists is
slower than the table said, 4.3 to 10 ns: the table was of a build for any ARM64 processor, where a merge branches, and the
runtime on a Mac is built for the M1, where it does not. The table is of such a build now. Four and eight lists of values
which differ in few bytes are no longer merged (7.8 → 5.9 and 10.2 → 4.5 ns for 1,000), and the list of what is slower than
before is complete. It also corrected "up to eight places", the memory and the limits in the table of ways.

## Left

- `sort_by_key` with keys of whole numbers: candidate 4. Texts have [plan 476](476-texts-sorted-by-the-runtime.md).
- Floats, until their order is specified.
- Lists which fall between lists which rise. Rust turns them round.
