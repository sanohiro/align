//! `==` and `!=` with a literal, compared in place up to 16 bytes (plan 455).

mod common;
use common::*;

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
    src.push_str("  return 0\n}\n");
    let out = build_and_run("literal-equality", &src);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), want);
}

/// The limit of 16 bytes, on both sides of the operator.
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
        let ir = emit_llvm_with_exports(&src, &["is", "is_not"]);
        assert_eq!(ir.matches("call i32 @align_rt_str_eq(").count(), calls, "{len} bytes:\n{ir}");
    }
}
