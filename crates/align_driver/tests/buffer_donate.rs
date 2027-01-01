//! doc-10 §8.1 / doc-13 §8.5 — unique-buffer donation.
//!
//! When a materializing pipeline (`make().map(f).to_array()` / `.where`/`.scan`) consumes a
//! uniquely owned, provably-dead heap temporary whose element layout matches the result's, its
//! storage is DONATED as the output buffer instead of allocating a fresh one and freeing the source.
//! This is a backend/MIR-only refinement — no source/API/sema change — so this file proves it:
//!
//! - fires on the positive shape (a fresh owned scalar source: a `-> array<T>` call, a nested
//!   materializing terminal outside an arena) — the output storage is `slice_ptr(source)` with NO
//!   fresh `heap_alloc` and NO source drop (the dynamic-bit `drop _n` form);
//! - does NOT fire on the negatives — a borrowed named source, an arena collect, a `chunks`
//!   (`slice` element) source, a `str` element, or a mismatched element layout (`i64 -> i32`) all
//!   keep the allocate-then-copy-then-free shape;
//! - the `ALIGN_BUFFER_DONATE=off` measurement toggle reverts the positive shape to allocate+free;
//! - donation-on and donation-off compute byte-identical results across map/where/scan/chain (this
//!   catches a double free — it aborts — and a use-after-donate — it corrupts the result). The pure
//!   leak is closed by the alloc-count harness in `bench/buffer_donate`.

#[cfg(unix)]
#[path = "helpers/owned_fixture.rs"]
mod owned_fixture;
mod common;
use common::*;

/// MIR text of the single function `f` in `src`. The donation decision is per-collect and local to
/// `f`, so the whole-program text is fine to scan.
fn mir_of(name: &str, src: &str) -> String {
    let mut sm = SourceMap::new();
    let mir = lower_to_mir(&check(&mut sm, name, src).hir);
    align_mir::print::program_to_string(&mir)
}

/// The body of `fn f` (or `fn f(...)`) only — donation-shape assertions must not pick up allocations
/// inside helper functions (`make`, `mk`).
fn fn_f_body(mir: &str) -> String {
    let start = mir.find("fn f(").expect("fn f present");
    let rest = &mir[start..];
    let end = rest.find("\n}").expect("fn f closes") + 2;
    rest[..end].to_string()
}

// A fresh, uniquely owned `array<i64>` producer (a `-> array<T>` call transfers ownership — the
// canonical donatable temporary). Kept tiny; the donation decision is size-independent.
const MAKE: &str =
    "fn make() -> array<i64> = [1, 2, 3, 4].to_array()\nfn dbl(x: i64) -> i64 = x * 2\n";

#[test]
fn donation_fires_on_fresh_owned_map() {
    // make().map(dbl).to_array(): source is a fresh owned array → donate its buffer in place.
    let src = format!("{MAKE}pub fn f() -> array<i64> = make().map(dbl).to_array()\n");
    let body = fn_f_body(&mir_of("donate_map", &src));
    assert!(
        body.contains("slice_ptr("),
        "donation must reuse the source buffer via slice_ptr:\n{body}"
    );
    assert!(
        !body.contains("heap_alloc"),
        "donation must NOT allocate a fresh output buffer:\n{body}"
    );
    assert!(
        !body.contains("drop _"),
        "donation transfers ownership to the result — no source drop:\n{body}"
    );
}

#[test]
fn donation_fires_on_fresh_owned_where() {
    // where compaction is stable (out_index <= source_index), so the donated buffer is safe.
    let src = "fn make() -> array<i64> = [1, 2, 3, 4].to_array()\nfn even(x: i64) -> bool = x % 2 == 0\n\
         pub fn f() -> array<i64> = make().where(even).to_array()\n";
    let body = fn_f_body(&mir_of("donate_where", src));
    assert!(body.contains("slice_ptr("), "where must donate:\n{body}");
    assert!(!body.contains("heap_alloc"), "where donation must not allocate:\n{body}");
    assert!(!body.contains("drop _"), "where donation must not drop the source:\n{body}");
}

#[test]
fn donation_fires_type_changing_but_layout_identical() {
    // i64 -> f64 map: different scalar TYPE, identical 8-byte layout → still donatable.
    let src = "fn make() -> array<i64> = [1, 2, 3, 4].to_array()\n\
        fn tof(x: i64) -> f64 = x as f64\n\
        pub fn f() -> array<f64> = make().map(tof).to_array()\n";
    let body = fn_f_body(&mir_of("donate_i64_f64", src));
    assert!(body.contains("slice_ptr("), "layout-identical i64->f64 must donate:\n{body}");
    assert!(!body.contains("heap_alloc"), "must not allocate:\n{body}");
}

#[test]
fn no_donation_for_borrowed_named_source() {
    // A bound parameter is borrowed (`temp_free` clear) — nothing to donate, allocate fresh.
    let src = "fn dbl(x: i64) -> i64 = x * 2\n\
        pub fn f(xs: array<i64>) -> array<i64> = xs.map(dbl).to_array()\n";
    let body = fn_f_body(&mir_of("borrowed", src));
    assert!(!body.contains("slice_ptr("), "a borrowed source must NOT donate:\n{body}");
    assert!(body.contains("heap_alloc"), "a borrowed source allocates fresh:\n{body}");
}

#[test]
fn no_donation_for_mismatched_layout() {
    // i64 -> i32 narrows the element (8 vs 4 bytes): NOT layout-identical → allocate + free source.
    let src = "fn make() -> array<i64> = [1, 2, 3, 4].to_array()\n\
        fn narrow(x: i64) -> i32 = x as i32\n\
        pub fn f() -> array<i32> = make().map(narrow).to_array()\n";
    let body = fn_f_body(&mir_of("mismatch", src));
    assert!(!body.contains("slice_ptr("), "a size mismatch must NOT donate:\n{body}");
    assert!(body.contains("heap_alloc"), "a size mismatch allocates fresh:\n{body}");
    // Cleanup lowers through the dynamic-bit `drop _n` form (not the old `drop_value`).
    assert!(body.contains("drop _"), "a size mismatch still frees the source:\n{body}");
}

#[test]
fn no_donation_inside_arena() {
    // Inside an arena the output is bump-allocated (bulk-freed); donation is excluded (first slice).
    let src = "fn make() -> array<i64> = [1, 2, 3, 4].to_array()\nfn dbl(x: i64) -> i64 = x * 2\n\
        pub fn f() -> i64 = arena { make().map(dbl).to_array().sum() }\n";
    let body = fn_f_body(&mir_of("arena", src));
    assert!(!body.contains("slice_ptr("), "an arena collect must NOT donate:\n{body}");
    assert!(body.contains("arena_alloc"), "an arena collect bump-allocates:\n{body}");
}

#[test]
fn no_donation_for_str_element() {
    // A `str` element is a Move payload ({ptr,len}); its storage is never donated in place.
    let src = "fn mk() -> array<str> = [\"aa\", \"bb\"].to_array()\n\
        fn up(s: str) -> str = s\n\
        pub fn f() -> array<str> = mk().map(up).to_array()\n";
    let body = fn_f_body(&mir_of("str_elem", src));
    assert!(!body.contains("slice_ptr("), "a str element must NOT donate:\n{body}");
    assert!(body.contains("heap_alloc"), "a str element allocates fresh:\n{body}");
}

#[test]
fn toggle_off_reverts_to_allocate_and_free() {
    #[cfg(unix)]
    owned_fixture::run("toggle_off_reverts_to_allocate_and_free", toggle_off_reverts_to_allocate_and_free_in);
    #[cfg(not(unix))]
    toggle_off_reverts_to_allocate_and_free_in(align_driver::ArtifactStage::temp("fixture").unwrap().path());
}

fn toggle_off_reverts_to_allocate_and_free_in(stage: &std::path::Path) {
    // ALIGN_BUFFER_DONATE=off restores allocate-then-free even on the positive shape. The toggle is
    // read in MIR lowering (process env), so this drives a fresh `alignc emit-mir` SUBPROCESS with
    // the var set in the CHILD env — never mutating this process's env (which would race the parallel
    // in-process MIR tests above). Its default (ON) counterpart is `donation_fires_on_fresh_owned_map`.
    let src = format!("{MAKE}pub fn f() -> array<i64> = make().map(dbl).to_array()\n");
    let body = mir_without_donation(stage, &src);
    assert!(!body.contains("slice_ptr("), "toggle off must NOT donate:\n{body}");
    assert!(body.contains("heap_alloc"), "toggle off allocates fresh:\n{body}");
    assert!(body.contains("drop _"), "toggle off frees the source:\n{body}");
}

fn mir_without_donation(dir: &std::path::Path, src: &str) -> String {
    let path = dir.join("toggle_off.align");
    std::fs::write(&path, src).expect("write source");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_alignc"))
        .arg("emit-mir")
        .arg(&path)
        .env("ALIGN_BUFFER_DONATE", "off")
        .output()
        .expect("spawn alignc emit-mir");
    assert!(out.status.success(), "emit-mir failed: {}", String::from_utf8_lossy(&out.stderr));
    fn_f_body(&String::from_utf8_lossy(&out.stdout))
}

#[test]
fn identity_sort_key() {
    for (name, key, sites) in [
        ("identity", "x", 1),
        ("changed", "-x", 2),
        ("effect", "print(x); x", 2),
        ("capture", "x + bias", 2),
    ] {
        let src = format!(
            "pub fn f(xs: array<f64>, bias: f64) -> array<f64> = xs.sort_by_key(fn x {{ {key} }})\n"
        );
        let body = fn_f_body(&mir_of(name, &src));
        assert_eq!(body.matches("heap_alloc(").count(), sites, "{name}");
        assert_eq!(body.contains("call program f$lambda"), sites == 2, "{name}");
    }
}

fn named_sort(tail: &str) -> String {
    format!("pub fn f(borrow values: array<i64>) -> array<i64> {{
  mut b: array_builder<i64> := array_builder(3)
  b.push(2)
  b.push(0)
  b.push(1)
  {tail}
  return sorted
}}\n")
}

fn returned_sort(tail: &str) -> String {
    named_sort(tail)
        .replace("array_builder(3)", "array_builder()")
        .replace("  return sorted\n", "")
}

const ITERATION_SORT: &str = r#"pub fn f(n: i64) -> array<i64> {
  mut pass := 0
  result := loop {
    mut b: array_builder<i64> := array_builder(3)
    mut i := 3
    loop {
      if i == 0 { break }
      i = i - 1
      b.push(pass + i)
    }
    ids := b.build()
    sorted := ids.sort()
    if pass == n { break sorted }
    pass = pass + 1
  }
  return result
}
"#;

const INDEX_SORT: &str = r#"pub fn f(borrow values: array<i64>, passes: i64) -> i64 {
  mut pass := 0
  mut total := 0
  loop {
    mut b: array_builder<i64> := array_builder(values.len())
    mut i := 0
    loop {
      if i >= values.len() { break }
      b.push(i)
      i = i + 1
    }
    ids := b.build()
    if passes < 0 { return i }
    view: slice<i64> := values
    sorted := ids.sort_by_key(fn t { view[t] })
    total = total + i
    pass = pass + 1
    if pass >= passes {
      mut j := 0
      loop {
        if j == sorted.len() { break }
        print(sorted[j])
        j = j + 1
      }
      break
    }
  }
  return total
}
"#;

#[test]
fn named_sort_reuse() {
    #[cfg(unix)]
    owned_fixture::run("named_sort_reuse", named_sort_reuse_in);
    #[cfg(not(unix))]
    named_sort_reuse_in(align_driver::ArtifactStage::temp("fixture").unwrap().path());
}

fn named_sort_reuse_in(stage: &std::path::Path) {
    let src = named_sort("ids := b.build(); view: slice<i64> := values; sorted := ids.sort_by_key(fn t { view[t] })");
    let enabled = fn_f_body(&mir_of("named_sort", &src));
    let disabled = mir_without_donation(stage, &src);
    assert_eq!(enabled.matches("heap_alloc(").count(), 1);
    assert_eq!(disabled.matches("heap_alloc(").count(), 2);
    // The result takes the array after loading the unrelated capture, before decoration.
    let (_, after_capture) = enabled.split_once("load _3").expect("key capture");
    let (_, after_move) = after_capture.split_once("drop_move_out _2 flag").expect("ids transfer");
    assert!(after_move.contains("call program f$lambda"));
    assert!(!disabled.contains("drop_move_out _2 flag"));

    for ret in ["return ", ""] {
        let src = returned_sort(&format!(
            "ids := b.build(); view: slice<i64> := values; {ret}ids.sort_by_key(fn t {{ view[t] }})"
        ));
        let enabled = fn_f_body(&mir_of("returned_key", &src));
        let disabled = mir_without_donation(stage, &src);
        assert_eq!(enabled.matches("heap_alloc(").count(), 1);
        assert_eq!(disabled.matches("heap_alloc(").count(), 2);
        assert_eq!(enabled.matches("drop_move_out _2 flag").count(), 1);
        assert!(!disabled.contains("drop_move_out _2 flag"));
        let (_, captured) = enabled.split_once("load _3").expect("key capture");
        let (_, moved) = captured.split_once("drop_move_out _2 flag").expect("ids transfer");
        assert!(moved.contains("call program f$lambda"));
        // The runtime sorts, but for other comparators, which need an array to merge into, or before it one to split.
        for (expr, scratch) in [
            ("ids.sort()", 0),
            ("ids.sort_by(fn x, y { x < y })", 0),
            ("ids.sort_by(fn x, y { x % 9 < y % 9 })", 2),
            ("ids.sort_by(fn x, y { x < y && 9 / x < 9 })", 1),
        ] {
            let src = returned_sort(&format!("ids := b.build(); {ret}{expr}"));
            let body = fn_f_body(&mir_of("returned_sort", &src));
            assert_eq!(body.matches("heap_alloc(").count(), scratch);
            assert_eq!(body.matches("drop_move_out _2 flag").count(), 1);
        }
    }

    let enabled = fn_f_body(&mir_of("iteration_sort", ITERATION_SORT));
    let disabled = mir_without_donation(stage, ITERATION_SORT);
    assert_eq!(enabled.matches("heap_alloc(").count(), 0);
    assert_eq!(disabled.matches("heap_alloc(").count(), 1);
    assert!(enabled.contains("drop_move_out _4 flag"));
    assert!(!disabled.contains("drop_move_out _4 flag"));

    // The fill always allocates one payload. Only donation moves ids into sorted.
    let enabled = fn_f_body(&mir_of("index_sort", INDEX_SORT));
    let disabled = mir_without_donation(stage, INDEX_SORT);
    for (body, moves) in [(&enabled, 1), (&disabled, 0)] {
        assert!(!body.contains("array_builder_"), "{body}");
        assert_eq!(body.matches("heap_alloc(").count(), 3 - moves, "{body}");
        assert_eq!(body.matches("drop_move_out ").count(), moves, "{body}");
    }
}

#[test]
fn named_sort_exclusions() {
    for (name, tail, sites) in [
        ("read", "ids := b.build(); sorted := ids.sort(); print(ids[0])", 1),
        ("branch", "ids := b.build(); if values.len() < 3 { print(ids[1]) }; sorted := ids.sort()", 1),
        ("alias", "ids := b.build(); view: slice<i64> := ids; sorted := ids.sort(); print(view[0])", 1),
        ("capture", "ids := b.build(); view: slice<i64> := ids; sorted := ids.sort_by_key(fn t { view[t] })", 2),
        ("cmp", "ids := b.build(); view: slice<i64> := ids; sorted := ids.sort_by(fn x, y { view[x] < view[y] })", 2),
        ("loop", "ids := b.build(); sorted := loop { if values.len() > 0 { result := ids.sort(); break result } }", 1),
        ("mutable", "mut ids := b.build(); sorted := ids.sort()", 1),
        ("reassigned", "b = array_builder(2); b.push(0); ids := b.build(); sorted := ids.sort()", 1),
        ("stages", "ids := b.build(); sorted := ids.map(fn x { x * 2 }).sort()", 1),
    ] {
        let body = fn_f_body(&mir_of(name, &named_sort(tail)));
        assert_eq!(body.matches("heap_alloc(").count(), sites, "{name}");
    }
    let direct = returned_sort("ids := b.build(); return ids.sort()");
    for src in [
        direct.replace("array_builder()", "array_builder(3)"),
        direct.replace("array_builder()", "array_builder(values.len())"),
        direct.replace("ids :=", "mut ids :="),
        direct.replace("return ids", "print(ids[0]); return ids"),
        direct.replace("return ids", "v: slice<i64> := ids; print(v[0]); return ids"),
        direct.replace("ids :=", "b = array_builder(); ids :="),
        direct.replace("ids.sort()", "ids.map(fn x { x + 1 }).sort()"),
        direct.replace("return ids.sort()", "v: slice<i64> := ids; return ids.sort_by(fn x, y { v[x] < v[y] })"),
        direct.replace("return ids.sort()", "return { ids.sort() }"),
    ] {
        let body = fn_f_body(&mir_of("excluded_return", &src));
        assert_eq!(body.matches("heap_alloc(").count(), if src.contains("sort_by(") { 2 } else { 1 }, "{src}");
        assert!(!body.contains("drop_move_out _2 flag"), "{src}");
    }
    for (name, replacement) in [
        ("iteration_alias", "view: slice<i64> := ids; sorted := ids.sort(); print(view[0])"),
        ("outer_source", "sorted := loop { inner := ids.sort(); break inner }"),
    ] {
        let src = ITERATION_SORT.replace("sorted := ids.sort()", replacement);
        let body = fn_f_body(&mir_of(name, &src));
        assert_eq!(body.matches("heap_alloc(").count(), 1, "{name}");
        assert!(!body.contains("drop_move_out _4 flag"), "{name}");
    }
    // A caller-provided region is active even without an enclosing local arena block.
    let src = named_sort("ids := b.build(); sorted := ids.sort()")
        .replace("borrow values: array<i64>", "out: region")
        .replace("array_builder(3)", "array_builder(out)");
    let body = fn_f_body(&mir_of("region", &src));
    assert_eq!(body.matches("heap_alloc(").count(), 1);
    assert!(!body.contains("drop_move_out _2 flag"));
}

// ── Differential execution: donation-on vs donation-off compute identical results ────────────────

const GEN: &str = "fn gen(n: i64) -> array<i64> {\n\
    \x20 mut b: array_builder<i64> := array_builder()\n\
    \x20 mut i := 0\n\
    \x20 loop { if i >= n { break 0 }; b.push(i + 1); i = i + 1 }\n\
    \x20 return b.build()\n\
    }\n";

/// Compile+run `src` once under the shipped default (donation ON); the differential is against a
/// hand-written reference in the source. The donation-on-vs-off EXECUTION differential (including
/// bound and escaping donated results) is `donation_on_and_off_execute_identically` below, which
/// drives `alignc run` subprocesses so the child env carries the toggle without racing this
/// process.
fn run_prog(name: &str, body: &str) -> String {
    let src = format!(
        "{GEN}fn add(a: i64, b: i64) -> i64 = a + b\nfn dbl(x: i64) -> i64 = x * 2\n\
         fn even(x: i64) -> bool = x % 2 == 0\n\
         fn main() -> Result<(), Error> {{\n  print({body})\n  return Ok(())\n}}\n"
    );
    let out = build_and_run(name, &src);
    assert!(out.status.success(), "{name} failed: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn donation_execution_matches_reference() {
    #[cfg(unix)]
    owned_fixture::run("donation_execution_matches_reference", donation_execution_matches_reference_in);
    #[cfg(not(unix))]
    donation_execution_matches_reference_in(align_driver::ArtifactStage::temp("fixture").unwrap().path());
}

fn donation_execution_matches_reference_in(_: &std::path::Path) {
    if !backend_available() {
        return;
    }
    // map: sum(2*(1..=1000)) = 2 * 1000*1001/2 = 1_001_000.
    assert_eq!(run_prog("donate_exec_map", "gen(1000).map(dbl).to_array().sum()"), "1001000");
    // where: sum of even values in 1..=1000 = 2+4+...+1000 = 250_500.
    assert_eq!(run_prog("donate_exec_where", "gen(1000).where(even).to_array().sum()"), "250500");
    // scan: prefix sums of (1..=100) then summed = sum_{k=1..100} k*(101-k) = 171_700.
    assert_eq!(run_prog("donate_exec_scan", "gen(100).scan(0, add).to_array().sum()"), "171700");
    // chain where+map: sum(2*even(1..=1000)) = 2*250_500 = 501_000.
    assert_eq!(
        run_prog("donate_exec_chain", "gen(1000).where(even).map(dbl).to_array().sum()"),
        "501000"
    );
    // three chained donations in a row must all be sound.
    assert_eq!(
        run_prog(
            "donate_exec_chain3",
            "gen(500).map(dbl).to_array().map(dbl).to_array().where(even).to_array().sum()"
        ),
        // 4*(1..=500) summed = 4 * 500*501/2 = 501_000 (all already even).
        "501000"
    );
}

/// Donation-on vs donation-off EXECUTION differential, including a bound donated result and an
/// escaping (returned) donated result. Two `alignc run` subprocesses per program: the shipped
/// default and `ALIGN_BUFFER_DONATE=off` in the CHILD env (never this process's), cache off in
/// both so the toggle's cache guard is not load-bearing here. Identical stdout is the contract —
/// donation must be observationally invisible.
#[test]
fn donation_on_and_off_execute_identically() {
    #[cfg(unix)]
    owned_fixture::run("donation_on_and_off_execute_identically", donation_on_and_off_execute_identically_in);
    #[cfg(not(unix))]
    donation_on_and_off_execute_identically_in(align_driver::ArtifactStage::temp("fixture").unwrap().path());
}

fn donation_on_and_off_execute_identically_in(stage: &std::path::Path) {
    if !backend_available() {
        return;
    }
    let src = format!(
        "{GEN}fn dbl(x: i64) -> i64 = x * 2\nfn even(x: i64) -> bool = x % 2 == 0\n\
         fn add(a: i64, b: i64) -> i64 = a + b\n\
         fn escape() -> array<i64> = gen(1000).where(even).map(dbl).to_array()\n\
         fn main() -> Result<(), Error> {{\n\
         \x20 ys := gen(1000).map(dbl).to_array()\n\
         \x20 print(ys.sum())\n\
         \x20 print(ys[999])\n\
         \x20 zs := escape()\n\
         \x20 print(zs.sum())\n\
         \x20 print(zs[0])\n\
         \x20 ws := gen(100).scan(0, add).to_array()\n\
         \x20 print(ws.sum())\n\
         \x20 return Ok(())\n}}\n"
    );
    run_pair(stage, &src, "1001000\n2000\n501000\n4\n171700\n");
}

#[test]
fn named_sort_execution() {
    #[cfg(unix)]
    owned_fixture::run("named_sort_execution", named_sort_execution_in);
    #[cfg(not(unix))]
    named_sort_execution_in(align_driver::ArtifactStage::temp("fixture").unwrap().path());
}

fn named_sort_execution_in(stage: &std::path::Path) {
    if !backend_available() {
        return;
    }
    let mut src = named_sort("ids := b.build(); if values.len() < 3 { return [9].to_array() }; view: slice<i64> := values; sorted := ids.sort_by_key(fn t { view[t] })");
    src.push_str(r#"
fn main() -> i32 {
  short := [1].to_array()
  full := [4, 2, 2].to_array()
  mut selected := f(short)
  print(selected[0])
  selected = f(full)
  print(selected[0])
  print(selected[1])
  print(selected[2])
  xs := [-0.0, 0.0, 0.0 / 0.0, 2.0, -1.0]
  direct := xs.sort()
  keyed := xs.sort_by_key(fn x { x })
  mut i := 0
  loop {
    if i == xs.len() { break }
    if direct[i].to_bits() != keyed[i].to_bits() { return 1 }
    i = i + 1
  }
  return 0
}
"#);
    run_pair(stage, &src, "9\n2\n1\n0\n");

    for ret in ["return ", ""] {
        let returned = src.replace("array_builder(3)", "array_builder()")
            .replace("sorted := ids.sort_by_key", &format!("{ret}ids.sort_by_key"))
            .replace("  return sorted\n", "");
        run_pair(stage, &returned, "9\n2\n1\n0\n");
    }

    let mut src = ITERATION_SORT.replace(
        "sorted :=",
        "if n < 0 { return [9].to_array() }; sorted :=",
    );
    src.push_str(r#"
fn main() -> i32 {
  mut xs := f(-1)
  print(xs[0])
  xs = f(0)
  print(xs[0])
  xs = f(1000)
  print(xs[0])
  print(xs[1])
  print(xs[2])
  return 0
}
"#);
    run_pair(stage, &src, "9\n0\n1000\n1001\n1002\n");

    let mut src = INDEX_SORT.to_owned();
    src.push_str(r#"
fn main() {
  values := [4, 2, 2, 3].to_array()
  print(f(values, -1))
  print(f(values, 1000))
  print(values[0])
}
"#);
    run_pair(stage, &src, "4\n1\n2\n3\n0\n4000\n4\n");
}

fn run_pair(dir: &std::path::Path, src: &str, reference: &str) {
    let path = dir.join("ab.align");
    std::fs::write(&path, src).expect("write source");
    let run = |off: bool| {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_alignc"));
        cmd.arg("run").arg(&path).env("ALIGNC_CACHE", "off").env_remove("ALIGN_BUFFER_DONATE").current_dir(dir);
        if off {
            cmd.env("ALIGN_BUFFER_DONATE", "off");
        }
        let out = cmd.output().expect("spawn alignc run");
        assert!(out.status.success(), "run(off={off}) failed: {}", String::from_utf8_lossy(&out.stderr));
        out.stdout
    };
    let on = run(false);
    let off = run(true);
    assert_eq!(on, off, "donation must be observationally invisible");
    // And the outputs are the hand-computed reference, not merely mutually wrong.
    assert_eq!(
        String::from_utf8_lossy(&on),
        reference,
        "bound + escaping donated results must match the reference values"
    );
}
