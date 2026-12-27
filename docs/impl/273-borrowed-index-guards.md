# Fused bounds checks for borrowed elements

Plan69 §3.1 already uses unsigned element guards. A by-value `slice<string>`
passed to `inspect(xs[i])` at `d4d46791` retains two signed comparisons and
an OR in optimized LLVM because the reservation validator requires the old
predicate. This is a specific R109 follow-up. Plan257's decisions on the pack
loop and R97 inlining stand. No whole-product count or timing target changes.

## Implementation closure matrix

| Boundary | Implementation and owners |
| --- | --- |
| Formation | Use the existing MIR `emit_bounds_check` for `lower_borrowed_place`, `lower_borrowed_element_field` and the inner index in `lower_index`. Read any i64 borrowed match projection once into an SSA value with an identity integer cast before the guard. Use that value for the predicate, diagnostic and access. Each length is a nonnegative `SliceLen`. For every i64 index, including the minimum, and every length in 0 through i64::MAX, unsigned `index >= len` is equivalent to signed `index < 0 || index >= len`. Keep the fallback for unrelated operands without the proof. `loop_facts` checks the MIR of a shared call and both levels of a field read. |
| Exact guard | One codegen validator for outer and inner guards. Require a unique Boolean Ge in the branch block on two unique u64 values defined earlier in that block by i64 to u64 casts. Match the exact ordered index and length operands, declared types and real SSA types. Admit only i64 SSA values and integer constants. Authenticate each SSA input's unique definition before the cast, including dominance for an earlier block. Preserve the existing exact SliceLen origin, field path and reservation checks. Reject malformed evidence before pointer formation, including unused reads. Extend `indexed_array_field_copy_reads::producer_and_bounds` with both levels of predicate mutations. |
| Control and failure | Require the guard to strictly dominate the action and its success block to dominate the action, a distinct unreachable failure block containing only BoundsFail on the original signed operands, and the same first failing access. No removal, movement, duplicated evaluation, new assumption or loop cloning. `loop_facts` owns the unversioned loop and trap parity. `borrowed_params`, `indexed_array_field_copy_reads` and codegen `borrowed_element_guard` cover branch joins, early exits, propagation, later arguments, nested indices and malformed reservations. |
| Lifetime and identity | Keep source reservation through the action. Construction, move, nulling, replacement, Drop, return, allocation, call ABI, HIR and interfaces are unchanged. Existing generic, imported, whole/per-unit and cache owners in `json_field_encode`, `indexed_array_field_copy_reads` and `cache_codegen::borrowed_element_graph_edit_invalidates_exact_dependents_and_reverts` cover replay. Compiler identity invalidates old artifacts. |
| Measurement | Compare the same exported by-value slice function before and after with release, baseline target, optimized LLVM and native code. Check valid results and signed failure diagnostics. Record the observed instruction change without extrapolating to application latency. |

Plans68 and 69 record the narrower exclusion after this change. Loops
containing a reservation still cannot be versioned. The proof consumer and
all three emitters must land together to preserve the checked-MIR contract.

The strategy review identified indices projected through a borrowed match
and the need for strict dominance of a guarded action by its branch.
`values_and_storage` covers projected call, outer and inner indices.
`producer_and_bounds` covers a read moved ahead of its guard. The typed
identity cast reads a projected integer through existing scalar lowering.
The producer reserves `Use(BorrowedPlace)` for a text projection.

The implementation review found that counting bounds calls allowed extra
statements before the trap. The validator now matches the complete failure
block and requires distinct branch targets. `producer_and_bounds` adds a
statement to each trap block in turn and checks a read moved to a shared
target, both with and without a used result.

## Local qualification

On Apple M1 with LLVM 22, use the following source with `emit-llvm --stage
optimized --profile release --export pick` and `emit-obj` at the baseline CPU.

```align
module pick
fn inspect(borrow s: string) -> i64 = s.len()
pub fn pick(xs: slice<string>, i: i64) -> i64 = inspect(xs[i])
```

The baseline emitted signed LT and GE plus OR. The fused LLVM result has one
unsigned LT on the success edge. ARM64 drops the separate bit-63 branch
(`tbnz`), leaving `cmp` and `b.hs`. The exported object has 32 bytes of text
including the entry jump, down from 36. A native probe on each object checked
lengths 0 through 3 against indices i64::MIN, -1, 0, 1, 2, 3 and i64::MAX.
All 28 cases per object yielded the expected element length or the original
signed pair at the failure hook. The nested-read owner also checks the runtime
diagnostic and suppression of later effects. These are local code shape and
correctness results. The ARM64 application count remains open.
