# `noalias` on borrowed headers

A `borrow mut` of a view or an array carried no `noalias`, as [plan 69](69-loop-facts-plan.md) had decided. A loop which writes through it had to
read the address and the length again for each element, and none was in vectors.

## Rule

In a function without a slot or a value of type `raw`, the pointer to a header carries `noalias`, whether it comes by `borrow` or by `borrow mut`. A view
addresses elements, never the header of their owner, and the checker rejects one place twice. Elements say nothing.

A function without a body says nothing. A `borrow mut` whose drop state may change comes as a pair of pointers in one LLVM value, which takes no
attribute of a pointer.

The first version stated it for the elements of `out`, of a `borrow mut` and of views by value too, since `draft.md` has the checker reject each overlap.
The checker overlooks [some](optimization-loop-handoff.md#defects-found-and-not-fixed), and programs which had been right gave other answers. The second
version asked that all parameters be plain ones. A function between the two, which takes the array by `borrow mut` and passes both on, got past that. So no
rule about one signature is enough, and elements wait for a checker which overlooks nothing.

With this plan the checker also rejects an owner which moves into a call beside a view of it. The callee may free it, and the view could read freed memory.
The same goes for a fixed array or a field which goes by `borrow mut` beside its own view.

`readonly` stays on `borrow` alone. An array which comes by `borrow mut` as a bare pointer now also has the facts of its header, `nonnull`, 16 bytes and
their alignment, which it lacked because its type can have a drop flag.

Plan 69 gave as its reason that an aliasing pair of arguments would become undefined behaviour and no diagnostic. The diagnostic comes from the
checker, and stays.

## What others do

rustc gives `noalias` to [`&mut T` and to `&T`](https://github.com/rust-lang/rust/blob/16c1e12ad7d2c99998ff054021b22fd862b4ec96/compiler/rustc_ty_utils/src/abi.rs#L350-L372)
without interior mutation, slices among them, and Swift to [`inout`](https://github.com/swiftlang/swift/blob/6228f6664b2322eb531f7f50b416650618600585/lib/IRGen/GenCall.cpp#L363-L377).

## Closure

| Cell | Owner |
| --- | --- |
| Elements say nothing, and two calls which the checker overlooks give the right answer | `loop_facts::elements_which_two_arguments_reach_state_no_noalias` |
| A `borrow mut` has the facts of a header and no `readonly` | `g1_mutable_header_attributes` |
| A body with a `raw` | `g1_no_tbaa_on_foreign_pointers` |
| A declaration without a body | `imported_view_headers_state_no_noalias` |
| Calls which the checker rejects | `no_call_may_write_what_it_borrows` |
| Calls which it must still accept | `a_call_takes_an_owner_beside_what_it_does_not_own`; 506 programs of this repository and its consumers, of which one changed, `examples/multimodal/observer.align`, which read a view of a request after giving the request away |
| Two reads of one array | `g1_two_views_of_one_buffer_stay_correct` |
| A loop which writes through a `borrow mut` or an `out` has vectors | `loops_which_write_through_parameters_keep_what_they_read` |

### An owner beside its view

Five reviews in a row found one more way in which a view gets past this check, or one more call which it refuses wrongly. Each was corrected by itself. So the
ways are written down here as a table, and `no_argument_views_what_another_one_ends` in `argument_views.rs` tries each combination, 950 calls, twice: with a
view of the owner, which has to be refused, and with a view of something else, which has to be accepted. It found none which was wrong.

| Axis | Values |
| --- | --- |
| What the call does to the owner | takes a text, an array, a buffer, a record, a field of a record; writes an array, a fixed array, a buffer, a record |
| How the view comes to be | by name; chosen by `if`, `match` or `else`, from either side; bound, cut or assigned in a block, behind a branch or in a loop; given back by a function; out of a field, an element, a tuple, an `Option`, a `Result` or a sum type; written by a call which has it as `borrow mut` |
| What the argument is | the view, a record with it, an `Option` with it |
| Order | owner first, view first |
| Callee | a function, a function value |

A new kind of expression which can give a view gets a row in `WAYS` there, and a new kind of owner one in `OWNERS`.

## Measured

Apple M1, cycles for an element. The first four are functions which C calls:

| | Before | Now |
| --- | ---: | ---: |
| `y[i] = y[i] + k * x[i]`, `borrow mut y: array<f64>` | 1.51 | 0.54 |
| 32 rows times numbers, added to a `borrow mut` array or slice | 1.20 | 0.56 |
| Counts of bytes in a `borrow mut` array | 1.16 | 0.88 |
| `rows_of_caller` of `bench/areas`, rows into a `borrow mut` slice | 1.30 | 0.50, C 0.35 |

Real programs of align-llm, align-media and align-voice take as many instructions as before, within 0.6 %.

## Left

- The pair of pointers of a `borrow mut` whose drop state may change.
- `noalias` for elements. `matrix_rows`, which writes to an `out`, would take 0.26 instead of 0.46 cycles, and rows in a `borrow mut` 0.26 instead of 0.56.
- The elements behind a `borrow mut` of an array which owns them. They are nobody else's, but LLVM has no attribute for what a loaded pointer addresses.
