# Optimization references for Align

## What to try next

Start with a cost seen in an Align program. The [local evidence](#follow-up-probes)
separates isolated prototypes, current behavior and cost estimates. These
are experiments on existing operations. None requires a new language feature.

| Priority | Reference and Align target | First change to test |
| --- | --- | --- |
| 1 | [yyjson](#document-strings-and-normalization) → JSON document output | Copy ordinary runs in `write_reescaped`. The LLM consumer uses this path. Include mixed escapes and very small output limits. |
| 2 | [LevelDB](#arena-allocation-and-column-operations) → arena allocation | Preserve the ordinary allocation cursor when a large request needs its own block. Measure reserved bytes separately from resident memory. |
| 3 | [µWebSockets](#websocket-masking) → `pkg.ws` | XOR complete words in the existing scratch buffer. Keep short frames and tails scalar. |
| 4 | [ICU4X](#document-strings-and-normalization) → NFC | Skip decomposition scratch for an entirely ASCII input. Verify the input distribution at the voice tokenizer first. |
| Workload dependent | [Rust driftsort and DuckDB](#arena-allocation-and-column-operations) → sort and join | Detect strict descent for total keys. Test compact hash tags separately on string joins. |
| Compiler tools | [Ruff and Oxc](#compiler-and-formatter) → formatter and parser | Borrow significant token text for comparison. Test token ownership changes independently. |

## OSS project index

The index is a discovery list. Only the shortlist above has a current
priority. A project link alone carries no claim about its fit or speed.

- Prefer [fast_float](#numbers-and-time) for decimal input. The
  [fast_double_parser authors](https://github.com/lemire/fast_double_parser#readme)
  recommend it, and its bounded input matches Align views.
- Drop [FASTER](https://github.com/microsoft/FASTER#readme) from the active
  list. Its maintainers have moved on, and the current database work
  concerns clients and result storage.
- Revisit [SPDK](https://spdk.io/doc/about.html) for direct storage queues
  or [DPDK](https://www.dpdk.org/about/) for packet processing only if a
  consumer needs those device interfaces. Regular files and socket writers
  have different ownership and waiting costs.

[Compilers](#compilers-and-build-tools) · [LLVM](#llvm-and-optimizing-compilers) ·
[Runtime and I/O](#memory-parallelism-and-io) · [Data processing](#collections-and-data-processing) ·
[Text and codecs](#text-parsing-and-codecs) · [SIMD and media](#simd-numerical-kernels-and-media) ·
[Networking and libraries](#networking-and-libraries)

[Research notes](#research-notes-and-measurements) · [Baseline](#local-comparisons) · [Follow-up probes](#follow-up-probes)

### Compilers and build tools

| Area | Projects |
| --- | --- |
| Lexing and parsing | [re2c](https://re2c.org/), [Tree-sitter](https://github.com/tree-sitter/tree-sitter), [Oxc](https://github.com/oxc-project/oxc), [SWC Next](https://github.com/swc-project/swc-next) |
| Type checking and editor analysis | [ty](https://github.com/astral-sh/ty), [TypeScript Go](https://github.com/microsoft/typescript-go), [rust-analyzer](https://github.com/rust-lang/rust-analyzer) |
| Formatting, linting and transforms | [Ruff](https://github.com/astral-sh/ruff), [Lightning CSS](https://github.com/parcel-bundler/lightningcss) |
| Bundling and dependency graphs | [esbuild](https://github.com/evanw/esbuild), [Rolldown](https://github.com/rolldown/rolldown), [Rspack](https://github.com/web-infra-dev/rspack) |
| Native compilation | [TinyCC](https://bellard.org/tcc/), [Go](https://github.com/golang/go), [Zig](https://ziglang.org/), [Odin](https://odin-lang.org/), [V](https://github.com/vlang/v) |
| Native code generation and JIT | [Cranelift](https://cranelift.dev/), [AsmJit](https://github.com/asmjit/asmjit), [LuaJIT](https://luajit.org/), [Luau](https://github.com/luau-lang/luau) |
| Whole-program and functional optimization | [MLton](https://github.com/MLton/mlton), [OxCaml / Flambda 2](https://github.com/oxcaml/oxcaml), [Roc](https://github.com/roc-lang/roc) |
| Build scheduling | [Ninja](https://ninja-build.org/), [FASTBuild](https://github.com/fastbuild/fastbuild) |
| Compilation caches | [ccache](https://ccache.dev/), [sccache](https://github.com/mozilla/sccache) |
| Linking | [LLD](https://lld.llvm.org/), [mold](https://github.com/rui314/mold), [Wild](https://github.com/wild-linker/wild) |
| GPU-hosted compilation | [gpucc](https://github.com/kklemon/gpucc) |

### LLVM and optimizing compilers

| Area | Projects |
| --- | --- |
| Compiler infrastructure | [LLVM](https://llvm.org/), [Clang](https://clang.llvm.org/), [MLIR](https://mlir.llvm.org/) |
| LLVM-based compilers | [rustc](https://github.com/rust-lang/rust), [Swift](https://github.com/swiftlang/swift), [LDC](https://github.com/ldc-developers/ldc), [Codon](https://github.com/exaloop/codon), [TinyGo](https://github.com/tinygo-org/tinygo) |
| Loop and SIMD optimization | [Polly](https://polly.llvm.org/), [ISPC](https://ispc.github.io/), [LoopVectorization.jl](https://github.com/JuliaSIMD/LoopVectorization.jl) |
| Array and image pipelines | [Futhark](https://futhark-lang.org/), [Halide](https://github.com/halide/Halide), [CBQN](https://github.com/dzaima/CBQN) |
| Tensor and GPU compilation | [Triton](https://github.com/triton-lang/triton), [IREE](https://github.com/iree-org/iree), [Apache TVM](https://github.com/apache/tvm), [XLA](https://github.com/openxla/xla) |
| Profile feedback and binary layout | [AutoFDO](https://github.com/google/autofdo), [Propeller](https://github.com/google/llvm-propeller), [BOLT](https://github.com/llvm/llvm-project/tree/main/bolt) |

### Memory, parallelism and I/O

| Area | Projects |
| --- | --- |
| Heap allocation | [mimalloc](https://github.com/microsoft/mimalloc), [jemalloc](https://github.com/jemalloc/jemalloc), [TCMalloc](https://github.com/google/tcmalloc), [snmalloc](https://github.com/microsoft/snmalloc), [rpmalloc](https://github.com/mjansson/rpmalloc) |
| Arena allocation | [bumpalo](https://github.com/fitzgen/bumpalo), [LevelDB](https://github.com/google/leveldb) |
| Memory and string primitives | [Arm optimized routines](https://github.com/ARM-software/optimized-routines), [glibc](https://github.com/bminor/glibc) |
| Parallel loops and task scheduling | [Rayon](https://github.com/rayon-rs/rayon), [oneTBB](https://github.com/uxlfoundation/oneTBB), [OpenCilk](https://www.opencilk.org/), [Taskflow](https://github.com/taskflow/taskflow), [BS::thread_pool](https://github.com/bshoshany/thread-pool), [chili](https://github.com/dragostis/chili) |
| Concurrent queues and ring buffers | [Crossbeam](https://github.com/crossbeam-rs/crossbeam), [ConcurrentQueue](https://github.com/cameron314/concurrentqueue), [Disruptor](https://github.com/LMAX-Exchange/disruptor), [rtrb](https://github.com/mgeier/rtrb) |
| Async runtimes | [Tokio](https://github.com/tokio-rs/tokio), [Seastar](https://github.com/scylladb/seastar), [Glommio](https://github.com/DataDog/glommio) |
| Event loops and asynchronous I/O | [libuv](https://github.com/libuv/libuv), [Mio](https://github.com/tokio-rs/mio), [liburing](https://github.com/axboe/liburing) |
| IPC and messaging | [iceoryx2](https://github.com/eclipse-iceoryx/iceoryx2), [Aeron](https://github.com/aeron-io/aeron) |

### Collections and data processing

| Area | Projects |
| --- | --- |
| Sorting | [driftsort](https://github.com/Voultapher/driftsort), [pdqsort](https://github.com/orlp/pdqsort), [IPS⁴o](https://github.com/ips4o/ips4o), [x86-simd-sort](https://github.com/numpy/x86-simd-sort) |
| Non-cryptographic hashing | [xxHash](https://github.com/Cyan4973/xxHash), [rapidhash](https://github.com/Nicoshev/rapidhash), [komihash](https://github.com/avaneev/komihash), [aHash](https://github.com/tkaitchuck/aHash) |
| Hash tables and ordered maps | [hashbrown](https://github.com/rust-lang/hashbrown), [Abseil](https://abseil.io/), [unordered_dense](https://github.com/martinus/unordered_dense), [parallel-hashmap](https://github.com/greg7mdp/parallel-hashmap), [robin-map](https://github.com/Tessil/robin-map) |
| Bitmaps and population count | [CRoaring](https://github.com/RoaringBitmap/CRoaring), [libpopcnt](https://github.com/kimwalisch/libpopcnt) |
| Integer compression | [bitpacking](https://github.com/quickwit-oss/bitpacking), [FastPFOR](https://github.com/fast-pack/FastPFOR), [Stream VByte](https://github.com/fast-pack/streamvbyte) |
| Columnar arrays and data frames | [Apache Arrow](https://github.com/apache/arrow), [Arrow Rust](https://github.com/apache/arrow-rs), [Polars](https://github.com/pola-rs/polars) |
| Aggregation, joins and query execution | [DuckDB](https://github.com/duckdb/duckdb), [ClickHouse](https://github.com/ClickHouse/ClickHouse), [Velox](https://github.com/velox-foundation/velox), [DataFusion](https://github.com/apache/datafusion) |
| Storage engines and transactions | [RocksDB](https://github.com/meta/rocksdb), [libmdbx](https://github.com/Mithril-mine/libmdbx), [TigerBeetle](https://github.com/tigerbeetle/tigerbeetle), [Valkey](https://github.com/valkey-io/valkey) |

### Text, parsing and codecs

| Area | Projects |
| --- | --- |
| String and file search | [memchr](https://github.com/BurntSushi/memchr), [StringZilla](https://github.com/ashvardanian/StringZilla), [ripgrep](https://github.com/BurntSushi/ripgrep), [Aho-Corasick](https://github.com/BurntSushi/aho-corasick) |
| Regular expressions | [Rust regex](https://github.com/rust-lang/regex), [RE2](https://github.com/google/re2), [Hyperscan](https://github.com/intel/hyperscan), [Vectorscan](https://github.com/VectorCamp/vectorscan) |
| Unicode and transcoding | [simdutf](https://github.com/simdutf/simdutf), [ICU4X](https://github.com/unicode-org/icu4x) |
| Decimal parsing | [fast_float](https://github.com/fastfloat/fast_float) |
| Number formatting | [Zmij](https://github.com/vitaut/zmij), [Dragonbox](https://github.com/jk-jeon/dragonbox), [Ryū](https://github.com/ulfjack/ryu), [itoa](https://github.com/dtolnay/itoa), [{fmt}](https://github.com/fmtlib/fmt) |
| Date and time parsing | [speedate](https://github.com/pydantic/speedate) |
| JSON | [simdjson](https://github.com/simdjson/simdjson), [yyjson](https://github.com/ibireme/yyjson), [Sonic](https://github.com/bytedance/sonic), [Glaze](https://github.com/stephenberry/glaze), [RapidJSON](https://github.com/Tencent/rapidjson), [simd-json](https://github.com/simd-lite/simd-json) |
| CSV | [rust-csv](https://github.com/BurntSushi/rust-csv), [csv-parser](https://github.com/vincentlaucsb/csv-parser), [qsv](https://github.com/dathere/qsv) |
| XML | [pugixml](https://github.com/zeux/pugixml) |
| Binary serialization | [FlatBuffers](https://github.com/google/flatbuffers), [Cap’n Proto](https://github.com/capnproto/capnproto), [rkyv](https://github.com/rkyv/rkyv) |
| Base64 and hex | [Nugine SIMD](https://github.com/Nugine/simd) |
| Compression | [LZ4](https://github.com/lz4/lz4), [Zstandard](https://github.com/meta/zstd), [Snappy](https://github.com/google/snappy), [libdeflate](https://github.com/ebiggers/libdeflate), [zlib-ng](https://github.com/zlib-ng/zlib-ng), [ISA-L](https://github.com/intel/isa-l) |

### SIMD, numerical kernels and media

| Area | Projects |
| --- | --- |
| Portable SIMD | [Highway](https://github.com/google/highway), [xsimd](https://github.com/xtensor-stack/xsimd), [SIMDe](https://github.com/simd-everywhere/simde) |
| Integer and floating-point math | [libdivide](https://github.com/ridiculousfish/libdivide), [SLEEF](https://github.com/shibatch/sleef), [CORE-MATH](https://core-math.gitlabpages.inria.fr/) |
| Linear algebra and vector search | [OpenBLAS](https://github.com/OpenMathLib/OpenBLAS), [BLIS](https://github.com/flame/blis), [Eigen](https://libeigen.gitlab.io/), [LIBXSMM](https://github.com/libxsmm/libxsmm), [NumKong](https://github.com/ashvardanian/NumKong) |
| Tensor kernels and inference | [CUTLASS](https://github.com/NVIDIA/cutlass), [oneDNN](https://github.com/uxlfoundation/oneDNN), [XNNPACK](https://github.com/google/XNNPACK), [FlashAttention](https://github.com/Dao-AILab/flash-attention), [ggml](https://github.com/ggml-org/ggml), [ONNX Runtime](https://github.com/microsoft/onnxruntime) |
| Fourier transforms | [FFTW](https://www.fftw.org/), [PocketFFT](https://github.com/mreineck/pocketfft) |
| Image processing and rendering | [libvips](https://www.libvips.org/), [libjpeg-turbo](https://www.libjpeg-turbo.org/), [Vello](https://github.com/linebender/vello) |
| Audio and video | [FFmpeg](https://ffmpeg.org/), [dav1d](https://code.videolan.org/videolan/dav1d/) |

### Networking and libraries

| Area | Projects |
| --- | --- |
| URLs and HTTP parsing | [Ada](https://github.com/ada-url/ada), [rust-url](https://github.com/servo/rust-url), [PicoHTTPParser](https://github.com/h2o/picohttpparser) |
| HTTP servers and protocols | [nginx](https://github.com/nginx/nginx), [H2O](https://github.com/h2o/h2o), [fasthttp](https://github.com/valyala/fasthttp), [nghttp2](https://github.com/nghttp2/nghttp2), [µWebSockets](https://github.com/uNetworking/uWebSockets) |
| Routing and web frameworks | [matchit](https://github.com/ibraheemdev/matchit), [Actix Web](https://github.com/actix/actix-web), [Hertz](https://github.com/cloudwego/hertz), [Fastify](https://github.com/fastify/fastify) |
| Templates and escaping | [Sailfish](https://github.com/rust-sailfish/sailfish), [Askama](https://github.com/askama-rs/askama) |
| Logging | [spdlog](https://github.com/gabime/spdlog), [Quill](https://github.com/odygrd/quill) |
| Database clients and bulk reads | [pgx](https://github.com/jackc/pgx), [rusqlite](https://github.com/rusqlite/rusqlite), [hiredis](https://github.com/redis/hiredis), [ConnectorX](https://github.com/sfu-db/connector-x) |
| Digests and TLS libraries | [BLAKE3](https://github.com/BLAKE3-team/BLAKE3), [BoringSSL](https://github.com/google/boringssl) |

## Research notes and measurements

Start with the cost observed in `alignc` or a generated program. The links
point to implementations, measurements and first-party descriptions. The
last column gives experiments and limits for Align. These are research
notes, with no new dependency, language decision or performance guarantee.

Use upstream comparisons to pick contenders for a particular workload.
Each result applies to the cited inputs and setup. A whole-parser timing
cannot isolate the gain from one data structure. Entries without comparative
timings illustrate a mechanism only. Align results come from the local
measurements linked below.

The [baseline comparisons](#local-comparisons) motivated three compiler
changes. See [repeated regex search](301-loop-regex-validation.md),
[parallel integer sums](302-staged-parallel-sums.md) and
[two-target higher-order calls](303-higher-order-choice.md) for eligibility
and fallback rules. The [same-source measurements](301-loop-regex-validation.md#matched-measurements-for-plans-301303)
include generated code size and compilation time.

| Observed cost | Start here |
| --- | --- |
| Token copies, AST allocation, slow type checks or formatting | [Frontend and diagnostics](#frontend-and-diagnostics) |
| Cold builds, watch latency, cache reads or linking | [Build pipeline](#build-pipeline) |
| Bounds checks, redundant temporaries or repeated MIR analysis | [MIR proofs and rewrites](#mir-proofs-and-rewrites) |
| Copies, scalar loops, missed inlining or poor instruction locality | [LLVM and native code](#llvm-and-native-code) |
| An indirect call per element or extra arrays before a sum | [Higher-order calls and fusion](#higher-order-calls-and-fusion) |
| One background job starts a whole pool, or a large scan runs serially | [Parallel work](#parallel-work) |
| Repeated allocation, scattered loads or large temporary indices | [Storage and locality](#storage-and-locality) |
| Repeated validation, short keys, parsing or decoding | [Text and binary data](#text-and-binary-data) |
| Number conversion, UTF-8, JSON output, CSV, XML or compression | [Conversion and codecs](#conversion-and-codecs) |
| Expensive probes or sparse inputs | [Tables and sets](#tables-and-sets) |
| Sorting, column selection, grouping or joins | [Column operations](#column-operations) |
| Scalar tails, math calls or redundant copies | [SIMD and math](#simd-and-math) |
| Buffer lifetime, submission or launch overhead | [I/O, processes and IPC](#io-processes-and-ipc) |
| HTTP parsing, routing, frames or database rows | [Network and package code](#network-and-package-code) |
| Baseline timings and code size | [Local comparisons](#local-comparisons) |

## Frontend and diagnostics

The [Oxc parser comparison](https://github.com/oxc-project/bench-javascript-parser-written-in-rust/blob/86b0c73a368143b40eb2c7d19dec19340a68d98f/README.md#L9-L33)
reports mean single-thread times of 14.5 ms for SWC Next, 17.5 ms for Oxc
and 48.8 ms for SWC on `typescript.js`, including destruction (M3 Max,
100 samples). Measure both construction and teardown on the same Align
files. Include a short erroneous file to expose changes to recovery.

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [Oxc identifier scanner](https://github.com/oxc-project/oxc/blob/crates_v0.159.0/crates/oxc_parser/src/lexer/identifier.rs#L43-L87) | Classify identifier bytes and recognize keywords against the source. | [`lex_ident`](../../crates/align_lexer/src/lib.rs) owns identifier strings and [`bump`](../../crates/align_parser/src/lib.rs) clones tokens. Defer string creation until a name enters the AST. Check byte spans, newline continuation, EOF and diagnostic order. |
| [SWC Next node storage](https://github.com/swc-project/swc-next/blob/v0.7.0/crates/swc_ecma_ast/src/lib.rs#L48-L100) | An arena separates kinds, spans, payloads and variable-length data. | Compare boxed [expressions](../../crates/align_ast/src/lib.rs) with indexed nodes on wide modules and deep expressions. Count allocations and peak bytes. Keep IDs tied to the parsed file across watch edits. |
| [Oxc symbol tables](https://github.com/oxc-project/oxc/blob/crates_v0.159.0/crates/oxc_semantic/src/scoping.rs#L53-L88) | Dense symbol columns share capacity. Redeclarations use sparse storage. | Measure successive name lookups in [`align_sema`](../../crates/align_sema/src/lib.rs) after resolution to local IDs. Preserve import visibility, no-shadow checks and both spans of a duplicate. |
| [Zig InternPool](https://github.com/ziglang/zig/blob/0.15.2/src/InternPool.zig#L7684-L7724) | Probe by hash, then compare the indexed key. | `intern_tagged_type` linearly searches a vector. Compare a side index for repeated and distinct nested `Option` and `Result` types. Include tiny tables. Keep full equality, first-seen IDs and interface bytes. |
| [rustc dataflow](https://github.com/rust-lang/rust/blob/1.90.0/compiler/rustc_mir_dataflow/src/framework/mod.rs#L264-L300) | Visit forward blocks in reverse postorder, reuse scratch and enqueue changed joins. | `solve_flow` already deduplicates work. Vary initial order on [escape and cleanup chains](../../bench/escape_state_transfer/README.md). Count revisits and copied state. Preserve reachability and source-order diagnostic replay. |
| [Ruff formatter](https://github.com/astral-sh/ruff/blob/a9021780829f902e04e3ab0f1991c66e1f09c220/crates/ruff_python_formatter/src/lib.rs#L142-L159) and [project timings](https://astral.sh/blog/the-ruff-formatter) | Keep tokens available alongside the syntax tree for formatting. | [`format_source`](../../crates/align_fmt/src/lib.rs) tokenizes its input twice. Try retaining the first tokens and comparing significant texts as borrowed spans. Keep the output re-lex and reparse, fixed-array semicolons, comments and refusal on drift. |

## Build pipeline

Separate the cold [multi-unit build](../../bench/build_pipeline/README.md),
a warm build in a fresh process, an in-process edit and the final link.
Record the number of units checked, lowered and emitted alongside wall
time and peak RSS. The [build plan](21-build-perf-plan.md) owns the
existing pipeline and cache boundaries.

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [esbuild scanner](https://github.com/evanw/esbuild/blob/v0.25.9/internal/bundler/bundler.go#L1532-L1623) and [three.js benchmark](https://esbuild.github.io/faq/#benchmark-details) | Assign a source ID and mark it visited before parallel parsing. | [`load_units`](../../crates/align_driver/src/lib.rs) already deduplicates. Compare parsing independent siblings under the existing job budget. Keep ID assignment, per-edge checks, observed reads and errors deterministic. |
| [TypeScript Go checker groups](https://github.com/microsoft/typescript-go/blob/89d5d5b2849a0db0957065889ca58536fa6d2e4a/internal/compiler/program.go#L666-L702) and [VS Code builds](https://devblogs.microsoft.com/typescript/announcing-typescript-7-0/) | Batch files per checker, collect diagnostics by file index. | Compare ready siblings in `walk_per_unit_at` on wide and chain-shaped import graphs. Share the budget with LLVM workers. Check duplicate work and byte identity at each `-j`. |
| [ty scope inference](https://github.com/astral-sh/ruff/blob/a9021780829f902e04e3ab0f1991c66e1f09c220/crates/ty_python_semantic/src/types/infer.rs#L522-L564) | Include the enclosing type context in a scoped query. ty led [14 of 17 editor workloads](https://astral.sh/blog/ty-1.0) for diagnostics after an edit. | Compare [memoization](../../crates/align_driver/src/memo.rs) after a private-body edit with clean checks. Change an import, expected type, generic body and source position separately. Verify warning spans and static input observations. |
| [xxHash streaming update](https://github.com/Cyan4973/xxHash/blob/v0.8.3/xxhash.h#L6457-L6528) and [small and large input results](https://github.com/Cyan4973/xxHash/blob/v0.8.3/README.md#L23-L42) | Complete the partial block, process stripes from the caller and retain the tail. | [Compiler identity](289-compiler-cache-reads.md) already streams 64 KiB windows. Profile short interface records separately. Test every split around 48 bytes and preserve both canonical hash lanes exactly. |
| [mold reachability](https://github.com/rui314/mold/blob/v2.40.4/src/passes.cc#L219-L232) | Newly live objects extend a parallel queue. The [1.56 GiB Clang 19 link](https://github.com/rui314/mold/blob/v2.40.4/README.md#L9-L19) took 1.35 s versus 5.20 s with lld on 16 simulated cores. | Replay the same Linux ELF objects and archives from `link_objects` externally. Separate ThinLTO time. Include small executables, symbol resolution, runtime selection and repeatability within each linker. |
| [gpucc reachability](https://github.com/kklemon/gpucc/blob/15c7fcf6ddff818b627531815f4acb3fce88c94c/src/arch_d.cu#L5586-L5598), [body skip](https://github.com/kklemon/gpucc/blob/15c7fcf6ddff818b627531815f4acb3fce88c94c/src/gpu_decl_pass.cuh#L4980-L4988) and [timings](https://github.com/kklemon/gpucc/blob/15c7fcf6ddff818b627531815f4acb3fce88c94c/docs/benchmarks.md#L12-L29) | Lower only functions reached from a unit's roots. A warm RTX 3090 daemon compiled 1,648 Linux C files in 0.57 s versus 27.6 s for `gcc -O2` on 31 vCPUs, without equivalent optimization or the kernel link. | Try the reachability rule on the CPU for [functions an entry never calls](#functions-an-entry-never-calls). Align checks every body and [always optimizes its output](21-build-perf-plan.md#principle), so the body skip and the headline ratio do not transfer. |

## MIR proofs and rewrites

Trace the first redundant operation back from raw IR to [MIR](04-mir.md).
For a missing proof, keep one input where the optimization must fail.
For a costly analysis, compare the number of visited nodes and peak memory
as well as compile time. These references illustrate implementation choices.

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [rustc instance collection](https://github.com/rust-lang/rust/blob/1.91.0/compiler/rustc_monomorphize/src/collector.rs#L549-L578) | Separate instances needed for code from items that still need checking. Deduplicate each before descending. | Count repeated generic instantiations across a diamond of imports. Compare whole-program and per-unit output. Retain template validation, concrete type identity and diagnostics even when no object is emitted. |
| [Go SSA prove](https://github.com/golang/go/blob/go1.25.0/src/cmd/compile/internal/ssa/prove.go#L1140-L1177) | Checkpoint and undo signed and unsigned relations when leaving a branch. | Trace repeated length tests through [byte ranges](../../crates/align_mir/src/byte_ranges.rs) and [loop versioning](../../crates/align_mir/src/loop_facts.rs). A sibling branch cannot inherit a fact. Test wraparound, zero trips and the failing iteration on the slow path. |
| [Cranelift e-graph rewrites](https://github.com/bytecodealliance/wasmtime/blob/v37.0.0/cranelift/codegen/src/egraph.rs#L297-L328) and [optimizer rollout](https://bytecodealliance.org/articles/wasmtime-and-cranelift-in-2023) | Bound recursive simplification of newly created pure expressions. | Count revisits to shared arithmetic in [deep pipelines](../../bench/deep_pipeline/README.md). Reuse a result only where its definition dominates. Exclude traps, mutable loads and effects. Keep validation exhaustive. |
| [rustc destination propagation](https://github.com/rust-lang/rust/blob/1.91.0/compiler/rustc_mir_transform/src/dest_prop.rs#L168-L213) | Screen borrowed locals, then compare live intervals only for candidate copies. | Trace adjacent aggregate temporaries at [tagged joins](../../bench/option_joins/README.md). Check overlapping lifetimes, required argument slots, partial initialization, source nulling and early return. |
| [MLIR One-Shot Bufferize](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/mlir/lib/Dialect/Bufferization/Transforms/OneShotAnalysis.cpp#L976-L994) and [conflict examples](https://mlir.llvm.org/docs/Bufferization/) | Check destination writability and whether a later read still needs old bytes. | Compare [buffer donation](../../bench/buffer_donate/kernel.align) and [sort reuse](300-sort-reuse.md) with a surviving subslice, a second consumer and a captured view. Last use of the owner alone cannot prove exclusivity. |
| [rustc drop elaboration](https://github.com/rust-lang/rust/blob/1.91.0/compiler/rustc_mir_transform/src/elaborate_drops.rs#L57-L86) | Track possible initialization and possible absence for move paths needing cleanup. | Compare `simplify_drop_state` and [shared Drop emission](../../crates/align_codegen_llvm/src/drop_codegen.rs) on [wide records](../../bench/large_drop_codegen/README.md). Count flags, IR lines and text bytes. Check exactly one Drop after partial moves, `?` and loop exits. |

## LLVM and native code

Use [explain-opt](09-explain-opt.md) and the [Clang comparison](../../bench/clang_ir_compare/README.md)
with the same target, CPU and optimization profile. Compare raw and optimized
IR first, then disassembly and native timings. The pass links below use
LLVM 22.1.8. Keep semantic decisions in MIR and supply LLVM only facts
established for the actual access, call or control path.

### Memory and vectorization

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [SROA](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Transforms/Scalar/SROA.cpp#L5619-L5651) and [MemCpyOpt](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Transforms/Scalar/MemCpyOptimizer.cpp#L840-L885) | Split a stack object by byte range or forward a call result directly into its final slot. | Distinguish [wide tagged storage](288-wide-tagged-storage.md) from [caller placement](67-caller-result-placement-plan.md). Count residual copies and spills. Check alignment, aliases, per-lane freeze and cleanup on both return arms. |
| [LICM](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Transforms/Scalar/LICM.cpp#L1166-L1206) | Consult MemorySSA for possible invalidation of a loop load. | For a repeatedly loaded slice length, inspect writes to the header separately from writes through its data pointer. Check the zero-trip path before hoisting a read. |
| [LoopAccessAnalysis](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Analysis/LoopAccessAnalysis.cpp#L523-L545) | Group accesses before generating runtime pointer checks. | Count `vector.memcheck` guards in zipped loops on disjoint, identical and partly overlapping slices. Equal lengths and distinct descriptors cannot justify `noalias`. |
| [LoopVectorize](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Transforms/Vectorize/LoopVectorize.cpp#L3904-L3965) and [LoopVectorization.jl](https://github.com/JuliaSIMD/LoopVectorization.jl/blob/v0.12.172/src/codegen/lowering.jl#L462-L489) | Compare scalar remainders with masked iterations. Julia varies the unrolling of the tail. | Sweep one element either side of vector width × unroll factor. The [255 vs 256 dot products](https://github.com/JuliaSIMD/LoopVectorization.jl/blob/v0.12.172/README.md#L66-L102) illustrate a sharp tail cost and different FP results. Start with wrapping sums. |
| [SLPVectorizer](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Transforms/Vectorize/SLPVectorizer.cpp#L23726-L23764) | Cost a tree of producers feeding adjacent stores, including external uses. | Inspect fixed-width record writes with and without a later scalar use. Count extracts and shuffles. Preserve initialized extent, trap order and partial failure writes. |
| [AArch64 costs](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Target/AArch64/AArch64TargetTransformInfo.cpp#L4995-L5035), [x86 costs](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Target/X86/X86TargetTransformInfo.cpp#L6812-L6843) and [ISPC gather coalescing](https://github.com/ispc/ispc/blob/v1.26.0/src/opt/GatherCoalescePass.cpp#L927-L964) | Price interleaved accesses per target. ISPC groups compatible gathers up to possible writes. | Compare RGB and RGBA strides with separate columns, including layout conversion. Inspect actual loads, shuffles and edge rows. Prove the full readable range before spanning gaps. |
| [InjectTLIMappings](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Transforms/Utils/InjectTLIMappings.cpp#L74-L106) | Map scalar calls to available vector variants by width and masking. | For [portable math](75-portable-math-plan.md), inspect the final linked symbols and scalar tails. Check the provider's accuracy and exceptional values for each function. |

The [Align M1 scan](285-portable-vector-tuning.md#local-qualification)
illustrates why target tuning belongs in the comparison. At 1,024 cells,
paired NEON loads replaced scalar code without raising the ISA baseline.
Median thread CPU time fell from 363.31 to 191.45 ns per scan. Other
builds ran concurrently. The dynamic prefix call in the same study still
missed inlining at cost 50 against threshold 45.

### Calls and code layout

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [InlineCost](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Analysis/InlineCost.cpp#L2116-L2158) | Vary the threshold with hotness and size goals. | Reproduce the [dynamic prefix](275-compiler-followup.md) with missed-inline remarks. Compare text growth and work removed in callers before changing any threshold. |
| [Indirect call promotion](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Transforms/Instrumentation/IndirectCallPromotion.cpp#L666-L703) | Guard a direct call to a frequent target. | Beyond [two proven targets](303-higher-order-choice.md), check for actual call-target profiles in [PGO](../../crates/align_codegen_llvm/src/pgo.rs). Reverse the target distribution at test time. Keep the general call, selected environment and ABI. |
| [FunctionImport](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/llvm/lib/Transforms/IPO/FunctionImport.cpp#L872-L922) and [ThinLTO measurements](https://blog.llvm.org/2016/06/thinlto-scalable-and-incremental-lto.html) | Traverse summaries with import thresholds adjusted for edge hotness. | Count imported bodies, inlined calls and rebuilt objects separately in [function-level incremental builds](../../bench/function_incremental/README.md). Include fresh thin-link time and the cost of editing a widely used callee. |
| [BOLT ExtTSP](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.8/bolt/lib/Passes/ReorderAlgorithm.cpp#L504-L552) | Place basic blocks using edge counts and block sizes. [Figure 10](https://arxiv.org/pdf/1809.04676#page=8) reports a 4.17% improvement for PGO+LTO Clang over retaining block order in BOLT. | Profile Linux ELF `alignc` on a separate training corpus. Measure held-out build time, instruction-cache misses and binary size. A faster compiler says nothing about generated application latency. |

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
| [LLVM SimpleLoopUnswitch](https://github.com/llvm/llvm-project/blob/8ac27f9324f432d78eec65145727f5e0d0c81216/llvm/lib/Transforms/Scalar/SimpleLoopUnswitch.cpp#L3159-L3187) | Moves loop-invariant choices outside a loop with a cost bound on duplication. | [Plan 303](303-higher-order-choice.md) covers a bounded two-target choice. Keep captured and unknown targets as controls. Track text growth before widening the rule. |
| [Futhark fusion](https://futhark.readthedocs.io/en/stable/performance.html#fusion) | Composes array operations using producer and consumer dependencies. | [Plan 302](302-staged-parallel-sums.md) fuses eligible integer `map(f).par_map(g).sum()` chains. Keep trapping functions and observable intermediate arrays on the materializing path. |
| [Rayon filter](https://github.com/rayon-rs/rayon/blob/599425d4a4c64714632817f48496dbc53f656a90/src/iter/filter.rs#L111-L136) and [sum](https://github.com/rayon-rs/rayon/blob/599425d4a4c64714632817f48496dbc53f656a90/src/iter/sum.rs#L69-L97) | A filter forwards accepted items to a folder. The sum reducer combines partial totals. | [Plan 302](302-staged-parallel-sums.md) skips rejected elements before the terminal call in eligible `where(p).par_map(g).sum()` chains. Keep empty-input and strict floating-point cases as controls. |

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
| [libgomp guided](https://github.com/gcc-mirror/gcc/blob/f590d8f20813e667cf0bf9258ed3f742062cb749/libgomp/iter.c#L294-L337) and [oneTBB auto partitioner](https://github.com/uxlfoundation/oneTBB/blob/914f8cd7ae0219c2630b9077d9c8fb837a355082/include/oneapi/tbb/partitioner.h#L72-L75) | The next range is a share of what is left, or there are four times as many parts as threads. | [Plan 486](486-par-map-by-its-time.md) measures the first elements, then claims a quarter of a share of what is left. |
| [chili heartbeat](https://docs.rs/chili/0.2.1/src/chili/lib.rs.html#435-482) | `join_with_heartbeat_every` allows sequential joins between checks for work sharing. | Compare helper publication frequency inside nested range computations. Keep structured `spawn` progress independent of the next join. |
| [OpenCilk Cilkscale](https://www.opencilk.org/doc/reference/cilkscale/) | `wsp_dump` separates work, critical path and burdened span by region. | Compare scheduling cost, serial phases and bandwidth saturation in benchmarks. Include wall time and worker count. |
| [Crossbeam batch stealing](https://github.com/crossbeam-rs/crossbeam/blob/crossbeam-deque-0.8.6/crossbeam-deque/src/deque.rs#L738-L780) | Limit a steal to roughly half the available work and an explicit cap. | Compare with [worker claims](295-worker-overhead.md) under a burst followed by one expensive range. Count retries, idle workers and time until the last join. Preserve single ownership of every task. |
| [Tokio local handoff](https://github.com/tokio-rs/tokio/blob/tokio-1.48.0/tokio/src/runtime/scheduler/multi_thread/worker.rs#L607-L666) and [scheduler measurements](https://tokio.rs/blog/2019-10-scheduler) | Prefer a recently woken task with a budget to limit repeated local execution. | In the [task group probe](../../bench/task_group/README.md), separate handoff latency from pool startup. Compare short chains with unrelated queued work. Align workers can block, so a private queue must never strand a dependency. |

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
| [bumpalo allocation](https://github.com/fitzgen/bumpalo/blob/v3.19.0/src/lib.rs#L1888-L1960) and [LevelDB large blocks](https://github.com/google/leveldb/blob/1.23/util/arena.cc#L20-L55) | Allocate downward or isolate large requests. Bumpalo's [direction comparison](https://fitzgen.com/2019/11/01/always-bump-downwards.html) found up to 19% higher allocation throughput but a 4% slowdown growing a string. | Test each change independently in `Arena::alloc_class` with small allocations around a 64 KiB spill. Check zero size, absolute alignment, initialization class and retained bytes. Include zeroing, as in the [pool experiment](../../bench/arena_pool/README.md). |
| [mimalloc free collection](https://github.com/microsoft/mimalloc/blob/v3.1.5/src/page.c#L170-L206) and [allocator study](https://www.microsoft.com/en-us/research/publication/mimalloc-free-list-sharding-in-action/) | Detach a page's cross-thread free list and collect blocks locally. | [`alignc` already uses mimalloc](../../crates/align_driver/src/main.rs). Compare allocation and destruction on the same compiler worker versus handoff to a different one. Keep generated-program allocator provenance separate. |

One consumer pattern worth testing is a builder of consecutive indices
followed by a captured `sort_by_key` over a same-length view, as in
`align-llm/src/native_sampling.align`. Compare [counted builders](287-counted-array-builders.md)
and [sort reuse](300-sort-reuse.md) first. Check that keys are evaluated
once in input order, ties remain stable and float ordering is unchanged.

## Text and binary data

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [Rust regex searches](https://docs.rs/regex/latest/src/regex/regex/string.rs.html) and [regex-automata Input](https://github.com/rust-lang/regex/blob/fde4946d4a3cb367338a21493ec91ec7106a12b4/regex-automata/src/util/search.rs#L176-L209) | A search can advance its starting offset while retaining the original haystack and its boundary context. | [Plan 301](301-loop-regex-validation.md) covers proven stable owned input. Keep offset checks, anchors, empty matches and full validation for borrowed or mutable input. |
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

## Conversion and codecs

Separate recognition, conversion and materialization. For example, the
[fast_float sample](https://github.com/fastfloat/fast_float/blob/v8.0.2/README.md#L413-L430)
reports 1,042 MB/s against 191 MB/s for `strtod` on its 2.1 MB random-number
input. The [yyjson DOM comparison](https://github.com/ibireme/yyjson/blob/0.12.0/README.md#L27-L47)
reports 1.72 GB/s parsing and 1.42 GB/s writing `twitter.json` on an EPYC
7R32 with GCC 9.3, using the ordinary yyjson row. Those rates measure
different work. For Align, check output bytes, allocation and the first
rejected input before comparing rates.

### Numbers and time

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [fast_float digit blocks](https://github.com/fastfloat/fast_float/blob/v8.0.2/include/fast_float/ascii_number.h#L120-L170) and [rounding fallback](https://github.com/fastfloat/fast_float/blob/v8.0.2/include/fast_float/parse_number.h#L260-L282) | Accumulate eight decimal digits at once. Resolve ambiguous truncated significands with more precision. | Compare long mantissas in [JSON number conversion](../../crates/align_runtime/src/json_number.rs) separately from [short integers](../../bench/str_parse_i64/README.md). Keep integer-based rounding independent of host rounding mode, direct f32 results and overflow errors. |
| [Zmij decimal decomposition](https://github.com/vitaut/zmij/blob/73e3ff41cced3199b061b90ec0770bbf013c5dd6/zmij.cc#L1373-L1390) and [M1 double comparison](https://vitaut.net/posts/2025/faster-dtoa/) | Separate binary-to-decimal conversion from writing the final spelling. | Measure digit selection and full rendering in [JSON](../../bench/json_numeric/README.md) and [primitive output](109-float-print-scratch.md). A round trip alone cannot prove [canonical text](108-float-text-capacity.md). Check extreme exponents, ties and signed zero. |
| [{fmt} decimal writer](https://github.com/fmtlib/fmt/blob/11.2.0/include/fmt/format.h#L1164-L1196) | Fill backward by pairs with a digit table. | [Builders already use pairs](217-builder-decimal-pairs.md). Compare [print_line](../../crates/align_runtime/src/print_line.rs) in isolation and with the real sink. Include tiny values, signed minimum, table footprint and the final newline. |
| [speedate fixed fields](https://github.com/pydantic/speedate/blob/v0.17.0/src/date.rs#L330-L370) and [valid and invalid timings](https://github.com/pydantic/speedate/blob/v0.17.0/README.md#L133-L153) | Check the available prefix, then load date digits and separators at known offsets. | Use the [named timestamp corpus](../../bench/time_parse/README.md) for leap days, offsets, endpoints and malformed data. Keep each Align grammar and precision rule. speedate accepts additional spellings. |

### Strings and structured input

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [simdutf lookup](https://github.com/simdutf/simdutf/blob/v7.3.0/src/generic/utf8_validation/utf8_lookup4_algorithm.h#L166-L210) and [validation study](https://arxiv.org/abs/2010.03090) | Combine byte-class lookups with previous-block state. | Compare the [valid UTF-8 path](../../bench/utf8_lossy/README.md) on ASCII, Japanese and mixed text. Split multibyte sequences at every block edge. Recover the exact first error and replacement spans on failure. |
| [ICU4X composition](https://github.com/unicode-org/icu4x/blob/bf913b202f566e4882e3b94e42121978779ea0b2/components/normalizer/src/lib.rs#L1584-L1606) | Pass a starter through when the next scalar cannot combine backward. | [`pkg.unicode` normalization](../../crates/align_runtime/src/unicode_nfc.rs) counts and fills decomposition scratch. Compare already-normalized runs with combining marks and Hangul. Preserve the pinned Unicode data, owned output and error behavior. |
| [Teddy builder](https://github.com/BurntSushi/aho-corasick/blob/1.1.3/src/packed/teddy/builder.rs#L98-L132) and [regex prefilter selection](https://github.com/rust-lang/regex/blob/fde4946d4a3cb367338a21493ec91ec7106a12b4/regex-automata/src/meta/strategy.rs#L81-L110) | Limit packed pattern sets and consider whether a filter can reject enough work. | Compare repeated [delimiter searches](../../crates/align_runtime/src/str_find_any.rs) on small ASCII sets and larger sets sharing UTF-8 lead bytes. Include setup and early hits. Confirm full scalars and return the earliest byte offset. |
| [simdjson On-Demand lookup](https://github.com/simdjson/simdjson/blob/v3.12.3/include/simdjson/generic/ondemand/value_iterator-inl.h#L209-L239) | Start at the cursor and wrap on a miss. | Compare ordered reads, permutations and misses against [document traversal](../../bench/json_doc_keys/README.md). Wrapping alone can pick a later duplicate. Retain [first match, escaped keys and full validation](298-json-runtime.md). |
| [yyjson string writers](https://github.com/ibireme/yyjson/blob/0.12.0/src/yyjson.c#L8609-L8658) | Separate proven escape-free strings from the general encoder. | Test [document re-escaping](#document-strings-and-normalization) separately from typed output. Vary escape density in the [JSON escape corpus](core-design/json-escape-benchmark-evidence.md). Charge any scan needed for the proof. Preserve bounded writes, embedded NUL and exact allocation. |
| [Polars line masks](https://github.com/pola-rs/polars/blob/rs-0.51.0/crates/polars-io/src/csv/read/parser.rs#L544-L612) and [rust-csv DFA](https://github.com/BurntSushi/rust-csv/blob/1.3.1/csv-core/src/reader.rs#L780-L811) | Mask quoted newlines with prefix XOR or reduce input bytes to a small transition alphabet. | Compare [CSV field discovery](../../bench/csv_quoted_scan/README.md) on many short rows and long quoted fields. Split doubled quotes and CRLF across blocks. Validate quote placement independently of parity. |
| [pugixml text conversion](https://github.com/zeux/pugixml/blob/v1.15/src/pugixml.cpp#L2712-L2759) and [in-memory corpus](https://pugixml.org/benchmark.html) | Scan literal spans between entities and line endings, compacting gaps in mutable storage. | Profile [XML](../../crates/align_runtime/src/xml.rs) admission, event iteration and owned text separately. Copy runs into the result only. Mutating the reader input would corrupt borrowed names and repeated getters. |
| [libdeflate loop bounds](https://github.com/ebiggers/libdeflate/blob/v1.24/lib/deflate_decompress.c#L275-L300) and [HTSlib comparisons](https://www.htslib.org/benchmarks/zlib.html) | Bound worst-case input and output per fast iteration for whole-buffer inflate. | Compare complete in-memory payloads with [gzip decoding](124-complete-decompression.md). Charge output growth and all members. Keep native validation, checksum, trailing-byte and expansion limits. Benchmark [streams](266-streaming-compression.md) separately. |
| [hex-simd](https://github.com/Nugine/simd/blob/dff9585c080896a9ebdb8d6dcabce17bd69a0874/crates/hex-simd/src/decode.rs#L92-L138) and [codec benchmarks](https://github.com/Nugine/simd-benches) | Handle exact short sizes separately from the wide decode loop. | Compare [hex decoding](../../bench/hex_decode/README.md) around 16, 32 and 64 bytes. Include odd input, mixed case and invalid final digits. Keep [Base64](../../bench/base64_decode/README.md) alphabet and tail checks independent for [`pkg.auth`](pkg-design/auth.md). |

## Tables and sets

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [hashbrown HashTable](https://docs.rs/hashbrown/latest/hashbrown/struct.HashTable.html) and [SSE2 groups](https://github.com/rust-lang/hashbrown/blob/v0.17.2/src/control/group/sse2.rs#L68-L96) | `match_tag` filters a group of candidate buckets before full key comparison. | Compare sparse integer keys in `group_agg_i64`. Keep dense indexing. Include tiny, skewed and high-cardinality inputs, table growth, collisions, output ordering and peak bytes. |
| [CPython compact dict](https://github.com/python/cpython/blob/v3.13.0/Objects/dictobject.c#L31-L59) | Width-selected `dk_indices` point into a dense entry array. | Narrow the private index in [dictionary encoding](296-dictionary-encoding.md) only when capacity and sentinels fit. Keep public IDs and first representatives unchanged. |
| [Abseil B-tree](https://abseil.io/about/design/btree) | Multiple keys per node reduce tree height. Splits and merges can move elements. | Compare against the existing ordered watch index only if profiles show lookup or iteration cost. Measure large values and check reference stability. |
| [CRoaring containers](https://github.com/RoaringBitmap/CRoaring/blob/v4.3.12/include/roaring/containers/containers.h#L790-L818) | `container_and_cardinality` counts intersections across array, bitmap and run representations. | Study sparse owned sets if a workload requires them. [Borrowed bitsets](271-borrowed-bitsets.md) already promise dense, allocation-free operation. |

## Column operations

[DuckDB's sort comparison](https://duckdb.org/2025/09/24/sorting-again)
timed 100 million integers on an M1 Max with ten threads. The redesign
cut the median from 1.028 to 0.587 s on random input and from 0.912 to
0.181 s on ascending input. Separate those distributions in Align's
[cases for each area](../../bench/areas/README.md). Measure scratch,
decoration, movement and any final permutation with the sort.

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [Rust driftsort](https://github.com/rust-lang/rust/blob/1.85.0/library/core/src/slice/sort/stable/drift.rs#L191-L260) and [distribution study](https://github.com/Voultapher/sort-research-rs/blob/main/writeup/driftsort_introduction/text.md) | Recognize natural runs and combine unsorted regions for stable quicksort. | Compare with [alternating merge buffers](294-sort-merge.md) for built-in total orders. Include descending runs containing equal keys. Preserve the existing comparison sequence for user comparators. |
| [DuckDB sort selection](https://github.com/duckdb/duckdb/blob/v1.4.0/src/common/sorting/sorted_run.cpp#L107-L129) | Use vergesort with a radix fallback for supported keys. | Isolate a sequential fixed-width key pass. Charge any original ordinals needed for stable ties. Keep signed ordering, one key evaluation per row and explicit parallelism. |
| [Arrow string rank](https://github.com/apache/arrow-rs/blob/60.0.0/arrow-ord/src/rank.rs#L138-L182) and [tie comparison](https://github.com/apache/arrow-rs/blob/60.0.0/arrow-ord/src/rank.rs#L270-L297) | Sample prefix collisions before caching wider prefixes. Arrow reports [up to 3.2× for ranking](https://arrow.apache.org/blog/2026/09/29/arrow-rs-60.0.0/). | Compare [string keys](88-copy-string-sort-plan.md) with random prefixes and common path prefixes. Check length, embedded and trailing NUL, full byte comparison on ties and readable bounds. |
| [Arrow fixed-width filter](https://github.com/apache/arrow-rs/blob/60.0.0/arrow-select/src/filter.rs#L977-L1020) | Copy selected ranges or individual elements. | Compare clustered and alternating masks with equal survivor counts in `where` on Copy records. Include mask construction, exact output allocation, predicate evaluations and stable order. |
| [ClickHouse string dispatch](https://github.com/ClickHouse/ClickHouse/blob/v24.8.1.2684-lts/src/Common/HashTable/StringHashTable.h#L302-L382) and [design](https://clickhouse.com/blog/hash-tables-in-clickhouse-and-zero-cost-abstractions) | Separate empty, short fixed-width and general keys. Trailing NUL needs special handling. | Extend [group reuse](../../bench/group_by_reuse/README.md) across 8, 16 and 24 bytes. Read only within the view. Preserve global first-seen order, original representatives and the [constant-column path](296-dictionary-encoding.md). |
| [DuckDB radix partitions](https://github.com/duckdb/duckdb/blob/v1.4.0/src/execution/radix_partitioned_hashtable.cpp#L505-L578), [salt probes](https://github.com/duckdb/duckdb/blob/v1.4.0/src/execution/aggregate_hashtable.cpp#L609-L647) and [cardinality sweep](https://duckdb.org/2022/03/07/aggregate-hashtable) | Partition for locality and reject candidates with hash bits before loading full keys. | Add sparse and hot-key cases beside the [dense control](../../bench/group_by/README.md). Compare [fused SoA aggregates](263-soa-fused-group-aggregates.md). Include partition traffic, full equality and wrapping sums. |
| [Velox join probes](https://github.com/velox-foundation/velox/blob/eedf18e263924ace36e1049df9ea9d08a340abcc/velox/exec/HashTable.cpp#L667-L695) and [hit-rate sweep](https://github.com/velox-foundation/velox/blob/eedf18e263924ace36e1049df9ea9d08a340abcc/velox/exec/benchmarks/HashTableBenchmark.cpp#L72-L141) | Stage prefetch, probe and confirmation across independent keys. | Batch left probes in `frame_inner_join_impl` for both counting and filling. Check [collisions and fanout](../../bench/frame_join/README.md), the scratch bound, `max_pairs` before publication and left-major, ascending-right order. |
| [Quickwit BitPacker4x](https://github.com/quickwit-oss/bitpacking/blob/bb6341a3e160f3566351b47e4b0dee6a17f80a39/src/bitpacker4x.rs#L360-L404) | Pack 128 integers per block. The [single-thread i5-8250U run](https://github.com/quickwit-oss/bitpacking/blob/bb6341a3e160f3566351b47e4b0dee6a17f80a39/README.md#L139-L166) decoded 5.5 vs 1.8 billion integers/s for 4x and 1x, using different formats. | Try private sequential index streams with a proven range. Charge packing, tails and repeated reads. Fall back for wide values and leave public dictionary IDs and [codec bytes](../../bench/codec_columns/README.md) intact. |

## SIMD and math

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [Highway partial loads](https://google.github.io/highway/en/master/quick_reference.html) | `LoadN` and `LoadNOr` describe the readable lanes. Some masked operations can still fault. | Check tails next to inaccessible pages. Neither inactive addresses nor inactive operations may introduce a trap. |
| [ISPC packed stores](https://ispc.github.io/ispc.html) | `packed_store_active` compacts active lanes and reports the count. Other variants can write an extra element. | Try an existing mask or native compaction instruction. Preserve stable order and the exact writable span. Include the all-survivor case from the [pipeline audit](12-pipeline-closure-memory-io-simd-audit.md). |
| [Halide scheduling](https://github.com/halide/Halide/blob/7172e8a09313542daac104e55c31f0e2293e3c74/tutorial/lesson_05_scheduling_1.cpp#L475-L502) | Separates tiling, vectorizing inner work and parallelizing outer tiles. | Compare cache-sized tiles in image kernels with sequential row scans. Include edge tiles, row stride and working-set size. Never introduce implicit parallelism. |
| [SLEEF vector math](https://github.com/shibatch/sleef/blob/7623d6cfa2712462880fa63a4d0f0b5f775d1a83/src/libm/sleefsimdsp.c#L1310-L1338) and [CORE-MATH](https://core-math.gitlabpages.inria.fr/) | SLEEF's `xexpf` illustrates vector range reduction and approximation. CORE-MATH provides correctly rounded references for covered functions. | Inspect final assembly for explicit vector calls under [portable math](75-portable-math-plan.md). Check accuracy, NaNs, signed zero, infinities and subnormals per operation. Keep strict math defaults. |
| [Arm optimized routines](https://github.com/ARM-software/optimized-routines/blob/6af9c3ffa027a5095cea10cc920a969bffd93ba2/string/aarch64/memcpy.S#L43-L71) | The AArch64 copy implementation uses different paths by size and addresses overlap for moves. | Compare generated small fixed copies with the platform implementation. Keep overlapping moves distinct from calls requiring disjoint objects. |
| [Cranelift lowering](https://github.com/bytecodealliance/wasmtime/blob/2984ebe33cde25d67ea118063785fd101690c13b/cranelift/codegen/src/machinst/lower.rs#L475-L506) | Instruction selection exposes queries for values and the side effects of producing them. | Study how to avoid repeated producer walks in compiler analyses. Measure compile time separately and keep semantic decisions in MIR. |

### Arithmetic kernels

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [libdivide signed division](https://github.com/ridiculousfish/libdivide/blob/53b36fcacfd031ec0a0837db759f057eb03bacbe/libdivide.h#L1701-L1754) and [cost discussion](https://libdivide.com/) | Amortize a multiply-high, shift and sign correction plan over a runtime-invariant divisor. | A baseline M1 loop summing i64 quotients still emits scalar sdiv instructions for a runtime divisor. Sweep reuse count including setup. Test powers of two, both signs, zero trips, zero divisor and signed minimum divided by −1. Invalid division must fail at the original operation. |
| [libpopcnt](https://github.com/kimwalisch/libpopcnt/blob/ce70409b5312727f70dad97833d78ec42ada71cc/libpopcnt.h#L817-L852) | Select by ISA and length. The [133.5 GB/s result](https://github.com/kimwalisch/libpopcnt/blob/ce70409b5312727f70dad97833d78ec42ada71cc/README.md#L111-L124) repeatedly counts 16 KB on an EPYC 9R14 with AVX-512. | The [M1 baseline already vectorizes](#cases-to-keep-as-controls). Compare [bitset lowering](../../crates/align_codegen_llvm/src/bitset.rs) on 256 flags, long hot spans and data beyond cache. Keep dirty edge bits masked, loads in bounds and scratch allocation-free. |
| [NumKong dot](https://github.com/ashvardanian/NumKong/blob/de20ea8b63476a5e701fd4f266bcf6405bd7edb1/include/numkong/dot/skylake.h#L270-L291) and [2,048-element results](https://github.com/ashvardanian/NumKong/blob/de20ea8b63476a5e701fd4f266bcf6405bd7edb1/README.md#L17-L30) | Widen f32 inputs and use f64 FMA with masked tails. The Sapphire Rapids comparison includes dispatch and differing precision. | Compare explicitly widened dots at matched accuracy and order. Report error as well as throughput. Never contract or reassociate strict operations implicitly. |
| [OpenBLAS blocking](https://github.com/OpenMathLib/OpenBLAS/blob/v0.3.30/driver/level3/level3.c#L288-L334) and [BLIS microtiles](https://github.com/flame/blis/blob/1.2/frame/3/gemm/bli_gemm_ker_var2.c#L307-L367) | Separate cache-sized panel traversal from a register-sized multiplication kernel. | For explicit matrix loops, compare skinny, square and edge tiles. Time packing and reuse separately. Include strides, scratch lifetime and the single-thread case. |
| [Triton coalescing](https://github.com/triton-lang/triton/blob/v3.4.0/lib/Dialect/TritonGPU/Transforms/Coalesce.cpp#L39-L84) | Group related accesses by shape and contiguity order before choosing elements per GPU thread. | Use as a layout study for adjacent column accesses. Compare unit and non-unit strides on the actual target. GPU warp costs do not predict CPU vector width. |
| [glibc x86-64 moves](https://github.com/bminor/glibc/blob/glibc-2.42/sysdeps/x86_64/multiarch/memmove-vec-unaligned-erms.S#L19-L47) | Select vector copies, repeated moves or non-temporal stores by size, overlap and page offsets. | Pair with the Arm copy above. Vary source and destination alignment independently. Include immediate rereads and both overlap directions before valuing streaming stores. |

## I/O, processes and IPC

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [TigerBeetle storage](https://github.com/tigerbeetle/tigerbeetle/blob/aea893f0298328321d57015d84717082358c2d2d/src/storage.zig#L269-L300) | A request embeds its completion state so a callback can recover the owner. | Study bounded, reusable request storage for repeated I/O. Keep addresses stable through completion and test short transfers, cancellation and reuse. |
| [liburing fixed reads](https://github.com/axboe/liburing/blob/70289d9152ee660e55583041ed09839132cded36/man/io_uring_prep_read_fixed.3#L1-L29) | A read names a registered buffer and an address range inside it. | Measure setup and retained memory for repeated Linux read windows. Do not recycle an in-flight buffer. Preserve ordinary synchronous semantics on every target. |
| [ripgrep searcher](https://github.com/BurntSushi/ripgrep/blob/496a9db8afade4e21334133af92fabff15f7cf4e/crates/searcher/src/searcher/mod.rs#L470-L510) | Exposes memory mapping and buffered search choices. | Compare small files, large sequential reads and changing files. Check the effects of truncation and the lifetime of borrowed data before considering mapping. |
| [Rust Unix process launch](https://github.com/rust-lang/rust/blob/8ef94ed76b11b93ad5dd7fd369b63cd6cd24ac17/library/std/src/sys/process/unix/unix.rs#L433-L500) | `posix_spawn` eligibility depends on platform behavior and file actions. | Compare launch setup with Align's existing [Darwin path](../../crates/align_runtime/src/process_launch/darwin.rs). Preserve descriptor actions, signal state, error reporting and reaping. |
| [iceoryx2 publisher](https://docs.rs/iceoryx2/latest/iceoryx2/port/publisher/struct.Publisher.html#method.loan_uninit) | A bounded loan can be initialized in place and then published. | [Shared memory windows](283-shared-memory-windows.md) already avoid a payload copy. Multiple in-flight slots would need explicit ownership, generation, recovery and backpressure rules. |
| [rtrb chunks](https://docs.rs/rtrb/latest/rtrb/chunks/index.html) | A single producer and single consumer can commit chunks spanning two slices around a ring boundary. | Compare batched handoff in a bounded one-to-one stream. The shared worker queue has multiple producers and consumers. |
| [Go slog handler](https://github.com/golang/go/blob/go1.25.0/src/log/slog/handler.go#L270-L324), [spdlog file sink](https://github.com/gabime/spdlog/blob/v1.15.3/include/spdlog/sinks/basic_file_sink-inl.h#L36-L45) and [sink timings](https://github.com/gabime/spdlog/blob/v1.15.3/README.md#L470-L489) | Assemble one record before submitting it to the writer. | [`align_rt_log_line`](../../crates/align_runtime/src/lib.rs#L11343-L11376) submits three pieces for nonempty plain text and 34 for 32 newlines. Separate writer calls from system calls. Try bounded batching on unbuffered sinks first. Preserve allocation, first-error and [flush rules](std-design/log.md). |

## Network and package code

Measure [route dispatch](../../bench/web_router/README.md), [server CPU and
allocations](../../bench/http_path/README.md) and [end-to-end requests](../../bench/web_e2e/README.md)
separately. In the recorded six-to-128 route comparison, a static hit near
the head of a sibling chain grew from 48.5 to 51.1 ns, while a tail hit
grew from 60.7 to 127.6 ns. That makes sibling selection a useful experiment.
[matchit's 130-route comparison](https://github.com/ibraheemdev/matchit/blob/v0.8.6/README.md#L112-L138)
uses a different harness. Compare the same path sequence and work per lookup
before drawing a conclusion about Align.

| Read | Mechanism | Align experiment and limit |
| --- | --- | --- |
| [PicoHTTPParser completion scan](https://github.com/h2o/picohttpparser/blob/dd573d8fa9264c646a400e96ce9f07dea6f156e4/picohttpparser.c#L205-L230) and [parser comparison](https://httpworkshop.org/workshop2015/presentations/oku-picohttpparser.pdf#page=12) | Resume near the previous end, keeping three bytes for a split terminator. | [Both Align paths already resume](#cases-to-keep-as-controls). Measure the final response-head pass separately. Preserve strict CRLF, early errors, limits and body bytes received with the head. |
| [matchit radix search](https://github.com/ibraheemdev/matchit/blob/v0.8.6/src/tree.rs#L630-L664) | Check a compact child-byte index before following a pointer. Save skipped alternatives for backtracking. | Compare a first-byte filter on the existing [`tree_walk`](../../apps/web/pkg/web/internal/router.align) sibling chain. Include shared initial bytes, deep misses and parameter fallback. Keep static, parameter and wildcard priority, then method handling. |
| [nginx writev chain](https://github.com/nginx/nginx/blob/release-1.28.0/src/os/unix/ngx_writev_chain.c#L49-L103) and [span coalescing](https://github.com/nginx/nginx/blob/release-1.28.0/src/os/unix/ngx_writev_chain.c#L152-L175) | Build a bounded vector and advance by actual bytes sent. | [HTTP responses already gather](299-runtime-io.md). Count calls on fragmented [stream writes](../../bench/http_stream/README.md). Merge only within a common live allocation. Preserve short writes, timeout budget, signal policy and cleanup. |
| [nghttp2 receive windows](https://github.com/nghttp2/nghttp2/blob/v1.66.0/lib/nghttp2_session.c#L4970-L5026) | Track pending updates and available credit separately for streams and the connection. | On [multiplexed reads](284-http2-streams.md), vary caller buffer size and interleave small responses with a large one. Count stalls, buffered bytes and time to first event. Keep protocol processing in the linked engine and preserve response limits. |
| [µWebSockets unmasking](https://github.com/uNetworking/uWebSockets/blob/v20.74.0/src/WebSocketProtocol.h#L288-L340) | Repeat a four-byte mask across a word and rotate it for partial input. Some loops touch a padded tail. | See the [word-loop probe](#websocket-masking). Compare [`read_data_payload`](../../apps/ws/pkg/ws.align) at all four offsets. Use full words only inside the exact scratch span, then a bounded tail. Preserve control-frame handling and frame-local mask position. |
| [Sailfish HTML escaping](https://github.com/rust-sailfish/sailfish/blob/78f9f11022c79ca48034366d009fde0526c87809/sailfish/src/runtime/escape/avx2.rs#L16-L68) and [short path](https://github.com/rust-sailfish/sailfish/blob/78f9f11022c79ca48034366d009fde0526c87809/sailfish/src/runtime/escape/mod.rs#L85-L118) | Locate entity bytes with a vector mask and enumerate set bits. | Compare [existing literal runs](168-html-ordinary-runs.md) in `pkg.template` on plain, sparse and dense inputs. Include the length pass, all five exact entities, builder growth and UTF-8 admission. |
| [rust-url percent encoder](https://github.com/servo/rust-url/blob/a714e477d1c0413a5bc190d50ca6fbca19fd6892/percent_encoding/src/lib.rs#L147-L177) | Yield whole unchanged spans between escaped bytes. | [Align](../../crates/align_runtime/src/lib.rs#L14053-L14088) already handles a long clean prefix. Try resuming bulk copies after an escape in [`pkg.s3`](../../apps/s3/pkg/s3.align). Preserve path slashes, component escaping, uppercase hex and encoded ordering including duplicates. |
| [hiredis bulk replies](https://github.com/redis/hiredis/blob/v1.3.0/read.c#L398-L436) | Recognize a bulk length separately from payload availability. | Compare [`parse_get`](../../apps/kv/pkg/kv.align) with fragmented length lines and payloads. Reject excess length before buffering. Keep nil distinct from empty and preserve the [reuse vs close rules](pkg-design/kv.md) for decoding and framing errors. |
| [pgx scan plans](https://github.com/jackc/pgx/blob/v5.7.6/pgtype/pgtype.go#L1061-L1114) and [int8 dispatch](https://github.com/jackc/pgx/blob/v5.7.6/pgtype/int.go#L1349-L1387) | Choose a decoder by PostgreSQL type, wire format and destination. | Compare per-execution setup with per-row dispatch on [100,000 int8 rows](../../bench/pkg_db_postgres_binary/README.md). Align already reads scalar results directly. Record first-row and full-scan costs, nulls, exact lengths and cleanup. |
| [rusqlite row views](https://github.com/rusqlite/rusqlite/blob/v0.37.0/src/row.rs#L304-L329) | Limit a borrowed value to the current row even though the statement lives longer. | In [dynamic row materialization](../../bench/pkg_db_dynamic/README.md), count intermediate copies before the required region copy. Check embedded NUL, empty blobs, row advancement, early Drop and statement finalization. |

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

## Follow-up probes

These results use Apple M1 and Align `e1e3868d` (the source tree merged
as `6099ba2a`). They describe local experiments outside the shipped tree.
Use them to select a workload and a control. They do not predict whole
applications or other CPUs.

### WebSocket masking

[µWebSockets](https://github.com/uNetworking/uWebSockets/blob/v20.74.0/src/WebSocketProtocol.h#L288-L340)
repeats the four mask bytes across a word. Its padded overrun path cannot
be used on an exact Align slice. Extract the inner loop of
[`read_data_payload`](../../apps/ws/pkg/ws.align#L406-L430). Compare that
loop with an Align prototype that builds a repeated mask once, uses
`u64_le`, XOR and `set_u64_le` only on complete words and finishes with
the original byte loop. No extra allocation. Optimized LLVM shows i64 XOR
in the main loop. This is word-at-a-time execution, with no SIMD claim.

The 32 KiB scratch size is a multiple of four. Each full read therefore
starts the next chunk at mask phase zero. Specialize **both** loops to
that phase for this comparison. Median nanoseconds per call on an
unaligned hot slice, including mask setup, excluding socket reads and
output append, follow.

| Bytes | Byte loop | Word loop |
| ---: | ---: | ---: |
| 7 | 6.20 | 8.05 |
| 125 | 107.15 | 13.43 |
| 4,096 | 3,278 | 286 |
| 32,768 | 26,115 | 2,231 |

Use the baseline release target. Run three sets of 16 alternating batches
after warmup. Each batch uses `2 * (1 + floor(400000 / length))` calls.
Check lengths 0–256 and 32,759–32,768, offsets 0–7 in storage and both
neighboring guards against scalar XOR. Also check the general version
at all four mask phases. The fixed-phase function body grew from 76 to
216 bytes by adjacent Mach-O symbol offsets. Check the full frame path
before deciding on a cutoff or changing control frames.

### Document strings and normalization

- [yyjson](https://github.com/ibireme/yyjson/blob/0.12.0/src/yyjson.c#L8609-L8658)
  distinguishes ordinary input from strings needing escape work.
  [Document re-escaping](../../crates/align_runtime/src/json_doc_encode.rs#L64-L82)
  pushes each literal byte. The LLM consumer enables it in
  `src/codex_json.align` and `src/opencode_compaction_guard.align`.
  Test bounded literal runs with the [existing special-byte scanner](../../crates/align_runtime/src/json_string.rs#L99).
  Preserve invalid-input rejection and [Plan 238](238-json-document-render-options.md)
  failure order. Never scan a huge token in full under a tiny output cap.
- For a parsed root string of 4,096 ASCII `a` bytes and a 4,098-byte cap,
  normal re-escaping took 11.84 µs. A backslash search followed by the
  existing raw-token writer took 0.36 µs for identical output. One escaped
  newline at the end erased that advantage (10.34 vs 10.47 µs). This
  comparison estimates headroom on clean strings. It does not test a
  run-based implementation. Include builder creation, finish, byte comparison
  and release. Exclude parsing. Use the release runtime and 15 alternating
  batches after two warmups.
- [ICU4X](https://github.com/unicode-org/icu4x/blob/bf913b202f566e4882e3b94e42121978779ea0b2/components/normalizer/src/lib.rs#L1584-L1606)
  illustrates checking whether composition is needed. A narrower Align
  experiment bypassed [both decomposition passes](../../crates/align_runtime/src/unicode_nfc.rs#L83-L125)
  only for **whole ASCII** input. An ASCII prefix may compose with a later
  combining mark. Keep UTF-8 admission, extent checks and a fresh owned
  output. Reconcile allocation failure and scratch ownership with
  [Plan 191](191-unicode-nfc.md) before implementation.
  A standalone Rust 1.100.1 optimized harness using the same tables and
  allocator stubs on both arms measured 274.5 vs 0.38 µs for 4,096 `a`
  bytes, including comparison and free. Use 15 alternating batches of 85
  calls after two warmups. Japanese and decomposed text used the normal
  path. No tokenizer speedup is established.

### Arena allocation and column operations

- [LevelDB](https://github.com/google/leveldb/blob/1.23/util/arena.cc#L20-L35)
  preserves the current block across a large spill. [Align](../../crates/align_runtime/src/lib.rs#L17728-L17793)
  continues only in the last chunk. Alternate 256 bytes and 65,536 bytes
  64 times in one arena at alignment 8. Each large block has at most
  eight bytes left. The current policy requests 128 chunks totaling
  8,389,120 bytes. Retaining one ordinary cursor alongside 64 dedicated
  blocks would request 65 chunks totaling 4,260,352 bytes. These are
  backing capacity calculations, excluding headers and allocator rounding.
  Measure resident memory separately. Preserve absolute alignment,
  zeroed and uninitialized allocation classes and bulk cleanup on reset.
- [Rust driftsort](https://github.com/rust-lang/rust/blob/1.85.0/library/core/src/slice/sort/stable/drift.rs#L225-L247)
  detects descending runs. [Align's ordered precheck](../../crates/align_mir/src/lib.rs#L19095-L19134)
  exits on ascending input. The current baseline `slice<u64>.sort()`
  took 44.9 µs ascending and 728.7 µs strictly descending on 65,536
  elements (median of 31 thread CPU measurements including release,
  original input and sorted result checked). This is an input comparison.
  Try reversing only a proven strictly descending result, saving the
  512 KiB merge buffer. Equal keys require stable order. Exclude partial
  orders and user comparators. Evaluate each key once in original order.
- [DuckDB](https://github.com/duckdb/duckdb/blob/v1.4.0/src/execution/aggregate_hashtable.cpp#L609-L640)
  filters by hash bits. [String join](../../crates/align_runtime/src/lib.rs#L13273-L13346)
  checks candidates in both count and fill. On the [join fixtures](../../bench/frame_join/src/main.rs#L193-L222),
  modeling a six-bit tag from the high end of the existing hash reduces
  equality calls from 257,628 to 161,688 for 80,000 equal-value keys per
  side and from 131,072 to 2,252 for the single-bucket case. No speedup
  is assumed. The [index bound](pkg-design/frame.md#L102-L108) implies
  `R < C <= 2^58`. Explore packing tags into links only with an explicit
  empty sentinel, replacing all signed emptiness checks. Preserve full
  equality on tag hits, output order, pair limits and scratch accounting.

### Compiler and formatter

[Ruff](https://github.com/astral-sh/ruff/blob/a9021780829f902e04e3ab0f1991c66e1f09c220/crates/ruff_python_formatter/src/lib.rs#L142-L159)
retains tokens alongside the syntax tree. In [Align](../../crates/align_fmt/src/lib.rs#L31-L86),
first compare significant token text through borrowed iterators. Then
let the parser borrow token slices to avoid re-lexing the input and
cloning output tokens. Keep output lexing, parsing and normalization checks.
All 136 formatted files matched. The counts include allocation and
reallocation calls in a separate instrumented build.

| Format in memory | Current | Borrow text | Also borrow tokens |
| --- | ---: | ---: | ---: |
| 37 app files, ms | 54.46 | 46.81 | 41.44 |
| 37 app files, allocation calls | 772,009 | 494,815 | 391,990 |
| 99 examples, ms | 8.55 | 7.45 | 6.13 |
| 99 examples, allocation calls | 159,459 | 98,665 | 78,154 |

[Oxc](https://github.com/oxc-project/oxc/blob/crates_v0.159.0/crates/oxc_parser/src/lexer/identifier.rs#L43-L87)
uses source positions for identifiers. A separate [parser](../../crates/align_parser/src/lib.rs#L479-L484)
experiment moved owned payloads at `bump` instead of cloning them. Lexing,
parsing and destruction of the app corpus took 12.07 vs 10.25 ms. Debug
dumps of all 136 trees matched. Moving and borrowing the same tokens are
alternative designs. Do not add the savings. Check error recovery separately.
Both experiments used Rust 1.96.1 with optimization, mimalloc and 24
rotating-order passes. Report median thread CPU time including destruction
and excluding file I/O. These measurements do not cover a complete build.

### Functions an entry never calls

[gpucc](https://github.com/kklemon/gpucc) drops unreached `static inline`
functions before code generation. Align lowers every function of every
imported unit. The table counts Align function bodies in raw `emit-llvm`
output for align-llm `0b905e9b`, following references from `main`. The
release compiler was built just before `52f9ca25`.

| Entry | Functions | Not reached | Raw IR lines not reached |
| --- | ---: | ---: | ---: |
| `main` | 2,981 | 303 | 5.3% |
| `prompt_verifier_smoke` | 818 | 279 | 18.5% |
| `responses_repetition_smoke` | 341 | 238 | 57.1% |
| `prompt_score_smoke` | 581 | 528 | 90.0% |

At most eight per entry are unreachable within their own unit. The rest are
unused `pub` functions of imported units and the helpers only they call. The
linker already strips unreferenced sections, so expect a shorter cold build
and no faster program. Time that build before adding a pass. An object pruned
for one entry may lack a function another entry needs, so include a second
entry over the same units with a warm cache. Keep diagnostics for unreached bodies, test roots, `--export`
and functions reached through values, Drop or resources.

Parallel lexing has little to recover here. Lexing, parsing and dropping all
426 files in `align-llm/src` (4.36 MB) took 54.6 ms on one M1 thread, a median
of 15 passes. `alignc check` on `main` alone took 7.6 s.

gpucc's [generated programs](https://github.com/kklemon/gpucc/blob/15c7fcf6ddff818b627531815f4acb3fce88c94c/docs/benchmarks.md#L50-L60) ran slower than
`gcc -O0` output in four of five published workloads. Its SQLite comparison
has two source files, which leaves most of the 32 GCC jobs idle. Treat its
ratios as author-reported compile throughput.

### Cases to keep as controls

- [PicoHTTPParser](#network-and-package-code) resumes near an incomplete
  terminator. Align already advances [request state](../../crates/align_runtime/src/lib.rs#L27089-L27103)
  incrementally. The [response parser](../../crates/align_runtime/src/lib.rs#L22611-L22643)
  validates completed lines and calls `http_parse_head` at the blank line.
  Only the final pass over one completed head remains a candidate.
- [libpopcnt](#arithmetic-kernels) is useful for target comparisons.
  Compiling `bitset.view(data, n).count()` on the M1 baseline already
  emits vector `llvm.ctpop` and NEON `cnt.16b`. Measure a specific
  length or CPU gap before adding dispatch.
- [itoa](https://github.com/dtolnay/itoa/blob/1.0.15/src/lib.rs#L159-L195)
  extracts four digits per division. Keep [Align's pairs](217-builder-decimal-pairs.md)
  as the default. A Rust 1.96.1 optimized prototype using two pair lookups
  per four digits improved large values but slowed small ones. Two runs
  on 8,192 deterministic unsigned values below 10,000 took 2.17–2.20 vs
  2.50–2.58 ns per value. Across the u64 range they took 10.25–10.47 vs
  9.22–9.36 ns. Use 20 alternating batches after two warmups, 20 passes
  per batch and a standard decimal output oracle. This isolates digit
  generation. Check mixed distributions and the complete builder before
  changing the default.
