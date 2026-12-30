# Shared whole-value checks in producer validation

Compiling align-llm's `prompt_score` took 13.7 s, and two thirds of the
samples were in MIR producer validation. No XML is involved: the access
analysis with that name validates every owned value.

Storing a record into a slot requires a readable producer for each of its
owned leaves. The analysis asks about one leaf of a slot at a time, and the
equation of every leaf repeated this whole check for every store. A record
with L leaves and K stores cost L × L × K checks, each with a copied and
hashed path. [Plan 248](248-producer-query-reuse.md) reuses solved nodes, but
the equation for the next leaf still rebuilt all checks.

## Rule

* The owned leaves of a type are listed once per function graph.
* One analysis builds the whole check of a value or argument with a given type
  once. All equations hold a reference to the same list of inputs.
* The solver treats this list as one group. It becomes ready when its last
  input does, and it fails when one input is unreadable or invalid. A leaf that
  is known to be absent, such as the payload of `None`, satisfies the check as
  before. Each event visits the users of the group once.
* After a complete solve, an operand whose inputs are all final, present and
  readable is recorded in the graph's result cache. Later equations omit its
  check. Plan 248 already admits exactly such results as unconditional seeds,
  which are ready, readable and valid. Other outcomes are not recorded.
* An analysis which does not use the result cache does not use the record.

The set of accepted programs, diagnostics, MIR and objects does not change.

## Closure matrix

| Boundary | Invariant and owner |
| --- | --- |
| Solver | Groups and repeated inputs have equal values and equal invalid nodes. `shared_whole_checks_solve_like_repeated_checks` compares both on 20,000 generated graphs with absence, guards, copied bits, partial seed inputs, empty groups and inputs without a producer. Half have cycles. Only the acyclic half contains unreadable seeds: a cycle of those has no unique solution, with or without groups. |
| Identity | The key is the operand kind, its index and the expected type. `whole_checks_are_built_once_per_stored_operand` compares every leaf of every record slot with the repeated form, for valid stores, an unreadable argument and a value with one missing field. |
| Reuse | Cold and warm queries agree in both orders. `producer_query_cache_preserves_complete_results` uses the repeated form as its reference and gains a record joined in a loop. Call position stays outside the cache: `producer_query_cache_preserves_call_position`. |
| Seed inputs | Element-wise and native producers still list each input of a group separately. Existing producer owners. |
| Work | The first query builds one check per stored operand, and querying 23 more leaves builds none. Same owner as Identity. |
| Malformed input | All existing producer rejections remain. `align_mir` library tests. |

## Decision

Keep it. Apple M1, release compiler, `emit-obj`, release profile, cache and
runtime LTO off, one run each on an idle machine. Objects and diagnostics are
identical before and after in every row.

| Source | Before | After | Change |
| --- | ---: | ---: | ---: |
| align-llm `prompt_verifier_smoke` | 211.4 s | 65.7 s | −69% |
| align-llm `prompt_artifact_io` | 9.9 s | 4.2 s | −58% |
| align-llm `prompt_score` | 13.7 s | 6.1 s | −56% |
| align-llm `prompt_experiment` | 13.5 s | 7.6 s | −44% |
| align-llm `prompt_runtime_schema_smoke` | 6.9 s | 4.6 s | −34% |
| align-media `gpu-owner` | 6.0 s | 6.0 s | 0% |
| align-media `vace`, median of 5 | 4.49 s | 4.48 s | 0% |
| align-llm `tokenizer_qwen2` | 2.5 s | 2.5 s | 0% |
| align-voice `transformer` | 0.34 s | 0.34 s | 0% |

align-llm's `main` is rejected with the same diagnostic after 19.6 s instead
of 24.5 s.
