//! Explicit HTTP/2 selection through checked HIR, imported bodies, MIR and the object cache.
#![cfg(unix)]
#[path = "helpers/owned_fixture.rs"]
mod owned_fixture;
use align_driver::{BuildTarget, Profile};
use align_span::SourceMap;
use std::{fs, process::Command};

fn diagnostics(source: &str) -> String {
    let mut sm = SourceMap::new();
    let check = align_driver::check(&mut sm, "negative.align", source);
    assert!(check.diags.has_errors(), "unexpected acceptance: {source}");
    align_driver::format_diagnostics(&sm, &check.diags)
}

#[test]
fn receiver_lives_through_arguments_and_request_moves_once() {
    for method in ["request_http2", "request", "request_stream"] {
        let prefix = r#"import std.http
fn take(cl: http_client) -> http_request = http.request("GET","bad")
fn replace(borrow mut cl: http_client) -> http_request {
    cl = http.client()
    return http.request("GET","bad")
}
fn main() -> Result<(), Error> {
    mut cl := http.client()
"#;
        for arg in [
            "take(cl)",
            "replace(cl)",
            r#"{ cl = http.client(); http.request("GET","bad") }"#,
        ] {
            let source = format!("{prefix} result := cl.{method}({arg})?; return Ok(()) }}");
            let errors = diagnostics(&source);
            assert!(
                errors.contains("invalidated") || errors.contains("moved"),
                "{method}/{arg}: {errors}"
            );
        }
        let errors = diagnostics(&format!(
            "{prefix} req:=http.request(\"GET\",\"bad\"); first:=cl.{method}(req)?; again:=cl.request_http2(req)?;return Ok(()) }}"
        ));
        assert!(errors.contains("moved"), "{method}: {errors}");
    }
    for operation in [
        r#"cl.get({ cl = http.client(); "bad" })"#,
        r#"cl.post("bad", { cl = http.client(); "body" })"#,
        r#"cl.get_many(["bad"][..], { cl = http.client(); 1 })"#,
        "cl.timeout({ cl = http.client(); 1 })",
        "cl.max_response_body_bytes({ cl = http.client(); 1 })",
    ] {
        let errors = diagnostics(&format!(
            "import std.http\nfn main() {{ mut cl := http.client(); result := {operation} }}"
        ));
        assert!(
            errors.contains("invalidated") || errors.contains("moved"),
            "{operation}: {errors}"
        );
    }
    let unbound = diagnostics(
        r#"import std.http
fn main() { req := http.request("GET","bad"); result := http.client().request_http2(req) }"#,
    );
    assert!(unbound.contains("bind the http client"), "{unbound}");
    for arg in ["", "42", "1,2"] {
        let errors = diagnostics(&format!(
            "import std.http\nfn main() {{ cl:=http.client(); response:=cl.request_http2({arg}) }}"
        ));
        assert!(errors.contains("request_http2()"), "{errors}");
    }
}

const HELPER: &str = r#"module helpers
import std.http
pub fn keep(error: Error) -> Error = error
pub fn submit<T>(borrow cl: http_client, r: http_request, select: bool, marker: T) -> Result<http_response, Error> {
    selected := if select { r } else { http.request("GET", "bad") }
    req := loop { break selected }
    response := cl.METHOD(req).map_err(keep)?
    return Ok(response)
}
"#;
const MAIN: &str = r#"module main
import helpers
import std.http
fn early(borrow cl: http_client) -> Result<http_response, Error> {
    return cl.request_http2({ return Err(Error.Invalid); http.request("GET","bad") })
}
fn main() -> i32 {
    mut cl := http.client()
    r := http.request("GET","bad")
    first := match helpers.submit(cl,r,true,1) { Ok(a) => 1, Err(_) => 0 }
    cl = http.client()
    second := match early(cl) { Ok(b) => 1, Err(_) => 0 }
    if first != 0 || second != 0 { return 1 }
    return 0
}
"#;

#[test]
fn protocols_imported_generic_and_cache() {
    owned_fixture::run("protocols_imported_generic_and_cache", |stage| {
        let entry = stage.join("main.align");
        fs::write(&entry, MAIN).unwrap();
        let cache = align_driver::CacheContext::at(stage.join("cache"));
        let mut previous = None;
        for method in ["request", "request_http2"] {
            fs::write(
                stage.join("helpers.align"),
                HELPER.replace("METHOD", method),
            )
            .unwrap();
            let mut sm = SourceMap::new();
            let checked = align_driver::check(&mut sm, entry.to_str().unwrap(), MAIN);
            assert!(
                !checked.diags.has_errors(),
                "{}",
                align_driver::format_diagnostics(&sm, &checked.diags)
            );
            let mir = align_mir::lower_program_checked(&checked.hir, false, Some(&sm)).unwrap();
            let symbol = format!("@align_rt_http_client_{method}(");
            let check_call = |p: &align_mir::Program| {
                let ir = align_driver::emit_llvm_ir(
                    p,
                    BuildTarget::Baseline,
                    Profile::Release,
                    false,
                    &[],
                    false,
                )
                .unwrap();
                ir.lines()
                    .any(|line| line.contains("call ") && line.contains(&symbol))
            };
            assert!(check_call(&mir), "{method}");
            let mut last = None;
            for warm in [false, true] {
                let mut sm = SourceMap::new();
                let mut built = align_driver::build_package(
                    &mut sm,
                    entry.to_str().unwrap(),
                    MAIN,
                    &cache,
                    align_driver::UnitReuse::Allowed,
                );
                assert!(
                    !built.diags.has_errors(),
                    "{}",
                    align_driver::format_diagnostics(&sm, &built.diags)
                );
                assert_eq!(built.units.len(), 2);
                if warm {
                    assert!(
                        built
                            .units
                            .iter()
                            .all(|u| u.frontend.as_ref().is_some_and(|f| f.hit))
                    );
                }
                let units = (0..built.units.len())
                    .map(|i| built.materialize(i).unwrap().clone())
                    .collect::<Vec<_>>();
                assert!(units.iter().any(&check_call));
                let keys = units
                    .iter()
                    .map(align_interface::codegen_impl_hash)
                    .collect::<Vec<_>>();
                if warm {
                    assert_eq!(last.as_ref(), Some(&keys));
                }
                if let Some(old) = &previous {
                    assert_ne!(old, &keys);
                }
                last = Some(keys);
            }
            previous = last;
            let output = Command::new(env!("CARGO_BIN_EXE_alignc"))
                .args(["build", "main.align"])
                .current_dir(stage)
                .env("ALIGNC_CACHE", stage.join("objects"))
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let run = Command::new(stage.join("main"))
                .current_dir(stage)
                .output()
                .unwrap();
            assert!(run.status.success(), "{run:?}");
        }
    });
}
