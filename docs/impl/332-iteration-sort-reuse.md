# Sort storage within a loop iteration

[LLVM 22 One-Shot Bufferize, example 3](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/mlir/lib/Dialect/Bufferization/Transforms/OneShotAnalysis.cpp#L270-L342)
distinguishes repeated reads of an outside value from reads of a fresh
definition on every pass. Apply that distinction to [Plan 300](300-sort-reuse.md).
The `align-llm` packer's `stats_for` fills a new key builder in an inner
loop, builds one immutable column and sorts it once per outer iteration.

## Implementation closure

| Boundary | Proof and owner |
| --- | --- |
| Formation | Keep Plan 300's checked, ordered sibling declarations. Include loop body blocks. The same block must supply the direct heap builder, its immutable build result and the direct sort initializer. Keep individual drop slots and require the source in the **innermost** active loop's iteration drops. Validated body-local ranges include nested declarations. No parameter, projection, branch merge, reassignment or loop-carried source. Check `buffer_donate::named_sort_reuse` and `named_sort_exclusions`. |
| Use | Count all body events including nested and dead uses. The builder permits pushes, appends and length queries before the one build. The built array has one bare use. Reject reads, aliases, captures of it, a sort in a deeper loop, arena ownership, stage pipelines and incompatible layouts. Keep scalar sort semantics and stable ordering. Check `named_sort_exclusions` and the existing `sort_adaptive` owners. |
| Transfer | Each pass arms the builder, transfers its storage to the built array and clears the builder flag as before. Evaluate captures before the decision. A selected sort transfers that header to its result and clears the source flag once. Disabled or rejected sorts retain ordinary allocation and copying. Check the enabled and disabled MIR in `named_sort_reuse` and selector parity in `current_plan_sort_terminals_use_the_shared_donation_selector`. |
| Control flow | Before transfer, early exits retain normal source cleanup. After transfer, the result owns replacement and return. Back-edges and breaks release only live slots. A break carrying the sorted array moves it before cleanup. Existing flags cover if, match, else, ?, map_err and nested joins without introducing new phi owners. Exercise repeated passes, nested fills, early exits before transfer, break values, ordering and release with `named_sort_execution`, `loop_expr` and local allocation accounting. |
| Scope | Derive the proof in MIR from each checked function after specialization. Unchanged validation rejects malformed inputs. No change to interface data, generic instantiation, ABI, allocation provenance, whole-program or per-unit selection. No imported body assumption. |
| Cost | Link both generated kernels to one release runtime. Compare against an independent ordering and range oracle over empty, irregular and repeated batches. Measure time and allocation changes separately. No application speed claim. |

## Local comparison

Apple Silicon, release compiler, baseline CPU, one runtime. Both exported
kernels matched the independent tuple sort and range oracle for lengths
0 through 130 in four orders and eight batch shapes. After two warmups,
16 alternating thread CPU pairs gave the following medians.

| Batch | Before (µs) | Reuse (µs) | Paired change |
| --- | ---: | ---: | ---: |
| Mixed, shuffled | 80.48 | 62.19 | −22.8% |
| Mixed, ordered | 70.13 | 53.71 | −23.4% |
| Tiny, including empty | 51.94 | 38.77 | −25.2% |
| Boundary lengths, ties | 182.70 | 180.70 | −0.5% |
| Wide | 820.65 | 796.51 | −3.1% |

The mixed cases model 1,058 nonempty blocks and 3,219 members using a
synthetic distribution. Each saved 1,058 allocations and frees. Builder
growth via realloc is outside the allocation counter. Peak requested
bytes fell from 320 to 256 and live bytes returned to zero. In a separate
fixed-capacity probe, 129 passes ended with 129 balanced allocations
instead of 258. A return before sorting still needed two. Object
`__TEXT` fell from 1,472 to 1,424 bytes.
