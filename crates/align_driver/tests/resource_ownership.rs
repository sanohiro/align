//! L3 package-defined native resources: ownership, provenance, interface, and codegen parity.

mod common;
use common::*;

const INTERNAL: &str = "\
module pkg.db.internal.resource
pub fn drop_conn(handle: raw) {
  unsafe { raw.free(handle) }
}
";

const ROOT: &str = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub fn open() -> conn {
  unsafe {
    handle := raw.alloc(8)
    return resource.from_raw(handle)
  }
}
pub fn present(reference: resource_ref<conn>) -> bool {
  unsafe { return !resource.raw(reference).is_null() }
}
";

fn files(entry: &str) -> [(&str, &str); 3] {
    [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", ROOT),
        ("main.align", entry),
    ]
}

fn assert_rejected(name: &str, project: &[(&str, &str)], needle: &str) {
    let differential = diff_check_multi(name, project, "main.align");
    assert!(
        differential.whole_errors && differential.per_unit_errors,
        "whole:\n{}\nper-unit:\n{}",
        differential.whole_diags,
        differential.per_unit_diags
    );
    assert!(
        differential.whole_diags.contains(needle),
        "missing `{needle}` in whole-program diagnostics:\n{}",
        differential.whole_diags
    );
    assert!(
        differential.per_unit_diags.contains(needle),
        "missing `{needle}` in per-unit diagnostics:\n{}",
        differential.per_unit_diags
    );
}

#[test]
fn resource_construct_borrow_drop_whole_and_per_unit() {
    let project = files(
        "module main\nimport pkg.db\nfn main() -> i32 { owner: pkg.db.conn := pkg.db.open(); reference := resource.borrow(owner); if pkg.db.present(reference) { return 42 }; return 0 }\n",
    );
    let differential = diff_check_multi("resource-basic", &project, "main.align");
    assert_eq!(
        differential.whole_errors,
        differential.per_unit_errors,
        "whole:\n{}\nper-unit:\n{}\nresources: {:?}",
        differential.whole_diags,
        differential.per_unit_diags,
        differential
            .per_unit
            .summaries
            .iter()
            .map(|summary| (&summary.unit, &summary.resources))
            .collect::<Vec<_>>()
    );
    assert!(
        !differential.whole_errors,
        "whole:\n{}\nper-unit:\n{}",
        differential.whole_diags, differential.per_unit_diags
    );
    if backend_available() {
        assert_eq!(
            build_and_run_multi("resource-basic-whole", &project, "main.align")
                .status
                .code(),
            Some(42),
        );
        assert_eq!(
            build_per_unit_multi("resource-basic-units", &project, "main.align")
                .link_and_run()
                .status
                .code(),
            Some(42),
        );
    }
}

#[test]
fn resource_tuple_annotations_preserve_move_and_reference_provenance() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub fn open() -> conn { unsafe { return resource.from_raw(raw.alloc(8)) } }
pub fn present(reference: resource_ref<conn>) -> bool {
  unsafe { return !resource.raw(reference).is_null() }
}
pub fn move_through(pair: (conn, i64)) -> (conn, i64) {
  owner := pair.0
  marker := pair.1
  return (owner, marker)
}
pub fn inspect_through(pair: (resource_ref<conn>, i64)) -> bool {
  (reference, _) := pair
  return present(reference)
}
";
    let project = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", root),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 { reference_owner := pkg.db.open(); reference := resource.borrow(reference_owner); if !pkg.db.inspect_through((reference, 7)) { return 1 }; move_owner := pkg.db.open(); (moved, marker) := pkg.db.move_through((move_owner, 9)); if marker != 9 { return 3 }; if pkg.db.present(resource.borrow(moved)) { return 42 }; return 2 }\n",
        ),
    ];
    let differential = diff_check_multi("resource-tuple-annotations", &project, "main.align");
    assert_eq!(
        differential.whole_errors, differential.per_unit_errors,
        "whole:\n{}\nper-unit:\n{}",
        differential.whole_diags, differential.per_unit_diags
    );
    assert!(
        !differential.whole_errors,
        "whole:\n{}\nper-unit:\n{}",
        differential.whole_diags, differential.per_unit_diags
    );
    let per_unit = build_per_unit_multi("resource-tuple-annotations-units", &project, "main.align");
    let producer_mir = align_mir::print::program_to_string(&per_unit.unit("pkg.db").mir);
    assert!(
        producer_mir.contains("fn pkg.db$move_through")
            && producer_mir.contains("fn pkg.db$inspect_through"),
        "resource tuples must survive the checked-HIR boundary:\n{producer_mir}"
    );
    if backend_available() {
        assert_eq!(
            build_and_run_multi("resource-tuple-annotations", &project, "main.align")
                .status
                .code(),
            Some(42),
        );
        assert_eq!(
            per_unit.link_and_run().status.code(),
            Some(42),
        );
    }
}

#[test]
fn representation_operations_require_descendant_privilege_even_in_unsafe() {
    let project = files(
        "module main\nimport pkg.db\nfn main() -> i32 { unsafe { handle := raw.alloc(8); owner: pkg.db.conn := resource.from_raw(handle); print(resource.raw(resource.borrow(owner)).is_null()) }; return 0 }\n",
    );
    assert_rejected(
        "resource-foreign-privilege",
        &project,
        "resource representation is private",
    );
}

#[test]
fn resource_reference_rejects_use_after_owner_move() {
    let project = files(
        "module main\nimport pkg.db\nfn main() -> i32 { owner := pkg.db.open(); reference := resource.borrow(owner); moved := owner; print(pkg.db.present(reference)); print(resource.borrow(moved)); return 0 }\n",
    );
    assert_rejected(
        "resource-stale-reference",
        &project,
        "while dependent resource/reference",
    );
}

#[test]
fn returned_dependent_resource_retains_its_own_mutable_authority() {
    let root = r#"module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub resource stmt = pkg.db.internal.resource.drop_conn
pub fn open() -> conn { unsafe { return resource.from_raw(raw.alloc(8)) } }
pub fn prepare(parent: resource_ref<conn>) -> stmt {
  unsafe { return resource.from_raw_borrowed(raw.alloc(8), parent) }
}
pub fn inspect(borrow mut child: stmt) -> str = "ok"
"#;
    let project = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", root),
        ("main.align", r#"import pkg.db
fn main() -> i32 {
  parent := pkg.db.open()
  mut child := pkg.db.prepare(resource.borrow(parent))
  print(pkg.db.inspect(child))
  return 0
}
"#),
    ];
    if !backend_available() { return; }
    let whole = build_and_run_multi("dependent-resource-authority-whole", &project, "main.align");
    assert_eq!(whole.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&whole.stdout), "ok\n");
    let per_unit = build_per_unit_multi("dependent-resource-authority-unit", &project, "main.align")
        .link_and_run();
    assert_eq!(per_unit.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&per_unit.stdout), "ok\n");
}

fn resource_control_fixture(files: &[(&str, &str)]) -> align_driver::ArtifactStage {
    let stage =
        align_driver::ArtifactStage::temp("resource-control").expect("exclusive resource fixture");
    for (name, source) in files {
        let path = stage.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, source).unwrap();
    }
    stage
}

fn run_resource_control(
    stage: &align_driver::ArtifactStage,
    per_unit: bool,
) -> std::process::Output {
    use std::io::ErrorKind;
    use std::time::{Duration, Instant};
    let entry = stage.path().join("main.align");
    let source = std::fs::read_to_string(&entry).unwrap();
    let mut sm = SourceMap::new();
    let programs = if per_unit {
        let built = build_per_unit(&mut sm, entry.to_str().unwrap(), &source);
        assert!(
            !built.diags.has_errors(),
            "{}",
            align_driver::format_diagnostics(&sm, &built.diags)
        );
        for unit in &built.units {
            let bytes = align_interface::serialize(&unit.summary);
            let replayed = align_interface::deserialize(&bytes).unwrap();
            assert_eq!(bytes, align_interface::serialize(&replayed));
        }
        built
            .units
            .into_iter()
            .map(|unit| unit.mir)
            .collect::<Vec<_>>()
    } else {
        let checked = check(&mut sm, entry.to_str().unwrap(), &source);
        assert!(
            !checked.diags.has_errors(),
            "{}",
            align_driver::format_diagnostics(&sm, &checked.diags)
        );
        vec![lower_to_mir(&checked.hir)]
    };
    let mut objects = Vec::new();
    let mut libraries = Vec::new();
    for (index, mir) in programs.iter().enumerate() {
        let object = stage.path().join(format!("{per_unit}-{index}.o"));
        emit_object_file(
            mir,
            &object,
            BuildTarget::Baseline,
            Profile::Release,
            &[],
            false,
        )
        .expect("resource codegen");
        objects.push(object);
        for library in &mir.link_libs {
            if !libraries.contains(library) {
                libraries.push(library.clone());
            }
        }
    }
    let executable = stage.path().join(format!("run-{per_unit}"));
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
    .expect("resource link");

    struct ChildOwner {
        child: Option<std::process::Child>,
        deadline: Instant,
    }
    impl Drop for ChildOwner {
        fn drop(&mut self) {
            let Some(child) = self.child.as_mut() else {
                return;
            };
            // This fixture only allocates/frees and prints; it cannot launch descendants.
            loop {
                match child.kill() {
                    Err(error)
                        if error.kind() == ErrorKind::Interrupted
                            && Instant::now() < self.deadline => {}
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
                        if error.kind() == ErrorKind::Interrupted
                            && Instant::now() < self.deadline => {}
                    _ => {
                        eprintln!("resource child did not reap before deadline");
                        return;
                    }
                }
            }
        }
    }
    let stdout = stage.path().join(format!("stdout-{per_unit}"));
    let stderr = stage.path().join(format!("stderr-{per_unit}"));
    let mut command = std::process::Command::new(executable);
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::fs::File::create(&stdout).unwrap())
        .stderr(std::fs::File::create(&stderr).unwrap());
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut owner = ChildOwner {
        child: Some(command.spawn().expect("spawn resource owner")),
        deadline,
    };
    let status = loop {
        assert!(
            Instant::now() + Duration::from_secs(5) < owner.deadline,
            "resource child exceeded work deadline"
        );
        match owner.child.as_mut().unwrap().try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(1)),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => panic!("poll resource child: {error}"),
        }
    };
    owner.child.take();
    std::process::Output {
        status,
        stdout: std::fs::read(stdout).unwrap(),
        stderr: std::fs::read(stderr).unwrap(),
    }
}

#[test]
fn owned_resource_control_results_keep_receiving_mutable_authority() {
    let internal = INTERNAL.replace("raw.free(handle)", "raw.free(handle); print(101)");
    let root = format!(
        "{ROOT}\n{}",
        r#"
pub fn fallible(flag: bool) -> Result<conn, Error> {
  if flag { return Ok(open()) }
  return Err(Error.Invalid)
}
pub fn identity<T>(value: T) -> T = value
pub fn inspect_mut(borrow mut owner: conn) -> bool = present(resource.borrow(owner))
"#
    );
    let cases = [
        "local_open()?",
        "match local_open() { Ok(value) => value, Err(error) => { return Err(error) } }",
        "match pkg.db.fallible(true) { Ok(value) => value, Err(error) => { return Err(error) } }",
        "match Some(pkg.db.open()) { Some(value) => value, None => { return Err(Error.Invalid) } }",
        "match Choice.Owner(pkg.db.open()) { Owner(value) => value, Empty => { return Err(Error.Invalid) } }",
        "if flag { value := pkg.db.open(); value } else { other := pkg.db.open(); other }",
        "{ value := pkg.db.open(); value }",
        "loop { value := pkg.db.open(); break value }",
        "pkg.db.fallible(true) else { return Err(Error.Invalid) }",
        "match pkg.db.fallible(true).map_err(keep_error) { Ok(value) => value, Err(error) => { return Err(error) } }",
    ];
    let mut entry = String::from(
        r#"module main
import pkg.db
Holder { owner: pkg.db.conn }
Nested { holder: Holder }
Choice { Owner(pkg.db.conn), Empty }
fn wrap(owner: pkg.db.conn) -> Holder = Holder { owner: owner }
fn inspect(borrow mut holder: Holder) -> bool = pkg.db.present(resource.borrow(holder.owner))
fn inspect_nested(borrow mut nested: Nested) -> bool = pkg.db.present(resource.borrow(nested.holder.owner))
fn local_open() -> Result<pkg.db.conn, Error> = pkg.db.fallible(true)
fn keep_error(value: Error) -> Error = value
"#,
    );
    for (index, expression) in cases.iter().enumerate() {
        entry.push_str(&format!(
            r#"
fn case_{index}(flag: bool) -> Result<(), Error> {{
  owner := {expression}
  mut holder := wrap(pkg.db.identity(owner))
  if !inspect(holder) {{ return Err(Error.Invalid) }}
  holder = wrap(pkg.db.open())
  if !inspect(holder) {{ return Err(Error.Invalid) }}
  return Ok(())
}}
"#
        ));
    }
    entry.push_str(r#"
fn aggregate() -> Result<(), Error> {
  result: Result<Holder, Error> := Ok(wrap(pkg.db.open()))
  extracted := match result { Ok(value) => value, Err(error) => { return Err(error) } }
  mut holder := pkg.db.identity(extracted)
  if !inspect(holder) { return Err(Error.Invalid) }
  mut nested := match Some(Nested { holder: wrap(pkg.db.open()) }) {
    Some(value) => value,
    None => { return Err(Error.Invalid) },
  }
  if !inspect_nested(nested) { return Err(Error.Invalid) }
  return Ok(())
}
fn direct() -> Result<(), Error> {
  mut owner := match pkg.db.fallible(true) { Ok(value) => value, Err(error) => { return Err(error) } }
  if !pkg.db.inspect_mut(owner) { return Err(Error.Invalid) }
  return Ok(())
}
fn early_error() -> Result<(), Error> {
  held := pkg.db.open()
  owner := match pkg.db.fallible(false) { Ok(value) => value, Err(error) => { return Err(error) } }
  mut holder := wrap(owner)
  if !inspect(holder) { return Err(Error.Invalid) }
  return Ok(())
}
fn main() -> i32 {
"#);
    for index in 0..cases.len() {
        entry.push_str(&format!("  case_{index}(true) else {{ return 1 }}\n"));
    }
    entry.push_str(
        r#"  case_5(false) else { return 1 }
  aggregate() else { return 2 }
  direct() else { return 4 }
  match early_error() { Ok(value) => { return 3 }, Err(error) => {} }
  return 42
}
"#,
    );
    let project = [
        ("pkg/db/internal/resource.align", internal.as_str()),
        ("pkg/db.align", root.as_str()),
        ("main.align", entry.as_str()),
    ];
    assert!(backend_available(), "resource transfer owner requires LLVM");
    let stage = resource_control_fixture(&project);
    let expected = "101\n".repeat(cases.len() * 2 + 6);
    for per_unit in [false, true] {
        let output = run_resource_control(&stage, per_unit);
        assert_eq!(
            output.status.code(),
            Some(42),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    }
}

#[test]
fn owned_resource_control_results_preserve_actual_dependencies() {
    let root = format!(
        "{ROOT}\n{}",
        r#"
pub fn child(parent: resource_ref<conn>) -> Result<conn, Error> {
  unsafe { return Ok(resource.from_raw_borrowed(raw.alloc(8), parent)) }
}
pub fn mutate(borrow mut owner: conn) {}
pub fn consume(owner: conn) {}
"#
    );
    for (name, transfer, action, diagnostic) in [
        (
            "child-mutate",
            "child := match pkg.db.child(resource.borrow(parent)) { Ok(value) => value, Err(error) => { return } }; holder := Holder { owner: child }",
            "pkg.db.mutate(parent)",
            "dependent resource/reference",
        ),
        (
            "child-move",
            "child := match pkg.db.child(resource.borrow(parent)) { Ok(value) => value, Err(error) => { return } }; holder := Holder { owner: child }",
            "pkg.db.consume(parent)",
            "dependent resource/reference",
        ),
        (
            "reference-mutate",
            "reference := match Some(resource.borrow(parent)) { Some(value) => value, None => { return } }",
            "pkg.db.mutate(parent); print(pkg.db.present(reference))",
            "while dependent resource/reference",
        ),
        (
            "reference-move",
            "reference := resource.borrow(parent); owner := match Some(parent) { Some(value) => value, None => { return } }",
            "print(pkg.db.present(reference))",
            "while dependent resource/reference",
        ),
    ] {
        let entry = format!(
            r#"module main
import pkg.db
Holder {{ owner: pkg.db.conn }}
fn main() {{ mut parent := pkg.db.open(); {transfer}; {action} }}
"#
        );
        let project = [
            ("pkg/db/internal/resource.align", INTERNAL),
            ("pkg/db.align", root.as_str()),
            ("main.align", entry.as_str()),
        ];
        let stage = resource_control_fixture(&project);
        let path = stage.path().join("main.align");
        for per_unit in [false, true] {
            let mut sm = SourceMap::new();
            let diags = if per_unit {
                check_per_unit(&mut sm, path.to_str().unwrap(), &entry).diags
            } else {
                check(&mut sm, path.to_str().unwrap(), &entry).diags
            };
            let rendered = align_driver::format_diagnostics(&sm, &diags);
            assert!(
                diags.has_errors(),
                "{name}: per_unit={per_unit} accepted invalid dependency"
            );
            assert!(
                rendered.contains(diagnostic),
                "{name}: per_unit={per_unit}: {rendered}"
            );
        }
    }
}

#[test]
fn dependent_resource_blocks_parent_move_until_child_drop() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub resource stmt = pkg.db.internal.resource.drop_conn
pub fn open() -> conn { unsafe { return resource.from_raw(raw.alloc(8)) } }
pub fn prepare(parent: resource_ref<conn>) -> stmt {
  unsafe { return resource.from_raw_borrowed(raw.alloc(8), parent) }
}
";
    let project = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", root),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 { parent := pkg.db.open(); child := pkg.db.prepare(resource.borrow(parent)); moved := parent; print(resource.borrow(child)); print(resource.borrow(moved)); return 0 }\n",
        ),
    ];
    assert_rejected(
        "resource-dependent-parent",
        &project,
        "while dependent resource/reference",
    );
}

#[test]
fn dependent_resource_blocks_mutable_owner_borrow() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub resource stmt = pkg.db.internal.resource.drop_conn
pub fn open() -> conn { unsafe { return resource.from_raw(raw.alloc(8)) } }
pub fn prepare(parent: resource_ref<conn>) -> stmt {
  unsafe { return resource.from_raw_borrowed(raw.alloc(8), parent) }
}
pub fn reset(borrow mut owner: conn) {}
";
    let project = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", root),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 { mut parent := pkg.db.open(); child := pkg.db.prepare(resource.borrow(parent)); pkg.db.reset(parent); print(resource.borrow(child)); return 0 }\n",
        ),
    ];
    assert_rejected(
        "resource-dependent-parent-mutable-borrow",
        &project,
        "while dependent resource/reference",
    );
}

#[test]
fn into_raw_accepts_roots_and_rejects_projections_and_temporaries() {
    let valid_root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub fn open() -> conn { unsafe { return resource.from_raw(raw.alloc(8)) } }
pub fn transfer() -> bool {
  owner := open()
  unsafe {
    handle := resource.into_raw(owner)
    present := !handle.is_null()
    raw.free(handle)
    return present
  }
}
pub fn transfer_param(owner: conn) -> bool {
  unsafe {
    handle := resource.into_raw(owner)
    present := !handle.is_null()
    raw.free(handle)
    return present
  }
}
";
    let valid = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", valid_root),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 { if pkg.db.transfer() && pkg.db.transfer_param(pkg.db.open()) { return 42 }; return 0 }\n",
        ),
    ];
    let differential = diff_check_multi("resource-transfer-root", &valid, "main.align");
    assert_eq!(
        differential.whole_errors, differential.per_unit_errors,
        "whole:\n{}\nper-unit:\n{}",
        differential.whole_diags, differential.per_unit_diags
    );
    assert!(!differential.whole_errors, "{}", differential.whole_diags);
    if backend_available() {
        assert_eq!(
            build_and_run_multi("resource-transfer-root", &valid, "main.align")
                .status
                .code(),
            Some(42),
        );
        assert_eq!(
            build_per_unit_multi("resource-transfer-root-units", &valid, "main.align")
                .link_and_run()
                .status
                .code(),
            Some(42),
        );
    }

    let invalid_root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub Holder { owner: conn }
pub fn open() -> conn { unsafe { return resource.from_raw(raw.alloc(8)) } }
pub fn bad_projection() { holder := Holder { owner: open() }; unsafe { resource.into_raw(holder.owner) } }
pub fn bad_temporary() { unsafe { resource.into_raw(open()) } }
";
    let invalid = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", invalid_root),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 = 0\n",
        ),
    ];
    assert_rejected(
        "resource-transfer-shape",
        &invalid,
        "requires a standalone owned local",
    );
}

#[test]
fn resources_are_excluded_from_fixed_arrays_and_spawn_captures() {
    let fixed = files(
        "module main\nimport pkg.db\nfn main() -> i32 { owners := [pkg.db.open(), pkg.db.open()]; print(owners.len()); return 0 }\n",
    );
    assert_rejected(
        "resource-fixed-array",
        &fixed,
        "cannot be an element of a fixed array",
    );

    let spawned = files(
        "module main\nimport pkg.db\nfn main() -> i32 { owner := pkg.db.open(); reference := resource.borrow(owner); task_group { task := spawn(fn { pkg.db.present(reference) }); wait(); print(task.get()) }; return 0 }\n",
    );
    assert_rejected("resource-spawn", &spawned, "native resources are non-Send");
}

#[test]
fn resource_elements_cannot_be_read_out_of_a_collection() {
    // `slice<conn>` is a declarable parameter type, so the element readers are reachable: reading
    // one out would copy the handle and run its Drop hook twice. Sema's element deny-list had no
    // resource arm while the MIR gate classified the handle as Move, so both of these passed
    // checking and failed HIR validation as an internal error instead of diagnosing.
    for (name, entry, needle) in [
        (
            "resource-slice-index",
            "module main\nimport pkg.db\nfn first(xs: slice<pkg.db.conn>) -> i32 { owner := xs[0]; return 0 }\nfn main() -> i32 = 0\n",
            "indexing an array of the Move type",
        ),
        (
            "resource-slice-range",
            "module main\nimport pkg.db\nfn view(xs: slice<pkg.db.conn>) -> i64 = xs[0..1].len()\nfn main() -> i32 = 0\n",
            "slicing a collection of the Move type",
        ),
    ] {
        assert_rejected(name, &files(entry), needle);
    }
}

#[test]
fn drop_hook_contract_is_checked_in_the_producer() {
    let private_internal = "\
module pkg.db.internal.resource
fn drop_conn(handle: raw) { unsafe { raw.free(handle) } }
";
    let project = [
        ("pkg/db/internal/resource.align", private_internal),
        ("pkg/db.align", ROOT),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 = 0\n",
        ),
    ];
    assert_rejected("resource-private-hook", &project, "resource Drop hook");

    let unsafe_missing = "\
module pkg.db.internal.resource
pub fn drop_conn(handle: raw) {}
";
    let project = [
        ("pkg/db/internal/resource.align", unsafe_missing),
        ("pkg/db.align", ROOT),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 = 0\n",
        ),
    ];
    assert_rejected("resource-hook-body", &project, "top-level `unsafe");
}

#[test]
fn null_raw_aborts_before_resource_construction() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
extern \"C\" fn memchr(ptr: raw, value: i32, count: u64) -> raw
pub fn fail() {
  unsafe {
    storage := raw.alloc(1)
    raw.store(storage, 0, 0 as u8)
    null := memchr(storage, 1, 1)
    owner: conn := resource.from_raw(null)
    print(resource.raw(resource.borrow(owner)).is_null())
  }
}
";
    let project = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", root),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 { pkg.db.fail(); return 0 }\n",
        ),
    ];
    let differential = diff_check_multi("resource-null-construction", &project, "main.align");
    assert_eq!(
        differential.whole_errors, differential.per_unit_errors,
        "whole:\n{}\nper-unit:\n{}",
        differential.whole_diags, differential.per_unit_diags
    );
    assert!(!differential.whole_errors, "{}", differential.whole_diags);
    if backend_available() {
        assert!(
            !build_and_run_multi("resource-null-construction-whole", &project, "main.align")
                .status
                .success(),
            "a null native handle must abort before it becomes an owned resource"
        );
        assert!(
            !build_per_unit_multi("resource-null-construction-units", &project, "main.align")
                .link_and_run()
                .status
                .success(),
            "separate compilation must preserve the null-construction abort"
        );
    }
}

#[test]
fn generic_identity_and_hidden_drop_thunk_are_exact_across_units() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource stmt<T> = pkg.db.internal.resource.drop_conn
pub fn open() -> stmt<i64> { unsafe { return resource.from_raw(raw.alloc(8)) } }
pub fn expose(reference: resource_ref<stmt<i64>>) -> raw { unsafe { return resource.raw(reference) } }
";
    let project = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", root),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 { owner := pkg.db.open(); if pkg.db.expose(resource.borrow(owner)).is_null() { return 1 }; return 0 }\n",
        ),
    ];
    let built = build_per_unit_multi("resource-generic-thunk", &project, "main.align");
    let producer = built.unit("pkg.db");
    let consumer = built.unit("main");
    let producer_mir = align_mir::print::program_to_string(&producer.mir);
    assert!(
        producer_mir.contains("resource_from_raw("),
        "{producer_mir}"
    );
    assert!(producer_mir.contains("resource#0"), "{producer_mir}");

    if backend_available() {
        let producer_ir = emit_llvm_ir(&producer.mir, BuildTarget::Baseline, align_driver::Profile::Release, false, &[], false)
            .expect("producer LLVM");
        let consumer_ir = emit_llvm_ir(&consumer.mir, BuildTarget::Baseline, align_driver::Profile::Release, false, &[], false)
            .expect("consumer LLVM");
        let thunk = "__align_resource_drop$pkg.db$stmt";
        assert!(
            producer_ir.contains(&format!("define hidden void @\"{thunk}\"(ptr")),
            "{producer_ir}"
        );
        assert!(
            consumer_ir.contains(&format!("declare hidden void @\"{thunk}\"(ptr")),
            "{consumer_ir}"
        );

        let objects = built.emit_objects_with(Profile::Dev, false);
        if let Some(producer_symbols) = nm_symbols(
            &objects[built
                .walk
                .units
                .iter()
                .position(|unit| unit.unit == "pkg.db")
                .expect("producer index")],
        ) {
            let consumer_symbols = nm_symbols(
                &objects[built
                    .walk
                    .units
                    .iter()
                    .position(|unit| unit.unit == "main")
                    .expect("consumer index")],
            )
            .expect("consumer symbols");
            assert!(
                producer_symbols
                    .iter()
                    .any(|(kind, name)| *kind != 'U' && name.ends_with(thunk)),
                "producer symbols: {producer_symbols:?}"
            );
            assert!(
                consumer_symbols
                    .iter()
                    .any(|(kind, name)| *kind == 'U' && name.ends_with(thunk)),
                "consumer symbols: {consumer_symbols:?}"
            );
        }
        assert!(built.link_and_run().status.success());
    }
}

#[test]
fn dormant_generic_resource_producer_owns_the_shared_drop_thunk() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource stmt<T> = pkg.db.internal.resource.drop_conn
pub fn open<T>() -> stmt<T> { unsafe { return resource.from_raw(raw.alloc(8)) } }
";
    let project = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", root),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 { owner: pkg.db.stmt<i64> := pkg.db.open(); return 42 }\n",
        ),
    ];
    let built = build_per_unit_multi("resource-dormant-generic-thunk", &project, "main.align");
    if backend_available() {
        let producer_ir = emit_llvm_ir(
            &built.unit("pkg.db").mir,
            BuildTarget::Baseline, align_driver::Profile::Release,
            false,
            &[],
            false,
        )
        .expect("producer LLVM");
        let consumer_ir = emit_llvm_ir(
            &built.unit("main").mir,
            BuildTarget::Baseline, align_driver::Profile::Release,
            false,
            &[],
            false,
        )
        .expect("consumer LLVM");
        let thunk = "__align_resource_drop$pkg.db$stmt";
        assert!(
            producer_ir.contains(&format!("define hidden void @\"{thunk}\"(ptr")),
            "{producer_ir}"
        );
        assert!(
            consumer_ir.contains(&format!("declare hidden void @\"{thunk}\"(ptr")),
            "{consumer_ir}"
        );
        let output = built.link_and_run();
        assert_eq!(output.status.code(), Some(42));
    }
}

#[test]
fn native_views_validate_every_pointer_length_and_encoding_state() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
extern \"C\" fn memchr(ptr: raw, value: i32, count: u64) -> raw

fn owner() -> conn {
  unsafe { return resource.from_raw(raw.alloc(16)) }
}
fn null_pointer(reference: resource_ref<conn>) -> raw {
  unsafe {
    pointer := resource.raw(reference)
    raw.store(pointer, 0, 0 as u8)
    return memchr(pointer, 1, 1)
  }
}
fn valid_text() -> bool {
  owner := owner()
  reference := resource.borrow(owner)
  unsafe {
    pointer := resource.raw(reference)
    raw.store(pointer, 0, 65 as u8)
    text: str := resource.view_from_raw(reference, pointer, 1) else { return false }
    return text.len() == 1
  }
}
fn valid_empty_null() -> bool {
  owner := owner()
  reference := resource.borrow(owner)
  pointer := null_pointer(reference)
  unsafe {
    text: str := resource.view_from_raw(reference, pointer, 0) else { return false }
    return text.len() == 0
  }
}
fn rejects_nonempty_null() -> bool {
  owner := owner()
  reference := resource.borrow(owner)
  pointer := null_pointer(reference)
  unsafe {
    text: str := resource.view_from_raw(reference, pointer, 1) else { return true }
    return text.len() == 99
  }
}
fn rejects_negative_length() -> bool {
  owner := owner()
  reference := resource.borrow(owner)
  unsafe {
    text: str := resource.view_from_raw(reference, resource.raw(reference), -1) else { return true }
    return text.len() == 99
  }
}
fn rejects_unrepresentable_length() -> bool {
  owner := owner()
  reference := resource.borrow(owner)
  unsafe {
    values: slice<i64> := resource.view_from_raw(reference, resource.raw(reference), 9223372036854775807) else { return true }
    return values.len() == 99
  }
}
// No process maps this many bytes, and the compiler states that no view is as long.
fn rejects_unmappable_length() -> bool {
  owner := owner()
  reference := resource.borrow(owner)
  unsafe {
    text: str := resource.view_from_raw(reference, resource.raw(reference), 4611686018427387904) else { return true }
    return text.len() == 99
  }
}
fn rejects_misalignment() -> bool {
  owner := owner()
  reference := resource.borrow(owner)
  unsafe {
    pointer := raw.offset(resource.raw(reference), 1)
    values: slice<i64> := resource.view_from_raw(reference, pointer, 1) else { return true }
    return values.len() == 99
  }
}
fn rejects_invalid_utf8() -> bool {
  owner := owner()
  reference := resource.borrow(owner)
  unsafe {
    pointer := resource.raw(reference)
    raw.store(pointer, 0, 255 as u8)
    text: str := resource.view_from_raw(reference, pointer, 1) else { return true }
    return text.len() == 99
  }
}
pub fn validate_views() -> bool {
  return valid_text()
    && valid_empty_null()
    && rejects_nonempty_null()
    && rejects_negative_length()
    && rejects_unrepresentable_length()
    && rejects_unmappable_length()
    && rejects_misalignment()
    && rejects_invalid_utf8()
}
";
    let project = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", root),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 { if pkg.db.validate_views() { return 42 }; return 0 }\n",
        ),
    ];
    let differential = diff_check_multi("resource-native-views", &project, "main.align");
    assert_eq!(
        differential.whole_errors, differential.per_unit_errors,
        "whole:\n{}\nper-unit:\n{}",
        differential.whole_diags, differential.per_unit_diags
    );
    assert!(!differential.whole_errors, "{}", differential.whole_diags);
    if backend_available() {
        assert_eq!(
            build_and_run_multi("resource-native-views-whole", &project, "main.align")
                .status
                .code(),
            Some(42),
        );
        let per_unit = build_per_unit_multi("resource-native-views-units", &project, "main.align");
        let producer_mir = align_mir::print::program_to_string(&per_unit.unit("pkg.db").mir);
        assert!(
            producer_mir.contains("StrUtf8, empty_null=true, nonnegative=true, align=1, utf8=true"),
            "producer MIR:\n{producer_mir}"
        );
        assert!(
            producer_mir.contains(
                "Slice(Int(IntTy { bits: 64, signed: true })), empty_null=true, nonnegative=true, align=8, utf8=false"
            ),
            "producer MIR:\n{producer_mir}"
        );
        assert_eq!(per_unit.link_and_run().status.code(), Some(42),);
    }
}

#[test]
fn resource_drop_is_exactly_once_across_moves_returns_and_into_raw() {
    let counting_internal = "\
module pkg.db.internal.resource
pub fn drop_conn(handle: raw) {
  unsafe {
    raw.free(handle)
    print(101)
  }
}
";
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub Holder { owner: conn }
pub MaybeConn { Some(conn), None }
pub fn open() -> conn { unsafe { return resource.from_raw(raw.alloc(8)) } }
pub fn consume(owner: conn) {}
pub fn early() { owner := open(); return }
pub fn fallthrough() { owner := open() }
pub fn returned() -> conn { owner := open(); return owner }
pub fn replaced() { mut owner := open(); owner = open() }
pub fn aggregate() { holder := Holder { owner: open() } }
pub fn sum_value() { value := MaybeConn.Some(open()) }
pub fn optional(flag: bool) -> Option<conn> {
  if flag { return Some(open()) }
  return None
}
pub fn option_drop() { value := optional(true) }
pub fn option_else() { owner := optional(true) else { return } }
pub fn fallible(flag: bool) -> Result<conn, Error> {
  if flag { return Ok(open()) }
  return Err(error(1))
}
fn keep_error(value: Error) -> Error = value
pub fn try_drop() -> Result<(), Error> { owner := fallible(true)?; return Ok(()) }
pub fn try_early() -> Result<(), Error> { held := open(); owner := fallible(false)?; consume(owner); return Ok(()) }
pub fn map_drop() { mapped := fallible(true).map_err(keep_error) }
pub fn selected(flag: bool) { owner := if flag { open() } else { open() } }
pub fn looped() {
  mut owner := open()
  mut done := false
  loop {
    if done { break }
    owner = open()
    done = true
  }
}
pub fn transfer() {
  owner := open()
  unsafe {
    handle := resource.into_raw(owner)
    raw.free(handle)
  }
}
";
    let project = [
        ("pkg/db/internal/resource.align", counting_internal),
        ("pkg/db.align", root),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 { first := pkg.db.open(); moved := first; pkg.db.consume(moved); pkg.db.early(); pkg.db.fallthrough(); returned := pkg.db.returned(); pkg.db.consume(returned); pkg.db.replaced(); pkg.db.aggregate(); pkg.db.sum_value(); pkg.db.option_drop(); pkg.db.option_else(); tried := pkg.db.try_drop(); early_result := pkg.db.try_early(); pkg.db.map_drop(); pkg.db.selected(true); pkg.db.looped(); pkg.db.transfer(); return 0 }\n",
        ),
    ];
    let differential = diff_check_multi("resource-drop-count", &project, "main.align");
    assert_eq!(
        differential.whole_errors, differential.per_unit_errors,
        "whole:\n{}\nper-unit:\n{}",
        differential.whole_diags, differential.per_unit_diags
    );
    assert!(!differential.whole_errors, "{}", differential.whole_diags);
    if backend_available() {
        let whole = build_and_run_multi("resource-drop-count-whole", &project, "main.align");
        assert!(
            whole.status.success(),
            "{}",
            String::from_utf8_lossy(&whole.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&whole.stdout), "101\n".repeat(16));

        let per_unit = build_per_unit_multi("resource-drop-count-units", &project, "main.align")
            .link_and_run();
        assert!(
            per_unit.status.success(),
            "{}",
            String::from_utf8_lossy(&per_unit.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&per_unit.stdout),
            "101\n".repeat(16)
        );
    }
}

#[test]
fn dependent_resources_drop_child_before_parent_on_every_scope_exit() {
    let internal = r#"module pkg.db.internal.resource
pub fn drop_parent(handle: raw) {
  unsafe {
    print(1)
    raw.free(handle)
  }
}

pub fn drop_child(handle: raw) {
  unsafe {
    parent: raw := raw.load(handle, 0)
    marker: i64 := raw.load(parent, 0)
    print(if marker == 42 { 2 } else { 9 })
    raw.free(handle)
  }
}
"#;
    let root = r#"module pkg.db
import pkg.db.internal.resource

pub resource parent = pkg.db.internal.resource.drop_parent
pub resource stmt = pkg.db.internal.resource.drop_child

pub fn open_parent() -> parent {
  unsafe {
    handle := raw.alloc(8)
    raw.store(handle, 0, 42 as i64)
    return resource.from_raw(handle)
  }
}

pub fn open_child(owner: resource_ref<parent>) -> stmt {
  unsafe {
    handle := raw.alloc(8)
    raw.store(handle, 0, resource.raw(owner))
    output: stmt := resource.from_raw_borrowed(handle, owner)
    return output
  }
}

pub fn fallthrough() {
  owner := open_parent()
  dependent := open_child(resource.borrow(owner))
}

pub fn early() {
  owner := open_parent()
  dependent := open_child(resource.borrow(owner))
  return
}

fn fail() -> Result<(), Error> = Err(error(7))

pub fn try_exit() -> Result<(), Error> {
  owner := open_parent()
  dependent := open_child(resource.borrow(owner))
  fail()?
  return Ok(())
}

pub fn loop_edges() {
  mut iteration := 0
  loop {
    owner := open_parent()
    dependent := open_child(resource.borrow(owner))
    iteration = iteration + 1
    if iteration == 2 { break }
  }
}
"#;
    let project = [
        ("pkg/db/internal/resource.align", internal),
        ("pkg/db.align", root),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 { pkg.db.fallthrough(); pkg.db.early(); result := pkg.db.try_exit(); pkg.db.loop_edges(); return 42 }\n",
        ),
    ];
    let differential = diff_check_multi("resource-drop-order", &project, "main.align");
    assert_eq!(
        differential.whole_errors, differential.per_unit_errors,
        "whole:\n{}\nper-unit:\n{}",
        differential.whole_diags, differential.per_unit_diags
    );
    assert!(!differential.whole_errors, "{}", differential.whole_diags);
    if backend_available() {
        let expected = "2\n1\n".repeat(5);
        let whole = build_and_run_multi("resource-drop-order-whole", &project, "main.align");
        assert_eq!(whole.status.code(), Some(42));
        assert_eq!(String::from_utf8_lossy(&whole.stdout), expected);

        let per_unit = build_per_unit_multi("resource-drop-order-units", &project, "main.align")
            .link_and_run();
        assert_eq!(per_unit.status.code(), Some(42));
        assert_eq!(String::from_utf8_lossy(&per_unit.stdout), expected);
    }
}

#[test]
fn declaration_construction_and_transfer_contracts_fail_closed() {
    let non_public = [
        ("pkg/db/internal/resource.align", INTERNAL),
        (
            "pkg/db.align",
            "module pkg.db\nimport pkg.db.internal.resource\nresource conn = pkg.db.internal.resource.drop_conn\n",
        ),
        ("main.align", "module main\nimport pkg.db\nfn main() -> i32 = 0\n"),
    ];
    assert_rejected(
        "resource-public",
        &non_public,
        "resource declaration must be `pub`",
    );

    let wrong_subtree = [
        ("pkg/db/internal/resource.align", INTERNAL),
        (
            "pkg/db.align",
            "module pkg.db\npub fn drop_conn(handle: raw) { unsafe { raw.free(handle) } }\npub resource conn = pkg.db.drop_conn\n",
        ),
        ("main.align", "module main\nimport pkg.db\nfn main() -> i32 = 0\n"),
    ];
    assert_rejected(
        "resource-hook-subtree",
        &wrong_subtree,
        "must be in the declaring module's",
    );

    let bad_signature_internal = "\
module pkg.db.internal.resource
pub fn drop_conn(handle: i64) { unsafe {} }
";
    let bad_signature = [
        ("pkg/db/internal/resource.align", bad_signature_internal),
        ("pkg/db.align", ROOT),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 = 0\n",
        ),
    ];
    assert_rejected(
        "resource-hook-signature",
        &bad_signature,
        "non-generic `pub fn(raw) -> ()`",
    );

    let missing_expected_root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub fn bad() { unsafe { owner := resource.from_raw(raw.alloc(8)); print(resource.borrow(owner)) } }
";
    let missing_expected = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", missing_expected_root),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 = 0\n",
        ),
    ];
    assert_rejected(
        "resource-construction-expected",
        &missing_expected,
        "needs an expected concrete resource type",
    );

    let unsafe_required_root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub fn bad() -> conn { return resource.from_raw(raw.alloc(8)) }
";
    let unsafe_required = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", unsafe_required_root),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 = 0\n",
        ),
    ];
    assert_rejected(
        "resource-construction-unsafe",
        &unsafe_required,
        "is an unsafe operation",
    );

    let borrowed_transfer_root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub fn bad(borrow owner: conn) -> raw { unsafe { return resource.into_raw(owner) } }
";
    let borrowed_transfer = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", borrowed_transfer_root),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 = 0\n",
        ),
    ];
    assert_rejected(
        "resource-transfer-borrowed-param",
        &borrowed_transfer,
        "standalone owned local or by-value resource parameter",
    );
}

#[test]
fn mutable_call_aliasing_is_recursive_and_argument_order_independent() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub resource stmt = pkg.db.internal.resource.drop_conn
pub RefHolder { reference: resource_ref<conn> }
pub fn open() -> conn { unsafe { return resource.from_raw(raw.alloc(8)) } }
pub fn prepare(parent: resource_ref<conn>) -> stmt { unsafe { return resource.from_raw_borrowed(raw.alloc(8), parent) } }
pub fn first(borrow mut owner: conn, peer: RefHolder) {}
pub fn second(peer: RefHolder, borrow mut owner: conn) {}
pub fn child_peer(borrow mut owner: conn, child: stmt) {}
";
    for (name, body) in [
        (
            "resource-alias-first",
            "mut owner := pkg.db.open(); holder := pkg.db.RefHolder { reference: resource.borrow(owner) }; pkg.db.first(owner, holder)",
        ),
        (
            "resource-alias-second",
            "mut owner := pkg.db.open(); holder := pkg.db.RefHolder { reference: resource.borrow(owner) }; pkg.db.second(holder, owner)",
        ),
        (
            "resource-alias-child",
            "mut owner := pkg.db.open(); child := pkg.db.prepare(resource.borrow(owner)); pkg.db.child_peer(owner, child)",
        ),
    ] {
        let entry = format!("module main\nimport pkg.db\nfn main() -> i32 {{ {body}; return 0 }}\n");
        let project = [
            ("pkg/db/internal/resource.align", INTERNAL),
            ("pkg/db.align", root),
            ("main.align", entry.as_str()),
        ];
        assert_rejected(name, &project, "aliases argument");
    }
}

#[test]
fn imported_and_indirect_results_preserve_resource_generations() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub resource stmt = pkg.db.internal.resource.drop_conn
pub fn open() -> conn { unsafe { return resource.from_raw(raw.alloc(8)) } }
pub fn prepare(parent: resource_ref<conn>) -> stmt { unsafe { return resource.from_raw_borrowed(raw.alloc(8), parent) } }
pub fn echo_ref(reference: resource_ref<conn>) -> resource_ref<conn> = reference
pub fn echo_stmt(child: stmt) -> stmt = child
";
    for (name, body) in [
        (
            "resource-return-ref-direct",
            "owner := pkg.db.open(); reference := pkg.db.echo_ref(resource.borrow(owner)); moved := owner; print(pkg.db.echo_ref(reference)); print(resource.borrow(moved))",
        ),
        (
            "resource-return-ref-indirect",
            "owner := pkg.db.open(); identity := pkg.db.echo_ref; reference := identity(resource.borrow(owner)); moved := owner; print(identity(reference)); print(resource.borrow(moved))",
        ),
        (
            "resource-return-child-indirect",
            "parent := pkg.db.open(); child := pkg.db.prepare(resource.borrow(parent)); identity := pkg.db.echo_stmt; retained := identity(child); moved := parent; print(resource.borrow(retained)); print(resource.borrow(moved))",
        ),
    ] {
        let entry = format!("module main\nimport pkg.db\nfn main() -> i32 {{ {body}; return 0 }}\n");
        let project = [
            ("pkg/db/internal/resource.align", INTERNAL),
            ("pkg/db.align", root),
            ("main.align", entry.as_str()),
        ];
        assert_rejected(name, &project, "while dependent resource/reference");
    }
}

#[test]
fn captured_resource_references_preserve_joined_owner_generations() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub fn open() -> conn { unsafe { return resource.from_raw(raw.alloc(8)) } }
pub fn present(reference: resource_ref<conn>) -> bool { unsafe { return !resource.raw(reference).is_null() } }
";
    for (name, body) in [
        (
            "resource-capture-direct",
            "owner := pkg.db.open(); reference := resource.borrow(owner); callback := fn { reference }; moved := owner; print(pkg.db.present(callback())); print(resource.borrow(moved))",
        ),
        (
            "resource-capture-moved-function",
            "owner := pkg.db.open(); reference := resource.borrow(owner); callback := fn { reference }; moved_callback := callback; moved := owner; print(pkg.db.present(moved_callback())); print(resource.borrow(moved))",
        ),
        (
            "resource-capture-target-join",
            "left := pkg.db.open(); right := pkg.db.open(); left_ref := resource.borrow(left); right_ref := resource.borrow(right); mut callback := fn { left_ref }; if true { callback = fn { right_ref } }; moved := left; print(pkg.db.present(callback())); print(resource.borrow(moved))",
        ),
    ] {
        let entry =
            format!("module main\nimport pkg.db\nfn main() -> i32 {{ {body}; return 0 }}\n");
        let project = [
            ("pkg/db/internal/resource.align", INTERNAL),
            ("pkg/db.align", root),
            ("main.align", entry.as_str()),
        ];
        assert_rejected(name, &project, "while dependent resource/reference");
    }
}

#[test]
fn raw_views_cannot_escape_their_resource_generation() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub fn bad() -> str {
  owner: conn := unsafe { resource.from_raw(raw.alloc(8)) }
  reference := resource.borrow(owner)
  unsafe {
    text: str := resource.view_from_raw(reference, resource.raw(reference), 0) else { return \"\" }
    return text
  }
}
";
    let project = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", root),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 = 0\n",
        ),
    ];
    assert_rejected("resource-view-escape", &project, "borrows local storage");
}

#[test]
fn returned_raw_view_can_borrow_caller_resource_generation() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub fn open() -> conn {
  unsafe {
    pointer := raw.alloc(8)
    raw.store(pointer, 0, 42 as u8)
    return resource.from_raw(pointer)
  }
}
pub fn view(borrow owner: conn) -> Result<slice<u8>, Error> {
  unsafe {
    reference := resource.borrow(owner)
    bytes: slice<u8> := resource.view_from_raw(reference, resource.raw(reference), 8) else {
      return Err(Error.Invalid)
    }
    chosen := if true { bytes } else { return Err(Error.Invalid) }
    selected := match Some(chosen) {
      Some(view) => view
      None => { return Err(Error.Invalid) }
    }
    return Ok(selected)
  }
}
pub fn view_option(borrow owner: conn) -> Option<slice<u8>> {
  unsafe {
    reference := resource.borrow(owner)
    return resource.view_from_raw(reference, resource.raw(reference), 8)
  }
}
pub fn view_forward(borrow owner: conn) -> Result<slice<u8>, Error> = Ok(view(owner)?)
";
    let entry = "\
module main
import pkg.db
fn main() -> i32 {
  owner := pkg.db.open()
  first: slice<u8> := pkg.db.view_option(owner) else { return 1 }
  if first[0] != 42 { return 2 }
  bytes: slice<u8> := pkg.db.view_forward(owner) else { return 3 }
  return bytes[0] as i32
}
";
    let project = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", root),
        ("main.align", entry),
    ];
    let differential = diff_check_multi("resource-view-return-borrow", &project, "main.align");
    assert!(!differential.whole_errors, "{}", differential.whole_diags);
    assert!(!differential.per_unit_errors, "{}", differential.per_unit_diags);
    if backend_available() {
        assert_eq!(
            build_and_run_multi("resource-view-return-borrow-whole", &project, "main.align")
                .status
                .code(),
            Some(42),
        );
        assert_eq!(
            build_per_unit_multi("resource-view-return-borrow-units", &project, "main.align")
                .link_and_run()
                .status
                .code(),
            Some(42),
        );
    }
}

#[test]
fn returned_raw_view_keeps_caller_resource_generation_live() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub fn open() -> conn { unsafe { return resource.from_raw(raw.alloc(8)) } }
pub fn view(borrow owner: conn) -> Result<slice<u8>, Error> {
  unsafe {
    reference := resource.borrow(owner)
    bytes: slice<u8> := resource.view_from_raw(reference, resource.raw(reference), 8) else {
      return Err(Error.Invalid)
    }
    return Ok(bytes)
  }
}
pub fn touch(borrow mut owner: conn) {}
";
    for (name, body, needle) in [
        (
            "move",
            "owner := pkg.db.open(); bytes := pkg.db.view(owner) else { return 1 }; moved := owner; return bytes[0] as i32",
            "use of invalidated borrow 'bytes'",
        ),
        (
            "mutable-call",
            "mut owner := pkg.db.open(); bytes := pkg.db.view(owner) else { return 1 }; pkg.db.touch(owner); return bytes[0] as i32",
            "use of invalidated borrow 'bytes'",
        ),
        (
            "replacement",
            "mut owner := pkg.db.open(); bytes := pkg.db.view(owner) else { return 1 }; owner = pkg.db.open(); return bytes[0] as i32",
            "use of invalidated borrow 'bytes'",
        ),
    ] {
        let entry = format!("module main\nimport pkg.db\nfn main() -> i32 {{ {body} }}\n");
        let project = [
            ("pkg/db/internal/resource.align", INTERNAL),
            ("pkg/db.align", root),
            ("main.align", entry.as_str()),
        ];
        assert_rejected(name, &project, needle);
    }
}

#[test]
fn independent_buffer_views_can_accompany_a_resource_field() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub fn open() -> conn { unsafe { return resource.from_raw(raw.alloc(8)) } }
pub Pair { device: conn, scratch: buffer, second: buffer }
pub fn write(borrow device: conn, borrow mut bytes: slice<u8>, borrow mut other: slice<u8>) {
  bytes.set_u8(0, 41)
  other.set_u8(0, 42)
}
pub fn update(borrow mut pair: Pair) {
  mut bytes := pair.scratch.bytes()
  mut other := pair.second.bytes()
  write(pair.device, bytes, other)
}
";
    let entry = "\
module main
import pkg.db
fn main() -> i32 {
  mut pair := pkg.db.Pair {
    device: pkg.db.open(),
    scratch: buffer.filled(1, 0),
    second: buffer.filled(1, 0),
  }
  pkg.db.update(pair)
  if pair.scratch.bytes().u8(0) != 41 { return 1 }
  if pair.second.bytes().u8(0) != 42 { return 2 }
  return 0
}
";
    let project = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", root),
        ("main.align", entry),
    ];
    let result = diff_check_multi("independent-buffer-resource-siblings", &project, "main.align");
    assert!(!result.whole_errors, "whole:\n{}", result.whole_diags);
    assert!(!result.per_unit_errors, "per-unit:\n{}", result.per_unit_diags);
    if backend_available() {
        assert_eq!(
            build_and_run_multi("independent-buffer-resource-whole", &project, "main.align")
                .status
                .code(),
            Some(0),
        );
        assert_eq!(
            build_per_unit_multi("independent-buffer-resource-units", &project, "main.align")
                .link_and_run()
                .status
                .code(),
            Some(0),
        );
    }
}

#[test]
fn resource_sibling_exemption_requires_an_owned_view_origin() {
    let base = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub Pair { device: conn, scratch: buffer, second: buffer }
pub fn resource_view(borrow device: conn) -> Option<slice<u8>> {
  unsafe {
    reference := resource.borrow(device)
    return resource.view_from_raw(reference, resource.raw(reference), 8)
  }
}
pub fn redirect(borrow mut dst: slice<u8>, source: slice<u8>) { dst = source }
pub fn write(borrow device: conn, borrow mut bytes: slice<u8>, borrow mut other: slice<u8>) {}
";
    for (name, body) in [
        ("resource-backed", "mut bytes := pair.scratch.bytes()\n  bytes = resource_view(pair.device) else { return }\n  mut other := pair.second.bytes()\n  write(pair.device, bytes, other)"),
        ("rebound", "mut bytes := pair.scratch.bytes()\n  mut other := pair.second.bytes()\n  redirect(bytes, other)\n  write(pair.device, bytes, other)"),
        ("duplicated", "mut bytes := pair.scratch.bytes()\n  mut other := bytes\n  write(pair.device, bytes, other)"),
    ] {
        let root = format!("{base}pub fn update(borrow mut pair: Pair) {{\n  {body}\n}}\n");
        let project = [
            ("pkg/db/internal/resource.align", INTERNAL),
            ("pkg/db.align", root.as_str()),
            ("main.align", "module main\nimport pkg.db\nfn main() {}\n"),
        ];
        assert_rejected(name, &project, "aliases argument");
    }
}

#[test]
fn resource_sibling_type_graph_keeps_borrowing_carriers_conservative() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub DeviceAndView { device: conn, view: slice<u8> }
pub Pair { owner: DeviceAndView, scratch: buffer }
pub fn write(borrow owner: DeviceAndView, borrow mut bytes: slice<u8>) {}
pub fn update(borrow mut pair: Pair) {
  mut bytes := pair.scratch.bytes()
  write(pair.owner, bytes)
}
";
    let project = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", root),
        ("main.align", "module main\nimport pkg.db\nfn main() {}\n"),
    ];
    assert_rejected("resource-carrier-with-view", &project, "aliases argument");
}

#[test]
fn nested_resource_only_field_is_disjoint_from_owned_buffer_fields() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub fn open() -> conn { unsafe { return resource.from_raw(raw.alloc(8)) } }
pub Device { handle: conn, serial: i64 }
pub Pair { device: Device, scratch: buffer, second: buffer }
pub fn write(borrow mut bytes: slice<u8>, borrow device: conn, borrow mut other: slice<u8>) {
  bytes.set_u8(0, 17)
  other.set_u8(0, 19)
}

pub fn update(borrow mut pair: Pair) {
  mut bytes := pair.scratch.bytes()
  mut other := pair.second.bytes()
  write(bytes, pair.device.handle, other)
}
";
    let entry = "\
module main
import pkg.db
fn main() -> i32 {
  mut pair := pkg.db.Pair {
    device: pkg.db.Device { handle: pkg.db.open(), serial: 7 },
    scratch: buffer.filled(1, 0),
    second: buffer.filled(1, 0),
  }
  pkg.db.update(pair)
  if pair.scratch.bytes().u8(0) != 17 { return 1 }
  if pair.second.bytes().u8(0) != 19 { return 2 }
  return 0
}
";
    let project = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", root),
        ("main.align", entry),
    ];
    let result = diff_check_multi("nested-resource-owned-buffers", &project, "main.align");
    assert!(!result.whole_errors, "whole:\n{}", result.whole_diags);
    assert!(!result.per_unit_errors, "per-unit:\n{}", result.per_unit_diags);
    if backend_available() {
        assert_eq!(
            build_and_run_multi("nested-resource-owned-buffers-whole", &project, "main.align")
                .status
                .code(),
            Some(0),
        );
        assert_eq!(
            build_per_unit_multi("nested-resource-owned-buffers-units", &project, "main.align")
                .link_and_run()
                .status
                .code(),
            Some(0),
        );
    }
}

#[test]
fn reachable_return_alternatives_keep_local_storage_rejection() {
    for (name, parameter, value) in [
        ("else", "source: Option<slice<u8>>", "source else { local[0..1] }"),
        ("if", "source: slice<u8>", "if true { source } else { local[0..1] }"),
        (
            "match",
            "source: Option<slice<u8>>",
            "match source { Some(view) => view, None => local[0..1] }",
        ),
    ] {
        let entry = format!(
            "fn bad({parameter}) -> slice<u8> {{ local := [42 as u8]; return {value} }}\nfn main() -> i32 = 0\n"
        );
        let project = [("main.align", entry.as_str())];
        assert_rejected(name, &project, "views a local array");
    }
}

#[test]
fn resources_are_rejected_at_ffi_display_equality_and_dynamic_collection_boundaries() {
    let ffi_root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
extern \"C\" fn foreign(owner: conn)
";
    let ffi = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", ffi_root),
        (
            "main.align",
            "module main\nimport pkg.db\nfn main() -> i32 = 0\n",
        ),
    ];
    assert_rejected("resource-ffi", &ffi, "not an FFI-safe");

    for (name, statement, needle) in [
        ("resource-print", "print(owner)", "'print' expects"),
        (
            "resource-equality",
            "print(owner == owner)",
            "has no equality",
        ),
        (
            "resource-dynamic-array",
            "values := [owner].to_array(); print(values.len())",
            "cannot be an element of a fixed array",
        ),
    ] {
        let entry = format!(
            "module main\nimport pkg.db\nfn main() -> i32 {{ owner := pkg.db.open(); {statement}; return 0 }}\n"
        );
        let project = files(&entry);
        assert_rejected(name, &project, needle);
    }
}

#[test]
fn tagged_resource_only_fields_keep_sibling_buffer_storage_independent() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub fn open() -> conn { unsafe { return resource.from_raw(raw.alloc(8)) } }
pub Choice { Device(conn), Empty }
pub SumPair { device: Choice, scratch: buffer }
pub OptionPair { device: Option<conn>, scratch: buffer }
pub fn write_sum(borrow device: Choice, borrow mut bytes: slice<u8>) { bytes.set_u8(0, 23) }
pub fn write_option(borrow device: Option<conn>, borrow mut bytes: slice<u8>) { bytes.set_u8(0, 29) }
pub fn update_sum(borrow mut pair: SumPair) {
  mut bytes := pair.scratch.bytes()
  write_sum(pair.device, bytes)
}
pub fn update_option(borrow mut pair: OptionPair) {
  mut bytes := pair.scratch.bytes()
  write_option(pair.device, bytes)
}
";
    let entry = "\
module main
import pkg.db
fn main() -> i32 {
  mut sum := pkg.db.SumPair {
    device: pkg.db.Choice.Device(pkg.db.open()),
    scratch: buffer.filled(1, 0),
  }
  mut optional := pkg.db.OptionPair {
    device: Some(pkg.db.open()),
    scratch: buffer.filled(1, 0),
  }
  pkg.db.update_sum(sum)
  pkg.db.update_option(optional)
  if sum.scratch.bytes().u8(0) != 23 { return 1 }
  if optional.scratch.bytes().u8(0) != 29 { return 2 }
  return 0
}
";
    let project = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", root),
        ("main.align", entry),
    ];
    let result = diff_check_multi("tagged-resource-owned-buffer", &project, "main.align");
    assert!(!result.whole_errors, "whole:\n{}", result.whole_diags);
    assert!(!result.per_unit_errors, "per-unit:\n{}", result.per_unit_diags);
    if backend_available() {
        assert_eq!(
            build_and_run_multi("tagged-resource-owned-buffer-whole", &project, "main.align")
                .status
                .code(),
            Some(0),
        );
        assert_eq!(
            build_per_unit_multi("tagged-resource-owned-buffer-units", &project, "main.align")
                .link_and_run()
                .status
                .code(),
            Some(0),
        );
    }
}

#[test]
fn generic_resource_sibling_uses_instantiated_borrow_leaves() {
    let root = "\
module pkg.db
import pkg.db.internal.resource
pub resource conn = pkg.db.internal.resource.drop_conn
pub fn open() -> conn { unsafe { return resource.from_raw(raw.alloc(8)) } }
pub Pair<T> { device: T, scratch: buffer }
pub fn write<T>(borrow device: T, borrow mut bytes: slice<u8>) { bytes.set_u8(0, 37) }
pub fn update<T>(borrow mut pair: Pair<T>) {
  mut bytes := pair.scratch.bytes()
  write(pair.device, bytes)
}
";
    let entry = "\
module main
import pkg.db
fn main() -> i32 {
  mut pair := pkg.db.Pair { device: pkg.db.open(), scratch: buffer.filled(1, 0) }
  pkg.db.update(pair)
  if pair.scratch.bytes().u8(0) != 37 { return 1 }
  return 0
}
";
    let project = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", root),
        ("main.align", entry),
    ];
    let result = diff_check_multi("generic-resource-owned-buffer", &project, "main.align");
    assert!(!result.whole_errors, "whole:\n{}", result.whole_diags);
    assert!(!result.per_unit_errors, "per-unit:\n{}", result.per_unit_diags);
    if backend_available() {
        assert_eq!(
            build_and_run_multi("generic-resource-owned-buffer-whole", &project, "main.align")
                .status
                .code(),
            Some(0),
        );
        assert_eq!(
            build_per_unit_multi("generic-resource-owned-buffer-units", &project, "main.align")
                .link_and_run()
                .status
                .code(),
            Some(0),
        );
    }
}

#[test]
fn generic_borrowing_sibling_does_not_gain_resource_exemption() {
    let root = "\
module pkg.db
pub Pair<T> { device: T, scratch: buffer }
pub fn write<T>(borrow device: T, borrow mut bytes: slice<u8>) {}
pub fn update<T>(borrow mut pair: Pair<T>) {
  mut bytes := pair.scratch.bytes()
  write(pair.device, bytes)
}
";
    let entry = "\
module main
import pkg.db
fn main() {
  mut backing := buffer.filled(1, 0)
  mut pair := pkg.db.Pair { device: backing.bytes(), scratch: buffer.filled(1, 0) }
  pkg.db.update(pair)
}
";
    let project = [("pkg/db.align", root), ("main.align", entry)];
    assert_rejected("generic-borrowing-sibling", &project, "aliases argument");
}

#[test]
fn shared_resource_sum_graph_keeps_sibling_proof() {
    let mut root = String::from("module pkg.db\nimport pkg.db.internal.resource\npub resource conn = pkg.db.internal.resource.drop_conn\n");
    root.push_str("pub Choice0 { Device(conn), Empty }\n");
    for depth in 1..=8 {
        root.push_str(&format!(
            "pub Choice{depth} {{ Left(Choice{}), Right(Choice{}) }}\n",
            depth - 1,
            depth - 1,
        ));
    }
    root.push_str("pub Pair { device: Choice8, scratch: buffer }\n");
    root.push_str("pub fn write(borrow device: Choice8, borrow mut bytes: slice<u8>) {}\n");
    root.push_str("pub fn update(borrow mut pair: Pair) { mut bytes := pair.scratch.bytes(); write(pair.device, bytes) }\n");
    let project = [
        ("pkg/db/internal/resource.align", INTERNAL),
        ("pkg/db.align", root.as_str()),
        ("main.align", "module main\nimport pkg.db\nfn main() {}\n"),
    ];
    let result = diff_check_multi("shared-resource-sum-graph", &project, "main.align");
    assert!(!result.whole_errors, "whole:\n{}", result.whole_diags);
    assert!(!result.per_unit_errors, "per-unit:\n{}", result.per_unit_diags);
}

/// Request 155: a record that combines a `resource_ref` with owned fields is a Move payload whose
/// every leaf is individually borrow-bindable, so a borrowed `match` projects it in place. The
/// matrix covers the field kinds and sum carriers named by the request, plus the whole-element
/// indexed shared borrow of a fixed record array, which shares the payload classifier. `run_cases`
/// constructs the
/// owner and every carrier, then matches each twice: the matches must allocate and free nothing,
/// and every owned byte is released once the carriers and the owner drop.
const BORROWED_RESOURCE_RECORD_MATCH: &str = "\
module main
import pkg.db
extern \"C\" fn align_rt_requested_live_reset()
extern \"C\" fn align_rt_requested_live_bytes() -> i64
extern \"C\" fn align_rt_alloc_count() -> i64
extern \"C\" fn align_rt_free_count() -> i64
Row { label: string, n: i64 }
PC { owner: resource_ref<pkg.db.conn>, n: i64 }
PS { owner: resource_ref<pkg.db.conn>, s: string }
PA { owner: resource_ref<pkg.db.conn>, values: array<i64> }
PR { owner: resource_ref<pkg.db.conn>, rows: array<Row> }
PSA { owner: resource_ref<pkg.db.conn>, path: string, values: array<i64> }
Plain { s: string, values: array<i64> }
Outer { inner: PS, extra: array<string> }
Choice { Full(PSA), Empty }
Rows { rows: [PS; 2] }
fn present(reference: resource_ref<pkg.db.conn>) -> i64 = if pkg.db.present(reference) { 1 } else { 100 }
fn fc(borrow v: Option<PC>) -> i64 = match v { Some(x) => present(x.owner) + x.n, None => 0 }
fn fs(borrow v: Option<PS>) -> i64 = match v { Some(x) => present(x.owner) + x.s.len(), None => 0 }
fn fa(borrow v: Option<PA>) -> i64 = match v { Some(x) => present(x.owner) + x.values.len(), None => 0 }
fn fr(borrow v: Option<PR>) -> i64 = match v { Some(x) => present(x.owner) + x.rows[0].label.len() + x.rows[0].n, None => 0 }
fn fsa(borrow v: Option<PSA>) -> i64 = match v { Some(x) => present(x.owner) + x.path.len() + x.values.len(), None => 0 }
fn fp(borrow v: Option<Plain>) -> i64 = match v { Some(x) => x.s.len() + x.values.len(), None => 0 }
fn fo(borrow v: Option<Outer>) -> i64 = match v { Some(x) => present(x.inner.owner) + x.inner.s.len() + x.extra.len(), None => 0 }
fn fres(borrow v: Result<PSA, Error>) -> i64 = match v { Ok(x) => present(x.owner) + x.path.len(), Err(_) => 0 }
fn fsum(borrow v: Choice) -> i64 = match v { Full(x) => present(x.owner) + x.values.len(), Empty => 0 }
fn reference_of(borrow v: Option<PS>) -> Option<resource_ref<pkg.db.conn>> = match v { Some(x) => Some(x.owner), None => None }
fn inspect(borrow p: PS) -> i64 = present(p.owner) + p.s.len()
fn element_owner(borrow p: PS) -> resource_ref<pkg.db.conn> = p.owner
fn fixed(borrow v: Rows) -> i64 = inspect(v.rows[1])
fn fixed_owner(borrow v: Rows) -> resource_ref<pkg.db.conn> = element_owner(v.rows[0])
fn rows() -> array<Row> {
  mut values: array_builder<Row> := array_builder()
  values.push(Row { label: \"xy\".clone(), n: 3 })
  return values.build()
}
fn strings() -> array<string> {
  mut values: array_builder<string> := array_builder()
  values.push(\"a\".clone())
  values.push(\"b\".clone())
  return values.build()
}
fn run_cases() -> i32 {
  owner := pkg.db.open()
  r := resource.borrow(owner)
  vc: Option<PC> := Some(PC { owner: r, n: 4 })
  vs: Option<PS> := Some(PS { owner: r, s: \"abc\".clone() })
  va: Option<PA> := Some(PA { owner: r, values: [1, 2].to_array() })
  vr: Option<PR> := Some(PR { owner: r, rows: rows() })
  vsa: Option<PSA> := Some(PSA { owner: r, path: \"path\".clone(), values: [1].to_array() })
  vp: Option<Plain> := Some(Plain { s: \"pq\".clone(), values: [1, 2, 3].to_array() })
  vo: Option<Outer> := Some(Outer { inner: PS { owner: r, s: \"q\".clone() }, extra: strings() })
  vres: Result<PSA, Error> := Ok(PSA { owner: r, path: \"zz\".clone(), values: [1].to_array() })
  vsum := Choice.Full(PSA { owner: r, path: \"z\".clone(), values: [1, 2].to_array() })
  none: Option<PS> := None
  fixed_rows := Rows { rows: [PS { owner: r, s: \"one\".clone() }, PS { owner: r, s: \"five!\".clone() }] }
  before := unsafe { align_rt_alloc_count() }
  before_free := unsafe { align_rt_free_count() }
  if fc(vc) != 5 || fc(vc) != 5 { return 1 }
  if fs(vs) != 4 || fs(vs) != 4 { return 2 }
  if fa(va) != 3 || fa(va) != 3 { return 3 }
  if fr(vr) != 6 || fr(vr) != 6 { return 4 }
  if fsa(vsa) != 6 || fsa(vsa) != 6 { return 5 }
  if fp(vp) != 5 || fp(vp) != 5 { return 6 }
  if fo(vo) != 4 || fo(vo) != 4 { return 7 }
  if fres(vres) != 3 || fres(vres) != 3 { return 8 }
  if fsum(vsum) != 3 || fsum(vsum) != 3 { return 9 }
  if fs(none) != 0 { return 10 }
  if fixed(fixed_rows) != 6 || fixed(fixed_rows) != 6 || inspect(fixed_rows.rows[0]) != 4 { return 13 }
  if present(fixed_owner(fixed_rows)) != 1 || present(element_owner(fixed_rows.rows[1])) != 1 { return 14 }
  reference := match reference_of(vs) { Some(found) => present(found), None => 0 }
  if reference != 1 { return 11 }
  if fs(vs) != 4 || fo(vo) != 4 { return 12 }
  if unsafe { align_rt_alloc_count() } != before || unsafe { align_rt_free_count() } != before_free { return 20 }
  return 0
}
fn main() -> i32 {
  unsafe { align_rt_requested_live_reset() }
  status := run_cases()
  if status != 0 { return status }
  if unsafe { align_rt_requested_live_bytes() } != 0 { return 21 }
  return 42
}
";

#[test]
fn borrowed_match_projects_records_mixing_resource_references_and_owned_fields() {
    let project = files(BORROWED_RESOURCE_RECORD_MATCH);
    let differential = diff_check_multi("borrowed-resource-record", &project, "main.align");
    assert!(
        !differential.whole_errors && !differential.per_unit_errors,
        "whole:\n{}\nper-unit:\n{}",
        differential.whole_diags,
        differential.per_unit_diags
    );
    let rendered = whole_mir_multi("borrowed-resource-record-mir", &project, "main.align");
    let fixed = rendered
        .split("fn fixed_owner(")
        .nth(1)
        .and_then(|body| body.split("\nfn ").next())
        .unwrap_or_else(|| panic!("MIR for fixed_owner:\n{rendered}"));
    assert!(
        fixed.contains("borrow-element borrow slot0.0[0_i64]") && fixed.contains("borrow=Roots { params: [0]"),
        "the fixed element must be borrowed in place and the returned reference rooted in the holder:\n{fixed}"
    );
    assert!(!fixed.contains("drop "), "the fixed element borrow must not gain cleanup:\n{fixed}");
    for function in ["fs", "fsa", "fo", "fres", "fsum"] {
        let body = rendered
            .split(&format!("fn {function}("))
            .nth(1)
            .and_then(|body| body.split("\nfn ").next())
            .unwrap_or_else(|| panic!("MIR for {function}:\n{rendered}"));
        assert!(body.contains("borrow slot"), "{function} must project in place:\n{body}");
        for forbidden in ["enum_payload(", "null ", "drop "] {
            assert!(
                !body.contains(forbidden),
                "{function} must not extract, null, or drop the borrowed payload ({forbidden}):\n{body}"
            );
        }
    }
    if backend_available() {
        assert_eq!(
            build_and_run_multi("borrowed-resource-record-whole", &project, "main.align")
                .status
                .code(),
            Some(42),
        );
        assert_eq!(
            build_per_unit_multi("borrowed-resource-record-units", &project, "main.align")
                .link_and_run()
                .status
                .code(),
            Some(42),
        );
    }
}

#[test]
fn borrowed_resource_record_projection_keeps_ownership_and_provenance_rules() {
    const DECLS: &str = "module main\nimport pkg.db\nPS { owner: resource_ref<pkg.db.conn>, s: string }\nHolder { item: PS }\nRows { rows: [PS; 1] }\nfn take(value: PS) -> i64 = 1\nfn sink(owner: pkg.db.conn) {}\nfn consume(rows: Rows) {}\nfn element_owner(borrow p: PS) -> resource_ref<pkg.db.conn> = p.owner\nfn reference_of(borrow v: Option<PS>) -> Option<resource_ref<pkg.db.conn>> = match v { Some(x) => Some(x.owner), None => None }\n";
    for (name, body, needle) in [
        (
            "consume",
            "fn f(borrow v: Option<PS>) -> i64 = match v { Some(x) => take(x), None => 0 }\nfn main() {}\n",
            "cannot move a borrowed match payload projection",
        ),
        (
            "rebind",
            "fn f(borrow v: Option<PS>) -> i64 = match v { Some(x) => { y := x; 1 }, None => 0 }\nfn main() {}\n",
            "cannot move a borrowed match payload projection",
        ),
        (
            "return-whole",
            "fn f(borrow v: Option<PS>) -> Option<PS> = match v { Some(x) => Some(x), None => None }\nfn main() {}\n",
            "cannot move a borrowed match payload projection",
        ),
        (
            "store",
            "fn f(borrow v: Option<PS>) -> i64 = match v { Some(x) => { held := Holder { item: x }; 1 }, None => 0 }\nfn main() {}\n",
            "cannot move a borrowed match payload projection",
        ),
        (
            "move-field",
            "fn f(borrow v: Option<PS>) -> string = match v { Some(x) => x.s, None => \"\".clone() }\nfn main() {}\n",
            "cannot move a field out of a borrowed match payload projection",
        ),
        (
            "local-escape",
            "fn bad() -> Option<resource_ref<pkg.db.conn>> { owner := pkg.db.open(); v: Option<PS> := Some(PS { owner: resource.borrow(owner), s: \"a\".clone() }); return reference_of(v) }\nfn main() {}\n",
            "borrows local storage",
        ),
        (
            "owner-invalidation",
            "fn main() -> i32 { owner := pkg.db.open(); v: Option<PS> := Some(PS { owner: resource.borrow(owner), s: \"a\".clone() }); found := reference_of(v); sink(owner); return match found { Some(_) => 1, None => 0 } }\n",
            "while dependent resource/reference",
        ),
        // Of several the first one declared is named, whatever order the analysis meets them in.
        (
            "owner-invalidation-of-many",
            "fn main() -> i32 { owner := pkg.db.open(); v: Option<PS> := Some(PS { owner: resource.borrow(owner), s: \"a\".clone() }); a := reference_of(v); b := reference_of(v); c := reference_of(v); d := reference_of(v); e := reference_of(v); f := reference_of(v); g := reference_of(v); h := reference_of(v); sink(owner); return match a { Some(_) => 1, None => 0 } }\n",
            "resource owner 'owner' while dependent resource/reference 'v' is live",
        ),
        (
            "fixed-element-local-escape",
            "fn bad() -> resource_ref<pkg.db.conn> { owner := pkg.db.open(); held := Rows { rows: [PS { owner: resource.borrow(owner), s: \"a\".clone() }] }; return element_owner(held.rows[0]) }\nfn main() {}\n",
            "borrows local storage",
        ),
        (
            "fixed-element-owner-invalidation",
            "fn main() -> i32 { owner := pkg.db.open(); held := Rows { rows: [PS { owner: resource.borrow(owner), s: \"a\".clone() }] }; found := element_owner(held.rows[0]); sink(owner); return if pkg.db.present(found) { 1 } else { 0 } }\n",
            "resource owner 'owner' while dependent resource/reference 'found' is live",
        ),
        (
            "fixed-element-holder-invalidation",
            "fn main() -> i32 { owner := pkg.db.open(); held := Rows { rows: [PS { owner: resource.borrow(owner), s: \"a\".clone() }] }; found := element_owner(held.rows[0]); consume(held); return if pkg.db.present(found) { 1 } else { 0 } }\n",
            "resource owner 'held' while dependent resource/reference 'found' is live",
        ),
        (
            "heap-array-element",
            "fn main() { owner := pkg.db.open(); mut values: array_builder<PS> := array_builder(); values.push(PS { owner: resource.borrow(owner), s: \"a\".clone() }) }\n",
            "field 'owner' has excluded type resource_ref",
        ),
        (
            "region-array-element",
            "fn main() { owner := pkg.db.open(); arena out { mut values: array_builder<PS> := array_builder(out); values.push(PS { owner: resource.borrow(owner), s: \"a\".clone() }) } }\n",
            "field 'owner' is a native resource",
        ),
        (
            "owned-resource-field",
            "Owned { owner: pkg.db.conn, s: string }\nfn f(borrow v: Option<Owned>) -> i64 = match v { Some(x) => 1, None => 0 }\nfn main() {}\n",
            "cannot bind an unsupported Move payload through borrowed parameter 'v'",
        ),
    ] {
        let entry = format!("{DECLS}{body}");
        let project = files(&entry);
        assert_rejected(&format!("borrowed-resource-record-{name}"), &project, needle);
    }
}
