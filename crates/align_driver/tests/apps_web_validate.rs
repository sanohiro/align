//! pkg.web W4 — startup route-table validation: a malformed table is a PROGRAMMER error, printed
//! to stderr and aborted (`process.abort`, exit 1) BEFORE the port is bound — the design's error
//! policy ("tree-build abort is a startup abort, not Err"). Per-route: a known uppercase method
//! (or "" = any), a leading-`/` pattern, named `:`/`*` segments, `*` only in the tail, no
//! parameter name twice. Per-pair: no duplicate path claim the later row can never win — same
//! method twice (also the source of a duplicated 405 `Allow` join), or anything after an
//! any-method route on that claim. Names in the message pin WHICH route is wrong.
//!
//! The rejects run the real framework source (`include_str!`) and assert the process EXITS with
//! the diagnosis — no socket is ever bound; the accept case proves a specific-then-any table (the
//! legal shadowing direction) still serves.

mod common;
use common::*;

use std::io::Read;
use std::time::{Duration, Instant};

const ROUTER: &str = include_str!("../../../apps/web/pkg/web/internal/router.align");
const TYPES: &str = include_str!("../../../apps/web/pkg/web/types.align");
const WEB_ROOT: &str = include_str!("../../../apps/web/pkg/web.align");
const QUERY: &str = include_str!("../../../apps/web/pkg/web/internal/query.align");

struct ChildOwner {
    child: Option<std::process::Child>,
    deadline: Instant,
}

impl ChildOwner {
    fn new(child: std::process::Child, timeout: Duration) -> Self {
        Self { child: Some(child), deadline: Instant::now() + timeout }
    }

    fn child(&mut self) -> &mut std::process::Child {
        self.child.as_mut().expect("child owner holds its process")
    }
}

impl Drop for ChildOwner {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let _ = child.kill();
            loop {
                match child.wait() {
                    Ok(_) => break,
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
            let _ = sender.send(());
        });
        let _ = receiver.recv_timeout(remaining);
    }
}

/// A `main` serving the table its `--case` selects, on a port that is never reached. The tables
/// share one executable, since only startup differs between them.
fn app(tables: &[(&str, &str, &str)]) -> String {
    let mut cases = String::new();
    for (index, (_, routes_src, _)) in tables.iter().enumerate() {
        cases += &format!(
            "  if which == {index} {{\n    routes := [\n{routes_src}\n    ]\n    \
             return pkg.web.serve(\"127.0.0.1\", 0, routes, 1)\n  }}\n"
        );
    }
    format!(
        "module main\n\
import std.cli\n\
import pkg.web\n\
import pkg.web.types\n\
\n\
fn h(c: pkg.web.types.Ctx) -> Result<response_builder, Error> {{\n\
  return pkg.web.text(\"ok\")\n\
}}\n\
\n\
fn upgrade_prepare(c: pkg.web.types.Ctx, values: slice<str>) -> pkg.web.types.UpgradeDecision =\n\
  pkg.web.types.UpgradeDecision.Failed(Error.Invalid)\n\
\n\
fn upgrade_pump(c: pkg.web.types.Ctx, connection: http_upgrade, selected: string) -> Result<(), Error> {{\n\
  mut transport := connection\n\
  return transport.shutdown()\n\
}}\n\
\n\
pub fn main(args: array<str>) -> Result<(), Error> {{\n\
  cmd := cli.command(\"tables\")\n\
  cmd.flag_i64(\"case\", -1)\n\
  parsed := cmd.parse(args)?\n\
  which := parsed.get_i64(\"case\")\n\
{cases}\
  return Ok(())\n\
}}\n"
    )
}

/// Spawn the server for one table and wait (bounded) for it to exit; return (status, stderr).
fn run_expect_exit(exe: &std::path::Path, case: usize) -> (std::process::ExitStatus, String) {
    let child = std::process::Command::new(exe)
        .args(["--case", &case.to_string()])
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn server");
    let mut child = ChildOwner::new(child, Duration::from_secs(10));
    let deadline = child.deadline;
    let status = loop {
        match child.child().try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Ok(None) => panic!("server should have aborted at startup but is still running"),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => panic!("poll startup abort: {error}"),
        }
    };
    let mut err = String::new();
    child
        .child()
        .stderr
        .take()
        .expect("stderr piped")
        .read_to_string(&mut err)
        .expect("read stderr");
    (status, err)
}

#[test]
fn malformed_tables_abort_at_startup_with_a_diagnosis() {
    if !backend_available() {
        return;
    }
    let tables = [
        // A lowercase method would compare byte-exactly against "GET" and never match — the exact
        // recorded gap (`web.route("get", ...)` silently dead).
        (
            "web-val-method",
            "    pkg.web.route(\"get\", \"/x\", h),",
            "unknown method",
        ),
        // A pattern without the leading slash never matches a request path.
        ("web-val-slash", "    pkg.web.get(\"x\", h),", "must start with \"/\""),
        // Group prefixes are stored separately from patterns, but must still form a literal path.
        (
            "web-val-prefix-shape",
            "    pkg.web.types.Route { method: \"GET\", prefix: \"api\", pattern: \"/x\", middleware: None, stream_type: \"\", handler: pkg.web.types.Handler.Respond(h), upgrade_values: [] },",
            "group prefix",
        ),
        (
            "web-val-prefix-dynamic",
            "    pkg.web.types.Route { method: \"GET\", prefix: \"/:tenant\", pattern: \"/x\", middleware: None, stream_type: \"\", handler: pkg.web.types.Handler.Respond(h), upgrade_values: [] },",
            "only literal segments",
        ),
        // A nameless parameter segment cannot be read back by `web.param`.
        ("web-val-name", "    pkg.web.get(\"/a/:\", h),", "needs a name"),
        // The walker treats a wildcard as tail-absorbing; an interior one is a contradiction.
        (
            "web-val-tail",
            "    pkg.web.get(\"/a/*rest/b\", h),",
            "must be the last segment",
        ),
        // The same name twice makes `param(c, \"x\")` ambiguous.
        (
            "web-val-dupname",
            "    pkg.web.get(\"/a/:x/:x\", h),",
            "the same parameter name twice",
        ),
        // Same method + same claim: the later row can never win (first-registered wins) — and it is
        // exactly what duplicated the 405 `Allow` join ("GET, GET").
        (
            "web-val-dup",
            "    pkg.web.get(\"/x\", h),\n    pkg.web.get(\"/x\", h),",
            "duplicate route",
        ),
        // Parameter NAMES don't change what a pattern claims: `/a/:y` after `/a/:x` is dead weight.
        (
            "web-val-claim",
            "    pkg.web.get(\"/a/:x\", h),\n    pkg.web.get(\"/a/:y\", h),",
            "duplicate route",
        ),
        // An any-method route answers everything on its claim first; a later specific row is dead.
        (
            "web-val-shadow",
            "    pkg.web.any(\"/x\", h),\n    pkg.web.get(\"/x\", h),",
            "unreachable route",
        ),
        // Upgrade's stored protocol result follows common row validation but precedes segment and
        // pair validation. Each multi-invalid twin changes diagnosis if the phase moves.
        (
            "web-val-upgrade-common-order",
            "    pkg.web.upgrade(\"get\", \"/x\", [], false, upgrade_prepare, upgrade_pump),",
            "unknown method",
        ),
        (
            "web-val-upgrade-segment-order",
            "    pkg.web.upgrade(\"GET\", \"/:\", [], false, upgrade_prepare, upgrade_pump),",
            "has invalid upgrade values",
        ),
        (
            "web-val-upgrade-pair-order",
            "    pkg.web.upgrade(\"GET\", \"/x\", [], true, upgrade_prepare, upgrade_pump),\n    pkg.web.upgrade(\"GET\", \"/x\", [], false, upgrade_prepare, upgrade_pump),",
            "has invalid upgrade values",
        ),
    ];
    let main_src = app(&tables);
    let built = build_exe_multi(
        "web-val-tables",
        &[
            ("pkg/web/internal/router.align", ROUTER),
            ("pkg/web/internal/query.align", QUERY),
            ("pkg/web/types.align", TYPES),
            ("pkg/web.align", WEB_ROOT),
            ("main.align", &main_src),
        ],
        "main.align",
    );
    for (case, (name, _, needle)) in tables.iter().enumerate() {
        let (status, err) = run_expect_exit(built.exe.as_ref(), case);
        assert!(!status.success(), "{name}: a malformed table must abort, got {status:?}");
        assert!(
            err.contains("pkg.web: route") && err.contains(needle),
            "{name}: the diagnosis must name the problem ({needle:?}), got stderr {err:?}"
        );
    }
}

/// The legal shadowing direction still serves: a specific route first, `any` as the fallback on
/// the same pattern — the fallback catches the OTHER methods, so both rows are reachable.
#[test]
fn specific_then_any_on_one_pattern_is_legal_and_serves() {
    if !backend_available() {
        return;
    }
    use std::io::Write;
    let main_src = "module main\n\
import std.cli\n\
import pkg.web\n\
import pkg.web.types\n\
\n\
fn getter(c: pkg.web.types.Ctx) -> Result<response_builder, Error> {\n\
  return pkg.web.text(\"get\")\n\
}\n\
\n\
fn fallback(c: pkg.web.types.Ctx) -> Result<response_builder, Error> {\n\
  return pkg.web.text(\"any\")\n\
}\n\
\n\
pub fn main(args: array<str>) -> Result<(), Error> {\n\
  cmd := cli.command(\"srv\")\n\
  cmd.flag_i64(\"port\", 0)\n\
  p := cmd.parse(args)?\n\
  routes := [\n\
    pkg.web.get(\"/x\", getter),\n\
    pkg.web.any(\"/x\", fallback),\n\
  ]\n\
  return pkg.web.serve(\"127.0.0.1\", p.get_i64(\"port\"), routes, 1)\n\
}\n";
    let built = build_exe_multi(
        "web-val-ok",
        &[
            ("pkg/web/internal/router.align", ROUTER),
            ("pkg/web/internal/query.align", QUERY),
            ("pkg/web/types.align", TYPES),
            ("pkg/web.align", WEB_ROOT),
            ("main.align", main_src),
        ],
        "main.align",
    );
    let probe = std::net::TcpListener::bind("127.0.0.1:0").expect("bind probe");
    let port = probe.local_addr().unwrap().port();
    drop(probe);
    let child = std::process::Command::new(&built.exe)
        .args(["--port", &port.to_string()])
        .spawn()
        .expect("spawn server");
    let child = ChildOwner::new(child, Duration::from_secs(30));
    let deadline = child.deadline;
    let resp = loop {
        match std::net::TcpStream::connect(("127.0.0.1", port)) {
            Ok(mut sock) => {
                // One request per connection: keep-alive would park the socket and block the read.
                let remaining = deadline
                    .checked_duration_since(Instant::now())
                    .expect("route-validation deadline exhausted before request");
                sock.set_read_timeout(Some(remaining)).expect("bound validation read");
                sock.set_write_timeout(Some(remaining)).expect("bound validation write");
                sock.write_all(&one_shot(b"DELETE /x HTTP/1.1\r\nHost: h\r\n\r\n")).expect("write");
                let mut out = Vec::new();
                let _ = sock.read_to_end(&mut out);
                break String::from_utf8_lossy(&out).into_owned();
            }
            Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            Err(e) => panic!("server never came up: {e}"),
        }
    };
    // DELETE bypasses the GET row and lands on the any fallback — both rows are live.
    assert!(resp.starts_with("HTTP/1.1 200 OK\r\n"), "fallback served: {resp:?}");
    assert!(resp.ends_with("\r\n\r\nany"), "the any row answered: {resp:?}");
}

/// A stream route must carry a content type: `serve` builds the stream head from `stream_type`
/// (an empty one would emit a blank `Content-Type:`), and `stream_type == ""` is the invariant
/// the HEAD→GET fallback reads as "a Respond row" — so an empty-typed stream row is a startup
/// abort, keeping the invariant total.
#[test]
fn a_stream_route_with_an_empty_content_type_aborts() {
    if !backend_available() {
        return;
    }
    let main_src = "module main\n\
import pkg.web\n\
import pkg.web.types\n\
\n\
fn pump(c: pkg.web.types.Ctx, s: http_stream) -> Result<(), Error> {\n\
  s.finish()\n\
}\n\
\n\
pub fn main() -> Result<(), Error> {\n\
  routes := [\n\
    pkg.web.stream(\"POST\", \"/x\", \"\", pump),\n\
  ]\n\
  return pkg.web.serve(\"127.0.0.1\", 0, routes, 1)\n\
}\n";
    let built = build_exe_multi(
        "web-val-streamct",
        &[
            ("pkg/web/internal/router.align", ROUTER),
            ("pkg/web/internal/query.align", QUERY),
            ("pkg/web/types.align", TYPES),
            ("pkg/web.align", WEB_ROOT),
            ("main.align", main_src),
        ],
        "main.align",
    );
    let child = std::process::Command::new(&built.exe)
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn server");
    let mut child = ChildOwner::new(child, Duration::from_secs(10));
    let deadline = child.deadline;
    let status = loop {
        match child.child().try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Ok(None) => panic!("an empty-typed stream route must abort at startup"),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => panic!("poll empty-typed stream abort: {error}"),
        }
    };
    let mut err = String::new();
    child
        .child()
        .stderr
        .take()
        .expect("stderr piped")
        .read_to_string(&mut err)
        .expect("read stderr");
    assert!(!status.success(), "must abort, got {status:?}");
    assert!(err.contains("stream route with an empty content type"), "diagnosis: {err:?}");
}
