//! M15 S3a — incremental codegen-stage cache gates (`docs/impl/10-cache-first-optimization.md` §7).
//!
//! Every gate asserts a `CacheOutcome` (`hit` / `miss_reason`) or raw bytes — never elapsed time. The
//! cache is exercised through the library (`emit_object_cached` with an explicit `CacheContext::at`),
//! except the cross-process `impl_hash`-stability gate, which drives two fresh `alignc` subprocesses.
//!
//! The matrix: (1) no-op rebuild all-hit; (2) private dep-body edit → that unit MirDigest-miss, every
//! dependent hit + correct exe; (2b) a codegen-only type-table edit misses even when function MIR
//! is unchanged; (3) transitive A→B→C invalidation; (4) comment-only edit hit;
//! (5) edit-then-exact-revert hit (old CAS entry); (6) corrupted blob → corruption event + rebuild +
//! correct binary; (7) cold vs hit byte-identity (object + executable); (8) profile / `--export`
//! change miss with the right `FirstDiff`; (9) rt-lto on/off distinct keys; (10) cross-process
//! `impl_hash` stability (hit on the second subprocess); (11) an unimported file is outside the
//! build graph; (12) a killed producer's private staging remnant is never a hit; (13) resolved CPU
//! identity separates baseline/native artifacts.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use align_driver::{
    build_codegen_key, build_codegen_key_with_static_inputs, build_per_unit, emit_llvm_ir,
    emit_object_cached, link_objects, BuildTarget, CacheContext, CacheOutcome, FirstDiff, Hash128,
    PgoKey, Profile, StaticInputManifest,
};
use align_mir::print::program_to_string;
use align_span::SourceMap;

// ---- harness ------------------------------------------------------------------------------------

static NONCE: AtomicU64 = AtomicU64::new(0);
fn nonce() -> u64 {
    NONCE.fetch_add(1, Ordering::Relaxed)
}

fn backend() -> bool {
    align_driver::backend_available()
}

/// Whether the system C compiler is available (link/run gates skip when it is not).
fn cc_available() -> bool {
    std::process::Command::new("cc")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// A throwaway multi-file project directory (removed on drop). Files are (re)written by name; the
/// cache root and per-build object/executable paths live under the same directory.
struct Project {
    dir: PathBuf,
    entry: String,
}

impl Project {
    fn new(tag: &str, files: &[(&str, &str)], entry: &str) -> Project {
        let dir = std::env::temp_dir().join(format!("align-cache-{}-{tag}-{}", std::process::id(), nonce()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir project");
        let proj = Project { dir, entry: entry.to_string() };
        for (name, src) in files {
            proj.write(name, src);
        }
        proj
    }
    fn write(&self, name: &str, src: &str) {
        let path = self.dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create source parent");
        }
        std::fs::write(path, src).expect("write source");
    }
    fn entry_path(&self) -> PathBuf {
        self.dir.join(&self.entry)
    }
    fn cache(&self) -> CacheContext {
        CacheContext::at(self.dir.join("cache"))
    }
    fn cache_root(&self) -> PathBuf {
        self.dir.join("cache")
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// One cache-aware build: the per-unit walk, then `emit_object_cached` per unit into fresh object
/// paths (so a hit copies the CAS blob into a clean file). `exports` applies to the entry unit only.
struct Emitted {
    outcomes: Vec<CacheOutcome>,
    objs: Vec<PathBuf>,
    link_libs: Vec<align_driver::NativeLibrary>,
}

fn emit_all(
    proj: &Project,
    cache: &CacheContext,
    profile: Profile,
    target: BuildTarget,
    exports: &[String],
    rt_lto: bool,
) -> Emitted {
    let entry = proj.entry_path();
    let entry_src = std::fs::read_to_string(&entry).expect("read entry");
    let mut sm = SourceMap::new();
    let walk = build_per_unit(&mut sm, &entry.display().to_string(), &entry_src);
    assert!(!walk.diags.has_errors(), "unexpected build errors");
    let mut outcomes = Vec::new();
    let mut objs = Vec::new();
    let mut link_libs: Vec<align_driver::NativeLibrary> = Vec::new();
    for unit in &walk.units {
        let obj = proj.dir.join(format!("{}-{}.o", unit.unit.replace('.', "_"), nonce()));
        let unit_exports: &[String] = if unit.is_entry { exports } else { &[] };
        let outcome = emit_object_cached(
            cache,
            &unit.unit,
            unit.summary.impl_hash,
            &unit.mir,
            &obj,
            target.clone(),
            profile,
            unit_exports,
            rt_lto,
        )
        .expect("cached codegen");
        outcomes.push(outcome);
        objs.push(obj);
        for lib in &unit.mir.link_libs {
            if !link_libs.contains(lib) {
                link_libs.push(lib.clone());
            }
        }
    }
    Emitted { outcomes, objs, link_libs }
}

impl Emitted {
    fn outcome(&self, unit: &str) -> &CacheOutcome {
        self.outcomes.iter().find(|o| o.unit == unit).unwrap_or_else(|| panic!("no outcome for unit `{unit}`"))
    }
    fn all_hit(&self) -> bool {
        self.outcomes.iter().all(|o| o.hit)
    }
    /// Link + run; returns stdout. Caller must have checked `cc_available()`.
    fn run(&self, proj: &Project, profile: Profile) -> String {
        let obj_refs: Vec<&Path> = self.objs.iter().map(|p| p.as_path()).collect();
        let exe = proj.dir.join(format!("exe-{}", nonce()));
        link_objects(&align_driver::CDriver::default(), &obj_refs, &exe, &self.link_libs, profile).expect("link");
        let out = std::process::Command::new(&exe).output().expect("run");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
    /// The linked executable bytes (for byte-identity gates).
    ///
    /// The output path is FIXED per project, not nonce'd like [`Self::run`]'s: a byte-identity gate
    /// has to hold every input constant except the one under test (cold vs cache-hit), and the
    /// output filename is an input to the linker. On macOS it lands in the ad-hoc code signature,
    /// whose identifier is derived from the output file's name — so linking cold and hot to
    /// `exe-{nonce}` made the two differ by exactly those name bytes, on every run, regardless of
    /// the cache. Both links therefore write the same path; the first result is already read into
    /// memory before the second overwrites it.
    fn exe_bytes(&self, proj: &Project, profile: Profile) -> Vec<u8> {
        let obj_refs: Vec<&Path> = self.objs.iter().map(|p| p.as_path()).collect();
        let exe = proj.dir.join("exe-byte-identity");
        link_objects(&align_driver::CDriver::default(), &obj_refs, &exe, &self.link_libs, profile).expect("link");
        std::fs::read(&exe).expect("read exe")
    }
}

fn no_exports() -> Vec<String> {
    Vec::new()
}

fn pkg_kv_codegen_sources() -> (String, String) {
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
fn pkg_kv_nested_source_codegen_cache_scope_is_exact() {
    if !backend() {
        return;
    }
    let (package, resource) = pkg_kv_codegen_sources();
    let main = "import pkg.kv\n\nfn main() -> i32 = 0\n";
    let project = Project::new(
        "pkg-kv-nested-source",
        &[
            ("pkg/kv.align", &package),
            ("pkg/kv/internal/resource.align", &resource),
            ("main.align", main),
        ],
        "main.align",
    );
    let cache = project.cache();
    let emit = |project: &Project| {
        emit_all(
            project,
            &cache,
            Profile::Release,
            BuildTarget::Baseline,
            &no_exports(),
            false,
        )
    };

    let cold = emit(&project);
    assert!(cold.outcomes.iter().all(|outcome| !outcome.hit));
    assert!(
        emit(&project).all_hit(),
        "an unchanged pkg.kv graph must hit"
    );

    project.write(
        "pkg/kv/internal/resource.align",
        &format!("// cache comment probe\n{resource}"),
    );
    assert!(
        emit(&project).all_hit(),
        "a comment-only source edit retains every structural object"
    );
    project.write("pkg/kv/internal/resource.align", &resource);
    assert!(emit(&project).all_hit(), "an exact comment revert must hit");

    let private_resource = resource.replace(
        "MAX_RESPONSE_BYTES: i64 := 536870912",
        "MAX_RESPONSE_BYTES: i64 := 536870911",
    );
    assert_ne!(private_resource, resource);
    project.write("pkg/kv/internal/resource.align", &private_resource);
    let internal_edit = emit(&project);
    assert!(!internal_edit.outcome("pkg.kv.internal.resource").hit);
    assert!(internal_edit.outcome("pkg.kv").hit);
    assert!(internal_edit.outcome("main").hit);
    project.write("pkg/kv/internal/resource.align", &resource);
    assert!(
        emit(&project).all_hit(),
        "an exact internal revert must hit"
    );

    let private_package = package.replace(
        "READ_CHUNK_BYTES: i64 := 32768",
        "READ_CHUNK_BYTES: i64 := 16384",
    );
    assert_ne!(private_package, package);
    project.write("pkg/kv.align", &private_package);
    let root_edit = emit(&project);
    assert!(root_edit.outcome("pkg.kv.internal.resource").hit);
    assert!(!root_edit.outcome("pkg.kv").hit);
    assert!(root_edit.outcome("main").hit);
    project.write("pkg/kv.align", &package);
    assert!(emit(&project).all_hit(), "an exact root revert must hit");

    let public_package = package.replace(
        "  max_response_bytes: i64,\n}",
        "  max_response_bytes: i64,\n  cache_identity_probe: i64,\n}",
    );
    assert_ne!(public_package, package);
    project.write("pkg/kv.align", &public_package);
    let public_edit = emit(&project);
    assert!(public_edit.outcome("pkg.kv.internal.resource").hit);
    assert!(!public_edit.outcome("pkg.kv").hit);
    assert!(!public_edit.outcome("main").hit);
    project.write("pkg/kv.align", &package);
    assert!(emit(&project).all_hit(), "an exact public revert must hit");
}

// ---- Gate 1: no-op rebuild → all hit ------------------------------------------------------------

#[test]
fn gate1_noop_rebuild_all_hit() {
    if !backend() {
        return;
    }
    let proj = Project::new("noop", &[("main.align", "fn main() {\n  print(42)\n}\n")], "main.align");
    let cache = proj.cache();
    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(cold.outcomes.iter().all(|o| !o.hit), "cold build is all misses");
    assert_eq!(cold.outcome("main").miss_reason, Some(FirstDiff::NoPriorEntry));

    let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(hot.all_hit(), "a no-op rebuild must hit every unit");
    assert_eq!(hot.outcome("main").miss_reason, None);
}

// ---- Gate 2: private dep-body edit → that unit misses, dependents hit ----------------------------

#[test]
fn gate2_private_body_edit_misses_only_edited_unit() {
    if !backend() {
        return;
    }
    let lib_v1 = "module lib\npub fn pubfn(x: i64) -> i64 = x + secret(x)\nfn secret(x: i64) -> i64 = x * 2\n";
    let lib_v2 = "module lib\npub fn pubfn(x: i64) -> i64 = x + secret(x)\nfn secret(x: i64) -> i64 = x * 3\n";
    let main = "import lib\nfn main() {\n  print(lib.pubfn(3))\n}\n";
    let proj = Project::new("privbody", &[("lib.align", lib_v1), ("main.align", main)], "main.align");
    let cache = proj.cache();

    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(cold.outcomes.iter().all(|o| !o.hit));
    if cc_available() {
        assert_eq!(cold.run(&proj, Profile::Release), "9\n"); // 3 + 3*2
    }

    // Edit only lib's PRIVATE body: lib misses on its own impl_hash; main's key is unchanged → hit.
    proj.write("lib.align", lib_v2);
    let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!hot.outcome("lib").hit, "the edited unit must miss");
    assert_eq!(
        hot.outcome("lib").miss_reason,
        Some(FirstDiff::MirDigest),
        "a private-body edit misses on the unit's own MIR digest"
    );
    assert!(hot.outcome("main").hit, "a dependent whose interface inputs are unchanged must hit");
    if cc_available() {
        assert_eq!(hot.run(&proj, Profile::Release), "12\n"); // 3 + 3*3, proves the rebuild took effect
    }
}

/// A per-unit object key must cover the complete codegen input, not only the human-readable
/// function MIR. Both versions below print identical function MIR (`Hidden` is `struct#0` in each),
/// but LLVM reads a different field type from `Program::structs`. `inspect` is unreachable from
/// `main`, matching the failure class where a warm hit used to skip codegen of a changed dead
/// function. The changed program must miss, so any cold codegen result (success or failure) is also
/// the warm result.
#[test]
fn gate2_type_table_only_edit_cannot_hit() {
    if !backend() {
        return;
    }
    let v1 = "Hidden { value: i64 }\nfn inspect(x: Hidden) -> i64 = 0\nfn main() -> i32 = 0\n";
    let v2 = "Hidden { value: char }\nfn inspect(x: Hidden) -> i64 = 0\nfn main() -> i32 = 0\n";
    let proj = Project::new("type-table-digest", &[("main.align", v1)], "main.align");
    let cache = proj.cache();

    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!cold.outcome("main").hit);

    proj.write("main.align", v2);
    let changed = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!changed.outcome("main").hit, "a codegen-consumed type-table edit must miss");
    assert_eq!(
        changed.outcome("main").miss_reason,
        Some(FirstDiff::MirDigest),
        "the complete structural MIR fingerprint is the first changed key component"
    );
}

// ---- Gate 2b: a json.decode target-struct field RENAME invalidates the cache -------------------

/// A `json.decode` target struct's field name/type feeds the codegen descriptor table rather than
/// the surrounding statement sequence. A field RENAME at the same slot (or a NESTED struct's field
/// change) therefore exercises the complete structural codegen-input fingerprint, including its
/// type tables. Decode rvalues carry only the target id; cache safety does not rely on the human MIR
/// printer exposing every descriptor input. This gate pins that the rename misses on the unit's own
/// MIR digest — both flat and nested.
#[test]
fn gate2b_json_decode_field_rename_invalidates() {
    if !backend() {
        return;
    }
    // Flat: rename `k` → `zzz` with the JSON literal (still key "k") and every other line unchanged.
    let flat_v1 = "import core.json\nS { a: i64, k: str }\nfn main() -> Result<(), Error> {\n  s: S := json.decode(\"{\\\"a\\\":1,\\\"k\\\":\\\"x\\\"}\")?\n  print(s.a)\n  return Ok(())\n}\n";
    let flat_v2 = "import core.json\nS { a: i64, zzz: str }\nfn main() -> Result<(), Error> {\n  s: S := json.decode(\"{\\\"a\\\":1,\\\"k\\\":\\\"x\\\"}\")?\n  print(s.a)\n  return Ok(())\n}\n";
    let proj = Project::new("json-rename-flat", &[("main.align", flat_v1)], "main.align");
    let cache = proj.cache();
    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(cold.outcomes.iter().all(|o| !o.hit));
    if cc_available() {
        assert_eq!(cold.run(&proj, Profile::Release), "1\n"); // v1: key "k" matches → decode ok
    }
    proj.write("main.align", flat_v2);
    let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!hot.outcome("main").hit, "a decode target field rename must miss");
    assert_eq!(
        hot.outcome("main").miss_reason,
        Some(FirstDiff::MirDigest),
        "the structural MIR fingerprint includes the renamed field"
    );
    if cc_available() {
        // v2 declares `zzz` but the input still carries key "k" → strict decode fails (missing
        // `zzz`), `?` propagates the Err, `main` returns without printing. A stale hit on the v1
        // object would wrongly print "1\n"; the rebuilt v2 prints nothing.
        assert_eq!(hot.run(&proj, Profile::Release), "", "the rebuilt v2 must fail decoding, not serve the stale v1 object");
    }

    // Nested: renaming a NESTED struct's field must invalidate the parent's decode unit too.
    let nest_v1 = "import core.json\nInner { x: i64, k: str }\nOuter { id: i64, inner: Inner }\nfn main() -> Result<(), Error> {\n  o: Outer := json.decode(\"{\\\"id\\\":1,\\\"inner\\\":{\\\"x\\\":5,\\\"k\\\":\\\"h\\\"}}\")?\n  print(o.id)\n  return Ok(())\n}\n";
    let nest_v2 = "import core.json\nInner { x: i64, renamed: str }\nOuter { id: i64, inner: Inner }\nfn main() -> Result<(), Error> {\n  o: Outer := json.decode(\"{\\\"id\\\":1,\\\"inner\\\":{\\\"x\\\":5,\\\"k\\\":\\\"h\\\"}}\")?\n  print(o.id)\n  return Ok(())\n}\n";
    let projn = Project::new("json-rename-nested", &[("main.align", nest_v1)], "main.align");
    let cachen = projn.cache();
    let coldn = emit_all(&projn, &cachen, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(coldn.outcomes.iter().all(|o| !o.hit));
    projn.write("main.align", nest_v2);
    let hotn = emit_all(&projn, &cachen, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!hotn.outcome("main").hit, "a nested decode struct's field rename must miss");
    assert_eq!(
        hotn.outcome("main").miss_reason,
        Some(FirstDiff::MirDigest),
        "the structural MIR fingerprint includes nested type tables"
    );
}

// ---- Gate 2c: a union's array<Struct> ELEMENT field rename invalidates the cache ----------------

/// A shape-directed union's `array<Struct>` payload (J2b) reaches its element struct's fields through
/// the codegen descriptor, exactly like a nested-struct field — so an element field RENAME leaves
/// every other MIR statement byte-identical. This gate pins that the complete structural MIR
/// fingerprint includes that descriptor input and the warm cache misses.
#[test]
fn gate2c_json_union_array_element_rename_invalidates() {
    if !backend() {
        return;
    }
    // v1 element `Part { kind, text }`; v2 renames `text` → `txt` with the JSON literal keeping key
    // "text". Every other line is byte-identical.
    let v1 = "import core.json\nPart { kind: str, text: str }\nContent { Text(str), Parts(array<Part>) }\nfn main() -> Result<(), Error> {\n  arena {\n    c: Content := json.decode(\"[{\\\"kind\\\":\\\"a\\\",\\\"text\\\":\\\"b\\\"}]\")?\n    print(match c { Text(s) => -1, Parts(ps) => ps.len() })\n  }\n  return Ok(())\n}\n";
    let v2 = "import core.json\nPart { kind: str, txt: str }\nContent { Text(str), Parts(array<Part>) }\nfn main() -> Result<(), Error> {\n  arena {\n    c: Content := json.decode(\"[{\\\"kind\\\":\\\"a\\\",\\\"text\\\":\\\"b\\\"}]\")?\n    print(match c { Text(s) => -1, Parts(ps) => ps.len() })\n  }\n  return Ok(())\n}\n";
    let proj = Project::new("json-union-elem-rename", &[("main.align", v1)], "main.align");
    let cache = proj.cache();
    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(cold.outcomes.iter().all(|o| !o.hit));
    if cc_available() {
        assert_eq!(cold.run(&proj, Profile::Release), "1\n"); // v1: key "text" matches → 1 part
    }
    proj.write("main.align", v2);
    let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!hot.outcome("main").hit, "a union array-element field rename must miss");
    assert_eq!(
        hot.outcome("main").miss_reason,
        Some(FirstDiff::MirDigest),
        "the structural MIR fingerprint includes the union payload's element type table"
    );
    if cc_available() {
        // v2 requires key "txt" but the input carries "text" → strict decode fails, `?` propagates,
        // nothing prints. A stale v1 hit would wrongly print "1\n".
        assert_eq!(hot.run(&proj, Profile::Release), "", "the rebuilt v2 must fail decoding, not serve the stale v1 object");
    }
}

// ---- Gate 2d: an array<scalar> field's ELEMENT type change invalidates the cache ---------------

/// An `array<scalar>` field (T1b, kind-7 descriptor) feeds its element kind/width/sign through the
/// codegen descriptor tag rather than the surrounding statement sequence. Changing the element type
/// (`array<i64>` → `array<f64>`) at the same slot therefore pins that the complete structural MIR
/// fingerprint includes the descriptor input and the warm cache misses.
#[test]
fn gate2d_json_scalar_array_element_type_change_invalidates() {
    if !backend() {
        return;
    }
    // v1 `xs: array<i64>` → v2 `xs: array<f64>`; the JSON literal and every other line are unchanged.
    let v1 = "import core.json\nS { xs: array<i64> }\nfn main() -> Result<(), Error> {\n  arena {\n    v: S := json.decode(\"{\\\"xs\\\":[1,2,3]}\")?\n    print(v.xs.len())\n  }\n  return Ok(())\n}\n";
    let v2 = "import core.json\nS { xs: array<f64> }\nfn main() -> Result<(), Error> {\n  arena {\n    v: S := json.decode(\"{\\\"xs\\\":[1,2,3]}\")?\n    print(v.xs.len())\n  }\n  return Ok(())\n}\n";
    let proj = Project::new("json-scalar-arr-elem", &[("main.align", v1)], "main.align");
    let cache = proj.cache();
    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(cold.outcomes.iter().all(|o| !o.hit));
    proj.write("main.align", v2);
    let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!hot.outcome("main").hit, "a scalar-array element type change must miss");
    assert_eq!(
        hot.outcome("main").miss_reason,
        Some(FirstDiff::MirDigest),
        "the structural MIR fingerprint includes the scalar-array element type"
    );
}

// ---- Gate 2e: an Option<struct> payload field RENAME invalidates the cache ---------------------

/// An `Option<struct>` field's payload struct reaches its fields through the codegen descriptor
/// (decode) / the `OptionStructField` encode piece (T1b), rather than the surrounding statement
/// sequence. A payload field RENAME at the same slot therefore pins that the complete structural MIR
/// fingerprint includes the descriptor input and the warm cache misses.
#[test]
fn gate2e_json_option_struct_payload_rename_invalidates() {
    if !backend() {
        return;
    }
    // v1 payload `Inner { v, tag }`; v2 renames `tag` → `txt`. The JSON literal keeps key "tag"; every
    // other line is byte-identical. **Decode-only** (no `json.encode`) so this pins that the complete
    // structural Program covers an Option payload's descriptor inputs without a cache-only schema
    // string.
    let v1 = "import core.json\nInner { v: i64, tag: str }\nOuter { a: i64, b: Option<Inner> }\nfn main() -> Result<(), Error> {\n  arena {\n    p: Outer := json.decode(\"{\\\"a\\\":1,\\\"b\\\":{\\\"v\\\":9,\\\"tag\\\":\\\"h\\\"}}\")?\n    print(p.a)\n  }\n  return Ok(())\n}\n";
    let v2 = "import core.json\nInner { v: i64, txt: str }\nOuter { a: i64, b: Option<Inner> }\nfn main() -> Result<(), Error> {\n  arena {\n    p: Outer := json.decode(\"{\\\"a\\\":1,\\\"b\\\":{\\\"v\\\":9,\\\"tag\\\":\\\"h\\\"}}\")?\n    print(p.a)\n  }\n  return Ok(())\n}\n";
    let proj = Project::new("json-opt-struct-rename", &[("main.align", v1)], "main.align");
    let cache = proj.cache();
    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(cold.outcomes.iter().all(|o| !o.hit));
    proj.write("main.align", v2);
    let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!hot.outcome("main").hit, "an Option<struct> payload field rename must miss");
    assert_eq!(
        hot.outcome("main").miss_reason,
        Some(FirstDiff::MirDigest),
        "the structural MIR fingerprint includes the Option payload's type table"
    );
}

#[test]
fn json_scan_row_schema_rejection() {
    if !backend() {
        return;
    }
    let valid = "import core.json\nRow { score: i64 }\nfn main() -> Result<(), Error> {\n  rows: json.scanner<Row> := json.scan(\"[{\\\"score\\\":1}]\")\n  print(rows.score.sum()?)\n  return Ok(())\n}\n";
    let rejected = "import core.json\nRow { score: array<i64> }\nfn main() -> Result<(), Error> {\n  rows: json.scanner<Row> := json.scan(\"[]\")\n  print(rows.count()?)\n  return Ok(())\n}\n";
    let proj = Project::new("json-scan-schema-rejection", &[("main.align", valid)], "main.align");
    let cache = proj.cache();
    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!cold.outcome("main").hit, "the accepted Copy row must publish a cold artifact");
    let published = action_manifest_count(&proj.cache_root());
    let cache_before_reject = cache_tree_snapshot(&proj.cache_root());

    let mut sm = SourceMap::new();
    let bad = build_per_unit(&mut sm, "main.align", rejected);
    assert!(bad.units.is_empty(), "a rejected scanner row must publish no per-unit artifact");
    assert!(bad.diags.has_errors(), "the Move row must be rejected before codegen");
    assert!(
        align_driver::format_diagnostics(&sm, &bad.diags).contains(
            "`json.scan` row type 'Row' must be Copy; Move rows need per-row Drop before the scanner can reuse its row slot"
        ),
        "unexpected rejection diagnostics: {}",
        align_driver::format_diagnostics(&sm, &bad.diags)
    );
    assert_eq!(action_manifest_count(&proj.cache_root()), published, "rejected source must not publish a cache action");
    assert_eq!(
        cache_tree_snapshot(&proj.cache_root()),
        cache_before_reject,
        "rejected source must not create or mutate any cache-owned CAS, action, or index file"
    );

    proj.write("main.align", valid);
    let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(hot.all_hit(), "restoring the accepted Copy row must hit its prior artifact");
    assert_eq!(std::fs::read(&cold.objs[0]).expect("cold object"), std::fs::read(&hot.objs[0]).expect("hot object"));
}

#[test]
fn json_scan_per_unit_interface_row_ownership() {
    if !backend() {
        return;
    }
    let geom_copy = "module geom\npub Row { score: i64, label: Option<str> }\n";
    let geom_move = "module geom\npub Row { values: array<i64> }\n";
    let main = "module main\nimport core.json\nimport geom\nfn main() -> Result<(), Error> {\n  rows: json.scanner<geom.Row> := json.scan(\"[]\")\n  print(rows.count()?)\n  return Ok(())\n}\n";
    let proj = Project::new("json-scan-per-unit-row-ownership", &[("geom.align", geom_copy), ("main.align", main)], "main.align");
    let cache = proj.cache();
    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert_eq!(cold.outcomes.len(), 2, "the imported Copy row must produce both per-unit artifacts");
    assert!(cold.outcomes.iter().all(|outcome| !outcome.hit));
    let published = action_manifest_count(&proj.cache_root());
    assert_eq!(published, 2, "the cold imported-row build publishes one artifact per unit");
    let cache_before_reject = cache_tree_snapshot(&proj.cache_root());

    proj.write("geom.align", geom_move);
    let entry = proj.entry_path();
    let entry_src = std::fs::read_to_string(&entry).expect("read entry");
    let mut sm = SourceMap::new();
    let rejected = build_per_unit(&mut sm, &entry.display().to_string(), &entry_src);
    let diagnostics = align_driver::format_diagnostics(&sm, &rejected.diags);
    assert!(
        rejected.units.iter().all(|unit| unit.unit != "main"),
        "a Move row must not produce the dependent artifact; units={:?}, diagnostics:\n{}",
        rejected.units.iter().map(|unit| unit.unit.as_str()).collect::<Vec<_>>(),
        diagnostics
    );
    assert!(diagnostics.contains("must be Copy"), "unexpected imported-row rejection:\n{diagnostics}");
    assert_eq!(action_manifest_count(&proj.cache_root()), published, "rejected per-unit input must not publish cache actions");
    assert_eq!(
        cache_tree_snapshot(&proj.cache_root()),
        cache_before_reject,
        "rejected imported row must not create or mutate any cache-owned CAS, action, or index file"
    );

    proj.write("geom.align", geom_copy);
    let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(hot.all_hit(), "restoring the imported Copy row must hit both prior artifacts");
}

#[test]
fn json_scan_generic_return_context_no_publication() {
    if !backend() {
        return;
    }
    let valid = "module main\nimport core.json\nRow { score: i64 }\nfn identity<T>(value: T) -> T = value\nfn main() -> Result<(), Error> {\n  rows: json.scanner<Row> := identity(json.scan(\"[]\"))\n  print(rows.count()?)\n  return Ok(())\n}\n";
    let conflicting = "module main\nimport core.json\nRow { score: i64 }\nfn choose<T>(first: T, second: T) -> T = first\nfn main() -> Result<(), Error> {\n  rows: json.scanner<Row> := choose(json.scan(\"[]\"), 1)\n  print(rows.count()?)\n  return Ok(())\n}\n";
    let expected_conflict = "module main\nimport core.json\nRow { score: i64 }\nfn choose<T>(first: T, second: T) -> Result<T, T> {\n  loop {}\n}\nfn main() -> Result<(), Error> {\n  bad: Result<i64, bool> := choose(json.scan(\"[]\"), 1)\n  return Ok(())\n}\n";
    let expected_concrete_conflict = "module main\nimport core.json\nRow { score: i64 }\nfn choose<T>(first: T) -> Result<T, Error> {\n  loop {}\n}\nfn main() -> Result<(), Error> {\n  bad: Result<i64, bool> := choose(json.scan(\"[]\"))\n  return Ok(())\n}\n";
    let partial = "module main\nimport core.json\nRow { score: i64 }\nfn keep<T, U>(value: Result<T, U>, scan: json.scanner<Row>) -> T {\n  loop {}\n}\nfn main() -> Result<(), Error> {\n  value: i64 := keep(Ok(1), json.scan(\"[]\"))\n  return Ok(())\n}\n";
    let proj = Project::new("json-scan-generic-no-publication", &[("main.align", valid)], "main.align");
    let cache = proj.cache();
    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!cold.outcome("main").hit, "the accepted generic scanner must publish a cold artifact");
    let published = action_manifest_count(&proj.cache_root());
    let cache_before_reject = cache_tree_snapshot(&proj.cache_root());

    proj.write("main.align", conflicting);
    let entry = proj.entry_path();
    let entry_src = std::fs::read_to_string(&entry).expect("read entry");
    let mut sm = SourceMap::new();
    let rejected = build_per_unit(&mut sm, &entry.display().to_string(), &entry_src);
    let diagnostics = align_driver::format_diagnostics(&sm, &rejected.diags);
    assert!(rejected.units.is_empty(), "failed generic inference must produce no per-unit artifact");
    assert!(diagnostics.contains("type mismatch"), "unexpected generic rejection:\n{diagnostics}");
    assert_eq!(action_manifest_count(&proj.cache_root()), published, "failed generic inference must not publish a cache action");
    assert_eq!(
        cache_tree_snapshot(&proj.cache_root()),
        cache_before_reject,
        "failed generic inference must not create or mutate any cache-owned CAS, action, or index file"
    );

    proj.write("main.align", expected_conflict);
    let entry = proj.entry_path();
    let entry_src = std::fs::read_to_string(&entry).expect("read entry");
    let mut sm = SourceMap::new();
    let rejected = build_per_unit(&mut sm, &entry.display().to_string(), &entry_src);
    let diagnostics = align_driver::format_diagnostics(&sm, &rejected.diags);
    assert!(rejected.units.is_empty(), "expected-return conflict must produce no per-unit artifact");
    assert_eq!(diagnostics.matches("type mismatch").count(), 1, "unexpected expected-return diagnostics:\n{diagnostics}");
    assert!(!diagnostics.contains("cannot infer the scan row type"), "expected-return conflict must stop before scanner arguments:\n{diagnostics}");
    assert_eq!(action_manifest_count(&proj.cache_root()), published, "expected-return conflict must not publish a cache action");
    assert_eq!(
        cache_tree_snapshot(&proj.cache_root()),
        cache_before_reject,
        "expected-return conflict must not create or mutate any cache-owned CAS, action, or index file"
    );

    proj.write("main.align", expected_concrete_conflict);
    let entry = proj.entry_path();
    let entry_src = std::fs::read_to_string(&entry).expect("read entry");
    let mut sm = SourceMap::new();
    let rejected = build_per_unit(&mut sm, &entry.display().to_string(), &entry_src);
    let diagnostics = align_driver::format_diagnostics(&sm, &rejected.diags);
    assert!(rejected.units.is_empty(), "concrete expected-return conflict must produce no per-unit artifact");
    assert_eq!(diagnostics.matches("type mismatch").count(), 1, "unexpected concrete expected-return diagnostics:\n{diagnostics}");
    assert!(!diagnostics.contains("cannot infer the scan row type"), "concrete expected-return conflict must stop before scanner arguments:\n{diagnostics}");
    assert_eq!(action_manifest_count(&proj.cache_root()), published, "concrete expected-return conflict must not publish a cache action");
    assert_eq!(
        cache_tree_snapshot(&proj.cache_root()),
        cache_before_reject,
        "concrete expected-return conflict must not create or mutate any cache-owned CAS, action, or index file"
    );

    proj.write("main.align", partial);
    let entry = proj.entry_path();
    let entry_src = std::fs::read_to_string(&entry).expect("read entry");
    let mut sm = SourceMap::new();
    let rejected = build_per_unit(&mut sm, &entry.display().to_string(), &entry_src);
    let diagnostics = align_driver::format_diagnostics(&sm, &rejected.diags);
    assert!(rejected.units.is_empty(), "partial generic inference must produce no per-unit artifact");
    assert!(
        diagnostics.contains("generic argument 1 of 'keep' has a partially inferred type; annotate the argument or use a bare generic parameter"),
        "unexpected partial generic rejection:\n{diagnostics}"
    );
    assert_eq!(action_manifest_count(&proj.cache_root()), published, "partial generic inference must not publish a cache action");
    assert_eq!(
        cache_tree_snapshot(&proj.cache_root()),
        cache_before_reject,
        "partial generic inference must not create or mutate any cache-owned CAS, action, or index file"
    );

    proj.write("main.align", valid);
    let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(hot.outcome("main").hit, "restoring the accepted generic scanner must hit the prior artifact");
}

#[test]
fn json_scan_copy_row_mir_and_raw_llvm_identity() {
    if !backend() {
        return;
    }
    let source = "import core.json\nRow { score: i64 }\nfn main() -> Result<(), Error> {\n  rows: json.scanner<Row> := json.scan(\"[{\\\"score\\\":1}]\")\n  print(rows.score.sum()?)\n  return Ok(())\n}\n";
    let commented = format!("// accepted Copy-row identity twin\n{source}");
    let proj = Project::new("json-scan-copy-row-identity", &[("main.align", source)], "main.align");
    let cache = proj.cache();
    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    let mut cold_sm = SourceMap::new();
    let cold_walk = build_per_unit(&mut cold_sm, "main.align", source);
    assert!(!cold_walk.diags.has_errors(), "accepted identity fixture failed to check");
    let cold_mir = program_to_string(&cold_walk.units[0].mir);
    let cold_llvm = emit_llvm_ir(&cold_walk.units[0].mir, BuildTarget::Baseline, align_driver::Profile::Release, false, &[], false).expect("cold raw LLVM");

    proj.write("main.align", &commented);
    let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(hot.all_hit(), "a comment-only accepted-row twin must hit");
    let mut hot_sm = SourceMap::new();
    let hot_walk = build_per_unit(&mut hot_sm, "main.align", &commented);
    assert!(!hot_walk.diags.has_errors(), "commented identity fixture failed to check");
    let hot_mir = program_to_string(&hot_walk.units[0].mir);
    let hot_llvm = emit_llvm_ir(&hot_walk.units[0].mir, BuildTarget::Baseline, align_driver::Profile::Release, false, &[], false).expect("hot raw LLVM");
    assert_eq!(hot_mir, cold_mir, "accepted Copy-row MIR changed across an irrelevant source edit");
    assert_eq!(hot_llvm, cold_llvm, "accepted Copy-row raw LLVM changed across an irrelevant source edit");
    assert_eq!(std::fs::read(&cold.objs[0]).expect("cold object"), std::fs::read(&hot.objs[0]).expect("hot object"));
}

#[test]
fn json_scan_copy_row_codegen_key_identity_owner() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/json_scan_copy_identity.align");
    let source = std::fs::read_to_string(&fixture).expect("read scanner identity fixture");
    let mut source_map = SourceMap::new();
    let walk = build_per_unit(&mut source_map, &fixture.display().to_string(), &source);
    assert!(
        !walk.diags.has_errors(),
        "identity fixture must check cleanly:\n{}",
        align_driver::format_diagnostics(&source_map, &walk.diags)
    );
    let unit = walk
        .units
        .iter()
        .find(|unit| unit.unit == "main")
        .expect("identity fixture must produce the main unit");
    let key = build_codegen_key(
        &unit.unit,
        unit.summary.impl_hash,
        &BuildTarget::Baseline,
        Profile::Release,
        &[],
        false,
        PgoKey::Off,
    )
    .expect("build codegen key");

    let mut compiler_variant = key.clone();
    compiler_variant.compiler_build_id = Hash128::of(b"request-6-different-compiler");
    assert_eq!(
        key.first_diff(&compiler_variant),
        FirstDiff::CompilerBuildId,
        "the identity owner must exercise the production classifier"
    );
    assert_eq!(
        key.non_compiler_build_digest(),
        compiler_variant.non_compiler_build_digest(),
        "compiler build identity is the only intentionally ignored full-key input"
    );
    assert_ne!(
        key.full_digest(),
        compiler_variant.full_digest(),
        "full cache actions must remain isolated by compiler build identity"
    );

    let static_key = build_codegen_key_with_static_inputs(
        &unit.unit,
        unit.summary.impl_hash,
        &StaticInputManifest::empty(Hash128 { lo: 91, hi: 92 }),
        &BuildTarget::Baseline,
        Profile::Release,
        &[],
        false,
        PgoKey::Off,
    )
    .expect("build static-input codegen key");
    assert_eq!(
        key.first_diff(&static_key),
        FirstDiff::MirDigest,
        "static input identity must invalidate the producer through the existing MIR key component"
    );
}

// ---- Gate 3: transitive A→B→C invalidation ------------------------------------------------------

#[test]
fn gate3_transitive_invalidation() {
    if !backend() {
        return;
    }
    let c_v1 = "module c\nfn helper() -> i64 = 1\npub fn cval() -> i64 = helper()\n";
    // More on offer: a function with a body for the inliner, and one which is only declared.
    let c_pub = "module c\nfn helper() -> i64 = 1\npub fn cval() -> i64 = helper()\npub fn extra() -> i64 = 7\npub fn more(s: str) -> Option<i64> {\n  if s.len() == 0 { return None }\n  return Some(s.len())\n}\n";
    // A private-BODY change (existing fn body only) flips only c's impl_hash.
    let c_body = "module c\nfn helper() -> i64 = 2\npub fn cval() -> i64 = helper()\n";
    let b = "module b\nimport c\npub fn bval() -> i64 = c.cval() + 10\n";
    let a = "import b\nfn main() {\n  print(b.bval())\n}\n";
    let files = &[("c.align", c_v1), ("b.align", b), ("main.align", a)];

    // Case 1: what C offers more, and nobody uses, costs only C (plan 466).
    let proj = Project::new("trans-pub", files, "main.align");
    let cache = proj.cache();
    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(cold.outcomes.iter().all(|o| !o.hit));
    proj.write("c.align", c_pub);
    let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!hot.outcome("c").hit, "C's own impl_hash changed → C misses");
    assert!(hot.outcome("b").hit, "B uses nothing new");
    assert!(hot.outcome("main").hit, "A uses nothing new");

    // Case 2: private-body change to C forces only C to miss.
    let proj = Project::new("trans-body", files, "main.align");
    let cache = proj.cache();
    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(cold.outcomes.iter().all(|o| !o.hit));
    proj.write("c.align", c_body);
    let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!hot.outcome("c").hit, "C's private body changed → C misses");
    assert_eq!(hot.outcome("c").miss_reason, Some(FirstDiff::MirDigest));
    assert!(hot.outcome("b").hit, "B's MIR is unchanged → B hits");
    assert!(hot.outcome("main").hit, "A's MIR is unchanged → A hits");
}

/// Plan 466. The key has no interface any more, so the MIR alone must tell that something changed
/// which a unit uses: directly, through the body which another unit gives to the inliner, as a
/// value, as a stage of a pipeline, and in the layout of a type. The other units hit, except after a
/// change of a type: each unit has the table of all types.
#[test]
fn gate3_a_used_part_of_an_interface_invalidates() {
    if !backend() {
        return;
    }
    let c = |value: &str, scaled: &str, fields: &str, point: &str| {
        format!(
            "module c\npub Point {{ {fields} }}\npub fn cval() -> i64 = {value}\n\
             pub fn scale(x: i64) -> i64 = {scaled}\npub fn point() -> Point = Point {{ {point} }}\n"
        )
    };
    let first = c("1", "x * 2", "x: i64", "x: 5");
    let b = "module b\nimport c\npub fn bval() -> i64 = c.cval() + 10\n";
    let value = "module value\nimport c\nfn apply(f: fn(i64) -> i64, x: i64) -> i64 = f(x)\npub fn used() -> i64 {\n  return apply(c.scale, 3)\n}\n";
    let stage = "module stage\nimport c\npub fn used() -> i64 {\n  xs := [1, 2, 3]\n  return xs.map(c.scale).sum()\n}\n";
    let layout = "module layout\nimport c\npub fn used() -> i64 {\n  p := c.point()\n  return p.x\n}\n";
    let main = "import b\nimport value\nimport stage\nimport layout\nfn main() {\n  print(b.bval())\n  print(value.used())\n  print(stage.used())\n  print(layout.used())\n}\n";
    let files: &[(&str, &str)] = &[
        ("c.align", &first), ("b.align", b), ("value.align", value), ("stage.align", stage), ("layout.align", layout),
        ("main.align", main),
    ];
    for (tag, changed, output, missed) in [
        ("value", c("2", "x * 2", "x: i64", "x: 5"), "12\n6\n12\n5\n", &["b"][..]),
        ("scale", c("1", "x * 3", "x: i64", "x: 5"), "11\n9\n18\n5\n", &["value", "stage"][..]),
        ("layout", c("1", "x * 2", "w: i64, x: i64", "w: 9, x: 5"), "11\n6\n12\n5\n", &["b", "value", "stage", "layout"][..]),
    ] {
        let proj = Project::new(tag, files, "main.align");
        let cache = proj.cache();
        let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
        if cc_available() {
            assert_eq!(cold.run(&proj, Profile::Release), "11\n6\n12\n5\n");
        }
        proj.write("c.align", &changed);
        let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
        for unit in ["b", "value", "stage", "layout"] {
            assert_eq!(hot.outcome(unit).hit, !missed.contains(&unit), "{tag}: `{unit}`");
        }
        if cc_available() {
            assert_eq!(hot.run(&proj, Profile::Release), output, "{tag}");
        }
    }
}

/// `Debug` of `f64` writes every NaN alike, and the MIR is identified by its `Debug` form.
#[test]
fn gate3_the_sign_of_a_nan_invalidates() {
    if !backend() {
        return;
    }
    let main = "import c\nfn main() {\n  x := c.X\n  xs := c.XS\n  print(x.to_bits())\n  print(xs[1].to_bits())\n}\n";
    let c = |value: &str, element: &str| format!("module c\npub X := {value}\npub XS := [1.0, {element}]\n");
    let (plus, minus) = ("0.0 / 0.0", "-(0.0 / 0.0)");
    let (plus_bits, minus_bits) = ("9221120237041090560", "18444492273895866368");
    let proj = Project::new("nan-sign", &[("c.align", &c(plus, plus)), ("main.align", main)], "main.align");
    let cache = proj.cache();
    for (value, element, output) in [
        (plus, plus, [plus_bits, plus_bits]),
        (minus, plus, [minus_bits, plus_bits]),
        (minus, minus, [minus_bits, minus_bits]),
    ] {
        proj.write("c.align", &c(value, element));
        let built = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
        assert!(!built.outcome("main").hit, "{value}, {element}");
        if cc_available() {
            assert_eq!(built.run(&proj, Profile::Release), format!("{}\n{}\n", output[0], output[1]));
        }
    }
}

// ---- Gate 3b: a pub aggregate-constant value edit re-keys dependents -----------------------------

#[test]
fn gate3b_aggregate_const_element_edit_invalidates_dependents() {
    if !backend() {
        return;
    }
    // A `pub` aggregate constant's value is part of the MIR of each unit which materializes it, so
    // editing one element must miss every such dependent. The defining
    // unit has no codegen representation for the const and therefore stays hot under the exact
    // structural MIR digest — the real cross-unit cache proof (not just a hash inequality).
    let cfg_v1 = "module cfg\npub WEIGHTS := [2, 3, 5]\n";
    let cfg_v2 = "module cfg\npub WEIGHTS := [2, 3, 6]\n"; // one element edited
    let main = "import cfg\nfn main() {\n  print(cfg.WEIGHTS.sum())\n}\n";
    let proj = Project::new("agg-const-edit", &[("cfg.align", cfg_v1), ("main.align", main)], "main.align");
    let cache = proj.cache();

    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(cold.outcomes.iter().all(|o| !o.hit));
    if cc_available() {
        assert_eq!(cold.run(&proj, Profile::Release), "10\n"); // 2 + 3 + 5
    }

    // Edit one element of the pub aggregate constant.
    proj.write("cfg.align", cfg_v2);
    let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(hot.outcome("cfg").hit, "the defining unit's exact codegen input is unchanged");
    assert!(
        !hot.outcome("main").hit,
        "a dependent which materializes the constant must miss when its value changes"
    );
    if cc_available() {
        assert_eq!(hot.run(&proj, Profile::Release), "11\n"); // 2 + 3 + 6, proves the rebuild took effect
    }
}

#[test]
fn imported_constant_alias_tracks_transitive_value_edits() {
    if !backend() {
        return;
    }
    let base_v1 = "module base\npub VALUE: i64 := 4\n";
    let base_v2 = "module base\npub VALUE: i64 := 5\n";
    let middle = "module middle\nimport base\npub ALIAS := base.VALUE\n";
    let main = "import middle\nfn main() { print(middle.ALIAS) }\n";
    let proj = Project::new(
        "const-transitive-edit",
        &[("base.align", base_v1), ("middle.align", middle), ("main.align", main)],
        "main.align",
    );
    let cache = proj.cache();
    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(cold.outcomes.iter().all(|outcome| !outcome.hit));
    if cc_available() {
        assert_eq!(cold.run(&proj, Profile::Release), "4\n");
    }

    proj.write("base.align", base_v2);
    let rebuilt = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!rebuilt.outcome("main").hit, "an imported constant alias must re-key its consumer");
    if cc_available() {
        assert_eq!(rebuilt.run(&proj, Profile::Release), "5\n");
    }
}

// ---- Gate 4: comment-only edit → hit ------------------------------------------------------------

#[test]
fn gate4_comment_only_edit_hits() {
    if !backend() {
        return;
    }
    let v1 = "fn main() {\n  print(secret(3))\n}\nfn secret(x: i64) -> i64 = x * 2\n";
    let cmt = "// a harmless comment\nfn main() {\n  print(secret(3))\n}\nfn secret(x: i64) -> i64 = x * 2\n";
    let proj = Project::new("comment", &[("main.align", v1)], "main.align");
    let cache = proj.cache();
    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(cold.outcomes.iter().all(|o| !o.hit));
    // impl_hash is MIR-based (blind to comments), so the key is unchanged → hit.
    proj.write("main.align", cmt);
    let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(hot.all_hit(), "a comment-only edit lowers to identical MIR → the codegen cache hits");
}

// ---- Gate 5: edit then exact revert → hit (old CAS entry) ----------------------------------------

#[test]
fn gate5_edit_then_revert_hits_old_entry() {
    if !backend() {
        return;
    }
    let v1 = "fn main() {\n  print(secret(3))\n}\nfn secret(x: i64) -> i64 = x * 2\n";
    let v2 = "fn main() {\n  print(secret(3))\n}\nfn secret(x: i64) -> i64 = x * 3\n";
    let proj = Project::new("revert", &[("main.align", v1)], "main.align");
    let cache = proj.cache();
    let _ = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false); // publish v1
    proj.write("main.align", v2);
    let e2 = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!e2.outcome("main").hit, "the body edit misses");
    // Revert to the exact v1 bytes: the v1 full-key action was never overwritten → hit its old CAS blob.
    proj.write("main.align", v1);
    let e3 = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(e3.all_hit(), "an exact revert must re-hit the original CAS entry");
}

#[test]
fn record_builder_nominal_identity_and_definition_edit_revert() {
    if !backend() {
        return;
    }
    let records_v1 = concat!(
        "module records\n",
        "pub Item { name: string, tags: array<string>, value: i64 }\n",
        "fn tags() -> array<string> { mut b: array_builder<string> := array_builder()\n",
        "  b.push(\"tag\".clone())\n",
        "  return b.build() }\n",
        "pub fn make(value: i64) -> Item = Item{name: \"item\".clone(), tags: tags(), value: value}\n",
    );
    let records_v2 = concat!(
        "module records\n",
        "pub Item { name: string, tags: array<string>, value: i64, active: bool }\n",
        "fn tags() -> array<string> { mut b: array_builder<string> := array_builder()\n",
        "  b.push(\"tag\".clone())\n",
        "  return b.build() }\n",
        "pub fn make(value: i64) -> Item = Item{name: \"item\".clone(), tags: tags(), value: value, active: true}\n",
    );
    let main = concat!(
        "module main\n",
        "import records\n",
        "fn main() -> i32 {\n",
        "  mut items: array_builder<records.Item> := array_builder()\n",
        "  items.push(records.make(7))\n",
        "  return items.build().len() as i32\n",
        "}\n",
    );
    let project = Project::new(
        "record-builder-definition",
        &[("records.align", records_v1), ("main.align", main)],
        "main.align",
    );
    let cache = project.cache();
    let _ = emit_all(&project, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);

    project.write("records.align", records_v2);
    let edited = emit_all(&project, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!edited.outcome("records").hit, "the reachable record definition edit must miss its producer");
    assert!(!edited.outcome("main").hit, "the imported builder specialization must miss with its dependency identity");

    project.write("records.align", records_v1);
    let reverted = emit_all(&project, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(reverted.all_hit(), "an exact reachable-definition revert must restore the original identities");
}

#[test]
fn borrowed_element_graph_edit_invalidates_exact_dependents_and_reverts() {
    if !backend() {
        return;
    }
    let records_v1 = concat!(
        "module records\n",
        "pub Record { value: string }\n",
        "fn adjustment() -> i64 = 1\n",
        "pub fn inspect(borrow record: Record) -> i64 = record.value.len() + adjustment()\n",
        "pub fn make() -> array<Record> { mut b: array_builder<Record> := array_builder()\n",
        "  b.push(Record { value: \"align\".clone() })\n",
        "  return b.build() }\n",
        "pub fn names() -> array<string> { mut b: array_builder<string> := array_builder()\n",
        "  b.push(\"cached\".clone())\n",
        "  return b.build() }\n",
    );
    let records_v2 = concat!(
        "module records\n",
        "pub Record { value: string, marker: i64 }\n",
        "fn adjustment() -> i64 = 1\n",
        "pub fn inspect(borrow record: Record) -> i64 = record.value.len() + record.marker + adjustment()\n",
        "pub fn make() -> array<Record> { mut b: array_builder<Record> := array_builder()\n",
        "  b.push(Record { value: \"align\".clone(), marker: 1 })\n",
        "  return b.build() }\n",
        "pub fn names() -> array<string> { mut b: array_builder<string> := array_builder()\n",
        "  b.push(\"cached\".clone())\n",
        "  return b.build() }\n",
    );
    let records_private_edit = records_v1.replace(
        "fn adjustment() -> i64 = 1",
        "fn adjustment() -> i64 = 2",
    );
    let main = concat!(
        "module main\n",
        "import records\n",
        "fn main() -> i32 { values := records.make(); names := records.names()\n",
        "  return (records.inspect(values[0]) + names[0].len()) as i32 }\n",
    );
    let project = Project::new(
        "borrowed-element-graph",
        &[("records.align", records_v1), ("main.align", main)],
        "main.align",
    );
    let cache = project.cache();

    let cold = emit_all(
        &project,
        &cache,
        Profile::Release,
        BuildTarget::Baseline,
        &no_exports(),
        false,
    );
    assert!(cold.outcomes.iter().all(|outcome| !outcome.hit));
    let hot = emit_all(
        &project,
        &cache,
        Profile::Release,
        BuildTarget::Baseline,
        &no_exports(),
        false,
    );
    assert!(hot.all_hit(), "the unchanged borrowed-element graph must hit");

    project.write("records.align", records_v2);
    let edited = emit_all(
        &project,
        &cache,
        Profile::Release,
        BuildTarget::Baseline,
        &no_exports(),
        false,
    );
    assert!(
        !edited.outcome("records").hit,
        "the element graph owner must miss after its public definition changes"
    );
    assert!(
        !edited.outcome("main").hit,
        "the indexed-borrow consumer must miss with the changed dependency identity"
    );

    project.write("records.align", records_v1);
    let reverted = emit_all(
        &project,
        &cache,
        Profile::Release,
        BuildTarget::Baseline,
        &no_exports(),
        false,
    );
    assert!(
        reverted.all_hit(),
        "an exact graph revert must restore both prior artifacts"
    );

    project.write("records.align", &records_private_edit);
    let unrelated = emit_all(
        &project,
        &cache,
        Profile::Release,
        BuildTarget::Baseline,
        &no_exports(),
        false,
    );
    assert!(
        !unrelated.outcome("records").hit,
        "the private body owner must miss on its own edit"
    );
    assert!(
        unrelated.outcome("main").hit,
        "a private body edit must not invalidate the unchanged indexed-borrow consumer"
    );
}

// ---- Gate 6: corrupted blob → corruption event + rebuild + correct binary ------------------------

#[test]
fn gate6_corrupted_blob_rebuilds() {
    if !backend() {
        return;
    }
    let src = "fn main() {\n  print(secret(3))\n}\nfn secret(x: i64) -> i64 = x * 2\n";
    let proj = Project::new("corrupt", &[("main.align", src)], "main.align");
    let cache = proj.cache();
    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    // Test seam: compute the CAS blob path from the object bytes and overwrite it with garbage.
    let obj_bytes = std::fs::read(&cold.objs[0]).expect("read cold object");
    let hex = Hash128::of(&obj_bytes).to_hex();
    let blob = proj.cache_root().join("cas").join(&hex[..2]).join(&hex);
    assert!(blob.exists(), "the cold build must have published the CAS blob");
    std::fs::write(&blob, b"not an object file").expect("corrupt the blob");

    let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!hot.outcome("main").hit, "a corrupted blob forces a rebuild");
    assert_eq!(
        hot.outcome("main").miss_reason,
        Some(FirstDiff::CorruptEntry),
        "a digest-verify failure is reported as a corruption event"
    );
    // The rebuilt object is valid again (its bytes re-hash to the same digest → republished CAS).
    let rebuilt = std::fs::read(&hot.objs[0]).expect("read rebuilt object");
    assert_eq!(rebuilt, obj_bytes, "the rebuild reproduces the original (byte-identical) object");
    if cc_available() {
        assert_eq!(hot.run(&proj, Profile::Release), "6\n");
    }
}

// ---- Gate 7: cold vs hit byte-identity (object + executable) -------------------------------------

#[test]
fn gate7_cold_and_hit_are_byte_identical() {
    if !backend() {
        return;
    }
    let files = &[("lib.align", "module lib\npub fn f(x: i64) -> i64 = x * 3\n"), ("main.align", "import lib\nfn main() {\n  print(lib.f(7))\n}\n")];
    let proj = Project::new("coldhit", files, "main.align");
    let cache = proj.cache();

    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(cold.outcomes.iter().all(|o| !o.hit));
    let cold_objs: Vec<Vec<u8>> = cold.objs.iter().map(|p| std::fs::read(p).unwrap()).collect();

    let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(hot.all_hit());
    let hot_objs: Vec<Vec<u8>> = hot.objs.iter().map(|p| std::fs::read(p).unwrap()).collect();
    assert_eq!(cold_objs, hot_objs, "hit object bytes must equal cold object bytes");

    if cc_available() {
        let cold_exe = cold.exe_bytes(&proj, Profile::Release);
        let hot_exe = hot.exe_bytes(&proj, Profile::Release);
        assert_eq!(cold_exe, hot_exe, "the executable must be byte-identical between a cold and a fully-hit build");
    }
}

// ---- Gate 8: profile change / --export change → miss with the right FirstDiff --------------------

#[test]
fn gate8_profile_and_export_first_diffs() {
    if !backend() {
        return;
    }
    // Profile change.
    let proj = Project::new("profile", &[("main.align", "fn main() {\n  print(42)\n}\n")], "main.align");
    let cache = proj.cache();
    let _ = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    let dev = emit_all(&proj, &cache, Profile::Dev, BuildTarget::Baseline, &no_exports(), false);
    assert!(!dev.outcome("main").hit);
    assert_eq!(dev.outcome("main").miss_reason, Some(FirstDiff::Profile), "a profile change misses on the profile component");

    // --export change (entry unit).
    let proj = Project::new("export", &[("main.align", "pub fn foo() -> i64 = 7\nfn main() {\n  print(foo())\n}\n")], "main.align");
    let cache = proj.cache();
    let _ = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    let exp = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &["foo".to_string()], false);
    assert!(!exp.outcome("main").hit);
    assert_eq!(exp.outcome("main").miss_reason, Some(FirstDiff::Exports), "an --export change misses on the export set");
}

// ---- Gate 9: rt-lto on/off → distinct keys ------------------------------------------------------

#[test]
fn gate9_rt_lto_distinct_keys() {
    if !backend() {
        return;
    }
    let proj = Project::new("rtlto", &[("main.align", "fn main() {\n  print(hello(\"x\"))\n}\nfn hello(s: str) -> i64 = if s == \"x\" { 1 } else { 0 }\n")], "main.align");
    let cache = proj.cache();
    let off = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(off.outcomes.iter().all(|o| !o.hit));
    let on = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), true);
    assert!(!on.outcome("main").hit, "rt-lto on is a distinct key from rt-lto off");
    assert_eq!(on.outcome("main").miss_reason, Some(FirstDiff::RtLto), "the rt-lto mode is the differing key component");
    // And rt-lto on is itself cacheable: a second rt-lto-on build hits.
    let on2 = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), true);
    assert!(on2.all_hit(), "a repeated rt-lto-on build hits its own key");
}

// ---- Disabled fast path: no cache dir, verbatim object, `None` reason ----------------------------

#[test]
fn disabled_cache_emits_verbatim_without_touching_disk() {
    if !backend() {
        return;
    }
    let proj = Project::new("disabled", &[("main.align", "fn main() {\n  print(secret(4))\n}\nfn secret(x: i64) -> i64 = x * 2\n")], "main.align");

    // Enabled cold build → the reference object bytes + a populated cache.
    let enabled = emit_all(&proj, &proj.cache(), Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    let ref_obj = std::fs::read(&enabled.objs[0]).unwrap();

    // Disabled build → miss with NO reason (cache not consulted) and byte-identical object; crucially
    // it must not create the cache root at all (the gating that keeps the binary hash off the hot path).
    let disabled = emit_all(&proj, &CacheContext::Disabled, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!disabled.outcome("main").hit);
    assert_eq!(disabled.outcome("main").miss_reason, None, "a disabled cache reports no first-diff reason");
    let dis_obj = std::fs::read(&disabled.objs[0]).unwrap();
    assert_eq!(dis_obj, ref_obj, "the disabled path emits byte-identical object bytes");

    // A CacheContext::Disabled never writes anywhere; a separate never-touched root stays absent.
    let untouched = proj.dir.join("never-created-root");
    assert!(!untouched.exists());
    assert!(!CacheContext::Disabled.is_enabled());
}

// ---- Gate 10: cross-process impl_hash stability (fresh alignc subprocesses) ----------------------

/// Count the action manifests under a cache root (recursively over `actions/codegen`).
fn action_manifest_count(root: &Path) -> usize {
    let dir = root.join("actions").join("codegen");
    match std::fs::read_dir(&dir) {
        Ok(entries) => entries.filter(|e| e.as_ref().map(|e| e.path().is_file()).unwrap_or(false)).count(),
        Err(_) => 0,
    }
}

/// Snapshot every cache-owned file, not just action manifests. A rejected semantic/per-unit walk
/// must leave the CAS blobs and index pointers untouched as well as the visible action manifest.
fn cache_tree_snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn visit(root: &Path, path: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
        let Ok(entries) = std::fs::read_dir(path) else {
            return;
        };
        for entry in entries.flatten() {
            let child = entry.path();
            let relative = child
                .strip_prefix(root)
                .expect("cache child under root")
                .to_string_lossy()
                .into_owned();
            let metadata = std::fs::symlink_metadata(&child).expect("cache metadata");
            if metadata.is_dir() {
                visit(root, &child, files);
            } else if metadata.is_file() {
                files.insert(relative, std::fs::read(&child).expect("cache file"));
            } else if metadata.file_type().is_symlink() {
                files.insert(
                    relative,
                    std::fs::read_link(&child)
                        .expect("cache symlink")
                        .to_string_lossy()
                        .as_bytes()
                        .to_vec(),
                );
            }
        }
    }

    let mut files = BTreeMap::new();
    visit(root, root, &mut files);
    files
}

#[test]
fn gate10_cross_process_impl_hash_stability() {
    if !backend() || !cc_available() {
        return;
    }
    let proj = Project::new("xproc", &[("main.align", "fn main() {\n  print(secret(3))\n}\nfn secret(x: i64) -> i64 = x * 2\n")], "main.align");
    let alignc = env!("CARGO_BIN_EXE_alignc");
    let shared = proj.dir.join("xcache");

    let run_once = || {
        std::process::Command::new(alignc)
            .arg("build")
            .arg("main.align")
            .current_dir(&proj.dir)
            .env("ALIGNC_CACHE", &shared)
            .output()
            .expect("spawn alignc")
    };

    let out1 = run_once();
    assert!(out1.status.success(), "first alignc build failed: {}", String::from_utf8_lossy(&out1.stderr));
    let count1 = action_manifest_count(&shared);
    assert_eq!(count1, 1, "one unit → one action manifest after the first build");
    let exe1 = std::fs::read(proj.dir.join("main")).expect("read exe after run 1");

    let out2 = run_once();
    assert!(out2.status.success(), "second alignc build failed: {}", String::from_utf8_lossy(&out2.stderr));
    let count2 = action_manifest_count(&shared);
    // A stable cross-process key ⇒ the second build re-hits the same action digest and adds NO new
    // manifest. An unstable impl_hash would have written a second action file at a different digest.
    assert_eq!(count2, count1, "a stable cross-process impl_hash re-hits the same key (no new manifest)");
    let exe2 = std::fs::read(proj.dir.join("main")).expect("read exe after run 2");
    assert_eq!(exe1, exe2, "the cross-process cache-hit executable is byte-identical");
}

// ---- Gate 13b: the ALIGN_SORT_ADAPTIVE measurement toggle never poisons the shared cache ---------

/// The `ALIGN_SORT_ADAPTIVE` toggle (doc-12 §4.1) changes emitted codegen for a `.sort()` unit. Its
/// effect flows into `impl_hash` (so the object-cache key already differs), AND `CacheContext::from_env`
/// forces the cache off when it is set (fail-closed). This end-to-end gate proves no poisoning: a
/// baseline (`=off`) build between two shipped-shape builds neither publishes into nor reads from the
/// shared cache, so the shipped-shape object is served byte-identical and is never replaced by the
/// baseline one. Drives fresh `alignc` subprocesses (isolated env — never touches this process's env).
#[test]
fn gate13b_sort_adaptive_toggle_never_poisons_cache() {
    if !backend() || !cc_available() {
        return;
    }
    let src = "fn main() -> Result<(), Error> {\n\
        \x20 xs := [5, 3, 4, 1, 2].sort()\n\
        \x20 print(xs[0])\n\
        \x20 return Ok(())\n\
        }\n";
    let proj = Project::new("sortpoison", &[("main.align", src)], "main.align");
    let alignc = env!("CARGO_BIN_EXE_alignc");
    let shared = proj.dir.join("scache");

    let build = |adaptive_off: bool| {
        let mut cmd = std::process::Command::new(alignc);
        cmd.arg("build").arg("main.align").current_dir(&proj.dir).env("ALIGNC_CACHE", &shared);
        if adaptive_off {
            cmd.env("ALIGN_SORT_ADAPTIVE", "off");
        } else {
            cmd.env_remove("ALIGN_SORT_ADAPTIVE");
        }
        let out = cmd.output().expect("spawn alignc");
        assert!(out.status.success(), "alignc build failed: {}", String::from_utf8_lossy(&out.stderr));
        std::fs::read(proj.dir.join("main")).expect("read built exe")
    };

    // 1. Shipped shape (toggle unset) → publishes the adaptive object; one action manifest.
    let e1 = build(false);
    assert_eq!(action_manifest_count(&shared), 1, "the shipped-shape build publishes one action manifest");

    // 2. Baseline (`=off`) → cache forced off: publishes NOTHING (manifest count unchanged) and the
    //    exe differs from the shipped shape (the toggle genuinely changes codegen — sanity).
    let e2 = build(true);
    assert_eq!(action_manifest_count(&shared), 1, "the `=off` build must not publish into the shared cache (cache forced off)");
    assert_ne!(e1, e2, "the toggle must change emitted codegen (else the poisoning test proves nothing)");

    // 3. Shipped shape again → re-hits the adaptive manifest: byte-identical to run 1, NOT poisoned
    //    by the intervening baseline build.
    let e3 = build(false);
    assert_eq!(action_manifest_count(&shared), 1, "the second shipped-shape build re-hits (no new manifest)");
    assert_eq!(e1, e3, "the shipped-shape exe must be byte-identical — the baseline build never poisoned the cache");
}

// ---- Gate 13c: the ALIGN_BUFFER_DONATE measurement toggle never poisons the shared cache ---------

/// The `ALIGN_BUFFER_DONATE` toggle (doc-10 §8.1) changes emitted codegen for a donated
/// materialization unit (`make().map(f).to_array()`). Same contract as Gate 13b: the effect flows
/// into `impl_hash` (key differs) AND `CacheContext::from_env` forces the cache off when it is set,
/// so a `=off` baseline build between two shipped-shape builds neither publishes nor reads, and the
/// shipped-shape object is served byte-identical.
#[test]
fn gate13c_buffer_donate_toggle_never_poisons_cache() {
    if !backend() || !cc_available() {
        return;
    }
    let src = "fn make() -> array<i64> = [1, 2, 3, 4, 5].to_array()\n\
        fn dbl(x: i64) -> i64 = x * 2\n\
        fn main() -> Result<(), Error> {\n\
        \x20 print(make().map(dbl).to_array().sum())\n\
        \x20 return Ok(())\n\
        }\n";
    let proj = Project::new("donatepoison", &[("main.align", src)], "main.align");
    let alignc = env!("CARGO_BIN_EXE_alignc");
    let shared = proj.dir.join("scache");

    let build = |donate_off: bool| {
        let mut cmd = std::process::Command::new(alignc);
        cmd.arg("build").arg("main.align").current_dir(&proj.dir).env("ALIGNC_CACHE", &shared);
        if donate_off {
            cmd.env("ALIGN_BUFFER_DONATE", "off");
        } else {
            cmd.env_remove("ALIGN_BUFFER_DONATE");
        }
        let out = cmd.output().expect("spawn alignc");
        assert!(out.status.success(), "alignc build failed: {}", String::from_utf8_lossy(&out.stderr));
        std::fs::read(proj.dir.join("main")).expect("read built exe")
    };

    // 1. Shipped shape (toggle unset) → publishes the donated-shape object; one action manifest.
    let e1 = build(false);
    assert_eq!(action_manifest_count(&shared), 1, "the shipped-shape build publishes one action manifest");

    // 2. Baseline (`=off`) → cache forced off: publishes nothing and differs from the donated shape.
    let e2 = build(true);
    assert_eq!(action_manifest_count(&shared), 1, "the `=off` build must not publish into the shared cache (cache forced off)");
    assert_ne!(e1, e2, "the toggle must change emitted codegen (else the poisoning test proves nothing)");

    // 3. Shipped shape again → re-hits the donated manifest, byte-identical, not poisoned.
    let e3 = build(false);
    assert_eq!(action_manifest_count(&shared), 1, "the second shipped-shape build re-hits (no new manifest)");
    assert_eq!(e1, e3, "the shipped-shape exe must be byte-identical — the baseline build never poisoned the cache");
}

// ---- Gate 11: an unused, unimported file is outside every existing action -----------------------

#[test]
fn gate11_unimported_file_edit_keeps_all_units_hot() {
    if !backend() {
        return;
    }
    let files = &[
        ("lib.align", "module lib\npub fn f(x: i64) -> i64 = x + 1\n"),
        ("main.align", "import lib\nfn main() {\n  print(lib.f(41))\n}\n"),
    ];
    let proj = Project::new("unimported", files, "main.align");
    let cache = proj.cache();
    let cold = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(cold.outcomes.iter().all(|o| !o.hit));

    proj.write("unused.align", "module unused\npub fn value() -> i64 = 1\n");
    let added = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(added.all_hit(), "adding an unimported file must not enter the unit graph or invalidate existing actions");

    proj.write("unused.align", "module unused\npub fn value() -> i64 = 999\n");
    let edited = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(edited.all_hit(), "editing an unimported file must leave every existing unit hot");
}

// ---- Gate 12: producer killed before publish leaves no readable entry ---------------------------

#[test]
fn gate12_orphaned_private_stage_is_never_a_hit() {
    if !backend() {
        return;
    }
    let proj = Project::new("killed-publish", &[("main.align", "fn main() {\n  print(42)\n}\n")], "main.align");
    let cache = proj.cache();

    // This is the only filesystem state a process killed between staged write and atomic rename can
    // leave. It has no final action-manifest name and therefore must be invisible to lookup.
    let action_dir = proj.cache_root().join("actions").join("codegen");
    std::fs::create_dir_all(&action_dir).expect("mkdir action dir");
    let orphan = action_dir.join(format!(".cache-stage-dead-{}", nonce()));
    std::fs::write(&orphan, b"partial manifest bytes").expect("write orphan stage");

    let rebuilt = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!rebuilt.outcome("main").hit, "an orphaned stage is not a published cache entry");
    assert_eq!(rebuilt.outcome("main").miss_reason, Some(FirstDiff::NoPriorEntry));
    assert!(orphan.exists(), "ordinary lookup/publish must not mistake or rename an unrelated orphan stage");

    let hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(hot.all_hit(), "the safe rebuild publishes a complete entry for the next build");
}

// ---- Gate 13: resolved baseline/native CPU identity separates object namespaces -----------------

#[test]
fn gate13_cpu_change_misses_only_the_cpu_namespace() {
    if !backend() {
        return;
    }
    let proj = Project::new("cpu-key", &[("main.align", "fn main() {\n  print(42)\n}\n")], "main.align");
    let cache = proj.cache();
    let baseline = emit_all(&proj, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!baseline.outcome("main").hit);

    let native = emit_all(&proj, &cache, Profile::Release, BuildTarget::Native, &no_exports(), false);
    assert!(!native.outcome("main").hit, "native codegen must not reuse the baseline object");
    assert_eq!(native.outcome("main").miss_reason, Some(FirstDiff::Cpu));

    let native_hot = emit_all(&proj, &cache, Profile::Release, BuildTarget::Native, &no_exports(), false);
    assert!(native_hot.all_hit(), "the native namespace is independently cacheable");
}

#[test]
fn r63_json_identity_matrix() {
    if !backend() { return; }
    let original = r#"
import core.json
Inner { value: f32 }
Row { text: string, inner: Inner }
fn main() -> Result<(), Error> {
  row: Row := json.decode("{\"text\":\"x\",\"inner\":{\"value\":0.3}}")?
  print(json.encode(row)?)
  return Ok(())
}
"#;
    let project = Project::new("r63-json-codegen-identity", &[("main.align", original)], "main.align");
    let cache = project.cache();
    let emit = || emit_all(&project, &cache, Profile::Release, BuildTarget::Baseline, &no_exports(), false);
    assert!(!emit().outcome("main").hit);
    assert!(emit().all_hit());
    for changed in [original.replace("value: f32", "value: f64"), original.replace("json.encode(row)", "json.encode_bounded(row, 100)")] {
        project.write("main.align", &changed);
        let result = emit();
        assert!(!result.outcome("main").hit);
        assert_eq!(result.outcome("main").miss_reason, Some(FirstDiff::MirDigest));
        project.write("main.align", original);
        assert!(emit().all_hit());
    }
}

// ---- Gate 14: the resolved deployment target is part of the codegen identity --------------------

/// The codegen key's triple is the SAME resolved string the machine is built from, so a cache hit
/// implies byte-identical codegen, and it never carries the Darwin kernel patch level — which is not
/// a compilation input and used to invalidate the whole cache on an OS patch bump (issue 1087).
#[test]
fn gate14_codegen_key_triple_is_the_resolved_identity() {
    if !backend() {
        return;
    }
    let key = build_codegen_key(
        "main",
        Hash128::of(b"impl"),
        &BuildTarget::Baseline,
        Profile::Release,
        &no_exports(),
        false,
        PgoKey::Off,
    )
    .expect("build a codegen key");
    let resolved = align_codegen_llvm::resolve_target_identity(&BuildTarget::Baseline)
        .expect("resolve the host identity");
    assert_eq!(
        key.target_triple, resolved.triple,
        "the key must hash the EXACT triple codegen uses"
    );
    assert!(
        !key.target_triple.contains("darwin"),
        "the kernel version is not a codegen input: {}",
        key.target_triple
    );
}

/// Two `--deployment-target` values are two codegen identities: the second build against the same
/// cache must not be served the first build's object. Proven on the produced bytes (the object's
/// `LC_BUILD_VERSION`), so it holds whatever the key's internal shape is. macOS only — the
/// deployment target is an Apple concept and the flag is refused elsewhere.
#[test]
#[cfg(target_os = "macos")]
fn gate14b_deployment_target_separates_cached_objects() {
    if !backend() {
        return;
    }
    let proj = Project::new(
        "deploy",
        &[("lib.align", "pub fn k(x: i64) -> i64 = x + 1\n")],
        "lib.align",
    );
    let shared = proj.dir.join("deploycache");
    let alignc = env!("CARGO_BIN_EXE_alignc");
    let emit = |version: &str| {
        let out = std::process::Command::new(alignc)
            .args(["emit-obj", "lib.align", "--deployment-target", version])
            .current_dir(&proj.dir)
            .env("ALIGNC_CACHE", &shared)
            .output()
            .expect("spawn alignc");
        assert!(
            out.status.success(),
            "emit-obj at {version} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        macho_minos(&proj.dir.join("lib.o")).expect("an LC_BUILD_VERSION in the emitted object")
    };
    assert_eq!(emit("14.0"), "14.0");
    assert_eq!(
        emit("15.0"),
        "15.0",
        "a different deployment target is a different codegen identity, not a cache hit"
    );
    // And the same value re-hits its own key rather than churning.
    assert_eq!(emit("14.0"), "14.0");
}

/// Explicit SDK provenance reaches Mach-O and is part of the codegen identity. Reusing one cache
/// across two values must never serve the first object's load command for the second request;
/// omission remains the pre-#1093 `sdk n/a` representation (packed zero).
#[test]
#[cfg(target_os = "macos")]
fn gate14c_sdk_version_stamps_objects_and_separates_cached_values() {
    if !backend() {
        return;
    }
    let proj = Project::new(
        "sdk-version",
        &[("lib.align", "pub fn k(x: i64) -> i64 = x + 1\n")],
        "lib.align",
    );
    let shared = proj.dir.join("sdkcache");
    let alignc = env!("CARGO_BIN_EXE_alignc");
    let ir = std::process::Command::new(alignc)
        .args([
            "emit-llvm",
            "lib.align",
            "--sdk-version",
            "27.1.2",
            "--stage",
            "raw",
        ])
        .current_dir(&proj.dir)
        .output()
        .expect("spawn alignc emit-llvm");
    assert!(ir.status.success(), "{}", String::from_utf8_lossy(&ir.stderr));
    assert!(
        String::from_utf8_lossy(&ir.stdout)
            .contains("!{i32 2, !\"SDK Version\", [3 x i32] [i32 27, i32 1, i32 2]}"),
        "selected SDK flag is absent or malformed:\n{}",
        String::from_utf8_lossy(&ir.stdout)
    );
    let emit = |version: Option<&str>| {
        let mut command = std::process::Command::new(alignc);
        command
            .args(["emit-obj", "lib.align", "--no-rt-lto"])
            .current_dir(&proj.dir)
            .env("ALIGNC_CACHE", &shared);
        if let Some(version) = version {
            command.args(["--sdk-version", version]);
        }
        let out = command.output().expect("spawn alignc");
        assert!(
            out.status.success(),
            "emit-obj at {version:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        macho_sdk(&proj.dir.join("lib.o")).expect("an LC_BUILD_VERSION in the emitted object")
    };
    assert_eq!(emit(None), "n/a");
    assert_eq!(emit(Some("27.1.2")), "27.1.2");
    assert_eq!(emit(Some("28")), "28.0");
    assert_eq!(emit(Some("27.1.2")), "27.1.2");
}

#[test]
fn gate14d_invalid_sdk_version_fails_before_source_or_artifact_work() {
    let proj = Project::new("sdk-invalid", &[], "missing.align");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_alignc"))
        .args(["emit-obj", "missing.align", "--sdk-version", "65536"])
        .current_dir(&proj.dir)
        .output()
        .expect("spawn alignc");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("--sdk-version"), "{stderr}");
    assert!(stderr.contains("major must be in 1..=65535"), "{stderr}");
    assert!(!stderr.contains("missing.align"), "source I/O ran before SDK validation: {stderr}");
    assert!(!proj.dir.join("missing.o").exists());
}

#[test]
#[cfg(not(target_os = "macos"))]
fn gate14e_sdk_version_rejects_non_apple_targets_before_source_work() {
    let proj = Project::new("sdk-platform", &[], "missing.align");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_alignc"))
        .args(["emit-obj", "missing.align", "--sdk-version", "27.0"])
        .current_dir(&proj.dir)
        .output()
        .expect("spawn alignc");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("--sdk-version does not apply"), "{stderr}");
    assert!(!stderr.contains("missing.align"), "source I/O ran before SDK validation: {stderr}");
}

/// `LC_BUILD_VERSION`'s `minos` as `"<major>.<minor>"`, parsed from the Mach-O bytes.
#[cfg(target_os = "macos")]
fn macho_minos(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let u32_at = |at: usize| -> Option<u32> {
        let slice: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
        Some(u32::from_le_bytes(slice))
    };
    if u32_at(0)? != 0xfeed_facf {
        return None;
    }
    let ncmds = u32_at(16)?;
    let mut at = 32usize;
    for _ in 0..ncmds {
        let cmd = u32_at(at)?;
        let cmdsize = u32_at(at + 4)? as usize;
        if cmdsize < 8 {
            return None;
        }
        if cmd == 0x32 {
            let packed = u32_at(at + 12)?;
            return Some(format!("{}.{}", packed >> 16, (packed >> 8) & 0xff));
        }
        at = at.checked_add(cmdsize)?;
    }
    None
}

#[cfg(target_os = "macos")]
fn macho_sdk(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let u32_at = |at: usize| -> Option<u32> {
        let slice: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
        Some(u32::from_le_bytes(slice))
    };
    if u32_at(0)? != 0xfeed_facf {
        return None;
    }
    let ncmds = u32_at(16)?;
    let mut at = 32usize;
    for _ in 0..ncmds {
        let cmd = u32_at(at)?;
        let cmdsize = u32_at(at + 4)? as usize;
        if cmdsize < 8 {
            return None;
        }
        if cmd == 0x32 {
            let packed = u32_at(at + 16)?;
            return (packed == 0).then_some("n/a".to_string()).or_else(|| {
                let major = packed >> 16;
                let minor = (packed >> 8) & 0xff;
                let patch = packed & 0xff;
                Some(if patch == 0 {
                    format!("{major}.{minor}")
                } else {
                    format!("{major}.{minor}.{patch}")
                })
            });
        }
        at = at.checked_add(cmdsize)?;
    }
    None
}
