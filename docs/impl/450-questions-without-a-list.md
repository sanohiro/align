# Short questions are answered without building a list

[Plan 445](445-questions-asked-once.md) found two questions which the checks asked again and again. A profile
after [plan 449](449-query-metadata-function.md) shows more of the kind: small questions about a type or a
piece of code, each of which built lists, maps or a whole tree and threw them away.

## Changes

| Question | Before | Now |
| --- | --- | --- |
| Has a value of this type something to free? `ty_is_move` and its relatives | `drop_plan` built the tree of everything to free, in shared nodes, of which one bit was read | `ty_needs_drop` walks the definitions until it finds an owner and builds nothing. For a type without definitions it is one comparison. `drop_plan` remains for those who read the plan |
| Does this code always leave? `hir_diverges`, asked for every statement and expression by several checks | A list of children for each expression, and a second list of answers | `record_diverges` in `hir_depth.rs` puts everything which is always evaluated into one list and stops at the first part which leaves. Only the arms of `if` and `match` are kept apart |
| Which headers and which functions are inside this type? `storage_type_paths`, `fn_effect_leaf_paths` | A walk with three lists, also for a number | Nothing is done for numbers, texts and unit. Children go into the list of the walk directly |
| Must a borrowed value be remembered? `borrowed_value_snapshot_needed` | Walked the type first | Walks it last, after the conditions which need no walk |
| Which blocks dominate which? `Cfg` in `loop_facts.rs` | A byte for each pair of blocks, a new row for each step, and everything again for each loop | A bit for each pair, and one row which is used again. Blocks, dominators and loops are found again only after a loop was rewritten |

Results, order, diagnostics and limits do not change.

## Owner

| Cell | Owner |
| --- | --- |
| The answer is that of the whole plan, for 4,000 sets of definitions which name each other, themselves and missing ones | `what_needs_a_drop_is_what_its_plan_says` |
| Types without parts are those in which a walk finds nothing | `types_without_parts_have_no_paths` |
| Code leaves if a part or all arms leave, against a plain recursion over 60,000 trees | `code_leaves_if_a_part_or_all_arms_leave` |
| A block dominates another if no path avoids it, up to 130 blocks, around the bounds of a word | `dominators_are_the_blocks_which_no_path_avoids` |
| Loops after a rewrite | `two_loops_in_a_row_are_both_versioned` and the other tests of `loop_facts.rs` |

Fifteen of sixteen changes are found, among them one arm taken for all, a definition which is met twice taken
for a cycle, and one word of a row. The facts of before a rewrite, kept for the next loop, are not: nested loops are
refused, loops in a row do not ask about each other, and the end is derived again. All 5,455 tests of `align_sema`, `align_mir`, `align_codegen_llvm`
and the driver pass in 346 programs. All 801 sources of the consumers give the same raw IR, exit code and
diagnostics, and the 229 objects of the main program of align-llm are the same, byte for byte. Nothing depends
on the target.

## Decision

Keep. Thousand millions of instructions, Apple M1, release profile, on a busy machine.

| Program | Command | Before | After | Change |
| --- | --- | ---: | ---: | ---: |
| align-llm main program | `emit-llvm` | 186.2 | 157.5 | -15 % |
| align-pipeline main program | `emit-llvm` | 53.8 | 45.1 | -16 % |
| align-media `gpu-owner` | `emit-llvm` | 17.2 | 14.4 | -16 % |
| align-llm `prompt_verifier_smoke` | `emit-llvm` | 34.7 | 31.3 | -10 % |
| align-llm main program | `emit-obj` | 398.5 | 370.0 | -7 % |
| align-pipeline main program | `emit-obj` | 126.1 | 117.4 | -7 % |

No other compiler was read for this: each is work whose result nobody used.
