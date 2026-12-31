//! Correctness net for the **adaptive total-order stable-sort fast paths** added to
//! `lower_array_sort` (doc-12 §4.1): (1) an early exit for ordered or strictly descending inputs, (2) an ordered
//! run-boundary straight-copy, and (3) delayed merge-only ping-buffer allocation. All three are
//! backend/MIR-only refinements — no source/API/sema change — so this file's job is to prove they
//! change *timing/allocation*, never *results*:
//!
//! - a differential/stability oracle asserts the sorted output is the **identical sequence** a
//!   reference stable sort produces, across every input state and structural size boundary;
//! - `sort_by_key` key evaluation count stays exactly `N` regardless of input orderedness;
//! - float/NaN keys are structurally excluded from the new paths (both behaviorally and via a MIR
//!   gate), because `!(right < left)` is not an ordering witness under NaN;
//! - the ping scratch is proven to sit behind the `len > 32` gate (MIR gate), and the decorate `keys`
//!   buffer is freed exactly once on the early-exit and `len <= 32` paths (no leak / double-free).
//!
//! The differential oracle is **self-contained**: it packs each element as `state_value * BIG +
//! input_index`. Sorting by `element / BIG` (= `state_value`) with a *correct, stable* sort is,
//! provably, exactly ascending element order — a stable sort orders equal keys by original index,
//! and the index is the low digits of the packed element. So "strictly ascending packed output" IS
//! "identical to the reference stable sequence": any miscompare or instability makes some adjacent
//! pair non-ascending. `BIG = 100_000 >` every index and state value used here, so the packing is
//! injective and `element / BIG` recovers the key exactly.

mod common;
use common::*;

/// The packing base — larger than every input index (< 20_000) and every state value (< 100_000)
/// used below, so `element / PACK` recovers the sort key and packed elements are all distinct.
const PACK: i64 = 100_000;

/// An Align expression (in terms of loop index `i`, with `{n}` substituted) producing the *key*
/// value for input state `state` at position `i`. The differential oracle packs this as
/// `(key) * PACK + i`, so the key carries the state's orderedness and `i` is the stability tag.
fn state_key_expr(state: &str, n: usize) -> String {
    match state {
        // Already sorted ascending by key.
        "sorted" => "i".to_string(),
        // Strictly descending by key triggers the full reversal after decoration.
        "reverse" => format!("{n} - 1 - i"),
        // Uniform pseudo-random (a pure index hash — deterministic, no carried state, no literals).
        "random" => "(i * 2654435761 + 1013904223) % 100000".to_string(),
        // ≤ 16 distinct keys → heavy ties, the strongest stability stress.
        "lowcard" => "(i * 2654435761 + 1013904223) % 16".to_string(),
        // Sorted except the final two positions are swapped (a single tail swap). n >= 2 only.
        "tailswap" => format!("if i == {n} - 2 {{ {n} - 1 }} else {{ if i == {n} - 1 {{ {n} - 2 }} else {{ i }} }}"),
        // Sorted except every 100th adjacent pair is swapped (~1% adjacent swaps). n >= 2 only.
        "onepct" => format!(
            "if i % 100 == 0 {{ if i + 1 < {n} {{ i + 1 }} else {{ i }} }} else {{ if i % 100 == 1 {{ i - 1 }} else {{ i }} }}"
        ),
        other => panic!("unknown state {other}"),
    }
}

/// Build a program that fills an `array<i64>` of length `n` with `(state_key) * PACK + i`,
/// `sort_by_key`s by `element / PACK`, and returns 1 iff the sorted packed elements are **strictly
/// ascending** — i.e. the sort produced the unique reference *stable* sequence. Returns 0 on any
/// out-of-order (or non-strict, i.e. unstable) adjacent pair.
fn stability_oracle_program(n: usize, state: &str) -> String {
    let key = state_key_expr(state, n);
    format!(
        "fn keyf(e: i64) -> i64 = e / {PACK}\n\
        fn main() -> i32 {{\n\
        \x20 mut b: array_builder<i64> := array_builder()\n\
        \x20 mut i := 0\n\
        \x20 loop {{ if i >= {n} {{ break 0 }}; b.push(({key}) * {PACK} + i); i = i + 1 }}\n\
        \x20 ys := b.build().sort_by_key(keyf)\n\
        \x20 mut ok := 1\n\
        \x20 mut j := 0\n\
        \x20 loop {{\n\
        \x20   if j + 1 >= {n} {{ break 0 }}\n\
        \x20   if ys[j] >= ys[j+1] {{ ok = 0 }}\n\
        \x20   j = j + 1\n\
        \x20 }}\n\
        \x20 return ok\n\
        }}\n"
    )
}

fn run_oracle(name: &str, n: usize, state: &str) {
    let src = stability_oracle_program(n, state);
    let out = build_and_run(name, &src);
    assert_eq!(
        out.status.code(),
        Some(1),
        "adaptive sort produced a non-reference-stable sequence for state={state} n={n}; stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// (1) Differential/stability oracle across every input state, at two sizes that exercise the
/// insertion base case (1024 straddles many merge passes) and the large merge path (20000).
#[test]
fn differential_stable_sequence_across_all_states() {
    if !backend_available() {
        return;
    }
    for &n in &[1024usize, 20000] {
        for state in ["sorted", "reverse", "random", "lowcard", "tailswap", "onepct"] {
            run_oracle(&format!("adap-diff-{state}-{n}"), n, state);
        }
    }
}

/// (2) Size matrix crossing every structural boundary of the sort: empty / single / the base-case
/// ⇄ merge threshold (32) and its multiples ±1, plus 1024 and 20000. Run under a nearly-sorted
/// state (tailswap, exercises the ordered-boundary straight-copy) and a fully random state
/// (exercises the comparison merge) — both must yield the reference stable sequence.
#[test]
fn size_matrix_boundaries() {
    if !backend_available() {
        return;
    }
    let sizes = [0usize, 1, 2, 31, 32, 33, 63, 64, 65, 127, 128, 129, 1024, 20000];
    for &n in &sizes {
        run_oracle(&format!("adap-size-rand-{n}"), n, "random");
        // tailswap needs n >= 2 (it references position n-2); n < 2 is already covered by "random".
        if n >= 2 {
            run_oracle(&format!("adap-size-tail-{n}"), n, "tailswap");
        }
        // sorted state at every size drives the whole-input ordered early exit.
        run_oracle(&format!("adap-size-sorted-{n}"), n, "sorted");
    }
}

/// A plain `sort()` (identity key) differential: sorted output is non-decreasing and preserves the
/// multiset (its sum). For a scalar multiset the sorted sequence is unique, so this is also an
/// identical-sequence check. Covers the same boundary sizes for the non-keyed path: the runtime's
/// for `i64`, the merge without shortcuts for `f64`.
fn plain_sort_program(element: &str, n: usize, key_expr: &str) -> String {
    format!(
        "fn main() -> i32 {{\n\
        \x20 mut b: array_builder<{element}> := array_builder()\n\
        \x20 mut i := 0\n\
        \x20 mut before := 0 as {element}\n\
        \x20 loop {{ if i >= {n} {{ break 0 }}; v := ({key_expr}) as {element}; before = before + v; b.push(v); i = i + 1 }}\n\
        \x20 ys := b.build().sort()\n\
        \x20 mut ok := 1\n\
        \x20 mut after := 0 as {element}\n\
        \x20 mut j := 0\n\
        \x20 loop {{\n\
        \x20   if j >= {n} {{ break 0 }}\n\
        \x20   after = after + ys[j]\n\
        \x20   if j + 1 < {n} {{ if ys[j] > ys[j+1] {{ ok = 0 }} }}\n\
        \x20   j = j + 1\n\
        \x20 }}\n\
        \x20 if before != after {{ ok = 0 }}\n\
        \x20 return ok\n\
        }}\n"
    )
}

#[test]
fn plain_sort_size_matrix() {
    if !backend_available() {
        return;
    }
    let sizes = [0usize, 1, 2, 31, 32, 33, 63, 64, 65, 127, 128, 129, 1024, 20000];
    for &n in &sizes {
        // random + already-sorted (early exit) + strictly descending input orderings.
        for (tag, expr) in [
            ("rand", "(i * 2654435761 + 1013904223) % 100000".to_string()),
            ("sorted", "i".to_string()),
            ("rev", format!("{n} - 1 - i")),
        ] {
            for element in ["i64", "f64"] {
                let src = plain_sort_program(element, n, &expr);
                let out = build_and_run(&format!("adap-plain-{element}-{tag}-{n}"), &src);
                assert_eq!(
                    out.status.code(),
                    Some(1),
                    "plain sort of {element} failed for {tag} n={n}; stderr: {}",
                    String::from_utf8_lossy(&out.stderr)
                );
            }
        }
    }
}

/// (3) `str` keys (byte-lexicographic total order — a `KeyOrder::Total` key, so the adaptive paths
/// are active) through the boundary sizes and input states. Reuses the packed strictly-ascending
/// oracle: each element is `rank_state(i) * PACK + i` where `rank_state ∈ {0,1,2}` (heavy ties), and
/// the key is a string whose byte order matches the rank (`"aaa" < "mmm" < "zzz"`). A correct stable
/// str-key sort therefore yields strictly ascending packed elements — miscompare or instability
/// breaks it. The `sorted` state pre-sorts the keys (str early-exit); `reverse` forces every merge.
fn str_key_program(n: usize, rank_state: &str) -> String {
    let rank = match rank_state {
        // Keys already ascending → drives the whole-input ordered early exit on a str column.
        "sorted" => format!("(i * 3) / {n}"),
        // Keys scattered across the 3 values.
        "random" => "(i * 2654435761 + 1013904223) % 3".to_string(),
        // Keys strictly descending in blocks → the near-worst case (all comparison merges).
        "reverse" => format!("2 - (i * 3) / {n}"),
        other => panic!("unknown rank state {other}"),
    };
    format!(
        "fn keyf(e: i64) -> str = if e / {PACK} == 0 {{ \"aaa\" }} else {{ if e / {PACK} == 1 {{ \"mmm\" }} else {{ \"zzz\" }} }}\n\
        fn main() -> i32 {{\n\
        \x20 mut b: array_builder<i64> := array_builder()\n\
        \x20 mut i := 0\n\
        \x20 loop {{ if i >= {n} {{ break 0 }}; b.push(({rank}) * {PACK} + i); i = i + 1 }}\n\
        \x20 ys := b.build().sort_by_key(keyf)\n\
        \x20 mut ok := 1\n\
        \x20 mut j := 0\n\
        \x20 loop {{\n\
        \x20   if j + 1 >= {n} {{ break 0 }}\n\
        \x20   if ys[j] >= ys[j+1] {{ ok = 0 }}\n\
        \x20   j = j + 1\n\
        \x20 }}\n\
        \x20 return ok\n\
        }}\n"
    )
}

#[test]
fn str_key_boundary_sizes_and_states() {
    if !backend_available() {
        return;
    }
    for &n in &[2usize, 31, 32, 33, 64, 90, 129, 1024] {
        for state in ["sorted", "random", "reverse"] {
            let src = str_key_program(n, state);
            let out = build_and_run(&format!("adap-str-{state}-{n}"), &src);
            assert_eq!(
                out.status.code(),
                Some(1),
                "str-key sort failed for state={state} n={n}; stderr: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
}

/// (4) `sort_by_key` key evaluation count is pinned to exactly `N` (one decorate call per element)
/// regardless of input orderedness — the adaptive early exit runs *after* decoration, so it never
/// changes how many times the key function is called. The key prints one line per call; we count
/// them. Tested for fully-sorted (early-exit hit), a tail swap, and a random input.
#[test]
fn impure_key_evaluation_count_is_exactly_n() {
    if !backend_available() {
        return;
    }
    let n = 200usize; // > 32 so the merge path is live for the tail-swap/random cases
    for (tag, expr) in [
        ("sorted", "i".to_string()),
        ("tailswap", format!("if i == {n} - 2 {{ {n} - 1 }} else {{ if i == {n} - 1 {{ {n} - 2 }} else {{ i }} }}")),
        ("random", "(i * 2654435761 + 1013904223) % 100000".to_string()),
    ] {
        // The key prints "K" once per invocation, then returns the value unchanged. Exactly N prints
        // ⇒ exactly N key evaluations. A final sentinel line ("S") bounds the output.
        let src = format!(
            "fn keyf(x: i64) -> i64 {{\n  print(7)\n  return x\n}}\n\
            fn main() -> Result<(), Error> {{\n\
            \x20 mut b: array_builder<i64> := array_builder()\n\
            \x20 mut i := 0\n\
            \x20 loop {{ if i >= {n} {{ break 0 }}; b.push({expr}); i = i + 1 }}\n\
            \x20 ys := b.build().sort_by_key(keyf)\n\
            \x20 print(ys[0])\n\
            \x20 return Ok(())\n\
            }}\n"
        );
        let out = build_and_run(&format!("adap-keycount-{tag}"), &src);
        assert_eq!(out.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        let stdout = String::from_utf8_lossy(&out.stdout);
        let key_calls = stdout.lines().filter(|l| *l == "7").count();
        assert_eq!(
            key_calls, n,
            "expected exactly {n} key evaluations for state={tag}, got {key_calls}\n{stdout}"
        );
    }
}

/// (5a) Plain floats with a duplicate and a keyed merge with a leading NaN.
#[test]
fn float_and_nan_sort_behaves_like_merge() {
    if !backend_available() {
        return;
    }
    let src = "fn main() -> Result<(), Error> {\n\
        \x20 xs := [3.5, 1.5, 2.5, 1.5, 4.5]\n\
        \x20 ys := xs.sort()\n\
        \x20 print(ys[0])\n\
        \x20 print(ys[1])\n\
        \x20 print(ys[2])\n\
        \x20 print(ys[3])\n\
        \x20 print(ys[4])\n\
        \x20 return Ok(())\n\
        }\n";
    let out = build_and_run("adap-float-plain", src);
    assert_eq!(out.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1.5\n1.5\n2.5\n3.5\n4.5\n");

    // A leading NaN stays first because no right head is strictly less.
    // The descending remainder crosses three passes and an incomplete run.
    let key_src = r#"
fn kf(x: i64) -> f64 = if x == 0 { 0.0 / 0.0 } else { x as f64 }
fn main() -> i32 {
  mut b: array_builder<i64> := array_builder()
  b.push(0)
  mut i := 128
  loop {
    if i == 0 { break }
    b.push(i)
    i = i - 1
  }
  s := b.build().sort_by_key(kf)
  if s.len() != 129 { return 1 }
  loop {
    if i == s.len() { break }
    if s[i] != i { return 2 }
    i = i + 1
  }
  return 0
}
"#;
    let kout = build_and_run("adap-float-key", key_src);
    assert_eq!(kout.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&kout.stderr));
}

/// (5b) Structural MIR gate: the adaptive ordered-run blocks (whose only boolean-negate `!` comes
/// from the `!(right < left)` boundary test) are PRESENT for an int-key sort and ABSENT for an
/// otherwise-identical float-key sort. Uses the emitted-MIR text inspection style used elsewhere.
#[test]
fn mir_gate_adaptive_blocks_int_present_float_absent() {
    let mut sm = SourceMap::new();

    let int_src = "pub fn f(xs: array<i64>) -> array<i64> = xs.sort_by_key(fn x { 0 - x })\n";
    let int_mir = lower_to_mir(&check(&mut sm, "int_sort", int_src).hir);
    let int_text = align_mir::print::program_to_string(&int_mir);
    assert!(
        int_text.contains("= !"),
        "int-key sort MIR must contain the adaptive boundary negate (`= !`):\n{int_text}"
    );
    // The boundary check is width-gated (the w64 shape): it runs only for run pairs >= 64 wide, so a
    // `>= 64_i64` width compare must be present for an int-key sort.
    assert!(
        int_text.contains(">= 64_i64"),
        "int-key sort MIR must width-gate the boundary check (`>= 64_i64`):\n{int_text}"
    );

    let float_src = "pub fn f(xs: array<f64>) -> array<f64> = xs.sort_by_key(fn x { 0.0 - x })\n";
    let float_mir = lower_to_mir(&check(&mut sm, "float_sort", float_src).hir);
    let float_text = align_mir::print::program_to_string(&float_mir);
    assert!(
        !float_text.contains("= !"),
        "float-key sort MIR must NOT contain the adaptive boundary negate (partial order):\n{float_text}"
    );
}

/// (6a) Scratch-gate MIR structural check: the ping-buffer `HeapAllocBuf` (the `tmp`/`ktmp` element
/// scratch) does not appear before the `len > 32` merge gate. For a plain `sort()` of floats the only two
/// element heap allocations are the materialize buffer (before the gate) and the ping buffer
/// (after) — so we assert the gate text sits between them.
#[test]
fn mir_gate_ping_scratch_behind_len_gate() {
    let mut sm = SourceMap::new();
    let src = "pub fn f(xs: array<f64>) -> array<f64> = xs.sort()\n";
    let mir = lower_to_mir(&check(&mut sm, "gate_sort", src).hir);
    let text = align_mir::print::program_to_string(&mir);

    let gate = text.find("> 32_i64").expect("the `len > 32` merge gate must be emitted");
    let allocs: Vec<usize> = text.match_indices("heap_alloc").map(|(i, _)| i).collect();
    assert!(allocs.len() >= 2, "expected materialize + ping heap allocations:\n{text}");
    // The materialize allocation precedes the gate…
    assert!(
        allocs[0] < gate,
        "the materialize allocation must precede the len-gate:\n{text}"
    );
    // …and the ping-buffer allocation follows it (no ping scratch for len <= 32).
    assert!(
        *allocs.last().unwrap() > gate,
        "the ping-buffer allocation must sit behind the len>32 gate:\n{text}"
    );
}

/// `sort()` of whole numbers and characters is one call for each type, without memory of the program but the
/// result. `runtime/sort_ints.rs` owns the ways to sort. Here every type meets its own function: a wrong width
/// or sign would leave the values out of order or lose one.
#[test]
fn whole_numbers_and_characters_are_sorted_by_the_runtime() {
    let types = ["i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "char"];
    let mut source = String::new();
    let mut main = String::from("fn main() -> i32 {\n");
    for ty in types {
        let value = if ty == "char" { "(x & 0x7fff) as char".to_string() } else { format!("x as {ty}") };
        source += &format!(
            "fn make_{ty}(x: i64) -> {ty} = {value}\n\
             pub fn sort_{ty}(xs: slice<i64>) -> array<{ty}> = xs.map(make_{ty}).sort()\n\
             fn check_{ty}(xs: slice<i64>) -> bool {{\n\
             \x20 ys := sort_{ty}(xs)\n\
             \x20 mut sum := 0\n\
             \x20 mut i := 0\n\
             \x20 loop {{\n\
             \x20   if i >= ys.len() {{ break }}\n\
             \x20   if i > 0 {{ if ys[i] < ys[i - 1] {{ return false }} }}\n\
             \x20   sum = sum + (ys[i] as i64)\n\
             \x20   i = i + 1\n\
             \x20 }}\n\
             \x20 return ys.len() == xs.len() && sum == xs.map(fn x {{ make_{ty}(x) as i64 }}).sum()\n\
             }}\n"
        );
        main += &format!("  if !check_{ty}(xs) {{ print(\"{ty}\"); print(n); return 1 }}\n");
    }
    main = main.replace(
        "fn main() -> i32 {\n",
        "fn main() -> i32 {\n  mut n := 0\n  loop {\n    if n > 3000 { break }\n    if check_all(n) != 0 { return 1 }\n    n = n + n / 2 + 1\n  }\n  return 0\n}\n\
         fn check_all(n: i64) -> i32 {\n  mut b: array_builder<i64> := array_builder()\n  mut h := 1\n  mut i := 0\n  loop {\n    if i >= n { break }\n    h = (h ^ (h >> 17)) * 6364136223846793005 + 1442695040888963407\n    b.push(h ^ (h >> 32))\n    i = i + 1\n  }\n  xs := b.build()\n",
    ) + "  return 0\n}\n";
    source += &main;

    let mut sm = SourceMap::new();
    let mir = align_mir::print::program_to_string(&lower_to_mir(&check(&mut sm, "runtime_sorts", &source).hir));
    for ty in types {
        let key = if ty == "char" { "u32" } else { ty };
        let body = mir.split_once(&format!("fn sort_{ty}(")).expect(ty).1.split_once("\n}").expect(ty).0;
        assert!(body.contains(&format!("call runtime sort_{key}(")), "{ty}:\n{body}");
        assert_eq!(body.matches("heap_alloc").count(), 1, "{ty}:\n{body}");
    }
    if backend_available() {
        let out = build_and_run("runtime-sorts", &source);
        assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
}

/// A float key excludes the ordered-run shortcut. Only the final odd pass can
/// copy a column at unchanged indices, and the key column must never be copied back.
#[test]
fn merge_compares_both_key_columns_and_copies_back_only_elements() {
    use align_mir::{Operand::Value, Rvalue, Stmt};
    use align_sema::Ty;

    let src = "fn key(x: i32) -> f64 = x as f64\n\
        pub fn f(xs: array<i32>) -> array<i32> = xs.sort_by_key(key)\n";
    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, "merge_columns", src).hir);
    let mut compared = std::collections::BTreeSet::new();
    let mut copies = Vec::new();
    for f in &mir.fns {
        for block in &f.blocks {
            let mut key_reads = std::collections::BTreeSet::new();
            for stmt in &block.stmts {
                let Stmt::Let(v, Rvalue::SliceIndex(Value(column), Value(index))) = stmt else {
                    continue;
                };
                let ty = f.value_tys[*v as usize];
                // A merge comparison reads two heads from the same key column.
                if matches!(ty, Ty::Float(_)) && !key_reads.insert(*column) {
                    compared.insert(*column);
                }
                if block.stmts.iter().any(|s| {
                    matches!(s, Stmt::PtrStore(_, Value(i), Value(x)) if i == index && x == v)
                }) {
                    copies.push(ty);
                }
            }
        }
    }
    assert_eq!(compared.len(), 2, "merge must read decorated and scratch keys");
    assert!(matches!(copies.as_slice(), [Ty::Int(_)]), "{copies:?}");
}

/// (7) Leak / double-free: the `sort_by_key` decorate `keys` buffer must be freed exactly once on
/// every post-decorate exit — including the whole-input early-exit path and the `len <= 32` path
/// (which allocate no ping buffers). `.sort_by_key(neg).sum()` outside an arena consumes the sorted
/// array as a heap temporary; a double free aborts, a use-after-free corrupts the sum.
#[test]
fn early_exit_and_small_paths_free_keys_once() {
    if !backend_available() {
        return;
    }
    // Early-exit path: input already ascending in key(neg) (i.e. x descending) → the ordered
    // precheck returns before any ping allocation; `keys` freed once. sum = 15.
    let early = "fn neg(x: i64) -> i64 = -x\n\
        fn main() -> Result<(), Error> {\n\
        \x20 print([5, 4, 3, 2, 1].sort_by_key(neg).sum())\n\
        \x20 return Ok(())\n\
        }\n";
    let out = build_and_run("adap-leak-early", early);
    assert_eq!(out.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "15\n");

    // len <= 32 path: small, not pre-sorted → insertion sort, no ping buffer; `keys` freed once.
    let small = "fn neg(x: i64) -> i64 = -x\n\
        fn main() -> Result<(), Error> {\n\
        \x20 print([3, 1, 2].sort_by_key(neg).sum())\n\
        \x20 return Ok(())\n\
        }\n";
    let sout = build_and_run("adap-leak-small", small);
    assert_eq!(sout.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&sout.stderr));
    assert_eq!(String::from_utf8_lossy(&sout.stdout), "6\n");

    // Large-n merge path (len > 32): keys + tmp + ktmp all allocated and freed once each. All
    // elements equal (7), so sum = 7 * n regardless of order — a double free aborts (nonzero exit).
    let n = 5000usize;
    let big = format!(
        "fn neg(x: i64) -> i64 = -x\n\
        fn main() -> Result<(), Error> {{\n\
        \x20 mut b: array_builder<i64> := array_builder()\n\
        \x20 mut i := 0\n\
        \x20 loop {{ if i >= {n} {{ break 0 }}; b.push(7); i = i + 1 }}\n\
        \x20 print(b.build().sort_by_key(neg).sum())\n\
        \x20 return Ok(())\n\
        }}\n"
    );
    let bout = build_and_run("adap-leak-big", &big);
    assert_eq!(bout.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&bout.stderr));
    assert_eq!(String::from_utf8_lossy(&bout.stdout), format!("{}\n", 7 * n));
}

/// Empty and singleton materializations still obey the key-call contract, including after
/// filtering. Exercise both total-order and float keys and a captured key in one native owner.
#[test]
fn tiny_key_evaluation_preserves_survivor_order() {
    if !backend_available() {
        return;
    }
    let mut src = String::from("fn integer(x: i64) -> i64 { print(x)\n return -x }\nfn floating(x: i64) -> f64 { print(x)\n return 0.0 }\nfn text(x: i64) -> str { print(x)\n return \"key\" }\nfn main() -> i32 {\n offset := 100\n");
    let mut expected = String::new();
    for (key_id, key) in ["integer", "floating", "text", "fn x { print(x + offset)\n x }"].iter().enumerate() {
        for (case, pipeline, values) in [
            ("empty", "[3, 1, 2].where(fn x { false })", vec![]),
            ("singleton", "[3]", vec![3]),
            ("filtered", "[3, 1, 2].where(fn x { x == 1 })", vec![1]),
            ("pair", "[3, 1, 2].where(fn x { x != 2 })", vec![3, 1]),
        ] {
            let label = format!("{key_id}-{case}");
            src.push_str(&format!(" print(\"{label}\")\n s_{key_id}_{case} := {pipeline}.sort_by_key({key})\n print(s_{key_id}_{case}.sum())\n"));
            expected.push_str(&format!("{label}\n"));
            for value in &values {
                expected.push_str(&format!("{}\n", value + if key_id == 3 { 100 } else { 0 }));
            }
            expected.push_str(&format!("{}\n", values.iter().sum::<i64>()));
        }
    }
    src.push_str(" return 0\n}\n");
    let out = run_tiny_sort_keys(&src);
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected);
}

fn run_tiny_sort_keys(src: &str) -> std::process::Output {
    let executable = build_exe("tiny-sort-keys", src);
    let mut command = std::process::Command::new(&executable.exe);
    command.stdout(std::process::Stdio::piped());
    command.stderr(std::process::Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = SortChild(Some(command.spawn().expect("spawn tiny sort")));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        assert!(std::time::Instant::now() < deadline, "tiny sort exceeded child deadline");
        match child.0.as_mut().expect("owned child").try_wait() {
            Ok(Some(_)) => {
                // This fixture produces less than one pipe buffer and starts no descendants.
                // The process has exited, so draining its two pipes cannot wait for execution.
                return child.0.take().expect("exited child").wait_with_output().expect("read output");
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(5)),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => panic!("poll tiny sort: {error}"),
        }
    }
}

struct SortChild(Option<std::process::Child>);
impl Drop for SortChild {
    fn drop(&mut self) {
        if let Some(child) = self.0.as_mut() {
            #[cfg(unix)]
            if let Ok(pid) = i32::try_from(child.id()) {
                unsafe { libc::kill(-pid, libc::SIGKILL); }
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
