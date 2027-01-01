//! Owner tests for the persistent per-unit **frontend** cache
//! (`docs/impl/10-cache-first-optimization.md` §6.7, closure matrix P1–P34).
//!
//! The codec, key, and first-diff cells live beside the code in `src/unit_cache.rs`; the fid-space
//! and memo-complexity cells live in `src/lib.rs`. This file owns the behavioral cells: what a hit
//! serves, what a miss recomputes, what a tampered entry does, and what none of it changes.
//!
//! Every test builds into its OWN temp project directory and its OWN cache root, so nothing here
//! depends on test ordering, on the ambient `ALIGNC_CACHE`, or on the user's cache. Nothing mutates
//! the environment: a test that needs a toggle or a different `ALIGNC_CACHE` spawns `alignc`.

use align_driver::unit_cache::{self, DepState, EnvToggle, UnitEntry, UnitKey};
use align_driver::{
    build_package, build_per_unit_located, CacheContext, PackageBuild, UnitReuse,
};
use align_span::SourceMap;
use std::path::{Path, PathBuf};

// ---- harness ---------------------------------------------------------------------------------
//
// Deliberately local rather than reaching into `tests/common/mod.rs`: this is a leaf owner test,
// and the shared harness is code-tier infrastructure that one file's needs must not reshape.

/// Serializes every test in this file.
///
/// The in-process memo is process-global and every test here builds, so two tests running
/// concurrently would interleave their `memo::stats()` contributions and make the promotion cell
/// (P2-1) unobservable. Cargo already runs each integration test target in its own process, so this
/// lock is confined to this file — and the suite is a few seconds either way.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A temp project plus its own cache root, both removed on drop.
struct Proj {
    dir: PathBuf,
    cache: PathBuf,
    _stage: align_driver::ArtifactStage,
}

impl Proj {
    fn new(tag: &str, files: &[(&str, &str)]) -> Proj {
        let stage = align_driver::ArtifactStage::temp(&format!("align-unitcache-{tag}"))
            .expect("claim project root");
        let proj = Proj {
            dir: stage.path().join("proj"),
            cache: stage.path().join("cache"),
            _stage: stage,
        };
        std::fs::create_dir(&proj.dir).expect("create project dir");
        for (name, src) in files {
            proj.write(name, src);
        }
        proj
    }

    fn write(&self, name: &str, src: &str) {
        let path = self.dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create module dir");
        }
        std::fs::write(path, src).expect("write module");
    }

    fn entry(&self) -> String {
        self.dir.join("main.align").display().to_string()
    }

    fn context(&self) -> CacheContext {
        CacheContext::at(self.cache.clone())
    }

    /// One package build against this project's own cache root.
    fn build(&self, reuse: UnitReuse) -> PackageBuild {
        let src = std::fs::read_to_string(self.dir.join("main.align")).expect("read entry");
        let mut sm = SourceMap::new();
        let build = build_package(&mut sm, &self.entry(), &src, &self.context(), reuse);
        assert!(
            !build.diags.has_errors(),
            "unexpected errors:\n{}",
            align_driver::format_diagnostics(&sm, &build.diags)
        );
        build
    }

    /// A build that is allowed to report errors.
    fn build_dirty(&self, reuse: UnitReuse) -> (PackageBuild, String) {
        let src = std::fs::read_to_string(self.dir.join("main.align")).expect("read entry");
        let mut sm = SourceMap::new();
        let build = build_package(&mut sm, &self.entry(), &src, &self.context(), reuse);
        let rendered = align_driver::format_diagnostics(&sm, &build.diags);
        (build, rendered)
    }

    fn unit_entries(&self) -> Vec<PathBuf> {
        list(&self.cache.join("actions").join("unit"))
    }

    /// Drop only the OBJECT stage, keeping every frontend entry: the "frontend hits, codegen
    /// misses" state a profile switch produces, and the only state that forces rehydration.
    fn clear_objects(&self) {
        let _ = std::fs::remove_dir_all(self.cache.join("actions").join("codegen"));
        let _ = std::fs::remove_dir_all(self.cache.join("cas"));
    }
}

fn list(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    out.sort();
    out
}

fn copy_tree(source: &Path, destination: &Path) {
    std::fs::create_dir_all(destination).expect("create copied cache directory");
    for entry in std::fs::read_dir(source).expect("read copied cache source") {
        let entry = entry.expect("cache entry");
        let target = destination.join(entry.file_name());
        if entry.file_type().expect("cache entry type").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copy cache file");
        }
    }
}

fn frontend(build: &PackageBuild, unit: &str) -> Option<align_driver::CacheOutcome> {
    build.units.iter().find(|u| u.unit == unit).and_then(|u| u.frontend.clone())
}

fn hit(build: &PackageBuild, unit: &str) -> bool {
    frontend(build, unit).is_some_and(|o| o.hit)
}

fn miss_reason(build: &PackageBuild, unit: &str) -> Option<align_driver::FirstDiff> {
    frontend(build, unit).and_then(|o| o.miss_reason)
}

/// A two-module project: `lib` exports a function `main` calls.
fn two_module(tag: &str) -> Proj {
    Proj::new(
        tag,
        &[
            ("lib.align", "module lib\n\npub fn twice(n: i64) -> i64 = n * 2\n\nfn helper() -> i64 = 1\n"),
            ("main.align", "import lib\n\nfn main() {\n    print(lib.twice(21))\n}\n"),
        ],
    )
}

#[test]
fn r63_json_identity_matrix() {
    let _serial = serial();
    let original = concat!(
        "module lib\n",
        "import core.json\n",
        "pub Value { id: string, tags: array<string>, note: Option<string>, numeric: Option<f32> }\n",
        "pub fn parse(input: str) -> Result<Value, Error> = json.decode(input)\n",
    );
    let main = concat!(
        "import lib\n",
        "fn main() -> Result<(), Error> {\n",
        "  value := lib.parse(\"{\\\"id\\\":\\\"x\\\",\\\"tags\\\":[] }\")?\n",
        "  print(value.id.len())\n",
        "  return Ok(())\n",
        "}\n",
    );
    let project = Proj::new(
        "owned-json-descriptor",
        &[("lib.align", original), ("main.align", main)],
    );
    let cold = project.build(UnitReuse::Allowed);
    assert!(!hit(&cold, "lib") && !hit(&cold, "main"));
    let cold_descriptor = cold
        .units
        .iter()
        .find(|unit| unit.unit == "lib")
        .unwrap()
        .summary
        .owned_json_graphs[0]
        .envelope
        .clone();

    let warm = project.build(UnitReuse::Allowed);
    assert!(hit(&warm, "lib") && hit(&warm, "main"));

    project.write(
        "lib.align",
        &original.replace(
            "pub fn parse(input: str) -> Result<Value, Error> = json.decode(input)",
            "pub fn parse(input: str) -> Result<Value, Error> { value: Value := json.decode(input)?; return Ok(value) }",
        ),
    );
    let body_edited = project.build(UnitReuse::Allowed);
    assert!(!hit(&body_edited, "lib"));
    assert!(hit(&body_edited, "main"), "a body-only edit preserves descriptor/interface identity");
    assert_eq!(
        &body_edited
            .units
            .iter()
            .find(|unit| unit.unit == "lib")
            .unwrap()
            .summary
            .owned_json_graphs[0]
            .envelope,
        &cold_descriptor
    );
    project.write("lib.align", original);
    let restored = project.build(UnitReuse::Allowed);
    assert!(hit(&restored, "lib") && hit(&restored, "main"));

    project.write(
        "lib.align",
        &original.replace(
            "pub Value { id: string, tags: array<string>, note: Option<string>, numeric: Option<f32> }",
            "pub Value { id: string, enabled: bool, tags: array<string>, note: Option<string>, numeric: Option<f32> }",
        ),
    );
    let edited = project.build(UnitReuse::Allowed);
    assert!(!hit(&edited, "lib"));
    assert!(!hit(&edited, "main"), "descriptor/public-layout edits invalidate consumers");

    project.write("lib.align", &original.replace("Option<f32>", "Option<f64>"));
    let width_edited = project.build(UnitReuse::Allowed);
    assert!(!hit(&width_edited, "lib") && !hit(&width_edited, "main"));
    let width_descriptor = &width_edited.units.iter().find(|unit| unit.unit == "lib").unwrap().summary.owned_json_graphs[0].envelope;
    assert_ne!(width_descriptor, &cold_descriptor, "reachable float width participates in V4 identity");
    assert_eq!(cold_descriptor[0], 4);

    project.write("lib.align", original);
    let reverted = project.build(UnitReuse::Allowed);
    assert!(hit(&reverted, "lib") && hit(&reverted, "main"));
    let reverted_descriptor = &reverted
        .units
        .iter()
        .find(|unit| unit.unit == "lib")
        .unwrap()
        .summary
        .owned_json_graphs[0]
        .envelope;
    assert_eq!(reverted_descriptor, &cold_descriptor);
}

// ---- P1 / P3: what an edit invalidates -------------------------------------------------------

#[test]
fn a_private_body_edit_misses_only_its_own_unit() {
    let _serial = serial();
    let proj = two_module("private-edit");
    let cold = proj.build(UnitReuse::Allowed);
    assert!(!hit(&cold, "lib") && !hit(&cold, "main"));
    assert_eq!(miss_reason(&cold, "lib"), Some(align_driver::FirstDiff::NoPriorEntry));

    // A private body edit: the public surface is byte-identical, so `lib`'s interface_hash and its
    // serialized summary are unchanged and `main` must still hit.
    proj.write(
        "lib.align",
        "module lib\n\npub fn twice(n: i64) -> i64 = n * 2\n\nfn helper() -> i64 = 2\n",
    );
    let warm = proj.build(UnitReuse::Allowed);
    assert!(!hit(&warm, "lib"), "the edited unit must miss");
    assert_eq!(miss_reason(&warm, "lib"), Some(align_driver::FirstDiff::UnitSource));
    assert!(hit(&warm, "main"), "a private body edit must not invalidate a consumer");
}

#[test]
fn a_public_surface_edit_misses_the_reverse_dependent() {
    let _serial = serial();
    let proj = two_module("surface-edit");
    proj.build(UnitReuse::Allowed);
    proj.write("lib.align", "module lib\n\npub fn twice(n: i64) -> i64 = n + n\n\nfn helper() -> i64 = 1\n");
    let warm = proj.build(UnitReuse::Allowed);
    assert!(!hit(&warm, "lib"));
    assert!(!hit(&warm, "main"), "main reads the changed body");
    assert_eq!(
        miss_reason(&warm, "main"),
        Some(align_driver::FirstDiff::DepInterfaceHashes),
        "and it must be attributed to the dependency, not to main's own source"
    );
}

/// Plan 467. A unit reads the items which it names and all that these name in turn, through any
/// module. `main` names nothing but `top.run` and `top.LIMIT`.
#[test]
fn a_unit_reads_what_it_names_and_nothing_else() {
    let _serial = serial();
    let deep = "module deep\npub Leaf { x: i64 }\npub Other { y: i64 }\npub fn leaf(x: i64) -> Leaf = Leaf { x: x }\n";
    let middle = "module middle\nimport deep\npub Kind { One(deep.Leaf), Two }\npub Pair<T> { a: T, b: i64 }\npub FACTOR := 3\n\
                  pub fn scaled(x: i64) -> i64 = x * 3\npub fn unrelated() -> i64 = 0\n";
    let top = "module top\nimport deep\nimport middle\npub LIMIT := 7\n\
               pub fn wrap<T>(x: T) -> middle.Pair<T> = middle.Pair { a: x, b: middle.scaled(2) + middle.FACTOR }\n\
               pub fn kind(x: i64) -> middle.Kind = middle.Kind.One(deep.leaf(x))\n\
               pub fn run<T>(x: T) -> i64 {\n  p := wrap(x)\n  return match kind(p.b) {\n    One(l) => l.x\n    Two => 0\n  }\n}\n";
    let main = "import top\nfn main() {\n  print(top.run(1) + top.LIMIT)\n}\n";
    let files = [("deep.align", deep), ("middle.align", middle), ("top.align", top), ("main.align", main)];
    let proj = Proj::new("names", &files);
    assert!(!hit(&proj.build(UnitReuse::Allowed), "main"));
    for (file, old, new, read) in [
        ("deep.align", "pub Leaf { x: i64 }", "pub Leaf { w: bool, x: i64 }", true),
        ("deep.align", "pub Other { y: i64 }", "pub Other { y: i32, z: i64 }", false),
        ("deep.align", "module deep\n", "module deep\npub Another { y: i64 }\npub fn another() -> (i64, bool) = (1, true)\n", false),
        ("middle.align", "FACTOR := 3", "FACTOR := 4", true),
        ("middle.align", "x * 3", "3 * x", true),
        ("middle.align", "Two }", "Two, Three }", true),
        ("middle.align", "a: T, b: i64", "b: i64, a: T", true),
        ("middle.align", "-> i64 = 0", "-> i32 = 0", false),
        ("top.align", "LIMIT := 7", "LIMIT := 8", true),
        ("top.align", "LIMIT := 7", "LIMIT := 7\npub MORE := 1", false),
    ] {
        let before = files.iter().find(|(name, _)| *name == file).unwrap().1;
        assert!(before.contains(old), "{old}");
        let after = match file {
            // The new variant and the new field have to be used.
            "middle.align" if new.contains("Three") => {
                proj.write("top.align", &top.replace("Two => 0", "Two => 0\n    Three => 1"));
                before.replace(old, new)
            }
            "deep.align" if read => before.replace(old, new).replace("Leaf { x: x }", "Leaf { w: true, x: x }"),
            _ => before.replace(old, new),
        };
        proj.write(file, &after);
        let (changed, text) = proj.build_dirty(UnitReuse::Allowed);
        assert!(!changed.diags.has_errors(), "{new}:\n{text}");
        assert_eq!(hit(&changed, "main"), !read, "{new}");
        for (name, source) in files {
            proj.write(name, source);
        }
        assert!(proj.build(UnitReuse::Allowed).units.iter().all(|unit| unit.is_reused()), "{new}");
    }
}

/// Names which reach an item in another way than `module.item` in the source.
#[test]
fn a_unit_reads_what_it_reaches_without_a_plain_path() {
    let _serial = serial();
    let c = "module lib\nextern \"C\" { fn abs(x: i32) -> i32 }\npub fn wrap(x: i32) -> i32 { return unsafe { abs(x) } }\n\
             pub fn other(x: i32) -> i32 = x + 1\npub fn through<T>(x: T, y: i32) -> i32 { return unsafe { abs(y) } }\n";
    let call = "import lib\nfn main() {\n  y: i32 := 0 - 5\n  print(lib.other(1))\n  print(unsafe { abs(y) })\n}\n";
    let generic = "import lib\nfn main() {\n  y: i32 := 0 - 5\n  print(lib.through(true, y))\n}\n";
    let behind = "import mid\nfn main() {\n  y: i32 := 0 - 5\n  print(mid.id(unsafe { abs(y) }))\n}\n";
    let mid = "module mid\nimport lib\npub fn id(x: i32) -> i32 = x\npub fn more(x: i32) -> i32 = lib.other(x)\n";
    let declares = "import lib\nextern \"C\" { fn abs(x: i64) -> i64 }\nfn main() {\n  print(lib.other(1))\n}\n";
    let defines = "import lib\nfn abs(x: i64) -> i64 = x\nfn main() {\n  print(lib.other(1))\n}\n";
    let escape = "import lib\nfn main() {\n  y: i32 := 1\n  print(template \"{lib.\\nother(y)}\")\n}\n";
    let one = "module a.util\npub Pair { x: i64 }\npub fn make() -> Pair = Pair { x: 1 }\n";
    let two = "module b.util\npub Pair { x: bool }\npub fn flag() -> Pair = Pair { x: true }\n";
    let segments = "import a.util\nimport b.util\nfn main() {\n  p := a.util.make()\n  q := b.util.flag()\n  print(p.x)\n  print(q.x)\n}\n";
    for (name, files, error) in [
        ("call", vec![("lib.align", c), ("main.align", call)], None),
        ("generic", vec![("lib.align", c), ("main.align", generic)], None),
        ("behind", vec![("lib.align", c), ("mid.align", mid), ("main.align", behind)], None),
        ("declares", vec![("lib.align", c), ("main.align", declares)], Some("re-declared with a different signature")),
        ("defines", vec![("lib.align", c), ("main.align", defines)], Some("conflicts with a function of the same name")),
        ("escape", vec![("lib.align", c), ("main.align", escape)], None),
        ("segments", vec![("a/util.align", one), ("b/util.align", two), ("main.align", segments)], None),
    ] {
        let proj = Proj::new(name, &files);
        let (_, text) = proj.build_dirty(UnitReuse::Allowed);
        match error {
            None => assert!(!text.contains("error"), "{name}:\n{text}"),
            Some(error) => assert!(text.contains(error), "{name}:\n{text}"),
        }
    }
}

// ---- P2: the key is content-only -------------------------------------------------------------

#[test]
fn the_same_package_in_a_different_directory_hits() {
    let _serial = serial();
    let first = two_module("relocate-a");
    let cold = first.build(UnitReuse::Allowed);
    assert!(!hit(&cold, "lib"));

    // A different project directory, a different entry path, the SAME sources — and the same cache
    // root. No absolute path may enter the key, so every unit must hit.
    let mut relocated = Proj::new(
        "relocate-b",
        &[
            ("lib.align", "module lib\n\npub fn twice(n: i64) -> i64 = n * 2\n\nfn helper() -> i64 = 1\n"),
            ("main.align", "import lib\n\nfn main() {\n    print(lib.twice(21))\n}\n"),
        ],
    );
    // The relocated project owns its own stage. The first still owns the cache.
    relocated.cache.clone_from(&first.cache);
    let warm = relocated.build(UnitReuse::Allowed);
    assert!(hit(&warm, "lib") && hit(&warm, "main"), "the key must be content-only");
    drop(relocated);
    assert!(first.cache.is_dir(), "dropping a borrower must preserve the original cache");
}

// ---- P4: a dependency's own closure is key material ------------------------------------------

#[test]
fn a_dependency_closure_change_misses_its_dependents() {
    let _serial = serial();
    // `main` is checked against `mid` with the imports which `mid` needs for what `main` reads of it.
    let proj = Proj::new(
        "closure-change",
        &[
            ("leaf.align", "module leaf\n\npub fn one() -> i64 = 1\n"),
            ("mid.align", "module mid\n\npub fn two() -> i64 = 2\n"),
            ("main.align", "import mid\n\nfn main() {\n    print(mid.two())\n}\n"),
        ],
    );
    proj.build(UnitReuse::Allowed);
    proj.write("mid.align", "module mid\n\nimport leaf\n\npub fn two() -> i64 = 2\n");
    let warm = proj.build(UnitReuse::Allowed);
    assert!(!hit(&warm, "mid"), "mid's own source changed");
    assert!(hit(&warm, "main"), "nothing which main reads needs the import");
    proj.write("mid.align", "module mid\n\nimport leaf\n\npub fn two() -> i64 = leaf.one() + 1\n");
    let warm = proj.build(UnitReuse::Allowed);
    assert!(!hit(&warm, "main"), "main reads the body of `two`, and with it `leaf`");
}

// ---- P8 / P9: cross-process reuse is indistinguishable from a cold build ----------------------

#[test]
fn a_reused_build_equals_a_cold_build() {
    let _serial = serial();
    let proj = two_module("equivalence");

    // Cold, with reuse FORBIDDEN: the reference result, produced exactly as before this cache
    // existed.
    let reference = proj.build(UnitReuse::Forbidden);
    assert!(reference.units.iter().all(|u| u.frontend.is_none()), "a forbidden walk declines the stage");
    let ref_shape: Vec<(String, Vec<u8>, Vec<align_driver::NativeLibrary>, bool)> = reference
        .units
        .iter()
        .map(|u| {
            (
                u.unit.clone(),
                align_interface::serialize(&u.summary),
                u.link_libs.clone(),
                u.is_reused(),
            )
        })
        .collect();

    // Populate, then serve.
    proj.build(UnitReuse::Allowed);
    let warm = proj.build(UnitReuse::Allowed);
    assert!(warm.units.iter().all(|u| u.is_reused()), "every unit should now come from disk");
    let warm_shape: Vec<(String, Vec<u8>, Vec<align_driver::NativeLibrary>, bool)> = warm
        .units
        .iter()
        .map(|u| {
            (
                u.unit.clone(),
                align_interface::serialize(&u.summary),
                u.link_libs.clone(),
                false,
            )
        })
        .collect();
    assert_eq!(
        ref_shape, warm_shape,
        "unit order, canonical summary bytes (hence both hashes), and link libraries must match"
    );
}

#[test]
fn a_second_process_reuses_the_first_process_frontend() {
    let _serial = serial();
    let proj = two_module("cross-process");
    let exe = env!("CARGO_BIN_EXE_alignc");
    let run = |label: &str| -> String {
        let out = std::process::Command::new(exe)
            .args(["build", &proj.entry(), "--cache-stats"])
            .env("ALIGNC_CACHE", &proj.cache)
            .current_dir(&proj.dir)
            .output()
            .unwrap_or_else(|e| panic!("{label}: spawn alignc: {e}"));
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    let cold = run("cold");
    assert!(cold.contains("lib frontend miss"), "cold stderr:\n{cold}");
    let warm = run("warm");
    assert!(
        warm.contains("lib frontend hit") && warm.contains("main frontend hit"),
        "a second PROCESS must serve both units from disk; warm stderr:\n{warm}"
    );
    assert!(
        warm.contains("2 frontend: 2 hit, 0 miss"),
        "the frontend block must summarize; warm stderr:\n{warm}"
    );
    // The codegen block is unchanged and still printed after it.
    let frontend_at = warm.find("2 frontend:").expect("frontend summary");
    let codegen_at = warm.find("2 unit(s):").expect("codegen summary");
    assert!(frontend_at < codegen_at, "the frontend block precedes the unchanged codegen block");
}

#[test]
fn copied_compiler_reads_adjacent_packaged_frontend_and_codegen_cache() {
    let _serial = serial();
    let proj = two_module("packaged-install");
    let source_alignc = Path::new(env!("CARGO_BIN_EXE_alignc"));

    let warm = std::process::Command::new(source_alignc)
        .args(["build", &proj.entry(), "--cache-stats"])
        .env("ALIGNC_CACHE", &proj.cache)
        .current_dir(&proj.dir)
        .output()
        .expect("warm explicit cache");
    assert!(
        warm.status.success(),
        "warm stderr:\n{}",
        String::from_utf8_lossy(&warm.stderr)
    );

    let install = proj.dir.parent().unwrap().join("install");
    std::fs::create_dir_all(&install).expect("create install root");
    let installed_alignc = install.join("alignc");
    std::fs::copy(source_alignc, &installed_alignc).expect("copy byte-identical compiler");
    let source_runtime = source_alignc.parent().unwrap().join("libalign_runtime.a");
    std::fs::copy(source_runtime, install.join("libalign_runtime.a"))
        .expect("copy runtime archive");
    let packaged = install
        .join("share")
        .join("align")
        .join("cache")
        .join(align_driver::cache::CACHE_SCHEMA_VERSION.to_string());
    copy_tree(&proj.cache, &packaged);

    let writable_home = proj.dir.parent().unwrap().join("xdg");
    let run = |cache_value: Option<&str>| {
        let mut command = std::process::Command::new(&installed_alignc);
        command
            .args(["build", &proj.entry(), "--cache-stats"])
            .env("XDG_CACHE_HOME", &writable_home)
            .env_remove("ALIGNC_CACHE")
            .current_dir(&proj.dir);
        if let Some(value) = cache_value {
            command.env("ALIGNC_CACHE", value);
        }
        command.output().expect("run installed compiler")
    };

    let packaged_hit = run(None);
    let stderr = String::from_utf8_lossy(&packaged_hit.stderr);
    assert!(packaged_hit.status.success(), "packaged stderr:\n{stderr}");
    assert!(
        stderr.contains("lib frontend hit")
            && stderr.contains("main frontend hit")
            && stderr.contains("2 unit(s): 2 hit, 0 miss"),
        "the copied compiler must hit both adjacent stages:\n{stderr}"
    );
    assert!(
        !writable_home.join("alignc/1/actions").exists(),
        "packaged hits are not promoted into the writable cache"
    );

    for (label, extra) in [
        ("dev", &["--profile", "dev"][..]),
        ("fast", &["--profile", "fast"][..]),
        ("native", &["--target-cpu", "native"][..]),
        ("no-rt-lto", &["--no-rt-lto"][..]),
    ] {
        let variant_home = proj.dir.parent().unwrap().join(format!("xdg-{label}"));
        let variant = std::process::Command::new(&installed_alignc)
            .args(["build", &proj.entry(), "--cache-stats"])
            .args(extra)
            .env("XDG_CACHE_HOME", &variant_home)
            .env_remove("ALIGNC_CACHE")
            .current_dir(&proj.dir)
            .output()
            .unwrap_or_else(|error| panic!("run installed compiler ({label}): {error}"));
        let variant_stderr = String::from_utf8_lossy(&variant.stderr);
        assert!(
            variant.status.success(),
            "{label} variant stderr:\n{variant_stderr}"
        );
        assert!(
            variant_stderr.contains("2 frontend: 2 hit, 0 miss")
                && variant_stderr.contains("2 unit(s): 0 hit, 2 miss"),
            "{label} must reuse packaged frontend entries but reject the release backend tuple:\n\
             {variant_stderr}"
        );
    }

    let packaged_entry = list(&packaged.join("actions").join("unit"))
        .into_iter()
        .next()
        .expect("packaged frontend entry");
    let original = std::fs::read(&packaged_entry).expect("read packaged frontend fixture");
    let mut damaged = original.clone();
    damaged.pop();
    std::fs::write(&packaged_entry, &damaged).expect("truncate packaged frontend fixture");

    let primary = writable_home.join("alignc/1");
    copy_tree(&packaged, &primary);
    let primary_entry = primary
        .join("actions/unit")
        .join(packaged_entry.file_name().expect("frontend action name"));
    std::fs::write(&primary_entry, &original).expect("keep primary frontend entry valid");
    let primary_hit = run(None);
    let primary_stderr = String::from_utf8_lossy(&primary_hit.stderr);
    assert!(
        primary_hit.status.success(),
        "primary stderr:\n{primary_stderr}"
    );
    assert!(
        primary_stderr.contains("2 frontend: 2 hit, 0 miss")
            && !primary_stderr.contains("packaged cache entry corrupt"),
        "writable primary must win before a damaged packaged entry:\n{primary_stderr}"
    );

    std::fs::remove_dir_all(&primary).expect("remove copied writable primary");
    let rebuilt = run(None);
    let rebuilt_stderr = String::from_utf8_lossy(&rebuilt.stderr);
    assert!(
        rebuilt.status.success(),
        "rebuilt stderr:\n{rebuilt_stderr}"
    );
    assert!(
        rebuilt_stderr.contains("packaged cache entry corrupt; rebuilding"),
        "packaged frontend corruption must be reported once:\n{rebuilt_stderr}"
    );
    assert_eq!(
        std::fs::read(&packaged_entry).expect("read immutable packaged entry"),
        damaged,
        "frontend corruption must never mutate the packaged tree"
    );
    assert!(
        writable_home.join("alignc/1/actions/unit").is_dir(),
        "the recomputed frontend entry is published only to writable primary"
    );

    std::fs::write(&packaged_entry, &original).expect("restore packaged frontend fixture");
    let mut primary_damaged = std::fs::read(&primary_entry).expect("read rebuilt primary entry");
    primary_damaged.pop();
    std::fs::write(&primary_entry, primary_damaged).expect("truncate writable frontend entry");
    let fallback = run(None);
    let fallback_stderr = String::from_utf8_lossy(&fallback.stderr);
    assert!(
        fallback.status.success(),
        "fallback stderr:\n{fallback_stderr}"
    );
    assert!(
        fallback_stderr.contains("cache entry corrupt; rebuilding")
            && fallback_stderr.contains("2 frontend: 2 hit, 0 miss"),
        "writable corruption must unlink then hit packaged fallback:\n{fallback_stderr}"
    );
    assert!(
        !primary_entry.exists(),
        "a corrupt writable frontend action is unlinked, never promoted from packaged"
    );
    assert_eq!(
        std::fs::read(&packaged_entry).expect("read restored packaged entry"),
        original,
        "writable corruption never mutates packaged bytes"
    );

    // A well-formed packaged value that disagrees with recomputation proves the key itself
    // incomplete. Restoring the immutable value afterwards must not reauthorize fallback reuse.
    let (packaged_lib_entry, packaged_lib_bytes, rejected_key) = list(&packaged.join("actions/unit"))
        .into_iter()
        .find_map(|path| {
            let bytes = std::fs::read(&path).ok()?;
            let (key, mut entry) = unit_cache::decode_manifest(&bytes)?;
            if key.unit != "lib" {
                return None;
            }
            entry.link_libs.push("definitely-not-a-real-library".into());
            std::fs::write(&path, unit_cache::serialize_manifest(&key, &entry)).expect("tamper packaged lib");
            Some((path, bytes, key))
        })
        .expect("packaged lib frontend entry");
    std::fs::remove_dir_all(&primary).expect("remove writable primary before packaged rejection");
    proj.clear_objects();
    let packaged_rejected = std::process::Command::new(&installed_alignc)
        .args(["build", &proj.entry(), "--cache-stats", "--profile", "dev"])
        .env("XDG_CACHE_HOME", &writable_home)
        .env_remove("ALIGNC_CACHE")
        .current_dir(&proj.dir)
        .output()
        .expect("run installed compiler for packaged rejection");
    let packaged_rejected_stderr = String::from_utf8_lossy(&packaged_rejected.stderr);
    assert!(
        packaged_rejected.status.success(),
        "packaged rejection retry stderr:\n{packaged_rejected_stderr}"
    );
    assert!(
        packaged_rejected_stderr.contains("rebuilding this package without cache reuse"),
        "packaged rehydration disagreement must take the bounded retry:\n{packaged_rejected_stderr}"
    );
    std::fs::write(&packaged_lib_entry, &packaged_lib_bytes).expect("restore packaged lib");
    let marker = primary
        .join("rejected/unit")
        .join(rejected_key.full_digest().to_hex());
    assert!(marker.exists(), "packaged rejection must persist authority in the writable root");

    proj.clear_objects();
    let suppressed = run(None);
    let suppressed_stderr = String::from_utf8_lossy(&suppressed.stderr);
    assert!(suppressed.status.success(), "suppressed fallback stderr:\n{suppressed_stderr}");
    assert!(
        suppressed_stderr.contains("lib frontend miss (corrupt entry rebuilt)"),
        "a restored packaged action cannot bypass the rejected-key marker:\n{suppressed_stderr}"
    );
    assert!(
        !primary
            .join("actions/unit")
            .join(rejected_key.full_digest().to_hex())
            .exists(),
        "recomputation cannot republish the rejected key"
    );

    let isolated = proj.dir.parent().unwrap().join("isolated-cache");
    let isolated_value = isolated.to_string_lossy();
    let custom = run(Some(&isolated_value));
    let custom_stderr = String::from_utf8_lossy(&custom.stderr);
    assert!(custom.status.success(), "custom stderr:\n{custom_stderr}");
    assert!(
        custom_stderr.contains("2 frontend: 0 hit, 2 miss")
            && custom_stderr.contains("2 unit(s): 0 hit, 2 miss"),
        "an explicit root must exclude the packaged fallback:\n{custom_stderr}"
    );

    let off = run(Some("off"));
    let off_stderr = String::from_utf8_lossy(&off.stderr);
    assert!(off.status.success(), "off stderr:\n{off_stderr}");
    assert!(
        off_stderr.contains("cache: disabled"),
        "off disables both stores:\n{off_stderr}"
    );
}

// ---- P10 / P10b: diagnostics ------------------------------------------------------------------

/// A warning-bearing unit. A clean unit that still warns is the common case — `pkg.db` alone emits
/// sixteen — so warnings must be REPLAYED, not used to disqualify the unit.
fn warning_project(tag: &str) -> Proj {
    Proj::new(
        tag,
        &[
            (
                "lib.align",
                "module lib\n\npub fn narrow(n: i64) -> i32 = n as i32\n",
            ),
            ("main.align", "import lib\n\nfn main() {\n    print(lib.narrow(7))\n}\n"),
        ],
    )
}

#[test]
fn warnings_replay_verbatim_and_exactly_once() {
    let _serial = serial();
    let proj = warning_project("warn-replay");
    let src = std::fs::read_to_string(proj.dir.join("main.align")).expect("read entry");

    let mut cold_map = SourceMap::new();
    let cold = build_package(&mut cold_map, &proj.entry(), &src, &proj.context(), UnitReuse::Allowed);
    let cold_text = align_driver::format_diagnostics(&cold_map, &cold.diags);
    assert!(
        cold_text.contains("lossy conversion"),
        "the fixture must actually warn, else this test proves nothing:\n{cold_text}"
    );

    let mut warm_map = SourceMap::new();
    let warm = build_package(&mut warm_map, &proj.entry(), &src, &proj.context(), UnitReuse::Allowed);
    let warm_text = align_driver::format_diagnostics(&warm_map, &warm.diags);
    assert!(hit(&warm, "lib"), "a warning must not disqualify the unit from being cached");
    assert_eq!(
        cold_text, warm_text,
        "severity, message, offsets, order, AND the rendered file/line must be identical"
    );

    // P10b: force a rehydration on top of the hit. The unit's diagnostics were already replayed, so
    // recomputing must VERIFY them, never append them a second time.
    proj.clear_objects();
    let mut rehydrated_map = SourceMap::new();
    let mut rehydrated =
        build_package(&mut rehydrated_map, &proj.entry(), &src, &proj.context(), UnitReuse::Allowed);
    let index = rehydrated.units.iter().position(|u| u.unit == "lib").expect("lib unit");
    assert!(rehydrated.units[index].is_reused());
    rehydrated.materialize(index).expect("rehydration must verify");
    let rehydrated_text = align_driver::format_diagnostics(&rehydrated_map, &rehydrated.diags);
    assert_eq!(
        cold_text, rehydrated_text,
        "a hit followed by a rehydration must emit the unit's warnings once, not twice"
    );
}

// Plan 290. The inline body is checked once in each importing unit.
fn interface_warnings(tag: &str) -> Proj {
    Proj::new(
        tag,
        &[
            (
                "leaf.align",
                "module leaf\npub fn ratio(n:i64) -> f64 = (n as f64) / ((n + 1) as f64)\n",
            ),
            (
                "mid.align",
                "module mid\nimport leaf\npub fn result(n:i64) -> f64 = leaf.ratio(n)\n",
            ),
            ("aux.align", "module aux\npub fn one() -> i64 = 8\n"),
            (
                "main.align",
                "import aux\nimport mid\n// 水\nfn main() { print(mid.result(aux.one())) }\n",
            ),
        ],
    )
}

#[test]
fn rendered_interface_warnings_survive_every_cache_path() {
    let _serial = serial();
    let proj = interface_warnings("interfaces");
    let run = |reuse, prefix: usize| {
        let src = std::fs::read_to_string(proj.dir.join("main.align")).unwrap();
        let mut map = SourceMap::new();
        for _ in 0..prefix {
            map.add_file("<interface:leaf>", "unrelated");
        }
        let build = build_package(&mut map, &proj.entry(), &src, &proj.context(), reuse);
        let text = align_driver::format_diagnostics(&map, &build.diags);
        assert!(!build.diags.has_errors(), "{text}");
        assert_eq!(text.matches("<interface:leaf>:").count(), 4, "{text}");
        assert_eq!(
            map.files()
                .iter()
                .filter(|f| f.name == "<interface:leaf>")
                .count(),
            prefix + 2,
            "mid and main each have their own part of leaf"
        );
        let warnings: Vec<_> = build
            .diags
            .iter()
            .map(|d| {
                let span = d.span.unwrap();
                assert!(span.file as usize >= prefix);
                let file = map.get(span.file);
                assert_ne!(file.src, "unrelated");
                assert!(file.src.get(span.lo as usize..span.hi as usize).is_some());
                (
                    file.name.clone(),
                    span.lo,
                    span.hi,
                    d.severity,
                    d.message.clone(),
                )
            })
            .collect();
        (build, map, (text, warnings))
    };

    align_driver::memo::clear();
    let (cold, _, expected) = run(UnitReuse::Allowed, 0);
    for unit in &cold.units {
        let digest = align_interface::codegen_impl_hash(unit.mir().unwrap());
        assert_eq!(unit.summary.impl_hash, digest);
        assert_eq!(unit.static_inputs.resolution_digest, digest);
    }
    align_driver::memo::clear();
    let (mut warm, map, observed) = run(UnitReuse::Allowed, 8);
    assert!(warm.units.iter().all(|unit| unit.is_reused()));
    assert_eq!(expected, observed);
    assert!(
        map.files()
            .iter()
            .all(|file| file.name != "<interface:mid>")
    );
    for index in (0..warm.units.len()).rev() {
        warm.materialize(index)
            .expect("full rehydration, including warning identity");
    }
    assert_eq!(
        align_driver::format_diagnostics(&map, &warm.diags),
        expected.0
    );
    let before = align_driver::memo::stats();
    let (_, _, from_memo) = run(UnitReuse::Forbidden, 2);
    assert_eq!(from_memo, expected);
    assert_eq!(align_driver::memo::stats().unit_hits - before.unit_hits, 4);

    align_driver::memo::clear();
    // The first importer is hot, the second is cold.
    proj.write(
        "main.align",
        "import mid\nfn main() { print(mid.result(9)) }\n",
    );
    let (mixed, _, after_edit) = run(UnitReuse::Allowed, 1);
    assert!(hit(&mixed, "mid") && !hit(&mixed, "main"));
    assert_eq!(after_edit, expected);
}

#[test]
fn invalid_interface_locations_never_replay_a_prefix() {
    use unit_cache::DiagnosticOrigin;
    let _serial = serial();
    let proj = interface_warnings("invalid-interface");
    let (_, expected) = proj.build_dirty(UnitReuse::Allowed);
    let (key, entry) = proj
        .unit_entries()
        .into_iter()
        .find_map(|path| {
            unit_cache::decode_manifest(&std::fs::read(path).unwrap())
                .filter(|(k, _)| k.unit == "main")
        })
        .expect("main cached");
    assert_eq!(entry.diagnostics.len(), 2);
    assert!(matches!(
        entry.diagnostics[0].origin,
        DiagnosticOrigin::Interface { ordinal: 1, .. }
    ));
    let src = std::fs::read_to_string(proj.dir.join("main.align")).unwrap();
    let water = u32::try_from(src.find('水').unwrap()).unwrap();
    for defect in 0..7 {
        let mut damaged = entry.clone();
        damaged.diagnostics[0].message = "never replay this prefix".into();
        let last = &mut damaged.diagnostics[1];
        let DiagnosticOrigin::Interface {
            ordinal,
            source_digest,
        } = &mut last.origin
        else {
            panic!("inline body warning")
        };
        match defect {
            0 => *ordinal = u32::MAX,
            1 => source_digest.lo ^= 1,
            2 => last.hi = u32::MAX,
            3 => last.hi = last.lo - 1,
            4 => last.severity = align_diag::Severity::Error,
            5 => *ordinal = 0, // valid dependency, different rendering
            _ => {
                last.origin = DiagnosticOrigin::Unit;
                last.lo = water + 1;
                last.hi = water + 2;
            }
        }
        unit_cache::publish(&proj.cache, &key, &damaged);
        let (build, observed) = proj.build_dirty(UnitReuse::Allowed);
        assert_eq!(observed, expected, "defect {defect}");
        let outcome = build
            .units
            .iter()
            .find(|u| u.unit == "main")
            .unwrap()
            .frontend
            .as_ref()
            .unwrap();
        assert_eq!(
            outcome.miss_reason,
            Some(align_driver::FirstDiff::CorruptEntry),
            "{defect}"
        );
    }
    let mut mismatch = entry;
    mismatch.diagnostics[0].hi -= 1;
    unit_cache::publish(&proj.cache, &key, &mismatch);
    align_driver::memo::clear();
    let mut reused = proj.build(UnitReuse::Allowed);
    let index = reused.units.iter().position(|u| u.unit == "main").unwrap();
    assert!(reused.units[index].is_reused());
    assert!(matches!(
        reused.materialize(index),
        Err(align_driver::RehydrateFailure::Diagnostics)
    ));
    assert!(!hit(&proj.build(UnitReuse::Allowed), "main"));
}

// ---- P12: an error is never published ---------------------------------------------------------

#[test]
fn a_unit_that_fails_to_check_is_never_published() {
    let _serial = serial();
    let proj = Proj::new(
        "failing-unit",
        &[
            ("lib.align", "module lib\n\npub fn broken() -> i64 = \"not an integer\"\n"),
            ("main.align", "import lib\n\nfn main() {\n    print(lib.broken())\n}\n"),
        ],
    );
    let (build, rendered) = proj.build_dirty(UnitReuse::Allowed);
    assert!(build.diags.has_errors(), "the fixture must fail to check:\n{rendered}");
    assert!(
        proj.unit_entries().is_empty(),
        "no unit may be published from a build with errors — a dependent would then be served an \
         interface for a program that does not compile"
    );
}

// ---- P14 / P26: the stage is declined outright -------------------------------------------------

#[test]
fn a_located_walk_never_serves_or_publishes() {
    let _serial = serial();
    let proj = two_module("located");
    let src = std::fs::read_to_string(proj.dir.join("main.align")).expect("read entry");
    let mut sm = SourceMap::new();
    let walk = build_per_unit_located(&mut sm, &proj.entry(), &src);
    assert!(!walk.diags.has_errors());
    assert!(
        proj.unit_entries().is_empty(),
        "located MIR depends on the walk's SourceMap, which the key does not cover"
    );
}

#[test]
fn a_disabled_cache_is_a_complete_bypass() {
    let _serial = serial();
    let proj = two_module("disabled");
    let src = std::fs::read_to_string(proj.dir.join("main.align")).expect("read entry");
    let mut sm = SourceMap::new();
    let build = build_package(&mut sm, &proj.entry(), &src, &CacheContext::Disabled, UnitReuse::Allowed);
    assert!(!build.diags.has_errors());
    assert!(build.units.iter().all(|u| u.frontend.is_none()), "no lookup, so neither hit nor miss");
    assert!(!proj.cache.exists(), "a disabled cache must not create its root");
}

#[test]
fn reuse_forbidden_neither_serves_nor_publishes() {
    let _serial = serial();
    let proj = two_module("forbidden");
    proj.build(UnitReuse::Forbidden);
    assert!(proj.unit_entries().is_empty(), "a forbidden walk must not populate the cache");
    // And it still cannot be SERVED even once entries exist.
    proj.build(UnitReuse::Allowed);
    assert!(!proj.unit_entries().is_empty());
    let forbidden = proj.build(UnitReuse::Forbidden);
    assert!(forbidden.units.iter().all(|u| !u.is_reused() && u.frontend.is_none()));
}

// ---- P15 / P15b: rehydration and its verification ----------------------------------------------

#[test]
fn a_rehydrated_unit_matches_the_cold_lowering() {
    let _serial = serial();
    let proj = two_module("rehydrate");
    let cold = proj.build(UnitReuse::Forbidden);
    let cold_mir: Vec<(String, align_interface::Hash128)> = cold
        .units
        .iter()
        .map(|u| (u.unit.clone(), align_interface::codegen_impl_hash(u.mir().expect("lowered"))))
        .collect();

    proj.build(UnitReuse::Allowed); // populate
    proj.clear_objects(); // frontend hits, every object misses
    let mut warm = proj.build(UnitReuse::Allowed);
    assert!(warm.units.iter().all(|u| u.is_reused()));
    let mut warm_mir = Vec::new();
    for index in 0..warm.units.len() {
        let unit = warm.units[index].unit.clone();
        let mir = warm.materialize(index).expect("rehydration must verify");
        warm_mir.push((unit, align_interface::codegen_impl_hash(mir)));
    }
    assert_eq!(cold_mir, warm_mir, "rehydrated MIR must be identical to the cold lowering");
    assert!(warm.units.iter().all(|u| !u.is_reused()), "a materialized unit is no longer reused");
}

/// Republish a unit's entry with `mutate` applied, under its ORIGINAL key, then force a
/// rehydration and expect it to be rejected and the entry unlinked.
fn tamper_and_expect_rejection(tag: &str, mutate: impl FnOnce(&mut UnitEntry)) {
    let mut mutate = Some(mutate);
    let proj = two_module(tag);
    proj.build(UnitReuse::Allowed);
    // Recover the exact key the walk used by rebuilding and reading it back out of the store: the
    // manifest at `actions/unit/<full>` is the only place it is written, so re-deriving it here
    // would just re-implement the producer. Instead, tamper in place: read the manifest, decode it
    // with the key it stores, mutate the value, and re-serialize under that same key.
    let entries = proj.unit_entries();
    assert!(!entries.is_empty(), "the fixture must have published something");
    let mut tampered_any = false;
    let mut rejected_key = None;
    for path in &entries {
        let bytes = std::fs::read(path).expect("read manifest");
        // Decode against every candidate key by asking the store: the manifest carries its own key,
        // so a self-check decode recovers it.
        let Some((key, mut entry)) = unit_cache::decode_manifest(&bytes) else { continue };
        if key.unit != "lib" {
            continue;
        }
        let Some(apply) = mutate.take() else { break };
        apply(&mut entry);
        std::fs::write(path, unit_cache::serialize_manifest(&key, &entry)).expect("rewrite");
        rejected_key = Some(key);
        tampered_any = true;
    }
    assert!(tampered_any, "the `lib` entry must exist to tamper with");

    proj.clear_objects();
    let mut warm = proj.build(UnitReuse::Allowed);
    let index = warm.units.iter().position(|u| u.unit == "lib").expect("lib unit");
    assert!(warm.units[index].is_reused(), "the tampered entry still decodes, so it is served");
    let failure = warm.materialize(index).expect_err("verification must reject the tampered entry");
    eprintln!("{tag}: rejected with {failure:?}");
    let rejected_key = rejected_key.expect("tampered key");
    let action = proj
        .cache
        .join("actions/unit")
        .join(rejected_key.full_digest().to_hex());
    let marker = proj
        .cache
        .join("rejected/unit")
        .join(rejected_key.full_digest().to_hex());
    assert!(!action.exists(), "the rejected action must be unlinked");
    assert!(marker.exists(), "the rejected key must gain a persistent marker");

    // The next build recomputes but cannot republish under the revoked key.
    let after = proj.build(UnitReuse::Allowed);
    assert!(!hit(&after, "lib"), "the rejected entry must have been unlinked");
    assert!(!action.exists(), "a recomputed value cannot regain rejected-key authorization");
    assert!(marker.exists(), "the rejection marker survives later builds");
}

#[test]
fn rehydration_rejects_a_tampered_summary() {
    let _serial = serial();
    tamper_and_expect_rejection("tamper-summary", |entry| {
        // Flip a byte inside the canonical summary. The value digest is recomputed on rewrite, so
        // this is not a corruption test — it is the "the entry disagrees with recomputation" test.
        let last = entry.summary_bytes.len() - 1;
        entry.summary_bytes[last] ^= 0x01;
    });
}

#[test]
fn rehydration_rejects_tampered_link_libs() {
    let _serial = serial();
    tamper_and_expect_rejection("tamper-links", |entry| {
        entry.link_libs.push("nonexistent".into());
    });
}

#[test]
fn rehydration_rejects_tampered_diagnostics() {
    let _serial = serial();
    tamper_and_expect_rejection("tamper-diags", |entry| {
        entry.diagnostics.push(unit_cache::CachedDiagnostic {
            origin: unit_cache::DiagnosticOrigin::Unit,
            severity: align_diag::Severity::Warning,
            message: "fabricated".to_string(),
            lo: 0,
            hi: 1,
        });
    });
}

// ---- P11 / P23: damage is detected and self-heals ----------------------------------------------

#[test]
fn a_corrupted_entry_self_heals() {
    let _serial = serial();
    let proj = two_module("corrupt");
    proj.build(UnitReuse::Allowed);
    let entries = proj.unit_entries();
    assert_eq!(entries.len(), 2);
    // Damage the VALUE region without touching the key: structurally the manifest may still parse,
    // and the value digest is what has to catch it.
    let path = &entries[0];
    let mut bytes = std::fs::read(path).expect("read");
    let last = bytes.len() - 20; // inside the value region, before the 16-byte digest
    bytes[last] ^= 0xff;
    std::fs::write(path, &bytes).expect("write");

    let warm = proj.build(UnitReuse::Allowed);
    let corrupted = warm
        .units
        .iter()
        .find(|u| u.frontend.as_ref().is_some_and(|o| o.miss_reason == Some(align_driver::FirstDiff::CorruptEntry)));
    assert!(corrupted.is_some(), "a damaged entry must report CorruptEntry, not a silent hit");
    // Rebuilt and republished, so the next build hits again.
    let healed = proj.build(UnitReuse::Allowed);
    assert!(healed.units.iter().all(|u| u.is_reused()), "the cache must have healed itself");
}

#[test]
fn an_out_of_range_diagnostic_span_is_rejected() {
    let _serial = serial();
    let proj = warning_project("span-range");
    proj.build(UnitReuse::Allowed);
    for path in proj.unit_entries() {
        let bytes = std::fs::read(&path).expect("read");
        let Some((key, mut entry)) = unit_cache::decode_manifest(&bytes) else { continue };
        if entry.diagnostics.is_empty() {
            continue;
        }
        // A span past end-of-source would slice out of bounds when rendered.
        entry.diagnostics[0].hi = u32::MAX;
        std::fs::write(&path, unit_cache::serialize_manifest(&key, &entry)).expect("rewrite");
    }
    let warm = proj.build(UnitReuse::Allowed);
    assert!(
        warm.units.iter().any(|u| u
            .frontend
            .as_ref()
            .is_some_and(|o| o.miss_reason == Some(align_driver::FirstDiff::CorruptEntry))),
        "an out-of-range span must be rejected, not rendered"
    );
}

// ---- P6: a foreign compiler never hits ---------------------------------------------------------

#[test]
fn a_foreign_compiler_fingerprint_never_hits() {
    let _serial = serial();
    let proj = two_module("foreign-compiler");
    proj.build(UnitReuse::Allowed);
    let entries = proj.unit_entries();
    let bytes = std::fs::read(&entries[0]).expect("read");
    let (key, entry) = unit_cache::decode_manifest(&bytes).expect("decode");

    // Republish the identical VALUE under a key that differs only in the compiler fingerprint: it
    // must be unaddressable from this compiler, so the real entry is untouched and the build still
    // hits its own.
    let mut foreign = key.clone();
    foreign.compiler_fingerprint = align_interface::Hash128 { lo: 0xdead, hi: 0xbeef };
    unit_cache::publish(&proj.cache, &foreign, &entry);
    let warm = proj.build(UnitReuse::Allowed);
    assert!(warm.units.iter().all(|u| u.is_reused()), "our own entries still serve");
    // And the foreign entry is inert: looking it up under OUR key set never returns it.
    assert_ne!(foreign.full_digest(), key.full_digest());
}

// ---- P17 / P34: link libraries ----------------------------------------------------------------

#[test]
fn blake3_provider_and_explicit_library_survive_warm_reuse() {
    use align_driver::NativeLibrary;
    let _serial = serial();
    let project = Proj::new("blake3-origins", &[("main.align", "fn main() {}\n")]);
    let uncalled = "fn unused() -> i64 { digest := crypto.blake3(\"a\"); return digest.len() }\n";
    let external = "extern \"C\" link(\"blake3\") { fn blake3_version() -> raw }\n";
    for (source, expected) in [
        (external.to_owned(), vec![NativeLibrary::from("blake3")]),
        (format!("import std.crypto\n{uncalled}"), vec![NativeLibrary::Blake3Provider]),
        (format!("import std.crypto\n{external}{uncalled}"),
            vec![NativeLibrary::from("blake3"), NativeLibrary::Blake3Provider]),
    ] {
        project.write("main.align", &format!("{source}fn main() {{}}\n"));
        let fresh = project.build(UnitReuse::Allowed);
        assert!(!fresh.units.is_empty());
        for unit in &fresh.units { assert_eq!(unit.link_libs, expected); }
        let warm = project.build(UnitReuse::Allowed);
        assert!(warm.units.iter().all(|unit| unit.is_reused()));
        for unit in &warm.units { assert_eq!(unit.link_libs, expected); }
    }
}

#[test]
fn ffi_declared_link_libraries_survive_reuse() {
    let _serial = serial();
    // The load-bearing case for persisting `link_libs` at all: a `link("m")` library is NOT a
    // capability, so it does not appear in `summary.capabilities` and could not be re-derived.
    let proj = Proj::new(
        "ffi-link",
        &[
            (
                "num.align",
                "module num\n\nextern \"C\" link(\"m\") {\n  fn sqrt(x: f64) -> f64\n}\n\npub fn root(x: f64) -> f64 {\n  unsafe {\n    return sqrt(x)\n  }\n}\n",
            ),
            ("main.align", "import num\n\nfn main() {\n    print(num.root(81.0) as i64)\n}\n"),
        ],
    );
    let cold = proj.build(UnitReuse::Forbidden);
    let cold_libs: Vec<(String, Vec<align_driver::NativeLibrary>)> =
        cold.units.iter().map(|u| (u.unit.clone(), u.link_libs.clone())).collect();
    assert!(
        cold_libs.iter().any(|(_, libs)| libs.iter().any(|l| l.name() == "m")),
        "the fixture must actually declare an FFI library: {cold_libs:?}"
    );
    let num = cold.units.iter().find(|u| u.unit == "num").expect("num unit");
    assert!(
        num.summary.capabilities.is_empty(),
        "and it must NOT be a capability, else the test does not discriminate"
    );

    proj.build(UnitReuse::Allowed);
    let warm = proj.build(UnitReuse::Allowed);
    assert!(warm.units.iter().all(|u| u.is_reused()));
    let warm_libs: Vec<(String, Vec<align_driver::NativeLibrary>)> =
        warm.units.iter().map(|u| (u.unit.clone(), u.link_libs.clone())).collect();
    assert_eq!(cold_libs, warm_libs, "a reused unit must carry the same link line");
}

// ---- P18: the static-input manifest is reconstructed, not stored -------------------------------

#[test]
fn the_reconstructed_static_input_manifest_matches_the_cold_one() {
    let _serial = serial();
    let proj = two_module("static-inputs");
    let cold = proj.build(UnitReuse::Forbidden);
    let cold_inputs: Vec<(String, Vec<u8>)> = cold
        .units
        .iter()
        .map(|u| (u.unit.clone(), u.static_inputs.canonical_bytes().expect("canonical manifest")))
        .collect();
    proj.build(UnitReuse::Allowed);
    let warm = proj.build(UnitReuse::Allowed);
    let warm_inputs: Vec<(String, Vec<u8>)> = warm
        .units
        .iter()
        .map(|u| (u.unit.clone(), u.static_inputs.canonical_bytes().expect("canonical manifest")))
        .collect();
    assert_eq!(
        cold_inputs, warm_inputs,
        "the manifest is a re-encoding of the summary for a descriptor-free unit, so reconstructing \
         it must be byte-identical to computing it"
    );
    // And the identity it feeds — the codegen key — is unchanged.
    for (cold_unit, warm_unit) in cold.units.iter().zip(warm.units.iter()) {
        assert_eq!(cold_unit.summary.impl_hash, warm_unit.summary.impl_hash);
    }
}

// ---- P21: concurrent producers agree ------------------------------------------------------------

#[test]
fn concurrent_producers_publish_identical_manifests() {
    let _serial = serial();
    let proj = two_module("concurrent");
    // Four processes racing to populate one cold cache root. Every publish is a staged write plus a
    // same-directory rename, and every producer of one key writes byte-identical bytes, so
    // last-writer-wins is harmless.
    let exe = env!("CARGO_BIN_EXE_alignc");
    let mut children = Vec::new();
    for _ in 0..4 {
        children.push(
            std::process::Command::new(exe)
                .args(["build", &proj.entry()])
                .env("ALIGNC_CACHE", &proj.cache)
            .current_dir(&proj.dir)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("spawn"),
        );
    }
    for mut child in children {
        child.wait().expect("wait");
    }
    let entries = proj.unit_entries();
    assert_eq!(entries.len(), 2, "one entry per unit, however many producers raced");
    // Every surviving manifest decodes, and no two producers wrote different bytes for one key:
    // that is what makes last-writer-wins harmless.
    for path in &entries {
        let bytes = std::fs::read(path).expect("read manifest");
        let (key, entry) = unit_cache::decode_manifest(&bytes).expect("a raced manifest must decode");
        assert_eq!(
            bytes,
            unit_cache::serialize_manifest(&key, &entry),
            "a raced manifest must be exactly what re-encoding its own contents produces"
        );
    }
    // A fifth process serves from the raced cache. It has to be another `alignc`, not this test
    // binary: the compiler fingerprint is the hash of the RUNNING executable, so the test binary
    // deliberately addresses a different namespace than the CLI it spawns.
    let warm = std::process::Command::new(exe)
        .args(["build", &proj.entry(), "--cache-stats"])
        .env("ALIGNC_CACHE", &proj.cache)
            .current_dir(&proj.dir)
        .output()
        .expect("spawn");
    let stderr = String::from_utf8_lossy(&warm.stderr);
    assert!(
        stderr.contains("2 frontend: 2 hit, 0 miss"),
        "a raced cache is still a usable cache; stderr:\n{stderr}"
    );
}

// ---- P5: a measurement toggle turns the whole cache off -----------------------------------------

#[test]
fn a_measurement_toggle_disables_the_cache() {
    let _serial = serial();
    let proj = two_module("toggle");
    let exe = env!("CARGO_BIN_EXE_alignc");
    let status = std::process::Command::new(exe)
        .args(["build", &proj.entry()])
        .env("ALIGNC_CACHE", &proj.cache)
            .current_dir(&proj.dir)
        .env("ALIGN_CONST_POOL", "off")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .expect("spawn");
    assert!(status.success());
    assert!(
        proj.unit_entries().is_empty(),
        "a probe/baseline build must never read or publish into the shared cache"
    );
}

// ---- P28 / P28b: composition with the in-process memo -------------------------------------------

#[test]
fn the_disk_cache_and_the_memo_compose() {
    let _serial = serial();
    let proj = two_module("memo-compose");
    // The memo is process-global and other tests share it, so this asserts only what is local: the
    // disk lookup runs on the DIGEST path, before anything renders, so it is consulted on every
    // fresh walk regardless of what the memo holds.
    let cold = proj.build(UnitReuse::Allowed);
    assert!(cold.units.iter().all(|u| !u.is_reused()));
    let warm = proj.build(UnitReuse::Allowed);
    assert!(
        warm.units.iter().all(|u| u.is_reused()),
        "the disk stage must be consulted even when the memo already holds this exact unit"
    );

    // P28b: a verified rehydration promotes into the memo, so materializing the same unit twice
    // across two walks does not rehydrate twice. Observable as: the second walk's materialize
    // succeeds and yields the identical MIR.
    proj.clear_objects();
    let mut first = proj.build(UnitReuse::Allowed);
    let index = first.units.iter().position(|u| u.unit == "lib").expect("lib");
    let first_hash = align_interface::codegen_impl_hash(first.materialize(index).expect("verify"));
    let mut second = proj.build(UnitReuse::Allowed);
    let index = second.units.iter().position(|u| u.unit == "lib").expect("lib");
    let second_hash = align_interface::codegen_impl_hash(second.materialize(index).expect("verify"));
    assert_eq!(first_hash, second_hash);
}

// ---- P25: the recorded outcome ------------------------------------------------------------------

#[test]
fn the_frontend_outcome_is_recorded_per_unit() {
    let _serial = serial();
    let proj = two_module("outcome");
    let cold = proj.build(UnitReuse::Allowed);
    for unit in &cold.units {
        let outcome = unit.frontend.as_ref().expect("an allowed walk records every unit");
        assert_eq!(outcome.stage, align_driver::CacheStage::UnitFrontend);
        assert_eq!(outcome.unit, unit.unit);
        assert!(!outcome.hit);
        assert_eq!(outcome.miss_reason, Some(align_driver::FirstDiff::NoPriorEntry));
    }
    let warm = proj.build(UnitReuse::Allowed);
    for unit in &warm.units {
        let outcome = unit.frontend.as_ref().expect("recorded");
        assert!(outcome.hit && outcome.miss_reason.is_none());
    }
}

// ---- P29: the render equivalence the key depends on ---------------------------------------------

#[test]
fn summary_to_source_depends_only_on_the_summary_and_its_closure() {
    let _serial = serial();
    // The key records `(summary_digest, closure_digest)` INSTEAD of the rendered interface source,
    // which is only sound because rendering is a pure function of exactly those two inputs. Two
    // projects in different directories with identical sources must render byte-identically.
    let first = two_module("render-pure-a");
    let second = two_module("render-pure-b");
    let render = |proj: &Proj| -> String {
        let build = proj.build(UnitReuse::Forbidden);
        let lib = build.units.iter().find(|u| u.unit == "lib").expect("lib");
        align_interface::summary_to_source(&lib.summary, &[]).expect("render")
    };
    assert_eq!(render(&first), render(&second));
}

// ---- key-shape guards used by the tests above ---------------------------------------------------

#[test]
fn a_synthetic_key_round_trips_through_the_store() {
    let _serial = serial();
    // Guards the tamper helpers: publishing a hand-built key/entry pair and reading it back must
    // recover exactly what was written, or every tamper test above would be vacuous.
    let proj = two_module("synthetic");
    let key = UnitKey {
        key_format_version: unit_cache::UNIT_KEY_FORMAT_VERSION,
        compiler_fingerprint: align_interface::Hash128 { lo: 1, hi: 2 },
        frontend_schema: align_interface::FORMAT_VERSION,
        env_toggles: vec![EnvToggle::Absent; unit_cache::KEYED_ENV_TOGGLES.len()],
        target_triple: "x86_64-unknown-linux-gnu".to_string(),
        object_format: 0,
        unit: "synthetic".to_string(),
        is_entry: false,
        source_digest: align_interface::Hash128 { lo: 3, hi: 4 },
        deps: vec![unit_cache::UnitDep {
            module: "dep".to_string(),
            state: DepState::Missing,
        }],
    };
    let entry = UnitEntry {
        summary_bytes: vec![9, 9, 9],
        diagnostics: Vec::new(),
        link_libs: vec!["z".into()],
    };
    std::fs::create_dir_all(&proj.cache).expect("create cache root");
    unit_cache::publish(&proj.cache, &key, &entry);
    let path = proj.cache.join("actions").join("unit").join(key.full_digest().to_hex());
    let bytes = std::fs::read(&path).expect("read back");
    let (decoded_key, decoded_entry) = unit_cache::decode_manifest(&bytes).expect("decode");
    assert_eq!(decoded_key, key);
    assert_eq!(decoded_entry, entry);
}

// ---- P13: the static-descriptor exclusion (the db-session firewall) ----------------------------

/// The shipped `pkg.db` modules, read from the repository at RUN time.
///
/// Read-only, and by path rather than `include_str!`, so this test never becomes a compile-time
/// dependency of `apps/db`. It needs a REAL descriptor because a static descriptor can only be
/// declared through a compiler-known constructor (`pkg.db.query`), which cannot be synthesized.
fn pkg_db_modules() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("apps").join("db");
    [
        "db.align",
        "db/sqlite.align",
        "db/postgres.align",
        "db/internal.align",
        "db/internal/postgres_status.align",
        "db/internal/resource.align",
        "db/internal/descriptor.align",
        "db/internal/sqlite.align",
        "db/internal/postgres.align",
    ]
    .iter()
    .map(|rel| {
        let path = root.join("pkg").join(rel);
        let src = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        (format!("pkg/{rel}"), src)
    })
    .collect()
}

fn pkg_kv_sources() -> (String, String) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("apps")
        .join("kv")
        .join("pkg")
        .join("kv");
    let package =
        std::fs::read_to_string(root.with_extension("align")).expect("read pkg.kv source");
    let resource = std::fs::read_to_string(root.join("internal").join("resource.align"))
        .expect("read pkg.kv resource source");
    (package, resource)
}

#[test]
fn pkg_kv_nested_source_frontend_cache_scope_is_exact() {
    let _serial = serial();
    let (package, resource) = pkg_kv_sources();
    let main = "import pkg.kv\n\nfn main() -> i32 = 0\n";
    let proj = Proj::new(
        "pkg-kv-nested-source",
        &[
            ("pkg/kv.align", &package),
            ("pkg/kv/internal/resource.align", &resource),
            ("main.align", main),
        ],
    );

    let cold = proj.build(UnitReuse::Allowed);
    for unit in ["pkg.kv.internal.resource", "pkg.kv", "main"] {
        assert!(!hit(&cold, unit), "cold {unit} must miss");
    }
    let warm = proj.build(UnitReuse::Allowed);
    for unit in ["pkg.kv.internal.resource", "pkg.kv", "main"] {
        assert!(hit(&warm, unit), "warm {unit} must hit");
    }

    proj.write(
        "pkg/kv/internal/resource.align",
        &format!("// cache comment probe\n{resource}"),
    );
    let comment = proj.build(UnitReuse::Allowed);
    assert!(!hit(&comment, "pkg.kv.internal.resource"));
    assert!(hit(&comment, "pkg.kv") && hit(&comment, "main"));
    proj.write("pkg/kv/internal/resource.align", &resource);
    let comment_reverted = proj.build(UnitReuse::Allowed);
    assert!(
        ["pkg.kv.internal.resource", "pkg.kv", "main"]
            .into_iter()
            .all(|unit| hit(&comment_reverted, unit))
    );

    let private_resource = resource.replace(
        "MAX_RESPONSE_BYTES: i64 := 536870912",
        "MAX_RESPONSE_BYTES: i64 := 536870911",
    );
    assert_ne!(private_resource, resource);
    proj.write("pkg/kv/internal/resource.align", &private_resource);
    let internal_edit = proj.build(UnitReuse::Allowed);
    assert!(!hit(&internal_edit, "pkg.kv.internal.resource"));
    assert!(hit(&internal_edit, "pkg.kv") && hit(&internal_edit, "main"));
    proj.write("pkg/kv/internal/resource.align", &resource);
    let internal_reverted = proj.build(UnitReuse::Allowed);
    assert!(
        ["pkg.kv.internal.resource", "pkg.kv", "main"]
            .into_iter()
            .all(|unit| hit(&internal_reverted, unit))
    );

    let private_package = package.replace(
        "READ_CHUNK_BYTES: i64 := 32768",
        "READ_CHUNK_BYTES: i64 := 16384",
    );
    assert_ne!(private_package, package);
    proj.write("pkg/kv.align", &private_package);
    let root_edit = proj.build(UnitReuse::Allowed);
    assert!(hit(&root_edit, "pkg.kv.internal.resource"));
    assert!(!hit(&root_edit, "pkg.kv"));
    assert!(hit(&root_edit, "main"));
    proj.write("pkg/kv.align", &package);
    let root_reverted = proj.build(UnitReuse::Allowed);
    assert!(
        ["pkg.kv.internal.resource", "pkg.kv", "main"]
            .into_iter()
            .all(|unit| hit(&root_reverted, unit))
    );

    let public_package = package.replace(
        "  max_response_bytes: i64,\n}",
        "  max_response_bytes: i64,\n  cache_identity_probe: i64,\n}",
    );
    assert_ne!(public_package, package);
    proj.write("pkg/kv.align", &public_package);
    let public_edit = proj.build(UnitReuse::Allowed);
    assert!(hit(&public_edit, "pkg.kv.internal.resource"));
    assert!(!hit(&public_edit, "pkg.kv"));
    assert!(!hit(&public_edit, "main"));
    proj.write("pkg/kv.align", &package);
    let public_reverted = proj.build(UnitReuse::Allowed);
    assert!(
        ["pkg.kv.internal.resource", "pkg.kv", "main"]
            .into_iter()
            .all(|unit| hit(&public_reverted, unit))
    );
}

#[test]
fn a_descriptor_owning_unit_is_never_cached() {
    let _serial = serial();
    let modules = pkg_db_modules();
    let mut files: Vec<(&str, &str)> =
        modules.iter().map(|(name, src)| (name.as_str(), src.as_str())).collect();
    // One descriptor-owning unit: a `pkg.db.query` constructor as the whole body of a named
    // zero-argument function is exactly the L5c static-descriptor form.
    let app = "module app.report\n\nimport pkg.db\n\npub Params { lo: i64 }\n\npub Row { id: i64 }\n\npub fn query() -> pkg.db.query<Params, Row> = pkg.db.query(\n  \"SELECT id FROM t WHERE id >= :lo\",\n  [],\n)\n";
    let main = "import pkg.db\nimport app.report\n\nfn main() {\n    print(1)\n}\n";
    files.push(("app/report.align", app));
    files.push(("main.align", main));
    let proj = Proj::new("descriptor-exclusion", &files);

    let (build, rendered) = proj.build_dirty(UnitReuse::Allowed);
    assert!(!build.diags.has_errors(), "the descriptor fixture must compile:\n{rendered}");
    let descriptor_owner = build
        .units
        .iter()
        .find(|u| u.unit == "app.report")
        .expect("the descriptor-owning unit must be built");
    assert!(!descriptor_owner.is_reused());

    // Which units did we actually publish?
    let published: std::collections::BTreeSet<String> = proj
        .unit_entries()
        .iter()
        .filter_map(|path| std::fs::read(path).ok())
        .filter_map(|bytes| unit_cache::decode_manifest(&bytes).map(|(key, _)| key.unit))
        .collect();
    assert!(
        published.contains("pkg.db.internal"),
        "the descriptor-FREE package units must publish, else this test proves nothing: {published:?}"
    );
    assert!(
        !published.contains("app.report"),
        "a unit owning static descriptors must NEVER be published: its result depends on files \
         under the project root and on the metadata publication lock, neither of which a replay \
         re-establishes. Published: {published:?}"
    );

    // And it is never SERVED either: a second build recomputes it while the package units hit.
    let warm = proj.build(UnitReuse::Allowed);
    assert!(!hit(&warm, "app.report"), "a descriptor-owning unit must never be served from disk");
    assert!(
        hit(&warm, "pkg.db.internal"),
        "while its descriptor-free dependencies still are — the exclusion is per unit, not per build"
    );
}

// ---- P3-5: closure_digest is load-bearing --------------------------------------------------

#[test]
fn a_closure_member_moving_within_the_loaded_set_misses_its_dependents() {
    let _serial = serial();
    // The discriminating shape for `closure_digest`. `main` imports `m1` and `m2`; `m1` imports
    // `leaf`, so all four modules are loaded either way and `main`'s dependency LIST is byte-equal
    // before and after. What changes is that `m2` gains an import of `leaf`, whose name stands in
    // what `main` reads of `m2`. No item of `m2` changes, so its interface_hash is unchanged, and
    // only the rendering of `m2` (which carries its import lines) differs. Without `closure_digest`
    // in the key, `main` would be served an entry checked against a DIFFERENT interface source.
    let proj = Proj::new(
        "closure-member-moves",
        &[
            ("leaf.align", "module leaf\n\npub fn one() -> i64 = 1\n"),
            ("m1.align", "module m1\n\nimport leaf\n\npub fn a() -> i64 = leaf.one()\n"),
            ("m2.align", "module m2\n\npub fn b<T>(x: T) -> i64 = \"leaf\".len()\n"),
            ("main.align", "import m1\nimport m2\n\nfn main() {\n    print(m1.a() + m2.b(true))\n}\n"),
        ],
    );
    let cold = proj.build(UnitReuse::Allowed);
    let dep_list = |build: &PackageBuild| -> Vec<(String, Vec<String>)> {
        build
            .units
            .iter()
            .map(|u| (u.unit.clone(), u.dep_interface_hashes.iter().map(|(m, _)| m.clone()).collect()))
            .collect()
    };
    let main_deps = |build: &PackageBuild| dep_list(build).into_iter().find(|(u, _)| u == "main");
    let cold_deps = main_deps(&cold);
    let cold_m2 = cold.units.iter().find(|u| u.unit == "m2").expect("m2").summary.interface_hash;

    // `m2` gains an import; its public surface does not move.
    proj.write("m2.align", "module m2\n\nimport leaf\n\npub fn b<T>(x: T) -> i64 = \"leaf\".len()\n");
    let warm = proj.build(UnitReuse::Allowed);
    let warm_m2 = warm.units.iter().find(|u| u.unit == "m2").expect("m2").summary.interface_hash;

    assert_eq!(cold_m2, warm_m2, "the fixture must leave m2's interface hash UNCHANGED");
    assert_eq!(
        cold_deps,
        main_deps(&warm),
        "and MAIN's dependency list unchanged — the loaded set never moved, so the only thing that \
         can discriminate main's key is m2's closure_digest"
    );
    assert!(!hit(&warm, "m2"), "m2's own source changed");
    assert!(
        !hit(&warm, "main"),
        "main is checked against m2's RENDERED interface, which now carries a different import set"
    );
    assert_eq!(miss_reason(&warm, "main"), Some(align_driver::FirstDiff::DepInterfaceHashes));
}

// ---- P2-1: a verified rehydration promotes into the memo -------------------------------------

#[test]
fn a_verified_rehydration_is_promoted_into_the_memo() {
    let _serial = serial();
    let proj = two_module("memo-promotion");
    proj.build(UnitReuse::Allowed); // populate disk (and, incidentally, the memo)

    // Start from "disk has it, the memo does not" — the state a fresh process is always in, and the
    // one the promotion exists for. `memo::clear` is safe here because this file is serialized.
    align_driver::memo::clear();
    proj.clear_objects();

    let before = align_driver::memo::stats();
    let mut first = proj.build(UnitReuse::Allowed);
    let index = first.units.iter().position(|u| u.unit == "lib").expect("lib");
    assert!(first.units[index].is_reused(), "the unit must come from disk, not the memo");
    first.materialize(index).expect("rehydration must verify");
    let after_first = align_driver::memo::stats();
    assert_eq!(
        after_first.unit_misses - before.unit_misses,
        1,
        "the first rehydration looks the memo up and finds nothing"
    );
    assert_eq!(after_first.unit_hits, before.unit_hits, "and certainly does not hit");

    // Second rehydration of the SAME unit, in the same process: the promotion must make it a memo
    // hit instead of a second full re-check.
    let mut second = proj.build(UnitReuse::Allowed);
    let index = second.units.iter().position(|u| u.unit == "lib").expect("lib");
    assert!(second.units[index].is_reused());
    second.materialize(index).expect("rehydration must verify");
    let after_second = align_driver::memo::stats();
    assert_eq!(
        after_second.unit_hits - after_first.unit_hits,
        1,
        "a verified rehydration must be promoted into the memo, so the next one is served from it"
    );
    assert_eq!(
        after_second.unit_misses, after_first.unit_misses,
        "and the second rehydration must not look anything else up"
    );
}

// ---- P2-3: the bounded retry, end to end -------------------------------------------------------

#[test]
fn a_stale_entry_makes_the_cli_retry_once_and_succeed() {
    let _serial = serial();
    let proj = two_module("cli-retry");
    let exe = env!("CARGO_BIN_EXE_alignc");
    let build = |args: &[&str]| -> std::process::Output {
        let mut command = std::process::Command::new(exe);
        command
            .arg("build")
            .arg(proj.entry())
            .args(args)
            .env("ALIGNC_CACHE", &proj.cache)
            .current_dir(&proj.dir);
        command.output().expect("spawn alignc")
    };
    let cold = build(&[]);
    assert!(cold.status.success(), "cold: {}", String::from_utf8_lossy(&cold.stderr));

    // Make one entry disagree with what recomputing it produces, keeping the manifest well-formed
    // (its value digest is recomputed on rewrite) — this is the "the key was incomplete" path, not
    // the corruption path.
    let mut tampered = false;
    for path in proj.unit_entries() {
        let bytes = std::fs::read(&path).expect("read");
        let Some((key, mut entry)) = unit_cache::decode_manifest(&bytes) else { continue };
        if key.unit != "lib" {
            continue;
        }
        entry.link_libs.push("definitely-not-a-real-library".into());
        std::fs::write(&path, unit_cache::serialize_manifest(&key, &entry)).expect("rewrite");
        tampered = true;
    }
    assert!(tampered, "the `lib` entry must exist to tamper with");
    proj.clear_objects(); // force the rehydration that discovers the disagreement

    let retried = build(&["--cache-stats"]);
    let stderr = String::from_utf8_lossy(&retried.stderr).into_owned();
    assert!(retried.status.success(), "the retry must produce a working build:\n{stderr}");
    assert_eq!(
        stderr.matches("rebuilding this package without cache reuse").count(),
        1,
        "exactly one retry, announced once:\n{stderr}"
    );
    assert!(
        stderr.contains("cached unit `lib`: cached unit disagreed with recomputation (link libraries)"),
        "the note must name the unit and the disagreeing component:\n{stderr}"
    );
    // Exactly one report of each stats block: the failed attempt renders nothing.
    assert_eq!(stderr.matches("unit(s): ").count(), 1, "one codegen summary:\n{stderr}");
    assert_eq!(
        stderr.matches("frontend: ").count(),
        0,
        "the retry forbids reuse, so it consults no frontend entry and prints no frontend block:\n{stderr}"
    );
    // The disagreement proved the key incomplete, so later ordinary builds keep recomputing that
    // unit instead of republishing a different value under the same unauthorized key.
    let rejected = build(&["--cache-stats"]);
    let rejected_err = String::from_utf8_lossy(&rejected.stderr).into_owned();
    assert!(rejected.status.success());
    assert!(
        rejected_err.contains("lib frontend miss (corrupt entry rebuilt)"),
        "the rejected key must remain a fail-closed miss:\n{rejected_err}"
    );
    assert!(
        rejected_err.contains("main frontend hit") && rejected_err.contains("2 frontend: 1 hit, 1 miss"),
        "rejection is per key, so unrelated entries still hit:\n{rejected_err}"
    );
}

// ---- P2-4: artifact-level equivalence ------------------------------------------------------------

#[test]
fn a_cold_build_and_an_all_hit_build_produce_the_same_executable() {
    let _serial = serial();
    let exe = env!("CARGO_BIN_EXE_alignc");
    let sources: &[(&str, &str)] = &[
        ("lib.align", "module lib\n\npub fn twice(n: i64) -> i64 = n * 2\n\nfn helper() -> i64 = 1\n"),
        ("main.align", "import lib\n\nfn main() {\n    print(lib.twice(21))\n}\n"),
    ];
    // Identical sources in two directories, sharing one cache root: the first build is cold, the
    // second is an all-hit served entirely from that root. The entry BASENAME is the same in both,
    // which matters on Mach-O — the linker embeds the output file's name in the ad-hoc code
    // signature, so two links differing only in destination NAME differ in bytes no matter what the
    // cache did (doc-10 §7 scopes the byte-identity row for exactly this reason).
    let cold = Proj::new("artifact-cold", sources);
    let mut warm = Proj::new("artifact-warm", sources);
    // The first project owns the cache through both builds.
    warm.cache.clone_from(&cold.cache);
    let run_build = |proj: &Proj| -> std::process::Output {
        std::process::Command::new(exe)
            .args(["build", &proj.entry(), "--cache-stats"])
            .env("ALIGNC_CACHE", &proj.cache)
            .current_dir(&proj.dir)
            .output()
            .expect("spawn alignc")
    };
    let cold_out = run_build(&cold);
    assert!(cold_out.status.success(), "{}", String::from_utf8_lossy(&cold_out.stderr));
    let warm_out = run_build(&warm);
    let warm_err = String::from_utf8_lossy(&warm_out.stderr);
    assert!(warm_out.status.success(), "{warm_err}");
    assert!(
        warm_err.contains("2 frontend: 2 hit, 0 miss") && warm_err.contains("2 unit(s): 2 hit, 0 miss"),
        "the second build must be an ALL-hit, else this compares nothing:\n{warm_err}"
    );

    let cold_exe = cold.dir.join("main");
    let warm_exe = warm.dir.join("main");
    let cold_bytes = std::fs::read(&cold_exe).expect("cold executable");
    let warm_bytes = std::fs::read(&warm_exe).expect("warm executable");
    assert_eq!(
        cold_bytes, warm_bytes,
        "an all-hit build must link a byte-identical executable to the cold build it reused"
    );
    // Belt and braces: the artifacts also behave identically.
    let cold_run = std::process::Command::new(&cold_exe).output().expect("run cold");
    let warm_run = std::process::Command::new(&warm_exe).output().expect("run warm");
    assert_eq!(cold_run.stdout, warm_run.stdout);
    assert_eq!(cold_run.status.code(), warm_run.status.code());
    assert_eq!(String::from_utf8_lossy(&cold_run.stdout).trim(), "42");
}

#[test]
fn retained_buffer_view_rejects_after_cached_helper_edit_and_revert() {
    let _serial = serial();
    let original = "module lib\npub Holder { view: slice<u8> }\nfn inner(borrow mut owner: Holder, borrow bytes: slice<u8>) {}\npub fn emit(borrow mut owner: Holder, borrow bytes: slice<u8>) { inner(owner, bytes) }\n";
    let main = "import lib\nfn caller(borrow mut owner: lib.Holder) {\n mut data := buffer(1)\n data.put_u8(65)\n bytes := data.bytes()\n lib.emit(owner, bytes)\n}\nfn main() {}\n";
    let project = Proj::new("retained-buffer-edit", &[("lib.align", original), ("main.align", main)]);
    let cold = project.build(UnitReuse::Allowed);
    assert!(!hit(&cold, "lib") && !hit(&cold, "main"));
    let hot = project.build(UnitReuse::Allowed);
    assert!(hit(&hot, "lib") && hit(&hot, "main"));
    project.write("lib.align", &original.replace("slice<u8>) {}", "slice<u8>) { owner.view = bytes }"));
    for reuse in [UnitReuse::Allowed, UnitReuse::Forbidden] {
        let (rejected, diagnostics) = project.build_dirty(reuse);
        assert!(rejected.diags.has_errors() && diagnostics.contains("shorter-lived"), "{diagnostics}");
    }
    project.write("lib.align", original);
    let reverted = project.build(UnitReuse::Allowed);
    assert!(hit(&reverted, "lib") && hit(&reverted, "main"));
}

#[test]
fn borrowed_projection_reads_survive_private_edit_and_cache_restore() {
    let _serial = serial();
    let original = "module lib\nfn suffix() -> str = \"first\"\npub fn selected(borrow input: Option<array<string>>) -> str = match input { Some(items) => items[0], None => suffix() }\n";
    let main = "import lib\nfn main() { input: Option<array<string>> := None; print(lib.selected(input)) }\n";
    let project = Proj::new("borrowed-projection-restore", &[("lib.align", original), ("main.align", main)]);
    let cold = project.build(UnitReuse::Allowed);
    assert!(!hit(&cold, "lib") && !hit(&cold, "main"));
    let hot = project.build(UnitReuse::Allowed);
    assert!(hit(&hot, "lib") && hit(&hot, "main"));
    project.write("lib.align", &original.replace("\"first\"", "\"second\""));
    let edited = project.build(UnitReuse::Allowed);
    assert!(!hit(&edited, "lib") && hit(&edited, "main"));
    project.write("lib.align", original);
    let restored = project.build(UnitReuse::Allowed);
    assert!(hit(&restored, "lib") && hit(&restored, "main"));

}

#[test]
fn named_time_generic_templates_survive_cache_change_and_restore() {
    let _serial = serial();
    let project = Proj::new("named-time", &[]);
    let source = "module lib\nimport std.time\nimport std.encoding\npub fn render<T>(marker: T, ns: i64) -> Result<string, Error> = time.rfc3339(ns)\npub fn parse(input: str) -> Result<i64, Error> = time.parse_rfc3339(input)\npub fn path(input: str) -> string = encoding.percent_encode_path(input)\n";
    project.write("lib.align", source);
    project.write("main.align", "import lib\npub fn main() -> Result<(), Error> {\n  text := lib.render(true, -1)?\n  print(lib.parse(text)?)\n  print(lib.path(text))\n  return Ok(())\n}\n");
    let mut cold = project.build(UnitReuse::Allowed);
    assert!(!hit(&cold, "lib") && !hit(&cold, "main"));
    let cold_mir: Vec<_> = (0..cold.units.len()).map(|i| {
        align_mir::print::program_to_string(cold.materialize(i).expect("cold time MIR"))
    }).collect();
    let mut warm = project.build(UnitReuse::Allowed);
    assert!(hit(&warm, "lib") && hit(&warm, "main"));
    for (i, expected) in cold_mir.iter().enumerate() {
        assert_eq!(&align_mir::print::program_to_string(warm.materialize(i).expect("rehydrated time MIR")), expected);
    }
    let edited = source.replace("time.rfc3339(ns)", "time.rfc3339_ms(ns)");
    project.write("lib.align", &edited);
    let mut changed = project.build(UnitReuse::Allowed);
    assert!(!hit(&changed, "lib") && !hit(&changed, "main"), "generic body is public interface content");
    let changed_mir: Vec<_> = (0..changed.units.len()).map(|i| {
        align_mir::print::program_to_string(changed.materialize(i).expect("changed time MIR"))
    }).collect();
    assert_ne!(changed_mir, cold_mir);
    project.write("lib.align", source);
    let mut restored = project.build(UnitReuse::Allowed);
    assert!(hit(&restored, "lib") && hit(&restored, "main"));
    for (i, expected) in cold_mir.iter().enumerate() {
        assert_eq!(&align_mir::print::program_to_string(restored.materialize(i).expect("restored time MIR")), expected);
    }
}

#[test]
fn bitset_return_root_change_invalidates_a_warm_consumer() {
    let _serial = serial();
    let lib = "module lib\nimport core.bitset\npub fn picked(left: slice<u8>, right: slice<u8>) -> bitset = bitset.view(left, 8)\n";
    let main = r#"import lib
fn main() {
  mut a := [0 as u8].to_array()
  mut b := [0 as u8].to_array()
  bits := lib.picked(a,b)
  b = [1 as u8].to_array()
  print(bits[0])
}
"#;
    let project = Proj::new("packed-bits-cache", &[("lib.align", lib), ("main.align", main)]);
    let cold = project.build(UnitReuse::Allowed);
    assert!(!hit(&cold, "main"));
    assert!(hit(&project.build(UnitReuse::Allowed), "main"));
    project.write("lib.align", &lib.replace("bitset.view(left", "bitset.view(right"));
    let (updated, diagnostics) = project.build_dirty(UnitReuse::Allowed);
    assert!(updated.diags.has_errors(), "{diagnostics}");
    assert!(diagnostics.contains("invalidated borrow"), "{diagnostics}");
    project.write("lib.align", lib);
    assert!(hit(&project.build(UnitReuse::Allowed), "main"));
}
