# Ask about effects and types only where an answer is needed

Candidate 6 of the [survey](456-survey-of-real-programs.md).

## Ceiling

Counted in a build from nothing, and sampled on one thread. A unit without exports which take callbacks needed 14 solves:

| | align-llm, 229 units | align-pipeline, 29 units |
| --- | ---: | ---: |
| `solve_fn_type_effects`, calls | 3,213 | 413 |
| its part of the front end | 6 % | 10 % |
| `fn_effect_leaf_paths`, calls | 2,769,969 | 1,084,066 |
| different questions within a unit | 42,424 | 3,718 |
| its part of the front end | 5.2 % | 5.4 % |
| `storage_type_paths`, calls | 3,801,080 | 1,310,962 |
| different questions within a unit | 16,931 | 1,815 |
| its part of the front end | 4.4 % | 7.5 % |

The first row contains a part of the third. A memo behind both walks could save at most a tenth of the front end, less
the cost of looking up and copying lists. Most questions however came from few places which need no answer, or ask the
same again and again. So the places are changed, and there is no memo behind the walks.

## Rules

1. The effects of all functions are solved for the callbacks of SQLite only if a body has a descriptor of one. This was
   done for each unit in the check, in the replay and before MIR.
2. The solves for one exported function after the other, which look for a callback on its way into a `par_map`, are done
   only if the unit has a `par_map`. All they report is about one. The sites of `par_map` are found by the walk over the
   body and do not depend on a solve, so the first solve knows them all. Most of the gain is the last solve, which
   restored the state after those for exports, also where there were none.
3. Whether a value of a type needs a snapshot of what it borrows is kept for each type during the check of one function.
   The replay checks with its own `MoveCheck` and sees no answer of the first check.
4. The types through which unknown functions can come in are a set. Each call added the type of its result again.

## Closure matrix

| Cell | Rule | Owner |
| --- | --- | --- |
| Descriptor of an Impure, Pure and unknown callback | Bound as before | `a_sqlite_callback_of_unknown_effect_is_rejected`; Pure and Impure in the registration tests of `pkg_db_callbacks` |
| A callback of an export which reaches a `par_map` | Rejected as before | `exportable_internal_parallel_boundaries_are_open_world`, `exportable_callback_dispatch_cannot_hide_a_parallel_boundary`, `a_par_map_in_the_program_restores_the_open_world_dispatch_rejection` |
| The same without a `par_map` | Allowed as before | `the_documented_handler_example_compiles_against_the_real_pkg_web` |
| Effects in interfaces | `fn_effects` still solves for each export | Interfaces of both programs are the same bytes |
| Types without parts, builders, arrays, tagged types | The answer is that of the former expression | Snapshot and mutable-view tests of `align_sema` |

## Measurements

`check-per-unit`, instructions, which the load of the computer does not change:

| | Before | Rules 1 and 2 | All |
| --- | ---: | ---: | ---: |
| align-llm | 88.8 G | 84.7 G | 80.6 G (-9 %) |
| align-pipeline | 27.4 G | 25.6 G | 23.6 G (-14 %) |

The user time of both, one run each, falls from 8.77 to 8.33 s and from 2.70 to 2.34 s. A whole build of align-pipeline
takes 3 % fewer instructions. Its time could not be told apart on a computer which was busy with other work.

MIR and interfaces of both programs, and messages and MIR of 24 sources of the other consumers, are the same bytes.

## What was left

`infer_return_provenance` is now 47 % of the check on one thread: it runs the move checker for functions until their
summaries settle, and the check and the replay each do so. Whether functions are checked more often than needed is a
question of its own.
