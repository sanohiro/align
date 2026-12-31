# Kernels are functions

The second part of candidate 11 of the [survey](468-survey-of-generated-code.md#11-par_map-by-the-cost-of-its-body). The part of a `par_map` which
a thread runs was written in the code generator, apart from the loops of one thread. So it had none of what the plans before had given to these
loops: [no branch behind a `where`](484-filtered-arrays-without-branches.md), [rounds of four elements](485-loops-which-append-unrolled.md), vectors
for [lists of characters](475-lists-of-characters-in-pipelines.md) and [lanes for counts and sums](480-lanes-of-counts-and-sums.md).
`where(x % 2 == 0).par_map(x * 3 + 1)` took 1.4 cycles for each element in one thread and 10 in the kernel, so eight threads were slower than one.

Now the kernel is a function of the program, lowered from the same pipeline over a part of the source. Rayon does the same in its library: a thread
runs [the ordinary iterator](https://github.com/rayon-rs/rayon/blob/599425d4a4c64714632817f48496dbc53f656a90/src/iter/plumbing/mod.rs#L103-L108) over
its part. GCC makes [a function beside the caller](https://github.com/gcc-mirror/gcc/blob/f7b16dced39f6b416c674692ef725189424f71c2/gcc/omp-low.cc#L2143-L2155)
of the body of a parallel loop before most of its passes.

## Rule

1. `par_kernel.rs` makes `<function>$$range<n>(out, start, end, source, captures…) -> i64` beside the function with the `par_map`. It takes the
   elements `[start, end)` of the source and lowers the stages, the function and the end as for one thread.
2. The caller evaluates the source, the width of `chunks` and each capture once, in the order of the source text. A literal is repeated in the
   kernel, so LLVM knows it there too.
3. `Rvalue::ParMap` has the name of the kernel, the captures, the number of elements and what the kernel makes of them: a sum, all results, or those
   which a `where` keeps. The runtime calls the kernel like any closure. It gets one address, of the captures, and no longer one of the source.
4. A part of a source is a `slice`. The records of a `slice` are read when a stage needs them, and then only the fields which it needs, as for
   an array. That holds for all pipelines.
5. `chunks` directly in front of a pipeline which ends in `par_map` needs no array of headers, also with stages between them.

Every later improvement of pipelines holds for `par_map` too.

## Closure

| Cell | Owner |
| --- | --- |
| Name, parameters, captures, result, weight | `a_kernel_is_a_function_beside_its_caller`, `each_par_map_has_its_own_kernel` |
| Each capture is evaluated once, in the caller, and each has its own value | `the_caller_evaluates_each_capture_once` |
| The same results as one thread: 16 pipelines, arrays and sums, over 0 to 262,147 elements | `par_map_gives_what_one_thread_gives` |
| Vectors, and no branch behind a `where` | `par_map_behind_a_filter_has_vectors`, `a_loop_which_could_have_vectors_gets_the_computed_form` |
| Malformed nodes are errors, before anything is generated | `a_malformed_par_map_is_an_error_not_a_panic` |
| The captures are loaded once for each call | `a_par_map_thunk_loads_the_captures_once` |
| Units: a kernel stays private, and calls what its unit imports | `current_plan_imported_parallel_body_is_short_only_if_its_end_is_known`, `per_unit` |
| Runtime entries, effects, exports | `runtime_abi_registry_matches_checked_in_declaration_golden`, `scripts/test-runtime-abi-exports.sh`, `par_map_cold_start` |
| Chunks without headers | `current_plan_chunks_rows_follow_the_consumed_representation`, `chunks_par_map_inside_arena_uses_no_chunk_buffer` |

## Measured

Apple M1, cycles for each element of 4,000, all in one thread since the work is short, against the same pipeline with `map` instead of `par_map`:

| | One thread | Before | Now |
| --- | ---: | ---: | ---: |
| `where` over a list of characters, sum | 0.26 | 6.91 | 0.35 |
| `where` and `x * 3 + 1`, array | 1.35 | 10.11 | 1.39 |
| `where` over records and a field, array | 1.46 | 9.74 | 1.47 |
| Bytes as `i64`, sum | 0.04 | 0.20 | 0.04 |
| The other eleven, sums and arrays | 0.15 to 2.92 | the same to 1.5 times as many | as before |

With 12 elements the three with a `where` take 3.4 to 7.6 cycles for each element instead of 3.7 to 12.3. One thread takes 2.4 to 4.6.

`where` and `x * 3 + 1` by the clock, microseconds for one call:

| | 4,000 | 16,000 | 64,000 | 250,000 | 1,000,000 | 8,000,000 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| One thread | 3.2 | 12.5 | 49 | 193 | 792 | 6,284 |
| Before | 10.2 | 71 | 132 | 328 | 1,066 | 7,558 |
| Now | 3.1 | 12.6 | 50 | 103 | 298 | 2,365 |

Costly functions take the time which they took before. The small programs over records and columns and those which sort are the same
within 2.5 %.

The compiler has 3,000 lines less. The machine code of the 15 pipelines grows by 1,540 bytes, for the rounds of several elements. No real program calls
`par_map`. Their machine code is 0.02 % smaller and their output is the same.

## Found on the way

- The lowering keeps what it has lowered by the address of the expression in the checked program. The first form of this plan lowered copies of the
  stages, and a copy at the address of a freed one got the value of the other. `staged_integer_sum_execution` found it. Captures are lowered from the
  program itself now.
- A stage which takes a whole record with a text was refused, because the part of the source had the type of an owned array.
  `par_map_gives_what_one_thread_gives` found it, hence rule 4.

## Left

- `par_map(f)` followed by `map`, `where`, `count`, `min`, `max` still writes the array, and so does a sum of floats, whose order is fixed. With 12
  elements this array makes `count` and `max` six times slower than one thread. The first three need nothing but more stages in the kernel now.
- `soa` sources run in one thread.

## Review

One independent reader compared about 6,000 generated pipelines with their form for one thread, and found no wrong result, no memory error and no
crash.

| Finding | Correction |
| --- | --- |
| `where` with `contains` before `par_map` was up to 1.9 times slower with 2 to 40 texts: each part prepared a searcher of its own | [Plan 488](488-search-without-preparation.md): nothing is prepared any more |
| `explain-opt` said that `chunks` before a `par_map` without a kernel is read in one | Such a source has the reason `pipeline-consumer`; `current_plan_chunks_rows_follow_the_consumed_representation` has the case |
| Documents 07, 11 and 17 described the kernel of the code generator as the present one | Corrected; the dated sections of 11 say that they are history |
| The weight counts a function which several stages call once | Said in the comment. The runtime looks at its clock a little later, nothing else |
