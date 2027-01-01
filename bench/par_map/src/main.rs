//! par_map duel: Align `s.par_map(work).sum()` (persistent worker pool) vs Rust sequential and Rust
//! `rayon` (work-stealing pool). `bench/par_map/run.sh threshold` separately probes from
//! which size on the pool pays, with a balanced median ratio after warming the pool. The `chunks`
//! mode measures the explicit chunk-header producer allocation against the same cursor work
//! without allocating headers.

use rayon::prelude::*;
use std::time::Instant;

#[repr(C)]
#[derive(Clone, Copy)]
struct Slice {
    ptr: *const i64,
    len: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[cfg(feature = "probe")]
struct ChunkHeader {
    ptr: *const u8,
    len: i64,
}

#[cfg(feature = "probe")]
struct OwnedChunkHeaders(*mut u8);

#[cfg(feature = "probe")]
impl OwnedChunkHeaders {
    fn new(ptr: *const u8) -> Self {
        Self(ptr.cast_mut())
    }
}

#[cfg(feature = "probe")]
impl Drop for OwnedChunkHeaders {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { align_rt_free(self.0) };
        }
    }
}

extern "C" {
    /// `pub fn pmap_cheap(s: slice<i64>) -> i64` — cheap vectorizable body.
    #[cfg(feature = "probe")]
    fn pmap_cheap(s: Slice) -> i64;
    /// `pub fn smap_cheap(s: slice<i64>) -> i64` — sequential cheap body.
    #[cfg(feature = "probe")]
    fn smap_cheap(s: Slice) -> i64;
    /// `pub fn pmap(s: slice<i64>) -> i64` — `s.par_map(work).sum()`.
    fn pmap(s: Slice) -> i64;
    /// `pub fn smap(s: slice<i64>) -> i64` — sequential `s.map(work).sum()`.
    fn smap(s: Slice) -> i64;
    /// `pub fn pfilter(s: slice<i64>) -> i64` — a filter followed by a cheap map.
    fn pfilter(s: Slice) -> i64;
    /// Benchmark-only runtime switch, present in the opt-in `par-map-probe` runtime build.
    #[cfg(feature = "probe")]
    fn align_rt_test_par_map_force_caller(force: i32);
    /// Benchmark-only worker-count getter, present in the opt-in `par-map-probe` runtime build.
    #[cfg(feature = "probe")]
    fn align_rt_test_par_map_workers() -> i64;
    /// Releases the headers of `align_rt_chunks`.
    #[cfg(feature = "probe")]
    fn align_rt_free(ptr: *mut u8);
    /// Benchmark-only direct `chunks` producer. The returned header buffer is owned by the caller
    /// and is released through `align_rt_free`; the element pointers borrow the input slice.
    #[cfg(feature = "probe")]
    fn align_rt_chunks(src: *const u8, src_len: i64, n: i64, elem_size: i64) -> ChunkHeader;
    #[cfg(feature = "source-consumer")]
    fn base_materialize(s: Slice, width: i64) -> i64;
    #[cfg(feature = "source-consumer")]
    fn base_reduce(s: Slice, width: i64) -> i64;
    #[cfg(feature = "source-consumer")]
    fn cand_materialize(s: Slice, width: i64) -> i64;
    #[cfg(feature = "source-consumer")]
    fn cand_reduce(s: Slice, width: i64) -> i64;
    #[cfg(feature = "source-consumer-resource")]
    fn align_rt_requested_live_reset();
    #[cfg(feature = "source-consumer-resource")]
    fn align_rt_requested_live_bytes() -> i64;
    #[cfg(feature = "source-consumer-resource")]
    fn align_rt_requested_live_peak() -> i64;
    #[cfg(feature = "source-consumer-resource")]
    fn align_rt_alloc_count() -> i64;
    #[cfg(feature = "source-consumer-resource")]
    fn align_rt_free_count() -> i64;
}

#[cfg(feature = "source-consumer")]
type SourceConsumerKernel = unsafe extern "C" fn(Slice, i64) -> i64;

#[cfg(feature = "source-consumer")]
#[derive(Clone, Copy)]
struct SourceConsumerCase {
    name: &'static str,
    width: i64,
    baseline: SourceConsumerKernel,
    candidate: SourceConsumerKernel,
    primary: bool,
}

#[cfg(feature = "source-consumer")]
fn source_consumer_cases() -> [SourceConsumerCase; 8] {
    let materialize = |width| SourceConsumerCase {
        name: "materialize",
        width,
        baseline: base_materialize,
        candidate: cand_materialize,
        primary: false,
    };
    let reduce = |width| SourceConsumerCase {
        name: "reduce",
        width,
        baseline: base_reduce,
        candidate: cand_reduce,
        primary: width == 1,
    };
    [
        materialize(1),
        reduce(1),
        materialize(8),
        reduce(8),
        materialize(64),
        reduce(64),
        materialize(1024),
        reduce(1024),
    ]
}

#[cfg(feature = "source-consumer")]
fn run_source_consumer_timing() {
    const SOURCE_LEN: usize = 1_048_579;
    const SAMPLES: usize = 21;
    let data = gen(SOURCE_LEN);
    let source = Slice {
        ptr: data.as_ptr(),
        len: SOURCE_LEN as i64,
    };
    let mut failures = 0;
    println!(
        "O0 source-consumer timing: {SOURCE_LEN} i64 elements, {SAMPLES} paired AB/BA samples"
    );
    for case in source_consumer_cases() {
        let baseline_warm = unsafe { (case.baseline)(source, case.width) };
        let candidate_warm = unsafe { (case.candidate)(source, case.width) };
        assert_eq!(
            candidate_warm, baseline_warm,
            "{} width={} warm result",
            case.name, case.width
        );
        let mut ratios = Vec::with_capacity(SAMPLES);
        for sample in 0..SAMPLES {
            let mut elapsed = [0_u128; 2];
            let mut results = [0_i64; 2];
            for arm in if sample % 2 == 0 { [0, 1] } else { [1, 0] } {
                let started = Instant::now();
                results[arm] = std::hint::black_box(unsafe {
                    if arm == 0 {
                        (case.baseline)(source, case.width)
                    } else {
                        (case.candidate)(source, case.width)
                    }
                });
                elapsed[arm] = started.elapsed().as_nanos();
            }
            assert_eq!(
                results[0], results[1],
                "{} width={} sample={sample}",
                case.name, case.width
            );
            ratios.push(elapsed[1] as f64 / elapsed[0] as f64);
        }
        ratios.sort_by(f64::total_cmp);
        let p10 = percentile(&ratios, 0.1);
        let median = percentile(&ratios, 0.5);
        let p90 = percentile(&ratios, 0.9);
        let limit = if case.primary { 0.90 } else { 1.05 };
        let passed = median <= limit;
        println!(
            "  {:>11} width={:>4}: median={median:.4} p10={p10:.4} p90={p90:.4} limit={limit:.2} {} samples={ratios:?}",
            case.name,
            case.width,
            if passed { "PASS" } else { "FAIL" },
        );
        if !passed {
            failures += 1;
        }
    }
    if failures != 0 {
        eprintln!("O0 TIMING GATE: FAIL ({failures} row(s))");
        std::process::exit(1);
    }
    println!("O0 TIMING GATE: PASS");
}

#[cfg(feature = "source-consumer-resource")]
#[derive(Debug)]
struct SourceConsumerResource {
    result: i64,
    allocations: i64,
    frees: i64,
    live: i64,
    peak: i64,
}

#[cfg(feature = "source-consumer-resource")]
fn source_consumer_resource(
    kernel: SourceConsumerKernel,
    source: Slice,
    width: i64,
) -> SourceConsumerResource {
    unsafe { align_rt_requested_live_reset() };
    let before_alloc = unsafe { align_rt_alloc_count() };
    let before_free = unsafe { align_rt_free_count() };
    let result = unsafe { kernel(source, width) };
    SourceConsumerResource {
        result,
        allocations: unsafe { align_rt_alloc_count() } - before_alloc,
        frees: unsafe { align_rt_free_count() } - before_free,
        live: unsafe { align_rt_requested_live_bytes() },
        peak: unsafe { align_rt_requested_live_peak() },
    }
}

#[cfg(feature = "source-consumer-resource")]
fn run_source_consumer_resource() {
    const SOURCE_LEN: usize = 1_048_579;
    let data = gen(SOURCE_LEN);
    let source = Slice {
        ptr: data.as_ptr(),
        len: SOURCE_LEN as i64,
    };
    println!("O0 source-consumer resources: {SOURCE_LEN} i64 elements");
    for case in source_consumer_cases() {
        let baseline_warm = unsafe { (case.baseline)(source, case.width) };
        let candidate_warm = unsafe { (case.candidate)(source, case.width) };
        assert_eq!(
            candidate_warm, baseline_warm,
            "{} width={} warm result",
            case.name, case.width
        );
        let baseline = source_consumer_resource(case.baseline, source, case.width);
        let candidate = source_consumer_resource(case.candidate, source, case.width);
        let chunks = SOURCE_LEN.div_ceil(case.width as usize) as i64;
        let expected_peak_reduction = 16_i64 * chunks;
        let passed = baseline.result == candidate.result
            && baseline.allocations == baseline.frees
            && candidate.allocations == candidate.frees
            && baseline.live == 0
            && candidate.live == 0
            && baseline.allocations == candidate.allocations + 1
            && baseline.frees == candidate.frees + 1
            && baseline.peak == candidate.peak + expected_peak_reduction;
        println!(
            "  {:>11} width={:>4}: base={baseline:?} cand={candidate:?} peak_saved={expected_peak_reduction} {}",
            case.name,
            case.width,
            if passed { "PASS" } else { "FAIL" },
        );
        if !passed {
            eprintln!("O0 RESOURCE GATE: FAIL");
            std::process::exit(1);
        }
    }
    println!("O0 RESOURCE GATE: PASS");
}

/// Must match the Align kernel's `work` (wrapping arithmetic = Align's defined i64 overflow).
#[inline]
fn work(x: i64) -> i64 {
    let mut a = x;
    a = a.wrapping_mul(2654435761).wrapping_add(12345);
    a = a.wrapping_mul(a).wrapping_add(7);
    a = a.wrapping_mul(40503).wrapping_sub(99);
    a
}

fn rust_seq(s: &[i64]) -> i64 {
    s.iter().map(|&x| work(x)).fold(0i64, i64::wrapping_add)
}

fn rust_rayon(s: &[i64]) -> i64 {
    s.par_iter()
        .map(|&x| work(x))
        .reduce(|| 0i64, i64::wrapping_add)
}

fn rust_filter_seq(s: &[i64]) -> i64 {
    let output: Vec<i64> = s
        .iter()
        .filter(|&&x| x % 2 == 0)
        .map(|&x| x.wrapping_mul(3).wrapping_add(1))
        .collect();
    output.iter().copied().fold(0i64, i64::wrapping_add)
}

fn gen(n: usize) -> Vec<i64> {
    let mut v = vec![0i64; n];
    let mut s: u64 = 0x9E3779B97F4A7C15;
    for d in v.iter_mut() {
        s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        *d = (s >> 33) as i64;
    }
    v
}

#[cfg(feature = "probe")]
type Kernel = unsafe extern "C" fn(Slice) -> i64;

#[cfg(feature = "probe")]
#[derive(Clone, Copy)]
struct ThresholdCase {
    name: &'static str,
    par: Kernel,
    seq: Kernel,
}

#[cfg(feature = "probe")]
#[inline(never)]
fn checked_chunk_header_span(ptr: *const u8, count: usize) -> usize {
    let bytes = count
        .checked_mul(std::mem::size_of::<ChunkHeader>())
        .expect("chunk header byte size must fit usize");
    let address = std::hint::black_box(ptr as usize);
    assert_eq!(
        address % std::mem::align_of::<ChunkHeader>(),
        0,
        "chunk header buffer is not aligned"
    );
    let _end = address
        .checked_add(bytes)
        .expect("chunk header end address must fit usize");
    bytes
}

#[cfg(feature = "probe")]
unsafe fn chunk_header_slice<'a>(headers: ChunkHeader, count: usize) -> &'a [ChunkHeader] {
    assert!(!headers.ptr.is_null(), "chunks header buffer is null");
    checked_chunk_header_span(headers.ptr, count);
    unsafe { std::slice::from_raw_parts(headers.ptr.cast::<ChunkHeader>(), count) }
}

#[cfg(feature = "probe")]
#[inline(never)]
fn checked_chunk_entry_checksum(
    data: &[i64],
    ptr: *const u8,
    len: i64,
    start: usize,
    expected_len: usize,
) -> u64 {
    let byte_offset = std::hint::black_box(ptr as usize)
        .checked_sub(std::hint::black_box(data.as_ptr() as usize))
        .expect("chunk pointer precedes the source");
    assert_eq!(
        byte_offset % std::mem::size_of::<i64>(),
        0,
        "chunk pointer is not element-aligned"
    );
    let offset = byte_offset / std::mem::size_of::<i64>();
    assert!(offset < data.len(), "chunk pointer is outside the source");
    assert_eq!(offset, start, "chunk pointer is out of source order");
    let len =
        usize::try_from(std::hint::black_box(len)).expect("chunk length must be non-negative");
    assert!(len <= data.len(), "chunk length is outside the source");
    assert_eq!(
        len, expected_len,
        "chunk length does not match the source layout"
    );
    (offset as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(len as u64)
}

#[cfg(feature = "probe")]
fn chunk_cursor_checksum(data: &[i64], chunk: usize) -> u64 {
    assert!(chunk > 0);
    let header_count = data.len().div_ceil(chunk);
    checked_chunk_header_span(data.as_ptr().cast(), header_count);
    let mut start = 0usize;
    let mut checksum = 0u64;
    while start < data.len() {
        let len = chunk.min(data.len() - start);
        let ptr = unsafe { data.as_ptr().add(start).cast() };
        checksum = checksum.wrapping_add(checked_chunk_entry_checksum(
            data, ptr, len as i64, start, len,
        ));
        start += len;
    }
    std::hint::black_box(checksum)
}

#[cfg(feature = "probe")]
fn materialized_chunk_checksum(data: &[i64], chunk: usize) -> u64 {
    assert!(chunk > 0);
    let headers = unsafe {
        align_rt_chunks(
            data.as_ptr().cast(),
            data.len() as i64,
            chunk as i64,
            std::mem::size_of::<i64>() as i64,
        )
    };
    let _owned_headers = OwnedChunkHeaders::new(headers.ptr);
    assert!(
        !headers.ptr.is_null(),
        "chunks producer returned no header buffer"
    );
    let expected_count = data.len().div_ceil(chunk);
    let expected_count = i64::try_from(expected_count).expect("chunks count must fit the ABI");
    assert!(
        headers.len >= 0 && headers.len <= expected_count,
        "chunks producer returned an out-of-range header count"
    );
    assert_eq!(
        headers.len, expected_count,
        "chunks producer returned an unexpected header count"
    );
    let count = usize::try_from(headers.len).expect("chunks producer returned a valid count");
    let entries = unsafe { chunk_header_slice(headers, count) };
    let mut checksum = 0u64;
    for (index, entry) in entries.iter().enumerate() {
        let start = index
            .checked_mul(chunk)
            .expect("chunk start offset must fit usize");
        let expected_len = chunk.min(data.len() - start);
        checksum = checksum.wrapping_add(checked_chunk_entry_checksum(
            data,
            entry.ptr,
            entry.len,
            start,
            expected_len,
        ));
    }
    std::hint::black_box(checksum)
}

#[cfg(feature = "probe")]
fn validate_materialized_chunks(data: &[i64], chunk: usize) {
    let headers = unsafe {
        align_rt_chunks(
            data.as_ptr().cast(),
            data.len() as i64,
            chunk as i64,
            std::mem::size_of::<i64>() as i64,
        )
    };
    let _owned_headers = OwnedChunkHeaders::new(headers.ptr);
    assert!(
        !headers.ptr.is_null(),
        "chunks producer returned no header buffer"
    );
    let expected_count = data.len().div_ceil(chunk);
    let expected_count = i64::try_from(expected_count).expect("chunks count must fit the ABI");
    assert!(
        headers.len >= 0 && headers.len <= expected_count,
        "chunks producer returned an out-of-range header count"
    );
    assert_eq!(
        headers.len, expected_count,
        "chunks producer returned an unexpected header count"
    );
    let count = usize::try_from(headers.len).expect("chunks producer returned a valid count");
    let entries = unsafe { chunk_header_slice(headers, count) };
    for (index, entry) in entries.iter().enumerate() {
        let start = index
            .checked_mul(chunk)
            .expect("chunk start offset must fit usize");
        let expected_len = chunk.min(data.len() - start);
        checked_chunk_entry_checksum(data, entry.ptr, entry.len, start, expected_len);
    }
}

#[cfg(feature = "probe")]
fn elapsed_chunk_materialize_ms(data: &[i64], chunk: usize, reps: usize) -> (f64, u64) {
    let started = Instant::now();
    let mut checksum = 0u64;
    for _ in 0..reps {
        checksum = checksum.wrapping_add(materialized_chunk_checksum(data, chunk));
    }
    (started.elapsed().as_secs_f64() * 1e3, checksum)
}

#[cfg(feature = "probe")]
fn elapsed_chunk_cursor_ms(data: &[i64], chunk: usize, reps: usize) -> (f64, u64) {
    let started = Instant::now();
    let mut checksum = 0u64;
    for _ in 0..reps {
        checksum = checksum.wrapping_add(chunk_cursor_checksum(data, chunk));
    }
    (started.elapsed().as_secs_f64() * 1e3, checksum)
}

#[cfg(feature = "probe")]
fn run_chunks() {
    const ROUNDS: usize = 15;
    const SOURCE_LEN: usize = 1_000_000;
    const TARGET_HEADERS: usize = 1_000_000;
    let data = gen(SOURCE_LEN);
    let runtime_workers = usize::try_from(unsafe { align_rt_test_par_map_workers() })
        .expect("runtime par_map worker count must be positive");
    let warm = materialized_chunk_checksum(&data, 1024);
    std::hint::black_box(warm);

    println!(
        "par_map chunks header probe ({ROUNDS} balanced samples, {runtime_workers} workers; source {SOURCE_LEN} i64 elements)"
    );
    println!(
        "Materialized = align_rt_chunks malloc/fill/free; cursor = same chunk pointer/length work without a header allocation."
    );
    println!(
        "{:>10}  {:>10}  {:>10}  {:>19}  {:>17}  {:>17}",
        "chunk", "headers", "reps", "materialize ms", "cursor ms", "materialize/cursor"
    );
    for &chunk in &[1usize, 2, 8, 64, 256, 1024] {
        let headers = SOURCE_LEN.div_ceil(chunk);
        let reps = (TARGET_HEADERS / headers).max(1);
        // Validate a fresh producer result before timing. Both timed arms use the same helper, so
        // their validation and checksum work remains symmetric.
        validate_materialized_chunks(&data, chunk);
        let expected = chunk_cursor_checksum(&data, chunk);
        assert_eq!(materialized_chunk_checksum(&data, chunk), expected);

        let mut materialized = Vec::with_capacity(ROUNDS);
        let mut cursor = Vec::with_capacity(ROUNDS);
        for round in 0..ROUNDS {
            let order = if round % 2 == 0 { [0, 1] } else { [1, 0] };
            let mut elapsed = [0.0; 2];
            let mut checksums = [0u64; 2];
            for arm in order {
                (elapsed[arm], checksums[arm]) = match arm {
                    0 => elapsed_chunk_materialize_ms(&data, chunk, reps),
                    1 => elapsed_chunk_cursor_ms(&data, chunk, reps),
                    _ => unreachable!(),
                };
            }
            let expected_total = expected.wrapping_mul(reps as u64);
            assert_eq!(
                checksums, [expected_total; 2],
                "chunk checksum changed for chunk={chunk}"
            );
            materialized.push(elapsed[0]);
            cursor.push(elapsed[1]);
        }
        let materialized_ms = median(materialized);
        let cursor_ms = median(cursor);
        println!(
            "{chunk:>10}  {headers:>10}  {reps:>10}  {materialized_ms:>19.3}  {cursor_ms:>17.3}  {:>17.3}x",
            materialized_ms / cursor_ms,
        );
    }
}

#[cfg(feature = "probe")]
fn call(kernel: Kernel, slice: Slice) -> i64 {
    // The benchmark exports are checked Align functions with the same C ABI; the harness owns the
    // backing Vec for the full duration of every call.
    unsafe { kernel(slice) }
}

#[cfg(feature = "probe")]
fn elapsed_ms(kernel: Kernel, slice: Slice, reps: usize) -> f64 {
    let start = Instant::now();
    for _ in 0..reps {
        std::hint::black_box(call(kernel, slice));
    }
    start.elapsed().as_secs_f64() * 1e3
}

#[cfg(feature = "probe")]
fn elapsed_caller_ms(kernel: Kernel, slice: Slice, reps: usize) -> f64 {
    unsafe { align_rt_test_par_map_force_caller(1) };
    let elapsed = elapsed_ms(kernel, slice, reps);
    unsafe { align_rt_test_par_map_force_caller(0) };
    elapsed
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    let index = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[index]
}

fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    percentile(&samples, 0.5)
}

fn run_standard() {
    let rounds = 50;
    let profile = std::env::var_os("ALIGN_BENCH_PROFILE").is_some();
    println!("par_map(work).sum() — Align (pool) vs Rust sequential / rayon");
    println!(
        "{:>9}  {:>10}  {:>10}  {:>10}  {:>9}  {:>9}",
        "n", "align ms", "seq ms", "rayon ms", "vs seq", "vs rayon"
    );
    for &n in &[1_000usize, 10_000, 100_000, 1_000_000] {
        let data = gen(n);
        let sl = Slice {
            ptr: data.as_ptr(),
            len: n as i64,
        };

        // Correctness: Align (pool, parallel) must equal the sequential fold (no races / lost work).
        let a0 = unsafe {
            pmap(Slice {
                ptr: sl.ptr,
                len: sl.len,
            })
        };
        assert_eq!(a0, rust_seq(&data), "align vs sequential");
        assert_eq!(a0, rust_rayon(&data), "align vs rayon");
        assert_eq!(
            unsafe {
                smap(Slice {
                    ptr: sl.ptr,
                    len: sl.len,
                })
            },
            a0,
            "align sequential vs par_map"
        );

        let mut align_samples = Vec::with_capacity(rounds);
        let mut seq_samples = Vec::with_capacity(rounds);
        let mut rayon_samples = Vec::with_capacity(rounds);
        let mut align_seq_samples = Vec::with_capacity(rounds);
        for round in 0..rounds {
            let align = || {
                let t = Instant::now();
                std::hint::black_box(unsafe {
                    pmap(Slice {
                        ptr: sl.ptr,
                        len: sl.len,
                    })
                });
                t.elapsed().as_secs_f64() * 1e3
            };
            let seq = || {
                let t = Instant::now();
                std::hint::black_box(rust_seq(&data));
                t.elapsed().as_secs_f64() * 1e3
            };
            let rayon = || {
                let t = Instant::now();
                std::hint::black_box(rust_rayon(&data));
                t.elapsed().as_secs_f64() * 1e3
            };
            let align_seq = || {
                let t = Instant::now();
                std::hint::black_box(unsafe {
                    smap(Slice {
                        ptr: sl.ptr,
                        len: sl.len,
                    })
                });
                t.elapsed().as_secs_f64() * 1e3
            };
            if round % 2 == 0 {
                align_samples.push(align());
                seq_samples.push(seq());
                rayon_samples.push(rayon());
                if profile {
                    align_seq_samples.push(align_seq());
                }
            } else {
                rayon_samples.push(rayon());
                seq_samples.push(seq());
                align_samples.push(align());
                if profile {
                    align_seq_samples.push(align_seq());
                }
            }
        }
        let am = median(align_samples);
        let sm = median(seq_samples);
        let rm = median(rayon_samples);
        println!(
            "{:>9}  {:>10.3}  {:>10.3}  {:>10.3}  {:>8.2}x  {:>8.2}x",
            n,
            am,
            sm,
            rm,
            sm / am,
            rm / am
        );
        if profile {
            let align_seq = median(align_seq_samples);
            println!(
                "profile n={n}: align-seq {:8.3} ms; pmap is {:5.2}x align-seq",
                align_seq,
                am / align_seq
            );
        }
    }
}

#[cfg(feature = "probe")]
fn run_threshold() {
    let runtime_workers = usize::try_from(unsafe { align_rt_test_par_map_workers() })
        .expect("runtime par_map worker count must be positive");
    if runtime_workers <= 1 {
        println!("par_map threshold probe skipped: runtime reports {runtime_workers} worker; the pool path is intentionally disabled on a one-worker host");
        return;
    }
    const ROUNDS: usize = 31;
    let counts = [250usize, 1_000, 4_000, 16_000, 64_000, 250_000, 1_000_000];
    let cases = [
        ThresholdCase {
            name: "cheap",
            par: pmap_cheap,
            seq: smap_cheap,
        },
        ThresholdCase {
            name: "heavy",
            par: pmap,
            seq: smap,
        },
    ];

    // Start the persistent pool once, so the table measures the steady state. Cold-start behavior is
    // pinned separately by the runtime integration test.
    let warm = gen(4_000_000);
    let warm_slice = Slice {
        ptr: warm.as_ptr(),
        len: warm.len() as i64,
    };
    std::hint::black_box(call(pmap, warm_slice));

    println!("par_map threshold probe (warm pool, {ROUNDS} balanced ratio samples, {runtime_workers} workers)");
    println!(
        "{:>9}  {:>8}  {:>18}  {:>18}  {:>18}",
        "n", "case", "median pool/seq", "median pool/caller", "pool/seq p10..p90"
    );
    for &n in &counts {
        let data = gen(n);
        let slice = Slice {
            ptr: data.as_ptr(),
            len: n as i64,
        };
        // Batch small maps so each timing contains roughly one million body elements. Repeating
        // the same call preserves the per-call scheduler cost while making the clock resolution
        // and transient worker wakeups a small part of each sample.
        let reps = (1_048_576usize / n).max(1);
        for case in cases {
            let expected = call(case.seq, slice);
            assert_eq!(call(case.par, slice), expected, "{} n={n}", case.name);
            // Cycle through all six permutations so pool, caller, and sequential each occupy every
            // timing slot. The median of ratios keeps correlated frequency drift in the pair.
            let mut pool_seq_ratios = Vec::with_capacity(ROUNDS);
            let mut pool_caller_ratios = Vec::with_capacity(ROUNDS);
            for round in 0..ROUNDS {
                let order = match round % 6 {
                    0 => [0, 1, 2],
                    1 => [2, 1, 0],
                    2 => [1, 0, 2],
                    3 => [2, 0, 1],
                    4 => [1, 2, 0],
                    _ => [0, 2, 1],
                };
                let mut elapsed = [0.0; 3];
                for arm in order {
                    elapsed[arm] = match arm {
                        0 => elapsed_ms(case.par, slice, reps),
                        1 => elapsed_caller_ms(case.par, slice, reps),
                        _ => elapsed_ms(case.seq, slice, reps),
                    };
                }
                let [pool_ms, caller_ms, seq_ms] = elapsed;
                pool_seq_ratios.push(pool_ms / seq_ms);
                pool_caller_ratios.push(pool_ms / caller_ms);
            }
            pool_seq_ratios.sort_by(f64::total_cmp);
            pool_caller_ratios.sort_by(f64::total_cmp);
            let pool_seq_median = percentile(&pool_seq_ratios, 0.5);
            let pool_caller_median = percentile(&pool_caller_ratios, 0.5);
            let p10 = percentile(&pool_seq_ratios, 0.1);
            let p90 = percentile(&pool_seq_ratios, 0.9);
            println!(
                "{n:>9}  {:>8}  {pool_seq_median:>18.3}  {pool_caller_median:>18.3}  {p10:.3}..{p90:.3}",
                case.name,
            );
        }
    }
}

fn run_filter() {
    const ROUNDS: usize = 15;
    println!(
        "par_map filter (kept in order, vs Rust materializing sequential control)"
    );
    println!(
        "{:>9}  {:>12}  {:>12}  {:>10}",
        "n", "parallel ms", "rust seq ms", "vs Rust"
    );
    for &n in &[1_000usize, 4_000, 16_000, 65_536, 131_072, 1_000_000] {
        let data = gen(n);
        let slice = Slice {
            ptr: data.as_ptr(),
            len: n as i64,
        };
        let expected = rust_filter_seq(&data);
        assert_eq!(
            unsafe { pfilter(slice) },
            expected,
            "parallel filter result"
        );

        let mut parallel_samples = Vec::with_capacity(ROUNDS);
        let mut rust_seq_samples = Vec::with_capacity(ROUNDS);
        for round in 0..ROUNDS {
            let mut elapsed = [0.0; 2];
            let order = match round % 2 {
                0 => [0, 1],
                _ => [1, 0],
            };
            for arm in order {
                let started = Instant::now();
                match arm {
                    0 => std::hint::black_box(unsafe { pfilter(slice) }),
                    1 => std::hint::black_box(rust_filter_seq(&data)),
                    _ => unreachable!(),
                };
                elapsed[arm] = started.elapsed().as_secs_f64() * 1e3;
            }
            parallel_samples.push(elapsed[0]);
            rust_seq_samples.push(elapsed[1]);
        }
        let parallel_ms = median(parallel_samples);
        let rust_seq_ms = median(rust_seq_samples);
        println!(
            "{n:>9}  {parallel_ms:>12.3}  {rust_seq_ms:>12.3}  {:>9.2}x",
            rust_seq_ms / parallel_ms,
        );
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("source-consumer") {
        #[cfg(feature = "source-consumer")]
        {
            match std::env::args().nth(2).as_deref() {
                Some("timing") => run_source_consumer_timing(),
                Some("resource") => {
                    #[cfg(feature = "source-consumer-resource")]
                    run_source_consumer_resource();
                    #[cfg(not(feature = "source-consumer-resource"))]
                    {
                        eprintln!("source-consumer resource mode requires the source-consumer-resource feature");
                        std::process::exit(2);
                    }
                }
                _ => {
                    eprintln!("source-consumer requires `timing` or `resource`");
                    std::process::exit(2);
                }
            }
            return;
        }
        #[cfg(not(feature = "source-consumer"))]
        {
            eprintln!("source-consumer mode requires the source-consumer feature");
            std::process::exit(2);
        }
    }
    if std::env::args().nth(1).as_deref() == Some("threshold") {
        #[cfg(feature = "probe")]
        {
            run_threshold();
            return;
        }
        #[cfg(not(feature = "probe"))]
        {
            eprintln!("threshold mode requires the probe feature");
            std::process::exit(2);
        }
    }
    if std::env::args().nth(1).as_deref() == Some("filter") {
        run_filter();
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("chunks") {
        #[cfg(feature = "probe")]
        {
            run_chunks();
            return;
        }
        #[cfg(not(feature = "probe"))]
        {
            eprintln!("chunks mode requires the probe feature");
            std::process::exit(2);
        }
    }
    run_standard();
}
