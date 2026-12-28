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

## Linked arm64 replay

On 2026-12-28, replayed R97 and [R109](287-counted-array-builders.md)
on Apple M1 with LLVM 22.1.8. The integration tree `35b76b21` combines
`83f5cb87` (#1480) and `d375f42c` (#1479). Build the release compiler
and matching runtime together. In each unmodified LLM source archive,
compile the native loaders with Clang at `-O2 -std=c11`, archive each with
`llvm-ar rcs`, and put their directory on `LIBRARY_PATH`. Set
`SDKROOT` to the macOS SDK and use a new cache per snapshot. Run twice.

```text
ALIGNC_CACHE="$PWD/cache" alignc build src/main.align --profile release --target-cpu baseline --cc "$(which clang)" --cache-stats --jobs 3
```

Resolve direct `bl` targets in the linked Mach-O with `nm -n` and
`llvm-objdump -d --no-show-raw-insn --no-symbolic-operands`. Count string
calls across the image. For the last two columns restrict callers to
`_align_fn$` functions. Count direct calls to `align_rt_bounds_fail`
and `tbz` or `tbnz` on bit 63 of an X register separately.

| Source | Prefix symbols / calls | Suffix symbols / calls | String equality calls | Bounds calls | Bit 63 |
| --- | ---: | ---: | ---: | ---: | ---: |
| `6958b50e` | 0 / 0 | 0 / 0 | 424 | 879 | 971 |
| `525be941` | 0 / 0 | 0 / 0 | 443 | 959 | 1,040 |

Both linked images meet R97's zero-symbol and 500-call criteria. On
`6958b50e`, the earlier compiler at `ba7e88ac` already has zero prefix
and suffix symbols and calls, 425 equality calls, 1,010 bounds calls and
1,074 bit tests. The comparison includes several compiler changes.

R109's target below 100 remains unmet. For the two sources, 398 and 420
bit tests respectively occur in functions without a direct `b` or `bl`
to either `align_rt_bounds_fail` or `align_rt_range_fail`. This count includes
signed arithmetic and application validation. It cannot determine which
checks are redundant.

| Source | Units | Cold / warm wall time | Warm frontend / object hits | Warning lines |
| --- | ---: | ---: | ---: | ---: |
| `6958b50e` | 213 | 76.20 / 0.39 s | 213 / 213 | 495 |
| `525be941` | 229 | 79.57 / 0.59 s | 229 / 229 | 505 |

One cold and warm pair per source. Cold hits were zero. The executable
and ordered warning lines matched byte for byte within each pair.

For a warm comparison on `6958b50e`, repeat with `--jobs 1` and separate
populated caches. Alternate compiler order across three pairs. From
`ba7e88ac` to the integration tree, frontend hits rose from 195 to 213.
Object hits stayed at 213 and all 495 warning lines matched across
compilers. Each compiler reproduced its own executable. Median elapsed
time fell from 10.18 to 0.37 s and median peak RSS from 271,237,120 to
122,847,232 bytes. These figures cover the combined changes including
diagnostic replay in Plan290. They are local
observations under concurrent work. Consumer adoption, inference
performance and GPU execution remain separate.
