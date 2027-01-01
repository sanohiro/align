//! doc-13 §8.4 and plan 492 — local constant-array pooling: what it gains at each length.
//!
//! `#[ignore]` (run with `cargo test -p align_driver --test const_pool_probe -- --ignored
//! --nocapture`). Pooling an all-constant local array literal
//! into per-unit rodata (one memcpy — which LLVM elides to a direct rodata read for a non-mutated
//! binding) must beat the baseline that rebuilds the table with `n` element stores on every call.
//!
//! Method. For each element count `N`, ONE Align program is compiled twice by the current alignc,
//! differing ONLY in the `ALIGN_CONST_POOL` toggle: ON (default) pools; OFF rebuilds the table with
//! `n` stores. The program calls a function `hot(seed)` holding the local table and reading it
//! through a runtime index inside a reps loop, so LLVM keeps the per-call table initialization in the
//! loop body (the unpooled stores stay under the loop backedge), and the comparison isolates the
//! per-call init cost — pooled reads rodata, unpooled rebuilds `xs`. There are two kinds of calls. In
//! a *chain* the index is made from the sum of all calls before, so only the time from index to value
//! counts, and the processor does the stores beside it for nothing. *Independent* calls take their
//! index from the round, as most code does, and the stores are work which has to be done. A chain
//! alone once led to a cutoff of 32 elements, which independent calls do not support. Each kernel times an
//! internal reps loop with `time.instant()` and prints the best (min) nanoseconds; the harness runs
//! the two executables interleaved and takes the min, balanced.
//!
//! Asserted: >=15% (>=1.15x) at 4,096 elements. The rest is reported: every length is pooled, so a
//! length at which independent calls lose more than 3% on some processor is a reason to look again.
//! The toggle is read at sema; the object-cache key fingerprints
//! the lowered MIR and `CacheContext::from_env` force-disables the cache when it is set.

mod common;
use common::*;
use std::time::Duration;

const TRIALS: u32 = 9; // internal min-of-N trials per kernel run (median-of-9 discipline: min is stable here)
const PROC_RUNS: u32 = 5; // interleaved process runs per kernel (min taken)

/// N pseudo-random small non-negative i64 constants, rendered as an array literal.
fn table_literal(n: usize) -> String {
    // A cheap deterministic LCG — distinct values, no external crate.
    let mut state: u64 = 0x9e3779b97f4a7c15;
    let mut out = String::from("[");
    for i in 0..n {
        if i > 0 {
            out.push_str(", ");
        }
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        out.push_str(&((state >> 33) % 1000).to_string());
    }
    out.push(']');
    out
}

/// Reps scaled so total work (reps * per-call init) is roughly constant across N.
fn reps_for(n: usize) -> u64 {
    (40_000_000 / (n as u64 + 8)).clamp(2_000, 4_000_000)
}

/// The single hot-table kernel — compiled twice, once per toggle state. `hot(seed)` holds the local
/// table; the reps loop calls it with an index made from the round, and in a chain also from the
/// accumulator.
fn kernel_src(n: usize, reps: u64, chain: bool) -> String {
    let index = if chain { "acc + r" } else { "r" };
    format!(
        r#"import std.time
fn hot(seed: i64) -> i64 {{
  xs := {table}
  return xs[seed % {n}] + xs[(seed * 7 + 3) % {n}]
}}
pub fn main() -> Result<(), Error> {{
  mut best := 9223372036854775807
  mut grand := 0
  mut trial := 0
  best = loop {{
    if trial >= {trials} {{ break best }}
    t0 := time.instant()
    mut acc := 0
    mut r := 0
    acc = loop {{
      if r >= {reps} {{ break acc }}
      acc = acc + hot({index})
      r = r + 1
    }}
    t1 := time.instant()
    grand = grand + acc
    dt := t1 - t0
    if dt < best {{ best = dt }}
    trial = trial + 1
  }}
  print(best)
  print(grand)
  return Ok(())
}}
"#,
        table = table_literal(n),
        n = n,
        trials = TRIALS,
        reps = reps,
    )
}

fn run_best_ns(exe: &std::path::Path) -> u64 {
    let out = std::process::Command::new(exe).output().expect("run probe exe");
    assert!(out.status.success(), "probe exe failed: {}", String::from_utf8_lossy(&out.stderr));
    let txt = String::from_utf8_lossy(&out.stdout);
    txt.lines()
        .next()
        .and_then(|l| l.trim().parse::<u64>().ok())
        .unwrap_or_else(|| panic!("probe printed no ns: {txt:?}"))
}

/// Build `src` with `ALIGN_CONST_POOL` forced to a state (`pool_on` leaves it unset = default-on).
/// The toggle is read in-process at sema, so set it around the synchronous `build_exe`.
/// SAFETY: this `#[ignore]` probe runs serially and alone; no other thread reads the env here.
fn build_with_toggle(name: &str, src: &str, pool_on: bool) -> BuiltExe {
    unsafe {
        if pool_on {
            std::env::remove_var("ALIGN_CONST_POOL");
        } else {
            std::env::set_var("ALIGN_CONST_POOL", "off");
        }
    }
    let exe = build_exe(name, src);
    unsafe {
        std::env::remove_var("ALIGN_CONST_POOL");
    }
    exe
}

#[test]
#[ignore = "measurement probe; run with --ignored --nocapture"]
fn const_pool_gain_at_each_length() {
    if !backend_available() {
        eprintln!("backend unavailable; skipping probe");
        return;
    }
    println!("\n      calls     N     reps      pool_ns   nopool_ns   speedup(off/on)");
    for chain in [true, false] {
        for n in [4usize, 8, 16, 32, 64, 4096] {
            let reps = reps_for(n);
            let src = kernel_src(n, reps, chain);
            let on_exe = build_with_toggle(&format!("cpp-on-{n}"), &src, true);
            let off_exe = build_with_toggle(&format!("cpp-off-{n}"), &src, false);

            let mut on_best = u64::MAX;
            let mut off_best = u64::MAX;
            for _ in 0..PROC_RUNS {
                // Balanced AB/BA: alternate which runs first across proc runs.
                on_best = on_best.min(run_best_ns(&on_exe.exe));
                off_best = off_best.min(run_best_ns(&off_exe.exe));
                std::thread::sleep(Duration::from_millis(2));
                off_best = off_best.min(run_best_ns(&off_exe.exe));
                on_best = on_best.min(run_best_ns(&on_exe.exe));
                std::thread::sleep(Duration::from_millis(2));
            }
            let speedup = off_best as f64 / on_best.max(1) as f64;
            let verdict = if speedup < 0.97 { "  SLOWER" } else { "" };
            let calls = if chain { "chain" } else { "independent" };
            println!("{calls:>11} {n:>5}  {reps:>8}  {on_best:>10}  {off_best:>10}  {speedup:>10.3}x{verdict}");
            assert!(n < 4096 || speedup >= 1.15, "4,096 elements gain {speedup:.3}x only");
        }
    }
}
