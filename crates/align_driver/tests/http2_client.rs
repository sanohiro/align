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
    for method in [
        "request_http2",
        "request",
        "request_stream",
        "request_stream_http2",
    ] {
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

#[test]
fn streams_require_exclusive_advancement_and_retain_their_views() {
    for body in [
        "a := streams.submit(req)?; b := streams.submit(req)?",
        "a := streams.submit({ streams = other; req })?",
        r#"field := streams.header({ streams = other; "x" })"#,
        r#"field := streams.header("x") else ""; streams = other; print(field)"#,
        r#"field := streams.header("x") else ""; keep := streams; print(field)"#,
        "mut out := buffer(8); before := out.bytes(); id := streams.next(out)?; print(before.len())",
        "out := buffer(8); id := streams.next(out)?",
        "id := streams.next(req)?",
        "id := streams.submit(1)?",
        "id := streams.read(req)?",
    ] {
        let source = format!(
            "import std.http\nfn test(value: http2_streams, other: http2_streams, req: http_request) -> Result<(), Error> {{ mut streams := value; {body}; return Ok(()) }}\nfn main() {{}}"
        );
        let _ = diagnostics(&source);
    }
    let errors = diagnostics(
        r#"fn escape(owner: http2_streams) -> str {
    return arena { inner := owner; inner.header("x") else "" }
}
fn main() {}"#,
    );
    assert!(
        errors.contains("cannot escape") && errors.contains("borrows local storage"),
        "{errors}"
    );
    for body in ["value.submit(req)", "value.next(out)"] {
        let errors = diagnostics(&format!(
            "fn test(borrow value: http2_streams, req: http_request, borrow mut out: buffer) -> Result<i64, Error> = {body}\nfn main() {{}}"
        ));
        assert!(errors.contains("borrow mut"), "{errors}");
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

#[test]
fn drop_only_owner_retains_tls_linkage() {
    let mut sm = SourceMap::new();
    let checked = align_driver::check(
        &mut sm,
        "discard.align",
        "pub fn discard(value: http2_streams) {}\nfn main() { f := discard }",
    );
    assert!(
        !checked.diags.has_errors(),
        "{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let mir = align_mir::lower_program_checked(&checked.hir, false, Some(&sm)).unwrap();
    assert!(mir.link_libs.iter().any(|lib| lib.name() == "ssl"));
}

const MULTIPLEX: &str = r#"module helpers
pub fn keep(error: Error) -> Error = error
pub fn open<T>(borrow cl: http_client, req: http_request, marker: T) -> Result<http2_streams, Error> {
    streams := cl.request_stream_http2(req).map_err(keep)?
    return Ok(streams)
}
pub fn advance(borrow mut s: http2_streams, borrow mut out: buffer) -> Result<i64, Error> = s.next(out)
pub fn submit(borrow mut s: http2_streams, req: http_request) -> Result<i64, Error> = s.submit(req)
pub fn header(borrow s: http2_streams) -> Option<str> = s.header("x-test")
pub fn status(borrow s: http2_streams) -> i64 = s.status()
pub fn ended(borrow s: http2_streams) -> bool = s.ended()
"#;
const EVENTS: &str = r#"module main
import helpers
import std.http
fn early(borrow mut s: http2_streams) -> Result<i64, Error> {
    return s.submit({ return Err(Error.Invalid); http.request("GET","bad") })
}
fn run(flag: bool) -> Result<(), Error> {
    mut cl := http.client()
    first := helpers.open(cl, http.request("GET", "bad"), 1)?
    cl = http.client()
    selected := if flag { first } else { helpers.open(cl, http.request("GET", "bad"), 2)? }
    mut s := loop { break selected }
    if !flag { unused := early(s)?; return Ok(()) }
    helpers.submit(s, http.request("GET", "bad"))?
    mut out := buffer(8)
    helpers.advance(s, out)?
    saved := helpers.header(s) else ""
    s.next(out)?
    print(saved)
    print(helpers.status(s))
    print(helpers.ended(s))
    return Ok(())
}
fn main() -> i32 = match run(true) { Ok(_) => 1, Err(_) => 0 }
"#;

#[test]
fn streams_imported_generic_ownership_and_cache() {
    owned_fixture::run("streams_imported_generic_ownership_and_cache", |stage| {
        fs::write(stage.join("helpers.align"), MULTIPLEX).unwrap();
        let entry = stage.join("main.align");
        fs::write(&entry, EVENTS).unwrap();
        let check_ir = |programs: &[align_mir::Program]| {
            let ir = programs
                .iter()
                .map(|p| {
                    align_driver::emit_llvm_ir(
                        p,
                        BuildTarget::Baseline,
                        Profile::Release,
                        false,
                        &[],
                        false,
                    )
                    .unwrap()
                })
                .collect::<String>();
            for method in [
                "open", "submit", "status", "header", "ended", "next", "free",
            ] {
                let symbol = format!("@align_rt_http2_{method}(");
                assert!(
                    ir.lines()
                        .any(|line| line.contains("call ") && line.contains(&symbol)),
                    "{symbol}"
                );
            }
        };
        let mut sm = SourceMap::new();
        let checked = align_driver::check(&mut sm, entry.to_str().unwrap(), EVENTS);
        assert!(
            !checked.diags.has_errors(),
            "{}",
            align_driver::format_diagnostics(&sm, &checked.diags)
        );
        check_ir(&[align_mir::lower_program_checked(&checked.hir, false, Some(&sm)).unwrap()]);
        let cache = align_driver::CacheContext::at(stage.join("cache"));
        for warm in [false, true] {
            let mut sm = SourceMap::new();
            let mut built = align_driver::build_package(
                &mut sm,
                entry.to_str().unwrap(),
                EVENTS,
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
            check_ir(&units);
        }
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
    });
}

#[test]
fn multiplex_example_against_single_verified_connection() {
    owned_fixture::run(
        "multiplex_example_against_single_verified_connection",
        |stage| {
            let pem = |name: &str| -> &'static str {
                include_str!("../../align_runtime/tests/fixtures/scoped_https.pem.txt")
                    .split_once(&format!("[{name}]\n"))
                    .unwrap()
                    .1
                    .split("\n\n")
                    .next()
                    .unwrap()
                    .trim_end()
            };
            fs::write(stage.join("root.pem"), pem("root")).unwrap();
            fs::write(
                stage.join("chain.pem"),
                format!("{}\n{}\n", pem("server"), pem("intermediate")),
            )
            .unwrap();
            fs::write(stage.join("key.pem"), pem("server_key")).unwrap();
            fs::copy(
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../examples/http2_streams.align"
                ),
                stage.join("main.align"),
            )
            .unwrap();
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
            // No third-party HTTP libraries. The peer waits for both HEADERS,
            // then completes the second response first across multiple windows.
            let peer = r#"
import os, socket, ssl, subprocess
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.set_alpn_protocols(['h2'])
ctx.load_cert_chain('chain.pem', 'key.pem')

def frame(kind, flags, stream, body=b''):
    return len(body).to_bytes(3, 'big') + bytes([kind, flags]) + stream.to_bytes(4, 'big') + body

with socket.socket() as listener:
    listener.bind(('127.0.0.1', 0))
    listener.listen()
    listener.settimeout(10)
    url = 'https://127.0.0.1:%d/' % listener.getsockname()[1]
    args = ['./main', '--url', url + 'a', '--second', url + 'b']
    client = subprocess.Popen(args, stdout=subprocess.PIPE,
        env=dict(os.environ, SSL_CERT_FILE=os.path.abspath('root.pem')))
    try:
        raw, _ = listener.accept()
        with raw:
            raw.settimeout(5)
            with ctx.wrap_socket(raw, server_side=True) as sock:
                assert sock.selected_alpn_protocol() == 'h2'
                with sock.makefile('rb') as incoming:
                    assert incoming.read(24) == b'PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n'
                    for kind, stream in [(4,0), (1,1), (1,3)]:
                        header = incoming.read(9)
                        assert header[3] == kind and int.from_bytes(header[5:], 'big') == stream
                        length = int.from_bytes(header[:3], 'big')
                        assert len(incoming.read(length)) == length
                    sock.sendall(frame(4,0,0) + frame(1,4,3,b'\x8d') + frame(1,4,1,b'\x88'))
                    sock.sendall(frame(0,0,1,b'a'*13000) + frame(0,0,3,b'b'*14000))
                    sock.sendall(frame(0,1,3,b'c'*10000) + frame(0,1,1,b'd'*12000))
                    out, _ = client.communicate(timeout=10)
                    assert client.returncode == 0 and out == b'3\n404\n1\n200\n25000\n24000\n', out
    finally:
        if client.poll() is None:
            client.kill()
        client.wait()
"#;
            let output = Command::new("python3")
                .args(["-c", peer])
                .current_dir(stage)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        },
    );
}
