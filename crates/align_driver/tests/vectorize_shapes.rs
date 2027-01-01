//! The vectorization IR-shape suite — the LLVM-upgrade gate (`docs/impl/09-explain-opt.md`,
//! Slice 3a). Each test compiles a data-path kernel, runs the `-O2` middle-end (`--stage optimized`
//! / `emit_llvm_ir(.., optimized = true)`), and asserts **textually** on the optimized LLVM IR that
//! the loop vectorizer did (or, for the negative controls, did not) fire. Assertions have teeth:
//! they pin presence AND absence, so a future LLVM upgrade that silently stops vectorizing a hot
//! pipeline — or spuriously "vectorizes" a loop-carried one — fails loudly here.
//!
//! Target is pinned to `x86-64-v3` (AVX2 → 256-bit → `<4 x i64>`) for stable widths; two kernels
//! also run at `x86-64-v2` (SSE → 128-bit → `<2 x i64>`) to pin that widths track the target. All
//! tests are gated to x86-64 hosts (the pinned CPU names are x86 tiers) and to backend availability.
//!
//! The `<N x ...>` widths and `llvm.vector.reduce.*` names are LLVM IR spellings; re-verify them at
//! each LLVM upgrade — that re-verification is exactly what this gate exists for.
//!
//! Re-verified at the **LLVM 19 → 22 upgrade** (2026-07-12). Two vectorizer-behavior changes forced
//! a re-pin of the *reduction* kernels (k1/k2/k4/k5), both verified in IR to be equivalent-or-better,
//! not a codegen regression:
//!   1. **Constant-fold, not de-vectorize.** LLVM 22's SCEV now sees through a compile-time-constant
//!      array reduced over a runtime-length prefix and folds the reduction to a closed form
//!      (a `select` over the boundary partial-sums) — no vector reduce at all, which is *better*
//!      codegen but means the kernel stopped exercising the vectorizer. The old kernels leaned on
//!      "constant values + unknown length = opaque enough"; that no longer holds. Fix: the reduction
//!      kernels now seed their array from a runtime value (`args.len()`), so the element *values* are
//!      opaque. Under opaque data LLVM 22 vectorizes to the SAME width and SAME reduction intrinsic
//!      as LLVM 19 did (verified below).
//!   2. **`vector.body` block name is unreliable.** When a reduction `run` inlines into `main`, LLVM
//!      22 renames/merges the vector loop body block, so the literal `vector.body` string is gone at
//!      v3 (it survives at v2 and for the materialize kernels k7/k8). The stable, block-name- and
//!      init-noise-independent signals are the **mangled reduce intrinsic** (`llvm.vector.reduce.
//!      <op>.v<N>i64` — the `.vNi64` suffix pins the width precisely, unpolluted by the constant
//!      array-init store groups that can read `<4 x i64>` even at v2) and the **`vector.ph`** vector
//!      preheader. The reduction kernels key on those; the materialize kernels (k7/k8) keep the
//!      `vector.body` + `store <N x i64>` shape, which is still emitted for them.
//!
//! The **22 → 23 upgrade** (2027-01-01) changed none of these shapes.
//!
//! Empirical verdicts (probed 2026-07-12, LLVM 22; the same with LLVM 23) are recorded per-test below.
//! Divergences from the design table in `09-explain-opt.md` (kernels 4, 7) are noted in place — the
//! suite pins **reality**, not the table's pre-implementation guesses (the design's own rule).

mod common;
use common::*;

/// The kernels feed on a runtime-length prefix of an array whose *element values* are also seeded
/// from a runtime value (`n := args.len()`), so both the trip count AND the data are opaque to the
/// optimizer. A runtime length alone is not enough: SCEV constant-folds a reduction
/// over a compile-time-constant array (see the module header, finding 1), so the loop never
/// vectorizes. Seeding the values from `n` keeps the reduction genuinely data-dependent. `main(args)`
/// must return `Result<(), Error>`, and the pipeline result is kept live with `print`.
fn compile_ir(name: &str, src: &str, cpu: &str, optimized: bool, exports: &[&str]) -> String {
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, name, src);
    assert!(
        !checked.diags.has_errors(),
        "kernel `{name}` failed to compile:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let mir = lower_to_mir(&checked.hir);
    let exports: Vec<String> = exports.iter().map(|name| (*name).to_string()).collect();
    let ir = emit_llvm_ir(&mir, BuildTarget::Cpu(cpu.to_string()), align_driver::Profile::Release, optimized, &exports, false)
        .expect("emit llvm ir");
    // A unit keeps only what a DCE root reaches: `main`, or an explicit export root. A kernel with
    // neither leaves the `-O2` lens an empty module, and every shape assertion below then fails for
    // the wrong reason — reporting "no vector body" about IR that contains no code at all. Name that
    // mistake once, here, instead of once per owner.
    assert!(
        ir.contains("\ndefine "),
        "kernel `{name}` left no function in the emitted module: it defines no `main` and named no \
         export root, so every function is internal and dead:\n{ir}"
    );
    for root in exports {
        let head = format!("@{root}(");
        assert!(
            ir.lines().any(|line| line.trim_start().starts_with("define") && line.contains(&head)),
            "kernel `{name}` named export root `{root}` but the emitted module has no `define` for it:\n{ir}"
        );
    }
    ir
}

/// Optimized IR (the `-O2` lens — "what LLVM did") for a kernel rooted by its own `main`.
fn opt_ir(name: &str, src: &str, cpu: &str) -> String {
    compile_ir(name, src, cpu, true, &[])
}

/// Optimized IR for a **library-shaped** kernel — one that defines no `main`, so it carries no DCE
/// root of its own and must name one. This is the x86-tier twin of `common::emit_llvm_optimized`,
/// which the aarch64 arms below call with exactly the same root; the difference is only that a tier
/// owner names its CPU (`BuildTarget::Cpu`) instead of the per-arch baseline.
fn opt_ir_rooted(name: &str, src: &str, cpu: &str, exports: &[&str]) -> String {
    compile_ir(name, src, cpu, true, exports)
}

/// Raw IR (what codegen emitted, pre-optimization) — used only by the mutation checks.
fn raw_ir(name: &str, src: &str, cpu: &str) -> String {
    compile_ir(name, src, cpu, false, &[])
}

/// The suite pins x86 CPU tiers, so it only runs on an x86-64 host with the LLVM backend present.
/// Elsewhere the requested CPU name would not match the host triple and the widths would differ.
fn x86_backend() -> bool {
    cfg!(target_arch = "x86_64") && backend_available()
}

const V3: &str = "x86-64-v3";
const V2: &str = "x86-64-v2";

// A reduction over a runtime-length prefix, kept live by `print`.
fn reduction_kernel(stage_and_terminal: &str, helpers: &str) -> String {
    format!(
        "{helpers}\nfn run(xs: slice<i64>) -> i64 = xs.{stage_and_terminal}\n\
         fn main(args: array<str>) -> Result<(), Error> {{\n  \
           n := args.len() as i64\n  \
           a := [n, n+1, n+2, n+3, n+4, n+5, n+6, n+7, n+8, n+9, n+10, n+11, n+12, n+13, n+14, n+15]\n  \
           s : slice<i64> := a[0..args.len()]\n  \
           print(run(s))\n  \
           return Ok(())\n\
         }}\n"
    )
}

// --- Kernel 1: map(dbl).sum() — unknown trip count, int reduction. VECTORIZES. ★ locked ---

#[test]
fn k1_map_sum_vectorizes_v3() {
    if !x86_backend() {
        return;
    }
    let src = reduction_kernel("map(dbl).sum()", "fn dbl(x: i64) -> i64 = x * 2");
    let ir = opt_ir("k1", &src, V3);
    // AVX2: 256-bit int vectors = 4 lanes; a vectorized reduction loop with a horizontal add. The
    // width is pinned by the reduce intrinsic's mangled `.v4i64` suffix (block-name- and
    // init-store-noise-independent — see the module header).
    assert!(ir.contains("<4 x i64>"), "want <4 x i64>:\n{ir}");
    assert!(ir.contains("vector.ph"), "want a vectorized loop (vector preheader):\n{ir}");
    assert!(
        ir.contains("llvm.vector.reduce.add.v4i64"),
        "want a 4-lane horizontal add reduction:\n{ir}"
    );
}

#[test]
fn k1_map_sum_width_tracks_target_v2() {
    if !x86_backend() {
        return;
    }
    // Same kernel at the SSE tier: 128-bit int vectors = 2 lanes. Pins that the vector width is the
    // target's, not a constant baked into the suite. The width is read off the reduce intrinsic's
    // mangled suffix: it must be `.v2i64` and must NOT be `.v4i64`. (A whole-module `!contains("<4 x
    // i64>")` is unusable here — the constant array-init store groups can be `<4 x i64>` even at v2;
    // the intrinsic width is the loop's, unpolluted by init.)
    let src = reduction_kernel("map(dbl).sum()", "fn dbl(x: i64) -> i64 = x * 2");
    let ir = opt_ir("k1v2", &src, V2);
    assert!(ir.contains("<2 x i64>"), "want <2 x i64> at v2:\n{ir}");
    assert!(ir.contains("vector.ph"), "want a vectorized loop (vector preheader):\n{ir}");
    assert!(
        ir.contains("llvm.vector.reduce.add.v2i64"),
        "want a 2-lane horizontal add reduction at v2:\n{ir}"
    );
    assert!(
        !ir.contains("llvm.vector.reduce.add.v4i64"),
        "v2 must not use a 4-lane reduction:\n{ir}"
    );
}

// --- Kernel 2: where(big).sum() — if-conversion, masked. VECTORIZES. ★ locked ---

#[test]
fn k2_where_sum_vectorizes_masked_v3() {
    if !x86_backend() {
        return;
    }
    let src = reduction_kernel("where(big).sum()", "fn big(x: i64) -> bool = x > 6");
    let ir = opt_ir("k2", &src, V3);
    // The `where` predicate is if-converted to a vector mask (`<4 x i1>`); the kept elements are
    // masked into the vectorized reduction.
    assert!(ir.contains("<4 x i1>"), "want a <4 x i1> predicate mask:\n{ir}");
    assert!(ir.contains("<4 x i64>"), "want <4 x i64>:\n{ir}");
    assert!(ir.contains("vector.ph"), "want a vectorized loop (vector preheader):\n{ir}");
    assert!(
        ir.contains("llvm.vector.reduce.add.v4i64"),
        "want a 4-lane horizontal add reduction:\n{ir}"
    );
}

#[test]
fn k2_where_sum_mask_width_tracks_target_v2() {
    if !x86_backend() {
        return;
    }
    let src = reduction_kernel("where(big).sum()", "fn big(x: i64) -> bool = x > 6");
    let ir = opt_ir("k2v2", &src, V2);
    assert!(ir.contains("<2 x i1>"), "want a <2 x i1> mask at v2:\n{ir}");
    assert!(ir.contains("<2 x i64>"), "want <2 x i64> at v2:\n{ir}");
    assert!(ir.contains("vector.ph"), "want a vectorized loop (vector preheader):\n{ir}");
    assert!(
        ir.contains("llvm.vector.reduce.add.v2i64"),
        "want a 2-lane horizontal add reduction at v2:\n{ir}"
    );
    assert!(
        !ir.contains("llvm.vector.reduce.add.v4i64"),
        "v2 must not use a 4-lane reduction:\n{ir}"
    );
}

// --- Kernel 3: scan(0, add) — loop-carried dependency. NEGATIVE CONTROL. ★ locked ---

#[test]
fn k3_scan_does_not_vectorize() {
    if !x86_backend() {
        return;
    }
    // A prefix scan is loop-carried (element i depends on element i-1), so its loop cannot be
    // widened. The scan output is materialized in an arena and consumed by a runtime-index read (not
    // a reduction), so the scan loop is the *only* loop present — nothing else can supply a
    // `vector.body`.
    let src = "fn add(a: i64, x: i64) -> i64 = a + x\n\
         fn main(args: array<str>) -> Result<(), Error> {\n  \
           a := [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]\n  \
           n := args.len()\n  \
           s : slice<i64> := a[0..n]\n  \
           arena {\n    \
             ps := s.scan(0, add)\n    \
             print(ps[n - 1])\n  \
           }\n  \
           return Ok(())\n\
         }\n";
    let ir = opt_ir("k3", src, V3);
    // Teeth: no vectorized loop, and no horizontal reduction, formed anywhere. (A stray `<N x i64>`
    // from vector *stores* of the constant array initializer is unrelated to the loop and is NOT
    // asserted against — the load-bearing fact is that the loop-carried scan produced no
    // `vector.body`.)
    assert!(!ir.contains("vector.body"), "loop-carried scan must NOT vectorize:\n{ir}");
    assert!(
        !ir.contains("llvm.vector.reduce"),
        "no horizontal reduction should form over a scalar scan:\n{ir}"
    );
}

// --- Kernel 4: where(k).min() — masked min-reduction. VECTORIZES. ---
//
// Divergence from the design table: it named `<N x i32>`, but an `i32` element slice is not
// constructible today without a heap `array<i32>` (a fixed literal defaults to `i64`, and an
// `array<i32>` annotation on a literal is rejected — "materialize it with `.to_array()`"), so the
// masked-min-reduction claim is pinned over `i64`. The vectorizer and the `smin` reduction idiom
// are element-width-agnostic; the intent — a masked min-reduction widens — is what is verified.

#[test]
fn k4_where_min_vectorizes() {
    if !x86_backend() {
        return;
    }
    let src = reduction_kernel("where(k).min()", "fn k(x: i64) -> bool = x > 2");
    let ir = opt_ir("k4", &src, V3);
    assert!(ir.contains("<4 x i1>"), "want a <4 x i1> predicate mask:\n{ir}");
    assert!(ir.contains("<4 x i64>"), "want <4 x i64>:\n{ir}");
    assert!(ir.contains("vector.ph"), "want a vectorized loop (vector preheader):\n{ir}");
    assert!(
        ir.contains("llvm.vector.reduce.smin.v4i64"),
        "want a 4-lane horizontal signed-min reduction:\n{ir}"
    );
}

// --- Kernel 5: map(f).reduce(1, mul) — user-combiner product reduction. VECTORIZES. ---

#[test]
fn k5_map_reduce_mul_vectorizes() {
    if !x86_backend() {
        return;
    }
    let src = reduction_kernel(
        "map(f).reduce(1, mul)",
        "fn f(x: i64) -> i64 = x + 1\nfn mul(a: i64, x: i64) -> i64 = a * x",
    );
    let ir = opt_ir("k5", &src, V3);
    assert!(ir.contains("<4 x i64>"), "want <4 x i64>:\n{ir}");
    assert!(ir.contains("vector.ph"), "want a vectorized loop (vector preheader):\n{ir}");
    assert!(
        ir.contains("llvm.vector.reduce.mul.v4i64"),
        "want a 4-lane horizontal product reduction:\n{ir}"
    );
}

// --- Kernel 6: float map(f).sum() — FP reassociation control. NEGATIVE CONTROL. ---

#[test]
fn k6_float_sum_does_not_vectorize_without_fast_math() {
    if !x86_backend() {
        return;
    }
    // Floating-point `+` is not associative, so an ordered FP sum reduction cannot be reassociated
    // into a vectorized horizontal add without `fast-math`/`reassoc` — which Align does not emit
    // (IEEE 754 semantics are preserved; `docs/open-questions.md` "floats never abort"). The FP
    // reduction therefore stays a scalar loop. (Confirms the design table's kernel-6 prediction.)
    let src = "fn f(x: f64) -> f64 = x * 2.0\n\
         fn run(xs: slice<f64>) -> f64 = xs.map(f).sum()\n\
         fn main(args: array<str>) -> Result<(), Error> {\n  \
           a := [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0]\n  \
           s : slice<f64> := a[0..args.len()]\n  \
           print(run(s))\n  \
           return Ok(())\n\
         }\n";
    let ir = opt_ir("k6", src, V3);
    assert!(
        !ir.contains("vector.body"),
        "an ordered FP sum must NOT vectorize without fast-math:\n{ir}"
    );
    assert!(
        !ir.contains("llvm.vector.reduce.fadd"),
        "no vectorized FP reduction should form:\n{ir}"
    );
}

// --- Kernel 7: src.map(dbl).map_into(dst) — two-slice materialize. VECTORIZES CLEANLY. ---
//
// Divergence from the design table: it predicted a scalar loop or a `vector.memcheck` runtime
// overlap guard "today (no `noalias`)", flipping to clean vectorization only when Slice 5 adds
// function-parameter `noalias`. Reality: the outcome is clean vectorization with NO
// `vector.memcheck`, confirmed below. `map_into` does emit scoped `!alias.scope`/`!noalias`
// metadata on the fused loop's source load and `dst` store (see `map_into.rs`
// `map_into_emits_scoped_noalias_metadata`), and that metadata is present in the raw IR and
// plausibly contributes — but the mechanism isn't isolated: at O2 `scale` fully inlines into
// `main`, where `s`/`d` trace back to distinct local allocas (`a`/`b`), and BasicAA can prove
// non-alias from that provenance alone, independent of the scoped metadata. Function-level `noalias`
// (plan 493) is not the unlock for this pattern. `loop_facts.rs` has the loops which need it.

#[test]
fn k7_map_into_vectorizes_without_memcheck() {
    if !x86_backend() {
        return;
    }
    let src = "fn dbl(x: i64) -> i64 = x * 2\n\
         fn scale(src: slice<i64>, out dst: slice<i64>) {\n  \
           src.map(dbl).map_into(dst)\n\
         }\n\
         fn main(args: array<str>) -> Result<(), Error> {\n  \
           a := [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]\n  \
           mut b := [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]\n  \
           n := args.len()\n  \
           s : slice<i64> := a[0..n]\n  \
           mut d : slice<i64> := b[0..n]\n  \
           scale(s, d)\n  \
           print(b[0])\n  \
           return Ok(())\n\
         }\n";
    let ir = opt_ir("k7", src, V3);
    assert!(ir.contains("vector.body"), "map_into should vectorize:\n{ir}");
    assert!(ir.contains("store <4 x i64>"), "want a vectorized store of the mapped elements:\n{ir}");
    assert!(
        !ir.contains("vector.memcheck"),
        "scoped noalias metadata should let the vectorizer drop the overlap guard:\n{ir}"
    );
}

// --- Kernel 8: map(dbl).to_array() — pointer-induction materialize. VECTORIZES. ---

#[test]
fn k8_to_array_materialize_vectorizes() {
    if !x86_backend() {
        return;
    }
    // `.to_array()` is an explicit heap materialization (the array is a real Move value that cannot
    // be elided even though only one element is later read), so the mapped store loop survives and
    // the vectorizer widens it to a `<4 x i64>` store.
    let src = "fn dbl(x: i64) -> i64 = x * 2\n\
         fn main(args: array<str>) -> Result<(), Error> {\n  \
           a := [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]\n  \
           n := args.len()\n  \
           s : slice<i64> := a[0..n]\n  \
           ys := s.map(dbl).to_array()\n  \
           print(ys[n - 1])\n  \
           return Ok(())\n\
         }\n";
    let ir = opt_ir("k8", src, V3);
    assert!(ir.contains("vector.body"), "the materialize loop should vectorize:\n{ir}");
    assert!(ir.contains("store <4 x i64>"), "want a vectorized store of the mapped elements:\n{ir}");
}

// --- Mutation checks: prove the suite reads OPTIMIZED IR, not the raw codegen output. ---
//
// Flip the stage to `raw`: the vector shapes the positive controls assert must all be ABSENT,
// because codegen emits scalar per-element loops and the loop vectorizer runs only in `-O2`. If
// these ever pass on raw IR, the suite is not testing what it claims to.

#[test]
fn mutation_k1_raw_is_not_vectorized() {
    if !x86_backend() {
        return;
    }
    let src = reduction_kernel("map(dbl).sum()", "fn dbl(x: i64) -> i64 = x * 2");
    let ir = raw_ir("k1raw", &src, V3);
    assert!(!ir.contains("vector.body"), "raw IR must have no vectorized loop:\n{ir}");
    assert!(!ir.contains("<4 x i64>"), "raw IR must have no 4-lane vectors:\n{ir}");
    assert!(!ir.contains("llvm.vector.reduce"), "raw IR must have no horizontal reduction:\n{ir}");
}

#[test]
fn mutation_k7_raw_is_not_vectorized() {
    if !x86_backend() {
        return;
    }
    let src = "fn dbl(x: i64) -> i64 = x * 2\n\
         fn scale(src: slice<i64>, out dst: slice<i64>) {\n  \
           src.map(dbl).map_into(dst)\n\
         }\n\
         fn main(args: array<str>) -> Result<(), Error> {\n  \
           a := [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]\n  \
           mut b := [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]\n  \
           n := args.len()\n  \
           s : slice<i64> := a[0..n]\n  \
           mut d : slice<i64> := b[0..n]\n  \
           scale(s, d)\n  \
           print(b[0])\n  \
           return Ok(())\n\
         }\n";
    let ir = raw_ir("k7raw", src, V3);
    assert!(!ir.contains("vector.body"), "raw IR must have no vectorized loop:\n{ir}");
    assert!(!ir.contains("store <4 x i64>"), "raw IR must have no vectorized store:\n{ir}");
}

// ---------------------------------------------------------------------------------------------
// M13 Slice 5 — canonical-loop-skeleton pins + the A8 runtime-call-hoist win. Folded into this
// suite (a separate file would duplicate the harness); these pin the shape codegen emits and the
// optimizer's use of the new `align_rt_*` contract attributes, both part of the LLVM-upgrade gate.
// ---------------------------------------------------------------------------------------------

/// The textual body of the first `define ... @{name}(` function in `ir` (up to the closing `}` at
/// column 0), so an assertion can be scoped to one function instead of the whole module.
fn fn_body(ir: &str, name: &str) -> String {
    // Match the `define` line itself, not the first `@name(` occurrence — a declare or a call
    // site earlier in the module would otherwise anchor the extraction to the wrong function.
    // Ordinary program functions use the canonical collision-free symbol; retain the direct-name
    // candidate for explicit exports and the C entry.
    let encoded = format!(
        "align_fn${}${}",
        name.len(),
        name.as_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    let needles = [
        format!("@{name}("),
        format!("@\"{name}\"("),
        format!("@{encoded}("),
        format!("@\"{encoded}\"("),
    ];
    let line = ir
        .lines()
        .find(|line| {
            line.starts_with("define ") && needles.iter().any(|needle| line.contains(needle))
        })
        .unwrap_or_else(|| panic!("no `define ... @{name}(` in:\n{ir}"));
    let start = line.as_ptr() as usize - ir.as_ptr() as usize;
    let rest = &ir[start..];
    let end = rest.find("\n}\n").map(|e| start + e + 3).unwrap_or(ir.len());
    ir[start..end].to_string()
}

/// Plan 485. A short loop which only appends numbers does four elements in each round, and each such loop has a name of its own.
/// Plan 497. The loop over a block has vectors, and the kept bytes are moved together by the runtime.
#[test]
fn bytes_are_filtered_in_blocks() {
    if !backend_available() {
        return;
    }
    for (source, value, wanted) in [
        ("slice<u8>", "xs.where(word).to_array()", true),
        ("slice<u8>", "xs.where(fn x { x > 2 as u8 }).map(fn x { x ^ 32 as u8 }).sort()", true),
        ("slice<u8>", "xs.where(fn x { x as i64 * 3 > 200 }).to_array()", true),
        ("slice<i32>", "xs.where(fn x { x > 2 }).map(fn x { x as u8 }).to_array()", true),
        // Comparing is most of the work.
        ("slice<i64>", "xs.where(fn x { x > 2 }).map(fn x { x as u8 }).to_array()", false),
        // Wider elements gain nothing from moving together.
        ("slice<u8>", "xs.where(fn x { x > 2 as u8 }).map(fn x { x as i32 }).to_array()", false),
        // No vectors: one waits for the other, a record, a division, a table, a loop.
        ("slice<u8>", "xs.where(fn x { x > 2 as u8 }).scan(0 as u8, fn a, x { a + x }).to_array()", false),
        ("slice<Pair>", "xs.where(fn p { p.a > 2 as u8 }).map(fn p { p.a }).to_array()", false),
        ("slice<u8>", "xs.where(fn x { x > 2 as u8 && 9 as u8 / x > 1 as u8 }).to_array()", false),
        ("slice<u8>", "xs.where(fn x { xs[x as i64] > 2 as u8 }).to_array()", false),
        ("slice<u8>", "xs.where(turns).to_array()", false),
        // There is no whole block.
        ("[u8; 40]", "xs.where(word).to_array()", false),
    ] {
        let src = format!(
            "pub Pair {{ a: u8, b: u8 }}\nfn word(c: u8) -> bool = (c >= 97 as u8 && c <= 122 as u8) || c == 95 as u8\n\
             fn turns(x: u8) -> bool {{\n  mut i := x\n  loop {{\n    if i < 9 as u8 {{ break }}\n    i = i - 7 as u8\n  }}\n  return i == 3 as u8\n}}\n\
             pub fn run(xs: {source}) -> i64 = {value}.len()\nfn main() -> i32 = 0\n"
        );
        let optimized = compile_ir("keep-bytes", &src, "generic", true, &["run"]);
        let body = fn_body(&optimized, "run");
        assert_eq!(body.contains("@align_rt_keep_bytes("), wanted, "{value}\n{body}");
        assert!(!wanted || body.contains("icmp") && body.contains("<16 x i8>"), "{value}\n{body}");
    }
}

#[test]
fn a_loop_which_appends_numbers_is_unrolled() {
    if !backend_available() {
        return;
    }
    for (value, wanted) in [
        ("xs.where(fn x { x > 2 }).map(fn x { x * 3 + 1 }).to_array().len()", 1),
        ("xs.map(fn x { x as f64 * 0.5 }).where(fn x { x < 9.0 }).to_array().len()", 1),
        ("xs.where(fn x { x > 2 }).to_array().len() + xs.where(fn x { x < 2 }).to_array().len()", 2),
        // The total makes each element wait, and there are two ends or a record to write.
        ("xs.where(fn x { x > 2 }).scan(0, fn a, x { a + x }).len()", 0),
        ("{ (a, b) := xs.partition(fn x { x > 2 })\n  return a.len() - b.len() }", 0),
        ("xs.map(fn x { Pair { a: x, b: x } }).where(fn p { p.a > 2 }).to_array().len()", 0),
        // LLVM has vectors for those, or they wait for a guess.
        ("xs.map(fn x { x * 3 + 1 }).to_array().len()", 0),
        ("xs.where(fn x { x > 2 }).sum()", 0),
        ("xs.where(fn x { x > 2 }).map(fn x { 9 / x }).to_array().len()", 0),
        // The program may end in the middle of a round, so each element would keep its count.
        ("xs.map(fn x { 9 / x }).where(fn x { x > 2 }).to_array().len()", 0),
        ("xs.map(fn x { xs[x] }).where(fn x { x > 2 }).to_array().len()", 0),
        // Counting is little beside the work.
        ("xs.map(rounds).where(fn x { x > 2 }).to_array().len()", 0),
        ("xs.map(long).where(fn x { x > 2 }).to_array().len()", 0),
        ("[\"ab\", \"b\"].where(fn s { s.contains(\"a\") }).map(fn s { s.len() }).to_array().len()", 0),
        // LLVM writes out all the rounds.
        ("[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12].where(fn x { x > xs.len() }).to_array().len()", 0),
    ] {
        let long = "x * 3 ^ x * 5 ^ x * 7 ^ x * 9 ^ x * 11 ^ x * 13 ^ x * 15 ^ x * 17";
        let src = format!(
            "Pair {{ a: i64, b: i64 }}\nfn long(x: i64) -> i64 = {long}\n\
             fn rounds(n: i64) -> i64 {{\n  mut x := n\n  mut i := 0\n  loop {{\n    if i == 20 {{ break }}\n    x = x * 3 + i\n    i = i + 1\n  }}\n  return x\n}}\n\
             pub fn run(xs: slice<i64>) -> i64 = {value}\nfn main() -> i32 = 0\n"
        );
        let raw = compile_ir("unroll", &src, "generic", false, &["run"]);
        let mut names: Vec<_> = fn_body(&raw, "run").lines().filter_map(|line| line.split_once("!llvm.loop ")).map(|(_, name)| name.to_string()).collect();
        assert_eq!(names.len(), wanted, "{value}\n{raw}");
        names.dedup();
        assert_eq!(names.len(), wanted, "{value}");
        let node = |name: &str| raw.lines().find_map(|line| line.strip_prefix(&format!("{name} = "))).expect("a node").to_string();
        for name in &names {
            let named = node(name);
            let count = named.strip_prefix(&format!("distinct !{{{name}, ")).and_then(|rest| rest.strip_suffix('}')).expect("a name of its own");
            assert_eq!(node(count), "!{!\"llvm.loop.unroll.count\", i32 4}", "{value}");
        }
        if wanted == 1 {
            let optimized = compile_ir("unroll", &src, "generic", true, &["run"]);
            let stores = fn_body(&optimized, "run").lines().filter(|line| line.trim_start().starts_with("store ")).count();
            // Four, and one for the rest.
            assert!(stores >= 5, "{value}: {stores} stores\n{optimized}");
        }
    }
}

/// The canonical indexed loop a pipeline lowers to (RAW IR, pre-opt) — the shape codegen owns. Pins:
/// a single loop-governing bounds check (the `0..len` guard, NOT a per-element check), no per-element
/// `bounds_fail`, and exactly one counted-loop back-edge (one induction variable).
#[test]
fn canonical_indexed_loop_skeleton_raw() {
    if !x86_backend() {
        return;
    }
    let src = reduction_kernel("map(dbl).sum()", "fn dbl(x: i64) -> i64 = x * 2");
    let ir = raw_ir("skel", &src, V3);
    let run = fn_body(&ir, "run");
    // (1) Single bounds check: the map iterates `0..len`, so the ONLY loop-governing comparison is
    // the header's `idx < len` guard — exactly one `icmp slt` in the whole `run` loop.
    assert_eq!(run.matches("icmp slt").count(), 1, "want exactly one loop-guard compare:\n{run}");
    // (2) No per-element bounds fault: the slice map is proven in-bounds, so codegen emits NO
    // `align_rt_bounds_fail` inside the body (the header guard is the single check).
    assert!(!run.contains("align_rt_bounds_fail"), "map body must carry no per-element bounds check:\n{run}");
    // (3) One canonical induction variable: exactly one index step (`add i64 %iv, 1`) — the single
    // counted-loop advance. (The header is reached by two edges — the pre-loop entry and the
    // back-edge — the normal counted-loop shape, so the step count is the induction pin.)
    let index_steps = run.lines().filter(|l| l.contains("add i64") && l.trim_end().ends_with(", 1")).count();
    assert_eq!(index_steps, 1, "want exactly one `add i64 %iv, 1` induction step:\n{run}");
}

/// After `-O2`, the counted loop carries a canonical induction: an `i64` phi whose step is the
/// IndVarSimplify-canonical `add nuw nsw i64 %iv, 1`. Pins that codegen's memory-form loop lowers to
/// the shape the vectorizer/SCEV expect (a drift here would silently cost vectorization).
#[test]
fn canonical_induction_phi_opt() {
    if !x86_backend() {
        return;
    }
    let src = reduction_kernel("map(dbl).sum()", "fn dbl(x: i64) -> i64 = x * 2");
    let ir = opt_ir("indvar", &src, V3);
    assert!(ir.contains("phi i64"), "want an i64 induction phi:\n{ir}");
    assert!(ir.contains("add nuw nsw i64"), "want the canonical +1 nuw/nsw induction step:\n{ir}");
}

/// A8 gate (M13 Slice 5A) — the runtime-contract-attribute win, pinned. A loop-invariant
/// `hash64("literal")` call inside a `map` mapper: with `memory(argmem: read)` + the pure-finite
/// flags on `align_rt_hash64`, LLVM hoists the opaque call out of the loop (computed once in the
/// pre-header), which in turn lets the `+hash` map loop VECTORIZE. Without those attributes the
/// opaque in-loop call blocks both the hoist and vectorization. So `<4 x i64>` + `vector.body`
/// co-occurring with a surviving `@align_rt_hash64` call is the observable, attribute-dependent win.
#[test]
fn a8_hash64_loop_invariant_hoist_enables_vectorization() {
    if !x86_backend() {
        return;
    }
    let src = reduction_kernel(
        "map(hkey).sum()",
        "fn hkey(x: i64) -> i64 = x + (hash64(\"align\") as i64)",
    );
    let ir = opt_ir("a8", &src, V3);
    assert!(ir.contains("call i64 @align_rt_hash64"), "the opaque hash64 call must survive:\n{ir}");
    // The hoist let the map vectorize — impossible with the call still in the loop body.
    assert!(ir.contains("<4 x i64>"), "hoist should let the +hash map vectorize (want <4 x i64>):\n{ir}");
    assert!(ir.contains("vector.body"), "want a vectorized loop body after the hoist:\n{ir}");
    // The invariant call is hoisted (and CSE'd) to a single site, not re-run per iteration.
    assert_eq!(ir.matches("call i64 @align_rt_hash64").count(), 1, "hash64 must be hoisted to one call:\n{ir}");
}

// ── G1, per-arch (plan 69 PR 1) ─────────────────────────────────────────────────────────────────
//
// Every test above pins an x86 CPU tier, so on aarch64 — the host that produced every measurement
// behind issues 1079/1080/1081/1084 — this suite executed nothing at all. Plan 69 §2.5 requires the
// architecture gate to be addressed in the same change that adds the first guarantee owner, and it
// separates the two jobs: an IR **fact** is arch-independent and belongs in `loop_facts.rs`, which
// runs everywhere; a vector **width** is a target property and belongs here, named per target.
//
// This is the aarch64 arm, at the portable per-arch baseline (`BuildTarget::Baseline`, armv8-a) —
// what the default build emits and what 1079 measured. It pins the *effect* of G1 that the issue
// records as absent today: with the header materialized once and its alias facts stated, the
// smallest in-place kernel reaches a 128-bit vector body. The per-arch extension of the fifteen
// kernels above is left to the PRs that add their own guarantee owners (G2 in PR 2, G3 in PR 3),
// so no width is pinned here that has not been measured on this host.

/// The aarch64 half of the architecture gate, and the only arm of this suite that runs there.
fn aarch64_backend() -> bool {
    cfg!(target_arch = "aarch64") && backend_available()
}

/// G1's measured effect at the aarch64 baseline: `out[i] = out[i] * k` reaches a `<4 x float>`
/// (128-bit) vector body, with no surviving length clamp. 1079 §2 records the same kernel as an
/// 18-instruction scalar loop with zero vector instructions at every profile and every
/// `--target-cpu`, so a regression in the header materialization or in its alias facts turns this
/// straight back into a scalar loop.
#[test]
fn g1_view_header_hoisted_vectorizes_scale_only() {
    if !aarch64_backend() {
        return;
    }
    let src = "fn scale_only(borrow mut out: array<f32>, k: f32) {\n  \
                 mut i := 0\n  \
                 loop {\n    if i >= out.len() { break }\n    out[i] = out[i] * k\n    i = i + 1\n  }\n\
               }\n";
    let ir = emit_llvm_optimized(src, &["scale_only"]);
    assert!(ir.contains("vector.body"), "want a vector main loop for the in-place kernel:\n{ir}");
    assert!(ir.contains("<4 x float>"), "want 128-bit f32 lanes at the aarch64 baseline:\n{ir}");
    assert!(
        !ir.contains("llvm.smax.i64"),
        "a length is known non-negative, so no clamp survives:\n{ir}"
    );
}

// ── G2, per-arch (plan 69 PR 2) ─────────────────────────────────────────────────────────────────
//
// G2 promises one unsigned compare for an element index, two for a range, and the monotone-index
// check out of the loop body — by versioning, so nothing is deleted and trap behaviour is
// unchanged. The *facts* are pinned arch-neutrally in `loop_facts.rs`; what belongs here is the
// target-named effect: a monotone-index loop whose body no longer branches to a trap reaches a
// vector body, which it cannot do while a bounds check sits between its loads.

const MONOTONE_SUM: &str = "\
fn monotone_sum(borrow xs: slice<i64>) -> i64 {
  mut total := 0
  mut i := 0
  loop {
    if i >= xs.len() { break }
    total = total + xs[i]
    i = i + 1
  }
  return total
}
";

/// The G2 kernel from 1081 §2: a `bytes_to_f32_out`-shaped in-place conversion, which reaches a
/// vector body **only** with PR 1 and PR 2 both present. PR 1 gives it one header materialization
/// with `!range` and the TBAA split; PR 2 takes the per-element bounds branch out of the body. A
/// regression in either half turns this back into a scalar loop, which is exactly what plan 68 §7
/// asks the conjunction pin to detect.
const BYTES_TO_F32_OUT: &str = "\
fn bytes_to_f32_out(borrow src: slice<u8>, borrow mut out: array<f32>) {
  mut i := 0
  loop {
    if i >= out.len() { break }
    out[i] = src[i] as f32
    i = i + 1
  }
}
";

/// G2 on x86, at the v3 tier the rest of this suite pins. The monotone-index check is out of the
/// loop body, so the reduction widens to 256-bit lanes; the trap block still exists in the slow
/// version, which is why the guard was *moved* and not deleted.
#[test]
fn g2_monotone_check_hoisted() {
    if !x86_backend() {
        return;
    }
    let ir = opt_ir_rooted("g2-monotone", MONOTONE_SUM, V3, &["monotone_sum"]);
    assert!(ir.contains("vector.body"), "want a vector main loop:\n{ir}");
    assert!(ir.contains("<4 x i64>"), "want 256-bit i64 lanes at v3:\n{ir}");
    // That the guard was *moved* and not deleted is a property of emitted MIR, not of what `-O2`
    // then does with the slow copy, so `loop_facts::g2_element_guard_is_one_unsigned_compare` and
    // `g2_versioned_loop_has_a_preheader_and_two_copies` own it — they count trap call sites
    // exactly. This owner pins only the widening that removing the in-body branch enables.
}

/// The same promise at the 128-bit tier, so a width regression is distinguishable from a shape
/// regression.
#[test]
fn g2_monotone_check_hoisted_width_tracks_target_v2() {
    if !x86_backend() {
        return;
    }
    let ir = opt_ir_rooted("g2-monotone-v2", MONOTONE_SUM, V2, &["monotone_sum"]);
    assert!(ir.contains("vector.body"), "want a vector main loop at v2:\n{ir}");
    assert!(ir.contains("<2 x i64>"), "want 128-bit i64 lanes at v2:\n{ir}");
}

/// Plan 68 §7's conjunction pin, on x86 at v2.
#[test]
fn g1_g2_bytes_to_f32_out_conjunction_v2() {
    if !x86_backend() {
        return;
    }
    let ir = opt_ir_rooted("g1g2-bytes-f32", BYTES_TO_F32_OUT, V2, &["bytes_to_f32_out"]);
    assert!(
        ir.contains("vector.body"),
        "the in-place conversion reaches a vector body only with G1 and G2 both present:\n{ir}"
    );
    assert!(
        ir.contains("uitofp <"),
        "and the conversion itself is the widened operation:\n{ir}"
    );
}

/// The same conjunction at the aarch64 baseline — the host every measurement behind 1079/1080/1081
/// was taken on, where 1081 §2 records the kernel as a scalar loop today.
#[test]
fn g1_g2_bytes_to_f32_out_conjunction_aarch64() {
    if !aarch64_backend() {
        return;
    }
    let ir = emit_llvm_optimized(BYTES_TO_F32_OUT, &["bytes_to_f32_out"]);
    assert!(
        ir.contains("vector.body"),
        "the in-place conversion reaches a vector body only with G1 and G2 both present:\n{ir}"
    );
    assert!(
        ir.contains("uitofp <16 x i8>"),
        "want the byte load widened at the portable aarch64 baseline:\n{ir}"
    );
}

/// G2's own effect at the aarch64 baseline: the monotone reduction widens to 128-bit lanes, and
/// the trap it did not delete is still there.
#[test]
fn g2_monotone_check_hoisted_aarch64() {
    if !aarch64_backend() {
        return;
    }
    let ir = emit_llvm_optimized(MONOTONE_SUM, &["monotone_sum"]);
    assert!(ir.contains("vector.body"), "want a vector main loop:\n{ir}");
    assert!(ir.contains("<2 x i64>"), "want 128-bit i64 lanes at the aarch64 baseline:\n{ir}");
}

// ── G3, per-arch (plan 69 PR 3) ────────────────────────────────────────────────────────────────

const COUNTED_FIRST_NONZERO: &str = "\
fn first_nonzero(borrow xs: slice<u8>) -> i64 {
  mut i := 0
  loop {
    if i >= xs.len() { break -1 }
    if xs[i] != 0 { break i }
    i = i + 1
  }
}
";

const COUNTED_BYTE_ALL_ZERO: &str = "\
fn all_zero(borrow view: slice<u8>) -> bool {
  mut at := 0
  loop {
    if at >= view.len() { break }
    if view.u8(at) as i64 != 0 { return false }
    at = at + 1
  }
  return true
}
";

fn counted_remarks(name: &str, target: BuildTarget) -> Vec<String> {
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, name, COUNTED_FIRST_NONZERO);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let mir = lower_to_mir(&checked.hir);
    align_driver::collect_opt_remarks(
        &mir,
        target,
        align_driver::Profile::Release,
        &align_driver::DebugInfo { file: format!("{name}.align"), directory: "/".into() },
        &["first_nonzero".to_string()],
    )
    .expect("collect G3 optimization remarks")
}

/// G3 at the x86-64-v2 baseline: the canonical early-exit scan widens to one 128-bit byte vector.
#[test]
fn g3_counted_latch_exit_x86_v2() {
    if !x86_backend() {
        return;
    }
    let ir = opt_ir_rooted(
        "g3-counted-v2",
        COUNTED_FIRST_NONZERO,
        V2,
        &["first_nonzero"],
    );
    assert!(ir.contains("vector.body"), "want an early-exit vector body:\n{ir}");
    assert!(ir.contains("<16 x i8>"), "want one 128-bit byte vector at v2:\n{ir}");
    let remarks = counted_remarks("g3-counted-v2", BuildTarget::Cpu(V2.to_string()));
    assert!(
        remarks.iter().any(|remark| remark.contains("vectorized loop")),
        "LLVM must report the widened loop: {remarks:#?}"
    );
    assert!(
        !remarks.iter().any(|remark| {
            remark.contains("Cannot vectorize early exit loop")
                || remark.contains("potentially faulting load")
        }),
        "rotation and the extent close both measured blockers: {remarks:#?}"
    );
}

/// The same G3 promise on the portable aarch64 baseline used by issue 1084's measurement.
#[test]
fn g3_counted_latch_exit_aarch64() {
    if !aarch64_backend() {
        return;
    }
    let ir = emit_llvm_optimized(COUNTED_FIRST_NONZERO, &["first_nonzero"]);
    assert!(ir.contains("vector.body"), "want an early-exit vector body:\n{ir}");
    assert!(
        ir.contains("<16 x i8>"),
        "want one 128-bit byte vector at the aarch64 baseline:\n{ir}"
    );
    let remarks = counted_remarks("g3-counted-aarch64", BuildTarget::Baseline);
    assert!(
        remarks.iter().any(|remark| remark.contains("vectorized loop")),
        "LLVM must report the widened loop: {remarks:#?}"
    );
    assert!(
        !remarks.iter().any(|remark| {
            remark.contains("Cannot vectorize early exit loop")
                || remark.contains("potentially faulting load")
        }),
        "rotation and the extent close both measured blockers: {remarks:#?}"
    );
}

/// The exact issue-1084 client spelling uses `BytesRead`, not `SliceIndex`. Both architecture
/// baselines must consume the authenticated width-one guard and reach the same 128-bit early-exit
/// vector loop as the ordinary-index control above.
#[test]
fn g3_width_one_byte_accessor_reaches_counted_loop() {
    if x86_backend() {
        let ir = opt_ir_rooted(
            "g3-byte-all-zero-v2",
            COUNTED_BYTE_ALL_ZERO,
            V2,
            &["all_zero"],
        );
        assert!(ir.contains("vector.body"), "want an early-exit vector body:\n{ir}");
        assert!(ir.contains("<16 x i8>"), "want one 128-bit byte vector at v2:\n{ir}");
    } else if aarch64_backend() {
        let ir = emit_llvm_optimized(COUNTED_BYTE_ALL_ZERO, &["all_zero"]);
        assert!(ir.contains("vector.body"), "want an early-exit vector body:\n{ir}");
        assert!(
            ir.contains("<16 x i8>"),
            "want one 128-bit byte vector at the aarch64 baseline:\n{ir}"
        );
    }
}

/// Plan 475. LLVM makes a `switch` out of a list of characters, which has no vector.
const LISTS_OF_CHARACTERS: &str = r#"
Item { id: i64, on: bool }
fn mark(c: u8) -> bool = c == 123 as u8 || c == 125 as u8 || c == 91 as u8 || c == 44 as u8 || c == 58 as u8
fn letter(c: u8) -> bool = c >= 97 as u8 && c <= 122 as u8 || c >= 65 as u8 && c <= 90 as u8
fn digit(c: u8) -> bool = c >= 48 as u8 && c <= 57 as u8
fn by_lambda(text: slice<u8>) -> i64 = text.where(fn c { c == 32 as u8 || c == 9 as u8 || c == 10 as u8 || c == 13 as u8 }).count()
fn by_name(text: slice<u8>) -> i64 = text.where(mark).count()
fn by_field(items: slice<Item>) -> i64 = items.where(fn r { (r.id > 1 && r.id < 5) || (r.id > 7 && r.id < 9) || (r.id > 20 && r.id < 30) }).count()
fn by_calls(text: slice<u8>) -> i64 = text.where(fn c { letter(c) || digit(c) || c == 95 as u8 }).map(fn c { c as i64 }).sum()
fn by_local(text: slice<u8>, out o: slice<u8>) {
  text.map(fn c {
    hit := mark(c)
    if hit { 1 as u8 } else { 0 as u8 }
  }).map_into(o)
}
fn by_any(text: slice<u8>) -> bool = text.any(fn c { mark(c) || c == 34 as u8 })
fn by_sum(text: slice<u8>) -> i64 = text.where(mark).reduce(0, fn a, c { a + c as i64 })
fn by_array(text: slice<u8>) -> array<u8> = text.where(mark).to_array()
fn by_loop(text: slice<u8>) -> i64 {
  mut n := 0
  mut i := 0
  loop {
    if i >= text.len() { break }
    if mark(text[i]) { n = n * 3 + i }
    i = i + 1
  }
  return n
}
"#;

#[test]
fn a_list_of_characters_is_computed_where_a_pipeline_calls_it() {
    let roots = ["by_lambda", "by_name", "by_field", "by_calls", "by_local", "by_any", "by_sum", "by_array", "by_loop"];
    let ir = if x86_backend() {
        opt_ir_rooted("lists-of-characters", LISTS_OF_CHARACTERS, V2, &roots)
    } else if aarch64_backend() {
        emit_llvm_optimized(LISTS_OF_CHARACTERS, &roots)
    } else {
        return;
    };
    for root in &roots[..7] {
        let body = fn_body(&ir, root);
        // A block of known length needs no loop.
        let vectors = body.contains("vector.body") || body.contains("= load <16 x i8>");
        assert!(!body.contains("switch i") && vectors, "{root} is not vectorized:\n{body}");
    }
    // The end of the new array asks for the answer, so nothing branches on it.
    let body = fn_body(&ir, "by_array");
    assert!(!body.contains("switch i"), "by_array branches:\n{body}");
    // This one branches on it, and there the `switch` is the faster form, also where a pipeline shares the function.
    let body = fn_body(&ir, "by_loop");
    assert!(body.contains("switch i8"), "by_loop computes every comparison:\n{body}");
}

/// The largest and smallest of what a `where` keeps. LLVM knows no reduction if a branch or a choice stands behind
/// the operation, which it makes by itself out of a choice before `llvm.maximum`.
const LARGEST_KEPT: &str = r#"
Item { id: i64, score: f64, on: bool }
fn plain(xs: slice<f64>, k: f64) -> f64 = xs.where(fn x { x < k }).max()
fn small(xs: slice<f32>) -> f32 = xs.where(fn x { !x.is_nan() }).min()
fn mapped(xs: slice<f64>, k: f64) -> f64 = xs.where(fn x { x < k }).map(fn x { x * 3.0 }).max()
fn integers(xs: slice<i32>, k: i32) -> i32 = xs.where(fn x { x < k }).map(fn x { x * 3 }).max()
fn twice(xs: slice<i64>, k: i64) -> i64 = xs.where(fn x { x < k }).where(fn x { x % 2 == 0 }).min()
fn ranges(xs: slice<f64>) -> f64 = xs.where(fn x { x > 1.0 && x < 2.0 || x > 4.0 && x < 5.0 }).map(fn x { x + 1.0 }).min()
fn column(rows: soa<Item>) -> f64 = rows.score.where(fn x { x > 0.0 }).max()
"#;

#[test]
fn the_largest_of_what_is_kept_has_vectors() {
    let roots = ["plain", "small", "mapped", "integers", "twice", "ranges", "column"];
    let ir = if x86_backend() {
        opt_ir_rooted("largest-kept", LARGEST_KEPT, V2, &roots)
    } else if aarch64_backend() {
        emit_llvm_optimized(LARGEST_KEPT, &roots)
    } else {
        return;
    };
    for root in roots {
        let body = fn_body(&ir, root);
        assert!(body.contains("vector.body"), "{root} is not vectorized:\n{body}");
    }
}

/// Plan 480. A counter, or a sum of small numbers, of 64 bits for each element would leave two of them in a vector.
#[test]
fn a_block_is_counted_in_lanes_as_wide_as_its_elements() {
    let source = r#"
fn bytes(xs: slice<u8>) -> i64 = xs.where(fn x { x == 32 }).count()
fn floats(xs: slice<f32>) -> i64 = xs.where(fn x { x > 0.5 }).count()
fn sum(xs: slice<i8>) -> i64 = xs.map(fn x { x as i64 }).sum()
fn scaled(xs: slice<i16>) -> i64 = xs.map(fn x { (x as i64) * 3 - 7 }).sum()
fn products(xs: slice<u8>, ys: slice<u8>) -> i64 = zip(xs, ys).map(fn v { (v.0 as i64) * (v.1 as i64) }).sum()
fn reduced(xs: slice<u8>) -> i64 = xs.where(fn x { x > 3 }).reduce(9, fn a, x { a + x as i64 })
fn squares(xs: slice<i16>) -> i64 = xs.map(fn x { (x as i64) * (x as i64) }).sum()
fn main() -> i32 = 0
"#;
    let names = ["bytes", "floats", "sum", "scaled", "products", "reduced", "squares"];
    let ir = if x86_backend() {
        opt_ir_rooted("narrow-lanes", source, V2, &names)
    } else if aarch64_backend() {
        emit_llvm_optimized(source, &names)
    } else {
        return;
    };
    for (name, bits) in [("bytes", 8), ("floats", 32), ("sum", 16), ("scaled", 32), ("products", 32), ("reduced", 16), ("squares", 64)] {
        let body = fn_body(&ir, name);
        let sums: Vec<&str> = body.split("@llvm.vector.reduce.add.v").skip(1).filter_map(|call| call.split('(').next()).collect();
        assert!(!sums.is_empty() && sums.iter().all(|lanes| lanes.ends_with(&format!("i{bits}"))), "`{name}` {sums:?}:\n{body}");
    }
}

/// Loops which take several bytes or elements at a time. A step past the end cannot wrap, because
/// a view is shorter than `2^62` (plan 472), so the check of the loop covers those in its body.
const WIDE_STEPS: &str = r#"
fn stepped(raw: slice<u8>) -> i32 {
  mut total: i32 := 0
  mut i := 0
  loop {
    if i + 4 > raw.len() { break }
    total = total + raw.i32_le(i)
    i = i + 4
  }
  return total
}
fn unrolled(values: slice<i64>, seed: i64) -> i64 {
  mut total := seed
  mut i := 0
  loop {
    if i + 3 >= values.len() { break }
    total = total + values[i] + values[i + 1] + values[i + 2] + values[i + 3]
    i = i + 4
  }
  return total
}
fn borrowed(borrow text: str) -> i32 {
  raw := text.bytes()
  mut total: i32 := 0
  mut i := 0
  loop {
    if i + 4 > raw.len() { break }
    total = total + raw.i32_le(i)
    i = i + 4
  }
  return total
}
"#;

#[test]
fn wide_steps_need_only_the_check_of_the_loop() {
    let roots = ["stepped", "unrolled", "borrowed"];
    let ir = if x86_backend() {
        opt_ir_rooted("wide-steps", WIDE_STEPS, V2, &roots)
    } else if aarch64_backend() {
        emit_llvm_optimized(WIDE_STEPS, &roots)
    } else {
        return;
    };
    for root in roots {
        let body = fn_body(&ir, root);
        assert!(!body.contains("_fail("), "{root} keeps a check:\n{body}");
        // LLVM 23 joins the four additions of `unrolled` for x86-64 instead of its rounds.
        assert!(body.contains("vector.body") || body.contains("= load <"), "{root} is not vectorized:\n{body}");
    }
}
