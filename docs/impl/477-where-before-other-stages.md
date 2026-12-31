# What stands behind a `where`

Found while the second review of [plan 475](475-lists-of-characters-in-pipelines.md#review) was fixed. From the groups
"pipelines" and [9](468-survey-of-generated-code.md#9-records-and-columns-through-where) of the
[survey](468-survey-of-generated-code.md).

`xs.where(fn x { x < k }).max()` took 4.0 cycles for each `f64` or `f32`, and `max()` alone 0.4 and 0.2. With a `map` or a
second `where` in between, the maximum of integers had no vectors either. C and Rust have the same loss, 6.0 cycles, since
clang and rustc hand LLVM a branch. LLVM knows a reduction which leaves elements out
[only for `+`, `-` and `*`](https://github.com/llvm/llvm-project/blob/1ab49a973e210e97d61e5db6557180dcb92c3e98/llvm/lib/Analysis/IVDescriptors.cpp#L902-L940).

## Rule

**What is behind a `where` is computed for every element, and a `select` before the reduction leaves out the rejected ones:** the
operation gets its own neutral element instead, as `where(…).sum()` always did. This holds for `sum`, `count`, `min`, `max`
and a `reduce` which [only gathers](475-lists-of-characters-in-pipelines.md#rule), if

- all callables of the pipeline compute numbers for every input, and nobody can tell that they were called (the check of
  [plan 473](473-any-and-all-stop-early.md#rule)), and
- what is computed for nothing takes at most 128 bytes of operands, the limit of plan 475. That is the work of everything behind the
  first `where`, also of the function of a `reduce`, `any` or `all`. A conversion of a float to an integer of another width counts
  eight times, and a number read from a record of more than 64 bytes 16 bytes for each further cache line of the record, 48 at most.

All others branch behind each `where` as before, and so does what has no vectors, `saturating_mul` of `i64` among it. `any` and `all` then
look at one element after the other.

**The choice before `min` and `max` of floats is frozen.** LLVM would turn `maximum(select(kept, x, -inf), largest)` into
`select(kept, maximum(x, largest), largest)`, which it does not know as a reduction. For integers it
[leaves the form alone](https://github.com/llvm/llvm-project/blob/1ab49a973e210e97d61e5db6557180dcb92c3e98/llvm/lib/Transforms/InstCombine/InstructionCombining.cpp#L1796-L1803)
for that very reason; `llvm.minimum` and `llvm.maximum` are missing there. A `freeze` has no instruction and no effect on a
number, and stops the fold.

**A division of `i64` by a power of two counts as a shift,** so `x % 2 == 0` can be in vectors.

| Cell | Owner |
| --- | --- |
| `max` and `min` behind one `where`, a NaN test, `map`, two of them, ranges, over a column; `f64`, `f32`, `i32`, `i64` | `the_largest_of_what_is_kept_has_vectors` |
| NaN and infinity which a `map` gives for a rejected element change no `count`, `sum`, `min`, `max` or `reduce`; each kept element alone, lengths up to 70, against a loop with branches | `what_is_computed_for_a_rejected_element_is_left_out` |
| A `map`, a second `where` and a `reduce` which may stop the program run only for kept elements | `rejected_element_does_not_run_trapping_map`, `rejected_element_does_not_run_later_predicate_or_callable_reducer` |
| An element which only the first of two `where` rejects | the same |
| What counts how much, and `any` and `all` with too much behind a `where` | `little_is_computed_for_rejected_elements` |
| Calls which print keep their number and order | `impure_sequential_stage_keeps_guarded_source_order` |
| A kept NaN is the result, a rejected one is not; nothing kept gives the seed | `where_float_min_max_propagate_a_surviving_nan`, `where_min_empty_returns_the_seed` |

## Measured

Apple M1 with other work beside it, cycles for one element, 4,000 and 16 elements, least of five runs in turns:

| Case | Before | Now | C | Rust |
| --- | ---: | ---: | ---: | ---: |
| `where(x < k).max()`, `f64` | 3.96; 1.58 | 0.39; 0.70 | 5.98; 2.66 | 5.94; 1.82 |
| `f32` | 3.96; 1.58 | 0.20; 0.64 | 5.98; 2.62 | 5.94; 1.84 |
| `where(x < k).map(x * 3).max()`, `f64` | 3.96; 1.58 | 0.51; 0.80 | 5.98; 2.83 | 5.95; 1.85 |
| `f32` | 3.96; 1.58 | 0.26; 0.70 | 5.98; 2.86 | 5.95; 1.86 |
| `i32` | 3.00; 2.32 | 0.26; 0.77 | 3.00; 2.29 | 3.00; 2.32 |
| `i64` | 3.00; 2.26 | 1.47; 2.27 | 3.00; 2.28 | 3.00; 2.28 |
| `soa`, two `where` and `sum` | 2.58; 2.18 | 0.93; 1.49 | | |
| Records, `where` and `map` with lambdas | 4.94; 1.78 | 2.97; 1.58 | | |

In a program of its own, 100,000 random elements, nanoseconds for one (3.2 cycles):

| Case | Before | Now |
| --- | ---: | ---: |
| `where`, `where`, `max`: `u8`; `i32`; `i64`; `f64` | 1.34; 1.34; 1.00; 1.34 | 0.02; 0.13; 0.21; 0.21 |
| `where`, `map`, `where`, `map`, `sum`: `i32` | 0.92 | 0.15 |
| `where`, `map`, `sum`: `f64` | 1.68 | 1.00 |
| `where(x > 50.0)`, true for a half, `map` with two divisions, `sum` | 4.39 | 1.06 |
| The same, never true | 0.37 | **1.07** |

A `where` which rejects almost all pays for it, if much stands behind it. Nanoseconds for one of 4,000 elements with none kept, and with
a half:

| Case | Before | Now |
| --- | ---: | ---: |
| `sum` of floats, which are added up in order, as above | 0.37; 4.39 | 1.07; 1.06 |
| `map(x * x * x * x * x)`, `max`, `i64` | 0.33; 0.49 | 0.50; 0.52 |
| `map((x as f64 * 1.5) as i32)`, `max`, `i32` | 0.34; 0.71 | 0.51; 0.51 |

The limit pays on the other side: a `reduce` with four products of `i64` is above it, and 100,000 elements of which a random half is
kept take 3.0 ns in place of 1.1.

369 of the small programs were compared; no other changed. The machine code of align-llm, align-media, align-voice and
align-pipeline is the same to the byte, and a build of align-llm does the same work, 269.4 G instructions. LLVM gives all
seven loops of the first owner vectors for `x86-64-v2` and `x86-64-v3` too; their time was not measured.

## Review

One inspection of the commits `9ba539e9` and `df8c950b`: seven findings, all valid, no wrong result in 38,000 random pipelines.

| Finding | Fix |
| --- | --- |
| `saturating_mul` counted as one operation of vectors, and has none: 0.33 → 1.38 ns with none kept | It branches for `i64`: 0.33 |
| Six numbers of a record of 152 bytes were read for rejected ones too, 0.34 → 1.52 ns | They count by the size of the record: 0.35 |
| A float converted to a narrower integer costs more than an addition: 0.33 → 0.89 ns with two | Eight times: 0.34 |
| The limit did not hold for `any` and `all`: 0.34 → 1.67 ns with five roots | It does: 0.34 |
| "One case pays for it" was wrong | Three are above |
| No test failed when the first of two `where` was lost | An element which only that one rejects |
| `draft.md` and [05](05-backend-llvm.md) said that no callable behind a `where` is called for a rejected element | "Unless nobody can tell" |

A second one, of the corrections in `1ea7fc5e`: two findings, both valid.

| Finding | Fix |
| --- | --- |
| Numbers of a record counted as if they cost nothing when a called function reads them: 1.66 ns in place of 0.77 | The record is looked up in the function which reads it |
| Behind the branch `saturating_mul` got slower for most types, `max` of `u32` 0.92 → 1.54 ns | Only `i64` branches: 1.09 → 0.42 with none kept, 0.65 with half. For `i8`, `i16` and `u64` it depends on the reduction, and all others lose |

## Rejected

- A branch on all conditions at once instead of the `select`: LLVM makes a `select` behind the operation out of it, or a
  `switch`.
- The largest value so far instead of the neutral element for a rejected one: the same fold.

## Left

- `reduce(0.0, fn a, x { a.max(x) })` behind a `where` has no vectors, 4 cycles. `max()` does the same.
- A division of `i64` by any other literal keeps the branches.
- `to_array` behind a `where`, a candidate of the survey.
- LLVM could spare `minimum` and `maximum` as it does the integers. That is a report for its project, which is the owner's to
  make.
