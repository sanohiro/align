//! Fallible buffer construction preserves its error, owner and alignment through every stage.
mod common;
use common::*;
use std::io::ErrorKind;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

struct ChildOwner {
    child: Option<std::process::Child>,
    deadline: Instant,
}
impl ChildOwner {
    fn tick(&self) {
        assert!(
            Instant::now() + Duration::from_secs(5) < self.deadline,
            "fallible-buffer child exceeded work deadline"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    fn wait(&mut self) -> std::process::ExitStatus {
        loop {
            self.tick();
            match self.child.as_mut().unwrap().try_wait() {
                Ok(Some(status)) => {
                    self.child.take();
                    return status;
                }
                Ok(None) => {}
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => panic!("poll fallible-buffer child: {error}"),
            }
        }
    }
}
impl Drop for ChildOwner {
    fn drop(&mut self) {
        let Some(child) = self.child.as_mut() else {
            return;
        };
        // Compiler drivers can launch helpers. Every invocation owns a fresh process group.
        loop {
            let result = unsafe { libc::kill(-i32::try_from(child.id()).unwrap(), libc::SIGKILL) };
            let result = if result == 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            };
            match result {
                Err(error)
                    if error.kind() == ErrorKind::Interrupted && Instant::now() < self.deadline => {
                }
                _ => break,
            }
        }
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) if Instant::now() < self.deadline => {
                    std::thread::sleep(Duration::from_millis(1))
                }
                Err(error)
                    if error.kind() == ErrorKind::Interrupted && Instant::now() < self.deadline => {
                }
                _ => {
                    eprintln!("fallible-buffer child did not reap before deadline");
                    return;
                }
            }
        }
    }
}

fn spawn(command: &mut std::process::Command) -> ChildOwner {
    ChildOwner {
        child: Some(
            command
                .process_group(0)
                .stdin(std::process::Stdio::null())
                .spawn()
                .expect("spawn owner command"),
        ),
        deadline: Instant::now() + Duration::from_secs(30),
    }
}

fn build(stage: &std::path::Path, source: &str, per_unit: bool, name: &str) -> PathBuf {
    let entry = stage.join("main.align");
    std::fs::write(&entry, source).unwrap();
    let mut sm = SourceMap::new();
    let programs = if per_unit {
        let walk = build_per_unit(&mut sm, entry.to_str().unwrap(), source);
        assert!(
            !walk.diags.has_errors(),
            "{}",
            align_driver::format_diagnostics(&sm, &walk.diags)
        );
        for unit in &walk.units {
            let bytes = align_interface::serialize(&unit.summary);
            let replayed = align_interface::deserialize(&bytes).unwrap();
            assert_eq!(bytes, align_interface::serialize(&replayed));
        }
        walk.units
            .into_iter()
            .map(|unit| unit.mir)
            .collect::<Vec<_>>()
    } else {
        let checked = check(&mut sm, entry.to_str().unwrap(), source);
        assert!(
            !checked.diags.has_errors(),
            "{}",
            align_driver::format_diagnostics(&sm, &checked.diags)
        );
        vec![lower_to_mir(&checked.hir)]
    };
    let mut objects = vec![stage.join("probe.o")];
    let mut libraries = Vec::new();
    let llc = align_driver::llvm_tool("llc").expect("matched LLVM llc");
    for (index, mir) in programs.iter().enumerate() {
        let object = stage.join(format!("{name}-{index}.o"));
        // Count generated ownership transitions while delegating to the real runtime. The C
        // ledger rejects duplicate frees before they reach the allocator and checks leaks at exit.
        let ir = emit_llvm_ir(
            mir,
            BuildTarget::Baseline,
            Profile::Release,
            false,
            &[],
            false,
        )
        .unwrap()
        .replace("@align_rt_buffer_try_new(", "@probe_buffer_try_new(")
        .replace("@align_rt_buffer_try_filled(", "@probe_buffer_try_filled(")
        .replace("@align_rt_buffer_append(", "@probe_buffer_append(")
        .replace("@align_rt_buffer_put(", "@probe_buffer_put(")
        .replace("@align_rt_buffer_free(", "@probe_buffer_free(");
        let input = stage.join(format!("{name}-{index}.ll"));
        std::fs::write(&input, ir).unwrap();
        assert!(
            std::process::Command::new(&llc)
                .args(["-filetype=obj", "-relocation-model=pic"])
                .arg(input)
                .arg("-o")
                .arg(&object)
                .status()
                .unwrap()
                .success()
        );
        objects.push(object);
        for library in &mir.link_libs {
            if !libraries.contains(library) {
                libraries.push(library.clone());
            }
        }
    }
    let executable = stage.join(name);
    let refs = objects
        .iter()
        .map(|path| path.as_path())
        .collect::<Vec<_>>();
    link_objects(
        &align_driver::CDriver::default(),
        &refs,
        &executable,
        &libraries,
        Profile::Release,
    )
    .unwrap();
    executable
}

#[test]
fn fallible_buffer_whole_unit_control_and_cleanup() {
    const CHILD_STAGE: &str = "ALIGN_FALLIBLE_BUFFER_STAGE";
    if let Some(path) = std::env::var_os(CHILD_STAGE) {
        control_and_cleanup(std::path::Path::new(&path));
        return;
    }
    let stage = align_driver::ArtifactStage::temp("fallible-buffer").unwrap();
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "fallible_buffer_whole_unit_control_and_cleanup",
            "--nocapture",
        ])
        .env(CHILD_STAGE, stage.path());
    // One parent-owned deadline covers every transitive tool probe, link and execution.
    // Descendants inherit this child's process group; none starts a separate group.
    assert!(spawn(&mut command).wait().success());
}

fn control_and_cleanup(stage: &std::path::Path) {
    assert!(backend_available() && cc_available());
    std::fs::write(stage.join("probe.c"), r#"
#include <stdint.h>
#include <stdlib.h>
#include <stdio.h>
extern int32_t align_rt_buffer_try_new(int64_t, int64_t, int32_t, void **);
extern int32_t align_rt_buffer_try_filled(int64_t, uint8_t, int64_t, int32_t, void **);
extern void align_rt_buffer_free(void *);
extern int64_t align_rt_buffer_append(void *, const uint8_t *, int64_t);
extern void *align_rt_buffer_put(void *, int64_t);
/* A put whose bytes fit is a part of the program. Every owner below reserved its room, so none may call. */
static int64_t appends, puts_count;
int64_t probe_buffer_append(void *b, const uint8_t *src, int64_t len) {
    ++appends;
    return align_rt_buffer_append(b, src, len);
}
void *probe_buffer_put(void *b, int64_t width) {
    ++puts_count;
    return align_rt_buffer_put(b, width);
}
int64_t align_buffer_calls(void) { return 100 * appends + puts_count; }
static void *live[128];
static int acquired, freed;
int32_t align_packed_owners(int64_t owners) {
    return !appends && !puts_count && acquired - freed == owners;
}
static void verify_cleanup(void) {
    /* 51 existing owners plus 18 packed successes and two guarded failures. */
    if (acquired != 71 || freed != acquired) { fprintf(stderr, "buffer cleanup: acquired=%d freed=%d expected=71\n", acquired, freed); abort(); }
    for (int i = 0; i < 128; ++i) if (live[i]) abort();
}
static int32_t track(int32_t status, void *p) {
    if (status) { if (p) abort(); return status; }
    if (!p) abort();
    if (acquired == 0 && atexit(verify_cleanup) != 0) abort();
    ++acquired;
    for (int i = 0; i < 128; ++i) if (!live[i]) { live[i] = p; return 0; }
    abort();
}
int32_t probe_buffer_try_new(int64_t capacity, int64_t alignment, int32_t pages, void **out) {
    if (*out) abort();
    /* ABI-only refusal proves Code(ENOMEM) mapping; native owners inject actual allocation sites. */
    if (capacity == 12345 || (capacity == 24 && alignment == 4096)) return 17;
    int32_t status = align_rt_buffer_try_new(capacity, alignment, pages, out);
    return track(status, *out);
}
int32_t probe_buffer_try_filled(int64_t length, uint8_t value, int64_t alignment, int32_t pages, void **out) {
    if (*out) abort();
    if (length == 12345) return 17;
    int32_t status = align_rt_buffer_try_filled(length, value, alignment, pages, out);
    return track(status, *out);
}
void probe_buffer_free(void *p) {
    if (!p) return;
    for (int i = 0; i < 128; ++i) if (live[i] == p) {
        live[i] = 0; ++freed; align_rt_buffer_free(p); return;
    }
    abort();
}
int32_t align_buffer_probe(const unsigned char *bytes, int64_t alignment) {
    return bytes != 0 && (uintptr_t)bytes % (uint64_t)alignment == 0;
}
static int64_t order;
int64_t align_buffer_mark(int64_t value) { order = order * 10 + value; return value; }
int64_t align_buffer_order(void) { return order; }
"#).unwrap();
    assert!(
        std::process::Command::new("cc")
            .arg("-c")
            .arg(stage.join("probe.c"))
            .arg("-o")
            .arg(stage.join("probe.o"))
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(stage.join("helper.align"), r#"module helper
pub fn make<T>(marker: T, alignment: i64) -> Result<buffer, Error> = buffer.try_new(3, alignment)
pub fn result(alignment: i64) -> Result<buffer, Error> = buffer.try_filled(3, 7, alignment)
pub fn keep(value: buffer) -> buffer = value
pub fn failure() -> Result<i64, Error> = Err(Error.Invalid)
pub fn failed() -> Result<buffer, Error> { held := buffer.try_new(2, 64)?; return buffer.try_new(1, failure()?) }
"#).unwrap();
    let source = r#"module main
import helper
extern "C" {
  fn align_buffer_probe(bytes: slice<u8>, alignment: i64) -> i32
  fn align_buffer_mark(value: i64) -> i64
  fn align_buffer_order() -> i64
  fn align_buffer_calls() -> i64
  fn align_packed_owners(owners: i64) -> i32
}
fn aligned(borrow b: buffer, alignment: i64) -> bool = unsafe { align_buffer_probe(b.bytes(), alignment) == 1 }
fn first() -> i32 { b := buffer.try_new({ return 11; 1 }, 0); return 0 }
fn middle() -> i32 { b := buffer.try_filled(1, { return 12; 0 }, 0); return 0 }
fn last() -> i32 { b := buffer.try_filled(1, 0, { return 13; 1 }); return 0 }
fn admission(count: i64, alignment: i64) -> bool {
  return match buffer.try_new(count, alignment) { Ok(b) => false, Err(e) => match e { Invalid => true, _ => false } }
}
fn memory_failure(filled: bool) -> bool {
  attempt := if filled { buffer.try_filled(12345, 0, 64) } else { buffer.try_new(12345, 64) }
  return match attempt { Ok(b) => false, Err(e) => match e { Code(code) => code == 12, _ => false } }
}
fn control(mode: i64) -> Result<buffer, Error> {
  held := buffer.try_new(4, 64)?
  selected := if mode == 0 { buffer.try_filled(3, 7, 64)? } else { buffer.try_new(3, 64)? }
  if mode == 0 { return Ok(selected) }
  mut replacement := helper.keep(selected)
  replacement = buffer.try_filled(5, 9, 128)?
  if mode == 1 { return match buffer.try_new(-1) { Ok(other) => Ok(other), Err(e) => Ok(replacement) } }
  if mode == 2 { temporary := buffer.try_new(1)?; helper.failure()?; return Ok(temporary) }
  chosen := loop { break buffer.try_filled(2, 5, 64)? }
  return Ok(chosen)
}
fn powers(base: f64) -> Result<buffer, Error> {
  mut table := buffer.try_new(4 * 8)?
  mut step := 0
  loop {
    if step == 4 { break }
    item := base.pow(step as f64)
    table.put_f64_le(item)
    step = step + 1
  }
  return Ok(table)
}
fn words_match(borrow output: buffer, words: slice<i64>) -> bool {
  if output.len() != words.len() * 8 || output.capacity() != output.len() { return false }
  mut index := 0
  loop {
    if index == words.len() { break }
    if output.bytes().i64_le(index * 8) != words[index] { return false }
    index = index + 1
  }
  return true
}
fn packed_control() -> Result<(), Error> {
  samples := "a_b_c_d_e_f_g_h_i_j_k_l_m_n_o_p_q_r_s_t_u_v_w_x_".bytes()
  refused := match pack(samples, 0, 4096) { Ok(b) => false, Err(e) => match e { Code(code) => code == 12, _ => false } }
  if !refused || unsafe { align_packed_owners(0) } != 1 { return Err(Error.Invalid) }
  mut stop := 7
  loop {
    if stop > 9 { break }
    failed := match pack(samples, stop, 64) { Ok(b) => false, Err(e) => match e { Invalid => true, _ => false } }
    if !failed || unsafe { align_packed_owners(0) } != 1 { return Err(Error.Invalid) }
    stop = stop + 2
  }
  mut n := 0
  loop {
    if n == 18 { break }
    result := pack(samples[..n * 2], -1, 64)?
    if unsafe { align_packed_owners(1) } != 1 { return Err(Error.Invalid) }
    if result.len() != n || result.capacity() != n { return Err(Error.Invalid) }
    mut j := 0
    loop {
      if j == n { break }
      if result.bytes()[j] as i64 != samples[j * 2] as i64 + 128 { return Err(Error.Invalid) }
      j = j + 1
    }
    n = n + 1
  }
  return Ok(())
}
fn main() -> Result<(), Error> {
  packed_control()?
  input := [99, -1, 127, 65536, 4097].to_array()
  invalid := serialize(input[1..4], 3)
  rejected := match invalid { Ok(b) => false, Err(e) => match e { Invalid => true, _ => false } }
  if !rejected { return Err(Error.Invalid) }
  refusal := serialize(input[1..4], 4096)
  refused := match refusal { Ok(b) => false, Err(e) => match e { Code(code) => code == 12, _ => false } }
  if !refused || unsafe { align_buffer_calls() } != 0 { return Err(Error.Invalid) }
  none := serialize(input[1..1], 64)?
  one := serialize(input[1..2], 64)?
  two := serialize(input[1..3], 64)?
  three := serialize(input[1..4], 64)?
  if !words_match(none, input[1..1]) || !words_match(one, input[1..2]) { return Err(Error.Invalid) }
  if !words_match(two, input[1..3]) || !words_match(three, input[1..4]) { return Err(Error.Invalid) }
  if unsafe { align_buffer_calls() } != 100 { return Err(Error.Invalid) }
  patterns := [0x3ff0000000000000, -9223372036854775808, 0x7ff8000000000123, 1].to_array()
  floats: slice<f64> := patterns[..].as_bytes().view_le() else { return Err(Error.Invalid) }
  raw := serialize_float(floats, 64)?
  if !words_match(raw, patterns[..]) || unsafe { align_buffer_calls() } != 200 { return Err(Error.Invalid) }
  curve := powers(2.0)?
  if curve.len() != 32 || curve.capacity() != 32 { return Err(Error.Invalid) }
  if curve.bytes().f64_le(0) != 1.0 || curve.bytes().f64_le(8) != 2.0 { return Err(Error.Invalid) }
  if curve.bytes().f64_le(16) != 4.0 || curve.bytes().f64_le(24) != 8.0 { return Err(Error.Invalid) }
  if unsafe { align_buffer_calls() } != 200 { return Err(Error.Invalid) }
  encoded := encode("abc".bytes(), true)?
  if encoded.len() != 42 || encoded.capacity() != 48 { return Err(Error.Invalid) }
  bytes := encoded.bytes()
  if bytes.u8(35) != 1 || bytes.i16_be(36) != 2 || bytes.f32_le(38) != 49.5 { return Err(Error.Invalid) }
  empty := buffer.try_new(0)?
  default_fill := buffer.try_filled(4, 255)?
  if empty.capacity() != 0 || empty.len() != 0 || default_fill.bytes()[0] != 255 { return Err(Error.Invalid) }
  ordered := buffer.try_filled(unsafe { align_buffer_mark(1) }, unsafe { align_buffer_mark(2) } as u8, unsafe { align_buffer_mark(4) })?
  if unsafe { align_buffer_order() } != 124 || ordered.bytes()[0] != 2 || !aligned(ordered, 4) { return Err(Error.Invalid) }
  if first() != 11 || middle() != 12 || last() != 13 { return Err(Error.Invalid) }
  if !admission(-1, 64) || !admission(0, 3) || !admission(9223372036854775807, 64) { return Err(Error.Invalid) }
  if !memory_failure(false) || !memory_failure(true) { return Err(Error.Invalid) }
  counts := [1, 2, 3].map(fn n { match buffer.try_new(n) { Ok(b) => b.capacity(), Err(e) => 0 } }).to_array()
  if counts[0] != 1 || counts[2] != 3 { return Err(Error.Invalid) }
  mut index := 0
  loop {
    if index == 4 { break }
    imported := helper.make(true, 4096)?
    if imported.capacity() != 3 || imported.len() != 0 || !aligned(imported, 4096) { return Err(Error.Invalid) }
    selected := control(index) else buffer.try_filled(6, 4, 64)?
    if !aligned(selected, 64) { return Err(Error.Invalid) }
    mapped := helper.result(64).map_err(fn e: Error { e })?
    fallback := helper.failed() else buffer.try_new(7, 64)?
    if mapped.len() != 3 || fallback.capacity() != 7 { return Err(Error.Invalid) }
    joined := match buffer.try_new(-1) { Ok(value) => value, Err(e) => buffer.try_new(2, 64)? }
    if joined.capacity() != 2 { return Err(Error.Invalid) }
    regional := arena { buffer.try_filled(3, 6, 64)? }
    if regional.bytes()[0] != 6 { return Err(Error.Invalid) }
    index = index + 1
  }
  return Ok(())
}
"#;
    let floats = SLICE_PUT.replace("serialize(", "serialize_float(")
        .replace("<i64>", "<f64>").replace("put_i64", "put_f64");
    let source = source.to_owned() + COUNTED_PUT + SLICE_PUT + &floats + PACKED_PUT;
    for per_unit in [false, true] {
        let executable = build(
            stage,
            &source,
            per_unit,
            if per_unit { "unit" } else { "whole" },
        );
        assert!(
            std::process::Command::new(executable)
                .status()
                .unwrap()
                .success(),
            "unit={per_unit}"
        );
    }
}

const PACKED_PUT: &str = r#"fn pack(xs: slice<u8>, stop: i64, alignment: i64) -> Result<buffer, Error> {
  mut out := buffer.try_new(xs.len() / 2, alignment)?
  mut i := 0
  loop {
    if i == xs.len() / 2 { break }
    sample := xs.u8(i * 2) as i64 + 128
    if i == stop { return Err(Error.Invalid) }
    out.put_u8(sample as u8)
    i = i + 1
  }
  if i != xs.len() / 2 { return Err(Error.Code(3)) }
  return Ok(out)
}
"#;

/// What `mir` holds of each kind in `counts`, where a loop counts once. It is there twice if its checks are asked for in
/// front of it, once with them and once without.
fn of_one_loop<const N: usize>(counts: [usize; N], expected: [usize; N]) -> bool {
    counts == expected || counts == expected.map(|count| 2 * count)
}

#[test]
fn packed_put_admission() {
    use align_mir::{Rvalue, Stmt};
    use align_sema::{IntTy, Ty};
    let check_puts = |src: &str, expected| {
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, "packed-put", src);
        assert!(
            !checked.diags.has_errors(),
            "{src}\n{}",
            align_driver::format_diagnostics(&sm, &checked.diags)
        );
        let mir = lower_to_mir(&checked.hir);
        let mut puts = [0, 0];
        for stmt in mir.fns.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.stmts) {
            match stmt {
                Stmt::Let(_, Rvalue::BufferPut { scalar, be, .. }) => match (scalar, be) {
                    (Ty::Int(IntTy { bits: 64, signed: false }), true) => puts[0] += 1,
                    (Ty::Int(IntTy { bits: 8, signed: false }), _) => puts[1] += 1,
                    _ => panic!("unexpected put in {src}"),
                },
                Stmt::Let(_, Rvalue::BufferAppendFilled { .. }) => panic!("prefilled {src}"),
                _ => {}
            }
        }
        assert!(of_one_loop(puts, expected), "{puts:?}, not {expected:?}: {src}");
    };
    check_puts(PACKED_PUT, [1, 1]);
    let floats = PACKED_PUT.replace("/ 2", "/ 4")
        .replace("xs.u8(i * 2) as i64 + 128", "xs.f32_le(i * 4) as f64")
        .replace("i == stop", "!sample.is_finite()");
    check_puts(&floats, [1, 1]);
    let local = PACKED_PUT.replace("xs: slice", "ys: slice")
        .replace("mut out", "xs := ys\n  mut out");
    check_puts(&local, [1, 1]);
    check_puts(&local.replace("xs := ys", "mut xs := ys"), [0, 1]);
    check_puts(&local.replace("i == xs.len()", "i == ys.len()"), [0, 1]);
    for (from, to) in [
        ("xs: slice", "borrow xs: slice"),
        ("i == stop", "out.len() == stop"),
        ("i * 2", "out.len() * 2"),
        ("Error.Invalid", "Error.Code(out.len() as i32)"),
        ("Error.Invalid", "Error.Code(1)"),
        ("Err(Error.Invalid)", "Ok(out)"),
        ("i == xs.len() / 2", "i == xs.len() / 3"),
        ("i := 0", "i := 1"),
        ("i + 1", "i + 2"),
    ] {
        check_puts(&PACKED_PUT.replace(from, to), [0, 1]);
    }
    check_puts(&PACKED_PUT.replace("out.put", "out.put_u8(1); out.put"), [0, 2]);
}

const SLICE_PUT: &str = r#"fn serialize(xs: slice<i64>, alignment: i64) -> Result<buffer, Error> {
  mut out := buffer.try_new(xs.len() * 8, alignment)?
  mut i := 0
  loop {
    if i == xs.len() { break }
    out.put_i64_le(xs[i])
    i = i + 1
  }
  if i != xs.len() { return Err(Error.Invalid) }
  return Ok(out)
}
"#;

#[test]
fn numeric_slice_put_admission() {
    use align_mir::{Rvalue, Stmt};
    let admits = |src: &str, expected: bool| {
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, "slice-put", src);
        assert!(!checked.diags.has_errors(), "{}", align_driver::format_diagnostics(&sm, &checked.diags));
        let mir = lower_to_mir(&checked.hir);
        let mut counts = [0, 0, 0];
        for stmt in mir.fns.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.stmts) {
            match stmt {
                Stmt::Let(_, Rvalue::SliceAsBytes { .. }) => counts[0] += 1,
                Stmt::Let(_, Rvalue::BufferAppend { .. }) => counts[1] += 1,
                Stmt::Let(_, Rvalue::BufferPut { .. }) => counts[2] += 1,
                _ => {}
            }
        }
        assert!(of_one_loop(counts, if expected { [1, 1, 1] } else { [0, 0, 1] }), "{counts:?}: {src}");
    };
    for (ty, width) in [
        ("i16", 2), ("u16", 2), ("i32", 4), ("u32", 4),
        ("i64", 8), ("u64", 8), ("f32", 4), ("f64", 8),
    ] {
        let src = SLICE_PUT.replace("<i64>", &format!("<{ty}>"))
            .replace("put_i64", &format!("put_{ty}"))
            .replace("* 8", &format!("* {width}"));
        admits(&src, cfg!(target_endian = "little"));
        admits(&src.replace("_le", "_be"), cfg!(target_endian = "big"));
    }
    for (from, to) in [
        ("xs: slice", "borrow xs: slice"),
        ("xs.len() * 8", "xs.len() * 4"),
        ("i == xs.len()", "i == xs.len() + 1"),
        ("i := 0", "i := 1"),
        ("i + 1", "i + 2"),
        ("xs[i]", "xs[i + 1]"),
        ("xs[i]", "xs[i] + out.len()"),
        ("out.put", "if i == 1 { return Ok(out) }; out.put"),
    ] {
        admits(&SLICE_PUT.replace(from, to), false);
    }
    let two = SLICE_PUT.replace("xs: slice", "ys: slice<i64>, xs: slice");
    admits(&two.replace("xs[i]", "ys[i]"), false);
    admits(&two.replace("xs.len() *", "ys.len() *"), false);
}

const COUNTED_PUT: &str = r#"fn encode(input: slice<u8>, pick: bool) -> Result<buffer, Error> {
  mut out := buffer.try_new(48, 64)?
  factor: f32 := 0.5
  mut row := 0
  loop {
    if row == 2 { break }
    mut col := 0
    loop {
      if col >= 3 { break }
      byte := input.u8(col)
      sample: f32 := if pick { byte as f32 * factor } else { 0.0 }
      out.put_u8(row as u8)
      out.put_i16_be(col as i16)
      out.put_f32_le(sample)
      col = col + 1
    }
    row = row + 1
  }
  return Ok(out)
}
"#;

#[test]
fn counted_put_admission() {
    use align_mir::{Rvalue, Stmt};
    for (from, to, selected) in [
        ("48, 64", "48, 64", true),
        ("48, 64", "42, 64", true),
        ("48, 64", "2 * 3 * 7, 64", true),
        ("48, 64", "2 * 20, 64", false),
        ("48, 64", "input.len() * 16, 64", false),
        ("48, 64", "4611686018427387916 * 4, 64", false),
        ("put_f32_le(sample)", "put_f32_le(sample.pow(sample))", true),
        ("put_f32_le(sample)", "put_f32_le(sample.pow(out.len() as f32))", false),
        ("put_f32_le(sample)", "put_f32_le(fma(sample, sample, out.len() as f32))", false),
        ("put_f32_le(sample)", "put_f32_le(sample.pow({ if pick { return Ok(out) }; sample }))", false),
        ("48, 64", "41, 64", false),
        ("row == 2", "row == 9223372036854775807", false),
        ("col >= 3", "col > 3", false),
        ("col >= 3", "col >= 2", false),
        ("col := 0", "col := 1", false),
        ("col + 1", "col + 2", false),
        ("input.u8(col)", "input.u8(out.len())", false),
        (
            "input.u8(col)",
            "{ if pick { return Ok(out) }; input.u8(col) }",
            false,
        ),
        (
            "out.put_f32_le(sample)",
            "if pick { out.put_f32_le(sample) }",
            false,
        ),
        (
            "out.put_f32_le(sample)",
            "if pick { break }; out.put_f32_le(sample)",
            false,
        ),
        ("row := 0", "row := out.bytes().len()", false),
    ] {
        let src = COUNTED_PUT.replace(from, to);
        let mut sm = SourceMap::new();
        let checked = check(&mut sm, "counted-put", &src);
        assert!(
            !checked.diags.has_errors(),
            "{}",
            align_driver::format_diagnostics(&sm, &checked.diags)
        );
        let mir = lower_to_mir(&checked.hir);
        let mut probes = [0, 0, 0];
        for stmt in mir
            .fns
            .iter()
            .flat_map(|f| &f.blocks)
            .flat_map(|b| &b.stmts)
        {
            match stmt {
                Stmt::Let(_, Rvalue::BufferAppendFilled { .. }) => probes[0] += 1,
                Stmt::Let(_, Rvalue::BytesSet { .. }) => probes[1] += 1,
                Stmt::Let(_, Rvalue::BufferPut { .. }) => probes[2] += 1,
                _ => {}
            }
        }
        assert!(of_one_loop(probes, if selected { [1, 3, 0] } else { [0, 0, 3] }), "{probes:?}: {src}");
    }
}

#[test]
fn fallible_buffer_source_contract() {
    let stage = align_driver::ArtifactStage::temp("fallible-buffer-admission").unwrap();
    let entry = stage.path().join("main.align");
    for body in [
        "b := buffer.try_new()",
        "b := buffer.try_new(1, 2, 3)",
        "b := buffer.try_new(true)",
        "b := buffer.try_new(1, true)",
        "b := buffer.try_filled(1)",
        "b := buffer.try_filled(1, 0, 64, 1)",
        "b := buffer.try_filled(true, 0)",
        "b := buffer.try_filled(1, true)",
        "b := buffer.try_filled(1, 0, true)",
        "b := buffer.try_new(1, missing)",
        "b := buffer.try_new(1)?; b.try_new(2)",
        "buffer := 1; b := buffer.try_new(1)",
        "mut b := buffer.try_filled(1, 7, 64)?; view := b.bytes(); b.append_filled(1000, 0); print(view[0])",
        "b := buffer.try_filled(1, 7, 64)?; moved := consume(b); print(b.len())",
        "b := buffer.try_filled(1, 7)?; b.append_filled(1, 0)",
    ] {
        let source = format!(
            "fn consume(b: buffer) -> i64 = b.len()\nfn main() -> Result<(), Error> {{ {body}; return Ok(()) }}\n"
        );
        std::fs::write(&entry, &source).unwrap();
        for per_unit in [false, true] {
            let mut sm = SourceMap::new();
            let diags = if per_unit {
                build_per_unit(&mut sm, entry.to_str().unwrap(), &source).diags
            } else {
                check(&mut sm, entry.to_str().unwrap(), &source).diags
            };
            assert!(diags.has_errors(), "accepted {body}, unit={per_unit}");
            let text = align_driver::format_diagnostics(&sm, &diags);
            assert!(!text.contains("internal compiler error"), "{text}");
        }
    }
    let escaping = "fn leak() -> Result<slice<u8>, Error> { b := buffer.try_filled(1, 7)?; return Ok(b.bytes()) }\nfn main() {}\n";
    std::fs::write(&entry, escaping).unwrap();
    for per_unit in [false, true] {
        let mut sm = SourceMap::new();
        let diags = if per_unit {
            build_per_unit(&mut sm, entry.to_str().unwrap(), escaping).diags
        } else {
            check(&mut sm, entry.to_str().unwrap(), escaping).diags
        };
        assert!(
            diags.has_errors(),
            "accepted escaping owner view, unit={per_unit}"
        );
        let text = align_driver::format_diagnostics(&sm, &diags);
        assert!(!text.contains("internal compiler error"), "{text}");
    }
}

#[test]
fn fallible_buffer_cache_identity() {
    let stage = align_driver::ArtifactStage::temp("fallible-buffer-cache").unwrap();
    let entry = stage.path().join("main.align");
    let helper = stage.path().join("helper.align");
    let main = r#"import helper
fn main() -> Result<(), Error> {
  b := helper.make(true)?
  print(b.capacity())
  raw := helper.serialize([1, 2, 3][..], 64)?
  print(raw.len())
  packed := helper.pack("0123456789abcdefgh".bytes(), -1, 64)?
  print(packed.len())
  return Ok(())
}
"#;
    std::fs::write(&entry, main).unwrap();
    let context = align_driver::CacheContext::at(stage.path().join("cache"));
    let mut snapshots = Vec::new();
    for (round, (alignment, filled)) in [
        (64, false),
        (64, false),
        (4096, false),
        (64, true),
        (64, false),
    ]
    .into_iter()
    .enumerate()
    {
        std::fs::write(
            &helper,
            format!(
                "module helper\npub fn make<T>(marker: T) -> Result<buffer, Error> = {}\npub {SLICE_PUT}\npub {PACKED_PUT}\n",
                if filled {
                    format!("buffer.try_filled(3, 0, {alignment})")
                } else {
                    format!("buffer.try_new(3, {alignment})")
                }
            ),
        )
        .unwrap();
        let mut sm = SourceMap::new();
        let mut built = align_driver::build_package(
            &mut sm,
            entry.to_str().unwrap(),
            main,
            &context,
            align_driver::UnitReuse::Allowed,
        );
        assert!(
            !built.diags.has_errors(),
            "{}",
            align_driver::format_diagnostics(&sm, &built.diags)
        );
        for unit in ["helper", "main"] {
            let hit = built
                .units
                .iter()
                .find(|item| item.unit == unit)
                .unwrap()
                .frontend
                .as_ref()
                .unwrap()
                .hit;
            assert_eq!(hit, matches!(round, 1 | 4), "cache round {round}/{unit}");
        }
        let snapshot: Vec<_> = (0..built.units.len())
            .map(|index| align_mir::print::program_to_string(built.materialize(index).unwrap()))
            .collect();
        assert!(snapshot.iter().any(|unit| unit.contains("slice_as_bytes<")));
        assert!(snapshot.iter().any(|unit| unit.contains("buffer_put_be(")));
        match round {
            1 | 4 => assert_eq!(snapshot, snapshots[0]),
            2 | 3 => assert_ne!(snapshot, snapshots[0]),
            _ => {}
        }
        snapshots.push(snapshot);
    }
}

#[test]
#[ignore = "invoked only by the bounded subprocess cleanup owner"]
fn fallible_buffer_stalled_helper() {
    match std::env::var("ALIGN_FALLIBLE_BUFFER_STALL")
        .unwrap()
        .as_str()
    {
        "probe" => {
            cc_available();
            panic!("stalled cc probe unexpectedly returned");
        }
        "helper" => {
            let socket = std::env::var_os("ALIGN_FALLIBLE_BUFFER_SOCKET").unwrap();
            let _connection = std::os::unix::net::UnixStream::connect(socket).unwrap();
            loop {
                std::thread::park();
            }
        }
        _ => panic!("unknown helper mode"),
    }
}

#[test]
fn fallible_buffer_stalled_helper_cleanup() {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    // Darwin Unix sockets cannot use its long ambient TMPDIR path.
    let stage =
        align_driver::ArtifactStage::in_dir(std::path::Path::new("/tmp"), "fb-stall").unwrap();
    let path = stage.path().to_path_buf();
    let socket = path.join("socket");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let cc = path.join("cc");
    std::fs::write(&cc, "#!/bin/sh\nexport ALIGN_FALLIBLE_BUFFER_STALL=helper\nexec \"$ALIGN_FALLIBLE_BUFFER_TEST\" --exact fallible_buffer_stalled_helper --ignored --nocapture\n").unwrap();
    std::fs::set_permissions(&cc, std::fs::Permissions::from_mode(0o700)).unwrap();
    let executable = std::env::current_exe().unwrap();
    let mut command = std::process::Command::new(&executable);
    command
        .args([
            "--exact",
            "fallible_buffer_stalled_helper",
            "--ignored",
            "--nocapture",
        ])
        .env("ALIGN_FALLIBLE_BUFFER_STALL", "probe")
        .env("ALIGN_FALLIBLE_BUFFER_SOCKET", &socket)
        .env("ALIGN_FALLIBLE_BUFFER_TEST", &executable)
        .env("PATH", &path);
    let mut owner = spawn(&mut command);
    let pid = i32::try_from(owner.child.as_ref().unwrap().id()).unwrap();
    let (mut connection, _) = loop {
        owner.tick();
        match listener.accept() {
            Ok(connection) => break connection,
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
            Err(error) => panic!("stalled-helper barrier: {error}"),
        }
    };
    // The actual cc_available descendant is now blocked. Exhaust only the work budget,
    // retaining the same five-second cleanup reserve used by normal fixture execution.
    owner.deadline = Instant::now() + Duration::from_secs(5);
    let timed_out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || owner.wait()));
    assert!(
        timed_out.is_err(),
        "stalled helper must hit the local deadline"
    );
    connection.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut byte = [0];
    let read = loop {
        assert!(
            Instant::now() < deadline,
            "stalled descendant retained its socket"
        );
        match connection.read(&mut byte) {
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
            {
                std::thread::sleep(Duration::from_millis(1));
            }
            result => break result.unwrap(),
        }
    };
    assert_eq!(
        read, 0,
        "descendant must release its live socket after group cleanup"
    );
    assert_eq!(
        unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) },
        -1
    );
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ECHILD)
    );
    drop(connection);
    drop(listener);
    drop(stage);
    assert!(
        !path.exists(),
        "parent must remove artifacts after child cleanup"
    );
}
