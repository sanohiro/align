# The front end along the graph of units

Candidate 5 of the [survey](456-survey-of-real-programs.md#5-the-front-end-along-the-graph-of-units).

A build from nothing checks and lowers one unit after the other on the main thread. A unit needs the interfaces of its
imports and nothing else, so units which do not import one another can be checked at the same time.

## Ceiling

The times of all units of a build were written down and put into a model with eight threads. For today's order the
model gives 14,616 ms for align-llm, and 14,618 were measured. With the front end along the graph it gives 8,650 ms,
and 8,680 if objects are still queued in the order of today. If units also waited for the effects of their imports in
that order, it would be 11,060. align-pipeline goes from 5,041 to 4,490. Efficiency cores are not in the model.

## Rules

A unit goes through three steps. Only the second leaves the main thread.

| Step | What it does | When |
| --- | --- | --- |
| Prepare | Key and lookup of the cache, interfaces of the imports rendered and parsed, facts of the imports collected, memo | When all imports, also the indirect ones, are settled. The first such unit in the order of the walk goes first |
| Check | Checks, lowers, certifies, makes the summary and its hashes. It reads the unit, the parsed interfaces and the facts, and has no effect outside its result | On a thread of its own, up to the number of jobs |
| Commit | Diagnostics, publication lock, static inputs, memo and cache, the queue of the code generator | In the order of the walk |

A unit is settled when its summary can be read or it is known that there will be none. Checks and objects share the
slots of `-j`, and a waiting check goes before a waiting object, because other units wait for it.

One thread does the same steps for one unit after the other, as before: with `-j 1`, for located MIR and the test
overlay, which read the `SourceMap`, for the two-phase entry points of the library, and after an error in loading, since
a cycle of imports has no order. Taking the longest chain first instead of the order of the walk gains nothing in the
model.

## Closure matrix

`F` is `front_end_tests::threads_change_nothing_that_a_walk_gives`, which compares one thread with 2, 3 and 8 over a
graph of 13 units whose first takes longest. `S` is the last part of
`whole_program_and_per_unit_checks_publish_the_same_producer_descriptor`. Both turn the memo off: with it the second walk
checks nothing.

| Cell | Rule | Owner |
| --- | --- | --- |
| State shared by checks | Checks read the parsed units, interfaces and facts, which nobody writes. Beside these there are switches of the environment, the memo behind its lock, and the target, which is resolved once. The statics of the checker are of single threads, and only in tests | Audit of 2026-12-31; the compiler refuses a shared `Cell` or `Rc` |
| Order of diagnostics | Each unit collects its own, and commits append them | `F`, with warnings and with errors |
| A unit with errors | It is settled when its check ends. Importers do not see it and report so, as before | `F` |
| A cycle of imports | One thread | `F` |
| Descriptors | Resolving their files can fail in the commit, and importers must not see the unit then. It is settled by its commit | `S`, which fails if importers do not wait |
| Numbers of files | The interfaces of all units get their numbers before the first check. Files of descriptors follow behind them, where they stood between them before | `F`, which fails without this; `a_reserved_file_keeps_its_id` |
| Order of units, objects and hashes | The queue of the code generator is filled by commits | `F`; `pipeline_is_byte_identical_to_two_phase_build` |
| Cache and memo | Lookups in the preparation, publication in the commit, both on the main thread. A unit from the memo which the cache lacks is published in its preparation | `cache_product_selects_exact_work`, `unit_cache`, `inprocess_memo` |
| Number of threads at work | At most `-j`, for checks and objects together | `checks_and_objects_share_the_jobs` |
| Order of the slots | A waiting check goes first, and an object takes what is left | `a_check_goes_before_an_object`, `an_object_takes_the_slot_beside_a_check` |
| Panic of a check | It goes on in the main thread after the other checks have ended. The slot is given back | `a_panic_in_a_check_reaches_the_caller` |
| No thread to be had | The main thread checks the unit, without a slot | `F` with threads refused |
| Stack | 8 MiB, what the main thread has | Reading |

## Measurements

Apple M1 with four fast and four efficient cores, `apps.py builds 2`, `c460` and this in turn:

| | Before | After |
| --- | ---: | ---: |
| align-llm from nothing | 14.23 s, CPU 50.0 s | 11.13 s, CPU 61.0 s |
| align-pipeline from nothing | 5.06 s, CPU 18.6 s | 4.65 s, CPU 19.6 s |
| One body changed | 1.64 s and 0.69 s | 1.64 s and 0.66 s |
| Nothing changed | 0.73 s and 0.63 s | 0.81 s and 0.61 s |

So a build of align-llm from nothing takes 22 % less time, and one of align-pipeline 8 %. The model promised more: the
efficient cores, idle before, now do a part of the work and take longer for it, which is where the CPU time comes from.
The most memory a build of align-llm takes goes from 420 to 583 MB. When the computer was busy with other work, the
gain was 10 %.

The programs, warnings included, are the same bytes as before, on one and on eight threads. The only difference is the
path of the runtime archive, which is part of the program and different here.
