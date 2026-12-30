# One event list per body in effect inference

Effect inference repeats every function body until two nested fixed points
settle: value effects inside call-graph effects. The closed and per-export
solves repeat them again. Each pass collected the reachable events of the body
again, and asked at every nesting level whether the rest diverges. In
align-pipeline's main program this was 7% of the compile samples.

The event list and the divergence of a body depend only on the checked HIR,
which does not change during a solve. `effect_bodies` computes both once, and
all passes and all solves of one caller share them. Only effect cells differ
between the passes, as before.

| Boundary | Owner |
| --- | --- |
| Effects, open-world solves and `par_map` diagnostics | existing `align_sema` and `align_interface` library tests |
| Lifetime | Events borrow the program for the whole solve, so an expression cannot change while a pass reads it. |

Keep it. Apple M1, release compiler, `emit-obj`, release profile, alternating
order, user time of two runs each: align-pipeline 26.9 and 25.2 s to 24.1 and
24.3 s; align-media `vace` 4.76 and 4.77 s to 4.65 and 4.54 s. Objects and
diagnostics are identical.
