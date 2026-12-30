# Large records are cleared as a block

A slot which may be dropped before it is filled, or after its value moved out, is cleared: every
owner in it then reads as nothing. Codegen writes this as one store of a zero aggregate. LLVM splits
such a store into one for each scalar. A record of 5,184 bytes became several hundred stores, each
time it was cleared, and all of them went through every pass, instruction selection above all.

This is the other half of [plan 377](377-large-record-copies.md), which turns the loads and stores
of whole records into block copies.

## Rule

`clearAsBlocks` in `return_transport.cpp` is the last step of that pass.

| Boundary | Rule |
| --- | --- |
| Taken | A plain store of an all-zero struct or array of more than 256 bytes. It becomes one `memset` of its store size with its alignment. |
| Not taken | Volatile stores, vectors, and constants with a value or an undefined part. |
| Up to 256 bytes | Stay stores. A `memset` of the 200 bytes of an error of `pkg.db` made the machine code of align-pipeline 1 % larger and nothing faster. |
| Order | Behind the block copies, which look for the store that clears a value moved out. |
| Every source | All stores of the module, whoever wrote them: owners at the entry, values moved out, results of `json.decode`, empty payloads. |
| Unchanged | MIR, what is cleared and when, the bytes, the ABI. |

## Owner

| Cell | Owner |
| --- | --- |
| Both sides of the size, the alignment, and each kind which is not taken | `large_clears_become_block_clears` |
| Block copies decide as before, also when the value moved out is itself cleared by a `memset` | `large_aggregate_copies_become_block_copies_only_when_the_source_is_unchanged` |
| Large records keep their values and free what they own | The tests of the driver |

Six changes of single conditions are all found by the first, clears before the copies by the second. All 4,709 tests of the driver and of
`align_codegen_llvm` pass in 344 programs. The step does not depend on the target, and only macOS on
ARM64 was run.

## Sources read

| Source | What it does | Align |
| --- | --- | --- |
| Clang 22, [`CheckAggExprForMemSetUse`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.0/clang/lib/CodeGen/CGExprAgg.cpp#L2121-L2160) | An initializer of more than 16 bytes, of which three quarters or more are zero, is a `memset` and the stores of the rest | The same for what is all zero. A limit of 16 or 64 bytes gained nothing here |
| Clang 22, [`shouldUseBZeroPlusStoresToInitialize`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.0/clang/lib/CodeGen/CGDecl.cpp#L993-L1010) | A local variable which is all zero is always a `memset`. It never stores a whole aggregate | The front end which LLVM is made for does not write such stores |

## Decision

Keep. Apple M1, release profile, `emit-obj` of the whole program, user seconds, best of two runs, the
versions alternating.

| Program | Time before | After | Change | Machine code | After | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| align-llm `prompt_verifier_smoke` | 25.58 | 10.89 | -57 % | 615,880 | 405,328 | -34 % |
| align-llm main program | 45.67 | 41.69 | -9 % | 1,940,456 | 1,822,000 | -6 % |
| align-pipeline main program | 15.95 | 16.45 | same code | 738,124 | 738,124 | 0 % |
| align-media `gpu-owner` | 3.72 | 3.61 | same code | 183,328 | 183,328 | 0 % |

The last two show how far two runs of the same work differ. Every twelfth of the consumers' sources
which compile, 54 programs, has 5 % less machine code together. None has more than 24 bytes more.

At run time functions with records of 144 to 4,112 bytes, filled, left early, filled on one way or in
each turn of a loop, take 0 to 4 % less and never more than the noise. The set is `records`.

## Not kept

| Trial | Result |
| --- | --- |
| `memset` where codegen clears an owner | 25.3 to 16.7 s only: other places write zero records too |
| Not clearing at the entry, as an upper bound and not a correct program | 16.9 s, no better than the `memset` there |
