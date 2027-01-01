# Staged parallel integer sums

[Plan 486](486-par-map-by-its-time.md) widened this to all stages which have a range kernel: the filter
passes which the proof below protected are gone.

Extend the immediate transform-reduce in [§7.4](11-parallel-execution-optimization.md#74-transform-reduce-fusion--shipped-2026-07-26-chunk-sources-expanded-2026-07-27)
to integer `map` and `where` stages before an explicit `par_map`. The existing
Pure and worker-transfer checks still apply. Count/scatter runs the prefix
before any terminal call. Interleaving them requires proof that neither can
fail. MIR admits only checked integer and Boolean expressions on by-value
parameters, captures and literals, with wrapping arithmetic, comparisons,
bitwise operations, integer casts and division or remainder by a positive
literal. Unknown bodies and other expressions retain materialization.

## Closure matrix

| Boundary | Implementation and fallback | Regression owner |
| --- | --- | --- |
| Formation and use | Require the immediate source of a stage-free integer sum, a parallelizable scalar integer input, integer stage values and total callable bodies including the terminal. Keep direct scalar and chunk reduction unchanged. Named results, post-map stages, strict floating sums, unknown calls, indexing and variable divisors stay on existing paths. | `align_mir::current_plan_par_map_rows_follow_the_consumed_execution_form`, `par_map::staged_integer_sum_exclusions` |
| Construction and exits | Share source-first lowering with materialization. Evaluate stage then terminal captures once, stop on early exits before publication. Borrow named inputs and retain fresh owners through synchronous join. Reuse existing hidden-owner cleanup and branch, loop, `if`, `match`, `else`, `?` and `map_err` paths. Copy-only inputs to worker calls and scalar results introduce no move, source nulling, replacement or Drop. | `align_mir::current_plan_capture_termination_preserves_only_reached_decisions`, `par_map::staged_integer_sum_execution` |
| MIR and backend | Carry ordered stages on `ParMapReduce`. Share type remapping, target reachability, combined work hint, generated identities, signature and context checks. Reject malformed stage chains before code generation. A rejected element skips all later calls and contributes zero. Use one plain wrapping partial per range through unchanged A39. | `align_codegen_llvm::malformed_par_map_reduce_capture_operand_type_is_an_error_not_a_panic`, `par_map::staged_integer_sum_kernels`, `par_map::staged_integer_sum_execution` |
| Generated identity | Reuse the [existing mode and stage encoding](17-library-boundary-prerequisites.md). Admit only callable Map and Filter records on staged Reduce. Emit exactly one Reduce identity for that ordered chain, including its ABIs, capture types and work hint. Reject projection and specialized field/string filters. | `align_mir::generated_identity_codec`, `par_map::staged_integer_sum_kernels` |
| Compilation and allocation | Derive totality after monomorphization from available checked bodies only. Preserve interface records and cache identity through structural MIR and existing generated stage IDs. No survivor array, transformed payload or second traversal. Empty input and all-rejected ranges yield zero. | `par_map::staged_integer_sum_compilation_modes`, `par_map::staged_integer_sum_execution`, `par_map::staged_integer_sum_kernels` |

Measure the two [generated loops](optimization-references.md#generated-loops)
with the same source, inputs and scalar oracle before and after the change.
Check emitted calls and elapsed time separately from the correctness gate.
