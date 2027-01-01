//! Request148: complete local inline storage supports the ordinary borrow modes.
#![cfg(unix)]
#[path = "helpers/owned_fixture.rs"]
mod owned_fixture;
use align_driver::{BuildTarget, Profile, build_per_unit, check, lower_to_mir};
use align_span::SourceMap;
use std::path::Path;

fn checked(source: &str) -> align_mir::Program {
    let mut sources = SourceMap::new();
    let checked = check(&mut sources, "fixed-scalar-borrow.align", source);
    assert!(
        !checked.diags.has_errors(),
        "{}",
        align_driver::format_diagnostics(&sources, &checked.diags)
    );
    lower_to_mir(&checked.hir)
}

fn certify(program: &align_mir::Program, valid: bool, label: &str) {
    let result = align_mir::producer::validate_mir_producers(program);
    assert_eq!(result.is_ok(), valid, "{label}: {result:?}");
    let defined = program
        .fns
        .iter()
        .map(|function| function.name.clone())
        .collect();
    let result = align_mir::producer::validate_partition_resource_rvalues(program, &defined);
    assert_eq!(result.is_ok(), valid, "{label}/partition: {result:?}");
}

#[test]
fn plain_fixed_array_borrow_producer_matrix() {
    for (ty, first, second) in [
        ("i8", "1 as i8", "2 as i8"),
        ("u64", "1 as u64", "2 as u64"),
        ("i64", "1", "2"),
        ("f32", "1.0 as f32", "2.0 as f32"),
        ("f64", "1.0", "2.0"),
        ("bool", "true", "false"),
        ("char", "'a'", "'b'"),
    ] {
        for length in [0, 1, 4, 37] {
            let elements = vec![first; length].join(", ");
            let mutation = if length == 0 {
                String::new()
            } else {
                format!("values[0] = {second}")
            };
            let source = format!(
                "fn inspect(borrow values: [{ty}; {length}]) -> i64 = values.len()\n\
                 fn change(borrow mut values: [{ty}; {length}]) {{ {mutation} }}\n\
                 fn main() {{\n\
                   pooled: [{ty}; {length}] := [{elements}]\n\
                   print(inspect(pooled))\n\
                   mut values: [{ty}; {length}] := [{elements}]\n\
                   change(values)\n\
                   change(values)\n\
                   print(inspect(values))\n\
                 }}\n"
            );
            certify(&checked(&source), true, &format!("{ty}/{length}"));
        }
    }
}

const MODEL: &str = r#"module model
pub Table { values: [i64; 4] }
pub fn mark(borrow mut values: [i64; 4]) { values[0] = values[0] + 1 }
pub fn inspect(borrow values: [i64; 4]) -> i64 = values[0]
pub fn forward(borrow mut values: [i64; 4]) { mark(values) }
pub fn generic<T>(borrow mut values: [i64; 4], marker: T) { mark(values) }
pub fn copied(values: [i64; 4]) -> [i64; 4] = values
fn guard(fail: bool) -> Result<(), i64> { if fail { return Err(7) }; return Ok(()) }
fn error(value: i64) -> i64 = value
pub fn fallible(borrow mut values: [i64; 4], fail: bool) -> Result<i64, i64> {
  mark(values)
  guard(fail).map_err(error)?
  mark(values)
  return Ok(values[0])
}
pub fn label(borrow mut values: [i64; 4]) -> string { mark(values); return "owned".clone() }
pub fn empty(borrow mut values: [i64; 0]) -> i64 = values.len()
"#;

#[test]
fn fixed_scalar_borrow_keeps_inline_storage() {
    let program = checked(
        "fn mark(borrow mut values: [i64; 4]) { values[0] = 1 }\n\
         fn main() -> i32 { mut values := [0, 0, 0, 0]; mark(values); return values[0] as i32 }",
    );
    let llvm = align_driver::emit_llvm_ir(
        &program,
        BuildTarget::Baseline,
        Profile::Release,
        false,
        &[],
        false,
    )
    .unwrap();
    assert!(llvm.contains("alloca [4 x i64]"), "{llvm}");
    for symbol in [
        "align_rt_alloc",
        "align_rt_free",
        "align_rt_array_builder_push",
    ] {
        assert!(
            !llvm
                .lines()
                .any(|line| line.contains("call ") && line.contains(symbol)),
            "unexpected call to {symbol}: {llvm}"
        );
    }
}

#[test]
fn fixed_scalar_construction_preserves_pooling_and_alignment() {
    use align_mir::{Rvalue, Stmt};
    let elements = (0..37)
        .map(|index| index.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let program = checked(&format!(
        "fn inspect(borrow values: [i64; 37]) -> i64 = values[0]\n\
         fn pooled() -> i64 {{ values := [{elements}]; return inspect(values) }}\n\
         fn aligned() -> i64 {{ align(64) values := [{elements}]; return inspect(values) }}\n\
         fn main() {{ print(pooled()); print(aligned()) }}"
    ));
    certify(&program, true, "pooling and alignment");
    let pooled = program
        .fns
        .iter()
        .find(|function| function.name.as_str() == "pooled")
        .unwrap();
    assert_eq!(
        pooled
            .blocks
            .iter()
            .flat_map(|block| &block.stmts)
            .filter(|statement| matches!(statement, Stmt::StoreConstArray { .. }))
            .count(),
        1
    );
    let aligned = program
        .fns
        .iter()
        .find(|function| function.name.as_str() == "aligned")
        .unwrap();
    let destination = aligned
        .slot_align
        .iter()
        .position(|alignment| *alignment == Some(64))
        .unwrap();
    assert!(aligned.blocks.iter().flat_map(|block| &block.stmts).any(
        |statement| matches!(statement, Stmt::Store(slot, _) if *slot as usize == destination)
    ));
    assert!(aligned.blocks.iter().flat_map(|block| &block.stmts)
        .any(|statement| matches!(statement, Stmt::Let(_, Rvalue::Load(slot)) if *slot as usize != destination)));
    let raw = align_driver::emit_llvm_ir(
        &program,
        BuildTarget::Baseline,
        Profile::Release,
        false,
        &[],
        false,
    )
    .unwrap();
    assert!(raw.contains("alloca [37 x i64], align 64"), "{raw}");
    let optimized = align_driver::emit_llvm_ir(
        &program,
        BuildTarget::Baseline,
        Profile::Release,
        true,
        &[],
        false,
    )
    .unwrap();
    assert!(
        !optimized
            .lines()
            .any(|line| line.contains("call ") && line.contains("llvm.memcpy")),
        "qualified constant initializations retain no runtime copy: {optimized}"
    );
}

const MAIN: &str = r#"module main
import model
fn computed() -> i64 = 1
Owned { label: string, values: [i64; 4] }
fn affine(count: i64) -> i64 {
  mut values := [0, 0, 0, 0]
  mut at := 0
  loop { if at >= count { break }; values[at] = at; at = at + 1 }
  copied := model.copied(values)
  return model.inspect(values) + copied[1] + values[2] + values[3]
}
fn owned_sibling() -> i64 {
  mut values := [1, 2, 3, 4]
  model.mark(values)
  stored := Owned { label: "owned".clone(), values: values }
  return stored.values[0] + stored.label.len()
}
fn terminating(stop: bool) -> i64 {
  mut values := [{ if stop { return 17 }; 1 }, 2, 3, 4]
  model.mark(values)
  return values[0]
}
fn choice(flag: bool) -> i64 {
  first := [1, 2, 3, 4]
  second := [5, 6, 7, 8]
  mut values := if flag { first } else { second }
  model.mark(values)
  return values[0]
}
fn exercise(iterations: i64, early: bool) -> i64 {
  mut values := [computed(), 2, 3, 4]
  values[1] = 12
  model.mark(values)
  model.forward(values)
  model.generic(values, true)
  copy := model.copied(values)
  stored := model.Table { values: values }
  mut at := 0
  loop {
    if at == iterations { break }
    model.mark(values)
    values[2] = at
    at = at + 1
  }
  if model.inspect(copy) != 4 || stored.values[0] != 4 || values[1] != 12 { return -1 }
  if early { return model.inspect(values) }
  model.mark(values)
  return model.inspect(values)
}
fn main() -> i32 {
  if choice(true) != 2 || choice(false) != 6 { return 10 }
  if owned_sibling() != 7 || affine(4) != 6 || terminating(true) != 17 || terminating(false) != 2 { return 11 }
  if exercise(0, true) != 4 || exercise(1, false) != 6 || exercise(3, true) != 7 { return 1 }
  mut values := [computed(), 2, 3, 4]
  match model.fallible(values, true) { Err(error) => { if error != 7 { return 2 } } Ok(value) => { return 3 } }
  if values[0] != 2 { return 4 }
  answer := model.fallible(values, false) else { -1 }
  if answer != 4 { return 5 }
  label := model.label(values)
  if label.len() != 5 || values[0] != 5 { return 6 }
  mut table := model.Table { values: [7, 2, 3, 4] }
  model.mark(table.values)
  if table.values[0] != 8 { return 7 }
  values = if answer == 4 { model.copied(table.values) } else { model.copied(values) }
  values[3] = 11
  model.mark(values)
  if values[0] != 9 || values[3] != 11 { return 8 }
  mut empty: [i64; 0] := []
  if model.empty(empty) != 0 || model.empty(empty) != 0 { return 9 }
  return 0
}
"#;

fn execute_output(
    stage: &Path,
    programs: &[align_mir::Program],
    label: &str,
) -> std::process::Output {
    let mut objects = Vec::new();
    let mut libraries = Vec::new();
    for (index, program) in programs.iter().enumerate() {
        let object = stage.join(format!("{label}-{index}.o"));
        align_driver::emit_object_file(
            program,
            &object,
            BuildTarget::Baseline,
            Profile::Release,
            &[],
            false,
        )
        .unwrap_or_else(|error| {
            panic!(
                "{label}: {error}\n{}",
                align_mir::print::program_to_string(program)
            )
        });
        objects.push(object);
        for library in &program.link_libs {
            if !libraries.contains(library) {
                libraries.push(library.clone());
            }
        }
    }
    let binary = stage.join(label);
    align_driver::link_objects(
        &align_driver::CDriver::default(),
        &objects
            .iter()
            .map(|path| path.as_path())
            .collect::<Vec<_>>(),
        &binary,
        &libraries,
        Profile::Release,
    )
    .unwrap();
    // owned_fixture owns the complete compile/link/run process group and deadline.
    std::process::Command::new(binary).output().unwrap()
}

fn execute(stage: &Path, programs: &[align_mir::Program], label: &str) {
    let result = execute_output(stage, programs, label);
    assert!(
        result.status.success() && result.stdout.is_empty() && result.stderr.is_empty(),
        "{label}: {result:?}"
    );
}

#[test]
fn imported_fixed_scalar_borrows_execute_and_replay() {
    owned_fixture::run(
        "imported_fixed_scalar_borrows_execute_and_replay",
        |stage| {
            std::fs::write(stage.join("model.align"), MODEL).unwrap();
            let entry = stage.join("main.align");
            std::fs::write(&entry, MAIN).unwrap();
            let entry = entry.to_str().unwrap();
            let mut sources = SourceMap::new();
            let checked = check(&mut sources, entry, MAIN);
            assert!(
                !checked.diags.has_errors(),
                "{}",
                align_driver::format_diagnostics(&sources, &checked.diags)
            );
            let whole = lower_to_mir(&checked.hir);
            assert!(
                whole
                    .loop_facts
                    .iter()
                    .any(|function| function.function == "affine"
                        && function.loops.iter().any(|decision| matches!(
                            decision,
                            align_mir::loop_facts::LoopDecision::Versioned { .. }
                        ))),
                "affine mutation must exercise the optimized fast loop: {:?}",
                whole.loop_facts
            );
            execute(stage, &[whole], "whole");
            let mut sources = SourceMap::new();
            let built = build_per_unit(&mut sources, entry, MAIN);
            assert!(
                !built.diags.has_errors(),
                "{}",
                align_driver::format_diagnostics(&sources, &built.diags)
            );
            execute(
                stage,
                &built
                    .units
                    .into_iter()
                    .map(|unit| unit.mir)
                    .collect::<Vec<_>>(),
                "units",
            );
            let context = align_driver::CacheContext::at(stage.join("cache"));
            let mut first = Vec::new();
            for round in 0..2 {
                let mut sources = SourceMap::new();
                let mut built = align_driver::build_package(
                    &mut sources,
                    entry,
                    MAIN,
                    &context,
                    align_driver::UnitReuse::Allowed,
                );
                assert!(
                    !built.diags.has_errors(),
                    "{}",
                    align_driver::format_diagnostics(&sources, &built.diags)
                );
                assert_eq!(built.units.len(), 2);
                assert!(
                    built
                        .units
                        .iter()
                        .all(|unit| unit.frontend.as_ref().unwrap().hit == (round == 1))
                );
                let programs = (0..built.units.len())
                    .map(|i| built.materialize(i).unwrap().clone())
                    .collect::<Vec<_>>();
                let snapshot = programs
                    .iter()
                    .map(align_mir::print::program_to_string)
                    .collect::<Vec<_>>();
                if round == 0 {
                    first = snapshot;
                } else {
                    assert_eq!(first, snapshot);
                    execute(stage, &programs, "replay");
                }
            }
        },
    );
}

#[test]
fn fixed_scalar_borrows_reject_incomplete_or_forged_storage() {
    use align_mir::{Const, ConstElem, Operand, Rvalue, Stmt};
    use align_sema::{IntTy, Scalar, Ty};
    let i64_ty = Ty::Int(IntTy {
        bits: 64,
        signed: true,
    });
    let source = "fn touch(borrow mut values: [i64; 2]) { values[0] = 9 }\n\
        fn exercise(n: i64, flag: bool) { mut values := [n, 7]; touch(values); if flag { print(1) } else { print(2) } }\n\
        fn main() {}\n";
    let original = checked(source);
    certify(&original, true, "original indexed initialization");
    for mutation in 0..15 {
        let mut program = original.clone();
        let function = program
            .fns
            .iter_mut()
            .find(|function| function.name.as_str() == "exercise")
            .unwrap();
        let block = function
            .blocks
            .iter()
            .position(|block| {
                block
                    .stmts
                    .iter()
                    .any(|statement| matches!(statement, Stmt::StoreIndex(..)))
            })
            .unwrap();
        let stores = function.blocks[block]
            .stmts
            .iter()
            .enumerate()
            .filter_map(|(index, statement)| {
                matches!(statement, Stmt::StoreIndex(..)).then_some(index)
            })
            .collect::<Vec<_>>();
        let Stmt::StoreIndex(slot, _, _) = function.blocks[block].stmts[stores[0]] else {
            unreachable!()
        };
        let (call_position, call_value) = function.blocks[block]
            .stmts
            .iter()
            .enumerate()
            .find_map(|(index, statement)| match statement {
                Stmt::Let(value, Rvalue::Call(_, _)) => Some((index, *value)),
                _ => None,
            })
            .unwrap();
        match mutation {
            0 => {
                function.blocks[block].stmts.remove(stores[0]);
            }
            1..=3 => {
                let Stmt::StoreIndex(_, index, value) =
                    &mut function.blocks[block].stmts[stores[0]]
                else {
                    unreachable!()
                };
                match mutation {
                    1 => *index = Operand::Const(Const::Int(1, i64_ty)),
                    2 => *index = Operand::Const(Const::Int(2, i64_ty)),
                    3 => *value = Operand::Const(Const::Bool(true)),
                    _ => unreachable!(),
                }
            }
            4 => {
                let store = function.blocks[block].stmts.remove(stores[0]);
                function.blocks[block].stmts.insert(call_position, store);
            }
            5 => {
                let store = function.blocks[block].stmts.remove(stores[0]);
                let other = (block + 1) % function.blocks.len();
                function.blocks[other].stmts.insert(0, store);
            }
            6 => {
                let call = function.blocks[block].stmts[call_position].clone();
                function.blocks[block].stmts.push(call);
            }
            7 | 8 => {
                let Stmt::Let(_, Rvalue::Call(_, args)) =
                    &mut function.blocks[block].stmts[call_position]
                else {
                    unreachable!()
                };
                let Operand::BorrowedPlace(place) = &mut args[0] else {
                    unreachable!()
                };
                if mutation == 7 {
                    place.ty = Ty::Array(
                        Scalar::Int(IntTy {
                            bits: 64,
                            signed: true,
                        }),
                        3,
                    );
                } else {
                    place.slot = u32::MAX;
                }
            }
            9 => {
                function.blocks[block].stmts.retain(
                    |statement| !matches!(statement, Stmt::StoreIndex(s, ..) if *s == slot),
                );
                let value = u32::try_from(function.value_tys.len()).unwrap();
                function.value_tys.push(function.slots[slot as usize]);
                function.blocks[block]
                    .stmts
                    .insert(0, Stmt::Let(value, Rvalue::Load(slot)));
                function.blocks[block]
                    .stmts
                    .insert(1, Stmt::Store(slot, Operand::Value(value)));
            }
            10..=13 => {
                function.blocks[block].stmts.retain(
                    |statement| !matches!(statement, Stmt::StoreIndex(s, ..) if *s == slot),
                );
                let (elems, elem) = match mutation {
                    10 => (vec![ConstElem::Int(1)], i64_ty),
                    11 => (vec![ConstElem::Int(1), ConstElem::Bool(false)], i64_ty),
                    12 => (vec![ConstElem::Int(1), ConstElem::Int(7)], Ty::Bool),
                    13 => (vec![ConstElem::Int(1), ConstElem::Int(7)], i64_ty),
                    _ => unreachable!(),
                };
                let position = if mutation == 13 {
                    function.blocks[block].stmts.iter().position(|statement| matches!(statement, Stmt::Let(value, _) if *value == call_value)).unwrap() + 1
                } else {
                    stores[0]
                };
                function.blocks[block]
                    .stmts
                    .insert(position, Stmt::StoreConstArray { slot, elems, elem });
            }
            14 => {
                function.param_modes[0] = align_ast::ParamMode::Out;
            }
            _ => unreachable!(),
        }
        certify(&program, false, &format!("mutation {mutation}"));
        assert!(
            align_driver::emit_llvm_ir(
                &program,
                BuildTarget::Baseline,
                Profile::Dev,
                false,
                &[],
                false
            )
            .is_err(),
            "codegen accepted mutation {mutation}"
        );
    }
    for length in [0, 2] {
        let values = if length == 0 { "" } else { "1, 2" };
        let source = format!(
            "fn touch(borrow mut values: [i64; {length}]) {{ print(values.len()) }}\n\
            fn forward(borrow mut values: [i64; {length}]) {{ touch(values) }}\n\
            fn main() {{ mut values: [i64; {length}] := [{values}]; forward(values) }}\n"
        );
        let program = checked(&source);
        certify(&program, true, "parameter forwarding");
        for mode in [align_ast::ParamMode::Borrow, align_ast::ParamMode::Out] {
            let mut bad = program.clone();
            bad.fns
                .iter_mut()
                .find(|function| function.name.as_str() == "forward")
                .unwrap()
                .param_modes[0] = mode;
            certify(&bad, false, &format!("{length}/{mode:?}"));
        }
        if length == 0 {
            for (name, mut statement, valid) in [
                (
                    "exact empty bulk",
                    Stmt::StoreConstArray {
                        slot: 0,
                        elems: vec![],
                        elem: i64_ty,
                    },
                    true,
                ),
                (
                    "mistyped empty bulk",
                    Stmt::StoreConstArray {
                        slot: 0,
                        elems: vec![],
                        elem: Ty::Bool,
                    },
                    false,
                ),
                (
                    "nonempty bulk",
                    Stmt::StoreConstArray {
                        slot: 0,
                        elems: vec![ConstElem::Int(1)],
                        elem: i64_ty,
                    },
                    false,
                ),
                (
                    "empty indexed write",
                    Stmt::StoreIndex(
                        0,
                        Operand::Const(Const::Int(0, i64_ty)),
                        Operand::Const(Const::Int(1, i64_ty)),
                    ),
                    false,
                ),
            ] {
                let mut modified = program.clone();
                let function = modified
                    .fns
                    .iter_mut()
                    .find(|function| function.name.as_str() == "main")
                    .unwrap();
                let construction = function
                    .blocks
                    .iter()
                    .flat_map(|block| &block.stmts)
                    .find_map(|statement| match statement {
                        Stmt::Let(_, Rvalue::Load(slot))
                            if matches!(function.slots[*slot as usize], Ty::Array(_, 0)) =>
                        {
                            Some(*slot)
                        }
                        _ => None,
                    })
                    .unwrap();
                match &mut statement {
                    Stmt::StoreConstArray { slot, .. } | Stmt::StoreIndex(slot, ..) => {
                        *slot = construction
                    }
                    _ => unreachable!(),
                }
                function.blocks[0].stmts.insert(0, statement);
                certify(&modified, valid, name);
                assert_eq!(
                    align_driver::emit_llvm_ir(
                        &modified,
                        BuildTarget::Baseline,
                        Profile::Dev,
                        false,
                        &[],
                        false
                    )
                    .is_ok(),
                    valid,
                    "{name}/codegen"
                );
            }
            let mut bad = program;
            let function = bad
                .fns
                .iter_mut()
                .find(|function| function.name.as_str() == "main")
                .unwrap();
            let slot = function
                .slots
                .iter()
                .position(|ty| matches!(ty, Ty::Array(_, 0)))
                .unwrap();
            // Remove the valid canonical publication so this is truly ungrounded.
            for block in &mut function.blocks {
                block.stmts.retain(|statement| !matches!(statement, Stmt::Store(destination, _) if *destination as usize == slot));
            }
            let value = u32::try_from(function.value_tys.len()).unwrap();
            function.value_tys.push(function.slots[slot]);
            function.blocks[0].stmts.insert(
                0,
                Stmt::Let(value, Rvalue::Load(u32::try_from(slot).unwrap())),
            );
            function.blocks[0].stmts.insert(
                1,
                Stmt::Store(u32::try_from(slot).unwrap(), Operand::Value(value)),
            );
            certify(&bad, false, "empty root-store cycle");
        }
    }
    let joined = checked(
        "fn touch(borrow mut values: [i64; 2]) { values[0] = 9 }\n\
        fn exercise(flag: bool) { first := [1, 2]; second := [3, 4]; mut values := if flag { first } else { second }; touch(values) }\nfn main() {}\n",
    );
    certify(&joined, true, "both branches initialize");
    let mut missing = joined.clone();
    let function = missing
        .fns
        .iter_mut()
        .find(|function| function.name.as_str() == "exercise")
        .unwrap();
    let mut stores = Vec::new();
    for block in &function.blocks {
        for statement in &block.stmts {
            if let Stmt::Store(slot, _) = statement
                && matches!(function.slots.get(*slot as usize), Some(Ty::Array(_, 2)))
            {
                stores.push((block.id, *slot));
            }
        }
    }
    let (block, slot) = stores
        .iter()
        .find(|(_, slot)| stores.iter().filter(|(_, other)| slot == other).count() == 2)
        .copied()
        .unwrap();
    function.blocks[block as usize].stmts.retain(
        |statement| !matches!(statement, Stmt::Store(destination, _) if *destination == slot),
    );
    certify(&missing, false, "one branch omits initialization");
}

#[test]
fn fixed_scalar_construction_rejects_extra_writers_and_unselected_payloads() {
    use align_mir::{Const, ConstElem, Operand, Rvalue, Stmt};
    use align_sema::{IntTy, Ty};
    let integer = Ty::Int(IntTy {
        bits: 64,
        signed: true,
    });
    for (name, declaration, result, publication) in [
        (
            "borrow",
            "fn inspect(borrow values: [i64; 2]) -> i64 = values[0]",
            "i64",
            "inspect(values)",
        ),
        (
            "buffer-sibling",
            "Value { bytes: buffer, counts: [i64; 2] }",
            "Value",
            "Value { bytes: buffer.filled(8, 0 as u8), counts: values }",
        ),
        (
            "string-sibling",
            "Value { text: string, counts: [i64; 2] }",
            "Value",
            "Value { text: \"owned\".clone(), counts: values }",
        ),
    ] {
        let original = checked(&format!(
            "{declaration}\nfn make(n: i64) -> {result} {{ mut values := [n, 7]; return {publication} }}\nfn main() {{}}"
        ));
        certify(&original, true, name);
        for mutation in 0..11 {
            let mut program = original.clone();
            let function = program
                .fns
                .iter_mut()
                .find(|function| function.name.as_str() == "make")
                .unwrap();
            let (block, first, slot) = function
                .blocks
                .iter()
                .enumerate()
                .find_map(|(block, body)| {
                    body.stmts
                        .iter()
                        .enumerate()
                        .find_map(|(at, statement)| match statement {
                            Stmt::StoreIndex(slot, ..) => Some((block, at, *slot)),
                            _ => None,
                        })
                })
                .unwrap();
            assert!(!function.blocks.iter().flat_map(|body| &body.stmts)
                .any(|statement| matches!(statement, Stmt::Store(destination, _) if *destination == slot)),
                "mutation must target anonymous construction, not mutable named storage");
            let before_load = function.blocks[block].stmts.iter().position(|statement|
                matches!(statement, Stmt::Let(_, Rvalue::Load(source)) if *source == slot)).unwrap();
            let value = Operand::Const(Const::Int(9, integer));
            let extra = match mutation {
                0 | 1 => Some(Stmt::StoreIndex(
                    slot,
                    Operand::Const(Const::Int(if mutation == 0 { 2 } else { -1 }, integer)),
                    value,
                )),
                2 => {
                    let id = u32::try_from(function.value_tys.len()).unwrap();
                    function.value_tys.push(integer);
                    function.blocks[block].stmts.insert(
                        before_load,
                        Stmt::Let(id, Rvalue::Use(Operand::Const(Const::Int(2, integer)))),
                    );
                    function.blocks[block].stmts.insert(
                        before_load + 1,
                        Stmt::StoreIndex(slot, Operand::Value(id), value),
                    );
                    None
                }
                3 => Some(Stmt::StoreIndex(slot, Operand::Arg(0), value)),
                4 => {
                    function.blocks[block].stmts.push(Stmt::StoreIndex(
                        slot,
                        Operand::Const(Const::Int(0, integer)),
                        value,
                    ));
                    None
                }
                5 => {
                    let Stmt::StoreIndex(_, _, value) = &mut function.blocks[block].stmts[first]
                    else {
                        unreachable!()
                    };
                    *value = Operand::Const(Const::Bool(true));
                    None
                }
                6 => {
                    function.param_modes[0] = align_ast::ParamMode::Out;
                    None
                }
                7 => Some(Stmt::StoreConstArray {
                    slot,
                    elems: vec![ConstElem::Int(1)],
                    elem: integer,
                }),
                8 => Some(Stmt::StoreConstArray {
                    slot,
                    elems: vec![ConstElem::Int(1), ConstElem::Bool(false)],
                    elem: integer,
                }),
                9 => Some(Stmt::Store(slot, Operand::Const(Const::Bool(false)))),
                10 => Some(Stmt::StoreIndex(
                    slot,
                    Operand::Const(Const::Bool(false)),
                    value,
                )),
                _ => unreachable!(),
            };
            if let Some(extra) = extra {
                function.blocks[block].stmts.insert(before_load, extra);
            }
            certify(&program, false, &format!("{name}/{mutation}"));
            assert!(
                align_driver::emit_llvm_ir(
                    &program,
                    BuildTarget::Baseline,
                    Profile::Dev,
                    false,
                    &[],
                    false
                )
                .is_err(),
                "codegen accepted {name}/{mutation}"
            );
        }
    }
    let mut empty = checked(
        "Value { text: string, counts: [i64; 0] }\nfn make() -> Value { values: [i64; 0] := []; return Value { text: \"owned\".clone(), counts: values } }\nfn main() {}",
    );
    certify(&empty, true, "empty owned sibling");
    let function = empty
        .fns
        .iter_mut()
        .find(|function| function.name.as_str() == "make")
        .unwrap();
    let slot = function
        .blocks
        .iter()
        .flat_map(|block| &block.stmts)
        .find_map(|statement| match statement {
            Stmt::Let(_, Rvalue::Load(slot))
                if matches!(function.slots[*slot as usize], Ty::Array(_, 0)) =>
            {
                Some(*slot)
            }
            _ => None,
        })
        .unwrap();
    let value = u32::try_from(function.value_tys.len()).unwrap();
    function.value_tys.push(function.slots[slot as usize]);
    function.blocks[0]
        .stmts
        .insert(0, Stmt::Let(value, Rvalue::Load(slot)));
    function.blocks[0]
        .stmts
        .insert(1, Stmt::Store(slot, Operand::Value(value)));
    certify(&empty, false, "empty unselected sibling cycle");
    assert!(
        align_driver::emit_llvm_ir(
            &empty,
            BuildTarget::Baseline,
            Profile::Dev,
            false,
            &[],
            false
        )
        .is_err()
    );
}

#[test]
fn fixed_scalar_mutations_keep_runtime_bounds_failure() {
    owned_fixture::run(
        "fixed_scalar_mutations_keep_runtime_bounds_failure",
        |stage| {
            for (name, source) in [
                (
                    "constant-high",
                    "fn touch(borrow mut values: [i64; 2]) { values[0] = 7 }\nfn main() { mut values := [1, 2]; touch(values); values[2] = 9; print(99) }",
                ),
                (
                    "constant-negative",
                    "fn touch(borrow mut values: [i64; 2]) { values[0] = 7 }\nfn main() { mut values := [1, 2]; touch(values); values[-1] = 9; print(99) }",
                ),
                (
                    "dynamic",
                    "fn touch(borrow mut values: [i64; 2]) { values[0] = 7 }\nfn run(index: i64) { mut values := [1, 2]; touch(values); values[index] = 9; print(99) }\nfn main() { run(2) }",
                ),
                (
                    "empty",
                    "fn touch(borrow mut values: [i64; 0]) { values[0] = 7 }\nfn main() { mut values: [i64; 0] := []; touch(values); print(99) }",
                ),
            ] {
                let result = execute_output(stage, &[checked(source)], name);
                assert!(
                    !result.status.success()
                        && result.stdout.is_empty()
                        && String::from_utf8_lossy(&result.stderr).contains("bounds"),
                    "{name}: {result:?}"
                );
            }
        },
    );
}

#[test]
fn fixed_scalar_borrow_source_boundaries_remain_closed() {
    owned_fixture::run(
        "fixed_scalar_borrow_source_boundaries_remain_closed",
        |stage| {
            for (name, source, diagnostic) in [
                (
                    "shared-write",
                    "fn bad(borrow values: [i64; 2]) { values[0] = 1 }\nfn main() {}",
                    "immutable",
                ),
                (
                    "shared-upgrade",
                    "fn change(borrow mut values: [i64; 2]) {}\nfn bad(borrow values: [i64; 2]) { change(values) }\nfn main() {}",
                    "borrow",
                ),
                (
                    "overlapping-arguments",
                    "fn change(borrow prior: slice<i64>, borrow mut values: [i64; 2]) { values[0] = prior[0] }\nfn main() { mut values := [1, 2]; view := values[..]; change(view, values) }",
                    "borrow",
                ),
                (
                    "escape",
                    "fn bad() -> slice<i64> { values := [1, 2]; return values[..] }\nfn main() {}",
                    "local array",
                ),
                (
                    "function-value",
                    "fn change(borrow mut values: [i64; 2]) {}\nfn main() { action := change }",
                    "function value",
                ),
                (
                    "generic-element",
                    "fn change<T>(borrow mut values: [T; 2], replacement: T) { values[0] = replacement }\nfn main() {}",
                    "element assignment",
                ),
            ] {
                let entry = stage.join(format!("{name}.align"));
                std::fs::write(&entry, source).unwrap();
                for per_unit in [false, true] {
                    let mut sources = SourceMap::new();
                    let diags = if per_unit {
                        build_per_unit(&mut sources, entry.to_str().unwrap(), source).diags
                    } else {
                        check(&mut sources, entry.to_str().unwrap(), source).diags
                    };
                    let text = align_driver::format_diagnostics(&sources, &diags);
                    assert!(
                        diags.has_errors() && text.contains(diagnostic),
                        "{name}/{per_unit}: {text}"
                    );
                }
            }
        },
    );
}

#[test]
fn fixed_scalar_construction_inside_versioned_loop() {
    owned_fixture::run("fixed_scalar_construction_inside_versioned_loop", |stage| {
        // All constant, or with one element which is not.
        for (length, last) in [(4, "3"), (37, "36"), (4, "count - 1"), (37, "count - 1")] {
            let pooled = !last.contains("count");
            let elems = (0..length - 1)
                .map(|i| i.to_string())
                .chain([last.to_string()])
                .collect::<Vec<_>>()
                .join(", ");
            let source = format!(
                "fn inspect(borrow values: [i64; {length}]) -> i64 = values[0]\nfn run(count: i64) -> i64 {{ mut at := 0; mut sum := 0; loop {{ if at >= count {{ break }}; values := [{elems}]; sum = sum + values[at] + inspect(values); at = at + 1 }}; return sum }}\nfn main() -> i32 {{ if run({length}) != {} {{ return 1 }}; return 0 }}",
                length * (length - 1) / 2
            );
            let program = checked(&source);
            assert_eq!(align_mir::print::program_to_string(&program).contains("const_array"), pooled);
            assert!(
                program
                    .loop_facts
                    .iter()
                    .any(|function| function.function == "run"
                        && function.loops.iter().any(|decision| matches!(
                            decision,
                            align_mir::loop_facts::LoopDecision::Versioned { .. }
                        ))),
                "N={length}: {:?}",
                program.loop_facts
            );
            certify(&program, true, &format!("inside-loop/{length}/{pooled}"));
            execute(stage, &[program], &format!("inside-loop-{length}-{pooled}"));
        }
    });
}

#[test]
fn fixed_scalar_pooled_borrows_require_sealed_writers() {
    use align_mir::{Const, Operand, Rvalue, Stmt};
    let elements = (0..37)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let original = checked(&format!(
        "fn inspect(borrow values: [i64; 37]) -> i64 = values[0]\nfn run(index: i64) -> i64 {{ values := [{elements}]; return inspect(values) }}\nfn main() {{}}"
    ));
    certify(&original, true, "sealed pooled original");
    for mutation in 0..9 {
        let mut program = original.clone();
        let function = program
            .fns
            .iter_mut()
            .find(|function| function.name.as_str() == "run")
            .unwrap();
        let (block, at, slot, element) = function
            .blocks
            .iter()
            .enumerate()
            .find_map(|(block, body)| {
                body.stmts
                    .iter()
                    .enumerate()
                    .find_map(|(at, statement)| match statement {
                        Stmt::StoreConstArray { slot, elem, .. } => Some((block, at, *slot, *elem)),
                        _ => None,
                    })
            })
            .unwrap();
        let value = Operand::Const(Const::Int(1, element));
        let extra = match mutation {
            0 | 1 => Stmt::StoreIndex(
                slot,
                Operand::Const(Const::Int(if mutation == 0 { 37 } else { -1 }, element)),
                value,
            ),
            2 => {
                let id = u32::try_from(function.value_tys.len()).unwrap();
                function.value_tys.push(element);
                function.blocks[block].stmts.insert(
                    at + 1,
                    Stmt::Let(id, Rvalue::Use(Operand::Const(Const::Int(37, element)))),
                );
                Stmt::StoreIndex(slot, Operand::Value(id), value)
            }
            3 => Stmt::StoreIndex(slot, Operand::Arg(0), value),
            4 => Stmt::StoreField(slot, vec![0], value),
            5 => {
                let id = u32::try_from(function.value_tys.len()).unwrap();
                function.value_tys.push(function.slots[slot as usize]);
                function.blocks[block]
                    .stmts
                    .insert(at + 1, Stmt::Let(id, Rvalue::Load(slot)));
                Stmt::Store(slot, Operand::Value(id))
            }
            6 | 7 => {
                let Stmt::StoreConstArray { elems, .. } = &mut function.blocks[block].stmts[at]
                else {
                    unreachable!()
                };
                if mutation == 6 {
                    elems.pop();
                } else {
                    elems[0] = align_mir::ConstElem::Bool(false);
                }
                Stmt::StoreConstArray {
                    slot,
                    elems: Vec::new(),
                    elem: element,
                }
            }
            8 => {
                let id = u32::try_from(function.value_tys.len()).unwrap();
                function.value_tys.push(align_sema::Ty::Unit);
                Stmt::Let(id, Rvalue::OsHost { out: slot })
            }
            _ => unreachable!(),
        };
        function.blocks[block]
            .stmts
            .insert(at + if matches!(mutation, 2 | 5) { 2 } else { 1 }, extra);
        certify(&program, false, &format!("sealed pooled/{mutation}"));
        assert!(
            align_driver::emit_llvm_ir(
                &program,
                BuildTarget::Baseline,
                Profile::Dev,
                false,
                &[],
                false
            )
            .is_err(),
            "codegen accepted pooled/{mutation}"
        );
    }
}

#[test]
fn fixed_text_borrow_producer_matrix() {
    for length in [0, 1, 2, 37] {
        let elements = vec!["text"; length].join(", ");
        let constants = vec!["\"first\""; length].join(", ");
        let mutation = if length == 0 {
            ""
        } else {
            "values[0] = \"changed\""
        };
        let source = format!(
            "fn inspect(borrow values: [str; {length}]) -> i64 = values.len()\n\
             fn change(borrow mut values: [str; {length}]) {{ {mutation} }}\n\
             fn exercise(text: str) {{\n\
               pooled: [str; {length}] := [{constants}]\n\
               print(inspect(pooled))\n\
               mut values: [str; {length}] := [{elements}]\n\
               change(values); change(values); print(inspect(values))\n\
               copied := values; print(inspect(copied))\n\
             }}\nfn main() {{ exercise(\"first\") }}\n"
        );
        let program = checked(&source);
        certify(&program, true, &format!("text/{length}"));
    }
}

#[test]
fn fixed_text_borrows_execute_and_replay() {
    owned_fixture::run("fixed_text_borrows_execute_and_replay", |stage| {
        let model = r#"module text_arrays
import core.json
Text {value:str}
pub fn inspect(borrow values:[str;2])->i64=values.len()
pub fn first(borrow values:[str;2])->str=values[0]
pub fn change(borrow mut values:[str;2]){values[0]="changed"}
pub fn generic<T>(borrow mut values:[str;2], marker:T){change(values)}
pub fn empty(borrow values:[str;0])->i64=values.len()
fn guard(fail:bool)->Result<(),i64>{if fail{return Err(7)};return Ok(())}
fn error(value:i64)->i64=value
pub fn fallible(fail:bool)->Result<i64,i64>{
 owner:="fallible".clone();text:str:=owner;mut values:=[text,"second"]
 change(values);guard(fail).map_err(error)?;return Ok(inspect(values))
}
pub fn joined(flag:bool)->i64 {
 first:=["first","second"];second:=["third","fourth"]
 mut values:=if flag {first}else{second};change(values)
 tag:=if flag {0}else{1};saved:=match tag{0=>values[0].len(),_=>values[1].len()}
 values=first
 return saved+values[0].len()
}
pub fn terminated()->i64{values:[str;2]:=["first",{return 9}];return inspect(values)}
pub fn in_arena()->i64 {
 arena {
  owner:="arena".clone()
  result:Result<Text,Error>:=json.decode("{\"value\":\"\\u0061rena\"}")
  decoded:=result else {return 2}
  mut values:=[decoded.value,"second"]
  change(values)
  if values[0]!="changed" || decoded.value!="arena" || owner!="arena" {return 1}
 }
 return 0
}
"#;
        let main = r#"import text_arrays
extern "C" fn align_rt_requested_live_reset()
extern "C" fn align_rt_requested_live_bytes()->i64
extern "C" fn align_rt_alloc_count()->i64
extern "C" fn align_rt_free_count()->i64
fn exercise()->i64 {
 owner:="owned".clone()
 text:str:=owner
 if unsafe{align_rt_requested_live_bytes()}<=0 {return 1}
 before:=unsafe{align_rt_alloc_count()};freed:=unsafe{align_rt_free_count()}
 mut values:=[text,"second"]
 if text_arrays.inspect(values)!=2 || text_arrays.first(values)!="owned" {return 2}
 copied:=values
 text_arrays.generic(values,1)
 text_arrays.change(values)
 if values[0]!="changed" || copied[0]!="owned" || owner!="owned" {return 3}
 empty:[str;0]:=[]
 if text_arrays.empty(empty)!=0 {return 4}
 mut i:=0
 loop {if i==5 {break};text_arrays.change(values);i=i+1}
 if unsafe{align_rt_alloc_count()}!=before || unsafe{align_rt_free_count()}!=freed {return 5}
 return 0
}
fn main()->i32 {
 unsafe{align_rt_requested_live_reset()}
 baseline:=unsafe{align_rt_requested_live_bytes()}
 if exercise()!=0 {return 1}
 if unsafe{align_rt_requested_live_bytes()}!=baseline {return 11}
 if (text_arrays.fallible(false) else {return 3})!=2 {return 4}
 if unsafe{align_rt_requested_live_bytes()}!=baseline {return 12}
 match text_arrays.fallible(true){Ok(_)=>{return 5},Err(code)=>{if code!=7{return 6}}}
 if unsafe{align_rt_requested_live_bytes()}!=baseline {return 13}
 if text_arrays.joined(true)!=12 || text_arrays.joined(false)!=11 || text_arrays.terminated()!=9 {return 7}
 if text_arrays.in_arena()!=0 {return 8}
 if unsafe{align_rt_requested_live_bytes()}!=baseline {return 2}
 return 0
}"#;
        std::fs::write(stage.join("text_arrays.align"), model).unwrap();
        let path = stage.join("main.align");
        std::fs::write(&path, main).unwrap();
        let entry = path.to_str().unwrap();
        let mut sources = SourceMap::new();
        let checked = check(&mut sources, entry, main);
        assert!(
            !checked.diags.has_errors(),
            "{}",
            align_driver::format_diagnostics(&sources, &checked.diags)
        );
        execute(stage, &[lower_to_mir(&checked.hir)], "text-whole");
        let context = align_driver::CacheContext::at(stage.join("text-cache"));
        let mut original_mir = Vec::new();
        for round in 0..4 {
            let body = if round == 2 {
                model.replace("change(values)}", "change(values);change(values)}")
            } else {
                model.to_owned()
            };
            std::fs::write(stage.join("text_arrays.align"), body).unwrap();
            let mut sources = SourceMap::new();
            let mut built = align_driver::build_package(
                &mut sources,
                entry,
                main,
                &context,
                align_driver::UnitReuse::Allowed,
            );
            assert!(
                !built.diags.has_errors(),
                "{}",
                align_driver::format_diagnostics(&sources, &built.diags)
            );
            assert_eq!(built.units.len(), 2);
            if round < 2 {
                assert!(
                    built
                        .units
                        .iter()
                        .all(|unit| unit.frontend.as_ref().unwrap().hit == (round == 1))
                );
            }
            let programs = (0..built.units.len())
                .map(|i| built.materialize(i).unwrap().clone())
                .collect::<Vec<_>>();
            let snapshot = programs
                .iter()
                .map(align_mir::print::program_to_string)
                .collect::<Vec<_>>();
            if round == 0 {
                original_mir = snapshot;
            } else if round == 2 {
                assert_ne!(snapshot, original_mir);
            } else {
                assert_eq!(snapshot, original_mir);
            }
            execute(stage, &programs, &format!("text-replay-{round}"));
        }
    });
}

#[test]
fn fixed_text_borrows_reject_incomplete_or_forged_storage() {
    use align_mir::{Const, Operand, Rvalue, Stmt};
    use align_sema::{IntTy, Ty};
    let integer = Ty::Int(IntTy {
        bits: 64,
        signed: true,
    });
    let original = checked(
        "fn touch(borrow mut values:[str;2]) {values[0]=\"changed\"}\nfn exercise(text:str){mut values:=[text,\"other\"];touch(values)}\nfn main(){}\n",
    );
    certify(&original, true, "text initialized original");
    for mutation in 0..9 {
        let mut program = original.clone();
        let function = program
            .fns
            .iter_mut()
            .find(|f| f.name.as_str() == "exercise")
            .unwrap();
        let block = function
            .blocks
            .iter()
            .position(|b| b.stmts.iter().any(|s| matches!(s, Stmt::StoreIndex(..))))
            .unwrap();
        let first = function.blocks[block]
            .stmts
            .iter()
            .position(|s| matches!(s, Stmt::StoreIndex(..)))
            .unwrap();
        let Stmt::StoreIndex(constructor, _, ref input) = function.blocks[block].stmts[first]
        else {
            unreachable!()
        };
        let input = input.clone();
        let (call, root) = function.blocks[block]
            .stmts
            .iter()
            .enumerate()
            .find_map(|(i, s)| {
                let Stmt::Let(_, Rvalue::Call(_, args)) = s else {
                    return None;
                };
                let Operand::BorrowedPlace(place) = &args[0] else {
                    return None;
                };
                Some((i, place.slot))
            })
            .unwrap();
        match mutation {
            0 => {
                function.blocks[block].stmts.remove(first);
            }
            1 | 2 => {
                let Stmt::StoreIndex(_, index, value) = &mut function.blocks[block].stmts[first]
                else {
                    unreachable!()
                };
                if mutation == 1 {
                    *index = Operand::Const(Const::Int(1, integer));
                } else {
                    *value = Operand::Const(Const::Bool(true));
                }
            }
            3 => {
                function.param_modes[0] = align_ast::ParamMode::Out;
            }
            4 => {
                let store = function.blocks[block]
                    .stmts
                    .iter()
                    .position(|s| matches!(s,Stmt::Store(slot,_) if *slot==root))
                    .unwrap();
                let statement = function.blocks[block].stmts.remove(store);
                function.blocks[block].stmts.insert(call, statement);
            }
            5 => {
                function.blocks[block]
                    .stmts
                    .retain(|s| !matches!(s,Stmt::Store(slot,_) if *slot==root));
            }
            6 | 7 => {
                let index = if mutation == 6 {
                    let id = u32::try_from(function.value_tys.len()).unwrap();
                    function.value_tys.push(integer);
                    function.blocks[block].stmts.insert(
                        call + 1,
                        Stmt::Let(id, Rvalue::Use(Operand::Const(Const::Int(2, integer)))),
                    );
                    Operand::Value(id)
                } else {
                    Operand::Const(Const::Int(-1, integer))
                };
                function.blocks[block].stmts.insert(
                    call + if mutation == 6 { 2 } else { 1 },
                    Stmt::StoreIndex(constructor, index, input),
                );
            }
            8 => {
                let Stmt::Let(_, Rvalue::Call(_, args)) = &mut function.blocks[block].stmts[call]
                else {
                    unreachable!()
                };
                let Operand::BorrowedPlace(place) = &mut args[0] else {
                    unreachable!()
                };
                place.slot = u32::MAX;
            }
            _ => unreachable!(),
        }
        certify(&program, false, &format!("text mutation {mutation}"));
        assert!(
            align_driver::emit_llvm_ir(
                &program,
                BuildTarget::Baseline,
                Profile::Dev,
                false,
                &[],
                false
            )
            .is_err(),
            "text mutation {mutation}"
        );
    }
    for source in [
        "fn main(){align(64) values:=[\"x\"]}",
        "fn change(borrow mut a:[str;1]){a[0]=\"new\"}\nfn bad(borrow a:[str;1]){change(a)}\nfn main(){}",
        "fn peek(borrow a:[str;1])->str=a[0]\nfn bad()->str{owner:=\"x\".clone();text:str:=owner;a:=[text];return peek(a)}\nfn main(){}",
        "fn peer(borrow mut a:[str;1],borrow b:[str;1]){}\nfn main(){mut a:=[\"x\"];peer(a,a)}",
    ] {
        let mut sources = SourceMap::new();
        let result = check(&mut sources, "text-lifetime-negative.align", source);
        assert!(result.diags.has_errors(), "accepted {source}");
    }
}

#[test]
fn fixed_copy_array_forwarding_retains_complete_construction() {
    use align_mir::{Const, Operand, Rvalue, Stmt};
    use align_sema::Ty;
    for (element, input, other) in [("str", "text", "\"other\""), ("i64", "number", "7")] {
        for field in [false, true] {
            let declaration = if field {
                format!("Record {{ text: string, values: [{element}; 2] }}")
            } else {
                format!("fn touch(borrow mut values: [{element}; 2]) {{ values[0] = {other} }}")
            };
            let (result, body) = if field {
                (
                    "Record",
                    format!(
                        "return Record {{ text: \"owner\".clone(), values: [{input}, {other}] }}"
                    ),
                )
            } else {
                (
                    "()",
                    format!("mut values := [{input}, {other}]; touch(values)"),
                )
            };
            let original = checked(&format!(
                "{declaration}\nfn exercise(text: str, number: i64) -> {result} {{ {body} }}\nfn main() {{}}"
            ));
            for select in [false, true] {
                for complete in [true, false] {
                    let mut program = original.clone();
                    let function = program
                        .fns
                        .iter_mut()
                        .find(|f| f.name.as_str() == "exercise")
                        .unwrap();
                    let (block, first, constructor) = function
                        .blocks
                        .iter()
                        .enumerate()
                        .find_map(|(block, body)| {
                            body.stmts.iter().enumerate().find_map(
                                |(at, statement)| match statement {
                                    Stmt::StoreIndex(slot, ..) => Some((block, at, *slot)),
                                    _ => None,
                                },
                            )
                        })
                        .unwrap();
                    if !complete {
                        function.blocks[block].stmts.remove(first);
                    }
                    let load = function.blocks[block]
                        .stmts
                        .iter()
                        .find_map(|statement| match statement {
                            Stmt::Let(value, Rvalue::Load(slot)) if *slot == constructor => {
                                Some(*value)
                            }
                            _ => None,
                        })
                        .unwrap();
                    let publication = function.blocks[block]
                        .stmts
                        .iter()
                        .position(|statement| {
                            matches!(statement, Stmt::Store(_, Operand::Value(value))
                            | Stmt::StoreField(_, _, Operand::Value(value)) if *value == load)
                        })
                        .unwrap();
                    let array_ty = function.value_tys[load as usize];
                    assert!(matches!(array_ty, Ty::Array(_, 2)));
                    let wrapper = u32::try_from(function.value_tys.len()).unwrap();
                    function.value_tys.push(array_ty);
                    let forwarded = Operand::Value(load);
                    let definition = if select {
                        Rvalue::Select {
                            cond: Operand::Const(Const::Bool(true)),
                            a: forwarded.clone(),
                            b: forwarded,
                        }
                    } else {
                        Rvalue::Use(forwarded)
                    };
                    let operand = match &mut function.blocks[block].stmts[publication] {
                        Stmt::Store(_, operand) | Stmt::StoreField(_, _, operand) => operand,
                        _ => unreachable!(),
                    };
                    *operand = Operand::Value(wrapper);
                    function.blocks[block]
                        .stmts
                        .insert(publication, Stmt::Let(wrapper, definition));
                    let label =
                        format!("{element}/field={field}/select={select}/complete={complete}");
                    certify(&program, complete, &label);
                    if !complete {
                        assert!(
                            align_driver::emit_llvm_ir(
                                &program,
                                BuildTarget::Baseline,
                                Profile::Dev,
                                false,
                                &[],
                                false
                            )
                            .is_err(),
                            "{label}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn fixed_text_construction_in_loops() {
    owned_fixture::run("fixed_text_construction_in_loops", |stage| {
        for (length, literal) in [(4, false), (37, true)] {
            let elements = vec![if literal { "\"abc\"" } else { "text" }; length].join(",");
            let source = format!(
                "fn inspect(borrow values:[str;{length}])->i64=values[0].len()\nfn run(text:str,count:i64)->i64{{mut at:=0;mut total:=0;loop{{if at>=count{{break}};values:=[{elements}];total=total+values[at].len()+inspect(values);at=at+1}};return total}}\nfn main()->i32{{if run(\"abc\",{length})!={}{{return 1}};return 0}}",
                length * 6
            );
            let program = checked(&source);
            let versioned = program.loop_facts.iter().any(|f| {
                f.function == "run"
                    && f.loops
                        .iter()
                        .any(|d| matches!(d, align_mir::loop_facts::LoopDecision::Versioned { .. }))
            });
            assert!(
                !versioned
                    && program.loop_facts.iter().any(|f| f.function == "run"
                        && f.loops.iter().any(|d| matches!(
                            d,
                            align_mir::loop_facts::LoopDecision::KeptChecks(
                                align_mir::loop_facts::KeptReason::UnmodelledStatement
                            )
                        ))),
                "{:?}",
                program.loop_facts
            );
            certify(&program, true, "loop text construction");
            execute(stage, &[program], &format!("text-loop-{length}"));
        }
    });
}
