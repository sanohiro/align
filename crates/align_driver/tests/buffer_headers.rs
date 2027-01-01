//! The header of a buffer which stays in its function is in the frame (plan 503).

mod common;
use common::*;

/// Each way in which a header leaves its function, and the operations which leave it there.
#[test]
fn headers_which_stay_are_in_the_frame() {
    if !backend_available() {
        return;
    }
    for (name, in_frame, body) in [
        ("puts and appends", true, "b.put_u8(1)\n  b.append(data)\n  b.append_filled(2, 7)\n  return b.len() + b.capacity()"),
        ("a view", true, "b.append(data)\n  return b.bytes()[0] as i64"),
        ("a view for another function", true, "b.append(data)\n  return read(b.bytes())"),
        ("dropped as it is", true, "return 0"),
        ("a read", true, "r := io.stdin\n  return r.read(b) else { -1 }"),
        ("a read of a line", true, "raw := fs.open(\"x\") else { return 0 }\n  r := raw.buffered()\n  return r.read_line(b) else { -1 }"),
        ("a read at a place", true, "f := fs.open_ro(\"x\") else { return 0 }\n  return f.pread(b, 0) else { -1 }"),
        ("a read into the middle", true, "f := fs.open_ro(\"x\") else { return 0 }\n  return f.pread_into(b, 0, 1, 0) else { -1 }"),
        ("returned in an option", false, "h := Some(b)\n  return match h { Some(x) => x.len(), None => 0 }"),
        ("lent to be read", false, "return look(b)"),
        ("lent to be written", false, "fill(b)\n  return b.len()"),
        ("given away", false, "return take(b)"),
        ("part of a record", false, "h := Holder { b: b }\n  return h.b.len()"),
        ("another name", false, "c := b\n  return c.len()"),
        ("a new value", false, "b = buffer(size)\n  return b.len()"),
    ] {
        let source = format!(
            "import std.fs\nimport std.io\nHolder {{ b: buffer }}\nfn read(s: slice<u8>) -> i64 = s.len()\nfn look(borrow b: buffer) -> i64 = b.len()\n\
             fn fill(borrow mut b: buffer) {{ b.put_u8(1) }}\nfn take(b: buffer) -> i64 = b.len()\n\
             fn run(data: slice<u8>, size: i64) -> i64 {{\n  mut b := buffer(size)\n  {body}\n}}\n"
        );
        let ir = emit_llvm_with_exports(&source, &["run"]);
        assert_eq!(ir.contains("call ptr @align_rt_buffer_init_stack"), in_frame, "{name}: {ir}");
        assert_eq!(ir.contains("call void @align_rt_buffer_free_stack"), in_frame, "{name}: {ir}");
        assert_eq!(ir.contains("call ptr @align_rt_buffer_new"), !in_frame, "{name}: {ir}");
    }
    let ir = emit_llvm_with_exports("fn run(size: i64) -> buffer {\n  b := buffer(size)\n  return b\n}\n", &["run"]);
    assert!(!ir.contains("call ptr @align_rt_buffer_init_stack"), "{ir}");
}

/// Each turn of a loop has a new buffer in the same place, and every way out frees the bytes: the count of bytes which
/// live is the same before and after, and the runtime which counts them ends a program that makes a buffer over a live one.
#[test]
fn bytes_are_freed_on_every_way_out() {
    if !backend_available() {
        return;
    }
    let source = r#"extern "C" {
  fn align_rt_requested_live_bytes() -> i64
  fn align_rt_requested_live_reset()
}
fn live() -> i64 = unsafe { align_rt_requested_live_bytes() }
fn odd(x: i64) -> Result<i64, Error> = if x % 2 == 1 { Ok(x) } else { Err(Error.Invalid) }

fn turns(count: i64) -> i64 {
  mut total := 0
  mut i := 0
  loop {
    mut b := buffer(i % 5)
    if i == count { break }
    b.put_u32_le(i as u32)
    b.append_filled(i * 40, 3)
    if i % 7 == 3 { b.append("abc") }
    total = total + b.len() + b.bytes().u32_le(0) as i64
    filled := buffer.filled(i, 200, 64)
    if i > 0 { total = total + filled.bytes()[i - 1] as i64 }
    i = i + 1
  }
  return total
}

fn way(x: i64) -> Result<i64, Error> {
  mut b := buffer(100)
  b.put_u64_le(9)
  if x == 4 { return Ok(b.len()) }
  more := buffer.filled(50, 1)
  if live() == 0 { return Ok(-2) }
  value := odd(x)?
  return Ok(value + more.len() + b.len())
}

fn main() -> i32 {
  unsafe { align_rt_requested_live_reset() }
  before := live()
  print(turns(0))
  print(turns(30))
  print(way(1) else { -1 })
  print(way(2) else { -1 })
  print(way(4) else { -1 })
  print(live() - before)
  return 0
}
"#;
    let turns = |count: i64| -> i64 {
        (0..count).map(|i| 4 + i * 40 + if i % 7 == 3 { 3 } else { 0 } + i + if i > 0 { 200 } else { 0 }).sum()
    };
    let out = build_and_run("buffer-headers", source);
    let expected = format!("{}\n{}\n59\n-1\n8\n0\n", turns(0), turns(30));
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{}", String::from_utf8_lossy(&out.stderr));
}
