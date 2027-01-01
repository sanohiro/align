//! Loop facts: the borrowed view header, its alias facts, and the length fact.
//!
//! The owner for plan 69 PR 1 (`docs/impl/69-loop-facts-plan.md` §2), which implements plan 68's G1
//! and the `!range` half of G2's proof surface (issues 1079 and 1080). Every assertion here is on
//! **emitted (raw) LLVM IR** at `BuildTarget::Baseline`, so it pins the promise itself — the
//! metadata names, the parameter attribute text, one header materialization per borrowed view, and
//! `!range` on the length load — and never a vector width. That makes this suite arch-neutral: it
//! runs on x86-64 and aarch64. Plan285 additionally checks that the indexed scan widens
//! on its tuned macOS baseline. Specific vector widths stay in `vectorize_shapes.rs`.
//!
//! The facts, and why each is sound:
//!
//!   * **one materialization.** A borrowed `slice`/`array` parameter is a pointer to its
//!     `{ptr,len}` header, so the header is loaded once in the entry block — which dominates every
//!     use — instead of at every use. Sound only while nothing in the body can write header memory,
//!     which is what the whole-body proof in codegen's `view_facts_plan` establishes; it fails
//!     closed, and the negative owners below pin that.
//!   * **`!tbaa`.** `align.view.header` and `align.elem` are siblings under one root, so a header
//!     access and an element access are proven not to alias. There is exactly one element class for
//!     every element type, so two element accesses still may alias.
//!   * **`noalias`.** Only on each borrowed header, when the body has no raw pointer (plan 493).
//!   * **`!range !{i64 0, i64 4611686018427387904}`.** A length is non-negative by construction, and
//!     no process maps `2^62` bytes (plan 472). It is attached to the length *load*. A view passed
//!     by value is a pointer and a length, and the parameter of the length states the same range.

mod common;
use common::*;

/// The `define` line of one function (its signature, with every parameter attribute).
fn signature(ir: &str, name: &str) -> String {
    function_ir(ir, name)
        .lines()
        .next()
        .expect("a function body starts with its define line")
        .to_string()
}

/// Everything after a function's entry block — the part a per-iteration reload would show up in.
fn after_entry(ir: &str, name: &str) -> String {
    let body = function_ir(ir, name);
    let (_, rest) = body
        .split_once("\n\nbb")
        .unwrap_or_else(|| panic!("function `{name}` has no second block:\n{body}"));
    rest.to_string()
}

const SCALE_ONLY: &str = "\
fn scale_only(borrow mut out: array<f32>, k: f32) {
  mut i := 0
  loop {
    if i >= out.len() { break }
    out[i] = out[i] * k
    i = i + 1
  }
}
";

const DOT: &str = "\
fn dot(borrow a: slice<f32>, borrow b: slice<f32>) -> f32 {
  mut i := 0
  mut total := 0.0 as f32
  loop {
    if i >= a.len() { break }
    total = total + a[i] * b[i]
    i = i + 1
  }
  return total
}
";

/// G1's shape promise: one header materialization per borrowed view, in the entry block, and no
/// reload anywhere in the loop. This is the fact 1079 measured as missing — the data pointer and
/// the length were both re-read every iteration because an element store could alias the header.
#[test]
fn g1_view_header_hoisted() {
    let ir = emit_llvm_with_exports(&format!("{SCALE_ONLY}{DOT}"), &["scale_only", "dot"]);
    for (name, views) in [("scale_only", 1usize), ("dot", 2usize)] {
        let body = function_ir(&ir, name);
        assert_eq!(
            body.matches("load ptr, ptr %view.ptr").count(),
            views,
            "[{name}] exactly one data-pointer materialization per borrowed view:\n{body}"
        );
        assert_eq!(
            body.matches("load i64, ptr %view.len").count(),
            views,
            "[{name}] exactly one length materialization per borrowed view:\n{body}"
        );
        let loop_body = after_entry(&ir, name);
        assert!(
            !loop_body.contains("load { ptr, i64 }"),
            "[{name}] the whole header must not be reloaded outside the entry block:\n{loop_body}"
        );
        assert!(
            !loop_body.contains("load ptr, ptr %view") && !loop_body.contains("load i64, ptr %view"),
            "[{name}] every header field load belongs to the entry block:\n{loop_body}"
        );
    }
}

/// The header parameter attributes. `dereferenceable(16) align 8` is the header's own extent, never the buffer's.
#[test]
fn g1_borrow_header_attributes() {
    let ir = emit_llvm_with_exports(DOT, &["dot"]);
    let define = signature(&ir, "dot");
    for attribute in [
        "noalias",
        "nonnull",
        "readonly",
        "captures(none)",
        "dereferenceable(16)",
        "align 8",
    ] {
        assert_eq!(
            define.matches(attribute).count(),
            2,
            "both `borrow` headers carry `{attribute}`:\n{define}"
        );
    }
}

/// The TBAA pair: two classes under one Align root, a header access tagged with one and an element
/// access with the other. One element class for every element type, so element-versus-element
/// aliasing is unchanged.
#[test]
fn g1_tbaa_header_element_split() {
    let ir = emit_llvm_with_exports(DOT, &["dot"]);
    assert!(
        ir.contains("!{!\"align.tbaa.root\"}"),
        "the Align TBAA root must be emitted:\n{ir}"
    );
    assert_eq!(
        ir.matches("!\"align.view.header\"").count(),
        1,
        "exactly one header type node:\n{ir}"
    );
    assert_eq!(
        ir.matches("!\"align.elem\"").count(),
        1,
        "exactly one element type node — a per-element-type node would claim that two element \
         accesses cannot alias:\n{ir}"
    );
    let body = function_ir(&ir, "dot");
    let header_tag = body
        .lines()
        .find(|line| line.contains("load i64, ptr %view.len"))
        .and_then(|line| line.rsplit("!tbaa ").next().map(str::to_string))
        .expect("the length load carries a tbaa tag");
    let element_tag = body
        .lines()
        .find(|line| line.contains("load float, ptr %slcidx"))
        .and_then(|line| line.rsplit("!tbaa ").next().map(str::to_string))
        .expect("the element load carries a tbaa tag");
    assert_ne!(
        header_tag, element_tag,
        "the header access and the element access must carry different tags:\n{body}"
    );
}

/// I4: an element whose storage can itself hold a view header claims nothing. `slice<str>` elements
/// *are* headers, so the element read carries no tag while the view's own header still does.
#[test]
fn g1_tbaa_absent_for_header_bearing_elements() {
    let source = "fn first(borrow rows: slice<str>) -> i64 = rows[0].len()\n";
    let ir = emit_llvm_with_exports(source, &["first"]);
    let body = function_ir(&ir, "first");
    assert!(
        body.contains("load i64, ptr %view.len") && body.contains("!tbaa"),
        "the view's own header access is still tagged:\n{body}"
    );
    let element = body
        .lines()
        .find(|line| line.contains("%slcidx"))
        .unwrap_or_else(|| panic!("no element access in:\n{body}"));
    assert!(
        !element.contains("!tbaa"),
        "a `str` element is header-bearing storage and must claim nothing:\n{element}"
    );
}

/// I3: a body that writes a view header anywhere loses the entry-block materialization of every
/// header parameter. `noalias` stays. Both shapes below compile today: a borrowed
/// replacement through a `borrow mut` binding, and an owned struct field replacement.
#[test]
fn g1_header_cache_absent_when_header_written() {
    let source = "\
Row { xs: slice<i64>, n: i64 }
fn replace_view(borrow mut cur: slice<i64>, next: slice<i64>) {
  cur = next
}
fn set_field(src: slice<i64>, other: slice<i64>) -> i64 {
  mut r := Row { xs: src, n: 1 }
  r.xs = other
  return r.n
}
fn observe(borrow xs: slice<i64>, borrow mut cur: slice<i64>) -> i64 {
  cur = xs
  return xs.len()
}
";
    let ir = emit_llvm_with_exports(source, &["replace_view", "set_field", "observe"]);
    for name in ["replace_view", "set_field", "observe"] {
        let body = function_ir(&ir, name);
        // Positive control: each body really does read a `{ptr,len}` header, per use — so the
        // absences below are the gate refusing, not a function with nothing to state facts about.
        assert!(
            body.contains("{ ptr, i64 }"),
            "[{name}] the fixture must actually handle a view header:\n{body}"
        );
        assert_eq!(
            body.matches("noalias").count(),
            match name { "replace_view" => 1, "observe" => 2, _ => 0 },
            "[{name}] each borrowed header states `noalias`:\n{body}"
        );
        assert!(
            !body.contains("!tbaa"),
            "[{name}] a body that writes a header states no alias class:\n{body}"
        );
        assert!(
            !body.contains("%view.len"),
            "[{name}] a header that may be written is not materialized once:\n{body}"
        );
    }
    // `cur` cannot be the place which `xs` borrows, so its replacement says nothing about `xs`.
    let define = signature(&ir, "observe");
    let shared = define.split(',').next().expect("first parameter");
    for attribute in ["noalias", "readonly"] {
        assert!(shared.contains(attribute), "the shared header states `{attribute}`:\n{define}");
    }
}

/// Plan 463: what a shared `borrow` points to stays as it is until the call returns, whatever the
/// body allocates, calls or writes elsewhere. With `noalias` the optimizer reads the header once and
/// drops the bounds check of a loop to the length.
#[test]
fn g1_noalias_on_a_shared_borrow_in_a_body_which_allocates_and_calls() {
    let source = "\
fn note(borrow mut log: array_builder<i64>, value: i64) { log.push(value) }
fn sums(borrow xs: slice<i64>, borrow mut log: array_builder<i64>) -> i64 {
  scratch := [0].to_array()
  mut total := scratch[0]
  mut i := 0
  loop {
    if i >= xs.len() { break }
    if xs[i] == 7 { note(log, i) }
    total = total + xs[i]
    i = i + 1
  }
  return total
}
";
    let define = signature(&emit_llvm_with_exports(source, &["sums"]), "sums");
    let (shared, builder) = define.split_once(',').expect("two parameters");
    assert!(shared.contains("noalias") && !builder.contains("noalias"), "{define}");
    let optimized = emit_llvm_optimized(source, &["sums"]);
    let checks = optimized.lines().filter(|line| line.contains("call") && line.contains("bounds_fail"));
    assert_eq!(checks.count(), 0, "the length is read once:\n{optimized}");
}

/// The rule behind it: no other argument, function value or closure may write what one borrows.
#[test]
fn no_call_may_write_what_it_borrows() {
    let row = "Row { a: string, b: string }\n";
    let aliases = "aliases argument";
    // `w` views another array, so each of these is found by what the other value views.
    let chosen = |view: &'static str| (view, format!("V {{ v: slice<i64>, n: i64 }}
fn put(borrow mut a: slice<i64>, b: slice<i64>) {{ a = b }}
fn g(a: array<i64>, b: slice<i64>) -> i64 = a[0] + b[0]
fn main() -> i32 {{ xs := [1, 2].to_array()
  ys := [3].to_array()
  v: slice<i64> := xs
  w: slice<i64> := ys
  o: Option<slice<i64>> := Some(v)
  return g(xs, {view}) as i32 }}\n"), "moves an owner");
    for (name, source, expected) in [
        ("the owner of a field", format!("{row}fn g(borrow x: string, borrow mut r: Row) -> i64 = x.len()
fn main() -> i32 {{ mut r := Row {{ a: \"abc\".clone(), b: \"d\".clone() }}
  return g(r.a, r) as i32 }}\n"), aliases),
        ("a field of the owner", format!("{row}fn g(borrow x: Row, borrow mut y: string) -> i64 = x.b.len()
fn main() -> i32 {{ mut r := Row {{ a: \"abc\".clone(), b: \"d\".clone() }}
  return g(r, r.b) as i32 }}\n"), aliases),
        ("an owner which moves", format!("{row}fn g(borrow x: string, r: Row) -> i64 = x.len()
fn main() -> i32 {{ mut r := Row {{ a: \"abc\".clone(), b: \"d\".clone() }}
  return g(r.a, r) as i32 }}\n"), aliases),
        ("a function value", "fn g(borrow x: slice<i64>, borrow mut y: slice<i64>) -> i64 = x.len()
fn main() -> i32 { mut d := [1, 2, 3]
  mut xs: slice<i64> := d[0..3]
  h := g
  return h(xs, xs) as i32 }\n".into(), aliases),
        ("elements which hold headers", "fn g(borrow x: slice<str>, out y: slice<str>) -> i64 = x[0].len()
fn main() -> i32 { mut d := [\"abc\", \"d\"]
  xs: slice<str> := d[0..2]
  return g(xs, d) as i32 }\n".into(), aliases),
        ("a closure", "fn g(borrow x: slice<i64>, f: fn() -> i64) -> i64 = x.len() + f()
fn main() -> i32 { mut d := [1, 2, 3]
  mut xs: slice<i64> := d[0..3]
  return g(xs, fn { xs = xs[0..1]
    xs.len() }) as i32 }\n".into(), "invalid assignment target"),
        ("a closure with a copy of the view", "fn set(borrow mut s: slice<str>) { s[0] = \"zzzzzz\" }
fn g(borrow x: slice<str>, f: fn() -> ()) -> i64 { f()
  return x[0].len() }
fn main() -> i32 { mut d := [\"abc\", \"d\"]
  xs: slice<str> := d[0..2]
  return g(xs, fn { mut c := xs
    set(c) }) as i32 }\n".into(), "read-only view"),
        ("a copy of the view", "fn set(borrow mut s: slice<str>) { s[0] = \"zzzzzz\" }
fn g(borrow x: slice<str>, y: slice<str>) -> i64 { mut c := y
  set(c)
  return x[0].len() }
fn main() -> i32 { mut d := [\"abc\", \"d\"]
  xs: slice<str> := d[0..2]
  return g(xs, xs) as i32 }\n".into(), "read-only view"),
        ("an element field of a fixed array", "Row { a: str, n: i64 }
fn g(borrow x: str, borrow mut rs: [Row; 2]) -> i64 { rs[0].a = \"zzzzzz\"
  return x.len() }
fn main() -> i32 { mut rs := [Row { a: \"abc\", n: 1 }, Row { a: \"d\", n: 2 }]
  return g(rs[0].a, rs) as i32 }\n".into(), aliases),
        ("an operand after it", "fn set(borrow mut s: string) -> i64 { s = \"zz\".clone()
  return 1 }
fn g(borrow x: string, n: i64) -> i64 = x.len() + n
fn main() -> i32 { mut s := \"abcd\".clone()
  return g(s, set(s)) as i32 }\n".into(), "invalidated before the enclosing operation"),
        // Plan 493: no argument reaches what a `borrow mut` or an `out` may write.
        ("one place twice", "fn g(borrow mut a: i64, borrow mut b: i64) { a = 1
  b = 2 }
fn main() -> i32 { mut x := 1
  g(x, x)
  return x as i32 }\n".into(), aliases),
        ("a parameter twice", "fn g(borrow mut a: i64, borrow mut b: i64) { a = 1
  b = 2 }
fn both(borrow mut c: i64) { g(c, c) }
fn main() -> i32 { mut x := 1
  both(x)
  return x as i32 }\n".into(), aliases),
        ("a view by value beside its owner", "fn g(borrow mut a: array<i64>, b: slice<i64>) { a[0] = b[1] }
fn main() -> i32 { mut xs := [1, 2].to_array()
  g(xs, xs[0..2])
  return 0 }\n".into(), aliases),
        ("a view which has a name", "fn g(borrow mut a: array<i64>, b: slice<i64>) { a[0] = b[1] }
fn main() -> i32 { mut xs := [1, 2].to_array()
  s: slice<i64> := xs
  g(xs, s)
  return 0 }\n".into(), aliases),
        ("a view which a function gave", "fn part(borrow xs: array<i64>) -> slice<i64> = xs[0..2]
fn g(borrow mut a: array<i64>, b: slice<i64>) { a[0] = b[1] }
fn main() -> i32 { mut xs := [1, 2].to_array()
  g(xs, part(xs))
  return 0 }\n".into(), aliases),
        ("a view in an option", "fn g(borrow mut a: array<i64>, b: Option<slice<i64>>) { a[0] = 1 }
fn main() -> i32 { mut xs := [1, 2].to_array()
  s: slice<i64> := xs
  g(xs, Some(s))
  return 0 }\n".into(), aliases),
        ("a view through a function value", "fn g(borrow mut a: array<i64>, b: slice<i64>) { a[0] = b[1] }
fn main() -> i32 { mut xs := [1, 2].to_array()
  h := g
  h(xs, xs[0..2])
  return 0 }\n".into(), aliases),
        ("a text beside its owner", "fn g(borrow mut a: string, b: str) { a = b.clone() }
fn main() -> i32 { mut s := \"abc\".clone()
  g(s, s[0..2])
  return 0 }\n".into(), aliases),
        ("bytes beside their buffer", "fn g(borrow mut b: buffer, s: slice<u8>) { b.append(s) }
fn main() -> i32 { mut b := buffer(4)
  b.append(\"abc\".bytes())
  g(b, b.bytes())
  return 0 }\n".into(), aliases),
        ("an output beside a record with its view", "H { v: slice<i64>, k: i64 }
fn g(out d: slice<i64>, h: H) { d[0] = h.v[1] }
fn main() -> i32 { mut xs := [1, 2]
  g(xs, H { v: xs, k: 1 })
  return 0 }\n".into(), aliases),
        ("an output beside its owner", "fn g(out d: slice<i64>, borrow a: array<i64>) { d[0] = a[1] }
fn main() -> i32 { mut xs := [1, 2].to_array()
  g(xs, xs)
  return 0 }\n".into(), aliases),
        ("an output beside an owner which moves", "fn g(out d: slice<i64>, a: array<i64>) { d[0] = a[1] }
fn main() -> i32 { mut xs := [1, 2].to_array()
  g(xs, xs)
  return 0 }\n".into(), aliases),
        ("an output whose view was replaced", "fn g(out d: slice<i64>, a: slice<i64>) { d[0] = a[1] }
fn main() -> i32 { mut xs := [1, 2]
  mut ys := [3, 4]
  mut s: slice<i64> := ys
  s = xs
  g(s, xs)
  return 0 }\n".into(), aliases),
        ("a fixed array beside its view", "fn g(borrow mut a: [i64; 2], b: slice<i64>) { a[0] = b[1] }
fn main() -> i32 { mut xs := [1, 2]
  s: slice<i64> := xs
  g(xs, s)
  return 0 }\n".into(), aliases),
        ("a field beside its view", "K { q: [i64; 2], z: i64 }
fn g(borrow mut a: [i64; 2], b: slice<i64>) { a[0] = b[1] }
fn main() -> i32 { mut k := K { q: [1, 2], z: 1 }
  g(k.q, k.q[0..2])
  return 0 }\n".into(), aliases),
        // A view does not outlive its owner, which the callee may free.
        ("an owner which moves beside its view", "fn g(a: array<i64>, b: slice<i64>) -> i64 = a[0] + b[0]
fn main() -> i32 { xs := [1, 2].to_array()
  return g(xs, xs[0..2]) as i32 }\n".into(), "moves an owner"),
        ("a view before its owner, in a record", "H { v: str, k: i64 }
fn g(h: H, a: string) -> i64 = a.len() + h.v.len()
fn main() -> i32 { s := \"abc\".clone()
  return g(H { v: s, k: 1 }, s) as i32 }\n".into(), "moves an owner"),
        ("one of two owners", "fn g(a: array<i64>, b: slice<i64>) -> i64 = a[0] + b[0]
fn main() -> i32 { xs := [1, 2].to_array()
  ys := [3].to_array()
  return g(if ys.len() > 1 { xs } else { ys }, xs[0..2]) as i32 }\n".into(), "moves an owner"),
        ("an element which its array owns", "fn g(a: array<string>, b: str) -> i64 = a.len() + b.len()
fn main() -> i32 { mut all: array_builder<string> := array_builder()
  all.push(\"ab\".clone())
  xs := all.build()
  return g(xs, xs[0]) as i32 }\n".into(), "moves an owner"),
        ("a record with an array and a view of it", "R { a: array<i64>, v: slice<i64> }
fn g(a: array<i64>, b: slice<i64>) -> i64 = a[0] + b[0]
fn main() -> i32 { xs := [1, 2].to_array()
  r := R { a: xs, v: xs[0..1] }
  return g(r.a, r.v) as i32 }\n".into(), "moves an owner"),
        chosen("if xs.len() > 1 { w } else { v }"),
        chosen("match o { Some(k) => k, None => w }"),
        chosen("o else { w }"),
        chosen("{ k := v\n k[0..1] }"),
        chosen("{ mut k := w\n k = v\n k }"),
        chosen("{ mut k := w\n put(k, v)\n k }"),
        chosen("{ mut k := [V { v: w, n: 1 }, V { v: w, n: 1 }]\n k[0].v = v\n k[0].v }"),
        ("a view which an argument before it assigned", "fn g(n: i64, a: array<i64>, b: slice<i64>) -> i64 = n + a[0] + b[0]
fn main() -> i32 { xs := [1, 2].to_array()
  ys := [3].to_array()
  mut w: slice<i64> := ys
  return g({ w = xs
    1 }, xs, w) as i32 }\n".into(), "moves an owner"),
        ("an owner which moves through a name", "fn g(b: slice<i64>, a: array<i64>) -> i64 = a[0] + b[0]
fn main() -> i32 { xs := [1, 2].to_array()
  return g(xs[0..1], { a := xs
    a }) as i32 }\n".into(), "moves an owner"),
        ("an array and an element which views it in one record", "V { v: slice<i64>, n: i64 }
R { a: array<i64>, vs: [V; 2] }
fn g(a: array<i64>, b: slice<i64>) -> i64 = a[0] + b[0]
fn main() -> i32 { xs := [1, 2].to_array()
  v := xs[0..1]
  r := R { a: xs, vs: [V { v: v, n: 1 }, V { v: v, n: 1 }] }
  return g(r.a, r.vs[0].v) as i32 }\n".into(), "moves an owner"),
        ("the same with an array on the heap", "V { v: slice<i64>, n: i64 }
R { a: array<i64>, vs: array<V> }
fn g(a: array<i64>, b: slice<i64>) -> i64 = a[0] + b[0]
fn main() -> i32 { xs := [1, 2].to_array()
  v := xs[0..1]
  r := R { a: xs, vs: [V { v: v, n: 1 }].to_array() }
  return g(r.a, r.vs[0].v) as i32 }\n".into(), "moves an owner"),
        // The other side of it, an error, is in `a_call_takes_an_owner_beside_what_it_does_not_own`.
        ("the value of a result behind else", "E { Text(str), Fixed }\nfn g(a: string, b: str) -> i64 = a.len() + b.len()\nfn main() -> i32 {\n  t := \"abc\".clone()\n  r: Result<str, E> := Ok(t[0..3])\n  return g(t, r else \"z\") as i32 }\n".into(), "moves an owner"),
        ("a text which an element got", "fn g(a: string, b: str) -> i64 = a.len() + b.len()
fn main() -> i32 { s := \"abc\".clone()
  v := s[0..2]
  return g(s, { mut k := [\"z\", \"y\"]
    k[0] = v
    k[0] }) as i32 }\n".into(), "moves an owner"),
    ] {
        let diagnostics = check_diagnostics("loop-facts-borrowed-write", &source);
        assert!(diagnostics.contains(expected), "{name}:\n{diagnostics}");
    }
}

/// Plan 493: elements never say `noalias`, since the checker overlooks some calls in which two arguments reach the same
/// ones. Each call below is one of them, and `a[0]` changes while the loop runs. A checker which rejects one may drop it.
#[test]
fn elements_which_two_arguments_reach_state_no_noalias() {
    let twice = "\
H { v: slice<i64>, n: i64 }
fn twice(out d: slice<i64>, a: slice<i64>) -> i64 {
  mut t := 0
  mut i := 0
  loop { if i >= 8 { break }
    d[0] = d[0] + a[0]
    t = t + a[0]
    i = i + 1 }
  return t
}
fn between(borrow mut xs: array<i64>, v: slice<i64>) -> i64 = twice(xs, v)
fn fixed(borrow mut d: [i64; 2], b: slice<i64>) { d[0] = b[0] }
fn columns(borrow mut d: soa<Q>, b: slice<i64>) { d[0].x = b[0] }
fn header(borrow mut d: array<i64>, borrow b: slice<i64>) { d[0] = b[0] }
Q { x: i64, y: i64 }
";
    let cases = [("twice", 0), ("between", 1), ("fixed", 0), ("columns", 1), ("header", 2)];
    let ir = emit_llvm_with_exports(twice, &cases.map(|(name, _)| name));
    for (name, count) in cases {
        let define = signature(&ir, name);
        assert_eq!(define.matches("noalias").count(), count, "{define}");
    }
    let calls = "\
fn main() -> i32 {
  arena {
    mut xs := [1, 2].to_array()
    print(between(xs, xs[0..2]))
  }
  arena {
    mut xs := [1, 2].to_array()
    h := H { v: xs, n: 1 }
    print(twice(xs, h.v))
  }
  return 0
}
";
    if cc_available() {
        let output = build_and_run("loop-facts-two-reach", &format!("{twice}{calls}"));
        assert_eq!(String::from_utf8_lossy(&output.stdout), "510\n510\n");
    }
}

/// Plan 493: a loop which writes through a `borrow mut` or an `out` is in vectors.
#[test]
fn loops_which_write_through_parameters_keep_what_they_read() {
    let body = "{
  mut k := 0
  loop {
    if k >= 32 { break }
    x := xs[k]
    mut m := 0
    loop {
      if m >= 32 { break }
      d[m] = d[m] + x * ys[k * 32 + m]
      m = m + 1
    }
    k = k + 1
  }
}";
    for to in ["borrow mut d: array<f64>", "borrow mut d: slice<f64>", "out d: slice<f64>"] {
        let source = format!("pub fn add({to}, xs: slice<f64>, ys: slice<f64>) {body}\n");
        let ir = emit_llvm_optimized(&source, &["add"]);
        assert!(ir.contains(" x double>"), "{to}: no vectors:\n{ir}");
    }
}

/// What an owner which moves does not free may go beside it: another field, what its elements view, a number of it.
#[test]
fn a_call_takes_an_owner_beside_what_it_does_not_own() {
    let source = "\
R { a: array<i64>, b: array<i64> }
fn g(a: array<i64>, b: slice<i64>) -> i64 = a[0] + b[0]
fn words(a: array<str>, b: str) -> i64 = a.len() + b.len()
fn sized(a: array<i64>, n: i64, x: i64) -> i64 = a[0] + n + x
fn fill(borrow mut a: [i64; 2], x: i64) { a[0] = x }
N { a: array<i64>, q: [i64; 2], name: str }
fn named(a: array<i64>, n: str) -> i64 = a[0] + n.len()
fn first(borrow mut a: [str; 2], n: str) { a[0] = n }
P { name: str, n: i64 }
O { a: array<i64>, o: Option<str> }
fn held(a: array<i64>, o: Option<str>) -> i64 = a[0]
fn put(borrow mut a: array<i64>, b: slice<i64>) { a[0] = b[0] }
S { a: buffer, b: buffer }
fn copy(borrow a: slice<u8>, borrow mut b: slice<u8>) { b[0] = a[0] }
fn among(a: array<P>, b: str) -> i64 = a[0].n + b.len()
fn copied(borrow mut two: S) {
  from := two.a.bytes()
  mut to := two.b.bytes()
  copy(from, to)
}
fn row(a: array<P>, p: P) -> i64 = a[0].n + p.n + p.name.len()
ViewError { Text(str), Fixed }
fn taken(a: string, b: str) -> i64 = a.len() + b.len()
fn main() -> i32 {
  r := R { a: [1].to_array(), b: [2].to_array() }
  print(g(r.a, r.b))
  t := \"a b\".clone()
  ws := t.split(\" \").to_array()
  print(words(ws, t))
  xs := [4, 5].to_array()
  print(sized(xs, xs.len(), xs[1]))
  n := N { a: [1].to_array(), q: [1, 2], name: \"abc\" }
  print(named(n.a, n.name))
  mut q := [\"a\", \"bc\"]
  first(q, q[1])
  print(q[0])
  o := O { a: [7].to_array(), o: Some(\"x\") }
  print(held(o.a, o.o))
  rs := [P { name: \"a\", n: 1 }, P { name: \"b\", n: 2 }].to_array()
  print(row(rs, rs[1]))
  ks := [8].to_array()
  ls := [9].to_array()
  print(g(ks, { upto := ks.len()
    ls[0..upto] }))
  // The length of a view of what moves.
  ms := [3].to_array()
  print(g(ms, { k := ms[0..1]
    ls[0..k.len()] }))
  mut us := [6].to_array()
  some: Option<slice<i64>> := Some(us[0..1])
  put(us, match some { Some(k) => ls[0..k.len()], None => ls[0..1] })
  print(us[0])
  mut two := S { a: buffer.filled(2, 1 as u8), b: buffer.filled(2, 2 as u8) }
  copied(two)
  // An element which views something else than its array, as one of several values.
  ns := [P { name: \"ab\", n: 1 }].to_array()
  print(among(ns, if us[0] == 9 { ns[0].name } else { \"z\" }))
  os := [P { name: \"ab\", n: 1 }].to_array()
  print(among(os, match Some(1) { Some(k) => os[0].name, None => \"z\" }))
  ps := [P { name: \"ab\", n: 1 }].to_array()
  lost: Option<str> := None
  t2 := \"abc\".clone()
  print(among(ps, lost else { ps[0].name }))
  // An error which views the owner is dropped by `else`.
  failed: Result<str, ViewError> := Err(ViewError.Text(t2[0..3]))
  print(taken(t2, failed else \"z\"))
  print(two.b.bytes()[0])
  mut ys := [1, 2]
  fill(ys, ys[1])
  print(ys[0])
  return 0
}
";
    if cc_available() {
        assert_eq!(String::from_utf8_lossy(&build_and_run("loop-facts-owner-beside", source).stdout), "3\n5\n11\n4\nbc\n7\n4\n17\n12\n9\n3\n3\n3\n4\n1\n2\n");
    }
}

/// `readonly` is never stated for a writable header. The structural
/// facts (`nonnull dereferenceable(16) align 8`) are stated for both borrowed modes — 1079 §1
/// records that a `borrow mut` header carried no parameter attribute at all.
#[test]
fn g1_mutable_header_attributes() {
    let source = "fn observe_mut(borrow mut xs: slice<i64>) -> i64 = xs.len()\n";
    let ir = emit_llvm_with_exports(source, &["observe_mut"]);
    let define = signature(&ir, "observe_mut");
    for attribute in ["noalias", "nonnull", "dereferenceable(16)", "align 8"] {
        assert!(
            define.contains(attribute),
            "a `borrow mut` header states `{attribute}`:\n{define}"
        );
    }
    assert!(
        !define.contains("readonly"),
        "a writable header is not read-only:\n{define}"
    );
}

/// I5: a function that forms a foreign pointer states no alias class at all. Provenance cannot be
/// tracked per access from inside one function, so the proof is whole-body and fails closed.
#[test]
fn g1_no_tbaa_on_foreign_pointers() {
    let source = "\
fn touch(borrow xs: slice<i64>) -> i64 {
  mut total := xs[0]
  unsafe {
    p := raw.alloc(64)
    raw.free(p)
  }
  return total
}
";
    let ir = emit_llvm_with_exports(source, &["touch"]);
    let body = function_ir(&ir, "touch");
    // Positive control: the body really does perform a view element access, so the absence below
    // is the gate refusing rather than an empty function.
    assert!(
        body.contains("%slcidx"),
        "the fixture must actually index a borrowed view:\n{body}"
    );
    assert!(
        !body.contains("!tbaa"),
        "a body reaching `unsafe raw` states no alias class:\n{body}"
    );
    assert!(
        !signature(&ir, "touch").contains("noalias"),
        "a body reaching `unsafe raw` states no `noalias`:\n{body}"
    );
}

/// 1080: every length that is materialized by a load states its range, and so does the parameter of
/// a length which arrives by value. A fixed array's length is a constant where the fact is a no-op;
/// that is pinned negatively, so the absence is a recorded decision rather than an oversight.
#[test]
fn g1_len_range_on_borrowed_and_fixed_lengths() {
    let borrowed = emit_llvm_with_exports(
        "fn borrowed_len(borrow xs: slice<i64>) -> i64 = xs.len()\n\
         fn borrowed_array_len(borrow xs: array<i64>) -> i64 = xs.len()\n",
        &["borrowed_len", "borrowed_array_len"],
    );
    for name in ["borrowed_len", "borrowed_array_len"] {
        let body = function_ir(&borrowed, name);
        let length = body
            .lines()
            .find(|line| line.contains("load i64, ptr %view.len"))
            .unwrap_or_else(|| panic!("[{name}] no length load in:\n{body}"));
        assert!(
            length.contains("!range !"),
            "[{name}] a length load states its range:\n{length}"
        );
    }
    assert!(
        borrowed.contains("!{i64 0, i64 4611686018427387904}"),
        "the range is exactly the half-open `[0, 2^62)`:\n{borrowed}"
    );

    let by_value = emit_llvm_with_exports("fn value_len(xs: slice<i64>) -> i64 = xs.len()\n", &["value_len"]);
    let head = signature(&by_value, "value_len");
    assert!(
        head.contains("i64 range(i64 0, 4611686018427387904)"),
        "a length which arrives by value is a parameter with the same range:\n{head}"
    );

    let fixed = emit_llvm_with_exports("fn fixed_len() -> i64 { xs := [1, 2, 3]\n  return xs[1] }\n", &["fixed_len"]);
    let body = function_ir(&fixed, "fixed_len");
    assert!(
        !body.contains("!range"),
        "a fixed array's length is a constant, so the fact is a no-op:\n{body}"
    );
}

/// The real issue-1080 residual: an inline binary element read is still only a read. It must not
/// make the whole-body proof discard the borrowed header materialization and its length fact.
const BYTE_ALL_ZERO: &str = "\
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

#[test]
fn g1_len_range_survives_inline_byte_reads() {
    let source = BYTE_ALL_ZERO;
    let ir = emit_llvm_with_exports(source, &["all_zero"]);
    let body = function_ir(&ir, "all_zero");
    let length = body
        .lines()
        .find(|line| line.contains("load i64, ptr %view.len"))
        .unwrap_or_else(|| panic!("the borrowed length was not materialized in the entry block:\n{body}"));
    assert!(
        length.contains("!range !"),
        "the inline byte read must preserve the borrowed length fact:\n{length}"
    );
    assert_eq!(
        body.matches("load i64, ptr %view.len").count(),
        1,
        "the borrowed length is materialized exactly once:\n{body}"
    );
    assert!(
        body.contains("%rawbits = load i8"),
        "the fixture must exercise the inline byte-read lowering:\n{body}"
    );

    let optimized = emit_llvm_optimized(source, &["all_zero"]);
    let optimized_body = function_ir(&optimized, "all_zero");
    assert!(
        !optimized_body.contains("llvm.smax.i64"),
        "the named client loop must not rebuild a non-negative length clamp:\n{optimized_body}"
    );
}

/// A length in an indexed owning field has the same range as a borrowed header. The outer
/// index stays checked even when LLVM can prove the scan's inner index valid.
#[test]
fn g1_len_range_on_indexed_array_fields() {
    let source = r#"
Cell { x: i64 }
Row { values: array<i64>, cells: array<Cell> }
fn get(borrow rows: array<Row>, i: i64, j: i64) -> i64 = rows[i].values[j]
fn scan(borrow rows: array<Row>, i: i64) -> i64 {
  mut j := 0
  mut total := 0
  loop {
    if j >= rows[i].cells.len() { break }
    total = total + rows[i].cells[j].x
    j = j + 1
  }
  return total
}
"#;
    let raw = emit_llvm_with_exports(source, &["get", "scan"]);
    let range = raw
        .lines()
        .find_map(|line| line.strip_suffix(" = !{i64 0, i64 4611686018427387904}"))
        .expect("missing range of a length");
    let fact = format!("!range {range}");
    for (name, expected) in [("get", 1), ("scan", 2)] {
        let body = function_ir(&raw, name);
        let lengths: Vec<_> = body
            .lines()
            .filter(|line| line.contains("load i64, ptr %borrow.element.length.field"))
            .collect();
        assert_eq!(lengths.len(), expected, "{name}: missing length observation\n{body}");
        for length in lengths {
            assert!(
                length.split(", ").any(|item| item == fact) && !length.contains("!tbaa"),
                "{name}: {length}"
            );
        }
    }
    let get = function_ir(&raw, "get");
    let value = get
        .lines()
        .find(|line| line.contains("load i64, ptr %slcidx"))
        .expect("missing signed element load");
    assert!(!value.contains("!range"), "an element can be negative: {value}");

    let optimized = emit_llvm_optimized(source, &["get", "scan"]);
    let scan = function_ir(&optimized, "scan");
    assert!(!scan.contains("llvm.smax.i64"), "redundant length clamp:\n{scan}");
    assert_eq!(scan.matches("@align_rt_bounds_fail(").count(), 1, "{scan}");
    let get = function_ir(&optimized, "get");
    assert_eq!(get.matches("@align_rt_bounds_fail(").count(), 2, "{get}");
    if cfg!(all(target_arch = "aarch64", target_os = "macos")) {
        assert!(scan.contains("load <") && scan.contains("llvm.vector.reduce.add."), "{scan}");
    }
}

/// Ordinary record fields and retained indexed views carry the length fact at the read.
/// Neither field access acquires the borrowed header's alias class.
#[test]
fn g1_len_range_on_record_fields_and_retained_views() {
    let source = r#"
Cell { x: i64 }
Row { values: array<i64>, cells: array<Cell>, view: slice<i64>, name: str, label: string, delta: i64, fixed: [i64; 2] }
fn same(borrow row: Row) -> bool = row.name == row.label
fn size(borrow row: Row) -> i64 = row.values.len() + row.cells.len() + row.view.len() + row.delta
fn selected(borrow rows: array<Row>, i: i64) -> i64 {
  a := rows[i].values[..]
  b := rows[i].cells[..]
  c := rows[i].fixed[..]
  return a.len() + b.len() + c.len()
}
"#;
    let raw = emit_llvm_with_exports(source, &["same", "size", "selected"]);
    let range = raw
        .lines()
        .find_map(|line| line.strip_suffix(" = !{i64 0, i64 4611686018427387904}"))
        .expect("missing range of a length");
    let fact = format!("!range {range}");
    // The retained fixed field has a constant length. Only the two dynamic fields load it.
    for (name, expected) in [("same", 2), ("size", 3), ("selected", 2)] {
        let body = function_ir(&raw, name);
        for (load, length) in [
            ("load ptr, ptr %field.view.ptr", false),
            ("load i64, ptr %field.view.len", true),
        ] {
            let reads: Vec<_> = body.lines().filter(|line| line.contains(load)).collect();
            assert_eq!(reads.len(), expected, "{name}: expected {load}\n{body}");
            for read in reads {
                assert!(!read.contains("!tbaa"), "{name}: {read}");
                if length {
                    assert!(read.split(", ").any(|item| item == fact), "{name}: {read}");
                } else {
                    assert!(!read.contains("!range"), "{name}: {read}");
                }
            }
        }
    }
    let size = function_ir(&raw, "size");
    let delta = size
        .lines()
        .find(|line| line.contains("load i64, ptr") && !line.contains("%field.view.len"))
        .expect("missing signed delta field load");
    assert!(!delta.contains("!range"), "the signed delta field can be negative: {delta}");
    assert!(function_ir(&raw, "selected").contains("@align_rt_bounds_fail("));
}

/// Allocation disables the whole-body header cache, but cannot erase the independent length
/// invariant on a borrowed slice. This is the second #1080 client residual.
#[test]
fn g1_len_range_survives_uncached_borrowed_header() {
    let source = format!(
        "{BYTE_ALL_ZERO}\nfn allocated(borrow view: slice<u8>) -> bool {{\n  scratch := [0].to_array()\n  mut at := 0\n  loop {{\n    if at >= view.len() {{ break }}\n    if view.u8(at) as i64 != 0 {{ return false }}\n    at = at + 1\n  }}\n  return scratch.len() == 1\n}}\n"
    );
    let raw = emit_llvm_with_exports(&source, &["all_zero", "allocated"]);
    let plain = function_ir(&raw, "all_zero");
    assert!(plain.contains("load i64, ptr %view.len"), "plain scan must retain its cached header:\n{plain}");
    let allocated = function_ir(&raw, "allocated");
    assert!(!allocated.contains("!tbaa"), "allocation must still disable header caching's alias class");
    assert!(
        allocated.lines().any(|line| line.contains("load i64, ptr %uncached.view.len") && line.contains("!range !")),
        "the uncached borrowed header must carry its length fact on a scalar load:\n{allocated}",
    );
    assert!(
        !allocated.contains("load { ptr, i64 }, ptr %0"),
        "the borrowed header must not bypass the length load through an aggregate read:\n{allocated}",
    );
    let optimized = emit_llvm_optimized(&source, &["allocated"]);
    let optimized_body = function_ir(&optimized, "allocated");
    assert!(
        !optimized_body.contains("llvm.smax.i64"),
        "the named residual must not rebuild a non-negative clamp:\n{optimized_body}",
    );

    let non_length = emit_llvm_with_exports(
        "fn identity(borrow d: json.doc) -> json.doc { scratch := [0].to_array()\n return d }\n",
        &["identity"],
    );
    let non_length_body = function_ir(&non_length, "identity");
    assert!(non_length_body.contains("load { ptr, i64 }"), "cache must be disabled in the control:\n{non_length_body}");
    assert!(!non_length_body.contains("!range"), "a json.doc node is not a length:\n{non_length_body}");

    let other_lengths = emit_llvm_with_exports(
        "fn array_len(borrow xs: array<i64>) -> i64 { scratch := [0].to_array()\n return xs.len() + scratch.len() }\n\
         fn mutable_len(borrow mut xs: slice<f32>) -> i64 { scratch := [0].to_array()\n return xs.len() + scratch.len() }\n",
        &["array_len", "mutable_len"],
    );
    for name in ["array_len", "mutable_len"] {
        let body = function_ir(&other_lengths, name);
        assert!(
            body.lines().any(|line| line.contains("load i64, ptr %uncached.view.len") && line.contains("!range !")),
            "{name}: borrowed array and mutable slice lengths retain the same fact:\n{body}",
        );
    }
}

/// The non-negativity claim is about a *length*, not about the `{ptr,i64}` layout. Several types
/// share that layout and give the second field another meaning entirely: a `json.doc` is
/// `{tape, node}`, and its node index is `-1` for Missing. Claiming `!range !{i64 0, i64 …}` there
/// would turn a valid Missing handle into poison, so the header facts a `json.doc` parameter does
/// get — the materialization, the header alias class, `dereferenceable`/`align` — must arrive
/// *without* the length fact.
#[test]
fn g1_len_range_is_not_stated_for_a_non_length_header_field() {
    let source = "fn identity(borrow d: json.doc) -> json.doc = d\n";
    let ir = emit_llvm_with_exports(source, &["identity"]);
    let body = function_ir(&ir, "identity");
    // Positive control: the header really is materialized here, so the absence below is the length
    // predicate refusing rather than the whole fact set being off.
    assert!(
        body.contains("load i64, ptr %view.len"),
        "the fixture must materialize a `{{ptr,i64}}` header:\n{body}"
    );
    assert!(
        !body.contains("!range"),
        "a node index is not a length — `-1` is a valid Missing handle:\n{body}"
    );
    // The layout-only facts are unaffected: the parameter is still a 16-byte, 8-aligned header.
    let define = signature(&ir, "identity");
    assert!(
        define.contains("dereferenceable(16)") && define.contains("align 8"),
        "the layout facts do not depend on the second field's meaning:\n{define}"
    );
}

/// Two views of the same buffer stay correct. Nobody may write what they address during the call, and
/// `noalias` says nothing about memory which is only read. This owner is executable, not
/// IR-shape: it runs the aliasing calls and checks the values.
#[test]
fn g1_two_views_of_one_buffer_stay_correct() {
    if !cc_available() {
        return;
    }
    let source = "\
fn sum_both(borrow a: slice<i64>, borrow b: slice<i64>) -> i64 {
  mut i := 0
  mut total := 0
  loop {
    if i >= a.len() { break }
    total = total + a[i] + b[i]
    i = i + 1
  }
  return total
}
fn main() -> i32 {
  mut data := [1, 2, 3, 4]
  xs : slice<i64> := data[0..4]
  print(sum_both(xs, xs))
  return 0
}
";
    let out = build_and_run("loop-facts-aliasing-views", source);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout, "20\n", "two aliasing read-only views keep their values:\n{stdout}");
}

/// The other half of the same cell: an aliasing `borrow`/`borrow mut` pair never reaches codegen at
/// all, because sema rejects it. `noalias` on both rests on that.
#[test]
fn g1_aliasing_exclusive_view_pair_is_still_rejected() {
    let source = "\
fn sum_len(borrow a: slice<i64>, borrow mut b: slice<i64>) -> i64 = a.len() + b.len()
fn main() -> i32 {
  mut data := [1, 2, 3, 4]
  mut xs : slice<i64> := data[0..4]
  print(sum_len(xs, xs))
  return 0
}
";
    let diagnostics = check_diagnostics("loop-facts-aliasing-exclusive-pair", source);
    assert!(
        diagnostics.contains("aliases argument"),
        "the existing sema gate still rejects an aliasing exclusive pair:\n{diagnostics}"
    );
}

// ── G2, plan 69 PR 2 (issue 1081) ───────────────────────────────────────────────────────────────
//
// Two changes, one capability. **Fusion** (§3.1) collapses each emitted guard to its minimal
// unsigned form: one `Ge` on `u64` for an element index, two unsigned compares and an `Or` for a
// range. **Versioning** (§3.2) proves, once in a new preheader, that every guarded access of a
// monotone-index loop is in range for every iteration it will run, and selects a fast copy whose
// proved guards are bypassed — or the original slow copy, which keeps every one of them.
//
// Nothing is deleted. The slow copy is byte-identical to what lowering emitted, so a failing run
// traps at the same iteration, with the same `(index, len)`, after the same observable prefix.
// That is why versioning, not relocation, is the shape: `scan_report` below prints `0` and *then*
// traps, exactly as it did before this pass existed.
//
// These owners are arch-neutral: MIR text, `explain-opt` reason codes, and executables. Vector
// widths stay in `vectorize_shapes.rs`, which names its target tier.

use align_mir::loop_facts::LOOP_FACTS_VERSION_BUDGET;

/// Whole-program MIR text for `src`.
fn mir_text(name: &str, src: &str) -> String {
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, name, src);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    align_mir::print::program_to_string(&lower_to_mir(&checked.hir))
}

/// The blocks of one MIR function that hold a **guard**: their terminator branches to a block whose
/// only statement is a bounds/range trap. Fusion assertions belong here and not on the whole
/// function, because the preheader's own admission arithmetic legitimately compares against `0`.
fn guard_blocks(body: &str) -> Vec<String> {
    let blocks: Vec<&str> = body.split("  bb").skip(1).collect();
    let trap_labels: Vec<String> = blocks
        .iter()
        .filter(|block| block.contains("bounds_fail") || block.contains("range_fail"))
        .map(|block| block.split(':').next().expect("a block is labelled").to_string())
        .collect();
    assert!(!trap_labels.is_empty(), "no trap block in:\n{body}");
    blocks
        .iter()
        .filter(|block| {
            block.lines().any(|line| {
                line.trim_start().starts_with("branch")
                    && trap_labels
                        .iter()
                        .any(|label| line.contains(&format!("? bb{label} ")))
            })
        })
        .map(|block| format!("  bb{block}"))
        .collect()
}

/// One function's MIR text, from its `fn` line to its closing brace.
fn mir_fn(mir: &str, name: &str) -> String {
    let needle = format!("fn {name}(");
    let start = if mir.starts_with(&needle) {
        0
    } else {
        mir.find(&format!("\n{needle}"))
            .unwrap_or_else(|| panic!("function `{name}` is not in the MIR:\n{mir}"))
            + 1
    };
    let rest = &mir[start..];
    let end = rest.find("\n}").expect("a MIR function closes") + 2;
    rest[..end].to_string()
}

/// The `explain-opt` decision lines (§3.2.3) for one program, in report order.
fn loop_facts_report(name: &str, src: &str) -> Vec<String> {
    let path = std::env::temp_dir().join(format!("align-lf-{}-{name}.align", std::process::id()));
    std::fs::write(&path, src).expect("write fixture");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_alignc"))
        .env("ALIGNC_CACHE", "off")
        .args(["explain-opt", path.to_str().expect("utf-8 path")])
        .output()
        .expect("run explain-opt");
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "explain-opt must succeed:\n{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    stdout
        .lines()
        .filter(|line| line.starts_with("loop facts "))
        .map(str::to_string)
        .collect()
}

/// The decision one named function's first loop received, with the `loop ` prefix stripped.
fn decision(report: &[String], function: &str) -> String {
    let prefix = format!("loop facts `{function}` #1: loop ");
    report
        .iter()
        .find_map(|line| line.strip_prefix(&prefix).map(str::to_string))
        .unwrap_or_else(|| panic!("no decision for `{function}`:\n{report:#?}"))
}

const SUM: &str = "\
fn sum(borrow xs: slice<i64>) -> i64 {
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

/// The same with a limit of its own, so that the places have to be checked.
const SUM_UP_TO: &str = "\
fn sum_up_to(borrow xs: slice<i64>, n: i64) -> i64 {
  mut total := 0
  mut i := 0
  loop {
    if i >= n { break }
    total = total + xs[i]
    i = i + 1
  }
  return total
}
";

const SCAN_REPORT: &str = "\
fn scan_report(borrow xs: slice<i64>, off: i64) -> i64 {
  mut total := 0
  mut i := 0
  loop {
    if i >= xs.len() { break }
    print(i)
    total = total + xs[i + off]
    i = i + 1
  }
  return total
}
";

const SHIFTED_SUM: &str = "\
fn shifted_sum(borrow xs: slice<i64>) -> i64 {
  mut total := 0
  mut i := 0
  loop {
    if i >= xs.len() { break }
    i = i + 1
    total = total + xs[i]
  }
  return total
}
";

const STRIDE_SUM: &str = "\
fn stride_sum(borrow xs: slice<i64>) -> i64 {
  mut total := 0
  mut i := 0
  loop {
    if i >= xs.len() { break }
    total = total + xs[i * 2]
    i = i + 1
  }
  return total
}
";

const MATVEC: &str = "\
fn matvec(borrow w: slice<i64>, borrow x: slice<i64>, d: i64, r: i64) -> i64 {
  mut acc := 0
  mut c := 0
  loop {
    if c >= d { break }
    acc = acc + w[r * d + c] * x[c]
    c = c + 1
  }
  return acc
}
";

const WINDOW_FIRST: &str = "\
fn window_first(borrow xs: slice<i64>, k: i64) -> i64 {
  mut seen := 0
  mut i := 0
  loop {
    if i >= xs.len() { break }
    w := xs[i..i + k]
    seen = seen + w.len()
    i = i + 1
  }
  return seen
}
";

const SKIP_ZEROS: &str = "\
fn skip_zeros(borrow xs: slice<i64>) -> i64 {
  mut i := 0
  mut seen := 0
  loop {
    if i >= xs.len() { break }
    seen = seen + xs[i]
    if xs[i] == 0 { i = i + 2 } else { i = i + 1 }
  }
  return seen
}
";

const DRAIN: &str = "\
fn drain(borrow mut data: array<i64>) -> i64 {
  mut sum := 0
  mut i := 0
  loop {
    if i >= data.len() { break }
    sum = sum + data[i]
    if i == 1 { data.truncate(2) }
    i = i + 1
  }
  return sum
}
";

/// Both branches leave the index initialized before the loop. Admission reads the selected live
/// value; it does not require one static initializer.
const TWO_ENTRY_WRITES: &str = "\
fn choose_start(borrow xs: slice<i64>, flag: bool) -> i64 {
  mut acc := 0
  mut i := 0
  if flag { i = 1 } else { i = 2 }
  loop {
    if i >= xs.len() { break }
    acc = acc + xs[i]
    i = i + 1
  }
  return acc
}
";

const PARAM_ENTRY: &str = "\
fn scan_from(borrow xs: slice<i64>, start: i64) -> i64 {
  mut total := 0
  mut i := start
  loop {
    if i >= xs.len() { break }
    total = total + xs[i]
    i = i + 1
  }
  return total
}
";

const TOTAL_INSPECT: &str = "\
Record { value: string }
fn inspect(borrow record: Record) -> i64 = record.value.len()
fn total() -> i64 {
  mut b: array_builder<Record> := array_builder()
  b.push(Record { value: \"align\".clone() })
  b.push(Record { value: \"lang\".clone() })
  rows := b.build()
  mut sum := 0
  mut i := 0
  loop {
    if i >= rows.len() { break }
    sum = sum + inspect(rows[i])
    i = i + 1
  }
  return sum
}
";

const BUILD_ARRAY: &str = "\
fn build(n: i64) -> array<i64> {
  mut b: array_builder<i64> := array_builder()
  mut i := 0
  loop {
    if i >= n { break }
    b.push(i * 10)
    i = i + 1
  }
  return b.build()
}
";

// ── Fusion (§3.1) ───────────────────────────────────────────────────────────────────────────────

/// An element guard is one unsigned compare. `(idx < 0) || (idx >= len)` is exact only because the
/// length is non-negative, and under that precondition `(u64)idx >= (u64)len` decides it alone: a
/// negative index reinterprets as a `u64` above every non-negative length. The trap keeps the
/// original **signed** operands, so the reported index is still `-1` and not `2^64 - 1`.
#[test]
fn g2_element_guard_is_one_unsigned_compare() {
    let body = mir_fn(&mir_text("g2-fuse-element", SUM_UP_TO), "sum_up_to");
    let guards = guard_blocks(&body);
    assert_eq!(guards.len(), 1, "the slow copy holds the one live guard:\n{body}");
    let guard = &guards[0];
    assert_eq!(
        guard.matches("as u64 (from i64)").count(),
        2,
        "one index cast and one length cast, and nothing else:\n{guard}"
    );
    assert!(
        !guard.contains("< 0_i64") && !guard.contains("||"),
        "the signed negative-index arm and its `Or` are both gone:\n{guard}"
    );
    assert!(
        guard.contains(" >= "),
        "what is left is one unsigned `>=`:\n{guard}"
    );
    let traps: Vec<&str> = body
        .lines()
        .filter(|line| line.contains("call runtime bounds_fail"))
        .collect();
    assert_eq!(traps.len(), 1, "exactly one trap action survives:\n{body}");
    assert!(
        !traps[0].contains("u64"),
        "the trap reports the original signed index and length:\n{body}"
    );
}

/// A range guard is two unsigned compares and one `Or`. There is no single unsigned predicate over
/// three operands that reproduces `start < 0 || start > end || end > len`, and claiming one would
/// be unsound — so the minimal form is stated as two, not one.
#[test]
fn g2_range_guard_is_two_unsigned_compares() {
    let body = mir_fn(&mir_text("g2-fuse-range", WINDOW_FIRST), "window_first");
    let guards = guard_blocks(&body);
    assert_eq!(guards.len(), 1, "the slow copy holds the one live guard:\n{body}");
    let guard = &guards[0];
    assert!(
        !guard.contains("< 0_i64"),
        "the signed negative-start arm is gone from a range guard:\n{guard}"
    );
    assert_eq!(
        guard.matches("as u64 (from i64)").count(),
        3,
        "start, end and len are each cast once:\n{guard}"
    );
    assert_eq!(
        guard.matches(" > ").count(),
        2,
        "exactly two unsigned compares — there is no single predicate over three operands:\n{guard}"
    );
    assert_eq!(guard.matches("||").count(), 1, "joined by one `Or`:\n{guard}");
    assert!(
        body.contains("call runtime range_fail"),
        "the range trap and its three signed operands are unchanged:\n{body}"
    );
}

/// The independent borrowed-place validator authenticates the same predicate
/// at the call, the selected field and the nested read. No guard may disappear.
#[test]
fn g2_borrowed_element_guards_use_one_unsigned_compare_each() {
    let program = format!("{TOTAL_INSPECT}\nRow {{ ids: array<i64> }}\n\
        fn nested(xs: slice<Row>, i: i64, j: i64) -> i64 = xs[i].ids[j]\n");
    let mir = mir_text("g2-borrowed-element", &program);
    for (name, count) in [("total", 1), ("nested", 2)] {
        let body = mir_fn(&mir, name);
        let guards = guard_blocks(&body);
        assert_eq!(guards.len(), count, "{body}");
        assert_eq!(body.matches("call runtime bounds_fail").count(), count, "{body}");
        for guard in guards {
            assert_eq!(guard.matches("as u64 (from i64)").count(), 2, "{guard}");
            assert_eq!(guard.matches(" >= ").count(), 1, "{guard}");
            assert!(!guard.contains("< 0_i64") && !guard.contains("||"), "{guard}");
        }
    }
}

/// Plan257 fuses byte guards together with their independent proof consumers.
#[test]
fn g2_byte_accessor_guard_uses_unsigned_range_predicates() {
    let src = "\
fn read_at(borrow b: slice<u8>, off: i64) -> u32 = b.u32_le(off)
";
    let body = mir_fn(&mir_text("g2-byte-fused", src), "read_at");
    let guard = guard_blocks(&body).join("\n");
    assert!(
        !guard.contains("< 0_i64") && body.contains("call runtime range_fail"),
        "a byte accessor preserves its range trap without the signed negative test:\n{body}"
    );
    assert!(
        guard.contains("as u64 (from i64)"),
        "a byte accessor guard uses unsigned comparisons:\n{guard}"
    );
}

// ── Versioning shape (§3.2) ─────────────────────────────────────────────────────────────────────

/// The shape itself: one source loop becomes a preheader, a fast copy and a slow copy. The fast
/// copy reaches its element load with no branch on the guard; the slow copy keeps the branch and
/// the trap. The count of trap actions in the whole function is what proves nothing was deleted.
#[test]
fn g2_versioned_loop_has_a_preheader_and_two_copies() {
    let body = mir_fn(&mir_text("g2-versioned-shape", SUM_UP_TO), "sum_up_to");
    let reported = decision(
        &loop_facts_report("versioned-shape", &format!("{SUM_UP_TO}fn main() {{ }}\n")),
        "sum_up_to",
    );
    let used: usize = reported
        .strip_prefix("versioned ")
        .and_then(|rest| rest.split('/').next())
        .and_then(|used| used.parse().ok())
        .unwrap_or_else(|| panic!("the report names the budget use: `{reported}`"));
    assert!(
        (1..=LOOP_FACTS_VERSION_BUDGET).contains(&used),
        "the loop is versioned within budget, and the report says how much it spent: `{reported}`"
    );
    assert!(
        reported.ends_with(&format!("/{LOOP_FACTS_VERSION_BUDGET}")),
        "the report names the budget it was measured against: `{reported}`"
    );
    assert_eq!(
        body.matches("call runtime bounds_fail").count(),
        1,
        "versioning moves a guard and never deletes one, so the trap call-site count is unchanged:\n{body}"
    );
    // Both copies compute the fused predicate; only the slow one still branches on it, which is
    // what `guard_blocks` counts.
    assert_eq!(
        body.matches("as u64 (from i64)").count(),
        4,
        "the fused predicate is cloned into the fast copy and only its branch is bypassed:\n{body}"
    );
    assert_eq!(
        guard_blocks(&body).len(),
        1,
        "exactly one copy still branches to a trap:\n{body}"
    );
    // The preheader is the one block that computes the admission test: it must hold the
    // division-free overflow guards §3.2.1 names, and end in a two-way selection.
    assert!(
        body.contains("9223372036854775806_i64") && body.contains("9223372036854775807_i64"),
        "the preheader proves `N <= i64::MAX - s` and the `a*imax` / `amax + b` overflow bounds:\n{body}"
    );
}

/// The budget is a named constant, counted in body statements including terminators, and pinned.
/// Code growth from versioning is real; an owner that can see it is what keeps it bounded.
#[test]
fn g2_version_budget_is_pinned() {
    assert_eq!(
        LOOP_FACTS_VERSION_BUDGET, 256,
        "changing the versioning budget changes emitted code size for every program"
    );
}

// ── Index forms admitted and refused (§3.4) ─────────────────────────────────────────────────────

/// Every admitted index form, and every refusal, in one table. The reason **codes** are the stable
/// surface §3.2.3 promises; the prose around them is not, which is why this asserts the code.
#[test]
fn g2_index_forms_get_their_stated_decision() {
    let program = format!(
        "{SUM}{SUM_UP_TO}{SCAN_REPORT}{SHIFTED_SUM}{STRIDE_SUM}{MATVEC}{WINDOW_FIRST}{SKIP_ZEROS}{DRAIN}\
{TWO_ENTRY_WRITES}{PARAM_ENTRY}\
fn main() {{ }}\n"
    );
    let report = loop_facts_report("index-forms", &program);
    for (function, expected) in [
        // `i` below the length, in which nothing can be wrong.
        ("sum", "needs no checks"),
        // `i`: the base case.
        ("sum_up_to", "versioned"),
        // `i + off`, `off` an unknown possibly-negative parameter: both ends of the range proved.
        ("scan_report", "versioned"),
        // `i * 2`: `a = 2`, and the bound is `a*imax + b`, not `imax`.
        ("stride_sum", "versioned"),
        // The guard length differs from the trip-count bound, and each guard is proved against its
        // own length — 1081's matvec is exactly this shape.
        ("matvec", "versioned"),
        // A range access `xs[i..i+k]`, including the loop-invariant overflow test.
        ("window_first", "versioned"),
        // The step precedes the access, so the value reaching it is not the header's.
        ("shifted_sum", "kept checks: step-precedes-access"),
        // The step is data-dependent, so there is no single monotone recurrence. Each place is still below the length.
        ("skip_zeros", "needs no checks"),
        // `truncate` changes the published length inside the body.
        ("drain", "kept checks: root-killed:ArrayTruncate"),
        // Branch stores and a parameter-derived store are definitely initialized. Both still
        // undergo the live non-negativity test in the admission preheader.
        ("choose_start", "versioned"),
        ("scan_from", "versioned"),
    ] {
        let found = decision(&report, function);
        assert!(
            found.starts_with(expected),
            "[{function}] expected `{expected}`, got `{found}`"
        );
    }
}

#[test]
fn g2_multiple_and_parameter_entries_use_the_live_value() {
    let source = format!(
        "{TWO_ENTRY_WRITES}{PARAM_ENTRY}\
fn main() -> i32 {{\n  data := [1, 2, 3, 4]\n  print(choose_start(data, true))\n  print(choose_start(data, false))\n  print(scan_from(data, 3))\n  return 0\n}}\n"
    );
    let out = build_and_run("loop-facts-entry-init", &source);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "9\n7\n4\n",
        "each entry reaches the same guarded values:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let negative = format!(
        "{PARAM_ENTRY}fn main() -> i32 {{\n  data := [1, 2, 3, 4]\n  print(7)\n  print(scan_from(data, -1))\n  return 0\n}}\n"
    );
    let out = build_and_run("loop-facts-negative-entry", &negative);
    assert!(!out.status.success(), "negative live entry keeps its guard");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "7\n");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("index out of bounds"),
        "the slow copy retains the original trap: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The IR-identity refusal. `Stmt::BorrowedElementReservation` is a function-unique token that
/// codegen's `unique_reservation` requires to occur exactly once; a cloned body would carry it
/// twice and the fast copy would carry no guard at all. So a loop that borrows an element into a
/// call is refused outright — and still compiles and runs.
#[test]
fn g2_borrowed_element_loop_is_not_versioned_and_still_runs() {
    let program = format!("{TOTAL_INSPECT}fn main() -> i32 {{ print(total()); return 0 }}\n");
    assert_eq!(
        decision(&loop_facts_report("borrowed-element", &program), "total"),
        "kept checks: borrowed-element"
    );
    let out = build_and_run("loop-facts-borrowed-element", &program);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "9\n",
        "the refused loop still produces its value"
    );
}

/// The induction slot must be beyond a callee's reach. A call taking the index as `borrow mut`
/// writes it through a pointer that no `Stmt` variant names, so a statement scan alone would prove
/// the recurrence against a value the callee had already changed — and the fast copy would then
/// index past the end with no guard at all. Admission therefore refuses any loop whose index slot
/// hands its address out **anywhere in the function**, including between its initialization and the
/// loop header. The executable half is what discriminates the defect: with a length-one view, the
/// buggy version returned a value read past the end instead of trapping.
#[test]
fn g2_an_index_a_callee_can_write_is_not_versioned() {
    let src = "\
fn increment(borrow mut value: i64) {
  value = value + 1
}
fn skip_ahead(borrow xs: slice<i64>) -> i64 {
  mut total := 0
  mut i := 0
  loop {
    if i >= xs.len() { break }
    increment(i)
    total = total + xs[i]
    i = i + 1
  }
  return total
}
fn main() -> i32 {
  data := [5]
  print(skip_ahead(data))
  return 0
}
";
    assert_eq!(
        decision(&loop_facts_report("borrowed-index", src), "skip_ahead"),
        "kept checks: multiple-index-writes",
        "an index a callee can write is not a monotone recurrence"
    );
    let out = build_and_run("loop-facts-borrowed-index", src);
    assert!(
        !out.status.success(),
        "the loop keeps its guard, so the out-of-range read traps:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("align: panic: index out of bounds: the len is 1 but the index is 1"),
        "with the same (index, len) it reports today:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The same class, on the other slot the proof reads directly: a bound a callee can write. The
/// guard lengths and the offset `b` go through the rematerializer, which applies the same
/// escaping-address rule, so this pins that the rule is one rule and not three.
#[test]
fn g2_a_bound_a_callee_can_write_is_not_versioned() {
    let src = "\
fn bump(borrow mut value: i64) {
  value = value + 1
}
fn walk(borrow xs: slice<i64>, n: i64) -> i64 {
  mut total := 0
  mut limit := n
  mut i := 0
  loop {
    if i >= limit { break }
    bump(limit)
    total = total + xs[i]
    i = i + 1
  }
  return total
}
fn main() { }
";
    assert_eq!(
        decision(&loop_facts_report("borrowed-bound", src), "walk"),
        "kept checks: root-killed:Call",
        "a bound a callee can write is not loop-invariant, and the report names the channel"
    );
}

/// A body this pass does not model, and a loop around one which keeps its checks, are both
/// fail-closed refusals with their own codes rather than silent non-decisions. Every source loop
/// gets exactly one line.
#[test]
fn g2_unmodelled_and_nested_bodies_are_refused_by_name() {
    let nested = "\
fn grid(borrow xs: slice<i64>, rows: i64) -> i64 {
  mut acc := 0
  mut r := 0
  loop {
    if r >= rows { break }
    mut c := 0
    loop {
      if c >= xs.len() { break }
      acc = acc + xs[xs[c]]
      c = c + 1
    }
    r = r + 1
  }
  return acc
}
";
    let program = format!("{nested}{BUILD_ARRAY}fn main() {{ }}\n");
    let report = loop_facts_report("nested-and-unmodelled", &program);
    // Innermost-first. A place which comes from the memory is known in its round only.
    let grid: Vec<&String> = report
        .iter()
        .filter(|line| line.contains("`grid`"))
        .collect();
    assert_eq!(grid.len(), 2, "one line per source loop:\n{report:#?}");
    assert!(grid[0].contains("kept checks: access-not-affine"), "the inner loop is decided first:\n{grid:#?}");
    assert!(
        grid[1].contains("kept checks: nested-loop"),
        "the enclosing loop is refused by name:\n{grid:#?}"
    );
    assert_eq!(
        decision(&report, "build"),
        "kept checks: unmodelled-statement",
        "an array-builder body is not modelled, and says so"
    );
}

// ── Trap parity (§3.3) ──────────────────────────────────────────────────────────────────────────

/// The whole reason versioning is the shape rather than relocation. With a negative `off`,
/// `scan_report` prints `0` and *then* traps: the failing run takes the unmodified slow loop, so
/// the observable prefix, the failing iteration, and the byte-identical trap text all survive.
/// A guard relocated to the preheader would trap before printing anything.
#[test]
fn g2_trap_parity_keeps_the_effect_prefix_and_the_exact_text() {
    let program = format!(
        "{SCAN_REPORT}fn main() -> i32 {{\n  data := [10, 20, 30]\n  print(scan_report(data, -1))\n  return 0\n}}\n"
    );
    let out = build_and_run("loop-facts-trap-prefix", &program);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "0\n",
        "the iterations before the failure happen, in order"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("align: panic: index out of bounds: the len is 3 but the index is -1"),
        "byte-identical trap text, with the original signed index:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.status.success(), "an out-of-bounds access is a hard error");
}

/// The view shapes §3.4 names: a zero-length view runs no iteration and traps not at all, and a
/// length-1 view's single iteration is identical. Both go through the *fast* copy, so these pin
/// that the admission arithmetic's zero-trip and one-trip cases are right.
#[test]
fn g2_zero_length_and_length_one_views_behave_identically() {
    let program = format!(
        "{SUM}{SUM_UP_TO}fn main() -> i32 {{\n  \
           mut b: array_builder<i64> := array_builder()\n  \
           empty := b.build()\n  \
           print(sum(empty))\n  \
           print(sum_up_to(empty, 0))\n  \
           one := [7]\n  \
           print(sum(one))\n  \
           print(sum_up_to(one, 1))\n  \
           return 0\n\
         }}\n"
    );
    let out = build_and_run("loop-facts-edge-lengths", &program);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "0\n0\n7\n7\n",
        "zero-trip and one-trip loops keep their values, without checks and with a fast copy:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The two refusal witnesses, executable. `shifted_sum` reads `1..n` while the header sees
/// `0..n-1`, so it traps at `xs[n]` exactly as it does today; `drain` truncates inside the body and
/// so re-reads the shortened length every iteration, exactly as it does today. Neither is
/// versioned, and both must behave as they did before this pass existed.
#[test]
fn g2_refused_loops_keep_their_exact_behaviour() {
    let shifted = format!(
        "{SHIFTED_SUM}fn main() -> i32 {{\n  data := [1, 2, 3]\n  print(shifted_sum(data))\n  return 0\n}}\n"
    );
    let out = build_and_run("loop-facts-shifted", &shifted);
    assert!(!out.status.success(), "`shifted_sum` still traps at `xs[n]`");
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("align: panic: index out of bounds: the len is 3 but the index is 3"),
        "with the same (index, len):\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let drain = format!(
        "{DRAIN}fn main() -> i32 {{\n  \
           mut b: array_builder<i64> := array_builder()\n  \
           b.push(1)\n  b.push(2)\n  b.push(3)\n  b.push(4)\n  \
           mut d := b.build()\n  \
           print(drain(d))\n  \
           return 0\n\
         }}\n"
    );
    let out = build_and_run("loop-facts-drain", &drain);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "3\n",
        "`drain` re-reads the truncated length every iteration, as it does today:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Every admitted index form, executed. An IR-shape owner cannot see an off-by-one in the
/// admission arithmetic; only running the fast copy against the slow copy's answers can.
#[test]
fn g2_admitted_loops_compute_the_same_values() {
    let program = format!(
        "{SUM_UP_TO}{SCAN_REPORT}{STRIDE_SUM}{MATVEC}{WINDOW_FIRST}fn main() -> i32 {{\n  \
           data := [1, 2, 3, 4]\n  \
           print(sum_up_to(data, 4))\n  \
           print(scan_report(data, 0))\n  \
           head : slice<i64> := data[0..1]\n  \
           print(stride_sum(head))\n  \
           print(matvec(data, data, 2, 1))\n  \
           print(window_first(data, 0))\n  \
           return 0\n\
         }}\n"
    );
    let out = build_and_run("loop-facts-values", &program);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        // sum_up_to = 10; scan_report prints 0..3 then 10; stride_sum over a length-1 view reads index 0
        // only (a length-2 view would step to `xs[2]` and take the slow copy); matvec row 1 of a
        // 2-wide matrix = 3*1 + 4*2 = 11; window_first sums four empty windows.
        "10\n0\n1\n2\n3\n10\n1\n11\n0\n",
        "every admitted form keeps its value:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

// ── Composition (§3.4) ──────────────────────────────────────────────────────────────────────────

/// Invariant I8. `par_work::annotate` derives a `par_map` work weight from the callables
/// and runs in `lower_program_unchecked_with_plans`, *before* `loop_facts`. Versioning a kernel
/// must therefore leave the annotated weight as it is. A body which can be versioned has a loop, so its
/// weight is the one for work without a known end, with and without a second copy.
#[test]
fn g2_par_map_work_weight_is_derived_before_versioning() {
    let src = "\
fn scale(x: i64) -> i64 {
  w := [1, 2]
  count := (x ^ x) + 2
  mut acc := x
  mut i := 0
  loop {
    if i >= count { break }
    acc = acc + w[i]
    i = i + 1
  }
  return acc
}
fn run(xs: slice<i64>) -> i64 = xs.par_map(scale).sum()
fn main() -> i32 {
  data := [1, 2, 3, 4]
  print(run(data))
  return 0
}
";
    assert!(
        decision(&loop_facts_report("par-map-weight", src), "scale").starts_with("versioned"),
        "the kernel body is the one being versioned, so the ordering is what this owner tests"
    );
    let mir = mir_text("g2-par-map-weight", src);
    let nodes: Vec<&str> = mir
        .lines()
        .filter(|line| line.contains(" = par_map run$$range0("))
        .collect();
    assert_eq!(nodes.len(), 1, "one parallel reduction node:\n{mir}");
    assert!(
        nodes[0].contains("work=4"),
        "the weight is the unversioned body's, computed before this pass ran:\n{}",
        nodes[0]
    );
    let out = build_and_run("loop-facts-par-map", src);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "22\n",
        "the partition and the reduction are unchanged:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// `byte_prepare` runs in codegen, **after** `loop_facts`, and its leaf-eligibility budget counts
/// the body it actually splices — the post-versioning one. A leaf that straddles that budget is
/// therefore inlined without versioning and not inlined with it, deterministically. This owner
/// pins the determinism, not a particular side of the straddle: the same input must version the
/// same way and produce the same answer in a whole-program build.
#[test]
fn g2_byte_prepare_composes_with_a_versioned_leaf() {
    let src = "\
fn leaf(borrow b: slice<u8>, off: i64) -> i64 {
  mut acc := 0
  mut i := 0
  loop {
    if i >= 2 { break }
    acc = acc + (b.u32_le(off + i * 4) as i64)
    i = i + 1
  }
  return acc
}
fn caller(borrow b: slice<u8>) -> i64 = leaf(b, 0) + leaf(b, 4)
fn main() -> i32 {
  mut w: array_builder<u8> := array_builder()
  mut i := 0
  loop {
    if i >= 16 { break }
    w.push(1)
    i = i + 1
  }
  bytes := w.build()
  print(caller(bytes))
  return 0
}
";
    let report = loop_facts_report("byte-prepare-straddle", src);
    assert!(
        decision(&report, "leaf").starts_with("versioned as a whole "),
        "one check in front stands for both ends of each read: {report:#?}"
    );
    let out = build_and_run("loop-facts-byte-prepare", src);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "67372036\n",
        "the composed byte reader is unchanged:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Ownership across the duplicated body, closed by construction rather than by bookkeeping. Drop
/// flags are per-binding slots shared by both copies, and a source-level test cannot discriminate a
/// flag defect in the copy that did not execute — so instead of duplicating that bookkeeping and
/// then testing it, admission refuses any body it does not model, and every rvalue that *produces*
/// an individually owned value (`StrClone`, `HeapAlloc`, `ArenaBegin`, the builders) is unmodelled.
/// A loop carrying an owned per-iteration value is therefore never versioned, which is what this
/// owner pins; `loop_expr::a_per_iteration_owned_string_is_freed_each_pass` remains the executable
/// backstop for the behaviour itself.
#[test]
fn g2_a_loop_with_an_owned_per_iteration_value_is_never_versioned() {
    let src = "\
fn tag(borrow xs: slice<i64>, count: i64) -> i64 {
  mut n := 0
  mut i := 0
  loop {
    if i >= count { break }
    label := \"row\".clone()
    n = n + label.len() + xs[i]
    i = i + 1
  }
  return n
}
fn main() -> i32 {
  data := [1, 2, 3]
  print(tag(data, 3))
  return 0
}
";
    assert_eq!(
        decision(&loop_facts_report("owned-per-iteration", src), "tag"),
        "kept checks: unmodelled-statement",
        "an owned per-iteration value is unmodelled, so the body is never duplicated"
    );
    let body = mir_fn(&mir_text("g2-owned-iteration", src), "tag");
    assert_eq!(
        body.matches("call runtime bounds_fail").count(),
        1,
        "one copy, one guard, one trap:\n{body}"
    );
    let out = build_and_run("loop-facts-owned-iteration", src);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "15\n",
        "the per-iteration owned string is still freed each pass:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

// ── Loop re-entry with a live induction slot (codex P1, plan 69 PR 2) ──────────────────────────
//
// `admit()`'s static entry scan proves only that the initializer *dominates* the header — i.e.
// that it runs before the FIRST entry. An enclosing (unversioned) loop can re-enter the header
// without re-executing that initializer, and a previous slow-copy run may have left the index
// wrapped (defined two's-complement wrap). The rematerialized, statically-proved entry value is
// then stale on the second and later entries, and `zero_trip = e >= N` can be wrongly true for a
// live index that is nowhere near `N`, admitting the unchecked fast copy.

/// The codex witness. `probe`'s inner loop is re-entered by its enclosing (unversioned, `rounds`-
/// counted) outer loop. Round 1 fails the induction conjunct (`N = i64::MAX`) and takes the slow
/// copy, whose real access wraps `i` to `i64::MIN`. Round 2's `N = i64::MAX - 1` still fails
/// induction, but the stale rematerialized entry (`i64::MAX - 1`, the initializer's value) makes
/// `zero_trip` wrongly true — admitting the fast copy to run with a live index of `i64::MIN`.
#[test]
fn g2_a_reentered_loop_admits_on_the_current_index() {
    let src = "\
fn probe(borrow xs: slice<i64>, rounds: i64) -> i64 {
  mut acc := 0
  mut i := 9223372036854775806
  mut n := 9223372036854775807
  mut r := 0
  loop {
    if r >= rounds { break }
    mut t := 0
    loop {
      if i >= n { break }
      acc = acc + xs[i - 9223372036854775806]
      i = i + 2
      t = t + 1
      if t >= 1 { break }
    }
    n = 9223372036854775806
    r = r + 1
  }
  return acc
}
fn main() -> i32 {
  data := [7]
  print(probe(data, 2))
  return 0
}
";
    let report = loop_facts_report("reentered-index", src);
    let found = decision(&report, "probe");
    assert!(
        found.starts_with("versioned"),
        "the inner loop is decided first (innermost-first) and admits: `{found}`:\n{report:#?}"
    );
    let out = build_and_run("loop-facts-reentered-index", src);
    assert!(
        !out.status.success(),
        "the live index has wrapped by round 2, so the guarded slow copy must trap rather than \
         run the unchecked fast copy on a stale, statically-proved entry:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("align: panic: index out of bounds: the len is 1 but the index is 2"),
        "i64::MIN - (i64::MAX - 1) wraps to 2, against a length-1 view:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The positive control. Same nesting — an outer, unversioned loop re-entering an inner versioned
/// one — but with a monotonically growing bound and no wraparound, so the loop is legitimately
/// safe on every re-entry. Discriminates an over-correction that refuses every re-entered loop
/// outright instead of reading the live entry.
#[test]
fn g2_a_reentered_loop_still_versions_and_computes() {
    let src = "\
fn probe_ok(borrow xs: slice<i64>) -> i64 {
  mut acc := 0
  mut i := 0
  mut n := 0
  mut r := 0
  loop {
    if r >= xs.len() { break }
    n = n + 1
    loop {
      if i >= n { break }
      acc = acc + xs[i]
      i = i + 1
    }
    r = r + 1
  }
  return acc
}
fn main() -> i32 {
  data := [1, 2, 3, 4]
  print(probe_ok(data))
  return 0
}
";
    let report = loop_facts_report("reentered-ok", src);
    let found = decision(&report, "probe_ok");
    assert!(
        found.starts_with("versioned"),
        "a legitimately re-entered loop with a growing, non-wrapping bound still admits: \
         `{found}`:\n{report:#?}"
    );
    let out = build_and_run("loop-facts-reentered-ok", src);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "10\n",
        "each outer round admits exactly one more element, and the total is unchanged:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The MIR-text shape: the preheader loads the index slot live, and checks it against `0` — the
/// same treatment `N`, every guard length, and the affine offset `b` already had. The header
/// block (`bb1`) is the whole-suite convention for "load the index slot, compare it": its first
/// statement's slot is the index slot everywhere in this file.
#[test]
fn g2_the_preheader_loads_the_live_entry() {
    let body = mir_fn(&mir_text("g2-preheader-live-entry", SUM_UP_TO), "sum_up_to");
    let header = body
        .split("\n  bb1:\n")
        .nth(1)
        .expect("bb1 is the loop header");
    let header_first_stmt = header
        .lines()
        .find(|line| line.trim_start().starts_with('%'))
        .expect("the header's first statement loads the index slot");
    let index_slot = header_first_stmt
        .rsplit('_')
        .next()
        .expect("`load _<slot>`")
        .to_string();
    // PR 3 appends the one-shot rotated entry after the admission preheader, so identify the
    // latter by the live-entry proof it owns rather than by its ordinal.
    let preheader = body
        .split("\n  bb")
        .find(|block| {
            block.contains(&format!("load _{index_slot}")) && block.contains(">= 0_i64")
        })
        .unwrap_or_else(|| panic!("no admission preheader in:\n{body}"));
    assert!(
        preheader.contains(&format!("load _{index_slot}")),
        "the preheader loads the index slot live rather than assuming its initializer:\n{preheader}"
    );
    assert!(
        preheader.contains(">= 0_i64"),
        "the live entry is checked against zero, exactly as every other admission operand is:\n{preheader}"
    );
}

// ── G3, plan 69 PR 3 (issue 1084) ─────────────────────────────────────────────────────────────

const FIRST_NONZERO: &str = "\
fn first_nonzero(borrow xs: slice<u8>) -> i64 {
  mut i := 0
  loop {
    if i >= xs.len() { break -1 }
    if xs[i] != 0 { break i }
    i = i + 1
  }
}
";

const BYTE_PROVED_ANY: &str = "\
fn any_nonzero(view: slice<u8>) -> bool {
  mut at := 0
  loop {
    if at >= view.len() / 1 { break }
    if view.u8(at * 1) != 0 { return true }
    at = at + 1
  }
  return false
}
";

/// Issue 1084's exact client spelling: the signed width-one byte guard is authenticated rather
/// than treated as a generic pure read. It reaches the same counted fact and one-shot view extent
/// as an ordinary slice index, while the slow copy retains the original range trap.
#[test]
fn g3_width_one_byte_accessor_reaches_counted_loop() {
    let report = loop_facts_report("g3-byte-all-zero-report", BYTE_ALL_ZERO);
    assert!(
        decision(&report, "all_zero").starts_with("versioned "),
        "the exact byte-accessor loop is versioned: {report:#?}"
    );

    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "g3-byte-all-zero", BYTE_ALL_ZERO);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let program = lower_to_mir(&checked.hir);
    let function = program
        .loop_facts
        .iter()
        .find(|facts| facts.function == "all_zero")
        .expect("the byte scan has loop facts");
    assert_eq!(function.counted.len(), 1, "one counted byte scan");
    assert_eq!(function.counted[0].extents.len(), 1, "the exact byte view supplies one extent");

    let body = mir_fn(&mir_text("g3-byte-all-zero-mir", BYTE_ALL_ZERO), "all_zero");
    assert_eq!(
        body.matches("call runtime range_fail").count(),
        1,
        "the fast copy bypasses the byte guard and the slow copy retains one trap:\n{body}"
    );
    let ir = emit_llvm_with_exports(BYTE_ALL_ZERO, &["all_zero"]);
    let body = function_ir(&ir, "all_zero");
    assert_eq!(
        body.matches("\"dereferenceable\"").count(),
        1,
        "the counted byte scan publishes one data extent:\n{body}"
    );

    let proved_report = loop_facts_report("g3-byte-proved-report", BYTE_PROVED_ANY);
    assert!(
        decision(&proved_report, "any_nonzero").starts_with("versioned "),
        "a Plan 64-eliminated guard is authenticated through the direct handoff: {proved_report:#?}"
    );
    let proved = mir_fn(&mir_text("g3-byte-proved-mir", BYTE_PROVED_ANY), "any_nonzero");
    assert!(
        guard_blocks(&proved).is_empty(),
        "Plan 64's already-proved branch remains removed:\n{proved}"
    );
    assert_eq!(
        proved.matches("call runtime range_fail").count(),
        1,
        "Plan 64 retains the now-unreachable trap block and its stable IDs:\n{proved}"
    );

    let executable = format!(
        "{BYTE_ALL_ZERO}{BYTE_PROVED_ANY}\
fn main() -> i32 {{\n\
  empty := [0 as u8]\n\
  one := [0 as u8]\n\
  first := [9 as u8, 0, 0, 0]\n\
  last := [0 as u8, 0, 0, 9]\n\
  none := [0 as u8, 0, 0, 0]\n\
  e: slice<u8> := empty[0..0]\n\
  print(all_zero(e))\n\
  print(all_zero(one))\n\
  print(all_zero(first))\n\
  print(all_zero(last))\n\
  print(all_zero(none))\n\
  print(any_nonzero(e))\n\
  print(any_nonzero(one))\n\
  print(any_nonzero(first))\n\
  print(any_nonzero(last))\n\
  print(any_nonzero(none))\n\
  return 0\n\
}}\n"
    );
    let out = build_and_run("g3-byte-boundaries", &executable);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "true\ntrue\nfalse\nfalse\ntrue\nfalse\nfalse\ntrue\ntrue\nfalse\n",
        "zero, one, first, last and no-match results survive both byte-guard paths"
    );
}

/// The producer-owned record is the single source for rotation and codegen. Pin the fields that
/// distinguish it from a codegen pattern match: live entry, trip count, induction slot, step,
/// relation, bound and the exact view extent all exist before LLVM lowering.
#[test]
fn g3_counted_fact_names_the_complete_recurrence() {
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "g3-counted-record", FIRST_NONZERO);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let program = lower_to_mir(&checked.hir);
    let function = program
        .loop_facts
        .iter()
        .find(|facts| facts.function == "first_nonzero")
        .expect("the function has a loop-facts record");
    assert_eq!(function.counted.len(), 1, "one source loop produces one counted fact");
    let fact = &function.counted[0];
    assert_eq!(fact.step, 1);
    assert_eq!(fact.relation, align_ast::BinOp::Ge);
    assert_eq!(fact.extents.len(), 1, "the one indexed view supplies one extent");
    assert!(matches!(fact.entry, align_mir::Operand::Value(_)));
    assert!(matches!(fact.trip_count, align_mir::Operand::Value(_)));
    assert!(matches!(fact.bound, align_mir::Operand::Value(_)));
    assert!(
        program.fns.iter().any(|mir| {
            mir.name.as_str() == "first_nonzero"
                && mir.slots.get(fact.index as usize)
                    == Some(&align_sema::Ty::Int(align_sema::IntTy { bits: 64, signed: true }))
        }),
        "the named induction slot is an i64 slot in the owning function"
    );
}

/// The fast copy has one peeled zero-trip block and a latch branch on the stepped value. The
/// original slow copy remains byte-for-byte available for a failed G2 admission, while the
/// data-dependent exit remains in the fast body.
#[test]
fn g3_counted_loop_moves_the_fast_trip_exit_to_the_latch() {
    let body = mir_fn(&mir_text("g3-latch", FIRST_NONZERO), "first_nonzero");
    let fast_latches: Vec<_> = body
        .split("\n  bb")
        .filter(|block| {
            block.contains("_1 <-")
                && block.contains("+ 1_i64")
                && block.contains(" >= ")
                && block.contains("branch")
        })
        .collect();
    assert_eq!(
        fast_latches.len(),
        1,
        "exactly the rotated fast copy tests its stepped value at the latch:\n{body}"
    );
    assert!(
        body.split("\n  bb").any(|block| block.contains("!= 0_u8") && block.contains("branch")),
        "the body-derived early exit remains a branch in the fast body:\n{body}"
    );
}

/// The dynamic extent is emitted exactly once, after the non-empty peel. Its byte count is the
/// exact view length times the concrete element width. Repeated accesses through the same view do
/// not mint repeated assumptions.
#[test]
fn g3_dynamic_view_extent_is_exact_and_deduplicated() {
    let source = "\
fn first_pair(borrow xs: slice<i64>) -> i64 {
  mut i := 0
  loop {
    if i >= xs.len() { break -1 }
    if xs[i] + xs[i] != 0 { break i }
    i = i + 1
  }
}
";
    let ir = emit_llvm_with_exports(source, &["first_pair"]);
    let body = function_ir(&ir, "first_pair");
    assert_eq!(
        body.matches("\"dereferenceable\"").count(),
        1,
        "one distinct view earns one operand bundle even when accessed twice:\n{body}"
    );
    assert!(
        body.lines().any(|line| line.contains("counted.bytes = mul i64") && line.ends_with(", 8")),
        "the i64 extent is len * 8 bytes:\n{body}"
    );
    let assume_block = body
        .split("\n\n")
        .find(|block| block.contains("\"dereferenceable\""))
        .expect("the extent block exists");
    assert!(
        !assume_block.contains("branch i1") && assume_block.contains("br label"),
        "the bundle is in the one-shot block reached after the zero-trip branch:\n{assume_block}"
    );
}

/// G3 is narrow: a counted loop without a body-derived exit keeps PR 2's shape and emits no
/// assumption, and a raw pointer never acquires a view extent from source spelling.
#[test]
fn g3_extent_is_absent_without_an_early_exit_or_owned_view() {
    let sum = emit_llvm_with_exports(SUM_UP_TO, &["sum_up_to"]);
    assert!(
        !function_ir(&sum, "sum_up_to").contains("\"dereferenceable\""),
        "a loop with only its trip exit is unchanged by G3:\n{sum}"
    );

    let scalar = "\
fn stop_at_three(n: i64) -> i64 {
  mut i := 0
  loop {
    if i >= n { break -1 }
    if i == 3 { break i }
    i = i + 1
  }
}
";
    let ir = emit_llvm_with_exports(scalar, &["stop_at_three"]);
    assert!(
        !function_ir(&ir, "stop_at_three").contains("\"dereferenceable\""),
        "a recognized scalar counted loop has no data extent to state:\n{ir}"
    );

    let raw = "\
fn raw_scan(p: raw, n: i64) -> i64 {
  mut i := 0
  loop {
    if i >= n { break -1 }
    unsafe {
      value: u8 := raw.load(p, i)
      if value != 0 { break i }
    }
    i = i + 1
  }
}
";
    let ir = emit_llvm_with_exports(raw, &["raw_scan"]);
    assert!(
        !function_ir(&ir, "raw_scan").contains("\"dereferenceable\""),
        "a raw pointer has no Align-owned view extent:\n{ir}"
    );

    let guardless = "\
fn count_to(n: i64) -> i64 {
  mut i := 0
  loop {
    if i >= n { break }
    i = i + 1
  }
  return i
}
fn main() { }
";
    let report = loop_facts_report("g3-guardless", guardless);
    assert_eq!(decision(&report, "count_to"), "kept checks: no-provable-guard");
}

/// Emission-scoped byte preparation may reorder every block in the function. Its block map must
/// carry the producer-owned extent site with it instead of dropping or misplacing the assumption.
#[test]
fn g3_extent_survives_byte_preparation() {
    let source = "\
fn read_marker(borrow encoded: slice<u8>) -> u8 = encoded.u8(0)
fn first_marker(borrow xs: slice<u8>, borrow encoded: slice<u8>) -> i64 {
  marker := read_marker(encoded)
  mut i := 0
  loop {
    if i >= xs.len() { break -1 }
    if xs[i] == marker { break i }
    i = i + 1
  }
}
";
    let report = loop_facts_report("g3-byte-prepare-report", source);
    assert!(decision(&report, "first_marker").starts_with("versioned "));
    let ir = emit_llvm_with_exports(source, &["first_marker"]);
    let body = function_ir(&ir, "first_marker");
    assert_eq!(
        body.matches("\"dereferenceable\"").count(),
        1,
        "byte preparation keeps the one-shot extent attached to the rotated entry:\n{body}"
    );
    assert_eq!(
        body.matches("!prof").count(),
        2,
        "byte preparation must remap the exposed reader and loop bounds edges:\n{body}"
    );
}

/// Versioning clones exceptional branches that remain live in the fast body. The proved bounds
/// guard disappears there, while the unproved division guard keeps cold-edge metadata in both the
/// fast and slow copies.
#[test]
fn g3_versioning_clones_unproved_exceptional_edges() {
    let source = "\
fn divide_sum(borrow xs: slice<i64>, n: i64, divisor: i64) -> i64 {
  mut i := 0
  mut total := 0
  loop {
    if i >= n { break }
    total = total + xs[i] / divisor
    i = i + 1
  }
  return total
}
";
    let report = loop_facts_report("g3-exceptional-clone-report", source);
    assert!(decision(&report, "divide_sum").starts_with("versioned "));
    let ir = emit_llvm_with_exports(source, &["divide_sum"]);
    let body = function_ir(&ir, "divide_sum");
    assert_eq!(
        body.matches("!prof").count(),
        3,
        "one slow bounds edge and both copies of the division edge keep metadata:\n{body}"
    );
}

/// Zero-trip, one-trip, first/last match and no match preserve both the carried value and the first
/// matching index. The empty case also executes no extent assumption because it leaves at the peel.
#[test]
fn g3_counted_exit_value_matrix_is_unchanged() {
    if !cc_available() {
        return;
    }
    let source = format!(
        "{FIRST_NONZERO}\nfn trace_first(borrow xs: slice<u8>) -> i64 {{\n  mut i := 0\n  loop {{\n    if i >= xs.len() {{ break -1 }}\n    print(i)\n    if xs[i] != 0 {{ break i }}\n    i = i + 1\n  }}\n}}\nfn main() -> i32 {{\n  empty := [0 as u8]\n  one := [0 as u8]\n  first := [7 as u8, 0, 0, 0]\n  last := [0 as u8, 0, 0, 7]\n  none := [0 as u8, 0, 0, 0]\n  e: slice<u8> := empty[0..0]\n  print(first_nonzero(e))\n  print(first_nonzero(one))\n  print(first_nonzero(first))\n  print(first_nonzero(last))\n  print(first_nonzero(none))\n  print(trace_first(last))\n  return 0\n}}\n"
    );
    let trace = mir_fn(&mir_text("g3-counted-effects", &source), "trace_first");
    assert!(
        trace.split("\n  bb").any(|block| {
            block.contains("_1 <-")
                && block.contains("+ 1_i64")
                && block.contains(" >= ")
                && block.contains("branch")
        }),
        "the observable-prefix witness must exercise the rotated path:\n{trace}"
    );
    let out = build_and_run("g3-counted-values", &source);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "-1\n-1\n0\n3\n-1\n0\n1\n2\n3\n3\n",
        "the rotated loop preserves the first exit and every boundary case:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// `>` is the second and final admitted relation. Equality at the bound is a real iteration, so
/// the zero-trip peel and trip-count calculation must use `>` too rather than silently treating it
/// as `>=`.
#[test]
fn g3_greater_than_relation_keeps_the_bound_iteration() {
    if !cc_available() {
        return;
    }
    let source = "\
fn find_through(borrow xs: slice<u8>, last: i64) -> i64 {
  mut i := 0
  loop {
    if i > last { break -1 }
    if xs[i] != 0 { break i }
    i = i + 1
  }
}
fn main() -> i32 {
  data := [0 as u8, 9]
  print(find_through(data, 1))
  return 0
}
";
    let body = mir_fn(&mir_text("g3-gt", source), "find_through");
    assert!(
        body.split("\n  bb").any(|block| {
            block.contains("_2 <-")
                && block.contains("+ 1_i64")
                && block.contains(" > ")
                && block.contains("branch")
        }),
        "the latch keeps the source relation:\n{body}"
    );
    let out = build_and_run("g3-greater-than", source);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1\n");
}

/// Recognition is closed over exactly `>=` and `>`, with one trip-count exit. Loops with other relations and with
/// a second induction-shaped exit are not counted, whether they need checks or not.
#[test]
fn g3_noncanonical_exit_relations_are_refused() {
    let source = "\
fn equal_exit(borrow xs: slice<u8>, n: i64) -> i64 {
  mut i := 0
  loop {
    if i == n { break -1 }
    if xs[i] != 0 { break i }
    i = i + 1
  }
}

fn two_trip_exits(borrow xs: slice<u8>, cap: i64) -> i64 {
  mut i := 0
  loop {
    if i >= xs.len() { break -1 }
    if i >= cap { break -2 }
    if xs[i] != 0 { break i }
    i = i + 1
  }
}
fn trip_test_after_effect(borrow xs: slice<u8>) -> i64 {
  mut i := 0
  loop {
    print(i)
    if i >= xs.len() { break -1 }
    if xs[i] != 0 { break i }
    i = i + 1
  }
}
fn main() { }
";
    let report = loop_facts_report("g3-refused-relations", source);
    for (function, expected) in [
        ("equal_exit", "versioned as a whole "),
        ("two_trip_exits", "needs no checks"),
        ("trip_test_after_effect", "needs no checks"),
    ] {
        assert!(
            decision(&report, function).starts_with(expected),
            "{function} must not produce a counted fact: {report:#?}"
        );
    }
}

/// Per-unit lowering keeps the same producer record, and a function ThinLTO partition carries that
/// selected function's record into its sealed codegen view and prelink bitcode. This directly owns
/// the path where a whole-program-only implementation would silently lose the extent.
#[test]
fn g3_counted_fact_reaches_per_unit_and_function_partition_codegen() {
    if !backend_available() {
        return;
    }
    let library = format!("module scan\npub {FIRST_NONZERO}");
    let main = "\
module main
import scan
fn main() -> i32 {
  data := [0 as u8, 4]
  print(scan.first_nonzero(data))
  return 0
}
";
    let built = build_per_unit_multi(
        "g3-partitions",
        &[("scan.align", &library), ("main.align", main)],
        "main.align",
    );
    let unit = built.unit("scan");
    let facts = unit
        .mir
        .loop_facts
        .iter()
        .find(|facts| facts.function.ends_with("$first_nonzero"))
        .unwrap_or_else(|| panic!("per-unit loop facts: {:#?}", unit.mir.loop_facts));
    assert_eq!(facts.counted.len(), 1);

    let partitions = function_partitions(&built.walk.units, &[]).expect("form function partitions");
    let partition = partitions
        .iter()
        .find(|partition| {
            matches!(
                &partition.view,
                PartitionCodegenView::Function { selected, .. }
                    if selected.name.as_str().ends_with("$first_nonzero")
            )
        })
        .expect("first_nonzero function partition");
    match &partition.view {
        PartitionCodegenView::Function { counted_loops, .. } => assert!(
            counted_loops.len() == 1,
            "the sealed view carries the selected function's counted record"
        ),
        PartitionCodegenView::Support { .. } => unreachable!("selected a function partition"),
    }

    let bitcode = built.dir.join("g3-first-nonzero.bc");
    align_codegen_llvm::emit_function_prelink_bc(
        &partition.view,
        &bitcode,
        &BuildTarget::Baseline,
        Profile::Release,
        None,
        "g3-first-nonzero",
    )
    .expect("emit the function prelink partition");
    let llvm_dis = align_driver::llvm_tool("llvm-dis").expect("LLVM backend provides llvm-dis");
    let output = std::process::Command::new(llvm_dis)
        .args([bitcode.as_os_str(), std::ffi::OsStr::new("-o"), std::ffi::OsStr::new("-")])
        .output()
        .expect("run llvm-dis");
    assert!(
        output.status.success(),
        "llvm-dis failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let ir = String::from_utf8_lossy(&output.stdout);
    // Bitcode holds no names of values, so find the exit by its form inside the function: a branch
    // on the equality of two values, the counter and the count. The guard of an empty slice
    // compares with the constant zero.
    assert_eq!(ir.matches("\ndefine ").count(), 1, "the partition defines first_nonzero alone:\n{ir}");
    let body = ir.split_once("\ndefine ").and_then(|(_, text)| text.split("\n}").next()).unwrap_or_default();
    let counted_exit = body.lines().any(|line| {
        line.trim().split_once(" = icmp eq i64 ").is_some_and(|(value, operands)| {
            operands.split(", ").all(|operand| operand.starts_with('%'))
                && body.contains(&format!("br i1 {value},"))
        })
    });
    assert!(
        ir.contains("\"dereferenceable\"") && counted_exit,
        "the prelink partition retains both G3 inputs for its ThinLTO optimization:\n{ir}"
    );

    let run = built.link_and_run();
    assert_eq!(String::from_utf8_lossy(&run.stdout), "1\n");
}
