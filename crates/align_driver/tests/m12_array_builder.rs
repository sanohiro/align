//! M12 Slice A6 — the growable `array_builder<T>`: the third grow-then-freeze member
//! (`builder`->`string`, `buffer`->bytes, this->`array<T>`). `array_builder()` opens an empty
//! builder; `b.push(v)` / `b.append(xs: slice<T>)` grow it in place (a `mut`-bound local); `b.build()`
//! **consumes** it into an owned `array<T>` (a zero-copy ptr+len retype over `align_rt_realloc`
//! storage). The heap form accepts Copy scalars, `string`, and the closed declared-record subset;
//! push moves a string or Move record in, and the builder's own Drop recursively frees every
//! pushed-not-frozen owner. Move-handle exclusions (no aggregate riding, capture into par_map/spawn
//! rejected). (`docs/impl/07-roadmap.md` M12 Slice A6; `draft.md` §18.2.)

mod common;
#[cfg(unix)]
#[path = "helpers/owned_fixture.rs"]
mod owned_fixture;
use common::*;

fn code(out: &std::process::Output) -> Option<i32> {
    out.status.code()
}

fn function_ir(ir: &str, name: &str) -> String {
    let hex = name
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let specialized = format!("@\"align_fn${}${hex}\"(", name.len());
    let external = format!(" @{name}(");
    let start = ir
        .lines()
        .position(|line| {
            line.starts_with("define")
                && (line.contains(&specialized) || line.contains(&external))
        })
        .unwrap_or_else(|| panic!("function `{name}` missing from IR:\n{ir}"));
    ir.lines()
        .skip(start)
        .take_while(|line| *line != "}")
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn scalar_push_fast_path_layout_matches_the_runtime() {
    assert_eq!(
        align_codegen_llvm::ARRAY_BUILDER_LAYOUT,
        align_runtime::ARRAY_BUILDER_LAYOUT.map(|value| value as u64),
    );
}

#[test]
fn scalar_pushes_have_one_typed_fast_store_and_one_slow_call() {
    let source = "\
fn push_i64(value: i64) -> i64 { mut b: array_builder<i64> := array_builder(1)\n b.push(value)\n return b.build()[0] }
fn push_f32(value: f32) -> f32 { mut b: array_builder<f32> := array_builder(1)\n b.push(value)\n return b.build()[0] }
fn push_f64(value: f64) -> f64 { mut b: array_builder<f64> := array_builder(1)\n b.push(value)\n return b.build()[0] }
fn push_bool(value: bool) -> bool { mut b: array_builder<bool> := array_builder(1)\n b.push(value)\n return b.build()[0] }
fn push_char(value: char) -> char { mut b: array_builder<char> := array_builder(1)\n b.push(value)\n return b.build()[0] }
fn main() -> i32 = 0
";
    let names = ["push_i64", "push_f32", "push_f64", "push_bool", "push_char"];
    let ir = emit_llvm_with_exports(source, &names);
    for (name, store, width) in [
        ("push_i64", "store i64", 8),
        ("push_f32", "store float", 4),
        ("push_f64", "store double", 8),
        ("push_bool", "store i8", 1),
        ("push_char", "store i32", 4),
    ] {
        let body = function_ir(&ir, name);
        let fast = body
            .split("push.fast:")
            .nth(1)
            .and_then(|tail| tail.split("push.slow:").next())
            .unwrap_or_else(|| panic!("{name} fast block missing:\n{body}"));
        assert_eq!(
            fast.lines()
                .filter(|line| line.contains(store) && line.contains("ptr %push.free"))
                .count(),
            1,
            "{name}:\n{fast}",
        );
        assert!(!fast.contains(" call ") && !fast.contains("memcpy"), "{name}:\n{fast}");
        assert_eq!(
            body.matches("call ptr @align_rt_array_builder_push(").count(),
            1,
            "{name} must retain exactly one slow growth call:\n{body}",
        );
        assert!(
            width == 1 || fast.lines().any(|line| line.contains("%push.offset") && line.ends_with(&format!(", {width}"))),
            "{name} must count places in its own stride:\n{fast}",
        );
        assert!(!body.contains("alwaysinline") && !body.contains("inlinehint"));
        if name == "push_bool" {
            assert!(body.contains("zext i1") && body.contains("%elem.bool.byte"), "{body}");
        }
    }
}

#[test]
fn texts_and_records_are_pushed_like_scalars() {
    let source = "\
Row { value: i64 }
Wide { a: i64, b: string, c: bool }
fn record(value: i64) -> i64 { mut b: array_builder<Row> := array_builder(1)\n b.push(Row { value: value })\n return b.build()[0].value }
fn text(value: string) -> i64 { mut b: array_builder<string> := array_builder(1)\n b.push(value)\n return b.build().len() }
fn wide(value: string) -> i64 { mut b: array_builder<Wide> := array_builder(1)\n b.push(Wide { a: 1, b: value, c: true })\n return b.build().len() }
fn main() -> i32 = 0
";
    let ir = emit_llvm_with_exports(source, &["record", "text", "wide"]);
    for (name, stores) in [("record", 2), ("text", 2), ("wide", 1)] {
        let body = function_ir(&ir, name);
        // Small elements are stored on each path, a large one once behind both.
        let content = body.lines().filter(|line| line.contains("store {") || line.contains("store %")).filter(|line| line.contains("ptr %push.")).count();
        assert_eq!(content, stores, "{name}:\n{body}");
        assert_eq!(body.matches("call ptr @align_rt_array_builder_push(").count(), 1, "{name}:\n{body}");
        assert!(body.contains("push.fast:"), "{name}:\n{body}");
    }
}

#[test]
fn stack_header_and_arena_builders_share_the_guarded_shape() {
    let source = "\
fn arena_value(out: region, value: i64) -> i64 { mut b: array_builder<i64> := array_builder(out, 1)\n b.push(value)\n return b.build()[0] }
fn main() -> i32 { mut b: array_builder<i64> := array_builder(1)\n b.push(7)\n return b.build().len() as i32 }
";
    let ir = emit_llvm_with_exports(source, &["arena_value"]);
    let stack = function_ir(&ir, "main");
    assert!(stack.contains("@align_rt_array_builder_init_stack"), "{stack}");
    assert!(stack.contains("push.fast:"), "{stack}");
    let arena = function_ir(&ir, "arena_value");
    assert!(arena.contains("@align_rt_array_builder_new_in"), "{arena}");
    assert!(arena.contains("push.fast:"), "{arena}");
    assert_eq!(arena.matches("call ptr @align_rt_array_builder_push(").count(), 1, "{arena}");
}

#[test]
fn reserved_loop_keeps_the_handle_in_ssa_and_the_call_off_the_fast_edge() {
    let source = "\
pub fn fill(capacity: i64, n: i64) -> array<i64> {
  mut b: array_builder<i64> := array_builder(capacity)
  mut i := 0
  loop {
    if i >= n { break }
    b.push(i)
    i = i + 1
  }
  return b.build()
}
";
    let ir = emit_llvm_optimized(source, &["fill"]);
    let body = function_ir(&ir, "fill");
    let fast = body
        .split("push.fast:")
        .nth(1)
        .and_then(|tail| tail.split("push.slow:").next())
        .unwrap_or_else(|| panic!("optimized fast block missing:\n{body}"));
    assert!(!fast.contains(" call ") && !fast.contains("memcpy"), "{fast}");
    assert_eq!(body.matches("call ptr @align_rt_array_builder_push(").count(), 1, "{body}");
    assert!(
        body.lines()
            .any(|line| line.contains("@align_rt_array_builder_push(ptr nonnull %ab.stack")),
        "the loop must carry the proven local header directly instead of reloading a handle:\n{body}",
    );
}

#[test]
fn scalar_push_fast_path_is_identical_at_the_per_unit_codegen_boundary() {
    let files = [
        (
            "values.align",
            "module values\npub fn one(value: i64) -> i64 { mut b: array_builder<i64> := array_builder(1)\n b.push(value)\n return b.build()[0] }\n",
        ),
        (
            "main.align",
            "import values\nfn main() -> i32 = values.one(7) as i32\n",
        ),
    ];
    let whole = emit_llvm_multi("ab-fast-whole", &files, "main.align");
    let per_unit = build_per_unit_multi("ab-fast-per-unit", &files, "main.align");
    let unit = per_unit.unit("values");
    let split = emit_llvm_ir(
        &unit.mir,
        BuildTarget::Baseline,
        Profile::Release,
        false,
        &[],
        false,
    )
    .expect("per-unit array-builder LLVM emission");

    for (mode, ir) in [("whole", whole), ("per-unit", split)] {
        assert_eq!(ir.matches("push.fast:").count(), 1, "{mode}:\n{ir}");
        assert_eq!(
            ir.matches("call ptr @align_rt_array_builder_push(").count(),
            1,
            "{mode}:\n{ir}",
        );
        assert!(ir.contains("store i64") && ir.contains("%push.free"), "{mode}:\n{ir}");
    }
}

// --- scalar round-trips + freeze-to-array<T> feeds the pipeline -----------------------------------

/// The headline: push i64 elements, freeze into an owned `array<i64>`, and consume it with the
/// existing pipeline (`.sum()`) — the whole point of grow-then-freeze. Also index the frozen array.
#[test]
fn explicit_capacity_keeps_empty_length_and_both_storage_modes() {
    if !backend_available() { return; }
    for capacity in [0, 1, 7] {
        for region in [false, true] {
            let constructor = if region { format!("array_builder(out, {capacity})") } else { format!("array_builder({capacity})") };
            let body = format!("mut b: array_builder<i64> := {constructor}; mut i := 0; loop {{ if i >= 17 {{ break }}; b.push(i); i = i + 1 }}; xs := b.build(); print(xs.len()); print(xs.sum());");
            let body = if region { format!("arena out {{ {body} }}") } else { body };
            let source = format!("fn main() {{ {body} }}");
            let out = build_and_run("array-builder-capacity", &source);
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            assert_eq!(String::from_utf8_lossy(&out.stdout), "17\n136\n");
        }
    }
    for capacity in ["-1", "9223372036854775807"] {
        let source = format!("fn main() {{ mut b: array_builder<i64> := array_builder({capacity}); xs := b.build(); print(xs.len()) }}");
        let out = build_and_run("array-builder-invalid-capacity", &source);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
    }
}

#[test]
fn i64_push_build_then_pipeline_sum() {
    if !backend_available() {
        return;
    }
    let src = "fn main() -> i32 {\n  mut b: array_builder<i64> := array_builder()\n  b.push(10)\n  b.push(20)\n  b.push(12)\n  xs := b.build()\n  return (xs.sum() + xs[0]) as i32\n}\n";
    let out = build_and_run("ab-i64", src);
    assert_eq!(code(&out), Some(52), "stderr: {}", String::from_utf8_lossy(&out.stderr)); // 42 + 10
}

/// f64 round-trip: push floats, freeze, and reduce with `.sum()`.
#[test]
fn f64_push_build_then_sum() {
    if !backend_available() {
        return;
    }
    let src = "fn main() -> i32 {\n  mut b: array_builder<f64> := array_builder()\n  b.push(1.5)\n  b.push(2.25)\n  b.push(0.25)\n  xs := b.build()\n  return (xs.sum() * 4.0) as i32\n}\n";
    let out = build_and_run("ab-f64", src);
    assert_eq!(code(&out), Some(16), "stderr: {}", String::from_utf8_lossy(&out.stderr)); // 4.0 * 4
}

#[test]
fn f32_push_build_then_sum() {
    if !backend_available() {
        return;
    }
    let src = "fn main() -> i32 {\n  mut b: array_builder<f32> := array_builder(4)\n  b.push(1.5 as f32)\n  b.push(2.5 as f32)\n  xs := b.build()\n  return xs.sum() as i32\n}\n";
    let out = build_and_run("ab-f32", src);
    assert_eq!(code(&out), Some(4), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn bool_fast_push_keeps_canonical_bytes_for_json() {
    if !backend_available() {
        return;
    }
    let src = "import core.json\nfn main() -> Result<(), Error> {\n  mut b: array_builder<bool> := array_builder(2)\n  b.push(false)\n  b.push(true)\n  values := b.build()\n  print(json.encode(values)?)\n  return Ok(())\n}\n";
    let out = build_and_run("ab-bool-canonical-byte", src);
    assert_eq!(code(&out), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "[false,true]\n");
}

/// bool round-trip: push then index each element back out of the frozen array.
#[test]
fn bool_push_build_then_index() {
    if !backend_available() {
        return;
    }
    let src = "fn main() -> i32 {\n  mut b: array_builder<bool> := array_builder()\n  b.push(true)\n  b.push(false)\n  b.push(true)\n  xs := b.build()\n  mut n := 0\n  if xs[0] { n = n + 1 }\n  if xs[1] { n = n + 10 }\n  if xs[2] { n = n + 100 }\n  return n\n}\n";
    let out = build_and_run("ab-bool", src);
    assert_eq!(code(&out), Some(101), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

/// char round-trip: push then index a char back and compare.
#[test]
fn char_push_build_then_index() {
    if !backend_available() {
        return;
    }
    let src = "fn main() -> i32 {\n  mut b: array_builder<char> := array_builder()\n  b.push('a')\n  b.push('z')\n  xs := b.build()\n  mut n := 0\n  if xs[0] == 'a' { n = n + 1 }\n  if xs[1] == 'z' { n = n + 2 }\n  return n\n}\n";
    let out = build_and_run("ab-char", src);
    assert_eq!(code(&out), Some(3), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

// --- empty / append / order ----------------------------------------------------------------------

/// An empty builder freezes into an empty `array<T>` (`.len() == 0`).
#[test]
fn empty_builder_builds_empty_array() {
    if !backend_available() {
        return;
    }
    let src = "fn main() -> i32 {\n  mut b: array_builder<i64> := array_builder()\n  xs := b.build()\n  return xs.len() as i32\n}\n";
    let out = build_and_run("ab-empty", src);
    assert_eq!(code(&out), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

/// Interleaved `push`/`append` preserves insertion order; appending an empty slice adds nothing.
#[test]
fn interleaved_push_append_preserves_order() {
    if !backend_available() {
        return;
    }
    // 1, [2,3,4], (empty append), 5 -> sum 15, len 5, first element 1.
    let src = "fn id(x: i64) -> i64 = x\nfn main() -> i32 {\n  mid := [2, 3, 4].map(id).to_array()\n  mut b: array_builder<i64> := array_builder()\n  b.push(1)\n  b.append(mid[..])\n  b.append(mid[0..0])\n  b.push(5)\n  xs := b.build()\n  return (xs.sum() + xs.len() + xs[0]) as i32\n}\n";
    let out = build_and_run("ab-append", src);
    assert_eq!(code(&out), Some(21), "stderr: {}", String::from_utf8_lossy(&out.stderr)); // 15 + 5 + 1
}

/// Amortized growth over many pushes stays correct (forces several reallocations).
#[test]
fn many_pushes_grow_correctly() {
    if !backend_available() {
        return;
    }
    // Push 0..1000 (forces several reallocations); sum = 499500. Printed (not returned) — a Unix
    // exit code wraps at 256, so a large result is checked via stdout.
    let src = "fn main() -> Result<(), Error> {\n  mut b: array_builder<i64> := array_builder()\n  mut i := 0\n  loop {\n    b.push(i)\n    i = i + 1\n    if i >= 1000 { break }\n  }\n  xs := b.build()\n  print(xs.sum())\n  return Ok(())\n}\n";
    let out = build_and_run("ab-grow", src);
    assert_eq!(code(&out), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "499500\n");
}

// --- declared-record elements -------------------------------------------------------------------

#[test]
fn copy_record_push_build_zero_one_many_and_realloc() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Point { x: i64, y: i64 }\n",
        "fn main() -> i32 {\n",
        "  mut empty: array_builder<Point> := array_builder()\n",
        "  zs := empty.build()\n",
        "  mut b: array_builder<Point> := array_builder()\n",
        "  mut i := 0\n",
        "  loop {\n",
        "    b.push(Point{x: i, y: i + 1})\n",
        "    i = i + 1\n",
        "    if i >= 80 { break }\n",
        "  }\n",
        "  xs := b.build()\n",
        "  return (zs.len() + xs.len() + xs[0].x + xs[79].y) as i32\n",
        "}\n",
    );
    let out = build_and_run("ab-record-copy", src);
    assert_eq!(code(&out), Some(160), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn move_record_push_nulls_source_and_build_deep_drops() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Name { text: string, score: i64 }\n",
        "fn main() -> i32 {\n",
        "  mut b: array_builder<Name> := array_builder()\n",
        "  first := Name{text: \"alpha\".clone(), score: 7}\n",
        "  b.push(first)\n",
        "  b.push(Name{text: \"be\\0ta\".clone(), score: 9})\n",
        "  xs := b.build()\n",
        "  return (xs.len() + xs[0].score + xs[1].score) as i32\n",
        "}\n",
    );
    let out = build_and_run("ab-record-move", src);
    assert_eq!(code(&out), Some(18), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn unfinished_move_record_builder_drops_initialized_prefix() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Name { text: string }\n",
        "fn main() -> i32 {\n",
        "  mut i := 0\n",
        "  loop {\n",
        "    mut b: array_builder<Name> := array_builder()\n",
        "    b.push(Name{text: \"owned\".clone()})\n",
        "    i = i + 1\n",
        "    if i >= 2000 { break }\n",
        "  }\n",
        "  return 0\n",
        "}\n",
    );
    let out = build_and_run("ab-record-unfinished", src);
    assert_eq!(code(&out), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

/// Plan 419: a local `builder` begins in the frame. Its text is the text of a boxed one, which a
/// call makes it, for every length around the end of that storage, whichever way it is finished,
/// observed or abandoned, and in the frames of a recursion.
#[cfg(unix)]
#[test]
fn builder_storage_in_the_frame_matches_a_boxed_builder() {
    const STORAGE: &str = r#"
import std.io
extern "C" fn align_rt_requested_live_reset()
extern "C" fn align_rt_requested_live_bytes() -> i64
fn put(borrow mut b: builder, k: i64) {
  b.write_int(k % 10)
}
fn boxed(n: i64) -> string {
  mut b := builder()
  mut k := 0
  loop {
    if k >= n { break }
    put(b, k)
    k = k + 1
  }
  return b.to_string()
}
fn local(n: i64) -> string {
  b := builder()
  mut k := 0
  loop {
    if k >= n { break }
    b.write_int(k % 10)
    k = k + 1
  }
  return b.to_string()
}
fn observed(n: i64) -> i64 {
  b := builder()
  mut k := 0
  mut wrong := 0
  loop {
    if k >= n { break }
    b.write_int(k % 10)
    view := b.bytes()
    if view.len() != k + 1 || b.len() != k + 1 { wrong = wrong + 1 }
    if view[0] != 48 || view[k] as i64 != 48 + k % 10 { wrong = wrong + 1 }
    k = k + 1
  }
  return wrong
}
fn abandoned(n: i64, fail: bool) -> Result<string, Error> {
  b := builder()
  c := builder()
  b.write("x")
  mut k := 0
  loop {
    if k >= n { break }
    c.write_int(k % 10)
    k = k + 1
  }
  if fail { return Err(Error.Invalid) }
  b.write(c.to_string())
  return Ok(b.to_string())
}
fn nested(depth: i64) -> string {
  b := builder()
  b.write("<")
  if depth > 0 { b.write(nested(depth - 1)) }
  b.write_int(depth)
  b.write(">")
  return b.to_string()
}
fn exercise() -> Result<i64, Error> {
  lengths := [0, 1, 17, 239, 240, 255, 256, 257, 511, 512, 513, 5000]
  mut wrong := 0
  mut i := 0
  loop {
    if i >= lengths.len() { break }
    n := lengths[i]
    expected := boxed(n)
    if expected.len() != n || local(n) != expected { wrong = wrong + 1 }
    wrong = wrong + observed(n)
    if abandoned(n, false)?.len() != n + 1 { wrong = wrong + 1 }
    match abandoned(n, true) {
      Ok(_) => { wrong = wrong + 1 }
      Err(_) => {}
    }
    i = i + 1
  }
  print(nested(3))
  print(nested(200).len())
  short := builder()
  short.write("short ")
  io.stdout.write(short)?
  long := builder()
  mut k := 0
  loop {
    if k >= 100 { break }
    long.write("long")
    k = k + 1
  }
  long.write("\n")
  io.stdout.write(long)?
  return Ok(wrong)
}
fn main() -> i32 {
  unsafe { align_rt_requested_live_reset() }
  wrong := exercise() else { return 2 }
  print(wrong)
  if unsafe { align_rt_requested_live_bytes() } != 0 { return 3 }
  return 0
}
"#;
    owned_fixture::run("builder_storage_in_the_frame_matches_a_boxed_builder", |_| {
        if !backend_available() || !cc_available() {
            return;
        }
        let ir = emit_llvm(STORAGE);
        assert_eq!(ir.matches(", ptr null, i64 0, i64 256)").count(), 7, "every builder but the boxed one:\n{ir}");
        assert_eq!(ir.matches("call ptr @align_rt_builder_new(").count(), 1, "{ir}");
        assert_eq!(ir.matches("call i32 @align_rt_io_writer_write_builder(").count(), 2, "{ir}");
        let out = build_and_run("builder-storage-frame", STORAGE);
        // 2 brackets and the digits of the depth, for 0 to 200.
        let expected = format!("<<<<0>1>2>3>\n{}\nshort {}\n0\n", 201 * 2 + 10 + 90 * 2 + 101 * 3, "long".repeat(100));
        assert_eq!((code(&out), String::from_utf8_lossy(&out.stdout).as_ref()), (Some(0), expected.as_str()), "{out:?}");
    });
}

#[cfg(unix)]
#[test]
fn stack_headers_across_fallible_loops() {
    const HEADERS: &str = r#"
extern "C" fn align_rt_requested_live_reset()
extern "C" fn align_rt_requested_live_bytes() -> i64
Row { ids: array<i64>, name: string }
fn next(x: i64) -> Result<i64, Error> {
  if x < 0 { return Err(Error.Invalid) }
  return Ok(x + 1)
}
fn rows(borrow row: Row, rounds: i64) -> Result<array<string>, Error> {
  mut names: array_builder<string> := array_builder()
  mut round := 0
  loop {
    if round == rounds { break }
    mut ids: array_builder<i64> := array_builder(1)
    text := builder()
    mut index := 0
    loop {
      if index == row.ids.len() { break }
      ids.push(next(row.ids[index] - round)?)
      text.write(row.name)
      text.write_int(row.ids[index])
      index = index + 1
    }
    if round != 1 {
      sorted := ids.build().sort()
      text.write_int(sorted[0])
      names.push(text.to_string())
    }
    round = round + 1
  }
  return Ok(names.build())
}
fn nested(borrow row: Row, depth: i64) -> i64 {
  mut own: array_builder<i64> := array_builder(1)
  own.push(depth)
  below := if depth == 0 { 0 } else { nested(row, depth - 1) }
  own.push(row.ids[0])
  done := own.build()
  return below + done[0] + done[1]
}
fn exercise() -> i64 {
  row := Row { ids: [3, 2, 5].to_array(), name: "long enough to grow ".clone() }
  good := rows(row, 3) else { return -1 }
  failed := rows(row, 4) else { return good.len() * 1000 + good[0].len() + good[1].len() + nested(row, 9) }
  return failed.len()
}
fn main() -> i32 {
  unsafe { align_rt_requested_live_reset() }
  print(exercise())
  if unsafe { align_rt_requested_live_bytes() } != 0 { return 3 }
  return 0
}
"#;
    owned_fixture::run("stack_headers_across_fallible_loops", |_| {
        if !backend_available() || !cc_available() {
            return;
        }
        // Two loop-local builders, the array of names, and one per recursive call.
        let ir = emit_llvm(HEADERS);
        for (family, stack) in [("builder", 1), ("array_builder", 3)] {
            assert_eq!(ir.matches(&format!("call ptr @align_rt_{family}_init_stack(")).count(), stack, "{ir}");
            assert!(!ir.contains(&format!("call ptr @align_rt_{family}_new(")), "{ir}");
        }
        let out = build_and_run("stack-headers-fallible", HEADERS);
        // Two names of 3 * (20 + 1) + 1 bytes, then 0 + ... + 9 and ten reads of 3.
        assert_eq!((code(&out), out.stdout.as_slice()), (Some(0), &b"2203\n"[..]), "{out:?}");
    });
}

#[test]
fn record_builder_abandonment_all_exit_kinds() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "import core.json\n",
        "Item { name: string, value: i64, shape: [i64; 3] }\n",
        "Parsed { value: i64 }\n",
        "Choice { Left, Right }\n",
        "LoadErr { Bad }\n",
        "fn item(value: i64) -> Item = Item{name: \"owned\".clone(), value: value, shape: [value, 2, 3]}\n",
        "fn fail() -> Result<i32, Error> = Err(Error.Code(1))\n",
        "fn custom_fail() -> Result<i32, LoadErr> = Err(LoadErr.Bad)\n",
        "fn to_error(e: LoadErr) -> Error = match e { Bad => Error.Code(2) }\n",
        "fn relay(items: array_builder<Item>) -> array_builder<Item> = items\n",
        "fn normal() -> i32 { mut b: array_builder<Item> := array_builder()\n b.push(item(1))\n return 0 }\n",
        "fn early() -> i32 { mut b: array_builder<Item> := array_builder()\n b.push(item(2))\n return 0 }\n",
        "fn tried() -> Result<i32, Error> { mut b: array_builder<Item> := array_builder()\n b.push(item(3))\n n := fail()?\n return Ok(n) }\n",
        "fn mapped() -> Result<i32, Error> { mut b: array_builder<Item> := array_builder()\n b.push(item(4))\n n := custom_fail().map_err(to_error)?\n return Ok(n) }\n",
        "fn unwrapped() -> i32 { mut b: array_builder<Item> := array_builder()\n b.push(item(5))\n n := fail() else { return 0 }\n return n }\n",
        "fn branched(flag: bool) -> i32 { if flag { mut b: array_builder<Item> := array_builder()\n b.push(item(6)) } else { mut b: array_builder<Item> := array_builder()\n b.push(item(7)) }\n return 0 }\n",
        "fn matched() -> i32 { choice := Choice.Left\n match choice { Left => { mut b: array_builder<Item> := array_builder()\n b.push(item(8)) }, Right => { mut b: array_builder<Item> := array_builder()\n b.push(item(9)) } }\n return 0 }\n",
        "fn looped() -> i32 { mut n := 0\n loop { mut b: array_builder<Item> := array_builder()\n b.push(item(n))\n n = n + 1\n if n >= 8 { break } }\n return 0 }\n",
        "fn boxed() -> i32 { mut b: array_builder<Item> := array_builder()\n b.push(item(10))\n abandoned := relay(b)\n return 0 }\n",
        "fn malformed() -> Result<i32, Error> { mut b: array_builder<Item> := array_builder()\n b.push(item(11))\n parsed: Parsed := json.decode(\"{\")?\n return Ok(parsed.value as i32) }\n",
        "fn main() -> i32 {\n",
        "  mut total := normal() + early() + unwrapped() + branched(true) + branched(false) + matched() + looped() + boxed()\n",
        "  total = total + match tried() { Ok(value) => value, Err(_) => 0 }\n",
        "  total = total + match mapped() { Ok(value) => value, Err(_) => 0 }\n",
        "  total = total + match malformed() { Ok(value) => value, Err(_) => 0 }\n",
        "  return total\n",
        "}\n",
    );
    let out = build_and_run("ab-record-exits", src);
    assert_eq!(code(&out), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn record_builder_partial_element_and_enclosing_record_cleanup() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Item { first: string, tags: array<string>, optional: Option<string>, second: string }\n",
        "Envelope { items: array<Item>, tail: string }\n",
        "fn tags() -> array<string> { mut b: array_builder<string> := array_builder()\n",
        "  b.push(\"tag\".clone())\n",
        "  return b.build() }\n",
        "fn fail_string() -> Result<string, Error> = Err(Error.Code(1))\n",
        "fn partial() -> Result<i32, Error> {\n",
        "  mut b: array_builder<Item> := array_builder()\n",
        "  b.push(Item{first: \"kept\".clone(), tags: tags(), optional: Some(\"optional\".clone()), second: \"prefix\".clone()})\n",
        "  b.push(Item{first: \"partial\".clone(), tags: tags(), optional: None, second: fail_string()?})\n",
        "  return Ok(b.build().len() as i32)\n",
        "}\n",
        "fn enclosing() -> Result<Envelope, Error> {\n",
        "  mut b: array_builder<Item> := array_builder()\n",
        "  b.push(Item{first: \"built\".clone(), tags: tags(), optional: Some(\"nested\".clone()), second: \"owner\".clone()})\n",
        "  return Ok(Envelope{items: b.build(), tail: fail_string()?})\n",
        "}\n",
        "fn main() -> i32 {\n",
        "  mut n := 0\n",
        "  loop {\n",
        "    a := match partial() { Ok(value) => value, Err(_) => 0 }\n",
        "    b := match enclosing() { Ok(_) => 1, Err(_) => 0 }\n",
        "    n = n + 1 + a + b\n",
        "    if n >= 1000 { break }\n",
        "  }\n",
        "  return 0\n",
        "}\n",
    );
    let out = build_and_run("ab-record-partial-cleanup", src);
    assert_eq!(code(&out), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn record_builder_move_source_matrix() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Item { name: string, tags: array<string>, maybe: Option<string>, value: i64, shape: [i64; 3] }\n",
        "Choice { Left, Right }\n",
        "LoadErr { Bad }\n",
        "fn tags() -> array<string> { mut b: array_builder<string> := array_builder()\n",
        "  b.push(\"tag\".clone())\n",
        "  return b.build() }\n",
        "fn make(value: i64) -> Item = Item{name: \"call\".clone(), tags: tags(), maybe: Some(\"optional\".clone()), value: value, shape: [value, 2, 3]}\n",
        "fn maybe(value: i64) -> Result<Item, Error> = Ok(make(value))\n",
        "fn load(value: i64) -> Result<Item, LoadErr> = Ok(make(value))\n",
        "fn to_error(e: LoadErr) -> Error = match e { Bad => Error.Code(1) }\n",
        "fn collect(flag: bool) -> Result<array<Item>, Error> {\n",
        "  mut b: array_builder<Item> := array_builder()\n",
        "  local := Item{name: \"local\".clone(), tags: tags(), maybe: None, value: 1, shape: [1, 2, 3]}\n",
        "  b.push(local)\n",
        "  b.push(Item{name: \"fresh\".clone(), tags: tags(), maybe: Some(\"fresh-optional\".clone()), value: 2, shape: [2, 3, 4]})\n",
        "  b.push(make(3))\n",
        "  b.push(if flag { make(4) } else { make(40) })\n",
        "  choice := Choice.Left\n",
        "  b.push(match choice { Left => make(5), Right => make(50) })\n",
        "  b.push(maybe(6)?)\n",
        "  b.push(load(7).map_err(to_error)?)\n",
        "  b.push(maybe(8) else { return Err(Error.Code(2)) })\n",
        "  b.push({ make(9) })\n",
        "  b.push(if flag { make(10) } else { return Err(Error.Code(3)) })\n",
        "  return Ok(b.build())\n",
        "}\n",
        "fn main() -> Result<(), Error> {\n",
        "  xs := collect(true)?\n",
        "  print(xs[0].value + xs[1].value + xs[2].value + xs[3].value + xs[4].value + xs[5].value + xs[6].value + xs[7].value + xs[8].value + xs[9].value)\n",
        "  return Ok(())\n",
        "}\n",
    );
    let out = build_and_run("ab-record-source-matrix", src);
    assert_eq!(code(&out), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "55\n");
}

#[test]
fn record_builder_source_ownership_and_direct_field_transfer() {
    let moved = concat!(
        "Item { name: string }\n",
        "fn main() -> i32 {\n",
        "  mut b: array_builder<Item> := array_builder()\n",
        "  item := Item{name: \"owned\".clone()}\n",
        "  b.push(item)\n",
        "  b.push(item)\n",
        "  return 0\n",
        "}\n",
    );
    assert!(check_diagnostics("ab-record-source-moved", moved).contains("moved"));

    let recursive_moved = concat!(
        "Item { names: array<string>, maybe: Option<string> }\n",
        "fn names() -> array<string> { mut b: array_builder<string> := array_builder()\n",
        "  b.push(\"name\".clone())\n",
        "  return b.build() }\n",
        "fn main() -> i32 {\n",
        "  mut b: array_builder<Item> := array_builder()\n",
        "  item := Item{names: names(), maybe: Some(\"owned\".clone())}\n",
        "  b.push(item)\n",
        "  b.push(item)\n",
        "  return 0\n",
        "}\n",
    );
    assert!(
        check_diagnostics("ab-recursive-source-moved", recursive_moved).contains("moved")
    );

    let borrowed = concat!(
        "Item { name: string }\n",
        "fn retain(borrow item: Item) {\n",
        "  mut b: array_builder<Item> := array_builder()\n",
        "  b.push(item)\n",
        "}\n",
        "fn main() -> i32 = 0\n",
    );
    assert!(check_diagnostics("ab-record-source-borrowed", borrowed).contains("borrow"));

    let projection = concat!(
        "Item { name: string }\n",
        "Outer { item: Item }\n",
        "fn main() -> i32 {\n",
        "  mut b: array_builder<Item> := array_builder()\n",
        "  outer := Outer{item: Item{name: \"owned\".clone()}}\n",
        "  b.push(outer.item)\n",
        "  return 0\n",
        "}\n",
    );
    // Plan192 transfers a complete direct owning field; a shared parent cannot transfer it.
    assert!(!check_errs("ab-record-source-projection", projection));
    let borrowed_projection = "Item { name: string }\nOuter { item: Item }\n\
        fn retain(borrow outer: Outer) { mut b: array_builder<Item> := array_builder(); b.push(outer.item) }\n\
        fn main() {}\n";
    assert!(check_diagnostics("ab-record-borrowed-projection", borrowed_projection).contains("borrow"));

    let divergent = concat!(
        "Item { name: string }\n",
        "Other { name: string }\n",
        "fn main() -> i32 {\n",
        "  mut b: array_builder<Item> := array_builder()\n",
        "  b.push(if true { Item{name: \"item\".clone()} } else { Other{name: \"other\".clone()} })\n",
        "  return 0\n",
        "}\n",
    );
    assert!(check_errs("ab-record-source-divergent", divergent));

    let consumed_arm = concat!(
        "Item { name: string }\n",
        "fn main() -> i32 {\n",
        "  mut b: array_builder<Item> := array_builder()\n",
        "  item := Item{name: \"owned\".clone()}\n",
        "  b.push(item)\n",
        "  b.push(if true { item } else { Item{name: \"fresh\".clone()} })\n",
        "  return 0\n",
        "}\n",
    );
    assert!(check_errs("ab-record-source-consumed-arm", consumed_arm));
}

#[test]
fn recursive_record_arena_owned_paths_reject_before_heap_push() {
    let direct = concat!(
        "Item { values: array<i64> }\n",
        "fn main() -> i32 {\n",
        "  mut heap: array_builder<Item> := array_builder()\n",
        "  arena out {\n",
        "    mut values: array_builder<i64> := array_builder(out)\n",
        "    values.push(1)\n",
        "    heap.push(Item{values: values.build()})\n",
        "  }\n",
        "  return 0\n",
        "}\n",
    );
    assert!(
        check_diagnostics("ab-recursive-arena-direct", direct)
            .contains("cannot push a record with arena-owned")
    );

    let optional = concat!(
        "Item { values: Option<array<i64>> }\n",
        "fn main() -> i32 {\n",
        "  mut heap: array_builder<Item> := array_builder()\n",
        "  arena out {\n",
        "    mut values: array_builder<i64> := array_builder(out)\n",
        "    values.push(1)\n",
        "    heap.push(Item{values: Some(values.build())})\n",
        "  }\n",
        "  return 0\n",
        "}\n",
    );
    assert!(
        check_diagnostics("ab-recursive-arena-option", optional)
            .contains("cannot push a record with arena-owned")
    );

    let array_element = concat!(
        "Leaf { values: array<i64> }\n",
        "Item { leaves: array<Leaf> }\n",
        "fn main() -> i32 {\n",
        "  mut heap: array_builder<Item> := array_builder()\n",
        "  arena out {\n",
        "    mut values: array_builder<i64> := array_builder(out)\n",
        "    values.push(1)\n",
        "    mut leaves: array_builder<Leaf> := array_builder(out)\n",
        "    leaves.push(Leaf{values: values.build()})\n",
        "    heap.push(Item{leaves: leaves.build()})\n",
        "  }\n",
        "  return 0\n",
        "}\n",
    );
    assert!(
        check_diagnostics("ab-recursive-arena-array-element", array_element)
            .contains("cannot push a record with arena-owned")
    );
}

#[test]
fn record_builder_by_value_parameter_return_and_borrow_mut() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Item { name: string, tags: array<string>, maybe: Option<string>, value: i64 }\n",
        "fn tags() -> array<string> { mut b: array_builder<string> := array_builder()\n",
        "  b.push(\"tag\".clone())\n",
        "  return b.build() }\n",
        "fn item(name: str, value: i64) -> Item = Item{name: name.clone(), tags: tags(), maybe: Some(\"optional\".clone()), value: value}\n",
        "fn relay(items: array_builder<Item>) -> array_builder<Item> = items\n",
        "fn add(borrow mut items: array_builder<Item>, item: Item) { items.push(item) }\n",
        "fn main() -> i32 {\n",
        "  mut first: array_builder<Item> := array_builder()\n",
        "  first.push(item(\"one\", 1))\n",
        "  mut second := relay(first)\n",
        "  add(second, item(\"two\", 2))\n",
        "  values := second.build()\n",
        "  return (values.len() + values[0].value + values[1].value) as i32\n",
        "}\n",
    );
    let out = build_and_run("ab-record-boundary", src);
    assert_eq!(code(&out), Some(5), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn nested_move_record_reallocation_and_reassignment_drop_once() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Inner { name: string }\n",
        "Outer { inner: Inner, value: i64 }\n",
        "fn main() -> i32 {\n",
        "  mut b: array_builder<Outer> := array_builder()\n",
        "  b.push(Outer{inner: Inner{name: \"old\".clone()}, value: 99})\n",
        "  b = array_builder()\n",
        "  mut i := 0\n",
        "  loop {\n",
        "    b.push(Outer{inner: Inner{name: \"live\".clone()}, value: i})\n",
        "    i = i + 1\n",
        "    if i >= 80 { break }\n",
        "  }\n",
        "  values := b.build()\n",
        "  return (values.len() + values[79].value) as i32\n",
        "}\n",
    );
    let out = build_and_run("ab-record-nested-reassign", src);
    assert_eq!(code(&out), Some(159), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn recursive_heap_tree_record_reallocation_build_and_drop() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Leaf { name: string, tags: array<string> }\n",
        "Branch { maybe: Option<Leaf>, names: array<string>, nums: array<i64>, leaves: array<Leaf> }\n",
        "fn strings(prefix: str) -> array<string> {\n",
        "  mut b: array_builder<string> := array_builder()\n",
        "  b.push(prefix.clone())\n",
        "  b.push(\"tail\".clone())\n",
        "  return b.build()\n",
        "}\n",
        "fn leaf(name: str) -> Leaf = Leaf{name: name.clone(), tags: strings(\"tag\")}\n",
        "fn leaves() -> array<Leaf> {\n",
        "  mut b: array_builder<Leaf> := array_builder()\n",
        "  b.push(leaf(\"first\"))\n",
        "  b.push(leaf(\"second\"))\n",
        "  return b.build()\n",
        "}\n",
        "fn main() -> i32 {\n",
        "  mut b: array_builder<Branch> := array_builder()\n",
        "  mut i := 0\n",
        "  loop {\n",
        "    b.push(Branch{maybe: Some(leaf(\"optional\")), names: strings(\"name\"), nums: [1, 2, 3].to_array(), leaves: leaves()})\n",
        "    i = i + 1\n",
        "    if i >= 80 { break }\n",
        "  }\n",
        "  values := b.build()\n",
        "  if values.len() != 80 { return 1 }\n",
        "  return 0\n",
        "}\n",
    );
    let out = build_and_run("ab-recursive-heap-tree", src);
    assert_eq!(code(&out), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

const REQUEST10_C6_SOURCE: &str = r#"
ArtifactExpectation { path: string, kind: string, expected_sha256: string }
ArtifactDigest { path: string, mode: string, byte_count: i64, sha256: string }
RegressionLimits { maximum_unrelated_diff_count: i64, maximum_patch_size_bytes: i64, maximum_public_api_change_count: i64, maximum_repair_loops: i64, maximum_benchmark_regression_ppm: Option<i64> }
EnvironmentProbe { schema_version: i64, artifact_kind: string, producer: string, os: string, os_release: string, architecture: string, cpu: string, logical_cpu_count: Option<i64>, gpu: string, runtime_identity: string, content_sha256: string }
EvaluationInputIdentity { schema_version: i64, artifact_kind: string, task_id: string, task_input_snapshot_sha256: string, parent_variant_sha256: string, candidate_variant_sha256: string, task_prompt_sha256: string, context_sources_sha256: string, generation_policy_sha256: string, generation_request_sha256: string, adapter_request_sha256: string, environment_policy_sha256: string, environment_sha256: string, sample_index: i64, paired_seed: i64, content_sha256: string }
GenerationRequestIdentity { schema_version: i64, artifact_kind: string, rendered_prompt_sha256: string, system_text_sha256: string, user_text_sha256: string, generation_policy_sha256: string, provider_control_sha256: string, environment_policy_sha256: string, max_tokens: i64, temperature_micros: i64, paired_seed: i64, provider_request_sha256: string, seed_attestation_sha256: string, content_sha256: string }
SeedCapabilityAttestation { schema_version: i64, artifact_kind: string, provider_kind: string, provider_model: string, requested_seed: i64, result: string, applied_seed: Option<i64>, provider_request_sha256: string, content_sha256: string }
TaskMeasurement { schema_version: i64, artifact_kind: string, status: string, failure_kind: string, build_status: string, test_status: string, repair_loop_count: i64, unrelated_diff_count: i64, patch_size_bytes: i64, public_api_change_count: i64, policy_violation_count: i64, cleanup_passed: bool, containment_passed: bool, benchmark_regression_ppm: Option<i64>, generation_to_passing_patch_ns: Option<i64>, rendered_prompt_sha256: string, generation_request: GenerationRequestIdentity, environment_probe: EnvironmentProbe, seed_attestation: SeedCapabilityAttestation, diagnostic_summary: string, diagnostic_stdout: string, diagnostic_stderr: string, content_sha256: string }
SnapshotRequest { schema_version: i64, artifact_kind: string, task_id: string, project_root: string, repo_path: string, repo_revision: string, require_clean_repo: bool, static_expectations: array<ArtifactExpectation>, additional_files: array<string>, workspace_path: string, allowed_workspace_entries: array<string>, content_sha256: string }
PromptEvaluationTask { schema_version: i64, artifact_kind: string, task_id: string, repo_id: string, repo_revision: string, repo_path: string, require_clean_repo: bool, cmd: string, argv: array<string>, snapshot_cmd: string, snapshot_argv: array<string>, measurement_adapter_runtime: string, snapshot_helper_runtime: string, cwd: string, timeout_ns: i64, task_prompt_path: string, context_sources_path: string, generation_policy_path: string, provider_control_path: string, environment_policy_path: string, artifacts: array<ArtifactExpectation>, regression_limits: RegressionLimits, content_sha256: string }
PromptTaskRow { schema_version: i64, artifact_kind: string, evaluation_id: string, task_id: string, sample_index: i64, variant: string, variant_id: string, variant_sha256: string, prompt_preparation_ns: i64, time_to_passing_patch_ns: Option<i64>, evaluation_input: EvaluationInputIdentity, measurement: TaskMeasurement, content_sha256: string }
TaskAggregate { task_id: string, parent_pass_count: i64, candidate_pass_count: i64, parent_repair_loop_count: i64, candidate_repair_loop_count: i64, paired_pass_count: i64, parent_paired_median_time_ns: Option<i64>, candidate_paired_median_time_ns: Option<i64>, time_improvement_ppm: Option<i64>, time_regression_ppm: Option<i64> }
CorpusAggregate { task_count: i64, sample_count: i64, parent_pass_count: i64, candidate_pass_count: i64, parent_repair_loop_count: i64, candidate_repair_loop_count: i64, paired_pass_count: i64, parent_paired_median_time_ns: Option<i64>, candidate_paired_median_time_ns: Option<i64>, completion_gain_count: i64, time_improvement_ppm: Option<i64>, time_regression_ppm: Option<i64>, repair_loop_regression_count: i64 }
RegressionReason { task_id: string, sample_index: i64, code: string, parent_value: string, candidate_value: string, limit: string }
RunSnapshotAttestation { schema_version: i64, artifact_kind: string, task_id: string, sample_index: i64, variant: string, status: string, error_code: string, error: string, snapshot_request_sha256: string, before_snapshot_result_sha256: string, after_snapshot_result_sha256: Option<string>, before_input_snapshot_sha256: Option<string>, after_input_snapshot_sha256: Option<string>, content_sha256: string }
SnapshotResult { schema_version: i64, artifact_kind: string, task_id: string, status: string, error_code: string, error: string, environment_probe: Option<EnvironmentProbe>, artifact_digests: array<ArtifactDigest>, content_sha256: string }
TaskInputSnapshot { schema_version: i64, artifact_kind: string, task_id: string, task_manifest_sha256: string, artifact_digests: array<ArtifactDigest>, environment_sha256: string, content_sha256: string }
Request10ConsumerRoot { tasks: array<PromptEvaluationTask>, snapshot_requests: array<SnapshotRequest>, snapshot_results: array<SnapshotResult>, input_snapshots: array<TaskInputSnapshot>, snapshot_attestations: array<RunSnapshotAttestation>, rows: array<PromptTaskRow>, task_aggregates: array<TaskAggregate>, corpus_aggregate: Option<CorpusAggregate>, serious_regression_reasons: array<RegressionReason> }

fn text(filled: bool) -> string {
  if filled { return "x".clone() }
  return "".clone()
}
fn strings(filled: bool) -> array<string> {
  mut b: array_builder<string> := array_builder()
  if filled { b.push(text(true)) }
  return b.build()
}
fn expectation(filled: bool) -> ArtifactExpectation = ArtifactExpectation{path: text(filled), kind: text(filled), expected_sha256: text(filled)}
fn expectations(include: bool, filled: bool) -> array<ArtifactExpectation> {
  mut b: array_builder<ArtifactExpectation> := array_builder()
  if include { b.push(expectation(filled)) }
  return b.build()
}
fn digest(filled: bool) -> ArtifactDigest = ArtifactDigest{path: text(filled), mode: text(filled), byte_count: 1, sha256: text(filled)}
fn digests(include: bool, filled: bool) -> array<ArtifactDigest> {
  mut b: array_builder<ArtifactDigest> := array_builder()
  if include { b.push(digest(filled)) }
  return b.build()
}
fn limits(filled: bool) -> RegressionLimits = RegressionLimits{maximum_unrelated_diff_count: 1, maximum_patch_size_bytes: 1, maximum_public_api_change_count: 1, maximum_repair_loops: 1, maximum_benchmark_regression_ppm: if filled { Some(1) } else { None }}
fn environment(filled: bool) -> EnvironmentProbe = EnvironmentProbe{schema_version: 1, artifact_kind: text(filled), producer: text(filled), os: text(filled), os_release: text(filled), architecture: text(filled), cpu: text(filled), logical_cpu_count: if filled { Some(1) } else { None }, gpu: text(filled), runtime_identity: text(filled), content_sha256: text(filled)}
fn evaluation_input(filled: bool) -> EvaluationInputIdentity = EvaluationInputIdentity{schema_version: 1, artifact_kind: text(filled), task_id: text(filled), task_input_snapshot_sha256: text(filled), parent_variant_sha256: text(filled), candidate_variant_sha256: text(filled), task_prompt_sha256: text(filled), context_sources_sha256: text(filled), generation_policy_sha256: text(filled), generation_request_sha256: text(filled), adapter_request_sha256: text(filled), environment_policy_sha256: text(filled), environment_sha256: text(filled), sample_index: 1, paired_seed: 1, content_sha256: text(filled)}
fn generation_request(filled: bool) -> GenerationRequestIdentity = GenerationRequestIdentity{schema_version: 1, artifact_kind: text(filled), rendered_prompt_sha256: text(filled), system_text_sha256: text(filled), user_text_sha256: text(filled), generation_policy_sha256: text(filled), provider_control_sha256: text(filled), environment_policy_sha256: text(filled), max_tokens: 1, temperature_micros: 1, paired_seed: 1, provider_request_sha256: text(filled), seed_attestation_sha256: text(filled), content_sha256: text(filled)}
fn seed(filled: bool) -> SeedCapabilityAttestation = SeedCapabilityAttestation{schema_version: 1, artifact_kind: text(filled), provider_kind: text(filled), provider_model: text(filled), requested_seed: 1, result: text(filled), applied_seed: if filled { Some(1) } else { None }, provider_request_sha256: text(filled), content_sha256: text(filled)}
fn measurement(filled: bool) -> TaskMeasurement = TaskMeasurement{schema_version: 1, artifact_kind: text(filled), status: text(filled), failure_kind: text(filled), build_status: text(filled), test_status: text(filled), repair_loop_count: 1, unrelated_diff_count: 1, patch_size_bytes: 1, public_api_change_count: 1, policy_violation_count: 1, cleanup_passed: true, containment_passed: true, benchmark_regression_ppm: if filled { Some(1) } else { None }, generation_to_passing_patch_ns: if filled { Some(1) } else { None }, rendered_prompt_sha256: text(filled), generation_request: generation_request(filled), environment_probe: environment(filled), seed_attestation: seed(filled), diagnostic_summary: text(filled), diagnostic_stdout: text(filled), diagnostic_stderr: text(filled), content_sha256: text(filled)}
fn snapshot_request(filled: bool) -> SnapshotRequest = SnapshotRequest{schema_version: 1, artifact_kind: text(filled), task_id: text(filled), project_root: text(filled), repo_path: text(filled), repo_revision: text(filled), require_clean_repo: true, static_expectations: expectations(filled, filled), additional_files: strings(filled), workspace_path: text(filled), allowed_workspace_entries: strings(filled), content_sha256: text(filled)}
fn prompt_task(filled: bool) -> PromptEvaluationTask = PromptEvaluationTask{schema_version: 1, artifact_kind: text(filled), task_id: text(filled), repo_id: text(filled), repo_revision: text(filled), repo_path: text(filled), require_clean_repo: true, cmd: text(filled), argv: strings(filled), snapshot_cmd: text(filled), snapshot_argv: strings(filled), measurement_adapter_runtime: text(filled), snapshot_helper_runtime: text(filled), cwd: text(filled), timeout_ns: 1, task_prompt_path: text(filled), context_sources_path: text(filled), generation_policy_path: text(filled), provider_control_path: text(filled), environment_policy_path: text(filled), artifacts: expectations(filled, filled), regression_limits: limits(filled), content_sha256: text(filled)}
fn row(filled: bool) -> PromptTaskRow = PromptTaskRow{schema_version: 1, artifact_kind: text(filled), evaluation_id: text(filled), task_id: text(filled), sample_index: 1, variant: text(filled), variant_id: text(filled), variant_sha256: text(filled), prompt_preparation_ns: 1, time_to_passing_patch_ns: if filled { Some(1) } else { None }, evaluation_input: evaluation_input(filled), measurement: measurement(filled), content_sha256: text(filled)}
fn task_aggregate(filled: bool) -> TaskAggregate = TaskAggregate{task_id: text(filled), parent_pass_count: 1, candidate_pass_count: 1, parent_repair_loop_count: 1, candidate_repair_loop_count: 1, paired_pass_count: 1, parent_paired_median_time_ns: if filled { Some(1) } else { None }, candidate_paired_median_time_ns: if filled { Some(1) } else { None }, time_improvement_ppm: if filled { Some(1) } else { None }, time_regression_ppm: if filled { Some(1) } else { None }}
fn corpus(filled: bool) -> CorpusAggregate = CorpusAggregate{task_count: 1, sample_count: 1, parent_pass_count: 1, candidate_pass_count: 1, parent_repair_loop_count: 1, candidate_repair_loop_count: 1, paired_pass_count: 1, parent_paired_median_time_ns: if filled { Some(1) } else { None }, candidate_paired_median_time_ns: if filled { Some(1) } else { None }, completion_gain_count: 1, time_improvement_ppm: if filled { Some(1) } else { None }, time_regression_ppm: if filled { Some(1) } else { None }, repair_loop_regression_count: 1}
fn reason(filled: bool) -> RegressionReason = RegressionReason{task_id: text(filled), sample_index: 1, code: text(filled), parent_value: text(filled), candidate_value: text(filled), limit: text(filled)}
fn attestation(filled: bool) -> RunSnapshotAttestation = RunSnapshotAttestation{schema_version: 1, artifact_kind: text(filled), task_id: text(filled), sample_index: 1, variant: text(filled), status: text(filled), error_code: text(filled), error: text(filled), snapshot_request_sha256: text(filled), before_snapshot_result_sha256: text(filled), after_snapshot_result_sha256: if filled { Some(text(true)) } else { None }, before_input_snapshot_sha256: if filled { Some(text(true)) } else { None }, after_input_snapshot_sha256: if filled { Some(text(true)) } else { None }, content_sha256: text(filled)}
fn snapshot_result(filled: bool) -> SnapshotResult = SnapshotResult{schema_version: 1, artifact_kind: text(filled), task_id: text(filled), status: text(filled), error_code: text(filled), error: text(filled), environment_probe: if filled { Some(environment(true)) } else { None }, artifact_digests: digests(filled, filled), content_sha256: text(filled)}
fn input_snapshot(filled: bool) -> TaskInputSnapshot = TaskInputSnapshot{schema_version: 1, artifact_kind: text(filled), task_id: text(filled), task_manifest_sha256: text(filled), artifact_digests: digests(filled, filled), environment_sha256: text(filled), content_sha256: text(filled)}

fn tasks(include: bool, filled: bool) -> array<PromptEvaluationTask> { mut b: array_builder<PromptEvaluationTask> := array_builder()
  if include { b.push(prompt_task(filled)) }
  return b.build() }
fn snapshot_requests(include: bool, filled: bool) -> array<SnapshotRequest> { mut b: array_builder<SnapshotRequest> := array_builder()
  if include { b.push(snapshot_request(filled)) }
  return b.build() }
fn snapshot_results(include: bool, filled: bool) -> array<SnapshotResult> { mut b: array_builder<SnapshotResult> := array_builder()
  if include { b.push(snapshot_result(filled)) }
  return b.build() }
fn input_snapshots(include: bool, filled: bool) -> array<TaskInputSnapshot> { mut b: array_builder<TaskInputSnapshot> := array_builder()
  if include { b.push(input_snapshot(filled)) }
  return b.build() }
fn attestations(include: bool, filled: bool) -> array<RunSnapshotAttestation> { mut b: array_builder<RunSnapshotAttestation> := array_builder()
  if include { b.push(attestation(filled)) }
  return b.build() }
fn rows(include: bool, filled: bool) -> array<PromptTaskRow> { mut b: array_builder<PromptTaskRow> := array_builder()
  if include { b.push(row(filled)) }
  return b.build() }
fn task_aggregates(include: bool, filled: bool) -> array<TaskAggregate> { mut b: array_builder<TaskAggregate> := array_builder()
  if include { b.push(task_aggregate(filled)) }
  return b.build() }
fn reasons(include: bool, filled: bool) -> array<RegressionReason> { mut b: array_builder<RegressionReason> := array_builder()
  if include { b.push(reason(filled)) }
  return b.build() }
fn root(include: bool, filled: bool) -> Request10ConsumerRoot = Request10ConsumerRoot{tasks: tasks(include, filled), snapshot_requests: snapshot_requests(include, filled), snapshot_results: snapshot_results(include, filled), input_snapshots: input_snapshots(include, filled), snapshot_attestations: attestations(include, filled), rows: rows(include, filled), task_aggregates: task_aggregates(include, filled), corpus_aggregate: if include { Some(corpus(filled)) } else { None }, serious_regression_reasons: reasons(include, filled)}
fn main() -> i32 {
  mut b: array_builder<Request10ConsumerRoot> := array_builder()
  b.push(root(true, true))
  b.push(root(true, false))
  b.push(root(false, false))
  values := b.build()
  if values.len() == 3 { return 0 }
  return 1
}
"#;

#[test]
fn request10_exact_c6_consumer_graph() {
    let expected: &[(&str, &[(&str, &str)])] = &[
        ("ArtifactExpectation", &[("path", "string"), ("kind", "string"), ("expected_sha256", "string")]),
        ("ArtifactDigest", &[("path", "string"), ("mode", "string"), ("byte_count", "i64"), ("sha256", "string")]),
        ("RegressionLimits", &[("maximum_unrelated_diff_count", "i64"), ("maximum_patch_size_bytes", "i64"), ("maximum_public_api_change_count", "i64"), ("maximum_repair_loops", "i64"), ("maximum_benchmark_regression_ppm", "Option<i64>")]),
        ("EnvironmentProbe", &[("schema_version", "i64"), ("artifact_kind", "string"), ("producer", "string"), ("os", "string"), ("os_release", "string"), ("architecture", "string"), ("cpu", "string"), ("logical_cpu_count", "Option<i64>"), ("gpu", "string"), ("runtime_identity", "string"), ("content_sha256", "string")]),
        ("EvaluationInputIdentity", &[("schema_version", "i64"), ("artifact_kind", "string"), ("task_id", "string"), ("task_input_snapshot_sha256", "string"), ("parent_variant_sha256", "string"), ("candidate_variant_sha256", "string"), ("task_prompt_sha256", "string"), ("context_sources_sha256", "string"), ("generation_policy_sha256", "string"), ("generation_request_sha256", "string"), ("adapter_request_sha256", "string"), ("environment_policy_sha256", "string"), ("environment_sha256", "string"), ("sample_index", "i64"), ("paired_seed", "i64"), ("content_sha256", "string")]),
        ("GenerationRequestIdentity", &[("schema_version", "i64"), ("artifact_kind", "string"), ("rendered_prompt_sha256", "string"), ("system_text_sha256", "string"), ("user_text_sha256", "string"), ("generation_policy_sha256", "string"), ("provider_control_sha256", "string"), ("environment_policy_sha256", "string"), ("max_tokens", "i64"), ("temperature_micros", "i64"), ("paired_seed", "i64"), ("provider_request_sha256", "string"), ("seed_attestation_sha256", "string"), ("content_sha256", "string")]),
        ("SeedCapabilityAttestation", &[("schema_version", "i64"), ("artifact_kind", "string"), ("provider_kind", "string"), ("provider_model", "string"), ("requested_seed", "i64"), ("result", "string"), ("applied_seed", "Option<i64>"), ("provider_request_sha256", "string"), ("content_sha256", "string")]),
        ("TaskMeasurement", &[("schema_version", "i64"), ("artifact_kind", "string"), ("status", "string"), ("failure_kind", "string"), ("build_status", "string"), ("test_status", "string"), ("repair_loop_count", "i64"), ("unrelated_diff_count", "i64"), ("patch_size_bytes", "i64"), ("public_api_change_count", "i64"), ("policy_violation_count", "i64"), ("cleanup_passed", "bool"), ("containment_passed", "bool"), ("benchmark_regression_ppm", "Option<i64>"), ("generation_to_passing_patch_ns", "Option<i64>"), ("rendered_prompt_sha256", "string"), ("generation_request", "GenerationRequestIdentity"), ("environment_probe", "EnvironmentProbe"), ("seed_attestation", "SeedCapabilityAttestation"), ("diagnostic_summary", "string"), ("diagnostic_stdout", "string"), ("diagnostic_stderr", "string"), ("content_sha256", "string")]),
        ("SnapshotRequest", &[("schema_version", "i64"), ("artifact_kind", "string"), ("task_id", "string"), ("project_root", "string"), ("repo_path", "string"), ("repo_revision", "string"), ("require_clean_repo", "bool"), ("static_expectations", "array<ArtifactExpectation>"), ("additional_files", "array<string>"), ("workspace_path", "string"), ("allowed_workspace_entries", "array<string>"), ("content_sha256", "string")]),
        ("PromptEvaluationTask", &[("schema_version", "i64"), ("artifact_kind", "string"), ("task_id", "string"), ("repo_id", "string"), ("repo_revision", "string"), ("repo_path", "string"), ("require_clean_repo", "bool"), ("cmd", "string"), ("argv", "array<string>"), ("snapshot_cmd", "string"), ("snapshot_argv", "array<string>"), ("measurement_adapter_runtime", "string"), ("snapshot_helper_runtime", "string"), ("cwd", "string"), ("timeout_ns", "i64"), ("task_prompt_path", "string"), ("context_sources_path", "string"), ("generation_policy_path", "string"), ("provider_control_path", "string"), ("environment_policy_path", "string"), ("artifacts", "array<ArtifactExpectation>"), ("regression_limits", "RegressionLimits"), ("content_sha256", "string")]),
        ("PromptTaskRow", &[("schema_version", "i64"), ("artifact_kind", "string"), ("evaluation_id", "string"), ("task_id", "string"), ("sample_index", "i64"), ("variant", "string"), ("variant_id", "string"), ("variant_sha256", "string"), ("prompt_preparation_ns", "i64"), ("time_to_passing_patch_ns", "Option<i64>"), ("evaluation_input", "EvaluationInputIdentity"), ("measurement", "TaskMeasurement"), ("content_sha256", "string")]),
        ("TaskAggregate", &[("task_id", "string"), ("parent_pass_count", "i64"), ("candidate_pass_count", "i64"), ("parent_repair_loop_count", "i64"), ("candidate_repair_loop_count", "i64"), ("paired_pass_count", "i64"), ("parent_paired_median_time_ns", "Option<i64>"), ("candidate_paired_median_time_ns", "Option<i64>"), ("time_improvement_ppm", "Option<i64>"), ("time_regression_ppm", "Option<i64>")]),
        ("CorpusAggregate", &[("task_count", "i64"), ("sample_count", "i64"), ("parent_pass_count", "i64"), ("candidate_pass_count", "i64"), ("parent_repair_loop_count", "i64"), ("candidate_repair_loop_count", "i64"), ("paired_pass_count", "i64"), ("parent_paired_median_time_ns", "Option<i64>"), ("candidate_paired_median_time_ns", "Option<i64>"), ("completion_gain_count", "i64"), ("time_improvement_ppm", "Option<i64>"), ("time_regression_ppm", "Option<i64>"), ("repair_loop_regression_count", "i64")]),
        ("RegressionReason", &[("task_id", "string"), ("sample_index", "i64"), ("code", "string"), ("parent_value", "string"), ("candidate_value", "string"), ("limit", "string")]),
        ("RunSnapshotAttestation", &[("schema_version", "i64"), ("artifact_kind", "string"), ("task_id", "string"), ("sample_index", "i64"), ("variant", "string"), ("status", "string"), ("error_code", "string"), ("error", "string"), ("snapshot_request_sha256", "string"), ("before_snapshot_result_sha256", "string"), ("after_snapshot_result_sha256", "Option<string>"), ("before_input_snapshot_sha256", "Option<string>"), ("after_input_snapshot_sha256", "Option<string>"), ("content_sha256", "string")]),
        ("SnapshotResult", &[("schema_version", "i64"), ("artifact_kind", "string"), ("task_id", "string"), ("status", "string"), ("error_code", "string"), ("error", "string"), ("environment_probe", "Option<EnvironmentProbe>"), ("artifact_digests", "array<ArtifactDigest>"), ("content_sha256", "string")]),
        ("TaskInputSnapshot", &[("schema_version", "i64"), ("artifact_kind", "string"), ("task_id", "string"), ("task_manifest_sha256", "string"), ("artifact_digests", "array<ArtifactDigest>"), ("environment_sha256", "string"), ("content_sha256", "string")]),
        ("Request10ConsumerRoot", &[("tasks", "array<PromptEvaluationTask>"), ("snapshot_requests", "array<SnapshotRequest>"), ("snapshot_results", "array<SnapshotResult>"), ("input_snapshots", "array<TaskInputSnapshot>"), ("snapshot_attestations", "array<RunSnapshotAttestation>"), ("rows", "array<PromptTaskRow>"), ("task_aggregates", "array<TaskAggregate>"), ("corpus_aggregate", "Option<CorpusAggregate>"), ("serious_regression_reasons", "array<RegressionReason>")]),
    ];

    fn scalar_name(program: &align_sema::Program, scalar: align_sema::Scalar) -> String {
        use align_sema::Scalar;
        match scalar {
            Scalar::Int(ty) if ty.bits == 64 && ty.signed => "i64".to_string(),
            Scalar::Bool => "bool".to_string(),
            Scalar::String => "string".to_string(),
            Scalar::Struct(id) => program.structs[id as usize].source_name.clone(),
            other => panic!("unexpected Request 10 scalar {other:?}"),
        }
    }
    fn type_name(program: &align_sema::Program, ty: align_sema::Ty) -> String {
        use align_sema::{Layout, Ty};
        match ty {
            Ty::Int(ty) if ty.bits == 64 && ty.signed => "i64".to_string(),
            Ty::Bool => "bool".to_string(),
            Ty::String => "string".to_string(),
            Ty::Struct(id) => program.structs[id as usize].source_name.clone(),
            Ty::Option(payload) => format!("Option<{}>", scalar_name(program, payload)),
            Ty::DynArray(payload) => format!("array<{}>", scalar_name(program, payload)),
            Ty::DynStructArray(id, Layout::Aos) => {
                format!("array<{}>", program.structs[id as usize].source_name)
            }
            other => panic!("unexpected Request 10 field type {other:?}"),
        }
    }

    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "request10-c6-fields", REQUEST10_C6_SOURCE);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    for (record_name, expected_fields) in expected {
        let record = checked
            .hir
            .structs
            .iter()
            .find(|record| record.source_name == *record_name)
            .unwrap_or_else(|| panic!("missing exact C6 record {record_name}"));
        let actual = record
            .fields
            .iter()
            .map(|field| (field.name.as_str(), type_name(&checked.hir, field.ty)))
            .collect::<Vec<_>>();
        let expected = expected_fields
            .iter()
            .map(|(name, ty)| (*name, (*ty).to_string()))
            .collect::<Vec<_>>();
        assert_eq!(actual, expected, "field vector drifted for {record_name}");
    }
    if backend_available() {
        let out = build_and_run("request10-c6-runtime", REQUEST10_C6_SOURCE);
        assert_eq!(code(&out), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    }
}

#[test]
fn recursive_record_tagged_wrapper_transfer_and_drop_matrix() {
    if !backend_available() {
        return;
    }
    let src = concat!(
        "Payload { names: array<string>, label: string }\n",
        "Envelope { payload: Payload, tail: string }\n",
        "Choice { Empty, Data(Payload), Alternate(Payload) }\n",
        "fn names(value: str) -> array<string> { mut b: array_builder<string> := array_builder()\n",
        "  b.push(value.clone())\n",
        "  b.push(\"tail\".clone())\n",
        "  return b.build() }\n",
        "fn payload(value: str) -> Payload = Payload{names: names(value), label: value.clone()}\n",
        "fn maybe(present: bool) -> Option<Payload> { if present { return Some(payload(\"some\")) }\n",
        "  return None }\n",
        "fn result(ok: bool) -> Result<Payload, Payload> { if ok { return Ok(payload(\"ok\")) }\n",
        "  return Err(payload(\"err\")) }\n",
        "fn relay() -> Result<Payload, Payload> { value := result(true)?\n",
        "  return Ok(value) }\n",
        "fn map_payload(value: Payload) -> Payload = value\n",
        "fn mapped() -> Result<Payload, Payload> { value := result(true).map_err(map_payload)?\n",
        "  return Ok(value) }\n",
        "fn fail_string() -> Result<string, Payload> = Err(payload(\"partial-error\"))\n",
        "fn partial() -> Result<Envelope, Payload> = Ok(Envelope{payload: payload(\"partial-owner\"), tail: fail_string()?})\n",
        "fn exercise() -> i32 {\n",
        "  mut selected: Option<Payload> := Some(payload(\"old\"))\n",
        "  selected = None\n",
        "  selected = Some(payload(\"new\"))\n",
        "  value := selected else { return 1 }\n",
        "  none_score := match maybe(false) { Some(_) => 10, None => 0 }\n",
        "  some_score := match maybe(true) { Some(_) => 0, None => 20 }\n",
        "  ok_score := match relay() { Ok(_) => 0, Err(_) => 30 }\n",
        "  err_score := match result(false) { Ok(_) => 40, Err(_) => 0 }\n",
        "  mapped_score := match mapped() { Ok(_) => 0, Err(_) => 50 }\n",
        "  data_score := match Choice.Data(value) { Empty => 60, Data(_) => 0, Alternate(_) => 70 }\n",
        "  alternate_score := match Choice.Alternate(payload(\"alternate\")) { Empty => 80, Data(_) => 90, Alternate(_) => 0 }\n",
        "  partial_score := match partial() { Ok(_) => 100, Err(_) => 0 }\n",
        "  return none_score + some_score + ok_score + err_score + mapped_score + data_score + alternate_score + partial_score\n",
        "}\n",
        "fn main() -> i32 { mut i := 0\n",
        "  loop { if exercise() != 0 { return 1 }\n",
        "    i = i + 1\n",
        "    if i >= 1000 { break } }\n",
        "  return 0 }\n",
    );
    let out = build_and_run("ab-recursive-tagged", src);
    assert_eq!(code(&out), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn recursive_record_generic_substitution_is_concrete_before_admission() {
    if !backend_available() {
        return;
    }
    let positive = concat!(
        "Leaf { value: string }\n",
        "Tree<T> { maybe: Option<T>, leaves: array<T> }\n",
        "fn leaves() -> array<Leaf> { mut b: array_builder<Leaf> := array_builder()\n",
        "  b.push(Leaf{value: \"leaf\".clone()})\n",
        "  return b.build() }\n",
        "fn main() -> i32 { mut b: array_builder<Tree<Leaf>> := array_builder()\n",
        "  b.push(Tree{maybe: Some(Leaf{value: \"optional\".clone()}), leaves: leaves()})\n",
        "  values := b.build()\n",
        "  if values.len() == 1 { return 0 }\n",
        "  return 1 }\n",
    );
    let out = build_and_run("ab-recursive-generic", positive);
    assert_eq!(code(&out), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));

    let excluded = concat!(
        "Bad<T> { values: array<Option<T>> }\n",
        "fn main() -> i32 { mut b: array_builder<Bad<i64>> := array_builder()\n",
        "  return 0 }\n",
    );
    assert!(check_errs("ab-recursive-generic-composite-array", excluded));
}

#[test]
fn record_builder_closed_shape_and_append_rejections() {
    let cases = [
        ("view", "Bad { value: str }"),
        ("slice", "Bad { value: slice<i64> }"),
        ("result", "Bad { value: Result<i64, i64> }"),
        ("empty", "Bad {}"),
        ("c-layout", "layout(C) Bad { value: i64 }"),
        ("aligned", "align(16) Bad { value: i64 }"),
    ];
    for (name, definition) in cases {
        let src = format!(
            "{definition}\nfn main() -> i32 {{\n  mut b: array_builder<Bad> := array_builder()\n  return 0\n}}\n"
        );
        assert!(check_errs(&format!("ab-record-reject-{name}"), &src), "{name} was accepted");
    }

    let append = concat!(
        "Point { x: i64 }\n",
        "fn main() -> i32 {\n",
        "  values := [Point{x: 1}]\n",
        "  mut b: array_builder<Point> := array_builder()\n",
        "  b.append(values[..])\n",
        "  return 0\n",
        "}\n",
    );
    assert!(check_errs("ab-record-append", append));
}

#[test]
fn record_builder_nominal_twins_remain_distinct() {
    if !backend_available() {
        return;
    }
    let positive = concat!(
        "Left { value: i64 }\n",
        "Right { value: i64 }\n",
        "fn main() -> i32 {\n",
        "  mut left: array_builder<Left> := array_builder()\n",
        "  mut right: array_builder<Right> := array_builder()\n",
        "  left.push(Left{value: 1})\n",
        "  right.push(Right{value: 2})\n",
        "  xs := left.build()\n",
        "  ys := right.build()\n",
        "  return (xs[0].value + ys[0].value) as i32\n",
        "}\n",
    );
    let out = build_and_run("ab-record-nominal-twins", positive);
    assert_eq!(code(&out), Some(3), "stderr: {}", String::from_utf8_lossy(&out.stderr));

    let wrong = concat!(
        "Left { value: i64 }\n",
        "Right { value: i64 }\n",
        "fn main() -> i32 {\n",
        "  mut left: array_builder<Left> := array_builder()\n",
        "  left.push(Right{value: 1})\n",
        "  return 0\n",
        "}\n",
    );
    assert!(check_errs("ab-record-nominal-twin-mismatch", wrong));
}

#[test]
fn record_builder_invalid_storage_capture_and_borrowed_consumption_rejected() {
    let aggregate = concat!(
        "Item { names: array<string>, maybe: Option<string> }\n",
        "Holder { items: array_builder<Item> }\n",
        "fn main() -> i32 = 0\n",
    );
    assert!(check_errs("ab-record-aggregate-storage", aggregate));

    let borrowed_build = concat!(
        "Item { names: array<string>, maybe: Option<string> }\n",
        "fn consume(borrow mut items: array_builder<Item>) { values := items.build() }\n",
        "fn main() -> i32 = 0\n",
    );
    assert!(check_errs("ab-record-borrowed-build", borrowed_build));

    let capture = concat!(
        "Item { names: array<string>, maybe: Option<string> }\n",
        "fn names() -> array<string> { mut b: array_builder<string> := array_builder()\n",
        "  b.push(\"name\".clone())\n",
        "  return b.build() }\n",
        "fn main() -> Result<(), Error> {\n",
        "  mut items: array_builder<Item> := array_builder()\n",
        "  task_group { task := spawn(fn { items.push(Item{names: names(), maybe: Some(\"x\".clone())}); 1 })\n",
        "    wait()\n",
        "    print(task.get())\n",
        "  }\n",
        "  return Ok(())\n",
        "}\n",
    );
    assert!(check_errs("ab-record-capture", capture));
}

// --- the two mandatory guardrails ---------------------------------------------------------------

/// MANDATORY (#402): a builder declared OUTSIDE a `loop` body, pushed INSIDE, built AFTER — it must
/// survive the loop's per-iteration drops (its `LocalId` is not in the loop's `body_locals` range,
/// so `loop_iter_drops` never frees it each pass). Sum of 0+1+2+3+4 = 10.
#[test]
fn builder_outside_loop_survives_per_iteration_drops() {
    if !backend_available() {
        return;
    }
    let src = "fn main() -> i32 {\n  mut b: array_builder<i64> := array_builder()\n  mut i := 0\n  loop {\n    b.push(i)\n    i = i + 1\n    if i >= 5 { break }\n  }\n  xs := b.build()\n  return xs.sum() as i32\n}\n";
    let out = build_and_run("ab-loop-outside", src);
    assert_eq!(code(&out), Some(10), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

/// MANDATORY: capturing an `array_builder` into a `spawn` closure is rejected (`ty_capture_is_move`
/// — an owned Move handle cannot be captured by value).
#[test]
fn capture_into_spawn_rejected() {
    let src = "fn main() -> Result<(), Error> {\n  mut b: array_builder<i64> := array_builder()\n  task_group {\n    a := spawn(fn { b.push(1); 1 })\n    wait()\n    print(a.get())\n  }\n  return Ok(())\n}\n";
    let diags = check_diagnostics("ab-cap-spawn", src);
    assert!(diags.contains("capture"), "expected a capture rejection, got:\n{diags}");
}

/// Capturing an `array_builder` into a pipeline `map` lambda is likewise rejected.
#[test]
fn capture_into_par_map_rejected() {
    let src = "fn main() -> Result<(), Error> {\n  mut b: array_builder<i64> := array_builder()\n  print([1, 2, 3].par_map(fn x { b.push(x); x }).sum())\n  return Ok(())\n}\n";
    assert!(check_errs("ab-cap-parmap", src));
}

// --- consume / move semantics --------------------------------------------------------------------

/// `build` consumes the builder: using it again is a moved-value error.
#[test]
fn build_consumes_use_after_is_moved() {
    let src = "fn main() -> i32 {\n  mut b: array_builder<i64> := array_builder()\n  b.push(1)\n  xs := b.build()\n  ys := b.build()\n  return (xs.len() + ys.len()) as i32\n}\n";
    let diags = check_diagnostics("ab-use-after-build", src);
    assert!(diags.contains("moved"), "expected a moved-value error, got:\n{diags}");
}

// --- string elements: move-in, deep-drop, reassignment -------------------------------------------

/// A `string` element builder: `push` MOVES each owned string in; `build` freezes into an
/// `array<string>` whose `.len()` reports the element count (move-element indexing is deferred
/// project-wide, so contents are checked by count — the read_dir `array<string>` precedent). Run
/// many cycles so the frozen `array<string>` deep-drop (each element buffer, then the header) is
/// exercised repeatedly without leaking/crashing.
#[test]
fn string_push_build_len_and_deep_drop_cycles() {
    if !backend_available() {
        return;
    }
    let src = "fn main() -> i32 {\n  mut n := 0\n  mut c := 0\n  loop {\n    mut b: array_builder<string> := array_builder()\n    b.push(\"alpha\".clone())\n    b.push(\"beta\".clone())\n    b.push(\"gamma\".clone())\n    xs := b.build()\n    n = xs.len() as i32\n    c = c + 1\n    if c >= 2000 { break }\n  }\n  return n\n}\n";
    let out = build_and_run("ab-str-cycles", src);
    assert_eq!(code(&out), Some(3), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

/// The builder's OWN Drop deep-frees pushed-but-not-frozen strings: build an unfrozen string builder
/// each loop iteration and let it drop (no `build`). Over many cycles this exercises
/// `array_builder_free_strings` (deep-free each pushed string, then the storage) without leaking.
#[test]
fn unfrozen_string_builder_drop_frees_pushed_strings() {
    if !backend_available() {
        return;
    }
    let src = "fn main() -> i32 {\n  mut c := 0\n  loop {\n    mut b: array_builder<string> := array_builder()\n    b.push(\"one\".clone())\n    b.push(\"two\".clone())\n    c = c + 1\n    if c >= 2000 { break }\n  }\n  return 0\n}\n";
    let out = build_and_run("ab-str-unfrozen-drop", src);
    assert_eq!(code(&out), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

/// Reassigning a `mut` string builder frees the OLD builder (incl. its pushed strings) before the
/// new one takes the slot (same-region heap->heap `drop_old`). The final builder holds one element.
#[test]
fn reassignment_frees_old_string_builder() {
    if !backend_available() {
        return;
    }
    let src = "fn main() -> i32 {\n  mut b: array_builder<string> := array_builder()\n  b.push(\"x\".clone())\n  b.push(\"y\".clone())\n  b = array_builder()\n  b.push(\"z\".clone())\n  xs := b.build()\n  return xs.len() as i32\n}\n";
    let out = build_and_run("ab-reassign", src);
    assert_eq!(code(&out), Some(1), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

// --- fail-closed sema errors ---------------------------------------------------------------------

/// A type-mismatched `push` is a clean sema error (not a silent coercion).
#[test]
fn type_mismatched_push_rejected() {
    let src = "fn main() -> i32 {\n  mut b: array_builder<i64> := array_builder()\n  b.push(true)\n  return 0\n}\n";
    assert!(check_errs("ab-push-mismatch", src));
}

/// A non-`mut` builder cannot be grown (`push` mutates in place).
#[test]
fn push_on_immutable_builder_rejected() {
    let src = "fn main() -> i32 {\n  b: array_builder<i64> := array_builder()\n  b.push(1)\n  return 0\n}\n";
    assert!(check_errs("ab-push-immutable", src));
}

/// `append` is unavailable on a `string` builder (a borrowed `slice<string>` cannot be bulk-moved;
/// strings are added one at a time via `push`, which moves them in).
#[test]
fn append_on_string_builder_rejected() {
    let src = "fn main() -> i32 {\n  mut b: array_builder<string> := array_builder()\n  names: array<string> := [\"a\".clone()]\n  b.append(names[..])\n  return 0\n}\n";
    assert!(check_errs("ab-str-append", src));
}

/// An `array_builder<str>` (a view element) is rejected at the type argument — fail-closed to the
/// closed heap element set (Copy scalars, owned `string`, and view-free declared records).
#[test]
fn str_view_element_rejected_at_type() {
    let src = "fn main() -> i32 {\n  mut b: array_builder<str> := array_builder()\n  return 0\n}\n";
    assert!(check_errs("ab-str-view-elem", src));
}

/// Constructing without an inferable element type is a clean error (annotate the binding).
#[test]
fn uninferable_element_type_rejected() {
    let src = "fn main() -> i32 {\n  b := array_builder()\n  return 0\n}\n";
    assert!(check_errs("ab-no-infer", src));
}

const COUNTED: &str = r#"
fn fill(n: i64, x: i64) -> array<i64> {
  mut out_values: array_builder<i64> := array_builder()
  mut i := 0
  loop {
    if i >= n { break }
    out_values.push(x)
    i = i + 1
  }
  return out_values.build()
}
"#;

fn explicit_counted() -> String {
    COUNTED.replace("array_builder()", "array_builder(n)")
}

const LITERAL_FILL: &str = r#"
fn pixels() -> array<u8> {
  mut result: array_builder<u8> := array_builder(1025)
  mut i := 0
  loop { if i == 1025 { break }; result.push(7); i = i + 1 }
  return result.build()
}
"#;

#[test]
fn counted_builder_literal_fill() {
    for source in [
        LITERAL_FILL.to_owned(),
        LITERAL_FILL.replace("==", ">="),
        LITERAL_FILL.replace("1025", "0"),
        LITERAL_FILL.replace("array_builder(1025)", "array_builder()"),
    ] {
        let body = function_ir(&emit_llvm_with_exports(&source, &["pixels"]), "pixels");
        assert!(!body.contains("@align_rt_array_builder_"), "{source}\n{body}");
        assert!(body.contains("store i8 7, ptr %ptrstore"), "{source}\n{body}");
    }
    for source in [
        LITERAL_FILL.replace("array_builder(1025)", "array_builder(1024)"),
        LITERAL_FILL.replace("== 1025", "== -1"),
        LITERAL_FILL.replace("array_builder(1025)", "array_builder()").replace("== 1025", "== -1"),
    ] {
        let body = function_ir(&emit_llvm_with_exports(&source, &["pixels"]), "pixels");
        assert!(body.contains("@align_rt_array_builder_push("), "{source}\n{body}");
    }
}

const BORROWED_COPY: &str = r#"
fn duplicate(borrow xs: array<i64>) -> array<i64> {
  mut result: array_builder<i64> := array_builder(xs.len())
  mut i := 0
  loop {
    if i >= xs.len() { break }
    result.push(xs[i])
    i = i + 1
  }
  return result.build()
}
"#;

fn slice_copy() -> String {
    BORROWED_COPY
        .replace("borrow xs: array", "xs: slice")
        .replace("array_builder(xs.len())", "array_builder()")
        .replace(">=", "==")
}

#[test]
fn counted_builder_borrowed_copy() {
    use align_ast::{BinOp, ParamMode};
    use align_mir::{Const, Operand, Operand::Value, Rvalue, Stmt, Term};

    let slice = slice_copy();
    let default = BORROWED_COPY.replace("array_builder(xs.len())", "array_builder()");
    let reserved = slice.replace("array_builder()", "array_builder(xs.len())");
    let shapes = [
        (BORROWED_COPY.to_owned(), ParamMode::Borrow),
        (default, ParamMode::Borrow),
        (slice.clone(), ParamMode::ByValue),
        (reserved, ParamMode::ByValue),
    ];
    for (factory, mode) in shapes {
        for (ty, storage) in [("i64", "i64"), ("u8", "i8")] {
            let source = factory.replace("<i64>", &format!("<{ty}>"));
            check_direct_copy(&source.replace("==", ">="), mode, storage);
            check_direct_copy(&source.replace(">=", "=="), mode, storage);
        }
    }

    fn check_direct_copy(source: &str, mode: ParamMode, storage: &str) {
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, "borrowed-copy", source);
        assert!(!checked.diags.has_errors(), "{}", align_driver::format_diagnostics(&sm, &checked.diags));
        let mir = lower_to_mir(&checked.hir);
        let [f] = mir.fns.as_slice() else { panic!("expected only duplicate") };
        assert_eq!(f.param_modes, [mode]);
        let inputs = usize::from(mode == ParamMode::Borrow);
        assert_eq!(f.slots.iter().filter(|&&ty| ty == f.ret).count(), inputs, "temporary owner");
        let statements = || f.blocks.iter().flat_map(|b| &b.stmts);
        let definition = |id| statements().find_map(|s| match s {
            Stmt::Let(v, rhs) if *v == id => Some(rhs),
            _ => None,
        });
        let returned = f.blocks.iter().find_map(|b| match &b.term {
            Term::ReturnWithCleanup(pair) => Some(pair.as_ref()),
            _ => None,
        });
        let Some((Value(array), Operand::Const(Const::Bool(true)))) = returned else {
            panic!("expected an owned result: {returned:?}");
        };
        let Some(Rvalue::MakeDynArray { ptr: Value(ptr), len: Value(len) }) = definition(*array)
            else { panic!("expected a direct array return") };
        assert!(matches!(definition(*ptr), Some(Rvalue::HeapAllocBuf { count: Value(n), .. }) if n == len));
        let Some(Rvalue::SliceLen(Value(xs))) = definition(*len)
            else { panic!("expected original source length") };
        assert!(matches!(definition(*xs), Some(Rvalue::Load(slot)) if *slot == f.params[0]));
        assert!(!statements().any(|s| matches!(s,
            Stmt::Drop(slot) | Stmt::DropFlagMoveOut { slot, .. } if *slot == f.params[0])));
        let stores = statements().filter(|s| matches!(s, Stmt::PtrStore(..))).collect::<Vec<_>>();
        let [Stmt::PtrStore(Value(dst), Value(index), Value(element))] = stores.as_slice()
            else { panic!("expected one element store: {stores:?}") };
        assert_eq!(ptr, dst);
        assert!(matches!(definition(*element), Some(Rvalue::SliceIndex(Value(src), Value(i)))
            if src == xs && i == index));
        assert!(statements().any(|s| matches!(s,
            Stmt::Let(_, Rvalue::Bin(BinOp::Ge, Value(i), Value(n))) if i == index && n == len)));

        let ir = emit_llvm_ir(&mir, BuildTarget::Baseline, Profile::Release, false, &[], false).unwrap();
        let body = function_ir(&ir, "duplicate");
        assert_eq!(body.matches("call ptr @align_rt_alloc(").count(), 1, "{body}");
        assert!(body.contains("call void @align_rt_alloc_size_fail("), "{body}");
        assert!(body.contains(&format!("store {storage} %slcload, ptr %ptrstore")), "{body}");
        assert!(!body.contains("@align_rt_array_builder_push("), "{body}");
        assert!(!body.contains("@align_rt_bounds_fail("), "{body}");
    }

    let second = BORROWED_COPY.replace("borrow xs", "borrow ys: array<i64>, borrow xs");
    for source in [
        BORROWED_COPY.replace("array_builder(xs.len())", "array_builder(xs.len() + 1)"),
        slice.replace("xs[i]", "xs[i + 1]"),
        slice.replace("== xs.len()", "== xs.len() - 1"),
        slice.replace("== xs.len()", "> xs.len()"),
        slice.replace("xs: slice", "xs: array"),
        BORROWED_COPY.replace(">= xs.len()", ">= xs.len() - 1"),
        BORROWED_COPY.replace("xs[i]", "xs[i + 1]"),
        BORROWED_COPY.replace("xs[i]", "xs[i] as u8 as i64"),
        BORROWED_COPY.replace("result.push", "if i == 3 { break }; result.push"),
        BORROWED_COPY.replace("borrow xs", "borrow mut xs"),
        BORROWED_COPY.replace("borrow xs", "xs"),
        BORROWED_COPY.replace("xs: array", "xs: slice"),
        BORROWED_COPY.replace("<i64>", "<bool>"),
        slice.replace("<i64>", "<bool>"),
        second.replace("xs[i]", "ys[i]"),
    ] {
        let body = function_ir(&emit_llvm(&source), "duplicate");
        assert!(body.contains("call ptr @align_rt_array_builder_push("), "{source}\n{body}");
    }
}

#[test]
fn counted_slice_append() {
    const APPEND: &str = r#"fn extend(borrow mut out: array_builder<f32>, xs: slice<f32>) -> i64 {
  mut i := 0
  loop {
    if i >= xs.len() { break }
    out.push(xs[i])
    i = i + 1
  }
  i
}
"#;
    let check_append = |src: &str, name| {
        let body = function_ir(&emit_llvm(src), name);
        assert_eq!(body.matches("call void @align_rt_array_builder_append(").count(), 1, "{src}\n{body}");
        assert!(!body.contains("@align_rt_array_builder_push("), "{src}\n{body}");
    };
    for ty in ["f32", "f64", "u8", "i16", "u32", "i64", "char"] {
        check_append(&APPEND.replace("f32", ty), "extend");
    }
    check_append(&APPEND.replace(">=", "=="), "extend");
    // A distinct initial capacity rules out factory elimination, but the
    // loop may still use the builder's normal append.
    check_append(&slice_copy().replace("array_builder()", "array_builder(1)"), "duplicate");
    let two = APPEND.replace("xs: slice", "ys: slice<f32>, xs: slice");
    for src in [
        APPEND.replace("f32", "bool"),
        APPEND.replace("i := 0", "i := 1"),
        APPEND.replace("i + 1", "i + 2"),
        APPEND.replace("xs[i]", "xs[i + 1]"),
        APPEND.replace(">= xs.len()", ">= xs.len() - 1"),
        APPEND.replace("out.push", "print(i); out.push"),
        APPEND.replace("out.push", "if i == 1 { return i }; out.push"),
        APPEND.replace("xs: slice", "borrow xs: slice"),
        two.replace("xs[i]", "ys[i]"),
    ] {
        let body = function_ir(&emit_llvm(&src), "extend");
        assert!(body.contains("call ptr @align_rt_array_builder_push("), "{src}\n{body}");
        assert!(!body.contains("@align_rt_array_builder_append("), "{src}\n{body}");
    }

    let shifted = r#"fn copy(borrow mut out: array_builder<i64>, text: str) -> Result<i64, Error> {
  owner := [11, 12, 13, 14].to_array()
  samples := owner[1..3]
  mut index := samples.len()
  offset := text.parse_i64()?
  index = 0
  loop {
    if index >= samples.len() { break }
    out.push(samples[index])
    index = index + 1
  }
  return Ok(index + offset)
}
fn main() -> Result<(), Error> {
  mut out: array_builder<i64> := array_builder(1)
  out.push(9)
  failed := copy(out, "bad") else -1
  n := copy(out, "5")?
  print(failed)
  print(n)
  data := out.build()
  print(data.len())
  print(data[0])
  print(data[1])
  print(data[2])
  return Ok(())
}
"#;
    check_append(shifted, "copy");
    #[cfg(unix)]
    owned_fixture::run("counted_slice_append", |_| {
        if !backend_available() || !cc_available() {
            return;
        }
        let out = build_and_run("counted-slice-append", shifted);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, b"-1\n7\n3\n9\n12\n13\n");
    });
}

const INDEX_FILL: &str = r#"
  mut b: array_builder<i64> := array_builder(values.len())
  mut i := 0
  loop {
    if i >= values.len() { break }
    b.push(i)
    i = i + 1
  }
  ids := b.build()
"#;

#[test]
fn local_index_fill() {
    use align_mir::{Const, Operand, Operand::Value, Rvalue, Stmt};
    let direct = format!("fn count(borrow values: array<f64>) -> i64 {{{INDEX_FILL}  return ids.len() + i\n}}");
    let verify = |source: &str, admitted: bool| {
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, "local-index", source);
        assert!(!checked.diags.has_errors(), "{source}\n{}", align_driver::format_diagnostics(&sm, &checked.diags));
        let mir = lower_to_mir(&checked.hir);
        let [f] = mir.fns.as_slice() else { panic!("expected only count") };
        let statements = || f.blocks.iter().flat_map(|b| &b.stmts);
        let pushes = statements().any(|s| matches!(s,
            Stmt::Let(_, Rvalue::ArrayBuilderPush { .. } | Rvalue::ArrayBuilderPushStr { .. })));
        assert_eq!(pushes, !admitted, "{source}");
        if !admitted {
            return;
        }
        let def = |id| statements().find_map(|s| match s {
            Stmt::Let(v, rhs) if *v == id => Some(rhs),
            _ => None,
        });
        let stores = statements().filter(|s| matches!(s, Stmt::PtrStore(..))).collect::<Vec<_>>();
        let [Stmt::PtrStore(Value(dst), Value(at), Value(element))] = stores.as_slice()
            else { panic!("expected one index store: {source}\n{stores:?}") };
        assert!(matches!((def(*at), def(*element)), (Some(Rvalue::Load(i)), Some(Rvalue::Load(j))) if i == j));
        let Some(Rvalue::HeapAllocBuf { count: Value(n), .. }) = def(*dst) else { panic!("{source}") };
        let Some(Rvalue::SliceLen(Value(xs))) = def(*n) else { panic!("{source}") };
        let slot = |name: &str| checked.hir.fns[0].locals.iter().find(|l| l.name == name).unwrap().id;
        assert!(matches!(def(*xs), Some(Rvalue::Load(input)) if *input == slot("values")));
        assert!(statements().any(|s| matches!(s,
            Stmt::Let(_, Rvalue::MakeDynArray { ptr: Value(ptr), len: Value(len) }) if ptr == dst && len == n)));
        // Of the two declared owners, only the finished array is armed.
        for (owner, armed) in [(slot("b"), 0), (slot("ids"), 1)] {
            let flag = f.blocks.iter().flat_map(|b| b.stmts.windows(2)).find_map(|pair| match pair {
                [Stmt::DropFlagInit(local), Stmt::Store(flag, Operand::Const(Const::Bool(false)))]
                    if *local == owner => Some(*flag),
                _ => None,
            }).expect("initially disarmed owner");
            assert_eq!(statements().filter(|s| matches!(s,
                Stmt::Store(dst, Operand::Const(Const::Bool(true))) if *dst == flag)).count(), armed);
        }
        assert!(!statements().any(|s| matches!(s,
            Stmt::Let(_, Rvalue::ArrayBuilderNew { .. } | Rvalue::ArrayBuilderBuild { .. }))));
    };
    verify(&direct, true);
    verify(&direct.replace(">=", "=="), true);
    let branch = format!("fn count(input: array<f64>) -> i64 {{
  if input.len() > 0 {{
    values := input
    {INDEX_FILL}
    return ids.len() + i
  }}
  return 0
}}");
    verify(&branch, true);
    for (from, to) in [
        ("array_builder(values.len())", "array_builder()"),
        ("array_builder(values.len())", "array_builder(values.len() + 1)"),
        ("array<f64>", "slice<f64>"),
        ("mut i := 0", "mut i := 1"),
        ("mut i := 0", "b.push(1); mut i := 0"),
        ("i >= values.len()", "i > values.len()"),
        ("i >= values.len()", "i >= values.len() - 1"),
        ("i + 1", "i + 2"),
        ("b.push(i)", "b.push(i + 1)"),
        ("b.push(i)", "if i == 2 { break }; b.push(i)"),
        ("b.push(i)", "print(i); b.push(i)"),
        ("ids :=", "print(i); ids :="),
        ("ids := b.build()", "alias := b; ids := alias.build()"),
        ("ids := b.build()", "ids := b.build(); b = array_builder(4); b.push(1)"),
        ("ids := b.build()", "ids := b.build(); if i > 1 { loop { b = array_builder(4); b.push(i); break } }"),
    ] {
        verify(&direct.replace(from, to), false);
    }
    let pair = direct.replace("borrow values", "borrow other: array<f64>, borrow values");
    verify(&pair.replace(">= values.len()", ">= other.len()"), false);
    let projected = direct.replace("array<f64>", "Row").replace("values.len()", "values.data.len()");
    verify(&format!("Row {{ data: array<f64> }}\n{projected}"), false);
    verify(&direct.replace("mut b:", "mut i := 3; mut b:").replace("mut i := 0", "i = 0"), false);
    let assigned = direct.replace("mut b:", "mut ids := [1].to_array(); mut b:").replace("ids := b", "ids = b");
    verify(&assigned, false);
    let bound = "Held { Some(array<f64>), Empty }\nfn count(borrow held: Held) -> i64 { return match held { Some(values) => {".to_owned()
        + INDEX_FILL + "  ids.len() + i\n}, Empty => 0 } }";
    verify(&bound, false);
    let region = direct.replace("borrow values", "out: region, borrow values");
    verify(&region.replace("array_builder(values", "array_builder(out, values"), false);
    verify(&direct.replace("<i64>", "<string>").replace("push(i)", "push(\"x\".clone())"), false);
}

#[test]
fn local_index_fill_keeps_byte_guard_proofs() {
    if !backend_available() {
        return;
    }
    let source = format!("fn count(borrow values: array<f64>, borrow data: slice<u8>) -> i64 {{{INDEX_FILL}
  n := data.len() / 4
  mut at := 0
  mut sum := ids.len()
  loop {{
    if at >= n {{ break }}
    sum = sum + data.u32_le(at * 4) as i64
    at = at + 1
  }}
  return sum
}}
");
    let guards = |source: &str| {
        let ir = emit_llvm_optimized(source, &["count"]);
        assert!(!ir.contains("array_builder_"), "{ir}");
        ir.matches("call void @align_rt_range_fail(").count()
    };
    assert_eq!(guards(&source), 0);
    // The same reads after an unknown effect keep their guard.
    assert_eq!(guards(&source.replace("  mut at", "  print(i)\n  mut at")), 1);
}

#[cfg(unix)]
#[test]
fn local_index_fill_lifetimes() {
    const SOURCE: &str = r#"
extern "C" fn align_rt_requested_live_reset()
extern "C" fn align_rt_requested_live_bytes() -> i64
fn reuse(borrow values: array<f64>) -> i64 {
FILL
  mut k := 0
  loop {
    if k >= 3 { break }
    b = array_builder(4)
    b.push(k)
    k = k + 1
  }
  return ids.len()
}
fn fails(n: i64) -> Result<i64, Error> {
  if n > 2 { return Err(Error.Invalid) }
  return Ok(n)
}
fn leave(borrow values: array<f64>, rounds: i64) -> Result<array<i64>, Error> {
  mut round := 0
  loop {
FILL
    last := fails(round)?
    if last == rounds { return Ok(ids.sort_by_key(fn t { -t })) }
    round = round + 1
  }
  return Err(Error.Invalid)
}
fn main() -> i32 {
  values := [1.0, 2.0, 3.0].to_array()
  mut empty: array_builder<f64> := array_builder(0)
  none := empty.build()
  unsafe { align_rt_requested_live_reset() }
  print(reuse(values))
  print(reuse(none))
  ranked := leave(values, 2) else { return 1 }
  print(ranked[0])
  ranked_none := leave(none, 0) else { return 2 }
  print(ranked_none.len())
  match leave(values, 9) { Ok(_) => { return 4 }, Err(_) => {} }
  // Only the three ranked IDs are alive.
  print(unsafe { align_rt_requested_live_bytes() })
  return 0
}
"#;
    let source = SOURCE.replace("FILL", INDEX_FILL);
    owned_fixture::run("local_index_fill_lifetimes", |_| {
        if !backend_available() || !cc_available() {
            return;
        }
        let out = build_and_run("local-index-lifetimes", &source);
        assert_eq!((code(&out), out.stdout.as_slice()), (Some(0), &b"3\n0\n2\n0\n24\n"[..]), "{out:?}");
    });
}

fn array_prefix() -> String {
    BORROWED_COPY
        .replace("duplicate(borrow xs: array<i64>)", "prefix(borrow xs: array<i64>, n: i64)")
        .replace("xs.len()", "n")
}

const RESET_PREFIX: &str = r#"fn prefix(n: i64, enabled: bool) -> array<i64> {
  if enabled {
    mut i := 3
    xs := [8, 3, 5].sort()
    mut result: array_builder<i64> := array_builder(n)
    i = 0
    loop {
      if i >= n { break }
      result.push(xs[i])
      i = i + 1
    }
    print(i)
    print(xs[2])
    return result.build()
  }
  return [0].to_array()
}
"#;

#[test]
fn counted_builder_array_prefix() {
    let prefix = array_prefix();
    // Full-length copies must use the fast edge too. Both paths have
    // identical output for in-range lengths, so check the predicate in MIR.
    for source in [prefix.as_str(), RESET_PREFIX] {
        use align_ast::BinOp;
        use align_mir::{Const, Operand, Operand::Value, Rvalue, Stmt, Term};
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, "prefix-guard", source);
        let mir = lower_to_mir(&checked.hir);
        let [f] = mir.fns.as_slice() else { panic!("expected only prefix") };
        let def = |id| f.blocks.iter().flat_map(|block| &block.stmts).find_map(|stmt| match stmt {
            Stmt::Let(v, rhs) if *v == id => Some(rhs),
            _ => None,
        });
        assert!(f.blocks.iter().any(|block| {
            let Term::Branch(Value(guard), yes, _) = &block.term else { return false };
            let Some(Rvalue::Bin(BinOp::And, Value(positive), Value(fits))) = def(*guard) else { return false };
            let Some(Rvalue::Bin(BinOp::Gt, Value(n), Operand::Const(Const::Int(0, _)))) = def(*positive) else { return false };
            let Some(Rvalue::Bin(BinOp::Le, Value(count), Value(len))) = def(*fits) else { return false };
            let Some(Rvalue::SliceLen(Value(source))) = def(*len) else { return false };
            let fast = &f.blocks[usize::try_from(*yes).unwrap()];
            n == count && fast.stmts.iter().any(|stmt| {
                let Stmt::Let(_, Rvalue::ArrayBuilderAppend { data: Value(data), .. }) = stmt else { return false };
                matches!(def(*data), Some(Rvalue::SubSlice { base: Value(base), len: Value(len), .. }) if base == source && len == n)
            })
        }), "{source}");
    }
    let check = |src: &str, bulk: bool| {
        let body = function_ir(&emit_llvm(src), "prefix");
        assert_eq!(body.matches("call void @align_rt_array_builder_append(").count(), usize::from(bulk), "{src}\n{body}");
        // A short input must still take the indexed loop.
        assert!(body.contains("call ptr @align_rt_array_builder_push("), "{src}\n{body}");
    };
    for ty in ["i64", "u8", "f32", "char"] {
        check(&prefix.replace("<i64>", &format!("<{ty}>")), true);
    }
    check(RESET_PREFIX, true);
    for (from, to) in [
        ("<i64>", "<bool>"),
        ("xs: array", "xs: slice"),
        ("array_builder(n)", "array_builder()"),
        ("array_builder(n)", "array_builder(n + 1)"),
        ("mut i := 0", "result.push(1); mut i := 0"),
        ("mut i := 0", "mut i := 1"),
        ("i >= n", "i > n"),
        ("i + 1", "i + 2"),
        ("xs[i]", "xs[i + 1]"),
        ("result.push", "print(i); result.push"),
    ] {
        check(&prefix.replace(from, to), false);
    }
    let second = prefix.replace("n: i64", "other: i64, n: i64");
    check(&second.replace("i >= n", "i >= other"), false);
    let field = prefix.replace("xs: array<i64>", "xs: Row").replace("xs[i]", "xs.items[i]");
    check(&format!("Row {{ items: array<i64> }}\n{field}"), false);
    let outer = RESET_PREFIX.replace("if enabled {\n    mut i := 3", "mut i := 3\n  if enabled {");
    check(&outer, false);
    check(&RESET_PREFIX.replace("array_builder(n)", "array_builder(i)").replace("i >= n", "i >= i"), false);
}

#[cfg(unix)]
#[test]
fn counted_builder_array_prefix_bounds() {
    use std::os::unix::process::ExitStatusExt;
    owned_fixture::run("counted_builder_array_prefix_bounds", |_| {
        if !backend_available() || !cc_available() {
            return;
        }
        let source = format!(r#"{RESET_PREFIX}
fn main(args: array<str>) -> Result<(), Error> {{
  n := args[1].parse_i64()?
  values := prefix(n, true)
  print(values.len())
  print(values.sum())
  return Ok(())
}}
"#);
        let program = build_exe("array-prefix", &source);
        let run = |n: i64| {
            std::process::Command::new(&program.exe).arg(n.to_string()).output().unwrap()
        };
        for (n, expected) in [(0, "0\n8\n0\n0\n"), (2, "2\n8\n2\n8\n"), (3, "3\n8\n3\n16\n")] {
            let out = run(n);
            assert!(out.status.success(), "{out:?}");
            assert_eq!(out.stdout, expected.as_bytes(), "{n}");
        }
        for (n, expected) in [
            (-1, "allocation size overflow"),
            (i64::MAX / 8 + 1, "allocation size overflow"),
            (4, "index out of bounds: the len is 3 but the index is 3"),
            (8, "index out of bounds: the len is 3 but the index is 3"),
        ] {
            let out = run(n);
            assert_eq!(out.status.signal(), Some(libc::SIGABRT), "{out:?}");
            assert!(out.stdout.is_empty() && String::from_utf8_lossy(&out.stderr).contains(expected), "{out:?}");
        }
    });
}

const WIDEN_BYTES: &str = r#"
fn widened(borrow src: slice<u8>, base: i64, n: i64) -> array<i32> {
  mut values: array_builder<i32> := array_builder(n)
  mut i := 0
  loop {
    if i >= n { break }
    values.push(src.u8(base + i) as i32)
    i = i + 1
  }
  return values.build()
}
"#;

#[test]
fn counted_builder_byte_widening() {
    for ty in ["i16", "u16", "i32", "u32", "i64", "u64"] {
        for factory in [WIDEN_BYTES.to_owned(), WIDEN_BYTES.replace(">=", "==").replace("base + i", "i + base")] {
            let source = factory.replace("i32", ty);
            let body = function_ir(&emit_llvm_with_exports(&source, &["widened"]), "widened");
            assert!(body.contains("zext i8") && body.contains("%ptrstore"), "{source}\n{body}");
            assert!(body.contains("@align_rt_range_fail("), "{source}\n{body}");
            assert!(!body.contains("@align_rt_array_builder_"), "{source}\n{body}");
        }
    }
    for (from, to) in [
        ("array_builder(n)", "array_builder()"),
        ("array_builder(n)", "array_builder(n + 1)"),
        ("array_builder(n)", "array_builder(base)"),
        ("base + i", "n + i"),
        ("base + i", "base - i"),
        ("base + i", "base + i + 1"),
        ("src.u8", "src.i8"),
        ("src.u8", "src.u16_le"),
        ("borrow src", "src"),
        ("as i32", "as i16 as i32"),
    ] {
        let source = WIDEN_BYTES.replace(from, to);
        let body = function_ir(&emit_llvm_with_exports(&source, &["widened"]), "widened");
        assert!(body.contains("@align_rt_array_builder_push("), "{source}\n{body}");
    }
}

#[cfg(unix)]
#[test]
fn counted_builder_byte_widening_failures() {
    use std::os::unix::process::ExitStatusExt;
    owned_fixture::run("counted_builder_byte_widening_failures", |_| {
        if !backend_available() || !cc_available() {
            return;
        }
        let source = format!(
            r#"{WIDEN_BYTES}
fn main(args: array<str>) -> Result<(), Error> {{
  base := args[1].parse_i64()?
  n := args[2].parse_i64()?
  source := "abc".bytes()
  values := widened(source, base, n)
  print(values.len())
  return Ok(())
}}
"#
        );
        let program = build_exe("counted-widened", &source);
        let run = |base: i64, n: i64| {
            std::process::Command::new(&program.exe)
                .args([base.to_string(), n.to_string()])
                .output()
                .unwrap()
        };
        let empty = run(-1, 0);
        assert!(empty.status.success(), "{empty:?}");
        assert_eq!(empty.stdout, b"0\n");
        for (base, n, expected) in [
            (-1, -1, "allocation size overflow"),
            (-1, i64::MAX / 4 + 1, "allocation size overflow"),
            (-1, 1, "-1..0 is not within length 3"),
            (1, 3, "3..4 is not within length 3"),
            (i64::MAX, 1, "9223372036854775807..-9223372036854775808 is not within length 3"),
        ] {
            let out = run(base, n);
            assert_eq!(out.status.signal(), Some(libc::SIGABRT), "{out:?}");
            assert!(out.stdout.is_empty() && String::from_utf8_lossy(&out.stderr).contains(expected), "{out:?}");
        }
    });
}

#[test]
fn counted_builder_returns_owned_storage() {
    use align_mir::{Const, Operand, Rvalue, Stmt, Term};

    let explicit = explicit_counted();
    for source in [
        COUNTED.to_owned(),
        COUNTED.replace("return out_values", "out_values"),
        explicit.replace("return out_values", "out_values"),
        explicit,
    ] {
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, "owned-counted", &source);
        assert!(!checked.diags.has_errors(), "{}", align_driver::format_diagnostics(&sm, &checked.diags));
        let mir = lower_to_mir(&checked.hir);
        let [factory] = mir.fns.as_slice() else { panic!("expected only fill") };
        assert!(factory.blocks.iter().flat_map(|b| &b.stmts)
            .any(|stmt| matches!(stmt, Stmt::Let(_, Rvalue::HeapAllocBuf { .. }))), "{source}");
        let mut returns = 0;
        for block in &factory.blocks {
            match &block.term {
                Term::ReturnWithCleanup(pair) => {
                    assert!(matches!(pair.1, Operand::Const(Const::Bool(true))), "{source}");
                    returns += 1;
                }
                Term::Return(_) => panic!("missing cleanup bit: {source}"),
                _ => {}
            }
        }
        assert_eq!(returns, 1, "{source}");
    }
}

#[test]
fn counted_builder_precision_and_storage() {
    let explicit = explicit_counted();
    for (factory, ty, storage) in [
        (COUNTED, "i64", "i64"),
        (COUNTED, "u8", "i8"),
        (COUNTED, "i16", "i16"),
        (COUNTED, "u32", "i32"),
        (COUNTED, "f32", "float"),
        (COUNTED, "f64", "double"),
        (COUNTED, "char", "i32"),
        (explicit.as_str(), "i64", "i64"),
        (explicit.as_str(), "u8", "i8"),
        (explicit.as_str(), "f32", "float"),
    ] {
        let source = factory
            .replace("x: i64", &format!("x: {ty}"))
            .replace("<i64>", &format!("<{ty}>"));
        let ir = emit_llvm_with_exports(&source, &["fill"]);
        let body = function_ir(&ir, "fill");
        assert_eq!(body.matches("call ptr @align_rt_alloc(").count(), 1, "{ty}: {body}");
        assert!(body.contains("call void @align_rt_alloc_size_fail("), "{ty}: {body}");
        assert!(
            body.lines()
                .any(|line| line.contains(&format!("store {storage} ")) && line.contains("%ptrstore")),
            "{ty}: {body}"
        );
        assert!(
            !body.contains("call ptr @align_rt_array_builder_push("),
            "{ty}: {body}"
        );
    }
    for pushed in ["7", "i", "-37", "i + 1", "x + i", "i + x"] {
        let source = COUNTED
            .replace(">= n", ">= 17")
            .replace("push(x)", &format!("push({pushed})"));
        let body = function_ir(&emit_llvm(&source), "fill");
        assert_eq!(body.matches("call ptr @align_rt_alloc(").count(), 1, "{pushed}: {body}");
        assert!(
            !body.contains("call ptr @align_rt_array_builder_push("),
            "{pushed}: {body}"
        );
    }
    for (ty, pushed) in [("i8", "-128"), ("i64", "-9223372036854775808"), ("f32", "-1000.0"), ("f64", "-0.0")] {
        let source = explicit
            .replace("<i64>", &format!("<{ty}>"))
            .replace("push(x)", &format!("push({pushed})"));
        let body = function_ir(&emit_llvm_with_exports(&source, &["fill"]), "fill");
        assert!(body.contains("%ptrstore") && !body.contains("@align_rt_array_builder_"), "{source}\n{body}");
    }
    for (from, to) in [
        ("array_builder()", "array_builder(1)"),
        ("array_builder()", "array_builder(x)"),
        ("array_builder()", "array_builder(n + 0)"),
        ("mut i := 0", "mut i := 1"),
        ("i >= n", "i > n"),
        ("i >= n", "i == n"),
        ("i >= n", "i >= i"),
        ("i + 1", "i + 2"),
        ("i + 1", "i + x"),
        ("push(x)", "push(-i)"),
        ("push(x)", "push(i / x)"),
        ("push(x)", "push(x + x)"),
        ("push(x)", "push(i + i)"),
        ("push(x)", "push(i + (x + 1))"),
        ("push(x)", "push({ print(i); x })"),
        ("i >= n", "i >= { print(i); n }"),
        ("i >= n", "i >= n - 2"),
        ("out_values.push(x)", "if i == 3 { break }; out_values.push(x)"),
        ("out_values.push(x)", "print(i); out_values.push(x)"),
        ("out_values.push(x)", "out_values.push(x); out_values.push(x)"),
        (
            "out_values.push(x)",
            "if i == 3 { return out_values.build() }; out_values.push(x)",
        ),
        (
            "return out_values.build()",
            "print(out_values.len()); return out_values.build()",
        ),
        ("return out_values.build()", "alias := out_values; return alias.build()"),
        ("x: i64", "borrow x: i64"),
    ] {
        let ir = emit_llvm_with_exports(&COUNTED.replace(from, to), &["fill"]);
        assert!(
            function_ir(&ir, "fill").contains("call ptr @align_rt_array_builder_push("),
            "{to}"
        );
    }
    let booleans = COUNTED.replace("x: i64", "x: bool").replace("<i64>", "<bool>");
    for (expr, byte) in [("x", "%elem.bool.byte"), ("true", "1"), ("false", "0")] {
        let source = booleans.replace("push(x)", &format!("push({expr})"));
        let body = function_ir(&emit_llvm_with_exports(&source, &["fill"]), "fill");
        assert!(!body.contains("@align_rt_array_builder_"), "{body}");
        assert!(body.contains("ptrstore = getelementptr inbounds i8,"), "{body}");
        assert!(body.contains(&format!("store i8 {byte}, ptr %ptrstore")), "{body}");
        if expr == "x" {
            assert!(body.contains("elem.bool.byte = zext i1"), "{body}");
        }
    }
    let body = function_ir(&emit_llvm(&booleans.replace("push(x)", "push(i == 0)")), "fill");
    assert!(body.contains("@align_rt_array_builder_push("), "{body}");
}

#[test]
fn bool_slice_storage_keeps_element_alias_tags() {
    let src = "fn invert(borrow mut xs: slice<bool>) { xs[0] = !xs[0] }\n";
    let ir = emit_llvm_with_exports(src, &["invert"]);
    let body = function_ir(&ir, "invert");
    let access = |needle: &str| {
        body.lines()
            .find(|line| line.contains(needle))
            .and_then(|line| line.trim().split_once(", !tbaa "))
            .unwrap_or_else(|| panic!("missing tagged {needle} in {body}"))
    };
    let (load, tag) = access("load i8, ptr %slcidx");
    let (store, out_tag) = access("store i8 %elem.bool.byte, ptr %ptrstore");
    assert_eq!(tag, out_tag, "{body}");
    assert!(store.contains("align 1"), "{store}");
    let byte = load.split_once(" = ").expect("byte load").0;
    assert!(body.contains(&format!("trunc i8 {byte} to i1")), "{body}");
    assert!(body.contains("elem.bool.byte = zext i1"), "{body}");
}

#[cfg(unix)]
#[test]
fn counted_builder_explicit_capacity() {
    owned_fixture::run("counted_builder_explicit_capacity", |_| {
        if backend_available() && cc_available() {
            let factory = explicit_counted();
            check_explicit_capacity(&factory);
            check_explicit_capacity(&factory.replace(">=", "=="));
        }
    });
}

#[cfg(unix)]
fn check_explicit_capacity(factory: &str) {
    use std::os::unix::process::ExitStatusExt;

    let body = function_ir(&emit_llvm_with_exports(factory, &["fill"]), "fill");
    let limit = i64::MAX / 8;
    let (entry, guard) = body.split_once("icmp ugt i64 ").expect("unsigned size guard");
    let (count, bound) = guard.split_once(", ").expect("capacity and stride limit");
    assert_eq!(bound.lines().next().unwrap(), limit.to_string(), "{body}");
    assert!(!entry.contains("select i1 "), "explicit capacity must not be clamped: {body}");
    assert!(body.contains(&format!("mul i64 {count}, 8")), "{body}");
    let src = format!(
        r#"{factory}
fn main(args: array<str>) -> Result<(), Error> {{
  n := args[1].parse_i64()?
  values := fill(n, 42)
  print(values.len())
  return Ok(())
}}
"#
    );
    let program = build_exe("counted-explicit", &src);
    let run = |n: i64| {
        std::process::Command::new(&program.exe).arg(n.to_string()).output().unwrap()
    };
    let zero = run(0);
    assert!(zero.status.success(), "{zero:?}");
    assert_eq!(zero.stdout, b"0\n");
    for n in [-1, limit + 1] {
        let output = run(n);
        assert_eq!(output.status.signal(), Some(libc::SIGABRT), "{n}: {output:?}");
        assert!(output.stdout.is_empty(), "{n}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("align: panic: allocation size overflow"),
            "{n}: {output:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn counted_builder_whole_units_and_cache() {
    owned_fixture::run("counted_builder_whole_units_and_cache", counted_builder_whole_units_and_cache_in);
}

#[cfg(unix)]
fn counted_builder_whole_units_and_cache_in(_stage: &std::path::Path) {
    if !backend_available() || !cc_available() {
        return;
    }
    let module = format!(
        "module tables\npub {fill}\npub {reserved}\npub {indices}\npub {duplicate}\npub {pixels}\npub {copy}\npub {offset}\npub {zeros}\npub {widen}\npub {flags}\npub {prefix}\n\
         pub fn positions<T>(borrow values: array<T>) -> array<i64> {{{INDEX_FILL}  return ids\n}}",
        prefix = array_prefix().trim(),
        flags = explicit_counted()
            .trim()
            .replace("fill(n: i64, x: i64)", "flags(n: i64, x: bool)")
            .replace("<i64>", "<bool>"),
        widen = WIDEN_BYTES.trim(),
        offset = COUNTED.trim().replace("fn fill", "fn offset").replace("push(x)", "push(x + i)"),
        zeros = explicit_counted()
            .trim()
            .replace("fill(n: i64, x: i64)", "zeros(n: i64)")
            .replace("<i64>", "<f32>")
            .replace("push(x)", "push(-0.0)"),
        copy = slice_copy().trim().replace("fn duplicate", "fn copy_view"),
        pixels = LITERAL_FILL.trim(),
        fill = COUNTED.trim(),
        reserved = explicit_counted().trim().replace("fn fill", "fn reserved"),
        duplicate = BORROWED_COPY.trim(),
        indices = COUNTED
            .trim()
            .replace("fill(n: i64, x: i64)", "indices(n: i64)")
            .replace("push(x)", "push(i)")
            .replace("return out_values", "out_values"),
    );
    let source = r#"import tables
fn main() {
  mut data := tables.fill(-4, 7)
  print(data.len())
  mut copied := tables.duplicate(data)
  print(copied.len())
  data = tables.fill(0, 3)
  print(data.len())
  data = tables.fill(1025, -11)
  print(data.len())
  print(data[1024])
  print(data.sum())
  data = tables.reserved(19, -3)
  print(data.len())
  print(data[18])
  print(data.sum())
  data = tables.indices(17)
  print(data[0])
  print(data[16])
  print(data.sum())
  copied = tables.duplicate(data)
  data[0] = -1
  copied[16] = 99
  print(copied[0])
  print(data[16])
  print(copied.sum())
  data = tables.fill(1, 42)
  print(copied[16])
  image := tables.pixels()
  print(image.len())
  print(image[0])
  print(image[1024])
  copied = tables.copy_view(data[1..1])
  print(copied.len())
  data = tables.indices(17)
  copied = tables.copy_view(data[3..16])
  data[3] = 99
  copied[12] = 33
  print(copied.len())
  print(copied[0])
  print(data[15])
  data = tables.fill(0, 0)
  print(copied[12])
  data = tables.offset(-1, 7)
  print(data.len())
  data = tables.offset(3, 9223372036854775807)
  print(data[0])
  print(data[1])
  print(data[2])
  zeros := tables.zeros(65)
  print(zeros[64].to_bits())
  mut bytes: [u8; 5] := [7, 8, 128, 255, 9]
  shifted := bytes[1..4]
  mut row := tables.widened(shifted, 1, 2)
  bytes[2] = 0
  print(row[0])
  print(row[1])
  row[1] = 3
  print(bytes[3])
  empty := bytes[1..1]
  row = tables.widened(empty, -1, 0)
  print(row.len())
  mut flags := tables.flags(0, true)
  print(flags.len())
  flags = tables.flags(64, true)
  print(flags[63])
  flags = tables.flags(17, false)
  print(flags[16])
  data = tables.indices(5)
  copied = tables.prefix(data, 3)
  data[0] = 9
  copied[1] = 8
  print(copied.len())
  print(copied[0])
  print(data[1])
  print(copied[2])
  copied = tables.positions(data)
  print(copied.len())
  print(copied[0])
  print(copied[4])
  copied[1] = 88
  print(data[1])
  data = tables.fill(0, 0)
  copied = tables.positions(data)
  print(copied.len())
}
"#;
    let files = [("main.align", source), ("tables.align", &module)];
    let expected = concat!(
        "0\n0\n0\n1025\n-11\n-11275\n19\n-3\n-57\n0\n16\n136\n0\n16\n219\n99\n1025\n7\n7\n0\n13\n3\n15\n33\n",
        "0\n9223372036854775807\n-9223372036854775808\n-9223372036854775807\n2147483648\n",
        "128\n255\n255\n0\n0\ntrue\nfalse\n",
        "3\n0\n1\n2\n",
        "5\n0\n4\n1\n0\n",
    );
    let whole = build_and_run_multi("counted-factory", &files, "main.align");
    assert!(whole.status.success(), "{whole:?}");
    assert_eq!(whole.stdout, expected.as_bytes());
    let proj = Proj::new("counted-factory-cache", &files, "main.align");
    for hit in [false, true] {
        let compiled = thin_build(&proj, &proj.cache(), 1);
        assert!(
            compiled.outcomes.iter().all(|result| result.hit == hit),
            "{:?}",
            compiled.outcomes
        );
        let exe = proj.dir.join(format!("run-{hit}"));
        let objs: Vec<_> = compiled.objs.iter().map(|obj| obj.as_path()).collect();
        link_objects(
            &align_driver::CDriver::default(),
            &objs,
            &exe,
            &compiled.link_libs,
            Profile::Release,
        )
        .unwrap();
        let output = std::process::Command::new(exe).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, expected.as_bytes());
    }
}

#[test]
fn counted_builder_exposes_length_to_checked_callers() {
    // The prior freeze left n unrelated to the runtime length, even in the guarded caller.
    let checked = format!(
        "{COUNTED}{}",
        r#"
pub fn last(n: i64, x: i64) -> i64 {
  values := fill(n, x)
  if n <= 0 { return 0 }
  return values[n - 1]
}
"#
    );
    let unknown = format!(
        "{COUNTED}{}",
        r#"
pub fn lookup(n: i64, x: i64, at: i64) -> i64 {
  values := fill(n, x)
  return values[at]
}
"#
    );
    assert!(!emit_llvm_optimized(&checked, &["last"]).contains("call void @align_rt_bounds_fail("));
    assert!(emit_llvm_optimized(&unknown, &["lookup"]).contains("call void @align_rt_bounds_fail("));
}

#[cfg(unix)]
#[test]
fn counted_builder_retains_invalid_caller_guard() {
    owned_fixture::run("counted_builder_retains_invalid_caller_guard", counted_builder_retains_invalid_caller_guard_in);
}

#[cfg(unix)]
fn counted_builder_retains_invalid_caller_guard_in(_stage: &std::path::Path) {
    if !backend_available() || !cc_available() {
        return;
    }
    let src = format!("{COUNTED}fn main() {{ values := fill(3, 42); print(values[3]) }}\n");
    let output = build_and_run("counted-factory-guard", &src);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("index out of bounds"),
        "{output:?}"
    );
}
