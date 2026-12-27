//! Plan 280 — named memory, ownership, publication and independent processes.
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
pub fn exercise(name:str) -> Result<(),Error> {
    mut r := acquire(name,true)?
    r = identity(shm.open(name)?)
    if r.len() != 4 || r.generation()? != 0 { return Err(Error.Invalid) }
    if consume(r,true)? != 11 { return Err(Error.Invalid) }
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

fn execute(exe: &Path) {
    let name = format!(
        "align_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    // Running twice with the same name requires the program to unlink it.
    for _ in 0..2 {
        let output = Command::new(exe).arg(&name).output().unwrap();
        assert!(output.status.success(), "{exe:?}: {output:?}");
        assert_eq!(output.stdout, b"pong\n");
    }
}

#[test]
fn cross_process_publication() {
    owned_fixture::run("cross_process_publication", |stage| {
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
        let mir = align_mir::lower_program_checked(&checked.hir, false, Some(&sm)).unwrap();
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
        execute(&binary);

        fs::write(stage.join("helper.align"), HELPER).unwrap();
        let imported = format!(
            "import helper\n{}",
            sample.replace(
                "region.write(0, 0, \"ping\")?",
                "helper.exercise(name)?\n    region.write(0, 0, \"ping\")?"
            )
        );
        assert!(imported.contains("helper.exercise(name)?"));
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
                execute(&stage.join("main"));
            }
        }
    });
}

#[test]
fn malformed_records() {
    let source = r#"import std.shm
fn attach(key:str) -> Result<shm.region,Error> = shm.open(key)
fn read(borrow r:shm.region,out data:slice<u8>) -> Result<i64,Error> = r.read_into(0,data)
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
        let definitions = good.fns.iter().map(|f| f.name.clone()).collect();
        let validate = |program: &align_mir::Program| {
            (
                align_mir::producer::validate_mir_producers(program).is_ok(),
                align_mir::producer::validate_partition_resource_rvalues(program, &definitions)
                    .is_ok(),
            )
        };
        assert_eq!(validate(&good), (true, true));
        for mutation in 0..7 {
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
