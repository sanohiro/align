# Numbered nodes in the producer solver

The producer solver of [Plan 379](379-shared-producer-checks.md) kept every
relation and every state in hash maps keyed by node. A node owns a path, so
each of its four phases hashed and copied paths for every edge. In
align-pipeline's main program the solver was 8% of the compile samples.

The solver now numbers the nodes once. Inputs, checks, reverse edges and
states are arrays indexed by that number. An input without an equation has a
number of its own which never becomes ready. The phases, their order and the
merge rules are unchanged. The result is one state per equation, so the
analysis writes it to the result cache without a second pair of maps.

| Boundary | Owner |
| --- | --- |
| Equal states and equal invalid nodes | Compared once with the previous solver on the 20,000 graphs of `shared_whole_checks_solve_like_repeated_checks`, in shared and repeated form: no difference. The old solver is not kept. |
| Phases, cycles, guards, missing inputs | existing `producer_fixed_point_*` tests and the generated graphs |
| Reuse and publication | existing `producer_query_cache_*` tests |

Keep it. Apple M1, release compiler, `emit-obj`, release profile, alternating
order, user time of two runs each. Objects and diagnostics are identical.

| Source | Before | After |
| --- | ---: | ---: |
| align-pipeline main program | 24.4, 25.1 s | 22.8, 23.0 s |
| align-llm `prompt_score` | 6.18, 6.25 s | 6.05, 6.08 s |
| align-media `vace` | 4.69, 4.64 s | 4.70, 4.73 s |
