//! Plans 280 and 283 — named memory, ownership, publication and independent processes.
#![cfg(unix)]
#[path = "helpers/owned_fixture.rs"]
mod owned_fixture;
use align_mir::{Operand, Rvalue, Stmt, Term};
use align_sema::{Ty, hir, process_live::ProcessLiveKind};
use align_span::SourceMap;
use std::{fs, path::Path, process::Command};

fn check(source: &str, accepted: bool) {
    for per_unit in [false, true] {
        let mut sm = SourceMap::new();
        let diagnostics = if per_unit {
            align_driver::check_per_unit(&mut sm, "main.align", source).diags
        } else {
            align_driver::check(&mut sm, "main.align", source).diags
        };
        assert_eq!(
            !diagnostics.has_errors(),
            accepted,
            "unit={per_unit}: {source}\n{}",
            align_driver::format_diagnostics(&sm, &diagnostics)
        );
    }
}

#[test]
fn formation_and_loans() {
    check("fn bad(r:shm.region) {}\nfn main() {}", false);
    for f in [
        "fn bad(r:shm.region) { _ := r.inspect(0,1) }",
        "fn bad(r:shm.region) { _ := r.edit(0,1,0,3) }",
        "fn bad(r:shm.region, act:fn(borrow mut slice<u8>)->()) { _ := r.edit(0,1,act) }",
        "fn bad(borrow r:shm.region, act:fn(borrow mut slice<u8>)->()) { _ := r.edit(0,1,0,act) }",
        "fn bad(r:shm.region, act:fn(slice<u8>)->()) { _ := r.edit(0,1,0,act) }",
        "fn bad(r:shm.region, act:fn(borrow mut slice<u8>,i64)->i64) { _ := r.inspect(0,1,act) }",
        "fn bad(r:shm.region, act:fn(slice<u8>,i64)->i32) { _ := r.inspect(0,1,act) }",
        "fn leak(b:slice<u8>,g:i64)->slice<u8> = b\nfn bad(r:shm.region) { _ := r.inspect(0,1,leak) }",
        "fn leak(b:slice<u8>,g:i64)->Option<slice<u8>> = Some(b)\nfn bad(r:shm.region) { _ := r.inspect(0,1,leak) }",
        "fn bad(r:shm.region, prior:slice<u8>) { mut saved := prior; action := fn b:slice<u8>,g:i64 { saved = b; g }; _ := r.inspect(0,1,action) }",
        "fn corrupt(b:slice<u8>,g:i64)->i64 { mut t:slice<u32> := b.view_le() else { return 0 }; t[0] = 3; g }\nfn bad(r:shm.region) { _ := r.inspect(0,4,corrupt) }",
        "fn bad(r:shm.region,act:fn(slice<u8>,i64)->i64) { _ := r.inspect(0,1,{ moved := r; act }) }",
        "fn bad(r:shm.region,act:fn(borrow mut slice<u8>)->()) { _ := r.edit(0,1,{ moved := r; 0 },act) }",
        "fn bad(r:shm.region<i64>) {}",
        "fn bad(borrow r:shm.region) -> Result<(),Error> = r.unlink()",
        "fn bad(borrow r:shm.region) -> Result<i64,Error> = r.write(0,0,\"x\")",
        "fn bad(a:array<shm.region>) {}",
        "fn bad(a:array<Option<shm.region>>) {}",
        "fn bad(borrow a:Option<shm.region>) -> i64 = match a { Some(r) => r.len(), None => 0 }",
        "fn bad(r:shm.region) { task_group { spawn(fn { r.len() }); wait() } }",
        "fn bad() { task_group { spawn(fn { shm.open(\"n\") }); wait() } }",
        "fn bad() { mut name := \"old\".clone(); _ := shm.create(name,{ name = \"next\".clone(); 4 }) }",
        "fn bad(r:shm.region) { copy := r; print(r.len()) }",
        "fn bad(r:shm.region,b:slice<u8>) -> Result<i64,Error> = r.read_into(0,b)",
        "fn bad(r:shm.region,borrow mut b:slice<u8>) -> Result<i64,Error> = r.read_into(0,b)",
        "fn bad(r:shm.region,b:slice<u8>) { mut a := b; _ := r.read_into(0,a) }",
        "fn bad(r:shm.region) { b := [0 as u8]; _ := r.read_into(0,b) }",
        "fn bad(r:shm.region) { _ := r.write({ moved := r; 0 },0,\"x\") }",
        "fn bad(r:shm.region) { _ := r.write(0,0,{ moved := r; \"x\" }) }",
        "fn bad(mutated:shm.region) -> Result<(),Error> { mut r := mutated; _ := r.write(0,{ r = shm.open(\"n\")?; 0 },\"x\")?; Ok(()) }",
    ] {
        check(&format!("import std.shm\n{f}\nfn main() {{}}"), false);
    }
    for (view, use_view) in [
        (
            "data[..].as_str() else { return Err(Error.Invalid) }",
            "view.len()",
        ),
        ("codec.open(data[..])?", "view.rows()"),
    ] {
        for (target, accepted) in [("data", false), ("data[0..0]", false), ("other", true)] {
            for offset in ["0", "-1"] {
                let source = format!("import std.shm\nimport core.codec\nfn probe(r:shm.region) -> Result<(),Error> {{
                    mut data := [0 as u8,0 as u8]
                    mut other := [0 as u8,0 as u8]
                    view := {view}
                    _ := r.read_into({offset},{target})
                    print({use_view})
                    Ok(())
                }}\nfn main() {{}}");
                check(&source, accepted);
            }
        }
    }
}

const HELPER: &str = r#"module helper
import std.shm
pub Row { r: shm.region }
pub fn identity<T>(x:T) -> T = x
pub fn acquire(name:str, condition:bool) -> Result<shm.region,Error> {
    r := shm.open(name).map_err(fn e:Error { e })?
    maybe: Option<shm.region> := if condition { Some(identity(r)) } else { None }
    selected := maybe else { return Err(Error.Invalid) }
    owner := loop { break selected }
    Ok(owner)
}
pub fn read(borrow r:shm.region, out dest:slice<u8>) -> Result<i64,Error> = r.read_into(0,dest)
pub fn consume(borrow r:shm.region, early:bool) -> Result<i64,Error> {
    mut bytes := [0 as u8]
    r.read_into({ if early { return Ok(11) }; 0 },bytes)
}
fn joined(bytes:slice<u8>,generation:i64) -> i64 {
    values:slice<u32> := bytes.view_le() else { return -1 }
    task_group {
        probe := spawn(fn { values[0] as i64 })
        wait()
        probe.get() + generation
    }
}
fn inspect(borrow r:shm.region, action:fn(slice<u8>,i64)->i64) -> Result<i64,Error> =
    r.inspect(0,r.len(),action)
fn early_action(borrow r:shm.region, early:bool) -> Result<i64,Error> =
    r.inspect(0,1,{ if early { return Ok(11) }; joined })
fn forbidden(borrow mut bytes:slice<u8>) { bytes[0] = 44 }
fn no_op(borrow mut view:slice<u8>) {
    if view.len() == 0 { return }
    view[0] = 33
}
fn rebind(borrow mut view:slice<u8>) {
    view = view[2..]
    view[0] = 33
}
fn busy(name:str)->i64 {
    peer := shm.open(name) else { return -1 }
    match peer.generation() {
        Ok(_) => 0
        Err(error) => match error { Code(n) => n as i64, _ => -1 }
    }
}
pub fn late(borrow mut r:shm.region,name:str) -> Result<(),Error> {
    nested := fn b:slice<u8>,g:i64 { busy(name) }
    if r.inspect(0,4,nested)? <= 0 { return Err(Error.Invalid) }
    if r.edit(4,0,2,no_op)? != 3 { return Err(Error.Invalid) }
    if r.generation()? != 3 { return Err(Error.Invalid) }
    if r.edit(0,4,3,rebind)? != 4 { return Err(Error.Invalid) }
    verify := fn b:slice<u8>,g:i64 { (b[2] as i64) + g }
    if r.inspect(0,4,verify)? != 37 { return Err(Error.Invalid) }
    Ok(())
}
pub fn exercise(name:str) -> Result<(),Error> {
    mut r := acquire(name,true)?
    r = identity(shm.open(name)?)
    if r.len() != 4 || r.generation()? != 0 { return Err(Error.Invalid) }
    if consume(r,true)? != 11 { return Err(Error.Invalid) }
    if early_action(r,true)? != 11 { return Err(Error.Invalid) }
    if inspect(r,joined)? != 0 { return Err(Error.Invalid) }
    if r.inspect(1,3,joined)? != -1 { return Err(Error.Invalid) }
    match r.edit(0,0,1,forbidden) { Ok(_) => { return Err(Error.Invalid) }, Err(_) => {} }
    match r.edit(4,1,0,forbidden) { Ok(_) => { return Err(Error.Invalid) }, Err(_) => {} }
    bias:i64 := 7
    captured := fn bytes:slice<u8>,g:i64 { bytes.len() + g - bias }
    if r.inspect(4,0,captured)? != -7 { return Err(Error.Invalid) }
    mut data := [0 as u8,0 as u8,0 as u8].to_array()
    mut alias := data[1..3]
    if r.read_into(0,alias)? != 0 { return Err(Error.Invalid) }
    if read(r,data[1..3])? != 0 { return Err(Error.Invalid) }
    match r.write(0,1,"bad") { Ok(_) => { return Err(Error.Invalid) }, Err(_) => {} }
    duplicate := match shm.create(name,4) {
        Err(error) => match error { Code(code) => code > 0, _ => false }
        Ok(_) => false
    }
    invalid := match shm.open("/") {
        Err(error) => match error { Invalid => true, _ => false }
        Ok(_) => false
    }
    if !duplicate || !invalid { return Err(Error.Invalid) }
    mut rows:array_builder<Row> := array_builder(1)
    rows.push(Row { r:r })
    values := rows.build()
    if values.len() != 1 { return Err(Error.Invalid) }
    Ok(())
}
"#;

// Pin the exact incarnation in the process that outlives the fixture deadline.
// Only exclusive creation confers cleanup authority. An open is just a probe.
struct Pin(*mut std::ffi::c_void);

impl Pin {
    fn create(name: &str) -> Self {
        let mut handle = std::ptr::null_mut();
        // SAFETY: the name and writable output are live and disjoint.
        let status = unsafe {
            align_runtime::align_rt_shm_create(
                name.as_ptr(),
                name.len().try_into().unwrap(),
                4,
                &mut handle,
            )
        };
        assert_eq!(status, 0, "create {name}");
        Self(handle)
    }

    fn assert_present(name: &str) {
        let mut handle = std::ptr::null_mut();
        // SAFETY: the name and output are disjoint. Release only this probe's attachment.
        unsafe {
            let status = align_runtime::align_rt_shm_open(
                name.as_ptr(),
                name.len().try_into().unwrap(),
                &mut handle,
            );
            assert_eq!(status, 0, "open {name}");
            align_runtime::align_rt_shm_free(handle);
        }
    }
}

impl Drop for Pin {
    fn drop(&mut self) {
        // SAFETY: this pin still owns its original attachment, even after name reuse.
        unsafe {
            align_runtime::align_rt_shm_unlink(self.0);
            align_runtime::align_rt_shm_free(self.0);
        }
    }
}

fn execute(exe: &Path, name: &str) {
    let output = Command::new(exe).arg(name).output().unwrap();
    assert!(output.status.success(), "{exe:?}: {output:?}");
    assert_eq!(output.stdout, b"pong\n");
}

#[test]
fn cross_process_publication() {
    const TEST: &str = "cross_process_publication";
    const EXCHANGES: usize = 5; // Whole program, cold and warm with and without ThinLTO.
    let child = std::env::var("ALIGN_OWNED_FIXTURE_TEST").as_deref() == Ok(TEST);
    let parent = if child {
        // SAFETY: owned_fixture directly re-executes this test.
        unsafe { libc::getppid() }.cast_unsigned()
    } else {
        std::process::id()
    };
    let names: Vec<_> = (0..=EXCHANGES)
        .map(|index| format!("align_test_{parent}_{index}"))
        .collect();
    let pins = (!child).then(|| names.iter().map(|n| Pin::create(n)).collect::<Vec<_>>());
    owned_fixture::run(TEST, |stage| {
        let sample = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/shared_memory.align"),
        )
        .unwrap();
        let mut sm = SourceMap::new();
        let checked = align_driver::check(&mut sm, "example.align", &sample);
        assert!(
            !checked.diags.has_errors(),
            "{}",
            align_driver::format_diagnostics(&sm, &checked.diags)
        );
        align_mir::lower_program_checked(&checked.hir, false, Some(&sm)).unwrap();
        // Keep the published example checked above. Only the bounded fixture's
        // bootstrap changes so a killed executable cannot orphan a new segment.
        let sample = sample.replace("shm.create(args[1], 4)?", "shm.open(args[1])?");
        assert!(sample.contains("mut region := shm.open(args[1])?"));
        let mut sm = SourceMap::new();
        let checked = align_driver::check(&mut sm, "fixture.align", &sample);
        assert!(
            !checked.diags.has_errors(),
            "{}",
            align_driver::format_diagnostics(&sm, &checked.diags)
        );
        let mir = align_mir::lower_program_checked(&checked.hir, false, Some(&sm)).unwrap();
        // The child receives the mapped window directly. Neither operation
        // stages a byte array or calls a copy transfer under the hood.
        let ir = align_driver::emit_llvm_ir(
            &mir,
            align_driver::BuildTarget::Baseline,
            align_driver::Profile::Release,
            false,
            &[],
            false,
        )
        .unwrap();
        let child = ir
            .split("define ")
            .filter_map(|part| part.split_once("\n}"))
            .find(|(body, _)| body.contains("call i32 @align_rt_shm_inspect("))
            .expect("inspection in the child")
            .0;
        // The callback gets the window as every function gets a view: a pointer, then a length.
        let inspected = child.lines().find(|line| line.contains("%shm.inspect = ")).expect("call of the callback");
        assert_eq!(inspected.matches(", ").count(), 3, "{inspected}");
        assert!(!inspected.contains("{ ptr, i64 }"), "{inspected}");
        assert_eq!(child.matches("call i32 @align_rt_shm_edit(").count(), 1);
        assert_eq!(child.matches("call void @align_rt_shm_finish(").count(), 2);
        for symbol in ["shm_read_into", "shm_write", "alloc"] {
            assert!(!child.contains(&format!("@align_rt_{symbol}(")), "{child}");
        }
        let object = stage.join("sample.o");
        let binary = stage.join("sample");
        align_driver::emit_object_file(
            &mir,
            &object,
            align_driver::BuildTarget::Baseline,
            align_driver::Profile::Release,
            &[],
            false,
        )
        .unwrap();
        align_driver::link_objects(
            &align_driver::CDriver::default(),
            &[&object],
            &binary,
            &mir.link_libs,
            align_driver::Profile::Release,
        )
        .unwrap();
        // A reply against an unpublished region exits before unlink. The outer
        // process must still be able to retire the name after this group exits.
        let early = Command::new(&binary)
            .arg("reply")
            .arg(&names[EXCHANGES])
            .output()
            .unwrap();
        let invalid = i32::try_from(align_sema::ERROR_VARIANT_INVALID + 1).unwrap();
        assert_eq!(early.status.code(), Some(invalid), "{early:?}");
        let mut exchanges = names[..EXCHANGES].iter();
        execute(&binary, exchanges.next().unwrap());

        fs::write(stage.join("helper.align"), HELPER).unwrap();
        let imported = format!(
            "import helper\n{}",
            sample.replace(
                "region.write(0, 0, \"ping\")?",
                "helper.exercise(name)?\n    region.write(0, 0, \"ping\")?"
            )
        );
        let imported = imported.replace(
            "print(message)",
            "print(message)\n  helper.late(region,name)?",
        );
        assert!(
            imported.contains("helper.exercise(name)?")
                && imported.contains("helper.late(region,name)?")
        );
        fs::write(stage.join("main.align"), &imported).unwrap();
        for thin in [false, true] {
            for warm in [false, true] {
                let mut command = Command::new(env!("CARGO_BIN_EXE_alignc"));
                command
                    .current_dir(stage)
                    .env("ALIGNC_CACHE", stage.join("cache"))
                    .args([
                        "build",
                        "main.align",
                        "--cache-stats",
                        "-j",
                        "1",
                        "--profile",
                        "release",
                    ]);
                if thin {
                    command.arg("--thin-lto");
                }
                let output = command.output().unwrap();
                let diagnostics = String::from_utf8_lossy(&output.stderr);
                assert!(output.status.success(), "{diagnostics}");
                if warm {
                    assert!(diagnostics.contains(" hit, 0 miss"), "{diagnostics}");
                }
                execute(&stage.join("main"), exchanges.next().unwrap());
            }
        }
        assert!(exchanges.next().is_none());
    });
    if let Some(mut pins) = pins {
        let early = &names[EXCHANGES];
        Pin::assert_present(early);
        drop(pins.pop().unwrap());
        // Exclusive re-creation proves the parent retired the orphan.
        drop(Pin::create(early));
        for (name, old) in names.iter().zip(pins) {
            // Successful exchanges must have unlinked themselves. Dropping the
            // stale pin must leave this new incarnation available.
            let replacement = Pin::create(name);
            drop(old);
            Pin::assert_present(name);
            drop(replacement);
        }
    }
}

/// Exits share the release of a region (plan 443), also when an earlier part of the function may have
/// released or moved it: in the turn before of a loop, or on one of two paths which meet.
#[test]
fn exits_share_the_release_of_a_region() {
    let shared = "import std.shm\n\
         fn check(n: i64) -> Result<(), Error> = if n > 9 { Err(Error.Invalid) } else { Ok(()) }\n\
         fn discard(r: shm.region) {}\n";
    for (body, gone) in [
        ("mut i := 0\n loop {\n  check(i)?\n  if i == n { break }\n  r := shm.open(name)?\n\
         \x20 if i == 3 { discard(r) }\n  i = i + 1\n }\n return Ok(())", true),
        // A move clears the slot, so that a drop of it does nothing.
        ("r := shm.open(name)?\n if n == 3 { discard(r) }\n check(n)?\n check(n + 1)?\n return Ok(())", false),
        ("mut maybe: Option<shm.region> := None\n if n > 3 { maybe = Some(shm.open(name)?) }\n\
         \x20s := maybe else { check(n)?; return Err(Error.Invalid) }\n check(n + 1)?\n return Ok(())", true),
    ] {
        let source = format!("{shared}fn run(name: str, n: i64) -> Result<(), Error> {{\n {body}\n}}\nfn main() -> Result<(), Error> = run(\"/align-none\", 0)\n");
        check(&source, true);
        let checked = align_driver::check(&mut SourceMap::new(), "main.align", &source);
        let mir = align_driver::lower_to_mir(&checked.hir);
        let drops = mir.fns.iter().find(|function| function.name.as_str() == "run").into_iter().flat_map(|run| &run.blocks).flat_map(|block| &block.stmts);
        assert!(drops.filter(|statement| matches!(statement, Stmt::Drop(_))).count() < 5, "{source}");
        align_mir::producer::validate_mir_producers(&mir).unwrap_or_else(|error| panic!("{error}\n{source}"));
        // On the other edge of the test, where the flag is not set, the region may be gone.
        let mut swapped = mir;
        let run = swapped.fns.iter_mut().find(|function| function.name.as_str() == "run").unwrap();
        let first = |id: u32| matches!(run.blocks[id as usize].stmts.first(), Some(Stmt::Drop(_)));
        // An exit may keep its result on the way to a shared drop.
        let drops: Vec<_> = run.blocks.iter().map(|block| first(block.id) || matches!(block.term, Term::Goto(next) if first(next))).collect();
        assert!(drops.contains(&true), "{source}");
        for block in &mut run.blocks {
            if let Term::Branch(_, yes, no) = &mut block.term
                && drops[*yes as usize]
            {
                std::mem::swap(yes, no);
            }
        }
        assert_eq!(align_mir::producer::validate_mir_producers(&swapped).is_err(), gone, "{source}");
    }
}

#[test]
fn malformed_records() {
    let source = r#"import std.shm
fn attach(key:str) -> Result<shm.region,Error> = shm.open(key)
fn by_reference(borrow key:str) -> Result<shm.region,Error> = shm.open(key)
fn discard(r:shm.region) {}
fn pair(r:shm.region,other:shm.region) -> i64 = r.len()
fn eager(r:shm.region,condition:bool) -> Result<i64,Error> {
    mut bytes := [0 as u8]
    r.read_into(if condition { 0 } else { 1 },bytes)
}
fn saved(key:str) -> Result<i64,Error> {
    carrier := shm.open(key)
    owner := carrier?
    Ok(owner.len())
}
fn branch(key:str, condition:bool) -> Result<i64,Error> {
    carrier := shm.open(key)
    r := if condition { carrier? } else { carrier? }
    Ok(r.len())
}
fn read(borrow r:shm.region,out data:slice<u8>) -> Result<i64,Error> = r.read_into(0,data)
fn scoped(borrow r:shm.region, ok:fn(slice<u8>,i64)->i64, wrong:fn(borrow mut slice<u8>)->()) -> Result<i64,Error> =
    r.inspect(0,4,ok)
fn use_region(key:str,other:bool) -> Result<i64,Error> {
    r := shm.create(key,4)?
    Ok(r.len())
}
fn main() {}
"#;
    let mut sm = SourceMap::new();
    let checked = align_driver::check(&mut sm, "input.align", source);
    assert!(
        !checked.diags.has_errors(),
        "{}",
        align_driver::format_diagnostics(&sm, &checked.diags)
    );
    for per_unit in [false, true] {
        let good = align_mir::lower_program_checked(&checked.hir, per_unit, Some(&sm)).unwrap();
        for change in 0..4 {
            let mut bad = checked.hir.clone();
            let read = bad.fns.iter_mut().find(|f| f.name == "read").unwrap();
            let expr = read.body.value.as_mut().unwrap();
            let hir::ExprKind::ProcessLive { kind, args } = &mut expr.kind else {
                panic!("read");
            };
            match change {
                0 => args.clear(),
                1 => *kind = ProcessLiveKind::ShmWrite,
                2 => read.param_modes[1] = align_ast::ParamMode::Borrow,
                _ => expr.ty = Ty::Bool,
            }
            assert!(align_mir::lower_program_checked(&bad, per_unit, Some(&sm)).is_err());
        }
        let mut bad = checked.hir.clone();
        let scoped = bad.fns.iter_mut().find(|f| f.name == "scoped").unwrap();
        let call = scoped.body.value.as_mut().unwrap();
        let hir::ExprKind::ProcessLive { args, .. } = &mut call.kind else {
            panic!("scoped")
        };
        let wrong = scoped.params[2];
        args[3].kind = hir::ExprKind::Local(wrong);
        args[3].ty = scoped.locals[wrong as usize].ty;
        assert!(align_mir::lower_program_checked(&bad, per_unit, Some(&sm)).is_err());
        let definitions = good.fns.iter().map(|f| f.name.clone()).collect();
        let validate = |program: &align_mir::Program| {
            (
                align_mir::producer::validate_mir_producers(program).is_ok(),
                align_mir::producer::validate_partition_resource_rvalues(program, &definitions)
                    .is_ok(),
            )
        };
        assert_eq!(validate(&good), (true, true));
        let mut forwarded = good.clone();
        let read = forwarded
            .fns
            .iter_mut()
            .find(|f| f.name.as_str() == "read")
            .unwrap();
        let dest = read
            .blocks
            .iter_mut()
            .flat_map(|block| &mut block.stmts)
            .find_map(|statement| {
                if let Stmt::Let(
                    _,
                    Rvalue::ProcessLive {
                        kind: ProcessLiveKind::ShmReadInto,
                        args,
                        ..
                    },
                ) = statement
                {
                    return args.get_mut(2);
                }
                None
            })
            .unwrap();
        *dest = Operand::Arg(1);
        assert_eq!(validate(&forwarded), (true, true), "native Out slice");
        for defect in [
            "project without tag",
            "raw receiver",
            "aliased raw receiver",
            "raw text",
            "retired receiver",
            "replaced receiver",
            "consumed alias",
            "dropped alias",
            "duplicate extraction",
            "duplicate via alias",
            "whole transfer",
            "whole drop",
            "retired on one branch",
            "cleanup before extraction",
            "guard before constructor",
            "late native input",
        ] {
            let mut bad = good.clone();
            mutate_ownership(&mut bad, defect);
            assert_eq!(
                validate(&bad),
                (false, false),
                "{defect}, per_unit={per_unit}"
            );
        }
        for mutation in 0..10 {
            let mut bad = good.clone();
            let mut changed = false;
            for function in &mut bad.fns {
                for block in &mut function.blocks {
                    if block.stmts.iter().any(|statement| {
                        matches!(
                            statement,
                            Stmt::Let(
                                _,
                                Rvalue::ProcessLive {
                                    kind: ProcessLiveKind::ShmCreate,
                                    ..
                                }
                            )
                        )
                    }) {
                        let Term::Branch(guard, yes, no) = &mut block.term else {
                            panic!("guard");
                        };
                        match mutation {
                            0 => block.term = Term::Goto(*yes),
                            1 => std::mem::swap(yes, no),
                            2 => *no = *yes,
                            3 => *guard = Operand::Arg(1),
                            _ => continue,
                        }
                        changed = true;
                    }
                    for statement in &mut block.stmts {
                        let Stmt::Let(_, Rvalue::ProcessLive { kind, args, out }) = statement
                        else {
                            continue;
                        };
                        match (mutation, *kind) {
                            (4, ProcessLiveKind::ShmOpen) => *out = Some(0),
                            (5, ProcessLiveKind::ShmReadInto) => {
                                function.param_modes[1] = align_ast::ParamMode::Borrow
                            }
                            (6, ProcessLiveKind::ShmOpen) => args.clear(),
                            (7, ProcessLiveKind::ShmInspect) => args[3] = Operand::Arg(2),
                            (8, ProcessLiveKind::ShmInspect) => *out = None,
                            (9, ProcessLiveKind::ShmInspect) => *kind = ProcessLiveKind::ShmEdit,
                            _ => continue,
                        }
                        changed = true;
                    }
                }
            }
            assert!(changed);
            assert_eq!(validate(&bad), (false, false), "mutation {mutation}");
        }
    }
}

// Keep all added SSA definitions unique. The negative controls distinguish
// lifetime, representation and dominance failures from duplicate definitions.
fn mutate_ownership(program: &mut align_mir::Program, defect: &str) {
    use align_mir::{BorrowedPlace, DirectCall};
    use align_sema::process_live::ProcessLiveKind::*;
    let target = match defect {
        "retired on one branch" => "eager",
        "raw text" => "by_reference",
        "raw receiver" | "aliased raw receiver" => "read",
        "project without tag" | "cleanup before extraction" => "saved",
        "retired receiver" | "replaced receiver" | "consumed alias" | "dropped alias"
        | "late native input" => "pair",
        _ => "use_region",
    };
    let discard = program
        .fns
        .iter()
        .find(|f| f.name.as_str() == "discard")
        .unwrap()
        .name
        .clone();
    let f = program
        .fns
        .iter_mut()
        .find(|f| f.name.as_str() == target)
        .unwrap();
    if defect == "retired on one branch" {
        let Term::Branch(_, yes, _) = &f.blocks[f.entry as usize].term else {
            panic!("eager argument branch")
        };
        let yes = *yes as usize;
        let arm = &mut f.blocks[yes];
        arm.stmts.push(Stmt::Drop(f.params[0]));
        if !arm.stmt_lines.is_empty() {
            arm.stmt_lines.push((0, 0));
        }
        return;
    }
    let original_types = f.value_tys.clone();
    let mut fresh = |ty| {
        let id = u32::try_from(f.value_tys.len()).unwrap();
        f.value_tys.push(ty);
        id
    };
    for block in &mut f.blocks {
        let statements = &mut block.stmts;
        match defect {
            "raw text" | "raw receiver" | "aliased raw receiver" => {
                let Some(index) = statements
                    .iter()
                    .position(|s| matches!(s, Stmt::Let(_, Rvalue::ProcessLive { .. })))
                else {
                    continue;
                };
                let Stmt::Let(_, Rvalue::ProcessLive { args, .. }) = &mut statements[index] else {
                    unreachable!()
                };
                if defect == "aliased raw receiver" {
                    let alias = fresh(Ty::ShmRegion);
                    args[0] = Operand::Value(alias);
                    statements.insert(index, Stmt::Let(alias, Rvalue::Use(Operand::Arg(0))));
                } else {
                    args[0] = Operand::Arg(0);
                }
            }
            "project without tag" => {
                let Some((index, slot)) =
                    statements.iter().enumerate().find_map(|(i, s)| match s {
                        Stmt::Store(slot, _)
                            if matches!(f.slots[*slot as usize], Ty::Result(..)) =>
                        {
                            Some((i, *slot))
                        }
                        _ => None,
                    })
                else {
                    continue;
                };
                let read = fresh(Ty::Int(align_sema::IntTy {
                    signed: true,
                    bits: 64,
                }));
                statements.insert(
                    index + 1,
                    Stmt::Let(
                        read,
                        Rvalue::ProcessLive {
                            kind: ShmLen,
                            args: vec![Operand::BorrowedPlace(Box::new(BorrowedPlace {
                                slot,
                                path: vec![hir::BorrowedPathSegment::ResultOk],
                                ty: Ty::ShmRegion,
                                cleanup: None,
                            }))],
                            out: None,
                        },
                    ),
                );
            }
            "guard before constructor" => {
                let Some(ctor) = statements.iter().position(|s| {
                    matches!(
                        s,
                        Stmt::Let(
                            _,
                            Rvalue::ProcessLive {
                                kind: ShmCreate,
                                ..
                            }
                        )
                    )
                }) else {
                    continue;
                };
                let test = statements
                    .iter()
                    .position(|s| matches!(s, Stmt::Let(_, Rvalue::ResultIsOk(_))))
                    .unwrap();
                statements.swap(ctor, test);
            }
            "duplicate extraction"
            | "duplicate via alias"
            | "whole transfer"
            | "whole drop"
            | "cleanup before extraction" => {
                let Some((index, input)) =
                    statements.iter().enumerate().find_map(|(i, s)| match s {
                        Stmt::Let(_, Rvalue::ResultUnwrapOk(input)) => Some((i, input.clone())),
                        _ => None,
                    })
                else {
                    continue;
                };
                match defect {
                    "duplicate extraction" => {
                        statements.insert(
                            index,
                            Stmt::Let(fresh(Ty::ShmRegion), Rvalue::ResultUnwrapOk(input)),
                        );
                    }
                    "duplicate via alias" => {
                        let alias = fresh(Ty::ShmRegion);
                        let Stmt::Let(owner, _) = &statements[index] else {
                            unreachable!()
                        };
                        let source = Operand::Value(*owner);
                        statements.insert(index + 1, Stmt::Let(alias, Rvalue::Use(source)));
                        statements.insert(index + 2, Stmt::DropValue(Operand::Value(alias)));
                    }
                    "whole transfer" => {
                        let slot = u32::try_from(f.slots.len()).unwrap();
                        let Operand::Value(value) = &input else {
                            panic!("result value")
                        };
                        f.slots.push(original_types[*value as usize]);
                        f.slot_align.push(None);
                        statements.insert(index, Stmt::Store(slot, input));
                    }
                    "whole drop" => statements.insert(index, Stmt::DropValue(input)),
                    _ => {
                        let slot = f
                            .slots
                            .iter()
                            .position(|ty| matches!(ty, Ty::Result(..)))
                            .unwrap();
                        statements.insert(index, Stmt::Drop(u32::try_from(slot).unwrap()));
                    }
                }
            }
            _ => {
                let Some((index, receiver)) =
                    statements.iter().enumerate().find_map(|(i, s)| match s {
                        Stmt::Let(
                            _,
                            Rvalue::ProcessLive {
                                kind: ShmLen, args, ..
                            },
                        ) => Some((i, args[0].clone())),
                        _ => None,
                    })
                else {
                    continue;
                };
                let slot = f.params[0];
                match defect {
                    "retired receiver" => statements.insert(index, Stmt::Drop(slot)),
                    "replaced receiver" => {
                        let next = fresh(Ty::ShmRegion);
                        statements.insert(index, Stmt::Let(next, Rvalue::Load(f.params[1])));
                        statements.insert(index + 1, Stmt::Store(slot, Operand::Value(next)));
                    }
                    "late native input" => {
                        let load = statements
                            .iter()
                            .position(|s| {
                                matches!(s,
                            Stmt::Let(_, Rvalue::Load(source)) if *source == slot)
                            })
                            .unwrap();
                        statements.swap(index, load);
                    }
                    "consumed alias" | "dropped alias" => {
                        let alias = fresh(Ty::ShmRegion);
                        statements.insert(index, Stmt::Let(alias, Rvalue::Use(receiver)));
                        let action = if defect == "consumed alias" {
                            Stmt::Let(
                                fresh(Ty::Unit),
                                Rvalue::Call(
                                    DirectCall::Program(discard),
                                    vec![Operand::Value(alias)],
                                ),
                            )
                        } else {
                            Stmt::DropValue(Operand::Value(alias))
                        };
                        statements.insert(index + 1, action);
                    }
                    _ => panic!("unknown defect {defect}"),
                }
            }
        }
        if !block.stmt_lines.is_empty() {
            block.stmt_lines.resize(statements.len(), (0, 0));
        }
        return;
    }
    panic!("missing witness for {defect}");
}
