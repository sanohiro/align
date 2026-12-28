# Alternating merge buffers

This refines the copy schedule in plan 12 §4.1 under the existing sort
contracts in plans 88, 134, 208, 220 and 221. A pass reads one complete
column pair and writes the other. Two consecutive passes therefore land
in the collected result. An unmatched last pass copies only elements back.
The final key order is unobservable.

## Implementation closure matrix

| Boundary | Invariant and owner |
| --- | --- |
| Construction and return | Keep collect, donation, array types, validation and the original result header. No scratch pointer escapes. `align_mir::current_plan_sort_terminals_use_the_shared_donation_selector`, `sort_records`. |
| Control flow | Empty, singleton, ordered and insertion-only exits keep their allocation behavior. Both directions use direct pointer stores, drain incomplete runs and advance width once per pass. Odd and even pass counts join at scratch cleanup, including diagnostic mode. `sort_merge`, `sort_adaptive`. |
| Calls | Preserve one decoration per element, strict right-before-left comparisons, float and NaN behavior, and the exact comparator call order. Copy elements and keys together when another pass can read them. `sort_by_key`, `sort_adaptive`, `sort_comparator`. |
| Ownership and cleanup | Only Copy elements and comparison views travel. The unsorted owner column stays fixed. Each allocated scratch spine and owner column retains a single Drop. No new move, nulling, replacement or fallible exit. `sort_strings`, `sort_owned_keys`, `sort_records`. |
| Other boundaries | No source branch, propagation, malformed-input, generic, interface, ABI or runtime change. Whole-program and per-unit lowering use the same MIR builder and existing operations. |

Check the generated MIR for both merge directions and the element-only
final copy. Compare optimized native code for integer IDs ordered by
captured floating-point scores, including code size and stable output.
Timing is a local measurement.

## Local comparison

Compare with 3980c45d on Apple M1 using LLVM 22, release profile and
baseline CPU. Sort reversed i64 IDs by a captured array of negated f64
scores. Compare every result and the unchanged source against a reference
ordered by score and original position. Cover 22 lengths from zero to
65,536, random scores, 16-way ties, ascending and descending scores.
Both objects link against the same baseline runtime.

| IDs | Random, old/new µs | 16 scores, old/new µs |
| ---: | ---: | ---: |
| 1,024 | 16.58 / 13.29 | 12.12 / 10.57 |
| 32,768 | 2,173.78 / 2,011.65 | 1,117.60 / 988.53 |
| 65,536 | 4,627.98 / 4,520.40 | 2,322.22 / 2,081.20 |

Median thread CPU time over nine alternating runs, including result free.
The optimized IR goes from two full-width return copies per pass to at most
one per sort. Both directions get their own merge body, keeping the store
pointers tied to their allocations. This grows the probe object's text from
976 to 1,232 bytes. Median emit-obj wall time including startup over 20
alternating samples after two warmups was 30.56 / 30.53 ms.
