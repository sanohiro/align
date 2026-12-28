# Scalar sort reuse

This extends the unique-dead proof in doc-10 §8.1 for a single use of a
fresh named buffer. It changes no source types, interface records, runtime
entry points or ordering semantics. The two optimizations are independent.

| Boundary | Admitted lowering and fallback | Owner in `align_driver` |
| --- | --- | --- |
| Identity key | Only a checked lifted scalar function returning its sole by-value parameter unchanged, with no captures or other work, and equal element and key types. Use the direct stable sorter, including its existing float path. Keep ordinary decoration for other keys. | `buffer_donate::identity_sort_key`, `sort_adaptive` |
| Formation and construction | In one straight-line block, subject to [Plan 332](332-iteration-sort-reuse.md) inside loops, find a direct heap `array_builder` declaration, its consuming `build()` into an immutable local and a later direct sort initializer of another local. [Plan 362](362-returned-sorts.md) also admits a direct function result with zero initial capacity. Require individual cleanup slots for both original owners. Admit only Copy scalars of identical type. No parameter, region, join, tuple projection, pipeline stages or replacement. | `buffer_donate::named_sort_reuse` |
| Exclusive use | Walk checked body events, including nested blocks and unreachable code. Builder occurrences must be push, append, length or the single build receiver. The built array has exactly one reference in the entire body, the bare sort source. Reject other place roots including writes and JSON, captures of that source, aliases, earlier reads, later uses and consumers in a deeper loop. Local identity uses checked slot IDs, never source spans. | `buffer_donate::named_sort_exclusions` |
| Transfer and exits | Keep the source slot armed through intervening statements and capture evaluation. Only after successful evaluation and the existing donation decision transfer the unchanged header and clear its drop flag with the ordinary move protocol. The existing sort result owns the sole release, replacement and return. Early return, `?`, `else`, `map_err`, `match`, `if` and loop exits before that point retain ordinary cleanup. No control-flow join supplies either owner. | `buffer_donate::named_sort_execution` |
| Reuse authority | Keep the existing arena, layout, measurement toggle and plan gates. Disabled or unproven cases keep ordinary allocation and copying. No change to capture order, abort behavior, runtime allocator or borrowed input handling. | `buffer_donate::named_sort_reuse`, `buffer_donate::named_sort_execution` |
| Compilation modes | Recompute from validated local bodies after monomorphization in whole-program and per-unit lowering. No imported declaration proves identity or uniqueness. Validation and malformed-input rejection remain upstream. | `buffer_donate`, shared checked-HIR validation |

The Plan 09 selector and `current_plan_sort_terminals_use_the_shared_donation_selector`
cover both positive and aliased named sources.

Measure the generated scalar identity and index-sort binaries against the
same inputs before the change. Inspect allocation sites and elapsed time
separately from correctness tests.
