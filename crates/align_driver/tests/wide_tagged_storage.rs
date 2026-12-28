//! Plan288. The same union crosses a generic move, branch, loop, Drop,
//! unit and cache boundaries. Keep a separate exported ABI control.
#![cfg(unix)]
mod common;
#[path = "helpers/owned_fixture.rs"]
mod owned_fixture;
use common::*;

const LIBRARY: &str = r#"module packet

pub Payload { flag: u8, words: [i64; 9], text: string }
pub fn identity<T>(v: T) -> T = v
pub fn create(i: i64) -> Result<Payload, i64> {
    if i == 0 { return Err(77) }
    flag: u8 := 12
    return Ok(Payload { flag: flag, words: [i,2,3,4,5,6,7,8,i + 9], text: "packet".clone() })
}
pub fn unwrap(i: i64) -> Result<i64, i64> {
    p := identity(create(i))?
    return Ok((p.flag as i64) + p.words[0] + p.words[8] + p.text.len())
}
"#;
const APP: &str = r#"module main
import packet
pub fn main() {
    mut i := 0
    mut last := packet.create(0)
    loop {
        if i == 4 { break }
        last = packet.create(i)
        result := packet.unwrap(i)
        match result {
            Ok(value) => print(value),
            Err(code) => print(code),
        }
        i = i + 1
    }
    p := last else { return }
    print(p.text)
    print(p.words[8])
}
"#;

#[test]
fn wide_tagged_storage() {
    owned_fixture::run("wide_tagged_storage", |_| {
        if !backend_available() {
            return;
        }
        let files = [("main.align", APP), ("packet.align", LIBRARY)];
        let expected = "77\n29\n31\n33\npacket\n12\n";
        let whole = build_and_run_multi("wide-tagged", &files, "main.align");
        let units = build_per_unit_multi("wide-tagged", &files, "main.align");
        for out in [whole, units.link_and_run()] {
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(out.stdout, expected.as_bytes());
        }
        let proj = Proj::new("wide-tags", &files, "main.align");
        let cache = proj.cache();
        assert_eq!(thin_build(&proj, &cache, 1).run(&proj), expected);
        let cached = thin_build(&proj, &cache, 1);
        assert!(cached.all_hit());
        assert_eq!(cached.run(&proj), expected);
    });
}

#[test]
fn wide_tagged_export() {
    if !backend_available() {
        return;
    }
    let ir = emit_llvm_with_exports(
        r#"pub Payload { flag: u8, words: [i64; 9] }
pub fn pass(v: Result<Payload, i64>) -> Result<Payload, i64> = v
"#,
        &["pass"],
    );
    let exported = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains("@pass("))
        .unwrap();
    assert!(exported.contains("sret("), "{exported}");
    assert!(exported.contains("byval("), "{exported}");
    assert_eq!(exported.matches("[10 x <8 x i8>]").count(), 2, "{exported}");
}
