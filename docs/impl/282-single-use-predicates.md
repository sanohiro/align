# Single-use prefix and suffix comparisons

Plan251 reduced the cost of literal chains. Plan275 still found an out-of-line
helper for a dynamic prefix on a cold path at baseline. With LLVM 22, even a
hint leaves cost 50 above the threshold of 45. On the isolated historical
response unit, inlining its only prefix use removes 20 bytes of arm64 text.
There is no second call over which to amortize the standalone helper.

## Implementation closure matrix

| Boundary | Rule and acceptance |
| --- | --- |
| Selection | In release and fast, after the existing runtime merge has validated and internalized the guarded definitions, give an internal prefix or suffix helper with exactly one IR use the same mandatory inline attribute used for imported inline bodies. Resolve the physical name captured by the typed key. No lookup by guessed names. Driver `rt_lto::gate11_single_use_predicates` checks both predicates, shared definitions, all profiles, optimized and raw IR and the disabled path. Codegen `runtime_abi_rt_lto` owns name collisions and rejected artifacts. |
| Exclusions | An existing noinline, zero or multiple uses, equality, ASCII case folding, declarations, fallback, dev and size modes keep their policy. No blanket change of LLVM thresholds, targets, admission, linkage, pass order or number of pipelines. Existing `rt_lto` gates 1–10 own all target and ABI controls. A call can be cloned by subsequent optimizer decisions. There is no final-size guarantee. |
| Safety and control | The existing checked lengths, empty and nullable handling and exact byte comparison remain inside the same runtime bodies. No new storage, transfer, pointer lifetime, call evaluation order, cleanup, trap, return or failure behavior across branches, joins, loops, generics or imported functions. Runtime `str_predicate_range_matrix` and the shared staticlib/bitcode owners remain applicable. |
| Compilation | All ordinary, instrumented and ThinLTO producers share the same preoptimization module. Compiler identity separates object caches. No change to interfaces, symbol names or the runtime archive. Compare matched release binaries, native call counts, timings and output. The original product qualification stays separate from the compiler tests. |
