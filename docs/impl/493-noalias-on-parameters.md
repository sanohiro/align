# `noalias` on what parameters bring

`draft.md` §7 says that an `out` argument reaches no memory of another argument, so that the compiler can tell this to LLVM. It was told for the loop of
`map_into` alone. A `borrow mut` carried nothing, as [plan 69](69-loop-facts-plan.md) had decided. A loop which writes through either had to read the address and
the length of the array again for each element, and to keep each element in memory. None was in vectors if it wrote through a `borrow mut`, and the
product of two matrices took 4.6 times as long as it needs.

## Rule

A function writes what its caller can see only through `borrow mut`, through `out`, and into an owner which moves in. The checker rejects a call if
another argument reaches what one of the first two may write. So each pointer which a parameter brings carries `noalias`:

| Parameter | The pointer | Why |
| --- | --- | --- |
| `borrow mut` of any type | The place | No other argument reaches it |
| `out` slice | The elements | The same |
| `borrow` of any type | The place | Nobody may write it. [Plan 463](463-noalias-on-shared-borrows.md) had this for headers |
| `slice`, `str` by value | The elements | Nobody may write them, and `noalias` says nothing of memory which is only read |

Not:

1. In a function with a slot or a value of type `raw`, as before. A function without a body says nothing either.
2. On a view by value if the function also takes an owner by value. `f(xs, xs[0..2])` passes the checker though `xs` moves, which is
   [a defect of its own](optimization-loop-handoff.md#defects-found-and-not-fixed).
3. On a `borrow mut` whose drop state may change. It comes as a pair of pointers in one LLVM value, which takes no attribute of a pointer.
4. On the elements behind a `borrow mut` of a slice or an array: their address is read from the header. Two such parameters may address one array by
   two views.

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
| Each mode carries it; a view beside an owner which moves in does not; a record or a fixed array by value has no pointer | `loop_facts::noalias_on_views_by_value_and_outputs` |
| A `borrow mut` has the facts of a header and no `readonly` | `g1_mutable_header_attributes` |
| A body with a `raw` | `g1_no_tbaa_on_foreign_pointers` |
| A declaration without a body | `imported_view_headers_state_no_noalias` |
| A partition which only declares a function looks at its body | `thin_lto_cache`, unchanged |
| Each way to reach by another argument what a `borrow mut` or an `out` may write is rejected: the place twice, its owner, a field, a view with a name, from a function, in an option or in a record, by a function value, a text, bytes of a buffer, a replaced view, an owner which moves | `no_call_may_write_what_it_borrows`, 23 programs |
| Two reads of one array | `g1_two_views_of_one_buffer_stay_correct` |
| The kernel of `par_map`, whose input and captures may be views of one array | Only read; the output is new. `par_map` |
| A loop which writes through each of the three has vectors and no question whether arrays overlap | `loops_which_write_through_parameters_keep_what_they_read` |

## Measured

Apple M1, cycles for an element. The first four are functions which C calls:

| | Before | Now |
| --- | ---: | ---: |
| `y[i] = y[i] + k * x[i]`, `borrow mut y: array<f64>` | 1.51 | 0.54 |
| 32 rows times numbers, added to a `borrow mut` array or slice | 1.20 | 0.26 |
| Counts of bytes in a `borrow mut` array | 1.16 | 0.88 |
| The same rows, with `out` and in a product of two matrices (`matrix_rows`) | 0.46 | 0.26 |
| `rows_of_caller` of `bench/areas`, rows into a `borrow mut` slice | 1.30 | 0.38, C 0.35 |
| A blur (`blur_clamped`), 16 and 4,000 elements | 8.8, 8.8 | 7.7, 8.1 |
| `neighbours`, 16 elements | 1.14 | 1.51, C 1.51 |

C takes 0.18 for `matrix_rows`, because clang makes one operation of a product and a sum, which the language does not allow here without `mul_add`. 0.25 is
what an M1 can do with two. `neighbours` is the one which lost: without the question whether the arrays overlap LLVM takes vectors for 16 elements too, and the
last ones are done one by one. Everything else of 189 small programs is within what two runs differ.

Real programs, instructions: `--inspect-gguf` and `--model-ir` of align-llm 1.9 % fewer, tokenizing 0.8 % fewer, `finish` of align-media 1.4 % more with 1 %
more cycles, all others within 0.1 %. The code of align-llm is 3.6 KB smaller.

## Left

- The pair of pointers of a `borrow mut` whose drop state may change.
- `soa` by value, and views inside of records.
- The elements behind a `borrow mut` of an array which owns them. They are nobody else's, but LLVM has no attribute for what a loaded pointer addresses.
