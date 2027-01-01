# `noalias` on what parameters bring

`draft.md` §7 says that an `out` argument reaches no memory of another argument, so that the compiler can tell this to LLVM. It was told for the loop of
`map_into` alone. A `borrow mut` carried nothing, as [plan 69](69-loop-facts-plan.md) had decided. A loop which writes through either had to read the address and
the length of the array again for each element, and to keep each element in memory. None was in vectors if it wrote through a `borrow mut`, and the
product of two matrices took 4.6 times as long as it needs.

## Rule

In a function without a slot or a value of type `raw`:

| Pointer | `noalias` | Why |
| --- | --- | --- |
| The place of a header, `borrow` or `borrow mut` of a view or an array | Always | A view addresses elements, never the header of their owner, and the checker rejects one place twice |
| The elements of `out`, and of `slice` and `str` by value | If each parameter is a scalar or a plain `slice` or `str`, and none a `borrow mut` | The checker rejects a call whose `out` reaches another argument, and nobody writes the others |
| Any other | Never | |

A function without a body says nothing. A `borrow mut` whose drop state may change comes as a pair of pointers in one LLVM value, which takes no
attribute of a pointer.

The first version of this plan stated it for every pointer of a parameter, since `draft.md` has the checker reject each overlap. The checker overlooks
some, and programs which had been right gave other answers. Two kinds are closed with this plan: a fixed array or a field which goes by `borrow mut`
beside its own view, and an owner which moves in beside its view, which could read freed memory. [The others](optimization-loop-handoff.md#defects-found-and-not-fixed)
are left, and the rule above does not depend on them. A matrix of 17 ways to own and write, 13 ways to hold a view and 6 ways to pass both, 1,160 programs,
compares `dev`, where the attribute changes nothing, with `release`: 106 of the 310 accepted ones differed with the first version, none do now.

`readonly` stays on `borrow` alone. An array which comes by `borrow mut` as a bare pointer now also has the facts of its header, `nonnull`, 16 bytes and
their alignment, which it lacked because its type can have a drop flag.

Plan 69 gave as its reason that an aliasing pair of arguments would become undefined behaviour and no diagnostic. The diagnostic comes from the
checker, and stays.

A C program which calls a function kept by `--export` has to follow the same rule. [The guide](../guide/16-toolchain.md) says so.

## What others do

rustc gives `noalias` to [`&mut T` and to `&T`](https://github.com/rust-lang/rust/blob/16c1e12ad7d2c99998ff054021b22fd862b4ec96/compiler/rustc_ty_utils/src/abi.rs#L350-L372)
without interior mutation, slices among them, and Swift to [`inout`](https://github.com/swiftlang/swift/blob/6228f6664b2322eb531f7f50b416650618600585/lib/IRGen/GenCall.cpp#L363-L377).

## Closure

| Cell | Owner |
| --- | --- |
| Which functions say it for elements, and that a record, an option, a closure, an owner, a `soa` or a `borrow mut` beside them stops it | `loop_facts::noalias_on_views_by_value_and_outputs` |
| A `borrow mut` has the facts of a header and no `readonly` | `g1_mutable_header_attributes` |
| A body with a `raw` | `g1_no_tbaa_on_foreign_pointers` |
| A declaration without a body | `imported_view_headers_state_no_noalias` |
| Calls which the checker rejects | `no_call_may_write_what_it_borrows` |
| Calls which it must still accept | `a_call_takes_an_owner_beside_what_it_does_not_own`; 506 programs of this repository and its consumers, of which one changed, `examples/multimodal/observer.align`, which read a view of a request after giving the request away |
| Two reads of one array | `g1_two_views_of_one_buffer_stay_correct` |
| A loop which writes through each of the three has vectors | `loops_which_write_through_parameters_keep_what_they_read` |

## Measured

Apple M1, cycles for an element. The first four are functions which C calls:

| | Before | Now |
| --- | ---: | ---: |
| `y[i] = y[i] + k * x[i]`, `borrow mut y: array<f64>` | 1.51 | 0.54 |
| 32 rows times numbers, added to a `borrow mut` array or slice | 1.20 | 0.56 |
| Counts of bytes in a `borrow mut` array | 1.16 | 0.88 |
| The same rows, with `out` and in a product of two matrices (`matrix_rows`) | 0.46 | 0.26 |
| `rows_of_caller` of `bench/areas`, rows into a `borrow mut` slice | 1.30 | 0.50, C 0.35 |
| A blur (`blur_clamped`), 16 and 4,000 elements | 8.8, 8.8 | 7.7, 8.1 |
| `neighbours`, 16 elements | 1.14 | 1.5 to 1.7, C 1.52 |

C takes 0.18 for `matrix_rows`, because clang makes one operation of a product and a sum, which the language does not allow here without `mul_add`. 0.25 is
what an M1 can do with two. `neighbours` is the one which lost: without the question whether the arrays overlap LLVM takes vectors for 16 elements too, and the
last ones are done one by one. Everything else of 189 small programs is within what two runs differ.

Real programs of align-llm, align-media and align-voice take as many instructions as before, within 0.6 %.

## Left

- The pair of pointers of a `borrow mut` whose drop state may change.
- Elements beside a `borrow mut`, which would bring rows from 0.56 to 0.26 cycles. It needs a checker without the gaps.
- The elements behind a `borrow mut` of an array which owns them. They are nobody else's, but LLVM has no attribute for what a loaded pointer addresses.
