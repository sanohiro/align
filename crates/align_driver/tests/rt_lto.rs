//! M14 Slice 2 — runtime-bitcode LTO for the fast-path string primitives (`--rt-lto`).
//!
//! `docs/impl/07-roadmap.md` "M14 Slice 2 design SETTLED". The seven settled gates:
//!   1. positive IR-shape — `x == "literal"`: `call @align_rt_str_eq` ABSENT under `--rt-lto`,
//!      PRESENT without (mutation-checked both directions by hand — see the commit message).
//!   2. negative — an `Ord(str)` (`str_cmp`) kernel under `--rt-lto` still calls `align_rt_str_cmp`
//!      AND its declare keeps the curated `readonly captures(none)` / `memory(argmem: read)` attrs.
//!   3. artifact symbol-set pin — the baked `.bc` defines exactly the guarded four `align_rt_*`
//!      symbols; its undefined set is a small allowlist (no Rust-std `_ZN` leakage). [llvm-nm gated]
//!   4. attr-xor — over all `align_rt_*` fns, `(has body) != (carries its rt_contract attrs)`.
//!   5. `--export` + `--rt-lto` — the exported symbol stays an external define; no `align_rt_*` is
//!      externally defined in the module (they are all `internal` after the merge).
//!   6. OFF-path byte-identity — the flag-off path is unchanged (the whole existing suite stays
//!      green with this code merged; plus the direct `off == pre-change shape` checks in 1/2).
//!   7. end-to-end bench + bounds — driven by `bench/rt_lto/` through the real `alignc build`, not
//!      this suite (it needs `cc` + a link + timing).
//!
//! Two later gates close #1069, where the merge composed with only one `--target-cpu`:
//!   8. every guarded row inlines at every `--target-cpu` in [`cpu_matrix`], counted through
//!      [`call_sites`] so an internalized `tail call fastcc` site cannot pass as an inline.
//!   9. no definition in the merged module carries a producing-compiler string attribute, at every
//!      `--target-cpu` and in both lenses — the property that makes gate 8 target-independent.
//!
//! The IR gates go through the driver's `emit_llvm_ir` wrapper with `rt_lto = true`, which links the
//! baked bitcode into the module: `--stage raw` (`optimized = false`) is the pre-opt merged lens
//! (bodies present, attrs shed) and `--stage optimized` is the after-`O2` lens (calls inlined away).

mod common;
use common::*;

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

/// One exclusively acquired directory for artifact-inspection subprocesses. Every artifact and
/// redirected output remains below it, and cleanup stays armed across assertion panics.
struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(tag: &str) -> Self {
        loop {
            let path = std::env::temp_dir().join(format!(
                "align-rtlto-{}-{tag}-{}",
                std::process::id(),
                thin_nonce()
            ));
            match std::fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => panic!("acquire private temporary directory: {error}"),
            }
        }
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        loop {
            match std::fs::remove_dir_all(&self.0) {
                Ok(()) => break,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::NotFound => break,
                Err(_) => break,
            }
        }
    }
}

struct ChildOwner {
    child: Option<std::process::Child>,
    deadline: Instant,
}

impl ChildOwner {
    fn child(&mut self) -> &mut std::process::Child {
        self.child.as_mut().expect("child owner holds its process")
    }

    fn disarm(&mut self) {
        self.child.take();
    }
}

impl Drop for ChildOwner {
    fn drop(&mut self) {
        let Some(child) = self.child.as_mut() else {
            return;
        };
        let _ = child.kill();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < self.deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Ok(None) => {
                    eprintln!("LLVM inspection tool could not be reaped before its deadline");
                    break;
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    }
}

/// Run an artifact-inspection tool with one deadline covering execution, kill, and reap. Redirecting
/// to owned files avoids pipe backpressure while the parent polls the child.
fn bounded_tool_output(mut command: Command, scratch: &ScratchDir, tag: &str) -> Output {
    let stdout_path = scratch.path().join(format!("{tag}.stdout"));
    let stderr_path = scratch.path().join(format!("{tag}.stderr"));
    let stdout = std::fs::File::create(&stdout_path).expect("create tool stdout");
    let stderr = std::fs::File::create(&stderr_path).expect("create tool stderr");
    command.stdout(Stdio::from(stdout)).stderr(Stdio::from(stderr));
    let deadline = Instant::now() + Duration::from_secs(30);
    let execution_deadline = deadline - Duration::from_secs(5);
    let child = command.spawn().expect("spawn LLVM inspection tool");
    let mut owner = ChildOwner { child: Some(child), deadline };
    let status: ExitStatus = loop {
        match owner.child().try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < execution_deadline => {
                std::thread::sleep(Duration::from_millis(10))
            }
            Ok(None) => panic!("LLVM inspection tool exceeded its 30-second deadline"),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => panic!("poll LLVM inspection tool: {error}"),
        }
    };
    owner.disarm();
    Output {
        status,
        stdout: std::fs::read(stdout_path).expect("read tool stdout"),
        stderr: std::fs::read(stderr_path).expect("read tool stderr"),
    }
}

/// Compile `src` to LLVM IR through the driver for `target`, exporting `exports`. `optimized` = the
/// `-O2` lens (calls inlined) vs raw (pre-opt merged shape); `rt_lto` links the fast-path string
/// bitcode.
fn ir_at(target: BuildTarget, name: &str, src: &str, exports: &[&str], optimized: bool, rt_lto: bool) -> String {
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, name, src);
    assert!(
        !checked.diags.has_errors(),
        "kernel `{name}` failed to compile:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let mir = lower_to_mir(&checked.hir);
    let exports: Vec<String> = exports.iter().map(|s| s.to_string()).collect();
    emit_llvm_ir(&mir, target, align_driver::Profile::Release, optimized, &exports, rt_lto).expect("emit llvm ir")
}

/// [`ir_at`] at the settled default target (`--target-cpu baseline`).
fn ir(name: &str, src: &str, exports: &[&str], optimized: bool, rt_lto: bool) -> String {
    ir_at(BuildTarget::Baseline, name, src, exports, optimized, rt_lto)
}

/// The idiomatic constant-length equality filter — the probe's `str_eq` 2.1× kernel.
const EQ_KERNEL: &str = "\
fn is_hello(x: str) -> bool = x == \"hello\"
pub fn eq_count(s: slice<str>) -> i64 = s.where(is_hello).count()
";

/// An `Ord(str)` filter — lowers to `align_rt_str_cmp`, the primitive deliberately EXCLUDED from the
/// guarded set (the probe measured it regressing under post-link reoptimization).
const CMP_KERNEL: &str = "\
fn is_lt(x: str) -> bool = x < \"mmmmmmmm\"
pub fn lt_count(s: slice<str>) -> i64 = s.where(is_lt).count()
";

/// The rt-lto IR gates all need the LLVM backend (they run codegen). x86-64 host keeps the baked
/// bitcode's triple/datalayout matching the `Baseline` target (the artifact is built for the host).
fn backend() -> bool {
    backend_available()
}

/// The guarded four, by runtime symbol — `runtime_abi.rs`'s `is_rt_lto_guarded` set.
const GUARDED_SYMBOLS: [&str; 4] = [
    "align_rt_str_eq",
    "align_rt_str_starts_with",
    "align_rt_str_ends_with",
    "align_rt_str_eq_ignore_case",
];

/// One kernel that reaches all four guarded rows from ordinary source: `==`, `.starts_with`,
/// `.ends_with`, `.eq_ignore_ascii_case` — each in a `where` loop, the shape `--rt-lto` exists for.
const GUARDED_KERNEL: &str = "\
fn is_hello(x: str) -> bool = x == \"hello\"
fn has_pre(x: str) -> bool = x.starts_with(\"pre\")
fn has_suf(x: str) -> bool = x.ends_with(\"suf\")
fn same(x: str) -> bool = x.eq_ignore_ascii_case(\"hello\")
pub fn counts(s: slice<str>) -> i64 =
  s.where(is_hello).count() + s.where(has_pre).count() + s.where(has_suf).count() + s.where(same).count()
";

/// Every `--target-cpu` this suite exercises on the host architecture.
///
/// The merge must compose with EVERY supported target, not only the one whose `rustc` default
/// happens to be a subset of Align's (#1069). `Baseline` is the settled default and the case the
/// defect broke: it resolves to `generic` on arm64, which AArch64's `areInlineCompatible` refuses
/// to inline an `apple-m1`-baked callee into, so every guarded call survived at BOTH settled
/// defaults at once. `Native` is the configuration that masked it. On arm64 a third, explicit CPU
/// that is neither the host nor the baseline is added, so a fix that merely re-baked the artifact
/// for the host would still fail here; it is executed on the arm64 hosts this suite runs on.
fn cpu_matrix() -> Vec<BuildTarget> {
    let mut targets = vec![BuildTarget::Baseline, BuildTarget::Native];
    if std::env::consts::ARCH == "aarch64" {
        targets.push(BuildTarget::Cpu("cortex-a72".to_string()));
    }
    targets
}

/// Call sites of `@symbol` in `ir`, independent of calling convention and tail markers.
///
/// Matching the literal `call i32 @align_rt_str_eq` is NOT enough and is exactly how #1069 hid:
/// once the merged body is `internal`, LLVM rewrites its call sites to `tail call fastcc i32 @…`,
/// so the substring assertion passed on arm64 while all 1275 calls were still there.
fn call_sites(ir: &str, symbol: &str) -> usize {
    let needle = format!("@{symbol}(");
    ir.lines()
        .filter(|line| {
            let line = line.trim_start();
            !line.starts_with("define") && !line.starts_with("declare") && line.contains(&needle)
        })
        .count()
}

/// The body of every `attributes #N = { … }` group that a `define` line in `ir` references, i.e.
/// the function attributes of every definition in the module (merged runtime bodies included).
///
/// LLVM's AsmWriter prints return and parameter attributes inline on the `define` line instead,
/// where a quoted mangled symbol name is indistinguishable from a string attribute in text. Those
/// two locations are owned through the LLVM API by `align_codegen_llvm`'s
/// `runtime_abi_rt_lto_merge_sheds_producer_string_attributes_everywhere`; this lens covers the
/// function attributes, which is where the producing compiler's target strings actually live.
fn definition_attribute_groups(ir: &str) -> Vec<(String, String)> {
    let ids: Vec<String> = ir
        .lines()
        .filter(|line| line.starts_with("define"))
        .filter_map(|line| line.rfind('{').map(|open| &line[..open]))
        .flat_map(|head| head.split_whitespace())
        .filter(|token| token.starts_with('#') && token[1..].chars().all(|c| c.is_ascii_digit()))
        .map(|token| token.to_string())
        .collect();
    ids.into_iter()
        .filter_map(|id| {
            let prefix = format!("attributes {id} = ");
            let line = ir.lines().find(|line| line.starts_with(&prefix))?;
            Some((id, line.to_string()))
        })
        .collect()
}

// -- Gate 1: positive IR-shape (both directions) ------------------------------------------------

#[test]
fn gate1_str_eq_call_absent_with_rt_lto_present_without() {
    if !backend() {
        return;
    }
    // OFF: the opaque runtime call is present (today's behavior).
    let off = ir("eq_off", EQ_KERNEL, &["eq_count"], /*opt*/ true, /*rt_lto*/ false);
    assert!(
        call_sites(&off, "align_rt_str_eq") > 0,
        "flag-off optimized IR should still call align_rt_str_eq:\n{off}"
    );
    // ON: the body is merged + inlined, so no call to the runtime symbol survives. Counted through
    // `call_sites`, not a `call i32 @…` substring: the internalized callee's sites are `tail call
    // fastcc i32 @…`, which the substring form silently missed on arm64 (#1069).
    let on = ir("eq_on", EQ_KERNEL, &["eq_count"], /*opt*/ true, /*rt_lto*/ true);
    assert_eq!(
        call_sites(&on, "align_rt_str_eq"),
        0,
        "under --rt-lto align_rt_str_eq must inline (no call left):\n{on}"
    );
    // The inlined constant-length fast path: `icmp` against the literal length, `bcmp` on a hit.
    assert!(
        on.contains("@bcmp") || on.contains("@memcmp"),
        "under --rt-lto the inlined body should lower the compare to bcmp/memcmp:\n{on}"
    );
}

// -- Gate 2: str_cmp negative -------------------------------------------------------------------

#[test]
fn gate2_str_cmp_stays_opaque_with_curated_attrs() {
    if !backend() {
        return;
    }
    let on = ir("cmp_on", CMP_KERNEL, &["lt_count"], /*opt*/ true, /*rt_lto*/ true);
    assert!(
        on.contains("call i32 @align_rt_str_cmp"),
        "str_cmp is excluded from the guarded set: its call must survive --rt-lto:\n{on}"
    );
    // The excluded declare must keep its hand-curated contract — a blanket merge would drop it.
    let decl = on
        .lines()
        .find(|l| l.starts_with("declare") && l.contains("@align_rt_str_cmp"))
        .unwrap_or_else(|| panic!("no declare for align_rt_str_cmp:\n{on}"));
    assert!(
        decl.contains("readonly captures(none)"),
        "str_cmp declare must keep its curated `readonly captures(none)` params: {decl}"
    );
}

// -- Gate 3: artifact symbol-set pin (llvm-nm gated) --------------------------------------------

#[test]
fn gate3_baked_bitcode_symbol_set() {
    let Some(nm) = align_driver::llvm_tool("llvm-nm") else {
        return; // no version-matched llvm-nm — skip the artifact inspection
    };
    let scratch = ScratchDir::new("nm");
    let bc = scratch.path().join("str_prims.bc");
    std::fs::write(&bc, align_driver::rt_lto_bitcode()).expect("write bc");

    let mut defined_command = Command::new(&nm);
    defined_command.args(["--defined-only"]).arg(&bc);
    let defined_output = bounded_tool_output(defined_command, &scratch, "defined");
    assert!(
        defined_output.status.success(),
        "llvm-nm --defined-only failed: {}",
        String::from_utf8_lossy(&defined_output.stderr)
    );
    let defined = String::from_utf8(defined_output.stdout).expect("utf8");
    let mut undefined_command = Command::new(&nm);
    undefined_command.args(["--undefined-only"]).arg(&bc);
    let undefined_output = bounded_tool_output(undefined_command, &scratch, "undefined");
    assert!(
        undefined_output.status.success(),
        "llvm-nm --undefined-only failed: {}",
        String::from_utf8_lossy(&undefined_output.stderr)
    );
    let undefined = String::from_utf8(undefined_output.stdout).expect("utf8");

    // Defined `align_rt_*` symbols == exactly the guarded four.
    //
    // The leading underscore is stripped here for the same reason it is stripped in the
    // undefined-symbol check below: Mach-O/COFF C-mangling prepends one, so these list as
    // `_align_rt_str_eq`. Without the strip this filter matched nothing on macOS and the gate read
    // as "the baked bitcode defines no runtime symbols at all" — while the artifact was in fact
    // exactly right (`llvm-nm` shows the guarded four and nothing else).
    let mut defined_rt: Vec<String> = defined
        .lines()
        .filter_map(|l| l.split_whitespace().last())
        .map(|s| s.strip_prefix('_').unwrap_or(s))
        .filter(|s| s.starts_with("align_rt_"))
        .map(|s| s.to_string())
        .collect();
    defined_rt.sort();
    let mut want = [
        "align_rt_str_ends_with",
        "align_rt_str_eq",
        "align_rt_str_eq_ignore_case",
        "align_rt_str_starts_with",
    ];
    want.sort();
    assert_eq!(defined_rt, want, "baked .bc must define exactly the guarded four");

    // Undefined symbols ⊆ a small allowlist — no Rust-std `_ZN` leakage, no undefined `align_rt_*`.
    // Mach-O/COFF C-mangling prepends a leading `_` to every symbol, so `_ZN...` becomes `__ZN...`,
    // `align_rt_...` becomes `_align_rt_...`, and an allowlisted name like `bcmp` becomes `_bcmp` —
    // strip one leading underscore before matching (falling back to the raw name when there is none)
    // so the checks stay platform-independent.
    let allow = ["bcmp", "memcmp", "memcpy", "memmove", "memset"];
    for l in undefined.lines() {
        let Some(sym) = l.split_whitespace().last() else {
            continue;
        };
        let unprefixed = sym.strip_prefix('_').unwrap_or(sym);
        assert!(
            !sym.starts_with("_ZN") && !sym.starts_with("__ZN"),
            "Rust-std symbol leaked into the .bc (not self-contained): {sym}"
        );
        assert!(
            !unprefixed.starts_with("align_rt_"),
            "an align_rt_* symbol is undefined in the .bc (missing a callee): {sym}"
        );
        assert!(
            allow.contains(&unprefixed),
            "unexpected undefined symbol {sym} — extend the allowlist only after auditing it"
        );
    }
}

fn validate_guarded_artifact_ir(ir: &str) -> Result<(), String> {
    let defined: std::collections::BTreeSet<_> = ir
        .lines()
        .filter(|line| line.starts_with("define "))
        .filter_map(|line| line.split_once('@')?.1.split_once('(').map(|(name, _)| name))
        .collect();
    let allowed_external = ["bcmp", "memcmp", "memcpy", "memmove", "memset"];
    for line in ir.lines().filter(|line| line.starts_with("declare ")) {
        let Some(name) = line.split_once('@').and_then(|(_, rest)| rest.split_once('(')).map(|x| x.0)
        else {
            continue;
        };
        if !name.starts_with("llvm.") && !allowed_external.contains(&name) && !defined.contains(name)
        {
            return Err(format!("guarded artifact has an open call graph through {name}"));
        }
    }

    for symbol in GUARDED_SYMBOLS {
        let needle = format!("@{symbol}(");
        let mut body = ir
            .lines()
            .skip_while(|line| !(line.starts_with("define ") && line.contains(&needle)))
            .skip(1);
        let mut instructions = 0usize;
        let mut found_end = false;
        for line in body.by_ref() {
            let line = line.trim();
            if line == "}" {
                found_end = true;
                break;
            }
            if !line.is_empty() && !line.starts_with(';') && !line.ends_with(':') {
                instructions += 1;
            }
        }
        if !found_end {
            return Err(format!("guarded artifact is missing a body for {symbol}"));
        }
        if instructions > 200 {
            return Err(format!(
                "guarded artifact body {symbol} has {instructions} LLVM instructions (limit 200)"
            ));
        }
    }
    Ok(())
}

#[test]
fn rt_lto_guarded_bodies_meet_the_artifact_budget() {
    let Some(dis) = align_driver::llvm_tool("llvm-dis") else {
        return;
    };
    let scratch = ScratchDir::new("budget");
    let bc = scratch.path().join("str_prims.bc");
    std::fs::write(&bc, align_driver::rt_lto_bitcode()).expect("write bc");
    let mut command = Command::new(dis);
    command.arg(&bc).args(["-o", "-"]);
    let output = bounded_tool_output(command, &scratch, "disassembly");
    assert!(output.status.success(), "llvm-dis failed: {}", String::from_utf8_lossy(&output.stderr));
    let artifact = String::from_utf8(output.stdout).expect("LLVM IR is UTF-8");
    validate_guarded_artifact_ir(&artifact).unwrap();

    let open_graph = format!("declare ptr @__rust_alloc(i64, i64)\n{artifact}");
    assert!(validate_guarded_artifact_ir(&open_graph).unwrap_err().contains("__rust_alloc"));

    let first_guarded = format!("@{}(", GUARDED_SYMBOLS[0]);
    let definition = artifact
        .lines()
        .find(|line| line.starts_with("define ") && line.contains(&first_guarded))
        .unwrap_or_else(|| panic!("guarded artifact is missing {}", GUARDED_SYMBOLS[0]));
    let oversized = artifact.replacen(
        definition,
        &format!("{definition}\n{}", "  %budget = freeze i1 false\n".repeat(201)),
        1,
    );
    assert!(validate_guarded_artifact_ir(&oversized).unwrap_err().contains("limit 200"));

    // P4 is checked after the production string-attribute shedder, the same stage consumed by
    // users. Keep one real merged-artifact observation beside the P3/P5 checks.
    let merged = ir("artifact_budget", GUARDED_KERNEL, &["counts"], false, true);
    for (_, group) in definition_attribute_groups(&merged) {
        assert!(!group.contains('"'), "merged guarded body kept a producer string attribute: {group}");
    }
}

// -- Gate 4: attribute xor over all align_rt_* fns ----------------------------------------------

/// A kernel that references both a guarded primitive (`str_eq`) and the excluded `str_cmp`, so the
/// pre-opt merged module holds both a set of guarded bodies and the `str_cmp` declare.
const MIXED_KERNEL: &str = "\
fn is_hello(x: str) -> bool = x == \"hello\"
fn is_lt(x: str) -> bool = x < \"mmmmmmmm\"
pub fn mixed(s: slice<str>) -> i64 = s.where(is_hello).count() + s.where(is_lt).count()
";

#[test]
fn gate4_attr_xor_body_vs_curated_attrs() {
    if !backend() {
        return;
    }
    // Pre-opt merged lens: bodies present, no inlining/DCE yet.
    let raw = ir("mixed_raw", MIXED_KERNEL, &["mixed"], /*opt*/ false, /*rt_lto*/ true);

    let mut saw_body = 0usize;
    let mut saw_decl_cmp = false;
    for line in raw.lines() {
        let is_def = line.starts_with("define") && line.contains("@align_rt_");
        let is_decl = line.starts_with("declare") && line.contains("@align_rt_");
        if is_def {
            // A body-carrying runtime fn must NOT carry any rt_contract-curated attr.
            assert!(
                !line.contains("readonly captures(none)"),
                "a merged align_rt_* body still carries curated param attrs (xor violated): {line}"
            );
            assert!(
                !line.contains("memory(argmem"),
                "a merged align_rt_* body still carries the curated memory attr (xor violated): {line}"
            );
            saw_body += 1;
        }
        if is_decl && line.contains("@align_rt_str_cmp") {
            // The excluded declare keeps its curated contract (the other half of the xor).
            assert!(
                line.contains("readonly captures(none)"),
                "the str_cmp declare lost its curated attrs (xor violated): {line}"
            );
            saw_decl_cmp = true;
        }
    }
    assert!(saw_body >= 4, "expected the four guarded bodies merged in, saw {saw_body}");
    assert!(saw_decl_cmp, "expected an attributed align_rt_str_cmp declare to remain");
}

// -- Gate 5: --export interaction ---------------------------------------------------------------

#[test]
fn gate5_export_root_external_runtime_internal() {
    if !backend() {
        return;
    }
    let on = ir("eq_exp", EQ_KERNEL, &["eq_count"], /*opt*/ true, /*rt_lto*/ true);
    // The requested export root stays an external definition.
    assert!(
        on.lines()
            .any(|l| l.starts_with("define") && l.contains("@eq_count(") && !l.contains("internal")),
        "export root eq_count must be an external define under --rt-lto:\n{on}"
    );
    // No runtime symbol is externally defined (all merged bodies are `internal`), so there is no
    // duplicate-external vs the `.a` at final link.
    assert!(
        !on.lines().any(|l| l.starts_with("define")
            && l.contains("@align_rt_")
            && !l.contains("internal")),
        "no align_rt_* may be externally defined in the merged module:\n{on}"
    );
}

// -- Gate 6: OFF-path byte-identity -------------------------------------------------------------

#[test]
fn gate6_off_path_unchanged_by_flag() {
    if !backend() {
        return;
    }
    // With the flag off, the module must be exactly what codegen produced before this slice — no
    // merged bodies, the opaque declare intact. (The whole existing suite passing is the broader
    // guarantee; this pins the local shape.)
    let off_raw = ir("eq_off_raw", EQ_KERNEL, &["eq_count"], /*opt*/ false, /*rt_lto*/ false);
    assert!(
        off_raw.lines().any(|l| l.starts_with("declare") && l.contains("@align_rt_str_eq")),
        "flag-off raw IR must keep align_rt_str_eq an opaque declare:\n{off_raw}"
    );
    assert!(
        !off_raw.contains("define") || !off_raw.contains("define internal noundef range(i32 0, 2) i32 @align_rt_str_eq"),
        "flag-off raw IR must NOT contain a merged align_rt_str_eq body:\n{off_raw}"
    );
}

// -- Gate 7: unparseable bitcode falls back and re-annotates the guarded declares ----------------

#[test]
fn gate7_unparseable_bitcode_falls_back_and_reannotates() {
    if !backend() {
        return;
    }
    // Goes straight through `align_codegen_llvm::emit_llvm_ir` (not the driver's bool-flag wrapper,
    // which can only pass the real baked bitcode) so an unparseable `Some(bytes)` can reach the
    // probe-then-annotate seam directly.
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "eq_fallback", EQ_KERNEL);
    assert!(
        !checked.diags.has_errors(),
        "kernel failed to compile:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let mir = lower_to_mir(&checked.hir);
    let exports: Vec<String> = vec!["eq_count".to_string()];
    let out = align_codegen_llvm::emit_llvm_ir(&mir, &BuildTarget::Baseline, align_driver::Profile::Release, false, &exports, Some(b"not bitcode"))
        .expect("unparseable --rt-lto bitcode must fall back, not error");
    // The merge did not happen: the runtime symbol stays an opaque declare, not a define.
    let decl = out
        .lines()
        .find(|l| l.starts_with("declare") && l.contains("@align_rt_str_eq"))
        .unwrap_or_else(|| panic!("no declare for align_rt_str_eq after the fallback:\n{out}"));
    assert!(
        !out.lines().any(|l| l.starts_with("define") && l.contains("@align_rt_str_eq")),
        "the fallback must not leave a merged align_rt_str_eq body:\n{out}"
    );
    // The fallback re-curates the guarded declare's contract attrs — same as the flag-off path.
    assert!(
        decl.contains("readonly captures(none)"),
        "the fallback declare must be re-annotated with the curated `readonly captures(none)` params: {decl}"
    );
}

// -- Gate 8: every guarded row inlines at every --target-cpu in the matrix (#1069) --------------

#[test]
fn gate8_guarded_rows_inline_at_every_target_cpu() {
    if !backend() {
        return;
    }
    for target in cpu_matrix() {
        let label = format!("{target:?}");
        let on = ir_at(target, "guarded_on", GUARDED_KERNEL, &["counts"], /*opt*/ true, /*rt_lto*/ true);
        for symbol in GUARDED_SYMBOLS {
            assert_eq!(
                call_sites(&on, symbol),
                0,
                "--target-cpu {label}: {symbol} must inline under --rt-lto, no call may survive:\n{on}"
            );
        }
        // The equality fast path really is in the caller now, not merely deleted as dead.
        assert!(
            on.contains("@bcmp") || on.contains("@memcmp"),
            "--target-cpu {label}: the inlined bodies should lower a compare to bcmp/memcmp:\n{on}"
        );
    }
}

#[test]
fn gate10_constant_predicate_chains_specialize() {
    if !backend() {
        return;
    }
    // A chain of literal tests exposes the nullable-slice normalization cost that a
    // single predicate in a filter does not. Keep the input dynamic and exported.
    let mut source = String::new();
    for method in ["starts_with", "ends_with"] {
        source.push_str(&format!("pub fn {method}_chain(s: str) -> i64 {{\n"));
        for (index, word) in [".alpha", ".beta", ".gamma", ".delta", ".epsilon", ".zeta"].iter().enumerate() {
            source.push_str(&format!("  if s.{method}(\"{word}\") {{ return {} }}\n", index + 1));
        }
        source.push_str("  return 0\n}\n");
    }
    let exports = ["starts_with_chain", "ends_with_chain"];
    for target in cpu_matrix() {
        for rt_lto in [false, true] {
            let out = ir_at(target.clone(), "predicate_chains", &source, &exports, true, rt_lto);
            for symbol in ["align_rt_str_starts_with", "align_rt_str_ends_with"] {
                let calls = call_sites(&out, symbol);
                if rt_lto {
                    assert_eq!(calls, 0, "{target:?}: constant {symbol} chain must specialize:\n{out}");
                } else {
                    assert_eq!(calls, 6, "{target:?}: flag-off control must retain all {symbol} calls:\n{out}");
                }
            }
        }
    }
}

#[test]
fn gate11_single_use_predicates() {
    use align_driver::Profile;
    if !backend() {
        return;
    }
    // Two independently exported callers retain two raw uses even if LLVM
    // subsequently merges them. Neither should force a shared helper inline.
    let single = "pub fn both(h: str, n: str) -> bool = h.starts_with(n) && h.ends_with(n) && h == n\n";
    let shared = format!("{single}pub fn more(h: str, n: str) -> bool = h.ends_with(n) || h.starts_with(n)\n");
    let asymmetric = "pub fn prefix(h: str, n: str) -> bool = h.starts_with(n) || h.eq_ignore_ascii_case(n)\n";
    for (source, exports) in [
        (single, vec!["both".to_string()]),
        (asymmetric, vec!["prefix".to_string()]),
        (shared.as_str(), vec!["both".to_string(), "more".to_string()]),
    ] {
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, "predicates", source);
        assert!(!checked.diags.has_errors(), "{}", align_driver::format_diagnostics(&sm, &checked.diags));
        let mir = lower_to_mir(&checked.hir);
        let emit = |profile, opt, enabled| {
            emit_llvm_ir(&mir, BuildTarget::Baseline, profile, opt, &exports, enabled).expect("predicate IR")
        };
        for profile in [Profile::Release, Profile::Fast, Profile::Dev, Profile::Small, Profile::Tiny] {
            let raw = emit(profile, false, true);
            let attrs = definition_attribute_groups(&raw);
            for symbol in GUARDED_SYMBOLS {
                let name = format!("@{symbol}(");
                let definition = raw.lines().find(|l| l.starts_with("define ") && l.contains(&name)).unwrap();
                let forced = attrs.iter().any(|(id, group)| {
                    definition.split_whitespace().any(|arg| arg == id)
                        && group.split_whitespace().any(|arg| arg == "alwaysinline")
                });
                let predicate = matches!(symbol, "align_rt_str_starts_with" | "align_rt_str_ends_with");
                let expected = predicate && call_sites(&raw, symbol) == 1
                    && matches!(profile, Profile::Release | Profile::Fast);
                assert_eq!(forced, expected, "{profile:?} {exports:?} {definition}");
            }
        }
        if source == single {
            for enabled in [false, true] {
                let out = emit(Profile::Release, true, enabled);
                for symbol in ["align_rt_str_starts_with", "align_rt_str_ends_with"] {
                    assert_eq!(call_sites(&out, symbol), usize::from(!enabled), "{symbol}");
                }
            }
        }
    }
}

// -- Gate 9: the merged module is target-independent, at every --target-cpu (#1069) -------------

#[test]
fn gate9_merged_definitions_carry_no_producer_target_attributes() {
    if !backend() {
        return;
    }
    // The strings `rustc` was observed to bake into `str_prims.bc`, named here only so a failure
    // reads plainly. The assertion below is the general one: no string attribute at all.
    let observed = ["target-cpu", "target-features", "tune-cpu", "probe-stack", "frame-pointer"];
    for target in cpu_matrix() {
        let label = format!("{target:?}");
        for optimized in [false, true] {
            // Raw = the merged pre-opt module (bodies present, attrs shed); optimized = after O2,
            // where a surviving `probe-stack` would have propagated into the Align callers it was
            // inlined into (`adjustCallerStackProbes`).
            let out = ir_at(
                target.clone(),
                "guarded_ti",
                GUARDED_KERNEL,
                &["counts"],
                optimized,
                /*rt_lto*/ true,
            );
            for (id, group) in definition_attribute_groups(&out) {
                for attr in observed {
                    assert!(
                        !group.contains(attr),
                        "--target-cpu {label} (optimized={optimized}): a definition's attribute \
                         group {id} still carries {attr:?}: {group}"
                    );
                }
                assert!(
                    !group.contains('"'),
                    "--target-cpu {label} (optimized={optimized}): a definition's attribute group \
                     {id} carries a string attribute, so a merged body did not inherit the \
                     program's target machine: {group}"
                );
            }
        }
    }
}

// -- CLI: --rt-lto flag-surface rejections (subprocess, real binary; convention per
// -- `build_profiles.rs`'s `bad_profile_is_a_diagnostic_not_a_panic`) ----------------------------

const HELLO: &str = "fn main() -> i32 {\n  print(\"hello, align\")\n  return 0\n}\n";

/// Write `body` to a fresh temp `.align` file tagged by `tag` (kept distinct across parallel test
/// threads by the process id), returning its path.
fn write_cli_src(tag: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("align-rtlto-cli-{}-{}.align", std::process::id(), tag));
    std::fs::write(&path, HELLO).expect("write src");
    path
}

#[test]
fn cli_rt_lto_rejects_dev_profile() {
    let src = write_cli_src("dev");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_alignc"))
        .env("ALIGNC_CACHE", "off")
        .arg("build")
        .arg(&src)
        .args(["--rt-lto", "--profile", "dev"])
        .output()
        .expect("run alignc build");
    let _ = std::fs::remove_file(&src);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "--rt-lto + dev profile must fail:\n{err}");
    assert!(
        err.contains("alignc: --rt-lto is incompatible with the `dev` profile"),
        "diagnostic must name the profile incompatibility:\n{err}"
    );
}

#[test]
fn cli_rt_lto_rejects_non_build_verb() {
    let src = write_cli_src("check");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_alignc"))
        .env("ALIGNC_CACHE", "off")
        .arg("check")
        .arg(&src)
        .arg("--rt-lto")
        .output()
        .expect("run alignc check");
    let _ = std::fs::remove_file(&src);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "--rt-lto on `check` must fail:\n{err}");
    assert!(
        err.contains("alignc: --rt-lto/--no-rt-lto are only valid for `build`/`run`/`emit-obj`/`size`/`emit-llvm`"),
        "diagnostic must name the valid verb set:\n{err}"
    );
}
