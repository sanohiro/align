# Lifetime of completion facts in the escape analysis

`EscapeCheck` records two facts for every completed expression, so that a parent
reads the value its child had when it completed. The facts stayed in the state
until the end of the function. Every later block cloned and joined all of them.
In the align-llm main program a block handed on 291 facts of each kind on average
and up to 1,701, next to 15 to 38 facts about variables.

## Rule

`ExpressionsEnd` removes the facts of the expressions which a statement started,
after the transfer of that statement.

| Boundary | Rule |
| --- | --- |
| Readers | A resolver stops at a completed expression. Otherwise it follows operands and the final values of nested blocks, never the statements of a block. |
| Break | The value has moved to the key of its loop. The path also leaves the open statements of the loop body, so their facts end on that path. |
| Loop | A repeated expression removes its old fact at its start, as before. |
| Return, divergence | Nothing flows on. |
| Final value of a block | Its facts belong to the statement around the block. |

A reader which missed a fact would fail closed with a diagnostic or a shorter
lifetime, never with a longer one. Owners are
`escape_facts_of_a_finished_statement_leave_the_state`, which bounds the facts for
20 statements by those for one, and the existing escape and storage matrices.

## Decision

Keep. Apple M1, `emit-obj` with the release profile, user seconds, alternating
runs. Objects and diagnostics are identical, as are the diagnostics of 199 consumer
files compiled one by one.

| Program | Before | After |
| --- | ---: | ---: |
| align-llm main program, all units | 55.2 | 51.2 |
| align-pipeline main program | 20.1 | 19.8 |
| align-media `gpu-owner` | 4.3 | 4.1 |

`solve_flow` fell from 12 % to 5 % of the samples for align-llm.
