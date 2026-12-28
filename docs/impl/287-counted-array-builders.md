# Counted scalar array builders

Plan256 qualifies general pushes. In R109's original LLM source,
`residency_sim` calls a uniform fill helper for many equal-length arrays.
Each freeze hides the count behind a runtime call and leaves the optimizer
unable to prove the subsequent loops' bounds. A closed counted factory can
use the existing direct collection operations instead. This optimization
does not select a function name, call site, module, model, or array size.

[Plan 323](323-exact-count-builders.md) extends this zero-capacity
case to an explicit capacity identical to the loop bound parameter.

## Implementation closure matrix

| Boundary | Decision and owner |
| --- | --- |
| Admission | In MIR construction after checked-HIR validation, recognize only a whole dynamic scalar array factory with by-value primitive parameters. One fresh heap builder with literal zero initial capacity and one fresh i64 induction variable initialized to zero. One loop with a leading `if i >= n { break }`, one push of a same-type parameter, primitive literal or the induction variable, and `i = i + 1`. The only exit is the immediate build of the same local, a return or block tail. Bound is an i64 parameter or constant. Only integer, float and char elements. Bool stays on Plan70’s canonical i8 store path. Require exact types, local identity and distinctness, a bare accepted break, no move push, no additional evaluation or cleanup owner. No new HIR or MIR form. Driver `counted_builder` checks eligibility and original fallback. |
| Exclusions | Keep ordinary lowering for aliases, captures, nonempty/region builders, borrowed parameters, calls, casts, negative or dynamic capacity, other initial indices, steps, guards, updates, reads, side effects, extra statements, nested control flow, joins, `match`, `else`, `?`, `map_err`, early returns or intervening work. No timing or effects move across an operation. Existing `m12_array_builder`, `borrowed_params` and HIR validation owners cover rejection, moves, cleanup, transfers and malformed input. Driver `counted_builder` mutates guard, push, update and exit independently. |
| Loop proof | Clamp `count = max(n, 0)` with signed compare and select. Allocate with the existing `HeapAllocBuf` checked target stride. Start at zero and test before each `PtrStore`. For a store, `0 <= i < count <= i64::MAX`, so `i+1` cannot overflow. No exit in the body, no read of uninitialized storage, no check assumed away, no change to ABI alignment. Publish exactly `count` via `MakeDynArray` only at the exit. Driver `counted_builder` checks the generated IR, valid and invalid callers, zero, negative, tail lengths and signed data. |
| Failure and resources | Constructor capacity remains zero in source. No allocation precedes fallible work because the admitted factory has none. A negative bound produces an empty array. For zero count, `align_rt_alloc(0)` returns null and consumes no allocation or test failpoint. For positive counts, one checked allocation replaces geometric reallocations. Unrepresentable byte products abort via existing size failure before any store. OOM still aborts. No recoverable allocation result, callback or other user-observable operation can intervene. The exact first failed request and diagnostic for impossible huge growth can change from OOM during growth to size overflow. Allocation counts are measurement instruments: exact-size malloc now increments `alloc_count` once where realloc did not. Realloc ordinals and test-only failure injection indices are not language guarantees. Local native probe compares arbitrary lengths, bytes requested, success, injected OOM, overflow and release. |
| Return and ownership | Retain ordinary entry setup and null/drop-bit initialization. No builder is published, moved, replaced or freed. No header allocation or arena. Emit the existing owned return with the same dynamic cleanup bit. Caller binding, replacement, propagation, Drop and return stay on their original paths. Only validated concrete bodies reach the optimization, including monomorphized and imported units. Interface, compiler-independent MIR vocabulary and runtime ABI stay unchanged. Compiler build identity invalidates objects. Driver `counted_builder` covers multi-file cached and whole-program execution. |
| Measurement | Compare `residency_sim` under the same LLVM target and count direct bounds failures separately from sign checks. Match generated array checksums and native time on the same machine. Times are local observations only. |

## Direct collection qualification

Using the original LLM `filled_table` and exported lookup and sum callers,
the arm64 baseline before this change emits the builder’s growth path.
Direct collection replaces it with a typed vectorizable fill. At 1,025
i64 elements, growth from four cells to 2,048 cells requires ten capacity
changes and ends at 16,384 requested bytes. A native allocation hook now
records one 8,200-byte request and one free. Zero and negative counts,
including i64::MIN, record no allocation. Hook tests verify that OOM,
size overflow and a negative index still reach their separate failures.
The linked programs agree for every count from −16 through 4,097 and
both endpoints of every nonempty result.

At LLM `6958b50e`, the standalone `residency_sim` module has 203 direct
IR bounds failures before and 99 after direct collection. Its runtime
builder push sites fall from 63 to 20. Standalone counts do not measure
the linked product’s complete sign-test target.

## Allocation-product guard extension

On the historical simulator, direct collection alone removed 104 optimized
IR bounds failures but added five arm64 bit-63 test branches. LLVM kept
both an unsigned overflow guard and a signed result guard on the same
allocation. Every producer of this checked product already supplies a
constant target-layout stride, enabling one equivalent limit comparison.

| Boundary | Decision and owner |
| --- | --- |
| Admissible inputs | At the existing LLVM allocation-size helper, receive the original i64 count and a u64 target stride. Reject a malformed count width. Keep all earlier evaluation, MIR guards, heap, arena, SoA, alignment and ownership decisions. No new source, MIR, ABI, profile or cache inputs. |
| Limit proof | Compare the i64 bit pattern as unsigned against `floor(i64::MAX / stride)` for positive strides, or `i64::MAX` if zero. All negative counts have the high bit set and fail in either case. At zero stride every nonnegative count has product zero. For all larger strides the test is precisely equivalent to representability of the nonnegative product in signed i64, including a stride exceeding i64::MAX where only zero fits. Use no runtime division or unchecked assumption. Only multiply on the success edge. Codegen `dynamic_allocation_sizes_are_checked_before_allocator_calls` owns limit, one-over, zero, negative, size-16, arena and SoA. A direct limit-table test compares the predicate with widened u128 products at both sides of each boundary. |
| Scope | Replace only allocation products. Keep checked SoA column ends, padding and total addition, dynamic virtual chunk offsets, byte-view conversion, user arithmetic, and the existing failure hook and location. The driver `par_map_over_padded_aos_uses_abi_stride` checks the exact folded byte count. Other `par_map` and `runway_a2_binary_codec` owners continue to pin independent overflow intrinsics. No changes to drops, moves, serialization, return, monomorphization or caller guards. Whole programs, cached objects and ThinLTO use the same lowering. Compiler identity separates artifacts. |
| Measurement | Recount direct calls and arm64 sign-test branches in the same old and current source modules. Retain the native boundary probes above. |

### Joint qualification

Compare `5b0cf37a` with direct collection, the limit guard and Plan285 on
Apple M1, LLVM 22.1.8, release profile and baseline CPU. The two exported
fill callers shrink from 508 to 480 bytes of arm64 text. The store loop
uses paired NEON stores. In a separate fixture the last-index caller
after an explicit positive length check loses its bounds failure. An
arbitrary index still has one.
The native fault probe reached the allocation hook with
`8 * floor(i64::MAX / 8)` bytes and failed before allocation at the next
count. A separate arithmetic probe compared the old and new predicates
over 90,117 cases including signed extremes, zero and u64::MAX strides.

Median thread CPU ns for a fill, checked sum and release, nine alternating
pairs, `floor(16,000,000 / cells)` calls per sample, matching checksums.
These are focused kernel observations under concurrent builds.

| Cells | Before | After |
| ---: | ---: | ---: |
| 134 | 940.77 | 68.73 |
| 1,024 | 4,232.41 | 352.81 |
| 131,072 | 409,882.52 | 45,812.50 |

For LLM R109, compile the listed module as the entry point with
`emit-llvm --stage optimized --profile release --target-cpu baseline`.
Count direct bounds failure calls and signed i64 less-than-zero comparisons
in Align functions. Separately count arm64 branch-and-link instructions
to the bounds failure and bit-63 test branches after `llc -mcpu=generic`.
Inlining, shared failure blocks and numerous other uses of sign tests
make the counts distinct. No consumer source changes.

| LLM and module | IR bounds | IR signed zero | arm64 bounds calls | arm64 bit 63 |
| --- | ---: | ---: | ---: | ---: |
| `6958b50e` residency_sim | 203 → 99 | 26 → 20 | 149 → 64 | 29 → 21 |
| `525be941` residency_sim | 190 → 110 | 25 → 19 | 129 → 68 | 28 → 20 |
| `6958b50e` expert_trace | 63 → 52 | 45 → 35 | 32 → 23 | 78 → 68 |
| `525be941` expert_trace | 63 → 52 | 45 → 35 | 32 → 23 | 78 → 68 |

### Return and native test ownership

Driver `counted_builder_returns_owned_storage` requires direct heap
collection and the owned cleanup bit on both explicit and tail returns.
The executable fixture replaces a nonempty fill with a nonempty index
array and drops the final result. Both new native paths run inside the
existing `owned_fixture` process-group supervisor, including compiler
discovery, linking and each generated executable.
