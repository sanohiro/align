# Nests whose views are apart

`to[i] = to[i] + xs[i * w + k]` in an inner loop over `k` loaded and stored the sum in each round, because `xs` might be `to`. [Plan 493](493-noalias-on-parameters.md)
said first that it is not, as the checker promises. That was wrong where the checker overlooks something, so headers alone kept it.
[Plan 489](489-one-check-for-a-nest.md) already copies a nest and asks one question in front. It now asks one more, and only the copy knows the answer.

## Rule

| Boundary | Rule |
| --- | --- |
| Which nest | One which plan 489 copies, with a loop in it. In front of a single loop LLVM asks by itself, and for 16 elements its choice not to is right |
| Which views | Slices and arrays of numbers which the nest reads by an index or writes, two to six of them, at least one written. Each slot is written at most once, outside of every loop, and neither in the nest nor behind it where the copy goes on. LLVM compares rounds of loops around the nest too, and another view would be another place there |
| The question | `ViewsApart(a, b)` for each pair with a written view: one ends before the other begins. If not, the nest runs as it did before plan 489, with its checks |
| What LLVM is told | `Function.apart` names the front, the blocks of the copy and the views. Each load and store there has a scope of its view in `alias.scope`, and those of the others in `noalias`. Two views which are only read are not compared |
| How long it holds | The front declares the scopes with `llvm.experimental.noalias.scope.decl`. If the function is inlined into a loop, each call has asked for its own views, and nothing is known about those of two calls |

Nothing here depends on the checker. An array which the function allocates itself is not asked about: LLVM knows it from the allocation.

## Closure

| Cell | Owner |
| --- | --- |
| Which views, and no question for one loop, one view, no write, a view for each round, one which changes, an array of the function | `views_which_are_set_apart` |
| The same numbers as one step after the other, for views from C which overlap in every way, touch or are the same, for `i64` and bytes, `borrow mut` and `out`, and for calls in a loop which read what the calls before them wrote | `a_nest_over_views_which_overlap_does_each_step_in_turn` |
| A view which is made behind the loop, in a block which the copy has too | `a_view_which_is_made_behind_the_loop_is_not_asked_about`. The reader of this plan found it: an older value of its slot was asked about |
| The scopes are declared once for each front, and no loop of the copy asks again | The same |
| Random nests, also with a source which overlaps the output | `fuzz/nests.py` of the [tools](optimization-loop-handoff.md#measure): 2,480 functions, no difference |

## What others do

- LLVM asks [in front of an innermost loop](https://llvm.org/docs/Vectorizers.html#runtime-checks-of-pointers) and only to use vectors. It does not
  move the sum of an outer element into a register for it.
- The [language reference](https://llvm.org/docs/LangRef.html#llvm-experimental-noalias-scope-decl-intrinsic) says that a scope is that of one execution of its
  declaration, and that copies of it get scopes of their own.
- C has `restrict`, and Rust has it from `&mut`. Both are promises of the source, not questions.

## Measured

Apple M1, cycles for each element:

| | Before | Now | C |
| --- | ---: | ---: | ---: |
| `matrix_rows` | 0.46 | 0.26 | 0.18 |
| `rows_of_caller` | 0.50 | 0.39 | 0.35 |
| `blur_clamped`, 16 and 4,000 | 8.80, 8.76 | 7.83, 8.10 | 7.49, 8.12 |

Real programs: the same instructions, all within 0.2 %. Building align-llm: the same.

## Left

- A nest over views which do overlap runs without its copy now. The checker refuses most such calls.
- Views of records and views made in a round are not asked about.
