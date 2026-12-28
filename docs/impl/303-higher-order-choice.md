# Two-target higher-order loop calls

The [higher-order probe](optimization-references.md#higher-order-calls-and-fusion)
loses both callback identities at the join before a local loop. Keep the
call on each edge during MIR construction. Existing function-address
lowering and LLVM's ordinary inliner then see one target per call. No new
MIR operation, inline directive, public interface or runtime entry point.

## Implementation closure matrix

| Boundary | Proof and fallback | Owner in `align_driver::fn_values` |
| --- | --- | --- |
| Formation | After validation and monomorphization, admit a caller consisting of one immutable function binding and a direct return or tail call. The two `if` arms are distinct bare function values with no environment. The shared total-integer proof admits at most 16 expression nodes per target here. Keep closures, mutable values, aliases, unknown calls and larger bodies on the general path. | `loop_choice_shapes`, `higher_order_capturing_closure` |
| Call and cost | Accept up to four by-value local or literal arguments and an integer result. The helper has a single immutable callback parameter alongside integer, Boolean or integer-slice parameters. Require at most 48 statement and expression nodes, one loop and one syntactic callback invocation inside it. Expand once per caller. No nested choice product, loop cloning in MIR or recursive expansion. | `loop_choice_shapes`, `loop_choice_optimized` |
| Evaluation and exits | Evaluate the original condition once. On the selected edge construct the checked function address, load the original arguments in order and call the same helper. Preserve zero trips. Early exits from the condition retain ordinary lowering. Other joins, `match`, `else`, `?`, `map_err`, loop-produced targets and later reassignments supply no proof. | `loop_choice_execution`, `loop_choice_shapes` |
| Ownership and ABI | Existing Copy slot and direct-call lowering keep parameter modes and function-value signature facts. No Move, source clearing, dynamic cleanup bit, replacement, Drop or allocation is introduced. Use ordinary exit cleanup. Exclude callers with Drop locals, owned arguments or owned results. | `loop_choice_shapes`, `owned_local_moved_through_an_indirect_call_no_double_free` |
| Compilation | Whole-program and per-unit lowering use the same validated bodies. Interface-only imports cannot prove target cost or loop structure. Preserve checked-HIR rejection and existing structural MIR/cache identity. | `loop_choice_requires_bodies`, `loop_choice_shapes`, `loop_choice_optimized`, shared checked-HIR validation |

Measure optimized loop calls, local text size and compile time alongside
the selected-target timings on the original probe. Timing is local evidence.
