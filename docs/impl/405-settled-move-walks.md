# Move diagnostics from the walks of the inference

`infer_return_provenance` walks every function with `MoveCheck` until the facts
about its callees stop changing, and drops the diagnostics of each walk. Then
`run_body_analysis_passes` walked every function once more with the final facts,
used only the diagnostics and dropped the inferred facts. The checked-HIR replay
does both again.

## Rule

The last walk of a function during inference keeps its diagnostics. They are the
final ones when that walk read nothing that changed afterwards.

| Boundary | Rule |
| --- | --- |
| Reads | `MoveCheck` reaches the facts about other functions only through `Tracked`, which notes each name. A function value whose target has no known name notes a read of everything. |
| Changes | Every change to an inferred fact has a number. A walk stores the number before it started. |
| Reuse | All names it read changed last before the walk, or nothing at all changed since for a read of everything. Otherwise the function is walked again, as before. |
| Constant inputs | Parameter modes, types and target ordinals do not change during inference. The table of function types does: inference refines the return provenance in it. `MoveCheck` reads only modes, parameters and results there, which stay. |
| Order | Diagnostics of moves and escapes still alternate function by function. |
| Check | Builds with debug assertions walk every function again and compare. |

The replay of checked HIR stays complete: it infers and reports from its own copy.
Owners are `move_diagnostics_come_from_walks_with_settled_summaries` and, through
the debug comparison, every test which compiles a program.

Visiting callees first was considered. The three programs need only 8 % more walks
than they have functions, so an order by calls has little to gain.

## Decision

Keep. Of the 2,981 functions of the align-llm main program two are walked again.
Apple M1, `emit-obj` with the release profile, user seconds, alternating runs.
Objects and diagnostics are identical, as are the diagnostics of another 199
consumer files.

| Program | Before | After |
| --- | ---: | ---: |
| align-llm main program, all units | 51.1 | 46.7 |
| align-pipeline main program | 20.0 | 19.0 |
| align-media `gpu-owner` | 4.1 | 3.7 |
