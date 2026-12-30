# Large results at function exits

**Current exits:** in [plan 443](443-shared-exits.md) the `Err`s which a function builds itself
share one cleanup and one return. A large `Ok`, or a large result of a call, keeps its own.

A function with several `return`s of a large `Result` or `Option` paid for the
whole payload at every exit, also for `Err`. Each exit stored one aggregate
value into the caller's storage. LLVM merged these stores into one exit
block, joined every eight-byte lane, and kept the lanes in registers and
spill slots. `read_identified` in align-media's `vace` spent 725 instructions
this way.

[Plan 377](377-large-record-copies.md) turns such a pair of load and store
into a block copy, but refused these for two reasons:

* A result with a cleanup bit is packed into a pair and unpacked again, so
  the store does not name the load.
* The value is built before the Drops of the scope. Calls, writes and
  branches then lie between the load and the store.

Look through the pack and unpack when the pair is larger than 64 bytes. When
the source is a local slot whose address never escapes, only its own writes
can change it. Accept the copy across anything else, also across blocks.

## Rule

[Plan 403](403-aggregate-copy-memory-proof.md) replaces this rule.

An address stays private if it is only loaded, stored to, offset, marked for
lifetime, or passed to a call as an argument that is not captured. Every
store, lifetime marker and call that may write through it is a write. A
memory operand of an intrinsic counts like a call argument.

* In one block, a write between the load and the store refuses, except for one
  lifetime end, which moves behind the copy.
* Across blocks, a write in the load's block must come before the load. Any
  other write must not reach the store without passing the load's block.
  LLVM's bounded reachability search answers "reaches" when it gives up.
* Any other source keeps the Plan 377 rule: same block and no write at all.

## Closure matrix

| Boundary | Rule and owner |
| --- | --- |
| Value semantics | Escaped, stored, partly changed and conditionally changed slots keep the load. A loop is accepted if every write that can reach the store passes the load again. Owner `large_aggregate_copies_become_block_copies_only_when_the_source_is_unchanged`. |
| Result transport | Classification and direct construction in the caller's storage run first and are unchanged. Incomplete construction copies from its slot. Owners `complete_fresh_cleanup_return_constructs_in_sret_and_incomplete_falls_back`, `indirect_cleanup_result_splits_value_and_canonical_byte`, `target_mismatch_and_nonlocal_materialization_do_not_guess`. |
| Cleanup and control | The cleanup byte, Drop order and MIR are unchanged. Owner `struct_by_value::long_tagged_results_survive_cleanup_before_return`, with cumulative `move_return_cleanup` and `owned_tagged_payloads`. |
| Definedness | The copy moves bytes that the constructor froze. It adds and removes no freeze. |

## Decision

Keep it. Apple M1, macOS arm64, LLVM 22, baseline CPU, release profile,
runtime LTO off. The baseline is Plan 377. Nanoseconds per outer call of a
helper returning `Result<Record, Error>` through one more call, median of 14
alternating processes with equal results:

| Payload | Successes in 16 | Before | After | Change |
| --- | ---: | ---: | ---: | ---: |
| 48 bytes | 0, 4, 16 | 0.36, 3.62, 13.54 | 0.36, 3.62, 13.50 | 0% |
| 120 bytes | 0 | 6.32 | 0.36 | −94% |
| 120 bytes | 4 | 9.10 | 3.62 | −60% |
| 120 bytes | 16 | 17.10 | 13.50 | −21% |
| 400 bytes | 0 | 26.00 | 13.12 | −50% |
| 400 bytes | 4 | 27.67 | 15.81 | −43% |
| 400 bytes | 16 | 32.65 | 23.92 | −27% |
| 400 bytes, Drop before return | 0 | 33.02 | 24.67 | −25% |
| 400 bytes, Drop before return | 4 | 37.23 | 28.68 | −23% |
| 400 bytes, Drop before return | 16 | 46.41 | 37.06 | −20% |

The 48 and 120 byte rows with a Drop did not change. The kernel object shrank
from 4,072 to 2,608 bytes. In `vace`, `read_identified` fell from 725 to 558
instructions, three other readers fell by 23% to 25%, no function grew by
more than 15 instructions, and text fell from 155,664 to 154,208 bytes.
`safetensors` stayed within 44 bytes. The consumers were not timed.

Rejected: leaving the unused bytes of a large tagged value undefined instead
of frozen. It removed the remaining zero fill of an `Err`, but gained at most
1% except in two 400-byte rows (4% and 13%), and `vace` text fell by 1.1%. That does not justify weakening the
[Plan 71](71-aggregate-layout-transport-drop-state-plan.md) contract.
