//! A `put_*` or `push` writes into free room by itself, and a loop which does nothing else with the buffer or builder
//! keeps the position in registers (plans 469 and 470).

mod common;
use common::*;

use align_mir::{Rvalue, Stmt, cursor};

/// How many puts and pushes a cursor serves, how many it does not, and how many cursors there are.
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
            if let Stmt::Let(value, Rvalue::BufferPut { .. } | Rvalue::ArrayBuilderPush { .. } | Rvalue::ArrayBuilderPushStr { .. }) = stmt {
                if plan.cursor(*value).is_some() { counts.0 += 1 } else { counts.1 += 1 }
            }
        }
    }
    counts
}

#[test]
fn the_layout_of_a_handle_matches_the_runtime() {
    assert_eq!(align_codegen_llvm::BUFFER_LAYOUT, align_runtime::BUFFER_LAYOUT.map(|offset| offset as u64));
    assert_eq!(align_codegen_llvm::BUILDER_LAYOUT, align_runtime::BUILDER_LAYOUT.map(|offset| offset as u64));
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
        // An append returns the length.
        ("out.put_u8(1); out.append(\"x\".bytes())", (1, 0, 1)),
        ("out.put_u8(1); out.append_filled(2, 7 as u8)", (1, 0, 1)),
        // Whatever else may touch the buffer keeps the plain put, for this buffer alone.
        ("out.put_u8(1); grow(out, 3); other.put_u8(2)", (1, 1, 1)),
        ("out.put_u8(1); if look(out) > 99 { break }; other.put_u8(2)", (1, 1, 1)),
        ("out.put_u8(1); out = buffer(4); other.put_u8(2)", (1, 1, 1)),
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

const PUSHES: &str = "\
Row { a: i64, name: string }
fn grow(borrow mut b: array_builder<i64>) { b.push(7) }
fn fill(borrow mut out: array_builder<i64>, borrow mut rows: array_builder<Row>, xs: slice<i64>) {
  mut i := 0
  loop {
    if i >= xs.len() { break }
    if xs[i] > 0 { out.push(xs[i]) }
    i = i + 1
  }
}
fn main() -> i32 {
  mut a: array_builder<i64> := array_builder()
  mut b: array_builder<Row> := array_builder()
  xs := [1, 2, 3]
  fill(a, b, xs[..])
  return a.len() as i32
}
";

#[test]
fn a_loop_which_only_pushes_has_a_cursor() {
    assert_eq!(planned(PUSHES), (1, 1, 1), "one more push is outside the loop, in `grow`");
    for (body, expected) in [
        // Records with owned fields, two builders, and reads of what was pushed.
        ("out.push(1); rows.push(Row { a: i, name: \"x\".clone() })", (2, 1, 2)),
        ("out.push(1); if out.len() > 9 { break }; if out[0] == 5 { return }", (1, 1, 1)),
        ("out.push(1); out.append(xs)", (1, 1, 1)),
        // The plain push of what something else may touch.
        ("out.push(1); grow(out)", (0, 2, 0)),
        ("rows.push(Row { a: 1, name: \"y\".clone() }); grow(out)", (1, 1, 1)),
    ] {
        assert_eq!(planned(&PUSHES.replace("if xs[i] > 0 { out.push(xs[i]) }", body)), expected, "{body}");
    }
    let arena = PUSHES.replace("  fill(a, b, xs[..])\n", "  arena r {\n    mut c: array_builder<i64> := array_builder(r)\n    mut i := 0\n    loop {\n      if i == 9 { break }\n      c.push(i)\n      i = i + 1\n    }\n  }\n");
    assert_eq!(planned(&arena), (2, 1, 2), "`fill` and the loop in the arena");
    // A builder which is finished and made anew in the loop around it.
    let anew = "\
fn main() -> i32 {
  mut total := 0
  mut turn := 0
  loop {
    if turn == 3 { return total as i32 }
    mut b: array_builder<i64> := array_builder()
    mut i := 0
    loop {
      if i == 9 { break }
      if i % 2 == 0 { b.push(i) }
      i = i + 1
    }
    total = total + b.build().len()
    turn = turn + 1
  }
}
";
    assert_eq!(planned(anew), (1, 0, 1));
    // A statement which the plan does not know refuses what the loop writes.
    let unknown = format!("import std.time\n{PUSHES}").replace("if xs[i] > 0 { out.push(xs[i]) }", "if i == 0 { print(time.now()) }; out.push(1)");
    assert_eq!(planned(&unknown), (0, 2, 0));
    let after = unknown.replace("if i == 0 { print(time.now()) }; out.push(1)", "out.push(1); if i == 0 { print(time.now()) }");
    assert_eq!(planned(&after), (0, 2, 0));
}

#[test]
fn a_loop_reads_the_handle_before_it_and_after_growth_only() {
    if !backend_available() {
        return;
    }
    let source = "\
Row { a: f32, b: i64 }
pub fn put(xs: slice<f32>) -> i64 {
  mut b := buffer(xs.len() * 4)
  mut i := 0
  loop {
    if i >= xs.len() { break }
    b.put_f32_le(xs[i])
    i = i + 1
  }
  return b.len()
}
pub fn push(xs: slice<f32>) -> i64 {
  mut b: array_builder<Row> := array_builder()
  mut i := 0
  loop {
    if i >= xs.len() { break }
    if xs[i] > 0.5 { b.push(Row { a: xs[i], b: i }) }
    i = i + 1
  }
  return b.len()
}
";
    for (name, call) in [("put", "call ptr @align_rt_buffer_put("), ("push", "call ptr @align_rt_array_builder_push(")] {
        let ir = emit_llvm_optimized(source, &[name]);
        assert_eq!(ir.matches(call).count(), 1, "{name}:\n{ir}");
        assert!(!ir.contains("@align_rt_buffer_len(") && !ir.contains("@align_rt_array_builder_len("), "{name}:\n{ir}");
        let block = |label: &str| {
            let start = ir.find(&format!("\n{label}:")).unwrap_or_else(|| panic!("{name}: no {label}:\n{ir}"));
            ir[start..].split("\n\n").next().unwrap_or_default()
        };
        let fast = block("push.fast");
        assert!(!fast.contains(" load ") && !fast.contains(" call "), "{name}:\n{fast}");
        assert!(block("push.slow").contains(call), "{name}:\n{ir}");
        // Among the loads those of the fields of a handle have a TBAA tag. From the head of the loop on, where the
        // address first is one or the other, only growth may read them.
        let head = ir.lines().position(|line| line.contains("%cursor.base") && line.contains(" = phi ptr ")).expect("the address is in a register");
        let after: Vec<_> = ir.lines().skip(head).take_while(|line| *line != "}").collect();
        let reads: Vec<_> = after
            .split(|line| line.is_empty())
            .filter(|block| !block[0].starts_with("push.slow:"))
            .flatten()
            .filter(|line| line.contains(" load ") && line.contains("!tbaa"))
            .collect();
        assert!(reads.is_empty(), "{name}: {reads:?}\n{ir}");
    }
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
fn mixed(n: i64) -> buffer {
  mut b := buffer(0)
  mut i := 0
  loop {
    if i == n { break }
    b.put_u8(i as u8)
    if i % 2 == 1 { b.append_filled(i, 7 as u8) }
    if i == 3 { b.append(b.bytes()) }
    b.put_u16_le(i as u16)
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
  m := mixed(6)
  mixture: slice<u8> := [0, 0, 0, 1, 7, 1, 0, 2, 2, 0, 3, 7, 7, 7, 0, 0, 0, 1, 7, 1, 0, 2, 2, 0, 3, 7, 7, 7, 3, 0,
    4, 4, 0, 5, 7, 7, 7, 7, 7, 5, 0]
  if !same(m, mixture) { return 6 }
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

/// Elements of every shape in the heap, in the frame and in an arena, through growth, and dropped before `build`.
#[test]
fn pushes_keep_every_element_through_growth() {
    if !backend_available() {
        return;
    }
    let source = "\
Small { a: u8, b: bool }
Row { a: i64, name: string, flag: bool, x: f32 }
View { text: str, n: i64 }
Large { name: string, cells: [i64; 12], last: u8 }
fn rows(borrow mut b: array_builder<Row>, n: i64) {
  mut i := 0
  loop {
    if i == n { break }
    if i % 3 != 1 { b.push(Row { a: i, name: (template \"row {i}\").clone(), flag: i % 2 == 0, x: i as f32 }) }
    i = i + 1
  }
}
fn kept(n: i64) -> i64 = n - (n + 1) / 3
fn spliced(xs: slice<i64>, n: i64) -> bool {
  mut b: array_builder<i64> := array_builder()
  same := arena r {
    mut c: array_builder<i64> := array_builder(r)
    mut i := 0
    loop {
      if i == n { break }
      b.push(i)
      c.push(i)
      if i % 2 == 0 {
        b.append(xs)
        c.append(xs)
      }
      i = i + 1
    }
    left := b.build()
    right := c.build()
    mut good := left.len() == n + (n + 1) / 2 * xs.len() && right.len() == left.len()
    mut at := 0
    mut k := 0
    loop {
      if k == n || !good { break }
      if left[at] != k || right[at] != k { good = false }
      at = at + 1
      if k % 2 == 0 {
        mut j := 0
        loop {
          if j == xs.len() { break }
          if left[at + j] != xs[j] || right[at + j] != xs[j] { good = false }
          j = j + 1
        }
        at = at + xs.len()
      }
      k = k + 1
    }
    good
  }
  return same
}
fn main() -> i32 {
  mut n := 0
  loop {
    if n == 40 { break }
    mut b: array_builder<Row> := array_builder()
    rows(b, n)
    if b.len() != kept(n) { return 1 }
    done := b.build()
    mut i := 0
    mut at := 0
    loop {
      if i == n { break }
      if i % 3 != 1 {
        if done[at].a != i || done[at].name != template \"row {i}\" || done[at].flag != (i % 2 == 0) || done[at].x != i as f32 { return 2 }
        at = at + 1
      }
      i = i + 1
    }
    if at != done.len() { return 3 }
    // Dropped with what it holds.
    mut dropped: array_builder<Row> := array_builder(n)
    rows(dropped, n)
    mut texts: array_builder<string> := array_builder()
    mut small: array_builder<Small> := array_builder()
    mut chars: array_builder<char> := array_builder(3)
    mut large: array_builder<Large> := array_builder()
    mut k := 0
    loop {
      if k == n { break }
      if k % 2 == 0 { texts.push((template \"{k}\").clone()) } else { chars.push('é') }
      small.push(Small { a: k as u8, b: k % 5 == 0 })
      large.push(Large { name: (template \"{k}\").clone(), cells: [k, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, k + 1], last: k as u8 })
      k = k + 1
    }
    if texts.len() != (n + 1) / 2 || chars.len() != n / 2 { return 4 }
    strings := texts.build()
    smalls := small.build()
    letters := chars.build()
    larges := large.build()
    k = 0
    loop {
      if k == n { break }
      if k % 2 == 0 { if strings[k / 2] != template \"{k}\" { return 5 } } else { if letters[k / 2] != 'é' { return 6 } }
      if smalls[k].a as i64 != k || smalls[k].b != (k % 5 == 0) { return 7 }
      if larges[k].name != template \"{k}\" || larges[k].cells[0] != k || larges[k].cells[11] != k + 1 || larges[k].last as i64 != k { return 9 }
      k = k + 1
    }
    right := arena r {
      mut views: array_builder<View> := array_builder(r)
      mut numbers: array_builder<i64> := array_builder(r, n / 2)
      mut bytes: array_builder<u8> := array_builder(r)
      mut j := 0
      loop {
        if j == n { break }
        views.push(View { text: done[j % done.len()].name, n: j })
        if j % 4 != 0 { numbers.push(j) }
        bytes.push(j as u8)
        if numbers.len() > 0 { if numbers[numbers.len() - 1] > j { return 8 } }
        j = j + 1
      }
      tail := [100, 101, 102, 103, 104]
      numbers.append(tail[..])
      seen := views.build()
      counted := numbers.build()
      small_bytes := bytes.build()
      j = 0
      mut good := counted.len() == n - (n + 3) / 4 + 5 && counted[counted.len() - 1] == 104
      mut c := 0
      loop {
        if j == n { break }
        if seen[j].n != j || seen[j].text != done[j % done.len()].name || small_bytes[j] as i64 != j { good = false }
        if j % 4 != 0 { if counted[c] != j { good = false }; c = c + 1 }
        j = j + 1
      }
      good
    }
    if !right { return 9 }
    five := [-1, -2, -3, -4, -5]
    if !spliced(five[..], n) || !spliced(five[..n % 5], n) { return 10 }
    n = n + 1
  }
  return 0
}
";
    assert_eq!(build_and_run("push-elements", source).status.code(), Some(0));
}
