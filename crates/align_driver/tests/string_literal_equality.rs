//! `==` and `!=` with a literal, compared in place up to 16 bytes (plan 455).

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
    let mir = mir_of(&src);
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
