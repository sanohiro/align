# Optimization references for Align

Start with the cost observed in a generated program. The links below point to
specific implementations or first-party descriptions. The last column gives
experiments and limits for Align. These are research notes, with no new
dependency, language decision or performance guarantee.

The [baseline comparisons](#local-comparisons) motivated three compiler
changes. See [repeated regex search](301-loop-regex-validation.md),
[parallel integer sums](302-staged-parallel-sums.md) and
[two-target higher-order calls](303-higher-order-choice.md) for eligibility
and fallback rules. The [same-source measurements](301-loop-regex-validation.md#matched-measurements-for-plans-301303)
include generated code size and compilation time.

| Observed cost | Start here |
| --- | --- |
| An indirect call per element or extra arrays before a sum | [Higher-order calls and fusion](#higher-order-calls-and-fusion) |
| One background job starts a whole pool, or a large scan runs serially | [Parallel work](#parallel-work) |
| Repeated allocation, scattered loads or large temporary indices | [Storage and locality](#storage-and-locality) |
| Repeated validation, short keys, parsing or decoding | [Text and binary data](#text-and-binary-data) |
| Expensive probes or sparse inputs | [Tables and sets](#tables-and-sets) |
| Scalar tails, math calls or redundant copies | [SIMD and math](#simd-and-math) |
| Buffer lifetime, submission or launch overhead | [I/O, processes and IPC](#io-processes-and-ipc) |
| Baseline timings and code size | [Local comparisons](#local-comparisons) |

## Higher-order calls and fusion

At Align `17785f38`, a small captured multiply passed to a local higher-order
loop already becomes direct arithmetic in optimized LLVM. The interesting
case is a choice between two functions that stays fixed throughout the loop.
A second opportunity is the boundary between a pipeline and its terminal.
See the [closure audit](12-pipeline-closure-memory-io-simd-audit.md) and
[parallel lowering](11-parallel-execution-optimization.md).

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [MLton closure conversion](https://github.com/MLton/mlton/blob/725dfdd9d0f9d7a93216394200198339ecfcb886/mlton/closure-convert/closure-convert.fun#L680-L708) | `valueLambdasInfo` associates possible lambdas with constructors. | Track a small, proven set of targets for a local function value. Preserve the selected environment and the timing of capture evaluation. Unknown targets retain the general call. |
| [Flambda 2 call simplification](https://github.com/ocaml-flambda/flambda-backend/blob/35b972c346ff40cee5ccee71a5c5870436cb9803/middle_end/flambda2/simplify/simplify_apply_expr.ml#L1161-L1189) and [Flambda inlining](https://ocaml.janestreet.com/ocaml-core/flambda_manual/index.html) | Distinguish known code, known arity and unknown calls. A known function body can have different environments. | Check the call convention, argument modes and return path before direct calls. An imported signature alone cannot supply a body. Compare whole-program and per-unit output. |
| [LLVM SimpleLoopUnswitch](https://github.com/llvm/llvm-project/blob/8ac27f9324f432d78eec65145727f5e0d0c81216/llvm/lib/Transforms/Scalar/SimpleLoopUnswitch.cpp#L3159-L3187) | Moves loop-invariant choices outside a loop with a cost bound on duplication. | For two cheap targets, try choosing the direct loop once in MIR. Measure text growth and compile time. Keep zero-trip behavior and avoid multiplying nested choices. |
| [Futhark fusion](https://futhark.readthedocs.io/en/stable/performance.html#fusion) | Composes array operations using producer and consumer dependencies. | Start with a single-use `map(f).par_map(g).sum()` on pure, total integer operations. Feed range partials directly. Reject transformations that move traps, reorder effects or duplicate work visible to another consumer. |
| [Rayon filter](https://github.com/rayon-rs/rayon/blob/599425d4a4c64714632817f48496dbc53f656a90/src/iter/filter.rs#L111-L136) and [sum](https://github.com/rayon-rs/rayon/blob/599425d4a4c64714632817f48496dbc53f656a90/src/iter/sum.rs#L69-L97) | A filter forwards accepted items to a folder. The sum reducer combines partial totals. | For `where(p).par_map(g).sum()`, skip rejected items before calling `g`. Avoid counting and scattering survivors when only a wrapping integer sum is needed. Keep empty-input semantics and strict floating-point order. |

Inspect `ParMapStage` and reduction eligibility in
[align_mir](../../crates/align_mir/src/lib.rs), the range kernel in
[align_codegen_llvm](../../crates/align_codegen_llvm/src/lib.rs) and
`align_rt_par_map_reduce` in [align_runtime](../../crates/align_runtime/src/lib.rs).
An existing stage-free reduction is a useful control. Parallel execution
remains explicit in source.

## Parallel work

The consumer examples include one concurrent operation in
`align-voice/src/assets.align`, `align-media/src/video.align` and
`align-llm/src/native_cuda_load.align`, and a burst of bands in
`align-llm/src/vision_resize.align`. Compare both shapes. A synchronous
singleton can lose the overlap that motivated the task.

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [Tokio blocking pool](https://github.com/tokio-rs/tokio/blob/96a844a2f519b94690bba31e7f7d526339e3933f/tokio/src/runtime/blocking/pool.rs#L611-L652) | Submission distinguishes waking an idle worker from handling a lack of idle workers. | `align_rt_tg_register` currently reaches `par_pool`, which starts all workers on first use. Try starting one and growing on demand up to the existing limit. Check nested waits, burst latency and immediate progress. |
| [Rayon splitters](https://docs.rs/rayon/latest/src/rayon/iter/plumbing/mod.rs.html#249-340) | A stolen job can replenish its split budget. Length bounds limit subdivision. | Compare skewed ranges with equal work. For `chunks(k)`, distinguish reading a slice header from scanning the entire payload. Charge payload bytes only for proven scans, with no global threshold cut. |
| [chili heartbeat](https://docs.rs/chili/0.2.1/src/chili/lib.rs.html#435-482) | `join_with_heartbeat_every` allows sequential joins between checks for work sharing. | Compare helper publication frequency inside nested range computations. Keep structured `spawn` progress independent of the next join. |
| [OpenCilk Cilkscale](https://www.opencilk.org/doc/reference/cilkscale/) | `wsp_dump` separates work, critical path and burdened span by region. | Compare scheduling cost, serial phases and bandwidth saturation in benchmarks. Include wall time and worker count. |

Revisit [structured task progress](180-structured-task-progress.md),
[task captures](259-task-owned-captures.md) and [worker overhead](295-worker-overhead.md)
before changing wakeups, capture storage or helper counts.

## Storage and locality

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [Zig MultiArrayList](https://github.com/ziglang/zig/blob/0.15.2/lib/std/multi_array_list.zig#L215-L243) | `slice` derives column bases in alignment order from one allocation and its capacity. | Hoist repeated column address calculations in existing SoA loops. Keep checked offsets and the physical layout. |
| [Odin SoA views](https://odin-lang.org/docs/overview/) | `soa_zip` and `soa_unzip` relate existing columns to a record view. | Inspect repeated projections over a lazy zip. Preserve length checks and lifetimes. A shared length proves no aliasing property. |
| [ggml graph allocator](https://github.com/ggml-org/ggml/blob/1b7fc2e968acd728a254926a97e673ce375e0942/src/ggml-alloc.c#L717-L745) | Tracks remaining children and live views separately before allowing storage reuse. | Look for single-use intermediates in generated array pipelines. Reject live subviews, incompatible storage and observable source uses. |
| [Roc lists](https://github.com/roc-lang/roc/blob/23ebd0ab79719f589a42fc73aca69155209100a3/src/builtins/list.zig#L1309-L1337) | `listAppendLeBytes` can write a word into exclusive spare capacity while advancing by the actual byte count. | Compare private builder appends with [existing fixed-width writes](299-runtime-io.md). Require room for the whole store and preserve every byte outside an exposed write. |
| [CBQN squeeze](https://github.com/dzaima/CBQN/blob/b4db324a99d6590d91b9b09bc36847f3254c1543/src/builtins/squeeze.c#L15-L74) | Reductions classify numeric arrays for narrower storage. | Prefer an already known bound for temporary indices. Include any classification pass in the cost. Keep public element widths and wrapping behavior. |
| [TinyGo OptimizeAllocs](https://github.com/tinygo-org/tinygo/blob/7674ae7b1550bb85c377c5d2981847c495c431e8/transform/allocs.go#L23-L51) | Checks escapes and a size limit before replacing an allocation with stack storage. | Inspect bounded compiler-generated scratch only. Retain explicit allocation, failure, ownership and cleanup semantics. |

One consumer pattern worth testing is a builder of consecutive indices
followed by a captured `sort_by_key` over a same-length view, as in
`align-llm/src/native_sampling.align`. Compare [counted builders](287-counted-array-builders.md)
and [sort reuse](300-sort-reuse.md) first. Check that keys are evaluated
once in input order, ties remain stable and float ordering is unchanged.

## Text and binary data

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [Rust regex searches](https://docs.rs/regex/latest/src/regex/regex/string.rs.html) and [regex-automata Input](https://github.com/rust-lang/regex/blob/fde4946d4a3cb367338a21493ec91ec7106a12b4/regex-automata/src/util/search.rs#L176-L209) | A search can advance its starting offset while retaining the original haystack and its boundary context. | In a loop over the same proven immutable text, validate UTF-8 once and keep `find_at` semantics. Retain offset checks, empty matches, anchors and error order. Keep validation at untrusted entry points. |
| [memchr Finder](https://github.com/BurntSushi/memchr/blob/9a179612d1a534ccd33546b9b21b44cc4ab3dfa6/src/memmem/mod.rs#L58-L86) | Reuses needle preprocessing across haystacks. | Check for repeated setup in parallel string predicates, including both count and scatter. Bound the searcher's lifetime by the needle and the join. Measure short inputs separately. |
| [Swift string comparison](https://github.com/swiftlang/swift/blob/swift-6.2-RELEASE/stdlib/public/core/StringComparison.swift#L22-L50) | `_stringCompareWithSmolCheck` orders small ASCII values using big-endian words. | Try bounded comparisons of short sort keys in the current view ABI. Check embedded NUL, UTF-8 byte order, equal prefixes and exact readable length. |
| [simdjson structural indexer](https://github.com/simdjson/simdjson/blob/v3.12.3/src/generic/stage1/json_structural_indexer.h#L68-L96) | `bit_indexer::write_indexes_stepped` batches writes of positions extracted from masks. | Align already scans with AVX2 and NEON. Compare output writes in `json_decode_index`. Prove space for every store independently of the final length. Keep [full grammar checks](187-indexed-json-array-grammar.md). |
| [base64-simd decode](https://github.com/Nugine/simd/blob/dff9585c080896a9ebdb8d6dcabce17bd69a0874/crates/base64-simd/src/decode.rs#L205-L233) | `decode_simd` maps, checks and packs blocks of input. | Compare large Base64 and URL-safe inputs in `base64_decode_impl`, including image data URLs. Keep short inputs scalar and test both alphabets, padding, invalid interior bytes and unused tail bits. Measure Hex separately. |
| [re2c Rust scanner](https://re2c.org/manual/manual_rust.html) | Custom checks can integrate boundary handling into a generated scanner for a fixed grammar. | Compare CSV quoting and CRLF with the existing byte searches. A borrowed slice has no spare sentinel. Distinguish embedded zero from end of input. |
| [zlib-ng function table](https://github.com/zlib-ng/zlib-ng/blob/b9483588809b703783b1ebea6b42dcd89a542cb2/functable.c#L137-L165) | Selects CPU-specific functions with generic implementations available. | Compare isolated, ABI-compatible final links for PNG inflate and [stream compression](266-streaming-compression.md). Confirm which library was linked. Preserve checksums, output limits, dictionaries and member rules. |

Inspect `align_rt_regex_find` and `abi_str_view` together. Both
`align-voice/src/tokenizer.align` and `align-media/src/tokenizers.align`
advance a byte offset. The voice tokenizer can move the next start back
inside the previous match. Substituting a precomputed list of matches would
lose that behavior. A cached pointer and length alone cannot prove that the
contents are unchanged.

## Tables and sets

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [hashbrown HashTable](https://docs.rs/hashbrown/latest/hashbrown/struct.HashTable.html) and [SSE2 groups](https://github.com/rust-lang/hashbrown/blob/v0.17.2/src/control/group/sse2.rs#L68-L96) | `match_tag` filters a group of candidate buckets before full key comparison. | Compare sparse integer keys in `group_agg_i64`. Keep dense indexing. Include tiny, skewed and high-cardinality inputs, table growth, collisions, output ordering and peak bytes. |
| [CPython compact dict](https://github.com/python/cpython/blob/v3.13.0/Objects/dictobject.c#L31-L59) | Width-selected `dk_indices` point into a dense entry array. | Narrow the private index in [dictionary encoding](296-dictionary-encoding.md) only when capacity and sentinels fit. Keep public IDs and first representatives unchanged. |
| [Abseil B-tree](https://abseil.io/about/design/btree) | Multiple keys per node reduce tree height. Splits and merges can move elements. | Compare against the existing ordered watch index only if profiles show lookup or iteration cost. Measure large values and check reference stability. |
| [CRoaring containers](https://github.com/RoaringBitmap/CRoaring/blob/v4.3.12/include/roaring/containers/containers.h#L790-L818) | `container_and_cardinality` counts intersections across array, bitmap and run representations. | Study sparse owned sets if a workload requires them. [Borrowed bitsets](271-borrowed-bitsets.md) already promise dense, allocation-free operation. |

## SIMD and math

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [Highway partial loads](https://google.github.io/highway/en/master/quick_reference.html) | `LoadN` and `LoadNOr` describe the readable lanes. Some masked operations can still fault. | Check tails next to inaccessible pages. Neither inactive addresses nor inactive operations may introduce a trap. |
| [ISPC packed stores](https://ispc.github.io/ispc.html) | `packed_store_active` compacts active lanes and reports the count. Other variants can write an extra element. | Try an existing mask or native compaction instruction. Preserve stable order and the exact writable span. Include the all-survivor case from the [pipeline audit](12-pipeline-closure-memory-io-simd-audit.md). |
| [Halide scheduling](https://github.com/halide/Halide/blob/7172e8a09313542daac104e55c31f0e2293e3c74/tutorial/lesson_05_scheduling_1.cpp#L475-L502) | Separates tiling, vectorizing inner work and parallelizing outer tiles. | Compare cache-sized tiles in image kernels with sequential row scans. Include edge tiles, row stride and working-set size. Never introduce implicit parallelism. |
| [SLEEF vector math](https://github.com/shibatch/sleef/blob/7623d6cfa2712462880fa63a4d0f0b5f775d1a83/src/libm/sleefsimdsp.c#L1310-L1338) and [CORE-MATH](https://core-math.gitlabpages.inria.fr/) | SLEEF's `xexpf` illustrates vector range reduction and approximation. CORE-MATH provides correctly rounded references for covered functions. | Inspect final assembly for explicit vector calls under [portable math](75-portable-math-plan.md). Check accuracy, NaNs, signed zero, infinities and subnormals per operation. Keep strict math defaults. |
| [Arm optimized routines](https://github.com/ARM-software/optimized-routines/blob/6af9c3ffa027a5095cea10cc920a969bffd93ba2/string/aarch64/memcpy.S#L43-L71) | The AArch64 copy implementation uses different paths by size and addresses overlap for moves. | Compare generated small fixed copies with the platform implementation. Keep overlapping moves distinct from calls requiring disjoint objects. |
| [Cranelift lowering](https://github.com/bytecodealliance/wasmtime/blob/2984ebe33cde25d67ea118063785fd101690c13b/cranelift/codegen/src/machinst/lower.rs#L475-L506) | Instruction selection exposes queries for values and the side effects of producing them. | Study how to avoid repeated producer walks in compiler analyses. Measure compile time separately and keep semantic decisions in MIR. |

## I/O, processes and IPC

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [TigerBeetle storage](https://github.com/tigerbeetle/tigerbeetle/blob/aea893f0298328321d57015d84717082358c2d2d/src/storage.zig#L269-L300) | A request embeds its completion state so a callback can recover the owner. | Study bounded, reusable request storage for repeated I/O. Keep addresses stable through completion and test short transfers, cancellation and reuse. |
| [liburing fixed reads](https://github.com/axboe/liburing/blob/70289d9152ee660e55583041ed09839132cded36/man/io_uring_prep_read_fixed.3#L1-L29) | A read names a registered buffer and an address range inside it. | Measure setup and retained memory for repeated Linux read windows. Do not recycle an in-flight buffer. Preserve ordinary synchronous semantics on every target. |
| [ripgrep searcher](https://github.com/BurntSushi/ripgrep/blob/496a9db8afade4e21334133af92fabff15f7cf4e/crates/searcher/src/searcher/mod.rs#L470-L510) | Exposes memory mapping and buffered search choices. | Compare small files, large sequential reads and changing files. Check the effects of truncation and the lifetime of borrowed data before considering mapping. |
| [Rust Unix process launch](https://github.com/rust-lang/rust/blob/8ef94ed76b11b93ad5dd7fd369b63cd6cd24ac17/library/std/src/sys/process/unix/unix.rs#L433-L500) | `posix_spawn` eligibility depends on platform behavior and file actions. | Compare launch setup with Align's existing [Darwin path](../../crates/align_runtime/src/process_launch/darwin.rs). Preserve descriptor actions, signal state, error reporting and reaping. |
| [iceoryx2 publisher](https://docs.rs/iceoryx2/latest/iceoryx2/port/publisher/struct.Publisher.html#method.loan_uninit) | A bounded loan can be initialized in place and then published. | [Shared memory windows](283-shared-memory-windows.md) already avoid a payload copy. Multiple in-flight slots would need explicit ownership, generation, recovery and backpressure rules. |
| [rtrb chunks](https://docs.rs/rtrb/latest/rtrb/chunks/index.html) | A single producer and single consumer can commit chunks spanning two slices around a ring boundary. | Compare batched handoff in a bounded one-to-one stream. The shared worker queue has multiple producers and consumers. |

## Local comparisons

These observations prioritize experiments. Only the source spelling or
probe changed. No compiler patch or end-to-end application was timed.

### Generated loops

Apple M1, Align `17785f38`, release profile, baseline CPU. Each exported
function consumed the same 1,048,576-element `i64` slice. Inputs were in
0 through 1023, half even. Check all sums against an independent scalar
loop. Warm each case, alternate order and take the median of 15 batches
of five calls. Times include temporary cleanup and exclude input creation.

| Source shape | Equivalent spelling for this input | Original ns/element | Alternative ns/element |
| --- | --- | ---: | ---: |
| Choose square or increment once, pass function value to a summing loop, square selected | Branch around two direct calls to the higher-order loop | 0.999 | 0.340 |
| Same choice, increment selected | Select the direct increment loop | 1.020 | 0.188 |
| Increment, parallel square, sum | Parallel square of the increment, sum | 0.365 | 0.130 |
| Keep evens, parallel square, sum | Parallel even-square or zero, sum | 1.151 | 0.135 |

The indirect call survives inside the first loop. Branching outside expands
its local function body from 108 to 312 bytes, measured by adjacent Mach-O
symbol offsets, excluding adapters. The pipeline alternatives call
`align_rt_par_map_reduce` instead of `align_rt_par_map` or
`align_rt_par_map_filter`. At these lengths the omitted integer payloads
are 8 MiB and 4 MiB respectively, calculated from result counts. The filter
comparison also changes predicate work and branching. It does not isolate
the cost of allocation.

### Repeated search and first use

- **Search.** Use ` ?[a-z]+` on repetitions of a space and `abcdefghijklmno`.
  Check every span. In an isolated Rust probe using regex 1.13.1, keep
  `find_at` and change only the frequency of checked UTF-8 conversion.
  For 64 KiB and 4,096 matches, checking the entire input on every call
  took 9.720 ms versus 0.323 ms once per scan. At 4 KiB the same pair
  took 57.8 and 20.5 microseconds. These are medians of 15 alternating
  batches of three scans after warmup. The baseline Align runtime took
  10.026 ms for the 64 KiB repeated search through its ABI. This input
  emphasizes validation cost and excludes tokenization and model execution.
- **Task startup.** Export the body of the [single-task fixture](../../bench/startup/fixtures/task-group-single.align)
  as a callable function. Across 25 fresh processes the median first call
  took 95 microseconds. The median per-call time over the next 1,000 calls
  per process was 3.31 microseconds. Both include spawn, wait and result
  access. Neither includes process launch. The gap includes all first-use
  work, so test pool growth independently before attributing the difference.

For a new result, record the source revision, target, input distribution,
observable output, emitted code, time and memory or code-size tradeoff.
Use [the test policy](16-test-policy.md) for correctness checks and keep
measurements separate from the PR gate.
