# Dominator tree for cold-function inference

Cold inference marks a function which returns only errors and is called only
from exceptional code. For this it needs the blocks dominated by the unlikely
successor of a recorded branch. It stored the complete dominator set of every
block as a hash set, which takes quadratic memory and repeated set copies. In
align-llm's `prompt_verifier_smoke` this was 11% of the compile samples.

## Rule

Compute immediate dominators over reverse postorder with the
Cooper–Harvey–Kennedy intersection, mark the exceptional successors, and pass
the mark from each block's immediate dominator to the block. The result is the
same set. A function without recorded edges still returns before any of this.

## Closure matrix

| Boundary | Invariant and owner |
| --- | --- |
| Region | A block is in the region exactly when it is a reachable root or becomes unreachable without one. `exceptional_region_contains_exactly_the_dominated_blocks` checks 20,000 generated graphs with loops, irreducible flow, unreachable blocks, string matches, roots at the entry and several roots. |
| Malformed graph | An entry or a reachable successor out of range gives an empty region, as before: `reachable` reports it first. An unreachable block's successors are now ignored. Blocks are identified by index, which equals their id in all lowered MIR. |
| Inference | Recursion, hot callers, exports and address-taken functions: the existing `cold_inference_*` tests. |

## Decision

Keep it. Apple M1, release compiler, `emit-obj`, release profile, alternating
order, user time. Objects and diagnostics are identical.

| Source | Before | After | Runs |
| --- | ---: | ---: | ---: |
| align-llm `prompt_verifier_smoke` | 63.0 s | 60.7 s | 2 |
| align-llm `prompt_score` | 5.8 s | 5.8 s | 4 |

The gain is smaller than the sampled share, and only very large functions show
it. Memory no longer grows with the square of the block count. The worst case
for time still does: a loop which `n` blocks leave takes about `n²/2` steps. A
walk which reaches the entry ends there.
