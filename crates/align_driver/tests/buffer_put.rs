//! A `put_*` writes into free room by itself, and a loop which only puts keeps the position in registers (plan 469).

mod common;
use common::*;

use align_mir::{Rvalue, Stmt, cursor};

/// How many puts of `main` a cursor serves, how many it does not, and how many cursors there are.
fn planned(source: &str) -> (usize, usize, usize) {
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "buffer-put", source);
    assert!(!checked.diags.has_errors(), "{source}\n{}", align_driver::format_diagnostics(&sm, &checked.diags));
    let mir = lower_to_mir(&checked.hir);
    let mut counts = (0, 0, 0);
    for f in &mir.fns {
        let plan = cursor::plan(f);
        counts.2 += plan.cursors().len();
        for stmt in f.blocks.iter().flat_map(|block| &block.stmts) {
            if let Stmt::Let(value, Rvalue::BufferPut { .. }) = stmt {
                if plan.put(*value).is_some() { counts.0 += 1 } else { counts.1 += 1 }
            }
        }
    }
    counts
}

#[test]
fn the_layout_of_a_handle_matches_the_runtime() {
    assert_eq!(align_codegen_llvm::BUFFER_LAYOUT, align_runtime::BUFFER_LAYOUT.map(|offset| offset as u64));
}

const LOOP: &str = "\
fn grow(borrow mut b: buffer, n: i64) { b.append_filled(n, 7 as u8) }
fn look(borrow b: buffer) -> i64 = b.len()
fn fill(borrow mut out: buffer, borrow mut other: buffer, xs: slice<i64>, stop: i64) -> i64 {
  mut i := 0
  loop {
    if i >= xs.len() { break }
    out.put_i64_le(xs[i])
    i = i + 1
  }
  return i
}
fn main() -> i32 {
  mut a := buffer(0)
  mut b := buffer(0)
  xs := [1, 2, 3]
  return fill(a, b, xs[..], 2) as i32
}
";

#[test]
fn a_loop_which_only_puts_has_a_cursor() {
    assert_eq!(planned(LOOP), (1, 0, 1));
    for (body, expected) in [
        // Any width, a condition, an exit, and reads of the handle change nothing.
        ("if xs[i] > 1 { out.put_u8(1) } else { out.put_f64_be(xs[i] as f64) }", (2, 0, 1)),
        ("if xs[i] == stop { return i }; out.put_u8(1)", (1, 0, 1)),
        ("if out.len() > 100 { break }; out.put_u8(1)", (1, 0, 1)),
        ("out.put_u8(xs[i] as u8); other.put_u8(2)", (2, 0, 2)),
        // A loop inside belongs to the cursor of the one around it.
        ("out.put_u8(1); mut k := 0; loop { if k == 3 { break }; out.put_u8(2); k = k + 1 }", (2, 0, 1)),
        // Whatever else may touch the buffer keeps the plain put, for this buffer alone.
        ("out.put_u8(1); out.append(\"x\".bytes())", (0, 1, 0)),
        ("out.put_u8(1); out.append_filled(2, 7 as u8)", (0, 1, 0)),
        ("out.put_u8(1); grow(out, 3); other.put_u8(2)", (1, 1, 1)),
        ("out.put_u8(1); if look(out) > 99 { break }; other.put_u8(2)", (1, 1, 1)),
        // A new buffer comes from a statement which the plan does not know, so it refuses the whole loop.
        ("out.put_u8(1); out = buffer(4); other.put_u8(2)", (0, 2, 0)),
        // Inside, a loop on its own still qualifies.
        ("grow(out, 1); mut k := 0; loop { if k == 3 { break }; out.put_u8(2); k = k + 1 }", (1, 0, 1)),
    ] {
        assert_eq!(planned(&LOOP.replace("out.put_i64_le(xs[i])", body)), expected, "{body}");
    }
    // A buffer which is made in the loop is not there when the loop begins.
    let made = LOOP.replace("out.put_i64_le(xs[i])", "mut c := buffer(1); c.put_u8(1); c.put_u8(2); i = i + c.len() - 2");
    assert_eq!(planned(&made), (0, 2, 0));
    // Without a loop there is nothing to keep.
    let straight = "fn main() -> i32 {\n  mut b := buffer(0)\n  b.put_u8(1)\n  b.put_u8(2)\n  return b.len() as i32\n}\n";
    assert_eq!(planned(straight), (0, 2, 0));
}

/// No source reaches this alone today: a new handle in the slot also is a value which the plan does not know.
#[test]
fn a_statement_which_names_the_slot_refuses_it() {
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "buffer-put", LOOP);
    let mut mir = lower_to_mir(&checked.hir);
    let f = mir.fns.iter_mut().find(|f| !cursor::plan(f).cursors().is_empty()).expect("the loop has a cursor");
    let slot = cursor::plan(f).cursors()[0].slot;
    let block = f
        .blocks
        .iter_mut()
        .find(|block| block.stmts.iter().any(|stmt| matches!(stmt, Stmt::Let(_, Rvalue::BufferPut { .. }))))
        .expect("the put is in a block");
    block.stmts.push(Stmt::Drop(slot));
    assert!(cursor::plan(f).cursors().is_empty());
}

#[test]
fn a_loop_reads_the_handle_before_it_and_after_growth_only() {
    if !backend_available() {
        return;
    }
    let source = "\
pub fn fill(xs: slice<f32>) -> i64 {
  mut b := buffer(xs.len() * 4)
  mut i := 0
  loop {
    if i >= xs.len() { break }
    b.put_f32_le(xs[i])
    i = i + 1
  }
  return b.len()
}
";
    let ir = emit_llvm_optimized(source, &["fill"]);
    let fast = ir
        .split("put.fast:")
        .nth(1)
        .and_then(|tail| tail.split("\n\n").next())
        .unwrap_or_else(|| panic!("no fast path:\n{ir}"));
    assert!(!fast.contains(" load ") && !fast.contains(" call "), "{fast}");
    assert_eq!(fast.matches(" store ").count(), 2, "the value and the length:\n{fast}");
    assert_eq!(ir.matches("call void @align_rt_buffer_put(").count(), 1, "{ir}");
    assert!(!ir.contains("@align_rt_buffer_len("), "{ir}");
}

/// Everything which a put may meet, against a list of the bytes which has to come out.
#[test]
fn puts_write_the_same_bytes_with_and_without_room() {
    if !backend_available() {
        return;
    }
    let source = "\
fn same(borrow b: buffer, want: slice<u8>) -> bool {
  view := b.bytes()
  if b.len() != want.len() || view.len() != want.len() || b.capacity() < b.len() { return false }
  mut i := 0
  loop {
    if i == want.len() { return true }
    if view[i] != want[i] { return false }
    i = i + 1
  }
}
fn widths(borrow mut b: buffer, turns: i64) {
  mut i := 0
  loop {
    if i == turns { break }
    b.put_u8(255)
    b.put_i8(-2)
    b.put_i16_le(-2)
    b.put_u16_be(513)
    b.put_i32_le(67305985)
    b.put_u32_be(67305985)
    b.put_i64_le(578437695752307201)
    b.put_u64_be(578437695752307201)
    b.put_f32_le(1.0)
    b.put_f32_be(1.0)
    b.put_f64_le(-2.0)
    b.put_f64_be(-2.0)
    i = i + 1
  }
}
fn some(borrow mut a: buffer, borrow mut b: buffer, n: i64) -> i64 {
  mut i := 0
  loop {
    if i == n { return -1 }
    if i % 3 == 0 { a.put_u8(i as u8) } else { b.put_u16_le(i as u16) }
    if a.len() >= 40 { return i }
    mut k := 0
    loop {
      if k == i % 2 { break }
      a.put_u8(9)
      k = k + 1
    }
    i = i + 1
  }
}
fn replaced(n: i64) -> buffer {
  mut b := buffer(1)
  mut i := 0
  loop {
    if i == n { break }
    b.put_u8(i as u8)
    if i == 5 { b = buffer(0) }
    i = i + 1
  }
  return b
}
fn main() -> i32 {
  once: slice<u8> := [255, 254, 254, 255, 2, 1, 1, 2, 3, 4, 4, 3, 2, 1,
    1, 2, 3, 4, 5, 6, 7, 8, 8, 7, 6, 5, 4, 3, 2, 1,
    0, 0, 128, 63, 63, 128, 0, 0, 0, 0, 0, 0, 0, 0, 0, 192, 192, 0, 0, 0, 0, 0, 0, 0]
  mut want := buffer(0)
  mut turn := 0
  loop {
    if turn == 9 { break }
    want.append(once)
    turn = turn + 1
    // No room, some, exactly enough, and more.
    sizes := [0, 1, 53, turn * 54, turn * 54 + 7]
    mut s := 0
    loop {
      if s == 5 { break }
      mut b := buffer(sizes[s])
      widths(b, turn)
      if !same(b, want.bytes()) { return 1 }
      widths(b, 0)
      if !same(b, want.bytes()) { return 2 }
      s = s + 1
    }
  }
  mut a := buffer(3)
  mut b := buffer(0)
  if some(a, b, 1000) != 48 || a.len() != 41 || b.len() != 64 { return 3 }
  view := b.bytes()
  if view.u16_le(0) != 1 || view.u16_le(2) != 2 || view.u16_le(62) != 47 { return 4 }
  r := replaced(9)
  tail: slice<u8> := [6, 7, 8]
  if !same(r, tail) { return 5 }
  return 0
}
";
    assert_eq!(build_and_run("buffer-put", source).status.code(), Some(0));
}

/// The window of a read is as large as the buffer ever was, also if puts of the program alone made it larger.
#[test]
fn a_read_after_puts_has_the_whole_window() {
    if !backend_available() {
        return;
    }
    let source = "\
import std.fs
fn put(borrow mut b: buffer, n: i64) {
  mut i := 0
  loop {
    if i == n { break }
    b.put_u8(65)
    i = i + 1
  }
}
pub fn main(args: array<str>) -> Result<(), Error> {
  r := fs.open(args[1])?
  mut b := buffer(4)
  put(b, 13)
  if b.capacity() != 13 { return Err(Error.Invalid) }
  if r.read(b)? != 13 || b.len() != 13 || b.capacity() != 13 { return Err(Error.Invalid) }
  put(b, 1)
  if r.read(b)? != 14 || b.len() != 14 || b.bytes()[0] != 78 { return Err(Error.Invalid) }
  return Ok(())
}
";
    let input = std::env::temp_dir().join(format!("align-buffer-put-{}", std::process::id()));
    std::fs::write(&input, (65u8..=65 + 40).collect::<Vec<_>>()).expect("write the input");
    let result = build_and_run_args("buffer-put-window", source, &[&input.display().to_string()]);
    let _ = std::fs::remove_file(&input);
    assert_eq!(result.status.code(), Some(0), "{}", String::from_utf8_lossy(&result.stderr));
}
