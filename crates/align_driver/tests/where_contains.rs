//! `xs.where(fn s { s.contains(needle) })`: a `where` like every other one. The runtime searches a text
//! without preparing the needle, so nothing is built before the loop and nothing is freed behind it.

mod common;
use common::*;

/// The needle which the loop does not change is captured, and the search is the ordinary one.
#[test]
fn a_captured_needle_calls_the_ordinary_search() {
    if !backend_available() {
        return;
    }
    let src = r#"
fn main() -> i32 {
  n := "match"
  xs := ["skip", "match_one", "nope", "match_two"]
  kept := xs.where(fn s { s.contains(n) }).to_array()
  return kept.len() as i32
}
"#;
    let ir = emit_llvm(src);
    assert!(ir.contains("call i32 @align_rt_str_contains("), "{ir}");
    assert!(!ir.contains("finder"), "{ir}");
    assert_eq!(build_and_run("where-contains-array", src).status.code(), Some(2));
}

/// The pipeline and a loop written by hand agree for a needle which is empty, found, missing, or longer
/// than every text, and for one taken from the element.
#[test]
fn needles_of_all_kinds_agree_with_a_loop() {
    if !backend_available() {
        return;
    }
    let src = r#"
fn piped(n: str) -> i64 {
  xs := ["", "a", "ab", "abc", "xyz", "aXbc", "a text which is longer than sixteen bytes, abc", "ab"]
  return xs.where(fn s { s.contains(n) }).count()
}
fn by_hand(n: str) -> i64 {
  xs := ["", "a", "ab", "abc", "xyz", "aXbc", "a text which is longer than sixteen bytes, abc", "ab"]
  mut c := 0
  mut i := 0
  return loop {
    if i >= xs.len() { break c }
    if xs[i].contains(n) { c = c + 1 }
    i = i + 1
  }
}
fn main() -> i32 {
  print(piped(""))
  print(piped("ab"))
  print(piped("abcdefzzz"))
  print(piped("a"))
  print(piped("X"))
  print(piped("which is longer"))
  same := piped("") == by_hand("") && piped("ab") == by_hand("ab") && piped("a") == by_hand("a")
  print(same)
  own := ["ab", "ba", "cc"]
  print(own.where(fn s { s.contains(s[0..1]) }).count())
  return 0
}
"#;
    let out = build_and_run("where-contains-kinds", src);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "8\n4\n0\n6\n1\n1\ntrue\n3\n");
}

/// A needle which a function computes is computed for each element.
#[test]
fn a_computed_needle_runs_for_each_element() {
    if !backend_available() {
        return;
    }
    let src = r#"
fn get() -> str {
  print(1)
  return "x"
}
fn main() -> i32 {
  xs := ["xa", "bx", "cc"]
  return xs.where(fn s { s.contains(get()) }).count() as i32
}
"#;
    let out = build_and_run("where-contains-call", src);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1\n1\n1\n");
    assert_eq!(out.status.code(), Some(2));
}

/// The predicate is a function of its own which yields a `bool`, so `?` has no place in it.
#[test]
fn a_needle_with_a_question_mark_is_rejected() {
    let src = r#"
fn fallible() -> Result<str, i64> = Ok("x")
fn run() -> Result<i64, i64> {
  xs := ["ax", "bx"]
  return Ok(xs.where(fn s { s.contains(fallible()?) }).count())
}
fn main() -> i32 = 0
"#;
    let diagnostics = check_diagnostics("where-contains-try", src);
    assert!(diagnostics.contains('?'), "{diagnostics}");
}
