# `json_decode` — JSON decode-throughput comparison (Align vs `serde_json`)

The decoder reads the rows in one pass since [plan 412](../../docs/impl/412-json-rows-in-one-pass.md).
The sections on the index and on speculation below describe earlier versions.

Tracks the indexed JSON decoder and retains the historical recursive-descent baseline.
Measures Align's `json.decode` against idiomatic Rust `serde_json` on a runtime-generated
array of 4-field records, both folding `where(.active).pay.sum()` so the time is parser-dominated.

Two shapes (each with a matching serde baseline):

- **full** — decode all 4 fields into `array<Full>` (a full parse). serde → `Vec<Full4>`.
- **proj** — decode only `active`+`pay` into `array<Proj>`; the decoder skips the undeclared
  `score`/`extra` (the projection rail — declare only what you read). serde → `Vec<Proj2>`
  (serde ignores unknown fields by default, the same projection).

```sh
ALIGN_BENCH_WORK_DIR=/absolute/empty/outside/repo bench/json_decode/run.sh prepare native
ALIGN_BENCH_WORK_DIR=/absolute/prepared/outside/repo \
  ALIGN_BENCH_ARTIFACT_MANIFEST_SHA256=$PREPARE_TIME_DIGEST bench/json_decode/run.sh native
```

`ALIGN_BENCH_WORK_DIR` is required and must be an absolute directory outside the repository.
`prepare native` requires it to be empty, builds the compiler, runtime, kernel, and detached harness
once with locked offline Cargo, reduces the result to the executable artifacts, and writes a
canonical content/mode manifest below `prepared/`. `native` requires exactly that sealed directory,
the lowercase SHA-256 printed by `prepare native` in
`ALIGN_BENCH_ARTIFACT_MANIFEST_SHA256`, verifies that exact manifest, and directly executes the
harness without Cargo or compiler work. The trusted caller retains the printed digest across the
phase boundary; it must not rederive it from the later path. The prepared directory is retained for
evidence-controller warm-ups and samples.

Each reported duration is the checked integer median of the existing 40 inner timings, quantized
once to integer microseconds with half-microseconds rounded upward and rendered as an exact
three-decimal millisecond token. A single low outlier therefore cannot become the result.

Same plumbing as `bench/json_soa/`: the kernel is built with `alignc emit-obj` and the runtime is
linked as a **cdylib** (dynamic, over the C-ABI). Standalone cargo project (own `[workspace]`).

## Baseline (2026-06-29, native, recursive-descent parser — the "before")

```
  records  json KB |    A-full   rs-full     full× |    A-proj   rs-proj     proj×
    10000      498 |    0.718    0.739     1.03x |    0.637    0.696     1.09x
   100000     5083 |    7.519    7.701     1.02x |    6.584    7.271     1.10x
  1000000    51814 |   90.405   92.940     1.03x |   68.015   73.967     1.09x
```

The historical recursive-descent decoder was **parse-bound** and roughly tied `serde_json` (full ≈1.03×;
proj ≈1.09×, a slight edge from skipping the two unused fields).

## After Mison speculation (2026-06-29, native, 1M rows)

```
  records  json KB |    A-full   rs-full     full× |    A-proj   rs-proj     proj×
    10000      498 |    0.891    0.802     0.90x |    0.538    0.703     1.31x
   100000     5083 |    7.040    7.717     1.10x |    4.415    7.280     1.65x
  1000000    51814 |   97.160   92.301     0.95x |   63.759   73.907     1.16x
```

The speculative decoder (lean `{ } [ ] :` decode-index + a Mison pattern: learn each declared field's
colon ordinal from the first record, then per record jump to it and verify the key — no `find_field`
— falling back on a structure miss) **improved the measured projection ratio: `proj×` ≈1.09× → 1.16–1.65×**, while
full-decode stays at parity (≈0.9–1.1×). It does *not* reach the `work/` probe's **~3.4–4.1×** (SIMD
index + projecting two-stage, soa columns) — an autopsy pinned the remaining cost to the **walk**
(index build + per-token `src[idx[k]]` gather + `rec_cols` + key scan-back + per-value parse), which
the general decoder pays and the probe's inlined positional sum did not. The lean index was the
investigation's first change (index build 47→18 ms vs the quote-heavy structural index). Run this before/after
parser changes and inspect the component timings when a result needs explanation (see
`bench/README.md` methodology).

## Historical profile finding (2026-06-29, native, 1M rows)

These measurements predate the sealed evidence interface and used diagnostic decode-only entry
points that return the row count after `json.decode`. The current prepare/direct-native workflow
deliberately strips `ALIGN_BENCH_PROFILE` and emits only its fixed evidence rows; it has no profiling
switch. Reintroducing diagnostic output requires a separate non-evidence interface. Measured:

```
full decode-only   91.376 ms; aggregate delta    0.684 ms
proj decode-only   60.780 ms; aggregate delta   -0.108 ms
```

The aggregate is below the noise floor at this scale; this benchmark is a parser/decoder benchmark.
The next parser work should target the stage-2 walk and value parsing, not the folded aggregate.
