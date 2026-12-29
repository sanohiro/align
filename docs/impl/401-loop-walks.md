# Walks of a loop body in the move check

`MoveCheck::loop_moves` walked every loop body at least three times: once to find
the moves on the back-edge, at least once to see that the borrow state at the loop
head had settled, and once more to report diagnostics and collect the breaks. For
nested loops these numbers multiply, and the check runs twice per function, once
in the checker and once when the MIR boundary replays its facts.

The last walk started from the state which the walk before it had already used:
the settled head is the head that walk began with. The two could only produce the
same result. Now every walk collects its diagnostics and breaks, and the one which
leaves the head unchanged is the last. A loop in which no fact changes needs one
walk, and one with a move on its back-edge needs two.

A discarded walk drops its diagnostics and the identities which suppress a second
report of the same error, and the pending task conflicts start from the state at
the loop entry, as before.

| Boundary | Owner |
| --- | --- |
| Number of walks, one report from nested loops | `nested_loops_are_walked_once_per_change_of_the_loop_head` |
| Moves, borrows, breaks and drops in loops | The existing `align_sema`, `borrow_liveness` and `m*` driver targets |

## Decision

Keep. Apple M1, `emit-obj` with the release profile, user seconds, two alternating
runs with equal results. Objects and diagnostics were identical, also for a
quarter of all source files of the consumers under `check-per-unit`.

| Program | Before | After |
| --- | ---: | ---: |
| align-llm main program, all units | 72.2 | 67.7 |
| align-pipeline main program | 19.1 | 18.8 |
| align-media `gpu-owner` | 4.7 | 4.0 |
