//! Shared test harness for the `align_driver` integration tests. Each test file does
//! `mod common; use common::*;` and calls these helpers (and the re-exported driver API).
//!
//! `dead_code` / `unused_imports` are allowed because each test binary includes this whole module
//! but uses only the subset of helpers / re-exports it needs.
#![allow(dead_code, unused_imports)]

pub use align_driver::{
    BackendKey, BuildTarget, CACHE_KEY_FORMAT_VERSION, CacheContext, CacheOutcome, CacheStage,
    FirstDiff, FunctionThinLtoMode, FunctionThinLtoObservation, Hash128, ImportSourceDigest,
    InboundImport, InterfaceSummary, ObjectFormat, PartitionCodegenView, PartitionKey,
    PerUnitArtifact, PerUnitCheck, PerUnitWalk, PrelinkKey, Profile, ThinPartitionSource,
    backend_available, build_function_thin_lto, build_per_unit, build_thin_lto, cas_blob_path,
    check, check_per_unit, emit_llvm_ir, emit_object_file, function_partitions, link_executable,
    link_objects, lower_to_mir, lower_to_mir_per_unit, lower_to_mir_with_static_descriptors,
    order_link_libs,
};
pub use align_span::SourceMap;

use align_driver::ArtifactStage;
use std::path::{Component, Path, PathBuf};

/// Preserve the origin when a bounded linker fixture runs in a child process.
pub fn encode_link_child_library(library: &align_driver::NativeLibrary) -> String {
    match library {
        align_driver::NativeLibrary::System(name) => format!("system:{name}"),
        align_driver::NativeLibrary::Blake3Provider => "blake3-provider".to_owned(),
    }
}

pub fn decode_link_child_library(value: String) -> align_driver::NativeLibrary {
    if value == "blake3-provider" {
        align_driver::NativeLibrary::Blake3Provider
    } else {
        value.strip_prefix("system:").expect("invalid link-child library").into()
    }
}

/// Whether a C compiler (`cc`) is available — the FFI by-value-struct tests compile a small C helper
/// (the by-value struct callee) and link it against the Align object. Skip those tests where `cc`
/// is absent (the backend itself may still be available for pure-Align tests).
pub fn cc_available() -> bool {
    std::process::Command::new("cc")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// `llvm-readobj`, if discoverable — the gate for binary-inspection assertions (the version-matched
/// LLVM tool the driver's `llvm_tool` locates; reads both ELF and Mach-O, unlike GNU `readelf`).
pub fn llvm_readobj() -> Option<PathBuf> {
    align_driver::llvm_tool("llvm-readobj")
}

/// The dynamic-dependency names of the binary at `path` (via `llvm-readobj --needed-libs`):
/// `DT_NEEDED` sonames on ELF, `LC_LOAD_DYLIB` install names (full paths) on Mach-O.
pub fn needed_libs(tool: &std::path::Path, path: &std::path::Path) -> Vec<String> {
    let out = std::process::Command::new(tool)
        .arg("--needed-libs")
        .arg(path)
        .env("LC_ALL", "C")
        .output()
        .expect("run llvm-readobj");
    let text = String::from_utf8_lossy(&out.stdout);
    let mut libs = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let l = line.trim();
        if l == "NeededLibraries [" {
            inside = true;
        } else if inside && l == "]" {
            break;
        } else if inside && !l.is_empty() {
            libs.push(l.to_string());
        }
    }
    libs
}

/// Whether a dependency entry names the library `lib` (`is_lib(entry, "z")` ⇔ libz). Matches on the
/// path base name, so a Mach-O full install name (`/usr/lib/libz.1.dylib`) and an ELF soname
/// (`libz.so.1`) both classify.
pub fn is_lib(entry: &str, lib: &str) -> bool {
    let base = entry.rsplit('/').next().unwrap_or(entry);
    base.starts_with(&format!("lib{lib}."))
}

/// Compile `align_src` and `c_src` (a C helper defining the `extern "C"` callee), link them
/// together, run the result, and return its `Output`. This is the compiled-C-helper harness for
/// by-value struct FFI: the C side is built by the system `cc` (clang/gcc), so the round trip
/// validates Align's SysV register coercion against a real C ABI. Asserts the Align source
/// type-checks; caller should gate on [`backend_available`] and [`cc_available`].
pub fn build_and_run_with_c(name: &str, align_src: &str, c_src: &str) -> std::process::Output {
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, name, align_src);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let mir = lower_to_mir(&checked.hir);
    let stage = ArtifactStage::temp("align-ffic").expect("acquire C fixture stage");
    let a_obj = stage.path().join("input.o");
    let c_src_path = stage.path().join("helper.c");
    let c_obj = stage.path().join("helper.o");
    let exe = stage.path().join(format!("program{}", std::env::consts::EXE_SUFFIX));
    emit_object_file(
        &mir,
        &a_obj,
        BuildTarget::Baseline,
        Profile::Release,
        &[],
        false,
    )
    .expect("codegen");
    std::fs::write(&c_src_path, c_src).expect("write c helper");
    let cc_status = std::process::Command::new("cc")
        .args(["-c", "-O0"])
        .arg(&c_src_path)
        .arg("-o")
        .arg(&c_obj)
        .status()
        .expect("launch cc");
    assert!(cc_status.success(), "compiling the C helper failed");
    link_objects(&align_driver::CDriver::default(), &[&a_obj, &c_obj], &exe, &mir.link_libs, Profile::Release).expect("link");
    std::process::Command::new(&exe).output().expect("run")
}

/// Compile `src` to a native executable, run it, and return its `Output`. Asserts the program
/// type-checks. The temp object/exe are cleaned up even if the test later panics.
pub fn build_and_run(name: &str, src: &str) -> std::process::Output {
    build_and_run_args_with_env(name, src, &[], &[])
}

/// [`build_and_run`] with trailing arguments forwarded to the compiled program.
pub fn build_and_run_args(name: &str, src: &str, prog_args: &[&str]) -> std::process::Output {
    build_and_run_args_with_env(name, src, prog_args, &[])
}

/// [`build_and_run`] with explicit environment pairs applied to the generated child. Environment
/// mutation stays in the child process, so parallel Rust tests never race through `set_var`.
pub fn build_and_run_with_env(
    name: &str,
    src: &str,
    envs: &[(&str, &str)],
) -> std::process::Output {
    build_and_run_args_with_env(name, src, &[], envs)
}

/// [`build_and_run_args`] with explicit environment pairs applied to the generated child.
pub fn build_and_run_args_with_env(
    name: &str,
    src: &str,
    prog_args: &[&str],
    envs: &[(&str, &str)],
) -> std::process::Output {
    // Run the whole compile→link→run on a **large-stack worker thread** (the production `alignc`
    // binary compiles on its 8 MB main thread; only this in-process harness runs on the 2 MB default
    // test-thread stack). Sema/MIR-lowering/codegen all recurse per expression-nesting level, so a
    // within-limit-but-deep expression (`expr_depth`, up to `MAX_EXPR_DEPTH`) needs headroom the
    // 2 MB test thread does not have on every platform (x86-64 debug frames are larger than arm64's).
    // A panic inside (an assertion failure) is re-raised on the test thread so failures still report.
    let (name, src) = (name.to_string(), src.to_string());
    let prog_args: Vec<String> = prog_args.iter().map(|a| a.to_string()).collect();
    let envs: Vec<(String, String)> = envs
        .iter()
        .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
        .collect();
    let handle = std::thread::Builder::new()
        .name(format!("align-build-{name}"))
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut sm = SourceMap::new();
            let checked = check(&mut sm, &name, &src);
            assert!(
                !checked.diags.has_errors(),
                "unexpected errors:\n{}",
                align_driver::format_diagnostics(&sm, &checked.diags)
            );
            let mir = lower_to_mir(&checked.hir);
            let arg_refs: Vec<&str> = prog_args.iter().map(String::as_str).collect();
            emit_link_run(&mir, &arg_refs, &envs)
        })
        .expect("spawn build thread");
    match handle.join() {
        Ok(out) => out,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// Object-emit + link + run for an already-lowered program — its own stack frame, so the
/// (potentially deep) MIR lowering in the caller does not compete with these locals.
#[inline(never)]
fn emit_link_run(
    mir: &align_driver::MirProgram,
    prog_args: &[&str],
    envs: &[(String, String)],
) -> std::process::Output {
    let stage = ArtifactStage::temp("align-test").expect("acquire executable stage");
    let obj = stage.path().join("input.o");
    let exe = stage.path().join(format!("program{}", std::env::consts::EXE_SUFFIX));
    emit_object_file(
        mir,
        &obj,
        BuildTarget::Baseline,
        Profile::Release,
        &[],
        false,
    )
    .expect("codegen");
    link_executable(&align_driver::CDriver::default(), &obj, &exe, &mir.link_libs, Profile::Release).expect("link");
    let mut command = std::process::Command::new(&exe);
    command.args(prog_args);
    for (key, value) in envs {
        command.env(key, value);
    }
    command.output().expect("run")
}

/// A compiled Align executable plus a guard that removes its object + exe on drop. Returned by
/// [`build_exe`] for tests that must **spawn** the program (rather than run-to-completion) — e.g. a
/// long-running server the test drives as a client on another thread.
pub struct BuiltExe {
    pub exe: PathBuf,
    _stage: ArtifactStage,
}

/// Compile `src` to a native executable and return its path (without running it). Unlike
/// [`build_and_run`], the caller spawns the process itself, so a server program that blocks on
/// `accept` can be driven by a client in the same test. Asserts the program type-checks; the temp
/// object/exe are cleaned up when the returned [`BuiltExe`] is dropped (even on a later panic).
pub fn build_exe(name: &str, src: &str) -> BuiltExe {
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, name, src);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let mir = lower_to_mir(&checked.hir);
    let stage = ArtifactStage::temp("align-test").expect("acquire executable stage");
    let obj = stage.path().join("input.o");
    let exe = stage.path().join(format!("program{}", std::env::consts::EXE_SUFFIX));
    emit_object_file(
        &mir,
        &obj,
        BuildTarget::Baseline,
        Profile::Release,
        &[],
        false,
    )
    .expect("codegen");
    link_executable(&align_driver::CDriver::default(), &obj, &exe, &mir.link_libs, Profile::Release).expect("link");
    BuiltExe {
        exe,
        _stage: stage,
    }
}

/// Make a raw HTTP request explicitly **one-shot**: insert `Connection: close` right after its
/// request line.
///
/// Since std.http gained server-side keep-alive (`docs/impl/std-design/http.md` item 9 ②), an
/// eligible HTTP/1.1 request leaves the connection PARKED after the response — so a client that
/// reads to EOF would block until the server exits or new traffic evicts it. Every E2E test that
/// drives ONE request per connection now says so in the request, which is also what a real
/// one-shot client does. A request with no CRLF (a deliberately malformed fixture) is returned
/// unchanged.
pub fn one_shot(req: &[u8]) -> Vec<u8> {
    let Some(eol) = req.windows(2).position(|w| w == b"\r\n") else {
        return req.to_vec();
    };
    let mut out = Vec::with_capacity(req.len() + 19);
    out.extend_from_slice(&req[..eol + 2]);
    out.extend_from_slice(b"Connection: close\r\n");
    out.extend_from_slice(&req[eol + 2..]);
    out
}

/// The LLVM IR text for `src` (for asserting on the generated instructions).
pub fn emit_llvm(src: &str) -> String {
    emit_llvm_with_exports(src, &[])
}

/// The definition of one function of the program in its LLVM IR.
pub fn function_ir(ir: &str, name: &str) -> String {
    let hex = name
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let specialized = format!("@\"align_fn${}${hex}\"(", name.len());
    let external = format!(" @{name}(");
    let start = ir
        .lines()
        .position(|line| {
            line.starts_with("define")
                && (line.contains(&specialized) || line.contains(&external))
        })
        .unwrap_or_else(|| panic!("function `{name}` is not in the emitted IR:\n{ir}"));
    ir.lines()
        .skip(start)
        .take_while(|line| *line != "}")
        .collect::<Vec<_>>()
        .join("\n")
}

/// [`emit_llvm`] with explicit export roots (`--export`) — the names in `exports` keep external
/// linkage instead of the default whole-program `internal` (M13 Slice 1 / the export-roots
/// mechanism, `docs/impl/07-roadmap.md` M13 Codex-audit item 1).
pub fn emit_llvm_with_exports(src: &str, exports: &[&str]) -> String {
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "ir", src);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let mir = lower_to_mir(&checked.hir);
    let exports: Vec<String> = exports.iter().map(|s| s.to_string()).collect();
    align_driver::emit_llvm_ir(&mir, BuildTarget::Baseline, align_driver::Profile::Release, false, &exports, false)
        .expect("emit llvm ir")
}

/// [`emit_llvm_with_exports`] but after the `-O2` pipeline (what LLVM actually left) — for gates
/// that assert on the *optimized* shape (e.g. an alloca/store chain eliminated, a read forwarded to
/// a constant global).
pub fn emit_llvm_optimized(src: &str, exports: &[&str]) -> String {
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, "ir", src);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let mir = lower_to_mir(&checked.hir);
    let exports: Vec<String> = exports.iter().map(|s| s.to_string()).collect();
    align_driver::emit_llvm_ir(&mir, BuildTarget::Baseline, align_driver::Profile::Release, true, &exports, false)
        .expect("emit optimized llvm ir")
}

/// Whole-program LLVM IR for one multi-file fixture. This is the non-linking twin of
/// [`build_exe_multi`], used when an owner must inspect generated ABI shape without requiring every
/// native dependency to be installed on the host.
pub fn emit_llvm_multi(name: &str, files: &[(&str, &str)], entry: &str) -> String {
    let proj = TempProject::new(name, files);
    let entry_path = proj.entry(entry);
    let entry_src = std::fs::read_to_string(&entry_path).expect("read entry");
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, &entry_path.display().to_string(), &entry_src);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let mir = lower_to_mir(&checked.hir);
    align_driver::emit_llvm_ir(&mir, BuildTarget::Baseline, align_driver::Profile::Release, false, &[], false)
        .expect("emit multi-file LLVM IR")
}

/// Whether checking `src` produces any error (for negative tests).
pub fn check_errs(name: &str, src: &str) -> bool {
    let mut sm = SourceMap::new();
    check(&mut sm, name, src).diags.has_errors()
}

/// The rendered diagnostics from checking `src` (for negative tests that assert the *message*, not
/// just that some error occurred).
pub fn check_diagnostics(name: &str, src: &str) -> String {
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, name, src);
    align_driver::format_diagnostics(&sm, &checked.diags)
}

/// A temp directory written with the given `(filename, source)` files, removed on scope exit.
/// Used by the multi-file (module-system) tests: the driver resolves `import`s from disk relative
/// to the entry file, so the modules must be real files in one directory.
struct TempProject {
    dir: PathBuf,
    _stage: ArtifactStage,
}

/// Fixture names are relative source paths, never authority to leave the acquired root.
fn fixture_path(root: &Path, name: &str) -> PathBuf {
    let relative = Path::new(name);
    assert!(
        relative.components().any(|part| matches!(part, Component::Normal(_)))
            && relative.components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir)),
        "fixture path must be a nonempty relative path without parent components: {name:?}"
    );
    root.join(relative)
}

impl TempProject {
    fn new(_name: &str, files: &[(&str, &str)]) -> TempProject {
        let stage = ArtifactStage::temp("align-mtest").expect("acquire module stage");
        let project = TempProject {
            dir: stage.path().to_path_buf(),
            _stage: stage,
        };
        for (fname, src) in files {
            let path = fixture_path(&project.dir, fname);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("mkdir module subdir");
            }
            std::fs::write(path, src).expect("write module file");
        }
        project
    }
    fn entry(&self, entry: &str) -> PathBuf {
        fixture_path(&self.dir, entry)
    }
}

/// Compile + run a multi-file program. `files` are `(filename, source)` written to a fresh temp
/// directory; `entry` is the entry filename. The entry is compiled by path so the driver resolves
/// `import`s from disk. Asserts it type-checks; returns the program `Output`.
pub fn build_and_run_multi(
    name: &str,
    files: &[(&str, &str)],
    entry: &str,
) -> std::process::Output {
    build_and_run_multi_args_with_env(name, files, entry, &[], &[])
}

/// [`build_and_run_multi`] with explicit environment pairs applied to the generated child. The
/// default helper still inherits the test process environment; integration tests that model a
/// tool-provided value use this variant to pin the exact child input at the process boundary.
pub fn build_and_run_multi_with_env(
    name: &str,
    files: &[(&str, &str)],
    entry: &str,
    envs: &[(&str, &str)],
) -> std::process::Output {
    build_and_run_multi_args_with_env(name, files, entry, &[], envs)
}

/// [`build_and_run_multi`] with arguments and explicit environment pairs applied to the generated
/// child. Arguments are cloned before compilation so the child-input boundary remains independent
/// of the caller's temporary source strings.
pub fn build_and_run_multi_args_with_env(
    name: &str,
    files: &[(&str, &str)],
    entry: &str,
    prog_args: &[&str],
    envs: &[(&str, &str)],
) -> std::process::Output {
    let proj = TempProject::new(name, files);
    let entry_path = proj.entry(entry);
    let entry_src = std::fs::read_to_string(&entry_path).expect("read entry");
    let entry_name = entry_path.display().to_string();
    let prog_args: Vec<String> = prog_args.iter().map(|arg| (*arg).to_owned()).collect();
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, &entry_name, &entry_src);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let mir = lower_to_mir(&checked.hir);
    let obj = proj.dir.join("input.o");
    let exe = proj.dir.join(format!("program{}", std::env::consts::EXE_SUFFIX));
    emit_object_file(
        &mir,
        &obj,
        BuildTarget::Baseline,
        Profile::Release,
        &[],
        false,
    )
    .expect("codegen");
    link_executable(&align_driver::CDriver::default(), &obj, &exe, &mir.link_libs, Profile::Release).expect("link");
    let mut command = std::process::Command::new(&exe);
    command.args(&prog_args);
    for &(key, value) in envs {
        command.env(key, value);
    }
    command.output().expect("run")
}

/// Compile + run a multi-file program through the whole-program path, including the compiler-owned
/// static descriptor replacement used by `pkg.db` Query/command constructors. The ordinary helper
/// intentionally stays a small frontend/codegen probe; descriptor users need this explicit variant
/// so the test cannot accidentally execute an unreachable `process.abort` constructor.
pub fn build_and_run_multi_with_static_descriptors(
    name: &str,
    files: &[(&str, &str)],
    entry: &str,
) -> std::process::Output {
    build_and_run_multi_with_static_descriptors_args_with_env(name, files, entry, &[], &[])
}

/// [`build_and_run_multi_with_static_descriptors`] with arguments and explicit environment pairs
/// applied to the generated child.
pub fn build_and_run_multi_with_static_descriptors_args_with_env(
    name: &str,
    files: &[(&str, &str)],
    entry: &str,
    prog_args: &[&str],
    envs: &[(&str, &str)],
) -> std::process::Output {
    let proj = TempProject::new(name, files);
    let entry_path = proj.entry(entry);
    let entry_src = std::fs::read_to_string(&entry_path).expect("read entry");
    let entry_name = entry_path.display().to_string();
    let prog_args: Vec<String> = prog_args.iter().map(|arg| (*arg).to_owned()).collect();
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, &entry_name, &entry_src);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let mir = lower_to_mir_with_static_descriptors(&checked, &mut sm, &proj.dir)
        .expect("install static descriptor data");
    let obj = proj.dir.join("input.o");
    let exe = proj.dir.join(format!("program{}", std::env::consts::EXE_SUFFIX));
    emit_object_file(
        &mir,
        &obj,
        BuildTarget::Baseline,
        Profile::Release,
        &[],
        false,
    )
    .expect("codegen");
    link_executable(&align_driver::CDriver::default(), &obj, &exe, &mir.link_libs, Profile::Release).expect("link");
    let mut command = std::process::Command::new(&exe);
    command.args(&prog_args);
    for &(key, value) in envs {
        command.env(key, value);
    }
    command.output().expect("run")
}

/// Compile a multi-file Align program together with one C ABI fixture, link, and run it. The C
/// object is placed before capability libraries so deterministic native-driver fakes satisfy the
/// same symbols as the real shared library while the Align declarations still retain their exact
/// `link(...)` contract.
pub fn build_and_run_multi_with_c(
    name: &str,
    files: &[(&str, &str)],
    entry: &str,
    c_src: &str,
) -> std::process::Output {
    let proj = TempProject::new(name, files);
    let entry_path = proj.entry(entry);
    let entry_src = std::fs::read_to_string(&entry_path).expect("read entry");
    let entry_name = entry_path.display().to_string();
    let mut sm = SourceMap::new();
    let walk = build_per_unit(&mut sm, &entry_name, &entry_src);
    assert!(
        !walk.diags.has_errors(),
        "unexpected per-unit errors:\n{}",
        align_driver::format_diagnostics(&sm, &walk.diags)
    );
    let c_path = proj.dir.join("fixture.c");
    let c_obj = proj.dir.join("fixture.o");
    let exe = proj.dir.join(format!("program{}", std::env::consts::EXE_SUFFIX));
    let mut objects = Vec::with_capacity(walk.units.len() + 1);
    let mut link_libs = Vec::new();
    for (index, unit) in walk.units.iter().enumerate() {
        let object = proj.dir.join(format!("unit{index}.o"));
        emit_object_file(
            &unit.mir,
            &object,
            BuildTarget::Baseline,
            Profile::Release,
            &[],
            false,
        )
        .unwrap_or_else(|error| panic!("codegen for unit `{}`: {error}", unit.unit));
        for library in &unit.mir.link_libs {
            if !link_libs.contains(library) {
                link_libs.push(library.clone());
            }
        }
        objects.push(object);
    }
    // The C object substitutes only libpq itself. Preserve the complete dependent-first libpq
    // closure before removing that one member: filtering `pq` first prevents `order_link_libs`
    // from appending the suffix and can leave zlib before a later OpenSSL reference on ELF.
    let substitutes_libpq = link_libs.iter().any(|library| library.name() == "pq");
    let mut link_libs: Vec<align_driver::NativeLibrary> = order_link_libs(&link_libs)
        .into_iter()
        .filter(|library| library.name() != "pq")
        .collect();
    if substitutes_libpq {
        link_libs.extend(
            ["ssl", "crypto", "zstd", "z"]
                .into_iter()
                .map(align_driver::NativeLibrary::from),
        );
    }
    std::fs::write(&c_path, c_src).expect("write C fixture");
    let cc = std::process::Command::new("cc")
        .args(["-std=c11", "-c", "-O0"])
        .arg(&c_path)
        .arg("-o")
        .arg(&c_obj)
        .output()
        .expect("launch cc");
    assert!(
        cc.status.success(),
        "compiling C fixture failed: {}",
        String::from_utf8_lossy(&cc.stderr)
    );
    objects.push(c_obj);
    let object_refs: Vec<&std::path::Path> = objects.iter().map(PathBuf::as_path).collect();
    link_objects(&align_driver::CDriver::default(), &object_refs, &exe, &link_libs, Profile::Release)
        .expect("link Align and C fixture");
    std::process::Command::new(&exe).output().expect("run")
}

/// Check and lower a multi-file project through the whole-program path, returning its textual MIR.
/// This keeps package-level reachability assertions on the same path used by [`build_and_run_multi`].
pub fn whole_mir_multi(name: &str, files: &[(&str, &str)], entry: &str) -> String {
    let proj = TempProject::new(name, files);
    let entry_path = proj.entry(entry);
    let entry_src = std::fs::read_to_string(&entry_path).expect("read entry");
    let entry_name = entry_path.display().to_string();
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, &entry_name, &entry_src);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    align_mir::print::program_to_string(&lower_to_mir(&checked.hir))
}

/// A native executable built from a MULTI-file project, with the project directory kept alive for
/// the executable's lifetime. The multi-file dual of [`build_exe`]: the caller spawns the process
/// itself, so a server program that blocks on `accept` can be driven by a client in the same test.
pub struct BuiltExeMulti {
    pub exe: PathBuf,
    _proj: TempProject,
}

/// Compile a multi-file project to a native executable and return its path (without running it).
/// Asserts the program type-checks; the temp project (sources, object, exe) is removed when the
/// returned [`BuiltExeMulti`] is dropped.
pub fn build_exe_multi(name: &str, files: &[(&str, &str)], entry: &str) -> BuiltExeMulti {
    let proj = TempProject::new(name, files);
    let entry_path = proj.entry(entry);
    let entry_src = std::fs::read_to_string(&entry_path).expect("read entry");
    let entry_name = entry_path.display().to_string();
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, &entry_name, &entry_src);
    assert!(
        !checked.diags.has_errors(),
        "unexpected errors:\n{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    let mir = lower_to_mir(&checked.hir);
    let obj = proj.dir.join("input.o");
    let exe = proj.dir.join(format!("program{}", std::env::consts::EXE_SUFFIX));
    emit_object_file(
        &mir,
        &obj,
        BuildTarget::Baseline,
        Profile::Release,
        &[],
        false,
    )
    .expect("codegen");
    link_executable(&align_driver::CDriver::default(), &obj, &exe, &mir.link_libs, Profile::Release).expect("link");
    BuiltExeMulti { exe, _proj: proj }
}

/// The outcome of running BOTH the whole-program checker and the M15 S1b per-unit checker on the
/// same multi-file program — the differential-equivalence gate's raw material.
pub struct DiffCheck {
    /// Whole-program `check` reported at least one error.
    pub whole_errors: bool,
    /// Per-unit `check_per_unit` reported at least one error.
    pub per_unit_errors: bool,
    /// Rendered whole-program diagnostics (for a failing assertion's message).
    pub whole_diags: String,
    /// Rendered per-unit diagnostics (for a failing assertion's message).
    pub per_unit_diags: String,
    /// The full per-unit result (summaries + transitive hash sets).
    pub per_unit: PerUnitCheck,
}

/// Run the whole-program checker and the per-unit checker on the same multi-file program and return
/// both verdicts + rendered diagnostics. The entry is compiled by path so `import`s resolve from disk.
pub fn diff_check_multi(name: &str, files: &[(&str, &str)], entry: &str) -> DiffCheck {
    let proj = TempProject::new(name, files);
    let entry_path = proj.entry(entry);
    let entry_src = std::fs::read_to_string(&entry_path).expect("read entry");
    let entry_name = entry_path.display().to_string();

    let mut sm_whole = SourceMap::new();
    let whole = check(&mut sm_whole, &entry_name, &entry_src);

    let mut sm_per = SourceMap::new();
    let per_unit = check_per_unit(&mut sm_per, &entry_name, &entry_src);

    DiffCheck {
        whole_errors: whole.diags.has_errors(),
        per_unit_errors: per_unit.diags.has_errors(),
        whole_diags: align_driver::format_diagnostics(&sm_whole, &whole.diags),
        per_unit_diags: align_driver::format_diagnostics(&sm_per, &per_unit.diags),
        per_unit,
    }
}

/// Assert whole-program and per-unit checking agree on the accept/reject verdict for a multi-file
/// program, and return the per-unit result for further inspection.
pub fn assert_same_verdict(name: &str, files: &[(&str, &str)], entry: &str) -> PerUnitCheck {
    let d = diff_check_multi(name, files, entry);
    assert_eq!(
        d.whole_errors, d.per_unit_errors,
        "verdict mismatch for `{name}`:\n== whole-program ({}) ==\n{}\n== per-unit ({}) ==\n{}",
        d.whole_errors, d.whole_diags, d.per_unit_errors, d.per_unit_diags
    );
    d.per_unit
}

/// Run the M15 S1b per-unit checker on a multi-file program written to a fresh temp directory.
pub fn check_per_unit_multi(name: &str, files: &[(&str, &str)], entry: &str) -> PerUnitCheck {
    let proj = TempProject::new(name, files);
    let entry_path = proj.entry(entry);
    let entry_src = std::fs::read_to_string(&entry_path).expect("read entry");
    let mut sm = SourceMap::new();
    check_per_unit(&mut sm, &entry_path.display().to_string(), &entry_src)
}

/// M15 S2 per-unit build harness: write `files` to a fresh temp dir, run [`build_per_unit`], and keep
/// the project alive so the per-unit objects can be emitted, linked, run, and inspected. The temp
/// directory (and every artifact under it) is removed when the returned value is dropped.
pub struct PerUnitBuilt {
    pub walk: PerUnitWalk,
    /// The project's temp directory — every per-unit artifact (objects, linked executables) belongs
    /// here so it is removed automatically when `_proj` drops.
    pub dir: PathBuf,
    _proj: TempProject,
}

impl PerUnitBuilt {
    /// Emit each cleanly-checked unit's object into the project directory (`unit<i>.o`, unit order),
    /// returning the object paths. Uses the release profile / baseline target (the suite default).
    pub fn emit_objects(&self, rt_lto: bool) -> Vec<PathBuf> {
        self.emit_objects_with(Profile::Release, rt_lto)
    }

    /// [`emit_objects`] with an explicit profile — `Dev` (O0) keeps internal symbols (privates,
    /// consumer-side monomorphs) observable for a visibility assertion that `Release` would inline away.
    pub fn emit_objects_with(&self, profile: Profile, rt_lto: bool) -> Vec<PathBuf> {
        let mut objs = Vec::with_capacity(self.walk.units.len());
        for (i, u) in self.walk.units.iter().enumerate() {
            let obj = self.dir.join(format!("unit{i}.o"));
            emit_object_file(&u.mir, &obj, BuildTarget::Baseline, profile, &[], rt_lto)
                .unwrap_or_else(|e| panic!("codegen for unit `{}`: {e}", u.unit));
            objs.push(obj);
        }
        objs
    }

    /// The deterministic capability-library union across units (first-seen, unit order).
    pub fn link_libs_union(&self) -> Vec<align_driver::NativeLibrary> {
        let mut libs: Vec<align_driver::NativeLibrary> = Vec::new();
        for u in &self.walk.units {
            for l in &u.mir.link_libs {
                if !libs.contains(l) {
                    libs.push(l.clone());
                }
            }
        }
        libs
    }

    /// Emit + link the N objects into an executable, run it, and return its `Output`.
    pub fn link_and_run(&self) -> std::process::Output {
        let objs = self.emit_objects(false);
        let obj_refs: Vec<&std::path::Path> = objs.iter().map(|p| p.as_path()).collect();
        let exe = self.dir.join(format!("a{}", std::env::consts::EXE_SUFFIX));
        link_objects(&align_driver::CDriver::default(), &obj_refs, &exe, &self.link_libs_union(), Profile::Release).expect("link");
        std::process::Command::new(&exe).output().expect("run")
    }

    /// The artifact for the named unit.
    pub fn unit(&self, name: &str) -> &PerUnitArtifact {
        self.walk
            .units
            .iter()
            .find(|u| u.unit == name)
            .unwrap_or_else(|| panic!("unit `{name}` not built"))
    }
}

/// Write a multi-file program to a fresh temp dir and run the M15 S2 per-unit build over it.
pub fn build_per_unit_multi(name: &str, files: &[(&str, &str)], entry: &str) -> PerUnitBuilt {
    let proj = TempProject::new(name, files);
    let entry_path = proj.entry(entry);
    let entry_src = std::fs::read_to_string(&entry_path).expect("read entry");
    let dir = proj.dir.clone();
    let mut sm = SourceMap::new();
    let walk = build_per_unit(&mut sm, &entry_path.display().to_string(), &entry_src);
    assert!(
        !walk.diags.has_errors(),
        "unexpected per-unit errors:\n{}",
        align_driver::format_diagnostics(&sm, &walk.diags)
    );
    PerUnitBuilt {
        walk,
        dir,
        _proj: proj,
    }
}

/// Run the per-unit build and return its rendered diagnostics without requiring a clean result.
/// Negative owner tests use this to exercise failures that arise after checking, while installing
/// compiler-generated static runtime data.
pub fn build_per_unit_multi_diagnostics(
    name: &str,
    files: &[(&str, &str)],
    entry: &str,
) -> String {
    let proj = TempProject::new(name, files);
    let entry_path = proj.entry(entry);
    let entry_src = std::fs::read_to_string(&entry_path).expect("read entry");
    let mut sm = SourceMap::new();
    let walk = build_per_unit(&mut sm, &entry_path.display().to_string(), &entry_src);
    align_driver::format_diagnostics(&sm, &walk.diags)
}

/// The defined/undefined symbols of an object file via `llvm-nm`, one `(kind, name)` per line
/// (kind is nm's single-letter type: `T`/`t` text, `U` undefined, etc.). `None` if `llvm-nm` is
/// not discoverable (the caller skips the assertion).
pub fn nm_symbols(obj: &std::path::Path) -> Option<Vec<(char, String)>> {
    let tool = align_driver::llvm_tool("llvm-nm")?;
    let out = std::process::Command::new(&tool)
        .arg(obj)
        .env("LC_ALL", "C")
        .output()
        .expect("run llvm-nm");
    assert!(
        out.status.success(),
        "llvm-nm failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    let mut syms = Vec::new();
    for line in text.lines() {
        // Format: "<addr-or-blank> <kind> <name>" — an undefined symbol has a blank address column.
        let parts: Vec<&str> = line.split_whitespace().collect();
        match parts.as_slice() {
            [kind, name] if kind.len() == 1 => {
                syms.push((kind.chars().next().unwrap(), (*name).to_string()));
            }
            [_addr, kind, name] if kind.len() == 1 => {
                syms.push((kind.chars().next().unwrap(), (*name).to_string()));
            }
            _ => {}
        }
    }
    Some(syms)
}

/// Whether checking a multi-file program (`entry` + the other `files`) produces any error.
pub fn check_multi_errs(name: &str, files: &[(&str, &str)], entry: &str) -> bool {
    let proj = TempProject::new(name, files);
    let entry_path = proj.entry(entry);
    let entry_src = std::fs::read_to_string(&entry_path).expect("read entry");
    let mut sm = SourceMap::new();
    check(&mut sm, &entry_path.display().to_string(), &entry_src)
        .diags
        .has_errors()
}

/// The rendered diagnostics from checking a multi-file program (`entry` + the other `files`) — the
/// multi-file counterpart of [`check_diagnostics`], for negative tests that assert the *message*
/// (e.g. a cyclic-import error naming the cycle), not just that some error occurred.
pub fn check_multi_diagnostics(name: &str, files: &[(&str, &str)], entry: &str) -> String {
    let proj = TempProject::new(name, files);
    let entry_path = proj.entry(entry);
    let entry_src = std::fs::read_to_string(&entry_path).expect("read entry");
    let mut sm = SourceMap::new();
    let checked = check(&mut sm, &entry_path.display().to_string(), &entry_src);
    align_driver::format_diagnostics(&sm, &checked.diags)
}

// ================================================================================================
// ThinLTO shared fixtures (consumed by `thin_lto.rs`, `thin_lto_cache.rs`, `thin_lto_sv.rs`).
// Hoisted here so the 4-unit DAG corpus, the `Proj` RAII guard, and the two-phase `ThinBuilt` result
// live in one place instead of being copied per test file.
// ================================================================================================

use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

static THIN_NONCE: AtomicU64 = AtomicU64::new(0);
/// A per-process-unique counter for temp dir / staging / artifact names.
pub fn thin_nonce() -> u64 {
    THIN_NONCE.fetch_add(1, AtomicOrdering::Relaxed)
}

// ---- shared PGO / cache-key test helpers (used by `pgo`, `pgo_cache`, `thin_lto_sv`) ------------

/// A deterministic pseudo-`Hash128` from a seed — for fixed key fields and stand-in profdata digests
/// in key-algebra tests (no LLVM, no real profile).
pub fn hh(seed: u64) -> Hash128 {
    Hash128 {
        lo: seed,
        hi: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15),
    }
}

/// Loops for which LLVM made a wrong result up to 22, with the tuning for processors of Apple (plan 481).
pub const SUBTRACTS: &str = "fn left(xs: slice<i64>) -> i64 {
  mut total := 0
  mut last := 0
  mut i := 0
  loop {
    if i >= xs.len() { break }
    last = (last ^ xs[i]) * 31
    total = total - xs[i]
    i = i + 1
  }
  return if last == 77 { 0 } else { total }
}
fn main() -> i32 {
  xs := [5, 90, 17, 33, 2, 61, 48, 74, 29, 80, 11]
  mut many: array_builder<u16> := array_builder(64)
  mut same: array_builder<i64> := array_builder(64)
  mut i := 0
  loop {
    if i == 64 { break }
    many.push(xs[i % 11] as u16)
    same.push(xs[i % 11])
    i = i + 1
  }
  print(left(same.build()))
  numbers := many.build()
  print(numbers.map(fn x { 0 - ((x as u8 * 3) as i8 as i64) }).sum())
  return 0
}
";
pub const SUBTRACTED: &str = "-2609\n-403\n";

/// A branch-heavy single-unit program whose biased branch mix is exactly what PGO records; it prints a
/// deterministic value so run-parity / a cache-served rebuild is verifiable. Shared by the instrument
/// (`pgo`) and cache-composition (`pgo_cache`) gates.
pub const BRANCHY: &str = "\
fn classify(n: i64) -> i64 {\n\
  if n % 2 == 0 {\n\
    if n % 5 == 0 { return 30 }\n\
    return 10\n\
  }\n\
  if n % 3 == 0 { return 3 }\n\
  return 1\n\
}\n\
fn main() -> i32 {\n\
  mut i := 0\n\
  mut acc := 0\n\
  loop {\n\
    if i >= 20000 { break }\n\
    acc = acc + classify(i)\n\
    i = i + 1\n\
  }\n\
  print(acc)\n\
  return 0\n\
}\n";

/// Whether the clang profile runtime archive is locatable — the instrument LINK needs it (codegen
/// alone does not).
pub fn profile_rt_available() -> bool {
    align_driver::profile_runtime_archive(&BuildTarget::Baseline).is_ok()
}

/// Produce a real merged `.profdata` for `src` via the CLI round trip (gen build → run → merge) into
/// `dir`, writing `dir/prog.align` (stem `prog`) first. Returns `None` when a required tool
/// (`llvm-profdata`, the clang profile runtime, or the backend) is absent — the caller then skips
/// (tool-gated). Shared by the S2 cache-composition gates ([`BRANCHY`]) and the SV bundle (its own kernels).
pub fn make_profdata(dir: &Path, src: &str) -> Option<PathBuf> {
    let profdata_tool = align_driver::llvm_tool("llvm-profdata")?;
    if !backend_available() || !profile_rt_available() {
        return None;
    }
    std::fs::write(dir.join("prog.align"), src).ok()?;
    let gen_build = Command::new(env!("CARGO_BIN_EXE_alignc"))
        .env("ALIGNC_CACHE", "off")
        .current_dir(dir)
        .args([
            "--pgo-instrument",
            "--profile",
            "release",
            "build",
            "prog.align",
        ])
        .output()
        .ok()?;
    if gen_build.status.code() != Some(0) {
        return None;
    }
    let profraw = dir.join("t.profraw");
    let run = Command::new(dir.join("prog"))
        .env("LLVM_PROFILE_FILE", &profraw)
        .output()
        .ok()?;
    if run.status.code().is_none()
        || !std::fs::metadata(&profraw)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
    {
        return None;
    }
    let profdata = dir.join("t.profdata");
    let merged = Command::new(&profdata_tool)
        .args(["merge", "-o"])
        .arg(&profdata)
        .arg(&profraw)
        .output()
        .ok()?;
    if !merged.status.success() {
        return None;
    }
    Some(profdata)
}

// The 4-unit DAG: main → {b → c, d}. `c` has a PRIVATE helper (editable body, stable interface);
// `d` imports nothing from `c`. main prints `b.bval() + d.dval()`.
//   C_V1:   helper = x*2 → cval = 20 → bval = 120 → prints 125
//   C_BODY: helper = x*3 → cval = 30 → bval = 130 → prints 135   (a private-body edit)
//   C_PUB:  adds a new `pub fn extra()` → flips c's interface hash (a public-surface edit)
pub const C_V1: &str =
    "module c\nfn helper(x: i64) -> i64 = x * 2\npub fn cval() -> i64 = helper(10)\n";
pub const C_BODY: &str =
    "module c\nfn helper(x: i64) -> i64 = x * 3\npub fn cval() -> i64 = helper(10)\n";
pub const C_PUB: &str = "module c\nfn helper(x: i64) -> i64 = x * 2\npub fn cval() -> i64 = helper(10)\npub fn extra() -> i64 = 7\n";
pub const B_SRC: &str = "module b\nimport c\npub fn bval() -> i64 = c.cval() + 100\n";
pub const D_SRC: &str = "module d\npub fn dval() -> i64 = 5\n";
pub const MAIN_SRC: &str = "import b\nimport d\nfn main() {\n  print(b.bval() + d.dval())\n}\n";
/// Expected stdout for the DAG with `C_V1` (the default body).
pub const DAG_OUT_V1: &str = "125\n";
/// Expected stdout for the DAG with `C_BODY` (the edited private body).
pub const DAG_OUT_BODY: &str = "135\n";

/// The DAG's four `(filename, source)` pairs for a given `c` body.
pub fn dag_files(cver: &str) -> Vec<(&'static str, String)> {
    vec![
        ("c.align", cver.to_string()),
        ("b.align", B_SRC.to_string()),
        ("d.align", D_SRC.to_string()),
        ("main.align", MAIN_SRC.to_string()),
    ]
}

/// A throwaway multi-file project under the system temp dir. RAII-only: the directory (sources,
/// caches, staging, linked exes) is removed on `Drop`, so a panicking assertion never leaks it.
pub struct Proj {
    pub dir: PathBuf,
    pub entry: String,
    _stage: ArtifactStage,
}

impl Proj {
    /// A project from explicit `(name, source)` files, with `entry` the entry unit's filename.
    pub fn new(_tag: &str, files: &[(&str, &str)], entry: &str) -> Proj {
        let stage = ArtifactStage::temp("align-thin").expect("acquire project stage");
        let proj = Self::from_stage(stage, entry);
        for (name, src) in files {
            proj.write(name, src);
        }
        proj
    }
    /// Transfer an already acquired stage; no constructor accepts an unowned path.
    pub fn from_stage(stage: ArtifactStage, entry: &str) -> Proj {
        fixture_path(stage.path(), entry);
        Proj {
            dir: stage.path().to_path_buf(),
            entry: entry.to_string(),
            _stage: stage,
        }
    }
    /// The standard 4-unit DAG with the given `c` body; entry = `main.align`.
    pub fn dag(tag: &str, cver: &str) -> Proj {
        let files = dag_files(cver);
        let refs: Vec<(&str, &str)> = files.iter().map(|(n, s)| (*n, s.as_str())).collect();
        Proj::new(tag, &refs, "main.align")
    }
    pub fn write(&self, name: &str, src: &str) {
        std::fs::write(fixture_path(&self.dir, name), src).expect("write source");
    }
    /// An ENABLED cache under `<dir>/cache`.
    pub fn cache(&self) -> CacheContext {
        CacheContext::at(self.cache_root())
    }
    pub fn cache_root(&self) -> PathBuf {
        self.dir.join("cache")
    }
}

/// One library-level `--thin-lto` build of `proj`'s program: a fresh per-unit walk, a fresh staging
/// dir + object paths (so a hit copies the CAS blob into a clean file), the two-phase outcome vector,
/// and the per-unit prelink `.bc` paths the driver wrote.
pub struct ThinBuilt {
    pub outcomes: Vec<CacheOutcome>,
    pub objs: Vec<PathBuf>,
    pub bc_paths: Vec<PathBuf>,
    pub link_libs: Vec<align_driver::NativeLibrary>,
    pub units: Vec<String>,
}

/// Build `proj`'s program the ThinLTO way (all three phases) with `cache` + `jobs` workers.
pub fn thin_build(proj: &Proj, cache: &CacheContext, jobs: usize) -> ThinBuilt {
    let entry = fixture_path(&proj.dir, &proj.entry);
    let entry_src = std::fs::read_to_string(&entry).expect("read entry");
    let mut sm = SourceMap::new();
    let walk = build_per_unit(&mut sm, &entry.display().to_string(), &entry_src);
    assert!(!walk.diags.has_errors(), "unexpected build errors");
    let n = walk.units.len();
    let staging = proj.dir.join(format!("stg-{}", thin_nonce()));
    std::fs::create_dir_all(&staging).expect("mkdir staging");
    let objs: Vec<PathBuf> = (0..n).map(|i| staging.join(format!("o{i}.o"))).collect();
    let build = build_thin_lto(
        &walk.units,
        &objs,
        cache,
        &BuildTarget::Baseline,
        Profile::Release,
        &[],
        false,
        &staging,
        jobs,
    )
    .expect("thin-lto build");
    // First-seen (DAG-order) union of every unit's capability link libs.
    let mut link_libs: Vec<align_driver::NativeLibrary> = Vec::new();
    for u in &walk.units {
        for l in &u.mir.link_libs {
            if !link_libs.contains(l) {
                link_libs.push(l.clone());
            }
        }
    }
    ThinBuilt {
        outcomes: build.outcomes,
        objs,
        bc_paths: build.prelink_bc,
        link_libs,
        units: walk.units.iter().map(|u| u.unit.clone()).collect(),
    }
}

impl ThinBuilt {
    pub fn outcome(&self, unit: &str, stage: CacheStage) -> &CacheOutcome {
        self.outcomes
            .iter()
            .find(|o| o.unit == unit && o.stage == stage)
            .unwrap_or_else(|| panic!("no {stage:?} outcome for unit `{unit}`"))
    }
    pub fn prelink(&self, unit: &str) -> &CacheOutcome {
        self.outcome(unit, CacheStage::ThinLtoPrelink)
    }
    pub fn backend(&self, unit: &str) -> &CacheOutcome {
        self.outcome(unit, CacheStage::ThinLtoBackend)
    }
    pub fn all_hit(&self) -> bool {
        self.outcomes.iter().all(|o| o.hit)
    }
    pub fn all_miss(&self) -> bool {
        self.outcomes.iter().all(|o| !o.hit)
    }
    pub fn unit_index(&self, unit: &str) -> usize {
        self.units
            .iter()
            .position(|u| u == unit)
            .expect("unit present")
    }
    pub fn obj_bytes(&self) -> Vec<Vec<u8>> {
        self.objs
            .iter()
            .map(|p| std::fs::read(p).expect("read obj"))
            .collect()
    }
    fn link_to(&self, proj: &Proj) -> PathBuf {
        let obj_refs: Vec<&Path> = self.objs.iter().map(|p| p.as_path()).collect();
        let exe = proj.dir.join(format!("exe-{}", thin_nonce()));
        link_objects(&align_driver::CDriver::default(), &obj_refs, &exe, &self.link_libs, Profile::Release).expect("link");
        exe
    }
    /// Link + read the exe bytes, at a FIXED per-project path rather than [`Self::link_to`]'s
    /// nonce'd one. Caller must have checked `cc_available()`.
    ///
    /// A byte-identity comparison has to hold every input constant except the one under test, and
    /// the output filename is an input to the linker: on macOS it lands in the ad-hoc code
    /// signature, whose identifier comes from the output file's NAME. Linking two builds to
    /// `exe-{nonce}` therefore made them differ by exactly those name bytes on every run, whatever
    /// the cache or `-j` did. (The basename is what matters — the same basename in different
    /// directories is byte-identical, so cross-project comparisons still work.) Same fix as
    /// `cache_codegen`'s gate7 (#579); the first result is read into memory before any second link
    /// to the same path.
    pub fn exe_bytes(&self, proj: &Proj) -> Vec<u8> {
        let obj_refs: Vec<&Path> = self.objs.iter().map(|p| p.as_path()).collect();
        let exe = proj.dir.join("exe-byte-identity");
        link_objects(&align_driver::CDriver::default(), &obj_refs, &exe, &self.link_libs, Profile::Release).expect("link");
        std::fs::read(&exe).expect("read exe")
    }
    /// Link + run; returns stdout. Caller must have checked `cc_available()`.
    pub fn run(&self, proj: &Proj) -> String {
        let exe = self.link_to(proj);
        String::from_utf8_lossy(&Command::new(&exe).output().expect("run").stdout).into_owned()
    }
}

/// Read a repository fixture (typically a `.align` package source) at RUNTIME and leak it to
/// `'static` so `&str` call sites are unchanged. `rel` is relative to the repo root.
///
/// Prefer this over `include_str!` for any source a test compiles through `alignc`: baking a large
/// package into the test binary makes cargo treat every `.align` edit as a Rust source change and
/// rebuild+relink the whole test crate, even though only Align data — checked by the test, not
/// compiled into it — changed. Reading at run time decouples the two (measured ~6× faster
/// edit→result on pkg.db). `scripts/lint-ratchet.sh` guards against new `include_str!` of `.align`.
pub fn fixture(rel: &str) -> &'static str {
    let path = format!("{}/../../{rel}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read fixture {rel}: {e}"));
    Box::leak(text.into_boxed_str())
}
