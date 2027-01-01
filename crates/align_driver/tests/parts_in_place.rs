//! Parts of texts and bytes whose length is known are written without a call of the runtime while there is room
//! (plan 504).

mod common;
use common::*;

/// Which parts have a known length. With one, the program reads the room of the owner by itself.
#[test]
fn parts_of_a_known_length_are_written_in_place() {
    if !backend_available() {
        return;
    }
    for (name, in_place, part) in [
        ("one byte", true, "data[at..at + 1]"),
        ("32 bytes", true, "data[at..at + 32]"),
        ("a place which is computed", true, "{ from := at * 2\n    data[from..from + 3] }"),
        ("a literal place", true, "data[2..2 + 3]"),
        ("two literal places", true, "data[2..5]"),
        ("33 bytes", false, "data[at..at + 33]"),
        ("no byte", false, "data[at..at + 0]"),
        ("another place", false, "data[at..count + 1]"),
        ("a place before", false, "data[at..at - 1]"),
        ("up to a place", false, "data[..at]"),
        ("a place which moves between its two reads", false, "data[at..{ at = at + 1\n    at + 2 }]"),
    ] {
        for (owner, write, ty) in [("buffer(count)", "append", "slice<u8>"), ("builder()", "write", "str")] {
            let source = format!(
                "fn run(data: {ty}, count: i64, start: i64) -> i64 {{\n  mut at := start\n  mut out := {owner}\n  out.{write}({part})\n  return out.len() + at\n}}\n"
            );
            let ir = emit_llvm_with_exports(&source, &["run"]);
            assert_eq!(ir.contains("push.room"), in_place, "{name}, {owner}: {ir}");
        }
    }
}

/// Each length from 1 to 34 behind owners with and without room, in a loop and outside of one, beside the same bytes one
/// by one.
#[test]
fn parts_are_written_as_byte_by_byte() {
    if !backend_available() {
        return;
    }
    let mut functions = String::new();
    let mut calls = String::new();
    for len in 1..=34 {
        functions.push_str(&format!(
            "fn part{len}(s: str) -> bool {{
  data := s.bytes()
  mut a := buffer(7)
  mut b := buffer(0)
  text := builder()
  mut i := 0
  loop {{
    if i + {len} > s.len() {{ break }}
    a.append(data[i..i + {len}])
    text.write(s[i..i + {len}])
    mut k := 0
    loop {{
      if k == {len} {{ break }}
      b.put_u8(data[i + k])
      k = k + 1
    }}
    i = i + 3
  }}
  a.append(data[1..1 + {len}])
  text.write(s[1..1 + {len}])
  b.append(data[1..{end}])
  mut at := 2
  a.append(data[at..at + {len}])
  text.write(s[at..at + {len}])
  b.append(data[at..at + {len} + 0])
  mut roomy := buffer(100)
  mut tight := buffer(1)
  roomy.append(data[at..at + {len}])
  tight.append(data[at..at + {len}])
  if roomy.bytes().as_str()? != s[2..{end} + 1] || tight.bytes().as_str()? != s[2..{end} + 1] {{ return false }}
  whole := text.to_string()
  return a.bytes().as_str()? == b.bytes().as_str()? && whole == b.bytes().as_str()?
}}
",
            end = len + 1
        ));
        calls.push_str(&format!("  if !part{len}(s) {{ print({len}) }}\n"));
    }
    let functions = functions.replace("-> bool {", "-> Result<bool, Error> {").replace("return false", "return Ok(false)").replace("  return a.", "  return Ok(a.").replace(".as_str()?\n}", ".as_str()?)\n}");
    let calls = calls.replace("(s) {", "(s)? {");
    let source = format!(
        "{functions}fn main() -> Result<(), Error> {{\n  s := \"The quick brown fox jumps over the lazy dog, and 0123456789 times so.\"\n{calls}  print(\"done\")\n  return Ok(())\n}}\n"
    );
    let out = build_and_run("parts-in-place", &source);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "done\n", "{}", String::from_utf8_lossy(&out.stderr));
}

/// A loop which only writes such parts keeps the fields of its owner in registers.
#[test]
fn a_loop_of_parts_has_a_cursor() {
    if !backend_available() {
        return;
    }
    for (end, cursor) in [("at + 3", true), ("at + 33", false)] {
        let ir = emit_llvm_with_exports(
            &format!(
                "fn run(data: slice<u8>) -> buffer {{\n  mut out := buffer(9)\n  mut at := 0\n  loop {{\n    if at + 33 > data.len() {{ break }}\n    out.append(data[at..{end}])\n    at = at + 4\n  }}\n  return out\n}}\n"
            ),
            &["run"],
        );
        assert_eq!(ir.contains("cursor."), cursor, "{end}: {ir}");
    }
}

/// A buffer which writes parts of its own bytes, with room and without.
#[test]
fn a_buffer_writes_parts_of_itself() {
    if !backend_available() {
        return;
    }
    for capacity in [4, 64] {
        let source = format!(
            "fn main() -> Result<(), Error> {{\n  mut b := buffer({capacity})\n  b.append(\"abcd\")\n  mut i := 0\n  loop {{\n    if i == 9 {{ break }}\n    b.append(b.bytes()[i..i + 3])\n    i = i + 1\n  }}\n  print(b.bytes().as_str()?)\n  return Ok(())\n}}\n"
        );
        let mut text = String::from("abcd");
        for i in 0..9 {
            text.push_str(&text[i..i + 3].to_string());
        }
        let out = build_and_run("parts-of-itself", &source);
        assert_eq!(String::from_utf8_lossy(&out.stdout), text + "\n", "{capacity}");
    }
}

/// The checks of a part stay in front of the write.
#[test]
fn a_part_outside_of_the_text_still_ends_the_program() {
    if !backend_available() {
        return;
    }
    for (text, at) in [("abc", "2"), ("abc", "-1"), ("abc", "9223372036854775807"), ("aéc", "0")] {
        let source = format!(
            "fn run(s: str, at: i64) -> i64 {{\n  out := builder()\n  out.write(s[at..at + 2])\n  return out.len()\n}}\nfn main() {{ print(run(\"{text}\", {at})) }}\n"
        );
        let out = build_and_run("part-outside", &source);
        assert!(!out.status.success() && out.stdout.is_empty(), "{text} {at}");
    }
}
