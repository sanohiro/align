# `par_map` — data-parallel map/filter (Align pool vs Rust sequential / rayon)

Measures `s.par_map(work).sum()` against Rust sequential and `rayon` (work-stealing pool), varying N;
the `filter` mode measures arrays behind a `where` separately. The Align runtime uses
a persistent worker pool and one generated typed kernel per claimed range.

```sh
bench/par_map/run.sh [baseline|v3|native|threshold|filter|chunks|source-consumer]
bench/par_map/run.sh filter                  # arrays behind a `where`
bench/par_map/run.sh threshold              # from which size on other threads pay
bench/par_map/run.sh chunks                 # runtime chunk-header allocation probe
bench/par_map/run.sh source-consumer        # O0 materialized-versus-virtual chunks gate
```

The runtime is linked as a cdylib and the harness supplies runtime-generated input. The Align and
Rust controls therefore execute the same data and the same wrapping-int body.

## Current result

Native Apple M1, 2027-01-01, after [plan 486](../../docs/impl/486-par-map-by-its-time.md):

```
        n    align ms      seq ms    rayon ms     vs seq   vs rayon
     1000       0.001       0.001       0.031      0.91x     34.21x
    10000       0.008       0.007       0.042      0.88x      5.12x
   100000       0.057       0.072       0.092      1.27x      1.62x
  1000000       0.185       0.652       0.225      3.52x      1.22x
```

## Threshold probe

`run.sh threshold` warms the process-lifetime pool, repeats each size to cover roughly one million
body elements per timing, alternates pool/caller-only/sequential order, and reports the median of 31
paired `pool/seq` and `pool/caller` ratios plus the `pool/seq` p10..p90 spread. The caller-only control
uses the same fused-reduction `par_map(...).sum()` kernel with the scheduler disabled by the benchmark-only
`par-map-probe` runtime feature; standard headline runs use the default runtime without probe
instrumentation. It probes a cheap vectorizable body and the heavier headline body. On a one-worker host
it reports that the probe is skipped because the runtime intentionally stays caller-only. Cold-start
behavior remains pinned by `crates/align_runtime/tests/par_map_cold_start.rs`.

Native Apple M1, 2027-01-01:

```
        n      case     median pool/seq  median pool/caller   pool/seq p10..p90
      250     cheap               1.032               1.001  0.974..1.033
      250     heavy               1.009               1.000  0.987..1.024
     1000     cheap               1.017               1.004  1.008..1.020
     1000     heavy               1.006               0.999  0.978..1.018
     4000     cheap               1.016               1.001  1.009..1.027
     4000     heavy               1.001               1.000  0.988..1.017
    16000     cheap               1.035               1.027  1.014..1.046
    16000     heavy               1.011               1.006  0.995..1.033
    64000     cheap               1.014               1.013  0.987..1.024
    64000     heavy               1.003               1.002  0.986..1.020
   250000     cheap               0.777               0.765  0.560..0.901
   250000     heavy               0.459               0.455  0.410..0.482
  1000000     cheap               0.413               0.407  0.375..0.446
  1000000     heavy               0.265               0.260  0.244..0.302
```

## Chunk header allocation probe

`run.sh chunks` is a runtime-only measure-first probe for the explicit producer allocation retained
by `chunks`. It creates one million `i64` source elements, asks `align_rt_chunks` to allocate/fill/
free the `{ptr,len}` header array, and compares it with an allocation-free control that performs
the same chunk pointer/length cursor work. Both paths produce and validate the same checksum. The
control does not model a shipped no-header parallel implementation; it isolates the producer's
allocation and header-write cost before any production lowering change is considered.
Both timed arms use the same non-inlined pointer/alignment/order/length checksum helper, so ABI
validation does not become a one-sided timing cost. A pre-timing pass checks a fresh materialized
header buffer; both arms also perform the same checked header-span arithmetic (the cursor uses a
virtual span). The probe uses an RAII cleanup guard for the runtime-owned buffer so a failed ABI
assertion cannot leak it.

Representative Linux x86_64 run on 2026-07-27 (32 runtime workers, 15 alternating samples, second
of two invocations with symmetric validation in both timed arms):

```
 chunk   headers   materialize ms   cursor ms   materialize/cursor
      1   1000000            2.781       2.167               1.283x
      2    500000            2.766       2.214               1.249x
      8    125000            2.742       2.125               1.290x
     64     15625            2.691       2.081               1.293x
    256      3907            2.692       2.054               1.311x
   1024       977            2.716       2.071               1.311x
```

The producer was consistently slower in the symmetric probe: the two final invocations ranged from
1.249x to 1.336x of the cursor control. This earns an end-to-end no-header chunk-range design
measurement, but not a production allocation-removal change by itself: chunk-body cost, scheduler
cost, consumer layout, and the ownership contract still need to be measured together.

## Virtual chunks source-consumer gate

`run.sh source-consumer` is the O0 adopt-or-revert gate for direct, stage-free
`chunks(width).par_map(...)` consumers. It verifies the checksums of both materialization and direct
integer reduction over 1,048,579 `i64` elements at widths 1, 8, 64, and 1,024. The script validates
the preserved C0 compiler/runtime hashes, compiles equal-length baseline and candidate export names,
co-links both objects with the ordinary production runtime, warms each arm, and records 21 paired
AB/BA timing samples without deleting outliers. Only after timing completes does the script build
the `alloc-count` runtime and link a separate resource binary for one serialized call per arm. Thus
neither the counter atomics nor the requested-live mutex can bias the baseline's deliberately
retained allocation. The exact thresholds and baseline identities are owned by
`docs/impl/32-post-xml-consolidation-plan.md` §11.4.

The adopted 2026-09-07 Linux x86-64 run passed every gate. Width-1 median
candidate/baseline ratios were 0.3527 for materialization and 0.3081 for the
primary reduction. The remaining medians ranged from 0.7695 to 0.9852, within
the 1.05 guards. Every resource row removed exactly one allocation and one
free, stayed balanced at zero requested-live bytes, and saved the exact
16-byte header array. The candidate object grew from 3,176 to 3,624 bytes.

## Arrays behind a `where`

The `filter` mode uses a 50% even predicate and the cheap `i64` body. It compares the generated
kernel, which keeps the survivors of its range together, with a Rust control that materializes the same
`i64` result array before summing. Each row is the median of 15 alternating paired samples on a native
Apple M1 (2027-01-01); the ratio is Rust time divided by Align time.

```
        n   parallel ms   rust seq ms     vs Rust
     1000         0.001         0.003       2.29x
     4000         0.013         0.011       0.88x
    16000         0.072         0.069       0.97x
    65536         0.146         0.312       2.14x
   131072         0.185         0.552       2.99x
  1000000         0.895         3.580       4.00x
```
