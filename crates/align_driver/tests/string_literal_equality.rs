//! What a program with the bodies of the runtime sees in a text without a call: `==` and `!=` with a literal of up to
//! 16 bytes (plan 455), `<` and its kin where the first bytes differ, and `trim` of a text which has nothing to trim
//! (plan 479).

mod common;
use common::*;

fn mir_of(src: &str) -> align_driver::MirProgram {
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "literals", src);
    assert!(!checked.diags.has_errors(), "{}", align_driver::format_diagnostics(&sm, &checked.diags));
    lower_to_mir(&checked.hir)
}

const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";

/// Every length around the limit, every place of a changed byte, neighbours of the length, the
/// literal on either side, and a text of an unknown address.
#[test]
fn literals_of_every_length_see_every_byte() {
    if !backend_available() {
        return;
    }
    let mut src = String::from("fn find(s: str) -> i64 {\n  mut found := 0\n");
    for len in 0..=18 {
        let literal = &LETTERS[..len];
        src.push_str(&format!(
            "  if s == \"{literal}\" {{ found = found + {} }}\n  if \"{literal}\" != s {{ found = found + {} }}\n",
            1u64 << len,
            1u64 << (len + 20),
        ));
    }
    src.push_str("  return found\n}\nfn main() -> i32 {\n");
    let mut texts: Vec<String> = Vec::new();
    for len in 0..=19 {
        texts.push(LETTERS[..len].to_string());
        for at in 0..len {
            let mut text = LETTERS[..len].as_bytes().to_vec();
            text[at] ^= 1;
            texts.push(String::from_utf8(text).expect("ASCII"));
        }
    }
    let mut want = String::new();
    for (at, text) in texts.iter().enumerate() {
        // The byte in front moves the text to an odd address.
        src.push_str(&format!("  t{at} := \"-{text}\".clone()\n  print(find(t{at}[1..{}]))\n", text.len() + 1));
        let found: u64 = (0..=18)
            .map(|len| if text == &LETTERS[..len] { 1u64 << len } else { 1u64 << (len + 20) })
            .sum();
        want.push_str(&format!("{found}\n"));
    }
    // Two literals, and an empty view.
    src.push_str("  none := \"\".clone()\n  print(\"abc\" == \"abc\")\n  print(\"abc\" == \"abd\")\n  print(\"abc\" != \"ab\")\n");
    src.push_str("  print(none == \"\")\n  return 0\n}\n");
    want.push_str("true\nfalse\ntrue\ntrue\n");
    prints_with_and_without_the_bodies(&src, &want);
}

fn prints_with_and_without_the_bodies(src: &str, want: &str) {
    let mir = mir_of(src);
    for bodies in [true, false] {
        let stage = align_driver::ArtifactStage::temp("literal-equality").expect("stage");
        let (obj, exe) = (stage.path().join("program.o"), stage.path().join("program"));
        emit_object_file(&mir, &obj, BuildTarget::Baseline, Profile::Release, &[], bodies).expect("codegen");
        link_executable(&align_driver::CDriver::default(), &obj, &exe, &mir.link_libs, Profile::Release).expect("link");
        let out = std::process::Command::new(&exe).output().expect("run");
        assert_eq!(out.status.code(), Some(0));
        assert_eq!(String::from_utf8_lossy(&out.stdout), want, "runtime bodies: {bodies}");
    }
}

/// The limit of 16 bytes, on both sides of the operator, and only the empty literal without the runtime bodies.
#[test]
fn only_a_longer_literal_calls_the_runtime() {
    if !backend_available() {
        return;
    }
    for (len, calls) in [(0, 0), (1, 0), (16, 0), (17, 2)] {
        let literal = &LETTERS[..len];
        let src = format!(
            "pub fn is(s: str) -> bool = s == \"{literal}\"\npub fn is_not(s: str) -> bool = \"{literal}\" != s\nfn main() -> i32 = 0\n"
        );
        let mir = mir_of(&src);
        let calls_of = |bodies| {
            let exports = ["is".to_string(), "is_not".to_string()];
            let ir = emit_llvm_ir(&mir, BuildTarget::Baseline, Profile::Release, false, &exports, bodies).expect("IR");
            ir.matches("call i32 @align_rt_str_eq(").count()
        };
        assert_eq!(calls_of(true), calls, "{len} bytes");
        assert_eq!(calls_of(false), if len == 0 { 0 } else { 2 }, "{len} bytes without the bodies");
    }
}

/// `<` looks at the first bytes in the program, and `trim` at the ends, only where a literal is compared there too.
#[test]
fn first_bytes_and_ends_are_looked_at_with_the_bodies() {
    if !backend_available() {
        return;
    }
    let names = ["less", "trimmed", "front", "back"];
    let mir = mir_of(
        "pub fn less(a: str, b: str) -> bool = a < b\npub fn trimmed(s: str) -> i64 = s.trim().len()\npub fn front(s: str) -> i64 = s.trim_start().len()\npub fn back(s: str) -> i64 = s.trim_end().len()\nfn main() -> i32 = 0\n",
    );
    for (bodies, wanted) in [(true, [1, 3]), (false, [0, 0])] {
        let ir = emit_llvm_ir(&mir, BuildTarget::Baseline, Profile::Release, false, &names.map(String::from), bodies).expect("IR");
        assert_eq!(["\nord.bytes:", "\ntrim.ends:"].map(|label| ir.matches(label).count()), wanted, "bodies: {bodies}\n{ir}");
        // What they do not decide, the runtime does.
        assert_eq!(ir.matches("call i32 @align_rt_str_cmp(").count(), 1, "{ir}");
    }
}

/// A literal of the language with this text.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.chars().map(|c| format!("\\u{{{:x}}}", c as u32)).collect::<String>())
}

/// Every pair of texts which are empty, begin with the lowest and the highest bytes, or share a beginning, with all
/// four operators, and with a literal in a pipeline.
#[test]
fn texts_have_the_order_of_their_bytes() {
    if !backend_available() {
        return;
    }
    let texts = ["", "a", "b", "ab", "aa", "abcdefgh", "abcdefghi", "abcdefgi", "\u{e9}a", "\u{1f600}", " ", "\t", "\0", "~", "B"];
    let list = texts.map(quoted).join(", ");
    let src = format!(
        "fn order(a: str, b: str) -> i64 {{
  mut s := 0
  if a < b {{ s = s + 1 }}
  if a <= b {{ s = s + 2 }}
  if a > b {{ s = s + 4 }}
  if a >= b {{ s = s + 8 }}
  return s
}}
fn main() -> i32 {{
  xs := [{list}]
  print(xs.where(fn x {{ x < \"abcdefgh\" }}).count())
  print(xs.where(fn x {{ x >= \"\" }}).count())
  mut i := 0
  loop {{
    if i >= xs.len() {{ break }}
    mut j := 0
    loop {{
      if j >= xs.len() {{ break }}
      print(order(xs[i], xs[j]))
      j = j + 1
    }}
    i = i + 1
  }}
  return 0
}}
"
    );
    let below = texts.iter().filter(|text| text.as_bytes() < b"abcdefgh").count();
    let mut want = format!("{below}\n{}\n", texts.len());
    for a in texts.map(str::as_bytes) {
        for b in texts.map(str::as_bytes) {
            let order = u8::from(a < b) + 2 * u8::from(a <= b) + 4 * u8::from(a > b) + 8 * u8::from(a >= b);
            want.push_str(&format!("{order}\n"));
        }
    }
    prints_with_and_without_the_bodies(&src, &want);
}

/// White space, control characters which are none, and characters of several bytes at one end, at both and alone.
#[test]
fn only_white_space_is_trimmed() {
    if !backend_available() {
        return;
    }
    let ends = ["", " ", "\t", "\r\n ", "\u{c}", "\u{b}", "\0", "\u{1f}", "\u{a0}", "!"];
    let mut src = String::from(
        "fn ends(text: str, both: str, start: str, end: str) -> bool = text.trim() == both && text.trim_start() == start && text.trim_end() == end\nfn main() -> i32 {\n",
    );
    let mut want = String::new();
    for middle in ["", "x", "a b"] {
        for start in ends {
            for end in ends {
                let text = format!("{start}{middle}{end}");
                let space = |c: char| c.is_ascii_whitespace();
                let parts = [&text, text.trim_matches(space), text.trim_start_matches(space), text.trim_end_matches(space)];
                src.push_str(&format!("  print(ends({}))\n", parts.map(quoted).join(", ")));
                want.push_str("true\n");
            }
        }
    }
    src.push_str("  return 0\n}\n");
    prints_with_and_without_the_bodies(&src, &want);
}
