# `noalias` on every shared borrow of a header

**Current rule:** [plan 493](493-noalias-on-parameters.md), for the headers of `borrow mut` too, and some elements.

Candidate 7 of the [survey](456-survey-of-real-programs.md). [Plan 69](69-loop-facts-plan.md) states `noalias` on the
header of a `borrow` parameter only if the whole body writes no header, allocates nothing and calls nothing but checks.
Of the 430 functions of align-llm with such a parameter 374 are not of this kind, and the loop of the sampler is in one.
So LLVM read the length again for each of 152,000 entries, and kept the bounds check.

## Rule

What a shared `borrow` parameter points to stays as it is until the call returns. The language says so, and the checker
rejects each call which could break it. So the body needs no proof for `noalias`, which states just this beside
`readonly`. Only a raw pointer could get past the rules. A function which has a slot or a value of type `raw` states
nothing, as before.

The rest of plan 69 stays: the header is read once at the entry, and the classes of `!tbaa` are stated, only if the body
passes the former proof. A `borrow mut` never carries `noalias`, and neither does a declaration without a body.

## Closure matrix

| Who could write the header during the call | Why it does not | Owner |
| --- | --- | --- |
| `borrow mut` or `out` argument: the same place, its owner, or a field | Rejected | `no_call_may_write_what_it_borrows`, `out_arg_aliasing_another_arg_rejected` |
| A slice whose elements are headers | The same check follows the storage of both | `no_call_may_write_what_it_borrows` |
| An owner which moves into the call | Rejected | the same |
| A call through a function value | The same check | the same |
| A closure which the function calls | It captures no exclusive borrow, and a view which it captures is read-only | the same |
| A view of the same storage, passed by value | It is read-only, also through a copy in a `mut` local | the same |
| An element field of a fixed array, `rows[0].name`, beside `borrow mut rows` | Rejected | the same |
| An operand evaluated behind the borrow | Rejected, the owner has changed | the same |
| A task | It cannot modify captured backing | `task_capture_lifetime_and_access_matrix` |
| The result of the call, assigned to the borrowed place | A result is returned by value and stored behind the call | Reading |
| Two shared borrows of one place | Nobody writes, which `noalias` allows | `g1_two_views_of_one_buffer_stay_correct` |
| A raw pointer in the body | No `noalias` | `g1_no_tbaa_on_foreign_pointers`, fails without this rule |
| A C function which the body calls | It gets the data, not the header | Reading |
| A raw pointer in a function which it calls | The `unsafe` block must not write what is borrowed (`draft.md` §15) | None: a program which does it has no meaning |

## Measurements

Instructions, best of 3, before and after, with frozen inputs:

| | Before | After |
| --- | ---: | ---: |
| Sampler, with the start of the process | 218.8 M | 185.3 M (-15.3 %), cycles -9 % |
| Tokenizing, text of tokens, `--index`, small commands | | within 0.3 % |

The output of all these commands is the same bytes.

## What was tried

- The facts for all functions by force, as a ceiling: the same as the rule above. A first run by time showed 1 to 5 % for
  all programs, but the computer was busy, and instructions show nothing.
- Reading the header at the entry of each function with a shared borrow: the same 15.3 %. LLVM does it where it pays.
- `noalias` on all shared borrows, of records too: 0.2 % less code, within 0.3 % instructions. The rule would hold, but
  there is nothing to gain today.
