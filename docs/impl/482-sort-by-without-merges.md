# `sort_by` without its merges

Candidate 17 of the [survey](468-survey-of-generated-code.md#17-sort_by-which-compares-one-key): `sort_by` took 1.7 to 6 times as
long as in Rust.

[Plan 208](208-comparator-sorting.md#comparison-procedure) fixes what is compared when, since a comparator may print or stop the
program: insertion into runs of 32 elements, then merges from below. Each merge has a branch on every comparison, and with input in no
order nobody can foresee it. Most comparators only compare, and nobody can tell how often they are called.

## Rule

Where [nobody can tell the calls](473-any-and-all-stop-early.md#rule), another procedure sorts, which gives the same for every strict
weak order:

| Comparator | Way |
| --- | --- |
| `a < b` or `a > b` of the elements, in a lambda without captures or in a function | The runtime sorts, as [`sort()`](474-integers-sorted-by-the-runtime.md), and `>` turns the result over. `<=` and `>=` too for whole numbers, characters and texts, of which nobody can tell equal ones apart. Zeros of two signs are equal and keep their order: floats are turned over before and behind |
| All others, more than 32 elements | Below |
| All others, up to 32 elements | Insertion as before |

1. Is the first element before itself? With `<=` over a field it is. Then the order of equal elements comes from the merges, and they
   stay.
2. Which elements stand before the one in front of them, and how often does that change? Never: the elements are in order, or all fall
   and are turned over. Less than once in four elements, or in two if they have more than 32 bytes: the merges foresee what they
   compare, and stay. So they do for elements of more than 128 bytes, which a split moves too often.
3. Which elements stand before the one 32 in front of them? Up to 64 pairs are looked at. Less than one in eight, or more than seven:
   only near ones are in no order, the insertion puts these right, and the merges foresee the rest.
4. Otherwise the elements are split by a pivot, the middle one of three, or from 256 elements on of three times three. Each element is
   written once into a second buffer, those before the pivot from the front and all others from the end, and copied back. Where it goes
   is computed from the comparison, without a branch. The smaller part is next, and the larger one waits.
5. If nothing stands before the pivot, the elements which equal it are split off, and they are done.
6. Parts of up to 32 elements are sorted by insertion.
7. If the splits have moved 40 times as many elements as there are, the merges take over. So the time stays below a multiple of
   `n log n`, whatever the input or the comparator is.

The runtime turns over whole numbers which never rise, also if some are equal. It did so only if every one was smaller than the one
before, so `sort()` gains too.

The comparator of the splits is the [form without branches](475-lists-of-characters-in-pipelines.md#rule), if there is one. The
insertion keeps the branches: with a first key which decides nearly always they are foreseen, 22 ns in place of 37 for 1,000 records.

A comparator which is no order still gives every element once: each step only moves elements, and each place is written once whatever the
comparator says. What comes out then may be another order than before. The language leaves that open.

There is one buffer at a time, as large as that of the merges. The parts which wait take 1 KiB of the stack. A direct comparison of
the elements has the storage of `sort()`: none up to 32 elements, and one buffer of elements for more. Nearly ordered input takes up to
half as much again, and floats with both zeros one bit for each zero.

## Closure

| Cell | Owner |
| --- | --- |
| The same as the fixed procedure, which a division in the comparator keeps: nine shapes of input of 0 to 3,000 elements, around 32 and 256; rising, falling, two keys, captures, records of 16 and 64 bytes, `<=`; comparators which are no order; both zeros; texts, characters, `u8`; comparators which are functions | `a_comparator_which_nobody_can_observe_gives_the_same_order` |
| Whole numbers which never rise, some of them equal | `sort_ints::tests::integers_are_sorted_in_every_way` |
| Which comparators are the order of the elements | `a_comparison_of_the_two_elements_is_a_direct_order` |
| Buffers: none in the program for `a < b`, one for the merges, one for the splits, one after the other if the splits give up; all freed | `comparator_sort_scratch_and_drop`, `named_sort_reuse` |
| The fixed procedure for comparators which can be observed, with its three calls and one buffer | `sort_comparator_effects`, `comparator_sort_uses_shared_storage_and_calls`, `comparator_record_scratch_and_drop` |
| Regions, moves, early exits, purity | `sort_comparator`, `sort_records` as before |

## Measured

Apple M1, nanoseconds for one element, for 100 / 1,000 / 100,000 elements, a new order in each call:

| Records by | Before | Now |
| --- | ---: | ---: |
| `a > b`, `i64` | 16 / 27 / 50 | 6.9 / 4.5 / 3.7 |
| A number, 16 bytes | 17 / 29 / 58 | 14 / 16 / 23 |
| the same, eight different ones | 16 / 17 / 23 | 10 / 5.4 / 5.3 |
| A number, 24 bytes | 20 / 35 / 66 | 16 / 20 / 31 |
| A number, 64 bytes | 25 / 38 / 76 | 21 / 29 / 57 |
| Two keys, `\|\|` | 18 / 32 / 60 | 17 / 22 / 36 |
| Two keys, `if` | 22 / 37 / 69 | 19 / 24 / 37 |
| The length of a text | 16 / 19 / 24 | 13 / 7.7 / 8.3 |
| Square roots | 36 / 66 / 123 | 25 / 29 / 41 |

Beside Rust, in cycles, from `bench/areas`:

| | Elements | Before | Now | Rust, `sort_by` |
| --- | ---: | ---: | ---: | ---: |
| `a > b`, `i64` | 1,000 | 76 | 25 | 32 |
| | 100,000 | 92 | 15 | 16 |
| A field of two | 100 | 55 | 43 | 31 |
| | 1,000 | 84 | 43 | 37 |
| | 100,000 | 104 | 27 | 23 |
| Two keys, the first one of 16 | 100 | 62 | 66 | 43 |
| | 1,000 | 96 | 58 | 52 |
| | 100,000 | 116 | 43 | 32 |

Inputs with some order, 16 and 64 bytes, up to 30,000 elements:

- All in order: 100 elements a third to a half of the time before, 30,000 a ninth. All falling: a sixth, and a tenth. `sort()` of
  30,000 falling `i64`, always four equal ones: 5.3 → 0.8 ns.
- In order but for up to one of ten: up to 8 % slower for the look at the start, 0.1 to 0.6 ns.
- One of seven to one of two moved: 16 bytes up to 40 % faster, 64 bytes between 5 % slower and 13 % faster.
- Up and down again, teeth of 50: 0.3 ns slower.
- In no order only among 16 neighbours, or all neighbours swapped: 16 and 64 bytes up to 17 % slower, at most 1 ns.
- In no order among 64 or 200 neighbours: 64 bytes up to 9 % slower, 16 bytes as fast or up to 24 % faster.
- 100 elements of 128 bytes in no order 30 → 33 ns, 1,000 53 → 47, 100,000 the same. Larger ones as before.
- **Slower:** `i * 7919 % n`, which the merges foresee, with 64 bytes 35 → 41 ns. A falling list in which three are always equal 11 → 14 ns
  for 16 bytes, 40 → 45 for 64. 32 numbers of 8 bytes nearly in order, by `a > b`: 1.5 → 2.1. 100 records by two keys, the first one of
  16: above. 8 texts in no order, by `a > b`: 14 → 19, as `sort()`.

One such sort has 3.8 KB of machine code in place of 1.3, and `a > b` 0.4 in place of 0.8. The consumers sort nothing this way, so
their programs are the same. Not measured: x86-64 and Linux.

## Sources

- The split is the one of the [stable sort of Rust](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/core/src/slice/sort/stable/quicksort.rs#L89-L195),
  and so is what happens with elements which equal the pivot. Rust looks for runs [as it goes](https://github.com/rust-lang/rust/blob/31fca3adb283cc9dfd56b49cdee9a96eb9c96ffd/library/core/src/slice/sort/stable/drift.rs#L20-L133)
  and merges them, where this looks once and takes one way or the other. Its smallest parts are sorted by networks, which is where the
  rest of the difference comes from.

## Review

One inspection of the commit: five findings, all valid, no wrong result.

| Finding | Fix |
| --- | --- |
| Input in no order only among up to 32 neighbours was 1.3 to 1.9 times slower than before, and nothing said so | Step 3 of the rule |
| The language promises one buffer at a time and none up to 32 elements. A direct comparison of texts took two, and of floats with a `-0.0` a column of keys even for two of them | `sort()` of texts needs [half the memory](476-texts-sorted-by-the-runtime.md#rule) now, and floats with both zeros [one bit for each](478-elements-sorted-by-keys.md#rule). The language says that a direct comparison is `sort()`, which the owner has [to confirm](468-survey-of-generated-code.md#for-the-owner) |
| 256 and 512 bytes in no order were up to 17 % slower | More than 128 bytes are left to the merges |
| `xs.sort_by(desc)` with a function was not a direct comparison: 12.6 ns in place of 4.5 | It is |
| A row of a table stood alone; the guide told only of the fixed procedure | Corrected |

## Rejected

| Trial | Why |
| --- | --- |
| The number of elements which fall, in place of the changes of direction | Up and down again 12 → 21 ns, 64 bytes 34 → 55 |
| One insertion over all parts at the end | With `>=` and few different keys each element moved over all which equal it, 24 ns → 3,800 |
| `<=` through the splits too | Another order of equal elements than before, which somebody may rely on |
| The insertion without branches | Two keys, above |
| A flag in the loop of the runtime which looks at all pairs, for "never rises" | 0.25 cycles for each element of every `sort()`. A look of its own ends at the first which rises |

## Left

- The runtime sorts records by one number in 4 to 5 ns through [keys beside them](478-elements-sorted-by-keys.md), where this takes 16 to
  31. But the language says that `sort_by` allocates no column of keys. Whether it may where nobody can tell the calls is a question
  for the owner. The program can say `sort_by_key`.
