# Portable vector tuning and loop bounds

Plan275's 1,024-cell scan still emits a scalar pair on the arm64 macOS
baseline. LLVM 22's generic cost model interleaves by two but declines to
widen that reduction. The same IR, run through the same stock pipeline with
a fixed Apple Silicon scheduling model, uses two adjacent NEON vectors.
The ISA baseline in draft §3.4 already includes NEON. This is a cost-model
decision for the deployment target, independent of the CPU running alignc.

## Implementation closure matrix

| Boundary | Decision and regression owner |
| --- | --- |
| Target identity | Use the existing resolved triple, CPU, features and profile. Only `arm64` or `aarch64` on Apple macOS with `generic` CPU, empty feature string and release or fast gets LLVM `"tune-cpu"="apple-m1"`. No host probe, CPU change, feature additions, new pipeline or loop metadata. An explicit identical resolved CPU gets identical code. Negative cases include size and dev profiles, Linux arm64, x86-64 macOS, iOS and non-generic CPUs. Codegen `portable_tuning` covers the table. Compiler identity separates old artifacts, including ThinLTO and PGO. |
| Emission | Apply the one consuming compiler attribute to defined functions in the common profile sweep **after** runtime merge, including whole, unit, test, remark and IR paths. No declaration gets it. Retain strict rejection of all producer strings before link. Driver `rt_lto` gates 3 and 9 check all definition groups for any other strings and exact tuning where selected. Codegen `runtime_abi_rt_lto` tests own the pre-profile rejection, and driver gate 8 owns primitive inlining. |
| Program safety | Tuning expresses no assumption about address, alignment, aliasing, length, FP order or signed overflow. Leave MIR, guards, source-order effects, error paths, ownership, allocation, compiler interfaces, runtime and ABI unchanged. Driver `loop_facts` owns empty inputs, trap timing, branch and loop joins, mixed aliases, generics and imported code. The existing indexed-field owner now checks widening on the selected target. The local probe below checks tails and signed data. |
| Measurement | Reuse Plan275's baseline exports and diagnostic probe, alternate runs at 8, 134 and 1,024 elements and include working sets beyond L1. Compare vector loads, text bytes, time and checksums. Inspect LLM R109 on matched source. No fixed throughput promise. |

### ThinLTO split

`cache::PrelinkKey` deliberately omits the CPU. Never annotate a prelink
module. Keep its existing profile attributes unchanged, including for
function partitions and runtime LTO. Derive tuning from the inputs that
already feed target-machine construction and pass the optional model to
the existing local ThinLTO backend call as one nullable, static,
NUL-terminated ASCII string. After import and before optimization, apply
it to every definition. No retention of the input pointer, untrusted input, output,
or error path is added to that compiler-internal call. The backend key
includes CPU, features, profile, triple and compiler build. Codegen
`portable_tuning` checks prelink neutrality versus final emission, and
driver `thin_lto_cache` checks reuse and native results. The ordinary
object path, instrument-PGO and both inspection lenses get the same
post-merge attribute, after the baked-body validation. C++ return transport
already includes tuning strings in its subtarget classification.

## Local qualification

Compare `5b0cf37a` with the candidate on Apple M1, LLVM 22.1.8, release
profile, baseline target. In Plan275’s `get` and `scan` object the total
arm64 text remains 232 bytes. The scan now uses paired NEON loads,
`add.2d` and a horizontal reduction. The outer bounds failure remains
in both functions and the inner one remains in `get`. Each object passed
the same 529,935 value and failure-hook cases as Plan275.

Median thread CPU time per exported scan, in ns, from nine alternating
pairs with matching checksums. Each sample repeatedly scans one row
`floor(100,000,000 / cells)` times. The last two rows occupy 1 and 8 MiB.
Other builds ran concurrently, so these measurements illustrate the local
cost model and carry no timing threshold.

| Cells | Before | After |
| ---: | ---: | ---: |
| 8 | 5.67 | 3.66 |
| 134 | 47.48 | 21.84 |
| 1,024 | 363.31 | 191.45 |
| 131,072 | 46,478.24 | 29,673.01 |
| 1,048,576 | 403,889.47 | 295,239.92 |

Replaying the unmodified dynamic string prefix in LLM’s raw
`native_cuda_responses` unit with LLVM 22 `opt -O2` gave the same inliner
cost 50 and threshold 45 with and without tuning at `6958b50e` and
`525be941`. Plan287 measures the array factories in these revisions.

## Regression boundaries

* Resolve each pre-optimization definition or declaration to the exact
  contents of its own attribute group. Group numbers are local to an LLVM
  module. Check `sq` and `main` separately, and compare every runtime
  declaration's signature and complete group across emission modes.
  Leave the independently produced runtime declaration golden unchanged.
* Inspect the actual post-import module before inlining via the same ThinLTO
  backend call. An internal integer selector requests bitcode at the
  existing output path only in the codegen unit test. Object callers pass
  zero, and the shim accepts only zero (object) or one (inspection).
  No extra borrowed pointers, callback, returned buffer or persistent state. A failed write returns a distinct nonzero shim status. The
  `portable_tuning` owner checks the resolved model on a local definition
  and an imported body, with an untouched declaration and neutral profile.
  The fixture owns all scratch through success and failure. No cache key,
  import list, object path or user-facing mode changes.

The explicit post-import observation and paired native regression owners
bring the combined change above 1,000 lines. Keeping them with the
optimizations exercises the same compiler pipeline in one change. A
separate inspection facility would add a dormant ABI branch, and splitting
the allocation guard from its new producer would leave a measured increase
in sign-test branches in the simulator.
