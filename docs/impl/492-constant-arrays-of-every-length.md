# Constant arrays of every length are read in place

`xs := [3, 1, 4, 1]` was written to the frame in each call if it had less than 32 elements, and read from constant data from 32 on
([audit 13](13-string-array-allocation-short-input-audit.md#84-shipped--measured-2026-07-17--pool-large-constant-array-literals)). Real
programs have about 230 such arrays, and most have 2 to 16 elements.

The bound came from one kernel, in which each index is made from the sum of all calls before. There only the time from the index to the value
counts, and the processor does the stores beside it for nothing. On a Ryzen 9, 16 elements were 2.7 % slower in place. In most code the index does
not wait for the call before, and then the stores are work.

## Rule

1. An array literal which is bound to a name, does not change, has no `align(N)` and only constant numbers, `bool` or `char` is constant data, of
   any length but zero.
2. The bound is gone in the checker and in the validator of the HIR. They had one each.
3. A slot which only such a literal writes, always with the same elements, and which is only read by an index or as a whole, has no place in the
   frame: code generation gives it the address of the constant (`constant_slots.rs`). Before, it was a copy, and LLVM dropped that if it was the only
   one. A loop which [plan 489](489-one-check-for-a-nest.md) or the older pass copies has two, and then 64 bytes were copied in each round of both, also for
   arrays of 32 elements and more.
   A function in which a statement could name any slot, as one which decodes JSON or opens an arena, keeps the copies.
4. A slot of which a slice is made keeps its copy. `mut s: slice<i64> := xs` and `s[0] = 9` are accepted for an `xs` which does not change,
   and must not write to the constant. LLVM drops the copy where it sees that nobody writes.
5. What stays in the frame is as before: `mut`, `align(N)`, elements which are computed, texts and records.

## What others do

clang does the same [for a `const` array of any length](https://github.com/llvm/llvm-project/blob/8bd1f7f0e77138b8a5a310dd1d74e74510aa32a3/clang/lib/CodeGen/CGDecl.cpp#L1541-L1558), if it
is told with `-fmerge-all-constants` that two arrays may have one address. C does not allow that by itself. In Align no program can see the
address of an array.

## Closure

| Cell | Owner |
| --- | --- |
| Arrays of 1, 2, 3, 16, 31 and 32 elements have no stores | `const_pool::tables_of_every_length_are_pooled` |
| One element passes the validator | `validate_hir_tests`, the fixture of accepted bodies |
| Which slots are constant: the same and other elements, a store of one element, a slice, a lent slot, a statement which could name any, an alignment, a parameter, `-0.0` and NaN | `constant_slots::tests` |
| No slot and no copy before any pass of LLVM, and none in a loop which is there twice | `a_pooled_table_has_no_slot_and_no_copy`, `a_table_in_a_loop_which_is_there_twice_is_not_copied` |
| A slice which is written has its own copy, new in each call | `a_view_which_is_written_has_its_own_copy` |
| A loop which is there twice, with constant and with computed arrays, to the end | `fixed_scalar_construction_inside_versioned_loop` |
| The weight of a callable of `par_map` does not count the elements | `par_map_runtime_call_carries_static_body_work_weight` |
| `mut`, `align(N)`, computed elements, texts, an owned copy | `const_pool.rs`, unchanged |
| The same results with and without it | `pooled_and_unpooled_indexing_agree` and the two behind it |
| Gain at each length, for dependent and independent calls | `const_pool_probe`, by hand |

## Measured

Apple M1, ns for a call, stores and then constant data:

| Elements | 4 | 8 | 16 | 32 |
| --- | ---: | ---: | ---: | ---: |
| Two reads, `i64` and `f64` | 0.68, 0.67 | 0.81, 0.67 | 1.93, 0.67 | 4.36, 0.67 |
| Two reads, `i32` | the same | the same | 0.81, 0.67 | 1.92, 0.67 |
| Passed as a slice, `i64` | | 1.46, 1.38 | 1.86, 1.36 | 3.76, 1.25 |
| One read whose index waits for the call before | the same | the same | the same | 3.29, 2.34 |

`u8` is the same everywhere. Arrays which a loop or a pipeline reads from end to end:

| Elements | 6 | 12 | 20 | 28 | 31 | 40 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `map(fn x { x ^ seed }).sum()` | 1.12, 0.86 | 2.52, 2.01 | 4.27, 3.47 | 5.73, 4.90 | 6.43, 3.84 | 8.23, 7.02 |
| `map(fn x { x * 3 + 1 }).sum()` | 0, 0 | 0, 0 | 0, 0 | 0, 0 | 0.49, 0 | 26.5, 0 |
| A `loop` over constants alone | 0, 0 | 0, 0 | 0, 0 | 0, 0 | 0, 15.3 | 23.3, 18.6 |

The last row has the one thing which is lost, at 29 to 32 elements: LLVM unrolls such a loop and computes it while it compiles, and for constant data
it takes the address in each round for an instruction more, which is just too much. 32 elements have had this since the bound was made. A
pipeline over the same constants has it at no length.

x86-64 was not measured with independent calls. `const_pool_probe` prints both kinds now.
