//! A character and a short literal are written into free room by the program itself, and a loop which only writes into
//! a builder keeps the position in registers (plan 483).

mod common;
use common::*;

use align_mir::{Rvalue, Stmt, cursor};

/// How many writes a cursor serves, how many it does not, and how many cursors there are.
fn planned(source: &str) -> (usize, usize, usize) {
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "builder-writes", source);
    assert!(!checked.diags.has_errors(), "{source}\n{}", align_driver::format_diagnostics(&sm, &checked.diags));
    let mut counts = (0, 0, 0);
    for f in &lower_to_mir(&checked.hir).fns {
        let plan = cursor::plan(f);
        counts.2 += plan.cursors().len();
        for stmt in f.blocks.iter().flat_map(|block| &block.stmts) {
            if let Stmt::Let(
                value,
                Rvalue::BuilderWriteStr(..)
                | Rvalue::BuilderWriteInt(..)
                | Rvalue::BuilderWriteBool(..)
                | Rvalue::BuilderWriteChar(..)
                | Rvalue::BuilderWriteFloat(..),
            ) = stmt
            {
                if plan.cursor(*value).is_some() { counts.0 += 1 } else { counts.1 += 1 }
            }
        }
    }
    counts
}

const LOOP: &str = "\
fn more(borrow mut b: builder) { b.write_int(1) }
fn fill(borrow mut out: builder, borrow mut other: builder, w: str, xs: slice<i64>) -> i64 {
  mut i := 0
  loop {
    if i >= xs.len() { break }
    out.write_char('a')
    i = i + 1
  }
  return i
}
fn main() -> i32 {
  mut a := builder()
  mut b := builder()
  xs := [1, 2, 3]
  return fill(a, b, \"w\", xs[..]) as i32
}
";

#[test]
fn a_loop_which_only_writes_has_a_cursor() {
    if !backend_available() {
        return;
    }
    assert_eq!(planned(LOOP), (1, 1, 1), "one more write is outside the loop, in `more`");
    let long = "x".repeat(cursor::SHORT_TEXT);
    for (body, expected) in [
        (format!("out.write(\"{long}\")"), (1, 1, 1)),
        // What the runtime writes at every turn does not need a cursor of its own, but does not take one away.
        (format!("out.write(\"{long}x\")"), (0, 2, 0)),
        ("out.write(w); out.write_int(i)".into(), (0, 3, 0)),
        ("out.write(w); out.write_int(i); out.write_bool(true); out.write_float(0.5); out.write(\",\")".into(), (5, 1, 1)),
        ("if xs[i] > 1 { out.write_char('b') }; if out.len() > 99 { break }".into(), (1, 1, 1)),
        ("out.write_char('a'); other.write(\",\")".into(), (2, 1, 2)),
        ("out.write_char('a'); mut k := 0; loop { if k == 3 { break }; out.write(\"k\"); k = k + 1 }".into(), (2, 1, 1)),
        // Whatever else may touch the builder keeps the plain writes, for this builder alone.
        ("out.write_char('a'); more(out); other.write(\",\")".into(), (1, 2, 1)),
        ("out.write_char('a'); out = builder(); other.write(\",\")".into(), (1, 2, 1)),
    ] {
        assert_eq!(planned(&LOOP.replace("out.write_char('a')", &body)), expected, "{body}");
    }
}

/// The blocks of optimized IR which begin with one of the labels of a write.
fn blocks<'a>(ir: &'a str, label: &str) -> Vec<&'a str> {
    ir.split("\n\n").filter(|block| block.trim_start().starts_with(label)).collect()
}

#[test]
fn a_short_text_calls_the_runtime_only_without_room() {
    if !backend_available() {
        return;
    }
    let text = |len: usize| "0123456789".repeat(4)[..len].to_owned();
    for (write, by_itself) in [
        ("b.write_char(c)".into(), true),
        ("b.write_char('界')".into(), true),
        (format!("b.write(\"{}\")", text(1)), true),
        (format!("b.write(\"{}\")", text(cursor::SHORT_TEXT)), true),
        (format!("b.write(\"{}\")", text(cursor::SHORT_TEXT + 1)), false),
        ("b.write(\"\")".into(), false),
        ("b.write(w)".into(), false),
    ] {
        let source = format!("pub fn add(borrow mut b: builder, w: str, c: char) {{ {write} }}\n");
        let ir = emit_llvm_optimized(&source, &["add"]);
        let calls = ir.matches("call i64 @align_rt_builder_write").count();
        assert_eq!(calls, 1, "{write}:\n{ir}");
        let slow = blocks(&ir, "push.slow");
        assert_eq!(slow.iter().any(|block| block.contains("call i64 @align_rt_builder_write")), by_itself, "{write}:\n{ir}");
    }
    // The literals of a template are written the same way, those of an option among them.
    let template = "pub fn line(x: i64, w: str) -> i64 {\n  arena {\n    t := template \"id={x} name={w};\"\n    return t.len()\n  }\n}\n";
    let ir = emit_llvm_optimized(template, &["line"]);
    assert_eq!(blocks(&ir, "push.slow").len(), 3, "{ir}");
}

#[test]
fn a_loop_of_writes_keeps_the_length_in_a_register() {
    if !backend_available() {
        return;
    }
    let source = "\
pub fn digits(xs: slice<i64>) -> i64 {
  mut b := builder()
  mut i := 0
  loop {
    if i >= xs.len() { break }
    b.write_int(xs[i])
    b.write(\", \")
    i = i + 1
  }
  return b.len()
}
";
    let ir = emit_llvm_optimized(source, &["digits"]);
    let head = ir.lines().position(|line| line.contains("%cursor.len") && line.contains(" = phi i64 ")).expect("the length is in a register");
    // After the entry nobody reads the length out of the handle: the runtime returns it.
    let len = align_codegen_llvm::BUILDER_LAYOUT[1];
    let fields: Vec<_> = ir.lines().filter(|line| line.contains(" getelementptr ") && line.contains(&format!(", i64 {len}"))).filter_map(|line| line.split_whitespace().next()).collect();
    assert!(!fields.is_empty(), "{ir}");
    let reads: Vec<_> = ir.lines().skip(head).filter(|line| line.contains(" load i64") && fields.iter().any(|field| line.contains(&format!("ptr {field},")))).collect();
    assert!(reads.is_empty(), "{reads:?}\n{ir}");
}

/// Every length of a literal and every width of a character, in a loop and outside one, behind any number of taken
/// bytes, beside what the runtime writes.
#[test]
fn writes_give_the_same_text_with_and_without_room() {
    if !backend_available() {
        return;
    }
    let text = |len: usize| (0..len).map(|i| char::from(b'A' + (i % 26) as u8)).collect::<String>();
    let mut source = String::from("fn one(borrow mut b: builder, c: char) { b.write_char(c) }\n");
    let mut calls = String::new();
    let mut expected = String::new();
    let turns = 9;
    for len in 1..=cursor::SHORT_TEXT + 2 {
        let piece = text(len);
        source += &format!(
            "fn loop{len}(borrow mut b: builder, n: i64) {{\n  mut i := 0\n  loop {{\n    if i == n {{ break }}\n    b.write(\"{piece}\")\n    if i % 3 == 1 {{ b.write_int(i) }}\n    i = i + 1\n  }}\n}}\n\
             fn once{len}(borrow mut b: builder) {{ b.write(\"{piece}\"); b.write_char('界'); b.write(\"{piece}\") }}\n"
        );
        for before in [0, 1, 30, 250, 279, 280] {
            calls += &format!("  put({before}, {len})\n");
            let looped: String = (0..turns).map(|i| if i % 3 == 1 { format!("{piece}{i}") } else { piece.clone() }).collect();
            expected += &format!("{}{looped}{piece}界{piece}\n", ".".repeat(before));
        }
    }
    let arms: String = (1..=cursor::SHORT_TEXT + 2).map(|len| format!("  if len == {len} {{ loop{len}(b, {turns}); once{len}(b) }}\n")).collect();
    source += &format!(
        "fn put(before: i64, len: i64) {{\n  mut b := builder()\n  mut i := 0\n  loop {{\n    if i == before {{ break }}\n    b.write_char('.')\n    i = i + 1\n  }}\n{arms}  print(b.to_string())\n}}\n"
    );
    // The characters around each change of width, alone and in a loop with one of another width.
    let chars = ['\0', '\u{7f}', '\u{80}', '\u{7ff}', '\u{800}', '\u{ffff}', '\u{10000}', '\u{10ffff}'];
    source += "fn chars(cs: slice<char>) {\n  mut b := builder(3)\n  mut i := 0\n  loop {\n    if i >= cs.len() { break }\n    b.write_char(cs[i])\n    if i % 2 == 0 { b.write_char('é') } else { one(b, cs[i]) }\n    i = i + 1\n  }\n  print(b.to_string())\n}\n\
               fn local(cs: slice<char>) {\n  mut b := builder()\n  mut i := 0\n  loop {\n    if i >= cs.len() * 40 { break }\n    b.write_char(cs[i % cs.len()])\n    i = i + 1\n  }\n  print(b.to_string())\n}\n";
    let list: Vec<_> = chars.iter().map(|c| format!("'\\u{{{:x}}}'", u32::from(*c))).collect();
    calls += &format!("  cs := [{}]\n  chars(cs[..])\n  local(cs[..])\n", list.join(", "));
    expected += &chars.iter().enumerate().map(|(i, c)| if i % 2 == 0 { format!("{c}é") } else { format!("{c}{c}") }).collect::<String>();
    expected.push('\n');
    expected += &chars.iter().collect::<String>().repeat(40);
    expected.push('\n');
    source += &format!("fn main() -> i32 {{\n{calls}  return 0\n}}\n");
    let run = build_and_run("builder-writes", &source);
    assert_eq!(run.status.code(), Some(0), "{}", String::from_utf8_lossy(&run.stderr));
    let got = String::from_utf8(run.stdout).expect("UTF-8");
    for (line, (got, want)) in got.lines().zip(expected.lines()).enumerate() {
        assert_eq!(got, want, "line {line}");
    }
    assert_eq!(got.len(), expected.len());
}

/// The program also writes into the bounded builder of an encoder. A literal which passes the limit fails there as one
/// which the runtime writes, wherever the limit is.
#[test]
fn literals_keep_the_limit_of_an_encoder() {
    if !backend_available() {
        return;
    }
    let source = "\
import core.json
Row { id: i64, name: str, note: Option<i64>, last: bool }
fn main() -> i32 {
  whole := \"{\\\"id\\\":7,\\\"name\\\":\\\"a name\\\",\\\"note\\\":-3,\\\"last\\\":true}\"
  row := Row { id: 7, name: \"a name\", note: Some(-3), last: true }
  mut limit := 0
  loop {
    if limit > whole.len() + 1 { break }
    match json.encode_bounded(row, limit) {
      Ok(text) => { if limit < whole.len() || text != whole { return 1 } }
      Err(e) => { if limit >= whole.len() { return 2 } }
    }
    limit = limit + 1
  }
  return 0
}
";
    assert_eq!(build_and_run("builder-writes-limit", source).status.code(), Some(0));
}
