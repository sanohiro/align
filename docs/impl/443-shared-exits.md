# Exits share the cleanup which they have in common

Lowering wrote the whole cleanup at each `return` and `?`: one drop for each owner in scope. A
function with `n` owners and as many exits got `n²/2` drops. `main` of `prompt_verifier_smoke` in
align-llm has 116 ways out and some ninety records. Its 476 lines became 10,679 calls of drop
functions in 21,842 blocks. The build took 46 seconds of user time, nearly all of them in LLVM, and half of a
sample in the search for the blocks where a promoted variable needs a phi.

An exit drops the newest owner first. So its cleanup is the end of the cleanup of the next exit,
which has one owner more. The ends are now written once.

## Rule

`shared_exits::share` in `align_mir` runs after `simplify_drop_state`, for every function with two
returns or more.

| Boundary | Rule |
| --- | --- |
| Cleanup | A block which only drops, ends an arena, joins or ends a task group, clears a flag, or tests a flag with its last load, and goes on only to later blocks of the same kind until one return. |
| Equal | The same steps with the same operands, and equal blocks after it. Found from the return backwards, with one table for the function. |
| Shared | Equal blocks of two exits or more which do more than clear flags, and all which follows them. Exits which only return keep their returns. |
| Result | A result of up to 64 bytes goes through a slot. The shared return loads it. |
| Large `Err` | If the function itself builds it, only the error goes through the slot, whatever its size, and the shared return builds the result. This is one copy more where a function fails. |
| Other large results | Keep their cleanup and their return, because codegen builds them in the storage of the caller ([plan 378](378-large-result-exits.md)). x86-64 returns some smaller results through that storage too. They go through a slot first, which was not measured there. |
| Cleanup bit | Goes through a slot of its own ([04 §1](04-mir.md)). |
| Entry | Is never part of a cleanup: nothing before it could store the result. |
| A flag which a guard loads | Cannot be the result, for the same reason. |
| Lines | Shared blocks have none, also for a flag which the user clears in one. Codegen gives them the line of the function. |
| Shared-memory regions | `shm_ownership` takes an owner as armed on the edge which its set flag selects. It asked before for a drop with this edge alone, which a shared drop does not have. |
| Unchanged | Which owners are dropped on each path, their order, the ends of arenas and task groups, results, the ABI, the language. The blocks of loops, and the exits of a loop by `break`. |

Two exits with a different result class, one a large `Ok` and one an `Err`, share nothing. An owner
which one exit moves out ends what that exit has in common with the others.

## Owner

| Cell | Owner |
| --- | --- |
| What is shared and what is not, for each kind of result, for a flag which not every path decides, for an arena, and for a task group | `exits_share_one_copy_of_equal_cleanup` |
| Hand-written blocks, walked before and after for every value of three flags: what is dropped and returned, a flag as the result, guards which differ, large errors, cleanup bits, a jump back, the entry, the lines | `shared_exits_do_what_the_exits_did` |
| Results and live bytes of the ways out of seven functions, one with a task group | `exits_which_share_a_cleanup_keep_their_results_and_free_everything` |
| The line of a block which has none | `blocks_without_lines_have_the_line_of_the_function` |
| A region which an earlier turn of a loop, or one of two paths, released or moved | `exits_share_the_release_of_a_region` in `tests/shm.rs` |
| The number of blocks grows with the owners and not with their square | `decided_drop_guards_leave_no_blocks_behind`, from [plan 406](406-decided-drop-guards.md) |

Twenty-one changes of single conditions of the pass are all found by the first two, and one each of
the two sides of the check of regions and of the line by their owners. All 5,081 tests of the driver, `align_mir` and `align_codegen_llvm` pass in 345 programs, among them the generated ones
of `fuzz_differential` and those of the database packages which need no server. The pass is the same
for every target, and only macOS on ARM64 was run.

### Readers of the form of the blocks

The first version refused valid programs with `std.shm`, because a check behind the pass read the form
of a cleanup and not its meaning. These are all which run behind it.

| Reader | What it asks for | With shared exits |
| --- | --- | --- |
| `shm_ownership` | An owner which may be gone is dropped only where its flag is set | Was a block with one edge from the guard. Is now the state on that edge |
| `shm_ownership` | A store of an owner and one of its flag beside each other | Kept: stores of results stand at the end of a block or in one of their own |
| `socket_observation` | A branch, two blocks with one edge each, and a block where both meet, which begins with the load of the result | Kept: none of the three is a cleanup, as each loads or builds a result |
| `producer`, `group_backing`, `group_source`, `byte_storage` | Facts which hold on every path to a block | Merge at any block |
| `loop_facts`, `cold`, `byte_prepare` | Predecessors, dominators and an order | Computed from the edges as they are |

## Sources read

| Source | What it does | Align |
| --- | --- | --- |
| rustc 1.90.0, [`DropTree`](https://github.com/rust-lang/rust/blob/1.90.0/compiler/rustc_mir_build/src/builder/scope.rs#L232-L318) | Each early exit records the drops which are scheduled for it in a tree. A node is a drop and the next one, and an equal node is found in a map. The blocks are built once, when the scope ends. | The same sharing. Taken, but on finished blocks: by then the flags are decided, which the lowering of an exit does not know, and one pass serves all places which leave a function. |
| rustc, the return place `_0` | Every exit writes its result into one place before the cleanup. | The slot. Align returns a value, so of the results only those go through one which it costs nothing, and the errors. |
| Clang 22, [`cleanup.dest`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.0/clang/lib/CodeGen/CGCleanup.cpp#L1314-L1319) | One copy of each cleanup for all exits, also those which go to different places, with a number which a `switch` behind it reads. | Would share the cleanup of a `break` as well, for a branch at run time. Not tried. |
| LLVM 22, `SimplifyCFG` | Joins the returns of a function, and equal ends of blocks which have the same successor, a few instructions at a time. | Does the same at the end for small functions, whose machine code is therefore equal. It comes after the passes which the size hurts. |

## Decision

Keep. Apple M1, release profile, `emit-obj` of the whole program, user seconds, best of two runs, the
versions alternating.

| Program | Time before | After | Change | Machine code | After | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| align-llm `prompt_verifier_smoke` | 46.27 | 25.66 | -45 % | 675,464 | 615,880 | -9 % |
| align-pipeline main program | 19.57 | 15.91 | -19 % | 993,556 | 738,124 | -26 % |
| align-llm main program | 47.79 | 46.61 | -2 % | 2,014,388 | 1,940,456 | -4 % |
| align-media `gpu-owner` | 3.90 | 3.81 | -2 % | 192,060 | 183,328 | -5 % |

In the raw IR of all 801 sources of the five consumers together, calls of drop functions fall from
145,178 to 55,281, blocks by 16 % and lines by 9 %. Exit codes and diagnostics are the same for each.
Of the loops in 45 of these sources one more is analysed, whose function had too many blocks before,
and no other verdict changes.

At run time nothing changes: ten functions with 2 to 12 owners and two to eight exits, taken early
and late, take 0 to 3 % less, and the readers of CSV and JSON the same. The set is `exits`.

## Not kept

| Trial | Result |
| --- | --- |
| Only scalars and the error of an `Err` through a slot | 1,558 more drops in align-llm, and 0.4 % more machine code |
| 64 bytes as the limit of an error too | The errors of `pkg.db` are larger. The raw IR of the 801 sources is 2 % longer, that of the main program of align-pipeline 15 % |
| 24 bytes as the limit of a small result | 135 more drops, and nothing gained at run time |
