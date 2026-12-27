//! End-to-end ownership, interface and event semantics for plan 277.
#[path = "helpers/owned_fixture.rs"]
mod owned_fixture;
use align_driver::{self as driver, BuildTarget, Profile};
use std::{fs, path::Path, process::Command};

fn exercise(stage: &Path, main: &str, helper: Option<&str>, count: bool, expected: &[u8]) {
    let entry = stage.join("main.align");
    fs::write(&entry, main).unwrap();
    if let Some(helper) = helper {
        fs::write(stage.join("helper.align"), helper).unwrap();
    }
    let entry = entry.to_str().unwrap();
    let cache = driver::CacheContext::at(stage.join("cache"));
    let modes = if helper.is_some() { 4 } else { 2 };
    for mode in 0..modes {
        let mut sources = align_span::SourceMap::new();
        let programs = match mode {
            0 => {
                let checked = driver::check(&mut sources, entry, main);
                assert!(
                    !checked.diags.has_errors(),
                    "{}",
                    driver::format_diagnostics(&sources, &checked.diags)
                );
                vec![driver::lower_to_mir(&checked.hir)]
            }
            1 => {
                let built = driver::build_per_unit(&mut sources, entry, main);
                assert!(
                    !built.diags.has_errors(),
                    "{}",
                    driver::format_diagnostics(&sources, &built.diags)
                );
                built.units.into_iter().map(|u| u.mir).collect()
            }
            _ => {
                let mut built = driver::build_package(
                    &mut sources,
                    entry,
                    main,
                    &cache,
                    driver::UnitReuse::Allowed,
                );
                assert!(
                    !built.diags.has_errors(),
                    "{}",
                    driver::format_diagnostics(&sources, &built.diags)
                );
                assert!(
                    built
                        .units
                        .iter()
                        .all(|u| u.frontend.as_ref().unwrap().hit == (mode == 3))
                );
                (0..built.units.len())
                    .map(|i| built.materialize(i).unwrap().clone())
                    .collect()
            }
        };
        if !driver::backend_available() {
            continue;
        }
        let mut objects = Vec::new();
        let mut libraries = Vec::new();
        for (index, program) in programs.iter().enumerate() {
            let object = stage.join(format!("watch-{mode}-{index}.o"));
            driver::emit_object_file(
                program,
                &object,
                BuildTarget::Baseline,
                Profile::Release,
                &[],
                false,
            )
            .unwrap();
            objects.push(object);
            for library in &program.link_libs {
                if !libraries.contains(library) {
                    libraries.push(library.clone());
                }
            }
        }
        if count {
            let oracle = stage.join("descriptors.c");
            fs::write(
                &oracle,
                r#"
#include <dirent.h>
#include <stdint.h>
int64_t watch_fd_count(void) {
    DIR *dir = opendir("/dev/fd");
    if (!dir) return -1;
    int64_t count = 0;
    while (readdir(dir)) ++count;
    closedir(dir);
    return count;
}
"#,
            )
            .unwrap();
            let object = stage.join("descriptors.o");
            assert!(
                Command::new("cc")
                    .arg("-c")
                    .arg(&oracle)
                    .arg("-o")
                    .arg(&object)
                    .status()
                    .unwrap()
                    .success()
            );
            objects.push(object);
        }
        let executable = stage.join(format!("watch-{mode}"));
        driver::link_objects(
            &driver::CDriver::default(),
            &objects
                .iter()
                .map(|path| path.as_path())
                .collect::<Vec<_>>(),
            &executable,
            &libraries,
            Profile::Release,
        )
        .unwrap();
        let work = stage.join(format!("sandbox-{mode}"));
        fs::create_dir(&work).unwrap();
        let output = Command::new(executable)
            .current_dir(&work)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "mode {mode}, {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.stdout, expected);
    }
}

#[test]
fn round_trip() {
    owned_fixture::run("round_trip", |stage| {
        exercise(
            stage,
            r#"import std.fs
fn observe(borrow mut w: fs.watcher) -> Result<fs.watch_event, Error> = w.next()
fn main() -> Result<(), Error> {
    first := {
        mut watcher := fs.watch(".")?
        fs.write_file("item", "one")?
        created := arena { observe(watcher)? }
        fs.write_file("item", "changed")?
        modified := watcher.next()?
        fs.remove("item")?
        removed := watcher.next()?
        match modified.kind { Modified => print(modified.path.len()), _ => { return Err(Error.Invalid) } }
        match removed.kind { Removed => print(removed.path[1]), _ => { return Err(Error.Invalid) } }
        created
    }
    match first.kind { Created => print(first.path[0]), _ => { return Err(Error.Invalid) } }
    return Ok(())
}
"#,
            None,
            false,
            b"4\n116\n105\n",
        );
    });
}

#[test]
fn lifecycle() {
    owned_fixture::run("lifecycle", |stage| {
        exercise(
            stage,
            r#"import std.fs
extern "C" fn watch_fd_count() -> i64
extern "C" fn align_rt_requested_live_reset()
extern "C" fn align_rt_requested_live_bytes() -> i64
Holder { watcher: fs.watcher }
Choice { Held(fs.watcher), Empty }
fn pass(error: Error) -> Error = error
fn early() -> Result<(), Error> {
    watcher := fs.watch(".")?
    fs.write_file("pending", "x")?
    fs.write_file("second", "x")?
    baseline := unsafe { align_rt_requested_live_bytes() }
    event := watcher.next()?
    live := unsafe { align_rt_requested_live_bytes() }
    if live > baseline && event.path.len() == 7 { return Ok(()) }
    return Err(Error.Invalid)
}
fn exercise() -> Result<(), Error> {
    mut watcher := fs.watch(".")?
    watcher = fs.watch(".")?
    held := Holder { watcher: watcher }
    optional: Option<fs.watcher> := Some(held.watcher)
    owned := optional else { return Err(Error.Invalid) }
    choice := Choice.Held(owned)
    match choice { Held(moved) => { selected := Holder { watcher: moved } }, Empty => {} }
    conditional := if true { fs.watch(".")? } else { fs.watch(".")? }
    loop { temporary := fs.watch(".")?; break }
    mut builder: array_builder<Holder> := array_builder()
    builder.push(Holder { watcher: fs.watch(".")? })
    rows := builder.build()
    early().map_err(pass)?
    return Ok(())
}
fn main() -> i32 {
    unsafe { align_rt_requested_live_reset() }
    before := unsafe { watch_fd_count() }
    exercise() else { return 2 }
    if before < 0 || before != unsafe { watch_fd_count() } { return 3 }
    if unsafe { align_rt_requested_live_bytes() } != 0 { return 4 }
    return 0
}
"#,
            None,
            true,
            b"",
        );
    });
}

#[test]
fn transport() {
    owned_fixture::run("transport", |stage| {
        let helper = r#"module helper
import std.fs
pub fn open<T>(marker: T) -> Result<fs.watcher, Error> = fs.watch(".")
pub fn read(borrow mut w: fs.watcher) -> Result<fs.watch_event, Error> = w.next()
pub fn created(kind: fs.watch_kind) -> bool = match kind { Created => true, _ => false }
"#;
        exercise(
            stage,
            r#"import std.fs
import helper
fn main() -> Result<(), Error> {
    mut w := helper.open(1)?
    fs.write_file("a", "hello")?
    event := helper.read(w)?
    print(helper.created(event.kind))
    print(event.path.len())
    return Ok(())
}
"#,
            Some(helper),
            false,
            b"true\n1\n",
        );
    });
}

#[test]
fn ownership_and_errors() {
    owned_fixture::run("ownership_and_errors", |stage| {
        let entry = stage.join("main.align");
        for source in [
            "fn main() = fs.watch(\".\")",
            "fn consume(w: fs.watcher) {}\nfn main() {}",
            "import std.fs\nfn main() = fs.watch(false)",
            "import std.fs\nfn main() = fs.watch()",
            "import std.fs\nfn f(borrow w: fs.watcher) -> Result<fs.watch_event, Error> = w.next()\nfn main() {}",
            "import std.fs\nfn f(borrow value: Option<fs.watcher>) -> Result<fs.watch_event, Error> = match value { Some(w) => w.next(), None => Err(Error.Invalid) }\nfn main() {}",
            "import std.fs\nfn f(w: fs.watcher) -> Result<fs.watch_event, Error> = w.next(1)\nfn main() {}",
            "import std.fs\nfn f(w: fs.watcher) -> Result<fs.dir_entry, Error> = w.next()\nfn main() {}",
            "import std.fs\nfn f() -> Result<fs.watch_event, Error> = (fs.watch(\".\")?).next()\nfn main() {}",
            "import std.fs\nfn consume(w: fs.watcher) {}\nfn f(w: fs.watcher) { consume(w); event := w.next() }\nfn main() {}",
        ] {
            fs::write(&entry, source).unwrap();
            for unit in [false, true] {
                let mut sources = align_span::SourceMap::new();
                let diags = if unit {
                    driver::build_per_unit(&mut sources, entry.to_str().unwrap(), source).diags
                } else {
                    driver::check(&mut sources, entry.to_str().unwrap(), source).diags
                };
                assert!(diags.has_errors(), "accepted {source}");
            }
        }
    });
}

#[test]
fn documented_example() {
    owned_fixture::run("documented_example", |stage| {
        exercise(
            stage,
            r#"import std.fs

fn main() -> Result<(), Error> {
    watcher := fs.watch(".")?
    fs.write_file("item", "one")?
    event := watcher.next()?
    match event.kind {
        Created => print("created"),
        Modified => print("modified"),
        Removed => print("removed"),
    }
    print(event.path.len())
    return Ok(())
}
"#,
            None,
            false,
            b"created\n4\n",
        );
    });
}
