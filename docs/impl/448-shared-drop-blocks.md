# Variants which own the same share one block of their drop

`pkg.db.Error` has thirteen variants which own memory, seven with a `NativeError` of seven texts and six
with a `ContractError` of three. Its drop switched to a block for each, with 67 frees in all, and it is
written out wherever an error may end. `sqlite.execute_prevalidated` has seven such places: 471 frees and
5,700 lines of optimized IR, once for every type of parameters, `rows_prevalidated` five such places.
Together these two had fourteen copies with 63,000 of the 300,543 lines of align-pipeline.

## Rule

| Boundary | Rule |
| --- | --- |
| Which variants share | Those whose payloads with something to free have equal types at equal places, in the same order. Payloads without anything to free do not count: `E(i64, string)` and `F(f64, string)` share. |
| How | The switch on the tag names one block for them. Nothing is added at run time: the same load, the same switch, the same frees. |
| What stays | A variant without anything to free has no case. The order of the frees within a variant. A tag of zero in storage which was cleared. |
| Not `Option` and `Result` | `Option` has one payload. A `Result` whose two types are equal would share, but none of the five consumers has one. |
| Every place | Drops of values, of fields, of elements and of what a private function for a struct frees go through the same emitter, `emit_drop_at_iterative_in`. |

## Owner

| Cell | Owner |
| --- | --- |
| Which variants share, and the frees which are left, for seven sums, one of them with two handles which are both a pointer | `variants_which_own_the_same_share_one_block_of_their_drop` |
| Eleven variants, each alone and as the error of a `Result`, with every option filled or empty: everything is freed when they end | `every_variant_of_a_sum_frees_what_it_owns_once` |

Five changes are found: places not compared, types not compared, neither compared, nothing shared, and
a variant which shares but has no case. The program finds the first, the third and the last. The second
is found by the handles and by an array beside a text.
All 5,448 tests of the compiler and the driver pass on macOS ARM64. Linux was not run. The
places come from the layout of the target, and where they and the types are equal the frees are too.

## Decision

Keep. Compared with plan 446, on macOS ARM64. Frees and lines are counted after LLVM's `O2`, the
instructions are those of `alignc emit-obj` for all units.

| align-pipeline | Before | After | Change |
| --- | ---: | ---: | ---: |
| Calls of `align_rt_free` | 9,018 | 4,388 | -51 % |
| Lines of optimized IR | 300,543 | 256,199 | -15 % |
| Machine code, bytes | 738,172 | 715,420 | -3 % |
| Instructions of the compiler, thousand million | 149.2 | 135.7 | -9 % |

The machine code shrinks less because LLVM's last passes had joined many of these blocks. `store.align` of the
same program alone takes the compiler 9 % less and keeps its size. align-llm, whose sums own little, has
0.1 % less code and align-edit the same. No speed at run time is claimed.

No other project was read. The cause was in the generated code itself.

## Not kept

| Trial | Result |
| --- | --- |
| Freeze each scalar of a payload apart, up to 2, 4, 8 or 24, and not the payload as a whole. A payload of two halves, as `Error`, is taken apart, frozen and put together again 1,400 times in align-pipeline | Machine code 0 to +0.6 %, compiler ±0.2 %. The IR keeps the shape, and LLVM's last passes already remove it |
