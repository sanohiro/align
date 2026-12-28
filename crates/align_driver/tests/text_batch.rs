//! End-to-end checks for ordinary literal delimiter scans and builder appends.
#[cfg(unix)]
#[path = "helpers/owned_fixture.rs"]
mod owned_fixture;
mod common;
use common::*;

const FIRST: &str = r#"pub fn first(s: str, t: str) -> i64 {
    mut pos := s.len()
    a := s.find(",") else s.len()
    b := s.find("\0") else s.len()
    c := s.find("|") else s.len()
    d := s.find(",") else s.len()
    if a < pos { pos = a }
    if b < pos { pos = b }
    if c < pos { pos = c }
    if d < pos { pos = d }
    return pos
}
"#;

fn last() -> String {
    FIRST
        .replace("first(", "last(")
        .replace("s.len()", "-1")
        .replace(".find(", ".rfind(")
        .replace(" < ", " > ")
}

fn mir(src: &str) -> String {
    let mut sm = SourceMap::new();
    let program = lower_to_mir(&check(&mut sm, "text", src).hir);
    align_mir::print::program_to_string(&program)
}

#[test]
fn delimiter_scan_requires_a_closed_reduction() {
    assert!(!mir(FIRST).contains("str_find("));
    assert!(!mir(&last()).contains("str_rfind("));
    for case in [
        FIRST.replace("a := s.", "a := t."),
        FIRST.replace("a < pos", "a > pos"),
        FIRST.replace("pos = a", "pos = b"),
        FIRST.replace("return pos", "return pos + a"),
        FIRST.replace("pos = c", "pos = c; print(c)"),
        FIRST.replace("else s.len()", "else 0"),
        FIRST.replace("\"|\"", "\"é\""),
        FIRST.replace("if c <", "print(pos); if c <"),
        FIRST.replace("c := s.find", "c := s.rfind"),
    ] {
        let lowered = mir(&case);
        assert!(lowered.contains("str_find("), "{case}");
    }
}

const JOIN: &str = r#"pub fn join(left: str, right: str) -> string {
    b := builder()
    b.write(left)
    b.write("日")
    b.write(right)
    return b.to_string()
}
"#;

#[test]
fn adjacent_writes_preserve_barriers_and_triples() {
    assert!(mir(JOIN).contains("builder_new(cap=%"));
    let barrier = JOIN.replace("b.write(right)", "print(b.len()); b.write(right)");
    assert!(mir(&barrier).contains("builder_new(cap=0_i64)"));
    let src = r#"pub fn f(x: str) -> i64 {
        b := builder()
        b.write(x)
        b.write("b")
        return b.to_string().len()
    }
"#;
    assert_eq!(mir(src).matches("builder_write_pair(").count(), 1);
    for barrier in [
        "print(b.len())",
        "print(0)",
        "if x.len() == 0 { b.write(x) }",
    ] {
        let altered = src.replace("b.write(x)", &format!("b.write(x); {barrier}"));
        assert!(!mir(&altered).contains("builder_write_pair("));
    }
    let triple = mir(&src.replace("return b.", "b.write_int(0); b.write(x); return b."));
    assert!(triple.contains("builder_write_str_int_str("));
    assert!(!triple.contains("builder_write_pair("));
    let other = src
        .replace("b := builder()", "b := builder(); z := builder()")
        .replace("b.write(\"b\")", "z.write(\"b\")")
        .replace("return b.", "return z.to_string().len() + b.");
    assert!(!mir(&other).contains("builder_write_pair("));
}

#[test]
fn imported_scans_and_writes_agree_with_byte_oracle() {
    #[cfg(unix)]
    owned_fixture::run("imported_scans_and_writes_agree_with_byte_oracle", imported_scans_and_writes_agree_with_byte_oracle_in);
    #[cfg(not(unix))]
    imported_scans_and_writes_agree_with_byte_oracle_in(align_driver::ArtifactStage::temp("fixture").unwrap().path());
}

fn imported_scans_and_writes_agree_with_byte_oracle_in(_: &std::path::Path) {
    if !backend_available() {
        return;
    }
    let lib = format!("module lib\n{FIRST}\n{JOIN}\n{}\n", last())
        + r#"
pub fn show(s: str) {
    i := first(s, s)
    j := last(s, s)
    print(i)
    print(j)
    b := builder()
    left := s[0..i]
    right := s[j+1..s.len()]
    b.write(left)
    b.write(right)
    text := b.to_string()
    print(text)
    print(join(left, right))
}
"#;
    let mut main = String::from(r#"module main
import lib
fn replace() {
    mut text := builder(8)
    mut numbers: array_builder<i64> := array_builder(2)
    mut i := 0
    loop {
        text.write("value=")
        text.write_int(i)
        text.write("!")
        numbers.push(i)
        if i == 3 { break }
        text = builder(16)
        numbers = array_builder(4)
        i = i + 1
    }
    print(text.to_string())
    first := numbers[0]
    print(numbers.build().len())
    print(first)
}
fn main() {
    replace()
"#);
    let mut expected = String::from("value=3!\n1\n3\n");
    for sample in [
        "",
        "abc",
        "λ|漢字",
        "\0",
        "z\0w",
        ",a,",
        "🙂",
        "|last",
        "end,",
        "é,x|y\0z",
    ] {
        let delimiter = |&c: &u8| matches!(c, b',' | b'|' | 0);
        let i = sample
            .as_bytes()
            .iter()
            .position(delimiter)
            .unwrap_or(sample.len());
        let j = sample.as_bytes().iter().rposition(delimiter);
        let start = j.map_or(0, |n| n + 1);
        let index = j.map_or_else(|| "-1".to_owned(), |n| n.to_string());
        expected.push_str(&format!(
            "{i}\n{index}\n{0}{1}\n{0}日{1}\n",
            &sample[..i],
            &sample[start..]
        ));
        main.push_str(&format!("lib.show(\"{}\")\n", sample.replace('\0', "\\0")));
    }
    main.push_str("}\n");
    let files = [("lib.align", lib.as_str()), ("main.align", main.as_str())];
    for out in [
        build_and_run_multi("text-whole", &files, "main.align"),
        build_per_unit_multi("text-per-unit", &files, "main.align").link_and_run(),
    ] {
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, expected.as_bytes());
    }
}
