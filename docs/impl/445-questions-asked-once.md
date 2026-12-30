# Two questions of the checks are not asked again and again

After [plan 444](444-large-clears.md) a profile of `prompt_verifier_smoke` in align-llm had a tenth of
its samples in one comparison of types, and one of the main program 8 % in the question whether an
expression always leaves.

## Changes

| Question | Before | Now |
| --- | --- | --- |
| Has the function a bitset? `XmlAccessAnalyzer` in `producer.rs` needs it for the checks of packed headers | Every analysis compared the types of all values and slots. A function has as many analyses as operands to check, so the cost was the square of its size | The first analysis stores the answer in the cache which all analyses of a function share |
| Which expressions stand directly below this one? `direct_expr_children` in `hir_depth.rs`, for the question whether an expression leaves and for 15 other places | A walk with events for each record, from which the first level was taken, with two allocations even for a name or a number and more for others | `push_children`, the part of the walker which knows the children of each record, is a function of its own and is used directly. It is still the one list of all kinds |

Results, order, diagnostics and limits of depth do not change.

## Owner

| Cell | Owner |
| --- | --- |
| The children, in their order, through blocks, statements, arms, stages and parts of templates, as the whole walk enters them | `direct_children_are_the_first_expressions_below` |
| A function with a bitset has the checks of packed headers | `packed_reads_require_a_dominating_header_and_native_value_lanes` |
| The limit of depth | The tests of `hir_depth.rs`, unchanged |

Both orders in the new function and the lost answer are found by these. A bitset which stands in a slot
and in no value, such as a parameter which is never read, has no test, as before. All 5,445 tests of `align_sema`,
`align_mir`, `align_codegen_llvm` and the driver pass in 346 programs. All 801 sources of the consumers
give the same raw IR, exit code and diagnostics, byte for byte. Nothing depends on the target.

## Decision

Keep. Thousand millions of instructions, Apple M1, release profile. The machine was busy, and times
of one version differed by 20 %. Instructions differ by less than 2 %.

| Program | Command | Before | After | Change |
| --- | --- | ---: | ---: | ---: |
| align-llm `prompt_verifier_smoke` | `emit-llvm` | 98.0 | 34.7 | -65 % |
| align-llm main program | `emit-llvm` | 204.0 | 186.0 | -9 % |
| align-pipeline main program | `emit-llvm` | 68.5 | 61.8 | -10 % |
| align-media `gpu-owner` | `emit-llvm` | 19.5 | 17.0 | -13 % |
| align-llm `prompt_verifier_smoke` | `emit-obj` | 141.5 | 78.1 | -45 % |
| align-llm main program | `emit-obj` | 417.2 | 399.5 | -4 % |

No other compiler was read for this: both are a repeated search which nobody intended.

## Not kept

| Trial | Result |
| --- | --- |
| An empty answer for names and numbers, and the walk for all others | About half of the gain |
