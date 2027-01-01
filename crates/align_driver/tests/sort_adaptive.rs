//! `sort()` and `sort_by_key` give what a stable sort gives, for input in any order, of every length around the
//! thresholds, and every type of key. The runtime sorts (`sort_ints.rs`, `sort_texts.rs`, `sort_keys.rs` own its ways);
//! here are the types, what the program hands over, how often a key is computed and what is freed.
//!
//! The oracle is **self-contained**: it packs each element as `state_value * BIG +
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
        "the sort produced a non-reference-stable sequence for state={state} n={n}; stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// (1) Every state of the input, at two sizes.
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

/// (2) Sizes around the thresholds, in order, nearly so, and in none.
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
        run_oracle(&format!("adap-size-sorted-{n}"), n, "sorted");
    }
}

/// A plain `sort()` (identity key) differential: sorted output is non-decreasing and preserves the
/// multiset (its sum). For a scalar multiset the sorted sequence is unique, so this is also an
/// identical-sequence check. Covers the same boundary sizes for the non-keyed path: the runtime's
/// for `i64` and for `f64`.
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
        // In no order, in order, and falling.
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

/// (3) `str` keys through the sizes and states. Reuses the packed strictly-ascending
/// oracle: each element is `rank_state(i) * PACK + i` where `rank_state ∈ {0,1,2}` (heavy ties), and
/// the key is a string whose byte order matches the rank (`"aaa" < "mmm" < "zzz"`). A correct stable
/// str-key sort therefore yields strictly ascending packed elements — miscompare or instability
/// breaks it.
fn str_key_program(n: usize, rank_state: &str) -> String {
    let rank = match rank_state {
        // Keys in order.
        "sorted" => format!("(i * 3) / {n}"),
        // Keys scattered across the 3 values.
        "random" => "(i * 2654435761 + 1013904223) % 3".to_string(),
        // Keys which fall in blocks.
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
/// regardless of input orderedness. The key prints one line per call; we count
/// them. Tested for fully-sorted, a tail swap, and a random input.
#[test]
fn impure_key_evaluation_count_is_exactly_n() {
    if !backend_available() {
        return;
    }
    let n = 200usize;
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

/// Each type of key meets the function of the runtime for it, wide enough for all its values: `sort_by_key` gives what
/// the fixed procedure of `sort_by` gives with the same keys, which compares them in the program. That holds for NaN too,
/// which stands before and behind nothing. `1 / one()` may stop the program, so no other procedure stands in (plan 482).
#[test]
fn elements_are_sorted_by_keys_of_every_type() {
    let i64_max = i64::MAX;
    // The elements are numbers with something in their lowest and highest bits.
    let keys = [
        ("i8", "sort_by_int", "x as i8".to_string()),
        ("i16", "sort_by_int", "x as i16".to_string()),
        ("i32", "sort_by_int", "x as i32".to_string()),
        ("i64", "sort_by_int", format!("if x % 5 == 0 {{ x * 7 }} else {{ if x % 5 == 1 {{ -{i64_max} - 1 + x % 3 }} else {{ {i64_max} - x % 3 }} }}")),
        ("u8", "sort_by_int", "x as u8".to_string()),
        ("u16", "sort_by_int", "x as u16".to_string()),
        ("u32", "sort_by_int", "x as u32".to_string()),
        ("u64", "sort_by_int", "(x * 4611686018427387) as u64".to_string()),
        ("char", "sort_by_int", "if x % 4 == 0 { 'a' } else { if x % 4 == 1 { '\u{1F600}' } else { if x % 4 == 2 { '\u{3042}' } else { 'z' } } }".to_string()),
        ("f32", "sort_by_float", "if x % 7 == 0 { 0.0 / 0.0 } else { (x % 50) as f32 / 3.0 }".to_string()),
        ("f64", "sort_by_float", "if x % 90 == 0 { 0.0 / 0.0 } else { if x % 5 == 0 { -0.0 } else { (x % 50) as f64 / 3.0 - 5.0 } }".to_string()),
        ("str", "sort_by_text", "if x % 3 == 0 { \"\" } else { if x % 3 == 1 { \"the same beginning, one\" } else { \"the same beginning, other\" } }".to_string()),
        ("string", "sort_by_text", "{ t := template \"{x % 100}\"\n t.clone() }".to_string()),
    ];
    let mut source = String::from("fn one() -> i64 = 1\nWide { x: i64, a: i64, b: i64 }\nSmall { x: i32, y: i8 }\n");
    let mut checks = String::new();
    for (ty, _, key) in &keys {
        let less = |x: &str| if *ty == "string" { format!("{{ s := key_{ty}(a{x})\n t := key_{ty}(b{x})\n s < t }}") } else { format!("{{ key_{ty}(a{x}) < key_{ty}(b{x}) && 1 / one() == 1 }}") };
        source.push_str(&format!(
            "fn key_{ty}(x: i64) -> {ty} = {key}\n\
             pub fn by_{ty}(xs: slice<i64>) -> array<i64> = xs.sort_by_key(key_{ty})\n\
             fn check_{ty}(xs: slice<i64>) -> bool {{\n\
             \x20 ys := by_{ty}(xs)\n\
             \x20 zs := xs.sort_by(fn a, b {plain})\n\
             \x20 vs := xs.map(fn x {{ Wide {{ x: x, a: x + 1, b: x + 2 }} }}).sort_by_key(fn v {{ key_{ty}(v.x) }})\n\
             \x20 ws := xs.map(fn x {{ Small {{ x: x as i32, y: x as i8 }} }}).sort_by_key(fn w {{ key_{ty}(w.x as i64) }})\n\
             \x20 mut i := 0\n\
             \x20 loop {{\n\
             \x20   if i == zs.len() {{ break }}\n\
             \x20   if ys[i] != zs[i] || vs[i].x != zs[i] || vs[i].a != zs[i] + 1 || vs[i].b != zs[i] + 2 {{ return false }}\n\
             \x20   if ws[i].x as i64 != zs[i] || ws[i].y != zs[i] as i8 {{ return false }}\n\
             \x20   i = i + 1\n\
             \x20 }}\n\
             \x20 return ys.len() == xs.len() && vs.len() == xs.len() && ws.len() == xs.len()\n\
             }}\n",
            plain = less(""),
        ));
        checks.push_str(&format!("  if !check_{ty}(xs) {{ print(\"{ty}\")\n    return 1 }}\n"));
    }
    source.push_str(&format!(
        "fn check_all(n: i64) -> i32 {{\n  mut b: array_builder<i64> := array_builder()\n  mut h := 1\n  mut i := 0\n  loop {{\n\
         \x20   if i == n {{ break }}\n    h = (h * 1103515245 + 12345) % 2147483648\n    b.push(h / 7 - 100000000)\n    i = i + 1\n  }}\n\
         \x20 ys := b.build()\n  xs := ys[..]\n{checks}  return 0\n}}\n\
         fn main() -> i32 {{\n  mut n := 0\n  loop {{\n    if n > 3000 {{ break }}\n    if check_all(n) != 0 {{ return 1 }}\n    n = n * 3 / 2 + 1\n  }}\n  return 0\n}}\n",
    ));
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "keyed", &source);
    assert!(!checked.diags.has_errors(), "{}", align_driver::format_diagnostics(&sm, &checked.diags));
    let mir = align_mir::print::program_to_string(&lower_to_mir(&checked.hir));
    for (ty, function, _) in &keys {
        let body = mir.split_once(&format!("fn by_{ty}(")).expect(ty).1.split_once("\n}").expect(ty).0;
        assert_eq!(body.matches(&format!("call runtime {function}(")).count(), 1, "{ty}:\n{body}");
        // The result, the keys, and what owns their bytes.
        assert_eq!(body.matches("heap_alloc").count(), 2 + usize::from(*ty == "string"), "{ty}:\n{body}");
    }
    if backend_available() {
        let out = build_and_run("runtime-sorts-by-keys", &source);
        assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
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

/// (7) Leak / double-free: the keys are freed exactly once. `.sort_by_key(neg).sum()` outside an arena consumes the
/// sorted array as a heap temporary; a double free aborts, a use-after-free corrupts the sum.
#[test]
fn keys_are_freed_once() {
    if !backend_available() {
        return;
    }
    // In order already.
    let early = "fn neg(x: i64) -> i64 = -x\n\
        fn main() -> Result<(), Error> {\n\
        \x20 print([5, 4, 3, 2, 1].sort_by_key(neg).sum())\n\
        \x20 return Ok(())\n\
        }\n";
    let out = build_and_run("adap-leak-early", early);
    assert_eq!(out.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "15\n");

    // Few elements.
    let small = "fn neg(x: i64) -> i64 = -x\n\
        fn main() -> Result<(), Error> {\n\
        \x20 print([3, 1, 2].sort_by_key(neg).sum())\n\
        \x20 return Ok(())\n\
        }\n";
    let sout = build_and_run("adap-leak-small", small);
    assert_eq!(sout.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&sout.stderr));
    assert_eq!(String::from_utf8_lossy(&sout.stdout), "6\n");

    // Many. All are equal (7), so the sum is 7 * n regardless of order.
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
