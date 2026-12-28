//! Whole-struct **value** semantics (Slice 2 of `docs/impl/08-nested-structs.md`): reading a whole
//! (inner) struct into a local, passing a struct by value, returning a struct by value, and
//! struct-to-struct assignment. Plain-data structs are Copy, so these are sound memcpys. Lifted into
//! working order by the Slice 1 field-path generalization (`Field`/`Load`/`Store` handle a struct
//! value); these tests lock the behavior in across the SysV by-value ABI (mixed widths, floats,
//! nesting).

mod common;
use common::*;

#[test]
fn read_whole_inner_struct() {
    if !backend_available() {
        return;
    }
    // `p := l.a` binds a copy of the inner struct; reading its fields gives 5 + 6 = 11.
    let src = concat!(
        "Point { x: i64, y: i64 }\nLine { a: Point, b: Point }\n",
        "fn main() -> i32 {\n",
        "  l := Line{a: Point{x:5,y:6}, b: Point{x:7,y:8}}\n",
        "  p := l.a\n",
        "  return (p.x + p.y) as i32\n}\n",
    );
    assert_eq!(build_and_run("read-inner", src).status.code(), Some(11));
}

#[test]
fn struct_param_and_return_by_value() {
    if !backend_available() {
        return;
    }
    // Pass a struct by value into `sum`, and build one by value in `mk`; 3 + 4 = 7, then mk(9) → 18.
    let src = concat!(
        "Point { x: i64, y: i64 }\n",
        "fn sum(p: Point) -> i64 = p.x + p.y\n",
        "fn mk(v: i64) -> Point = Point{x: v, y: v}\n",
        "fn main() -> i32 {\n",
        "  a := sum(Point{x:3,y:4})\n",
        "  b := sum(mk(9))\n",
        "  return (a + b) as i32\n}\n",
    );
    assert_eq!(
        build_and_run("struct-param-ret", src).status.code(),
        Some(25)
    );
}

#[test]
fn struct_to_struct_assignment() {
    if !backend_available() {
        return;
    }
    // `p = q` copies the whole struct value: 10 + 20 = 30.
    let src = concat!(
        "Point { x: i64, y: i64 }\n",
        "fn main() -> i32 {\n",
        "  mut p := Point{x:1,y:2}\n",
        "  q := Point{x:10,y:20}\n",
        "  p = q\n",
        "  return (p.x + p.y) as i32\n}\n",
    );
    assert_eq!(build_and_run("struct-assign", src).status.code(), Some(30));
}

#[test]
fn copy_struct_construction_stops_after_early_return() {
    if !backend_available() {
        return;
    }
    // Once a field initializer returns, later fields must not be lowered into the terminated block.
    let src = concat!(
        "Point { x: i64, y: i64 }\n",
        "fn side() -> i64 { print(9); return 9 }\n",
        "fn build() -> i32 {\n",
        "  p := Point { x: { return 0; 0 }, y: side() }\n",
        "  return 1\n",
        "}\n",
        "fn main() -> i32 = build()\n",
    );
    let out = build_and_run("copy-struct-early-return", src);
    assert_eq!(out.status.code(), Some(0));
    assert!(
        out.stdout.is_empty(),
        "later field side effect must not run"
    );
}

#[test]
fn nested_struct_by_value_param() {
    if !backend_available() {
        return;
    }
    // A nested struct passed by value; the callee reads its nested fields: 9 - 2 = 7.
    let src = concat!(
        "Point { x: i64, y: i64 }\nLine { a: Point, b: Point }\n",
        "fn span(l: Line) -> i64 = l.b.x - l.a.x\n",
        "fn main() -> i32 {\n",
        "  return span(Line{a: Point{x:2,y:0}, b: Point{x:9,y:0}}) as i32\n}\n",
    );
    assert_eq!(build_and_run("nested-byval", src).status.code(), Some(7));
}

#[test]
fn mixed_width_and_float_struct_by_value() {
    if !backend_available() {
        return;
    }
    // Mixed-width fields (i8/i32/i64/i16) and a float struct exercise the by-value ABI classification.
    let src = concat!(
        "R { a: i8, b: i32, c: i64, d: i16 }\nV { x: f64, y: f64 }\n",
        "fn tot(r: R) -> i64 = (r.a as i64) + (r.b as i64) + r.c + (r.d as i64)\n",
        "fn add(a: V, b: V) -> V = V{x: a.x + b.x, y: a.y + b.y}\n",
        "fn main() -> i32 {\n",
        "  t := tot(R{a:1,b:2,c:3,d:4})\n",
        "  s := add(V{x:1.5,y:2.5}, V{x:3.0,y:4.0})\n",
        "  if s.x > 4.0 { if s.y > 6.0 { return t as i32 } }\n",
        "  return 0\n}\n",
    );
    assert_eq!(build_and_run("mixed-byval", src).status.code(), Some(10));
}

#[test]
fn struct_returned_then_mutated() {
    if !backend_available() {
        return;
    }
    // Return a struct by value, bind it to a mutable local, mutate a field, and read it: 10 + 5 = 15.
    let src = concat!(
        "Point { x: i64, y: i64 }\n",
        "fn mk(v: i64) -> Point = Point{x: v, y: v}\n",
        "fn main() -> i32 {\n",
        "  mut p := mk(5)\n",
        "  p.x = 10\n",
        "  return (p.x + p.y) as i32\n}\n",
    );
    assert_eq!(
        build_and_run("returned-mutated", src).status.code(),
        Some(15)
    );
}

const RESULT_TABLES: &str = r#"module tables
pub Big { value: i64, f0: str, f1: str, f2: str, f3: str, f4: str, f5: str, f6: str, f7: str, f8: str, f9: str, f10: str, f11: str, f12: str }
pub fn make(n: i64) -> Big = Big { value: n, f0: "field0", f1: "field1", f2: "field2", f3: "field3", f4: "field4", f5: "field5", f6: "field6", f7: "field7", f8: "field8", f9: "field9", f10: "field10", f11: "field11", f12: "field12" }
pub fn consume(borrow item: Big) -> i64 = item.value + item.f0.len() + item.f12.len()
pub fn consume_value(item: Big) -> i64 = item.value + item.f0.len() + item.f12.len()
"#;

#[test]
fn imported_large_value_parameters_share_target_byval_transport() {
    if !backend_available() {
        return;
    }
    let caller = r#"
import tables
fn main() -> i32 = tables.consume_value(tables.make(20)) as i32
"#;
    let files = [("tables.align", RESULT_TABLES), ("main.align", caller)];
    assert_eq!(
        build_and_run_multi("large-byval-whole", &files, "main.align")
            .status
            .code(),
        Some(33)
    );
    let built = build_per_unit_multi("large-byval-units", &files, "main.align");
    assert_eq!(built.link_and_run().status.code(), Some(33));
    let provider = align_driver::emit_llvm_ir(
        &built.unit("tables").mir,
        BuildTarget::Baseline,
        align_driver::Profile::Dev,
        false,
        &[],
        false,
    )
    .expect("provider LLVM");
    let consumer = align_driver::emit_llvm_ir(
        &built.unit("main").mir,
        BuildTarget::Baseline,
        align_driver::Profile::Dev,
        false,
        &[],
        false,
    )
    .expect("consumer LLVM");
    assert!(
        provider
            .lines()
            .any(|line| line.contains("define") && line.contains("byval(")),
        "provider definition must use target-selected byval: {provider}"
    );
    assert!(
        consumer
            .lines()
            .any(|line| line.contains("call") && line.contains("byval(")),
        "consumer call must use the same target-selected byval: {consumer}"
    );
}

#[test]
fn imported_large_results_materialize_once_and_preserve_indirect_calls() {
    if !backend_available() {
        return;
    }
    let caller = r#"
import tables
fn identity<T>(value: T) -> T = value
fn main() -> i32 {
    make := tables.make
    first := make(10)
    offset := 1
    captured := fn n: i64 { tables.make(n + offset) }
    second := identity(captured(10))
    a := tables.consume(first)
    b := tables.consume(second)
    return (a + b) as i32
}
"#;
    let files = [("tables.align", RESULT_TABLES), ("main.align", caller)];
    assert_eq!(
        build_and_run_multi("large-result-whole", &files, "main.align")
            .status
            .code(),
        Some(47)
    );
    let built = build_per_unit_multi("large-result-units", &files, "main.align");
    assert_eq!(built.link_and_run().status.code(), Some(47));
}

#[test]
fn imported_large_result_copy_elimination_keeps_two_live_records() {
    if !backend_available() {
        return;
    }
    let caller = r#"
import tables
pub fn probe(n: i64) -> i64 {
    first := tables.make(n)
    second := tables.make(n + 1)
    a := tables.consume(first)
    b := tables.consume(second)
    return a + b
}
fn main() -> i32 = probe(10) as i32
"#;
    let built = build_per_unit_multi(
        "large-result-placement",
        &[("tables.align", RESULT_TABLES), ("main.align", caller)],
        "main.align",
    );
    assert_eq!(built.link_and_run().status.code(), Some(47));
    let ir = align_driver::emit_llvm_ir(
        &built.unit("main").mir,
        BuildTarget::Baseline,
        align_driver::Profile::Release,
        true,
        &["probe".to_owned()],
        false,
    )
    .expect("optimized caller");
    let ir = ir
        .split("define internal fastcc i64 @\"align_fn$5$70726f6265\"(")
        .nth(1)
        .expect("specialized probe core")
        .split("\n}")
        .next()
        .expect("probe body");
    // External definitions are unavailable in this module: both calls must
    // survive, and the two records must be independent until both consumers.
    assert_eq!(
        ir.lines()
            .filter(|line| line.contains("call void") && line.contains("sret("))
            .count(),
        2,
        "{ir}"
    );
    assert_eq!(
        ir.lines().filter(|line| line.contains("alloca ")).count(),
        2,
        "{ir}"
    );
    assert!(
        !ir.contains("llvm.memcpy"),
        "caller transfers must disappear: {ir}"
    );
    assert!(
        !ir.contains("call.result.storage"),
        "only final records remain: {ir}"
    );
}

/// Long records move with block copies (Plan 377). Each move must read its source before a later
/// write to it: a swap, a call result assigned over its own argument, and overlapping fields.
#[test]
fn long_records_keep_value_semantics() {
    if !backend_available() {
        return;
    }
    for length in [7, 8, 9, 40, 700] {
        let ones = vec!["1"; length].join(", ");
        let twos = vec!["2"; length].join(", ");
        let source = format!(
            "Record {{ id: i64, values: [i64; {length}] }}\n\
             Pair {{ left: Record, right: Record }}\n\
             fn same(value: Record) -> Record {{ return value }}\n\
             fn next(value: Record) -> Record {{\n\
             \x20 mut out := value\n\
             \x20 out.id = value.id + 1\n\
             \x20 out.values[0] = value.values[{length} - 1] + 10\n\
             \x20 return out\n\
             }}\n\
             fn swap(value: Pair) -> Pair = Pair {{ left: value.right, right: value.left }}\n\
             fn main() -> i32 {{\n\
             \x20 mut a := Record {{ id: 1, values: [{ones}] }}\n\
             \x20 mut b := Record {{ id: 2, values: [{twos}] }}\n\
             \x20 saved := a\n\
             \x20 a = b\n\
             \x20 b = saved\n\
             \x20 if a.id != 2 || b.id != 1 || a.values.sum() != {length} * 2 || b.values.sum() != {length} {{ return 1 }}\n\
             \x20 a = next(a)\n\
             \x20 a = same(a)\n\
             \x20 if a.id != 3 || a.values[0] != 12 || a.values[{length} - 1] != 2 || saved.values[0] != 1 {{ return 2 }}\n\
             \x20 mut pair := swap(Pair {{ left: a, right: b }})\n\
             \x20 pair.left = pair.right\n\
             \x20 pair.right = b\n\
             \x20 if pair.left.id != 3 || pair.left.values[0] != 12 || pair.right.id != 1 || pair.right.values.sum() != {length} {{ return 3 }}\n\
             \x20 return 42\n\
             }}\n"
        );
        let output = build_and_run(&format!("long-records-{length}"), &source);
        assert_eq!(output.status.code(), Some(42), "{length}: {}", String::from_utf8_lossy(&output.stderr));
    }
}

/// A long tagged result is built before the Drops that precede its return (Plan 378). Each exit
/// must publish its own value, also after a call with the same result type and inside a loop.
#[test]
fn long_tagged_results_survive_cleanup_before_return() {
    if !backend_available() {
        return;
    }
    let source = "\
Record { name: string, values: [i64; 40] }
fn filled(value: i64) -> [i64; 40] {
  mut out := [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
  mut i := 0
  loop {
    if i == 40 { break }
    out[i] = value + i
    i = i + 1
  }
  return out
}
fn make(depth: i64, key: i64) -> Result<Record, Error> {
  owned := \"abc\".clone()
  if key == 1 { return Err(Error.Invalid) }
  if key == 2 { return Err(Error.NotFound) }
  if depth > 0 {
    mut kept := Record { name: owned.clone(), values: filled(0) }
    mut i := 0
    loop {
      if i == depth { break }
      kept = make(0, key + i)?
      i = i + 1
    }
    return Ok(kept)
  }
  return Ok(Record { name: owned.clone(), values: filled(key) })
}
fn code(depth: i64, key: i64) -> i64 = match make(depth, key) {
  Ok(record) => record.values.sum() + record.name.len()
  Err(error) => match error {
    Invalid => 1
    NotFound => 2
    _ => 3
  }
}
fn main() -> i32 {
  if code(0, 1) != 1 || code(0, 2) != 2 { return 1 }
  if code(0, 10) != 1183 || code(3, 10) != 1263 { return 2 }
  if code(2, 0) != 1 || code(1, 0) != 783 { return 3 }
  return 42
}
";
    let output = build_and_run("long-tagged-results", source);
    assert_eq!(output.status.code(), Some(42), "{}", String::from_utf8_lossy(&output.stderr));
}
