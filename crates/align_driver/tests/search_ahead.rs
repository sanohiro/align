//! Searches of a loop for one byte from a moving place to the end of a text find their places ahead (plan 502).

mod common;
use common::*;

#[test]
fn the_list_has_the_size_of_the_runtime() {
    assert_eq!(align_codegen_llvm::SEARCH_AHEAD_BYTES as usize, align_runtime::SEARCH_AHEAD_BYTES);
}

/// Each condition on the text, its part, the byte and the other statements of the loop.
#[test]
fn a_list_needs_a_text_which_the_loop_keeps() {
    if !backend_available() {
        return;
    }
    let search = "at := source[cursor..source.len()].find(\"\\n\") else { break }";
    for (name, ahead, body) in [
        ("lines", 1, format!("{search}\n    cursor = cursor + at + 1")),
        ("a call with texts", 1, format!("{search}\n    total = total + weigh(source[cursor..cursor + at])\n    cursor = cursor + at + 1")),
        ("a record of texts", 1, format!("{search}\n    p := P {{ name: source, n: at }}\n    total = total + named(p)\n    cursor = cursor + at + 1")),
        ("a builder", 1, format!("{search}\n    out.write(source[cursor..cursor + at])\n    cursor = cursor + at + 1")),
        ("another byte", 2, format!("{search}\n    dot := source[cursor..source.len()].find(\".\") else {{ at }}\n    cursor = cursor + at.max(dot) + 1")),
        ("five bytes", 4, format!(
            "{search}\n    {}\n    cursor = cursor + at + b + c + d + e + 1",
            ["b", "c", "d", "e"].map(|name| format!("{name} := source[cursor..source.len()].find(\"{name}\") else {{ 0 }}")).join("\n    ")
        )),
        ("a call of a function value", 0, format!("{search}\n    total = total + apply(at)\n    cursor = cursor + at + 1")),
        ("a part which ends before", 0, "at := source[cursor..source.len() - 1].find(\"\\n\") else { break }\n    cursor = cursor + at + 1".into()),
        ("two bytes", 0, "at := source[cursor..source.len()].find(\"\\n\\n\") else { break }\n    cursor = cursor + at + 1".into()),
        ("a fixed place", 0, "at := source[first..source.len()].find(\"\\n\") else { break }\n    cursor = cursor + at + 1\n    if cursor > 99 { break }".into()),
        ("another text in the next turn", 0, format!("{search}\n    source = source[at + 1..source.len()]\n    cursor = 0 * at")),
        ("a write of a byte", 0, format!("{search}\n    bytes[0] = 65\n    cursor = cursor + at + 1")),
        ("a call which may write bytes", 0, format!("{search}\n    set(bytes)\n    cursor = cursor + at + 1")),
        ("a write into a buffer", 0, format!("{search}\n    other.put_u8(65)\n    cursor = cursor + at + 1")),
    ] {
        let source = format!(
            "P {{ name: str, n: i64 }}\nfn weigh(s: str) -> i64 = s.len()\nfn named(p: P) -> i64 = p.n\nfn set(borrow mut b: slice<u8>) {{ b[0] = 66 }}\n\
             fn run(text: str, borrow mut bytes: slice<u8>, first: i64, apply: fn(i64) -> i64) -> i64 {{\n  mut source := text\n  out := builder()\n  mut other := buffer(8)\n  mut cursor := 0\n  mut total := first\n  loop {{\n    if cursor >= source.len() {{ break }}\n    {body}\n  }}\n  return total + cursor + out.to_string().len() + other.bytes().len()\n}}\n"
        );
        let ir = emit_llvm_with_exports(&source, &["run"]);
        assert_eq!(ir.matches("call i64 @align_rt_str_find_next").count(), ahead, "{name}");
    }
}

/// The list of a loop which is entered again knows nothing of the text before, and a `string` has one too.
#[test]
fn each_entry_begins_with_an_empty_list() {
    if !backend_available() {
        return;
    }
    let source = r#"fn sum(texts: slice<str>) -> i64 {
  mut total := 0
  mut row := 0
  loop {
    if row == texts.len() { break }
    s := texts[row]
    mut at := 0
    loop {
      if at >= s.len() { break }
      found := s[at..s.len()].find("\n") else { break }
      total = total * 3 + found
      at = at + found + 1
    }
    row = row + 1
  }
  return total
}

fn owned(text: str) -> i64 {
  s := text.clone()
  mut total := 0
  mut at := 0
  loop {
    if at >= s.len() { break }
    found := s[at..s.len()].find("\n") else { break }
    total = total * 3 + found
    at = at + found + 1
  }
  return total
}

fn main() -> i32 {
  print(sum(["a\nbb\n\n", "ccc\nd\n", "", "\n\neeee\n", "ffffff"]))
  print(owned("a\nbb\n\nccc\n"))
  return 0
}
"#;
    assert_eq!(emit_llvm(source).matches("call i64 @align_rt_str_find_next").count(), 2);
    let out = build_and_run("search-ahead-again", source);
    let sum = |parts: &[i64]| parts.iter().fold(0, |total, part| total * 3 + part);
    let expected = format!("{}\n{}\n", sum(&[1, 2, 0, 3, 1, 0, 0, 4]), sum(&[1, 2, 0, 3]));
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{}", String::from_utf8_lossy(&out.stderr));
}

/// Lines of many lengths, a byte which is seldom, and places which go back and forth, beside searches of one call each.
#[test]
fn places_found_ahead_are_those_of_single_searches() {
    if !backend_available() {
        return;
    }
    let source = r#"fn once(s: str, at: i64) -> i64 = s[at..s.len()].find("\n") else { -1 }

fn text(lines: i64, step: i64) -> string {
  out := builder()
  mut i := 0
  loop {
    if i == lines { break }
    mut k := 0
    loop {
      if k >= i * step % 211 { break }
      out.write("é")
      k = k + 1
    }
    out.write("\n")
    i = i + 1
  }
  out.write("end")
  return out.to_string()
}

fn wrong(s: str) -> i64 {
  mut count := 0
  mut cursor := 0
  loop {
    if cursor >= s.len() { break }
    found := s[cursor..s.len()].find("\n")
    at := found else { -1 }
    if at != once(s, cursor) { count = count + 1 }
    if at < 0 { break }
    cursor = cursor + at + 1
  }
  // The same place again, and places behind the next and in front of the last one.
  mut turn := 0
  cursor = 0
  loop {
    if turn == 300 { break }
    at := s[cursor..s.len()].find("\n") else { -1 }
    if at != once(s, cursor) { count = count + 1 }
    turn = turn + 1
    mut next := if turn % 3 == 0 { cursor } else if turn % 5 == 0 { cursor / 2 } else { cursor + turn * 7 % 150 }
    if next > s.len() { next = next % s.len() }
    loop {
      if next == 0 || next == s.len() { break }
      if s.bytes()[next] as i64 / 64 != 2 { break }
      next = next - 1
    }
    cursor = next
  }
  return count
}

fn main() -> i32 {
  mut lines := 0
  loop {
    if lines == 40 { break }
    print(wrong(text(lines, 1)) + wrong(text(lines, 13)) + wrong(text(lines, 97)) + wrong(text(lines, 0)))
    lines = lines + 1
  }
  print(wrong("\n") + wrong("x") + wrong(text(3000, 7)))
  return 0
}
"#;
    assert_eq!(emit_llvm(source).matches("call i64 @align_rt_str_find_next").count(), 2);
    let out = build_and_run("search-ahead", source);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "0\n".repeat(41), "{}", String::from_utf8_lossy(&out.stderr));
}

/// Each list takes 824 bytes of the frame. Loops in a row, and loops in a loop, take turns; a loop around them has its own.
#[test]
fn loops_take_turns_with_lists() {
    if !backend_available() {
        return;
    }
    let line = |cursor: &str, byte: &str| format!("s[{cursor}..s.len()].find(\"{byte}\") else {{ s.len() - {cursor} }}");
    let inner = |byte: &str| {
        format!("    {{ mut b := cursor\n    loop {{ if b >= s.len() {{ break }}\n      step := {}\n      total = total * 3 + step\n      b = b + step + 1\n      if step > 2 {{ break }}\n    }} }}\n", line("b", byte))
    };
    let (row, nest) = (
        ["a", "b", "a", "c", "b", "a"].map(|byte| format!("  {{ mut cursor := 0\n  loop {{ if cursor >= s.len() {{ break }}\n    at := {}\n    total = total * 3 + at\n    cursor = cursor + at + 1\n  }} }}\n", line("cursor", byte))).join(""),
        format!("  {{ mut cursor := 0\n  loop {{ if cursor >= s.len() {{ break }}\n    at := {}\n{}{}    total = total * 3 + at\n    cursor = cursor + at + 1\n  }} }}\n", line("cursor", "c"), inner("a"), inner("b")),
    );
    for (name, lists, searches, loops) in [("row", 1, 6, &row), ("nest", 2, 3, &nest), ("both", 2, 9, &format!("{row}{nest}"))] {
        let source = format!(
            "fn run(s: str) -> i64 {{\n  mut total := 0\n{loops}  return total\n}}\n\
             fn main() -> i32 {{\n  print(run(\"abcaabbccxabcyyyyaaab\"))\n  print(run(\"\"))\n  print(run(\"cba cba cccc b\"))\n  return 0\n}}\n"
        );
        let ir = emit_llvm(&source);
        let run = ir.split("define ").find(|body| body.contains("search.list")).expect("the searches have a list");
        assert_eq!(run.matches("= alloca [103 x i64]").count(), lists, "{name}");
        assert_eq!(run.matches("call i64 @align_rt_str_find_next").count(), searches, "{name}");
        // A part which ends before the text has the same answers, and no list.
        let plain = source.replace("..s.len()]", "..s.len() + 0 * total]");
        assert!(!emit_llvm(&plain).contains("search.list"));
        let (ahead, single) = (build_and_run("search-ahead-turns", &source), build_and_run("search-ahead-plain", &plain));
        assert_eq!(String::from_utf8_lossy(&ahead.stdout), String::from_utf8_lossy(&single.stdout), "{name}");
        assert_eq!(ahead.stdout.iter().filter(|&&byte| byte == b'\n').count(), 3);
    }
}
