# Decided drop guards leave no blocks

**Current exits:** [plan 443](443-shared-exits.md) shares the drops which are left between the exits.

An early exit tests the drop flag of every owner in scope. `simplify_drop_state`
decides most of those tests and turns each into a jump, but it left the load of the
flag and a block holding only that load. With many owners and exits these blocks
outnumber the others: 27 % of the instructions `br` and `load` in the raw IR of the
align-llm main program were of this kind.

## Sources read

After plan 405 no single cause held 10 % of the compile profile, so the references
came first.

| Source | What it does | Align | Trial |
| --- | --- | --- | --- |
| [rustc `SimplifyCfg`](https://github.com/rust-lang/rust/blob/1.91.0/compiler/rustc_mir_transform/src/simplify.rs#L138-L275) | Follows chains of empty blocks to their end and appends a block to its only predecessor. Runs after each pass which changes the graph. | Only removed unreachable blocks. | Following chains: this plan. Merging: not now. It would have to renumber exceptional edges, and LLVM does it early. |
| [rustc `non_ssa_locals`](https://github.com/rust-lang/rust/blob/1.91.0/compiler/rustc_codegen_ssa/src/mir/analyze.rs#L17-L58) | Gives no stack slot to a scalar or pair whose only definition dominates its uses. | Every MIR slot becomes an `alloca`; `mem2reg` and SROA remove them. | Worth one. 10,485 of 63,026 slots have one plain store, with 23,192 loads. |
| [rustc dataflow](https://github.com/rust-lang/rust/blob/1.91.0/compiler/rustc_mir_dataflow/src/framework/mod.rs#L264-L303) | Reverse postorder, one scratch state filled with `clone_from`. | `simplify_drop_state` clones the state of each block it visits, in queue order. | Not alone: the pass is far below 1 % of the profile. |

## Rule

| Boundary | Rule |
| --- | --- |
| Load | The last statement of a decided block goes when it loads a slot into a value which no statement or terminator of the function reads. |
| Uses | Counted with the generated operand traversal of MIR statements, so a new statement kind cannot be missed. |
| Jumps | A jump, branch or string match goes past guards which became empty. |
| Other empty blocks | Stay. They join the arms of an `if`, leave a loop, or are the one block which jumps back to its start; loop analysis (plan 69) reads these shapes. |
| Entry | Keeps its place, even when empty. |
| Exceptional edges | Name the branching block. Such a block is never empty, so none is skipped; the existing renumbering applies. |
| Scope | Functions in which at least one guard was decided. |

Owners are `decided_drop_guards_leave_no_blocks_behind`, which gives the exact block
count for 2, 4 and 8 owners, `decided_drop_guards_keep_the_shape_of_loops` and
`known_drop_flag_simplification_remaps_exceptional_edges`.

The first version skipped every empty block. Review found that a loop ending in an
`if` then has two jumps back. In 50 consumer files the verdict on 247 more loops became
`loop-shape`. None of them had lost its bounds checks before, so no code got slower.
Now no verdict changes, and functions which had more blocks than loop analysis accepts
are analysed as well.

## Decision

Keep. Raw IR of the align-llm main program: 1,006,390 to 919,004 instructions,
175,855 to 135,105 blocks, unread loads 47,866 to 889. Apple M1, `emit-obj`, user
seconds, alternating runs, equal diagnostics.

| Program | Profile | Before | After |
| --- | --- | ---: | ---: |
| align-llm main program | dev | 22.92 | 22.30 |
| align-pipeline main program | dev | 9.53 | 9.02 |
| align-llm main program | release | 45.76 | 45.24 |
| align-pipeline main program | release | 18.56 | 18.11 |
| align-media `gpu-owner` | release | 3.65 | 3.63 |

Machine code of the dev profile is 3.1 % and 3.7 % smaller for the first two
programs. The release gain is small because LLVM removed the same blocks early.
The table is from the first version. Keeping the other empty blocks costs 1.3 % of the
dev time of align-llm and nothing measurable elsewhere.
