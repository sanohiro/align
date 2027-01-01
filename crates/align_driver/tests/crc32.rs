//! `compress.crc32` (plan 507).

mod common;
use common::*;

/// Every form of the input, the second argument, a fresh owned input, a parallel closure, the trailer of gzip and a chunk of
/// PNG, beside a function of the program with the same name.
#[test]
fn crc32_of_every_input() {
    if !backend_available() {
        return;
    }
    let source = r#"import std.compress
import std.encoding

fn crc32(data: slice<u8>) -> i64 = data.len()

fn main() -> Result<(), Error> {
  text := "123456789"
  owned := text.clone()
  print(compress.crc32(text))
  print(compress.crc32(owned))
  print(compress.crc32(text.bytes()))
  print(owned.len())
  print(compress.crc32(text[4..], compress.crc32(text[..4])))
  print(compress.crc32(encoding.hex_encode(text.bytes())))
  print(compress.crc32(""))
  print(compress.crc32("", 7))
  start: u32 := 4294967295
  print(compress.crc32("a", start))
  print(crc32(text.bytes()))
  sums := ["IEND", "", "123456789"].par_map(fn word { compress.crc32(word) }).to_array()
  print(sums[0])
  print(sums[1])
  print(sums[2])
  packed := compress.gzip_compress(text.bytes(), 6)?
  print(packed.bytes().u32_le(packed.len() - 8) == compress.crc32(text))
  return Ok(())
}
"#;
    let out = build_and_run("crc32", source);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "3421780262\n3421780262\n3421780262\n9\n3421780262\nHEX\n0\n7\nLAST\n9\n2923585666\n0\n3421780262\ntrue\n"
            .replace("HEX", &crc32(b"313233343536373839", 0).to_string())
            .replace("LAST", &crc32(b"a", u32::MAX).to_string()),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn crc32(bytes: &[u8], previous: u32) -> u32 {
    !bytes.iter().fold(!previous, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| (crc >> 1) ^ (0xedb8_8320 * (crc & 1)))
    })
}

#[test]
fn wrong_calls_of_crc32_are_refused() {
    for (import, call, wanted) in [
        ("", "compress.crc32(\"a\")", "std.compress"),
        ("import std.compress\n", "compress.crc32()", "expects 1 or 2 arguments (data, optional previous), got 0"),
        ("import std.compress\n", "compress.crc32(\"a\", 0, 0)", "expects 1 or 2 arguments (data, optional previous), got 3"),
        ("import std.compress\n", "compress.crc32(5)", "'compress.crc32' expects a str, string, or bytes (slice<u8>), got"),
        ("import std.compress\n", "compress.crc32(\"a\", n)", "'compress.crc32' previous must be u32, got i64"),
        ("import std.compress\n", "compress.crc32(\"a\", \"b\")", "previous must be u32, got str"),
    ] {
        let found = check_diagnostics("crc32-refused", &format!("{import}fn run(n: i64) -> u32 {{\n  return {call}\n}}\n"));
        assert!(found.contains(wanted), "{call}: {found}");
    }
}

/// The bytes stay borrowed while the second argument is taken, which may also leave the function.
#[test]
fn the_second_argument_of_crc32_comes_after_the_bytes() {
    let found = check_diagnostics(
        "crc32-grow",
        r#"import std.compress
fn grow(borrow mut b: buffer) -> u32 {
  b.append("0123456789")
  return 1
}
fn main() -> i32 {
  mut b := buffer(4)
  print(compress.crc32(b.bytes(), grow(b)))
  return 0
}
"#,
    );
    assert!(found.contains("value snapshot was invalidated"), "{found}");
    if !backend_available() {
        return;
    }
    let out = build_and_run(
        "crc32-early",
        r#"import std.compress
fn sum(previous: Option<u32>) -> u32 {
  return compress.crc32("123456789".clone(), previous else { return 9 })
}
fn main() -> i32 {
  print(sum(None))
  print(sum(Some(0)))
  return 0
}
"#,
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "9\n3421780262\n", "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn a_program_with_checksums_alone_links_no_codec() {
    let libraries = |call: &str| {
        let mut sources = SourceMap::new();
        let source = format!("import std.compress\nfn main() -> i32 {{\n  kept := {call}\n  return 0\n}}\n");
        let checked = check(&mut sources, "crc32-libraries", &source);
        assert!(!checked.diags.has_errors());
        lower_to_mir(&checked.hir).link_libs
    };
    assert!(libraries("compress.crc32(\"a\")").is_empty());
    assert!(libraries("compress.gzip_compress(\"a\", 1)").contains(&"z".into()));
}
