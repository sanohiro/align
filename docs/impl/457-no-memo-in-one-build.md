# No memo in one build of the command line

Candidate 1 of the [survey](456-survey-of-real-programs.md#1-no-memo-in-one-build-of-the-command-line).

`align_driver::memo` keeps checked units, lowerings and objects for a process which compiles the same input twice.
`alignc` compiles once and exits, except with `--watch`. For each unit it still wrote the checked HIR as hexadecimal
text to hash it, wrote the MIR again for the key of the object, read the object back, and kept copies of all of them.

## Rule

| Process | Memo | Reason |
| --- | --- | --- |
| `alignc` with any verb except `db` | off | One compilation. `memo::stats()` at the end showed no hit. The retry after a damaged cache entry (`StaleCacheEntry`) is a second one, and compiles all units again |
| `alignc build --watch` | on | Compiles again in one process |
| `alignc db ..` | on, as before | Returns before the switch, and was not examined: it needs a database |
| The library, the REPL, tests | on, as before | Repeated compilations |

The switch is `memo::set_enabled`, which exists already, in `main` after the options are read. A memo which is off makes
no key, no lookup and no copy. The cache on disk has its own keys and does not change.

No hit was seen in `build` from nothing, unchanged, after a comment, a body and an interface had changed, without the
cache and with `--thin-lto`, nor in `run`, `check`, `emit-hir`, `emit-mir`, `emit-llvm`, `emit-obj`, `emit-interface`,
`explain-opt` and `size`, all on align-pipeline or a program of two units. `test` ends without printing its counts; it
walks the units once (`run_test`).

## Measurements

align-llm from nothing, `ALIGNC_CACHE=off`, Apple M1, `trials/build_switches.py`:

| | Before | After |
| --- | ---: | ---: |
| Instructions, thousand million | 350.5 | 342.7 |
| Peak memory, MB | 544 | 336 |

In time, `apps.py builds 2` shows 11.69 and 11.52 s from nothing, less than the difference between two runs, and no
change for one body changed (1.58 and 1.57 s) and nothing changed (0.69 s). The gain is memory first. The objects of
align-pipeline are the same bytes, and so is the program of align-llm with the memo on and off in one compiler.

## Owners

`inprocess_memo` compares output with the memo on and off (`disabled_memo_is_a_complete_bypass`) and holds every other
rule of the memo. `c_driver` runs `--watch` over several revisions
(`watch_reuses_the_selected_driver_for_each_revision`) and every verb. That `alignc` turns the switch has no owner of
its own, since nothing which a user sees depends on it.
