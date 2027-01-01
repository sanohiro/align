# Cache-first compilation and output-code optimization

**R63 implementation contract:**
[Plan 47](47-json-numeric-contract.md) supersedes this document's JSON float
exclusions, infallible/arena-view encoder result, bounded-only encoder IR/native
names and V1/V2 JSON transport. Both encoders return owned `Result<string, Error>`;
§§1–5 fix errors, ownership, V3 descriptor/envelope, interface 11 -> 12, the unified
HIR/MIR operation and exact ABI rows. §8 owns closure and §9 performance evidence.
Historical vectors/version transitions and current shipped ABI inventories below
remain baseline records, not alternate implementation contracts. In particular,
plan 47 records the replacement ABI counts and rows.

Status: **CACHE ARCHITECTURE SHIPPED.** Private staging/atomic publication, per-unit summaries,
content-addressed object storage, default-on reuse, parallel codegen of misses, and separate
ThinLTO phase caches have landed. This is the durable source for the original 2026-07-12
cache-first audit and the decisions that followed it; unchecked measurement and reproducibility
items below remain proposals, not descriptions of a missing CAS. Audit baseline: commit
`ad7e4c8b57ad`, arm64 macOS, LLVM 22.1.8, rustc 1.96.1.

> **Cold/cache parity defect resolved (2026-07-25):** the per-unit `impl_hash` now fingerprints the
> exact structural MIR program handed to codegen: functions, type tables, declarations, linkage,
> slot alignment, and source locations when present. The old function-text hash omitted backend
> inputs; changing an unreachable function's struct shape could therefore retain an old key and let
> a cache hit skip a cold codegen failure. A changed backend input now always misses, so cache state
> cannot change build success. JSON decode, encode, and scan MIR nodes consequently carry target ids
> only; the former copied schema summaries are gone. `ALIGNC_CACHE=off` remains useful to request a
> deliberately cold run, but is no longer a correctness-audit workaround.

> **Static-input extension settled 2026-07-27 (not yet implemented):** a producer unit may declare
> exact static inputs only through a compiler-known constructor used as the single whole body of a
> named zero-argument non-generic descriptor function. Its sorted
> `(File(logical_path)|Inline(query_id), content_hash, consumer_kind)` list joins source in the unit
> action identity; only the `File` form performs pre-frontend I/O.
> Query source SQL plus deterministic per-driver wire SQL/rewrite maps, metadata, and generated
> thunks affect `impl_hash` and producer object/link identity; the
> exported Params/Row/driver/static-option contract alone affects `interface_hash`. A SQL-only edit
> therefore misses the producer while unchanged consumers remain hot. Full contract:
> `17-library-boundary-prerequisites.md` §§5–6.

The status labels in this document are deliberate:

- **CONFIRMED** — reproduced against the baseline, or directly proven from the implementation.
- **REQUIRED** — an architectural constraint for a sound cache, not an optional optimization.
- **PROPOSED** — the preferred design direction; settle its remaining details in the M15 review.
- **MEASURE-FIRST** — a plausible output/runtime optimization, not approved to ship until a written
  gate is met.
- **ALREADY PLANNED** — recorded only to draw the boundary; do not count it as a new finding here.

No language semantics or user-facing syntax are changed by this note.

---

## 1. Decision summary

The cache-first priority is sound, in both meanings of "cache":

1. **Build artifact reuse.** Make repeated builds skip work safely and make independent builds of
   the same input converge on one immutable artifact.
2. **CPU cache locality.** Reduce working-set size, memory traffic, active write streams, and
   cache-coherence traffic before pursuing instruction-level tricks.

The immediate order is:

1. Fix the predictable temporary-artifact collision. It is a correctness prerequisite for any
   parallel or cached build.
2. Pin reproducible artifacts and deterministic diagnostics with regression tests.
3. Add a whole-program content-addressed object cache without waiting for M15 unit boundaries.
4. In M15, split interface and implementation fingerprints so private edits do not invalidate
   consumers.
5. Repair the cache-sensitive benchmark methodology, then probe buffer donation, blocked AoS→SoA
   construction, and `task_group` batching. Add stack lifetime markers only after sound MIR liveness
   exists.

The existing M14 LTO ceiling probe and the existing Codex work queue remain independent. This note
does not reorder them except that the temporary-artifact race must be fixed before M15 parallel unit
compilation can be correct.

---

## 2. Boundary with already-planned work

The following are **ALREADY PLANNED** and are intentionally not presented as new findings:

- M14's runtime-bitcode / in-process-LTO ceiling probe, followed later by PGO and BOLT evaluation.
- M15 separate compilation, per-unit staleness/caching, parallel unit compilation, and ThinLTO once
  multiple Align units exist.
- Build-profile propagation into the `TargetMachine`, `optsize` / `minsize`, and a profile-aware
  runtime variant/cache key.
- Explicit benchmark export roots, the macOS binary-size script port, O(n²) sort replacement, the
  tiny-`par_map` pool-start fix, zero-size arena allocation, and attribute hardening.
- Measure-first JSON decode double-allocation and I/O zero-fill removal.
- Owned SoA columns, `soa_slice<T>`, packed-bool columns, hot/cold and useful-byte-ratio lints,
  non-temporal stores, cache-aware shaped operations, string blob/offset layouts, runtime SIMD,
  zero-copy I/O, and runtime static-library feature splitting.

Sources: the M14/M15 sections of `07-roadmap.md`, and the external binary-optimization / optimization
consultation adoption records in `open-questions.md`.

---

## 3. FIXED 2026-07-13: predictable temporary artifacts collided

### Audit-baseline behavior

`alignc build` and `alignc run` compile through a temporary object named only from the source
basename:

```text
<temp>/align-<stem>.o
```

`run` similarly uses `<temp>/align-<stem>` for the executable, while `size` uses
`<temp>/align-size-<stem>`. The relevant code is:

- [`build_per_unit_to` and `run`](../../crates/align_driver/src/main.rs) (the single per-unit build
  path since the M15 S2b flip — the old whole-program `build_to`/`main.rs#L307–346` helper is gone)
- [`size`](../../crates/align_driver/src/size.rs) (`run_size` → `build_per_unit_to`)

Two unrelated `/a/main.align` and `/b/main.align` therefore write the same object even when their
contents, target CPUs, profiles, or capability sets differ. One invocation can overwrite the object
between another invocation's codegen and link. `run` / `size` add a second collision on the
executable, and `size` may remove an executable another process is inspecting or about to execute.

The integration-test helper already includes the process id because it recognizes cross-process
temporary collisions, but the production driver does not apply that protection
([test helper](../../crates/align_driver/tests/common/mod.rs#L148-L161)). A process id alone would
still be insufficient for two concurrent builds inside one long-lived driver and would provide no
artifact identity.

### Reproduction

Two different programs were copied to separate directories under the same name `main.align` and
built concurrently for 40 pairs:

```text
build failures                                      0 / 40 pairs
the module-derived program linked the wrong object  6 / 40
the min-derived program linked the wrong object    34 / 40
pairs with at least one wrong executable            40 / 40
```

Concurrent `run` probes also produced wrong programs, signals, `ENOENT`, and "cannot execute binary
file" failures as the shared executable was replaced or removed. This is **CONFIRMED** and is not a
performance-only issue.

### Implemented first slice

Use the same artifact-identity mechanism for collision safety and caching:

```text
cache root / namespace / content key / artifact
                           ^
                           immutable after publication
```

For a missing key:

1. Create a private, unique staging directory under the cache root (`create_new`; never a predictable
   shared pathname).
2. Generate the artifact completely in staging.
3. Verify success and, where stored as CAS, verify the artifact digest.
4. Atomically rename/publish it at the content-key path. A per-key lock may suppress duplicate work;
   alternatively, racing producers may build independently and the losing publisher discards its
   byte-identical result.
5. Materialize the requested cwd output through its own temporary name + atomic rename. Never link or
   execute a partially written cache entry.
6. Remove staging data on failure; an interrupted build must not create a cache hit.

The first implementation uses atomically claimed private directories containing PID, time, and a
process-local nonce. Objects never leave private system-temp staging. Link output is created in a
private directory beside the requested executable and renamed atomically only after a complete
successful link, avoiding cross-filesystem publication. `run` and `size` each hold a separate
private directory through execution/reporting; Drop removes only the directory that invocation
claimed. This closes the race without pretending the later content-key CAS exists.

### Regression requirements

- [x] Two different same-basename programs build/run concurrently for many rounds; both always
  execute their own program (12 run pairs + 12 build pairs per gate).
- Same basename with different profile / target CPU never shares an object key.
- Many producers of one identical key all receive a complete byte-identical artifact.
- Kill the producer between codegen and publish; the next build reports a miss and rebuilds.
- [x] A `size` process cannot remove or inspect another process's executable (8 concurrent pairs).

The regression mutates object staging and run-executable staging independently back to shared
paths. The object mutation fails in round 0 with the wrong program; the run mutation fails with the
wrong program by round 6. Interrupted-publish fault injection and same-key CAS producer tests remain
for the content-key slice; private Drop cleanup and publish-after-link structure prevent failed
ordinary invocations from creating a partial final executable.

---

## 4. Reproducibility baseline: promising but unpinned

Normal location-free builds are already a good content-addressing substrate. Across three fresh
processes on the audit host, each of the following was byte-identical across all repetitions:

- `min.align`: raw LLVM IR, optimized LLVM IR, object, release executable, and tiny executable.
- `json_decode.align`: object.
- Executables built from different working directories.
- An object built through a differently named path/symlink to identical source.
- An object after a comment-only source change.

The audit also independently repeated `vec_sum.align` object and executable builds; each pair had
identical SHA-256 digests. No source path enters an ordinary build's MIR/codegen path. `explain-opt`
is intentionally different: its located MIR and debug metadata include file/line identity and must
live in another cache namespace.

This is empirical, not contractual. Existing profile tests prove that O0 and O3 objects differ, but
there is no test that identical inputs stay identical. Add a reproducibility suite before relying on
CAS:

- same process and fresh processes;
- relocated source trees and cwd;
- comment/format-only changes (canonical MIR/object identity, even if frontend diagnostics rerun);
- import graph ordering that is semantically equivalent;
- release / tiny and baseline / native namespaces;
- object and linked executable, on ELF and Mach-O;
- cold build output vs cache-hit output (bytes and execution result).

Do not promise cross-toolchain byte identity. A toolchain fingerprint deliberately creates a new
namespace.

---

## 5. Confirmed deterministic-diagnostic gap

Top-level constants are collected into a `HashMap`, then every independent constant is evaluated in
`decls.keys()` order ([constant evaluation](../../crates/align_sema/src/lib.rs#L1993-L2041)). Rust's
per-process randomized hash seed makes that order unstable.

One source containing four independent constant division-by-zero errors was checked in 24 fresh
processes. Its stderr produced **17 distinct SHA-256 digests**; observed line orders included
`2,4,3,1` and `3,1,2,4`.

This does not alter a valid machine artifact, but it breaks diagnostic/action caching, creates noisy
CI diffs, and makes the AI repair loop see a different problem order on identical input. It is
**CONFIRMED**.

Required correction:

- Evaluate independent roots in stable source-span order (dependency recursion remains memoized and
  naturally evaluates prerequisites first), or retain collection order explicitly.
- Render diagnostics in a stable final order as a defense-in-depth boundary.
- Add a subprocess test that repeats the same failing source and compares stderr bytes.

Do not cache failed frontend results until this is fixed and diagnostic cache identity includes the
compiler/frontend schema plus source-location identity.

---

## 6. Cache architecture

M15 currently says "per-unit staleness/caching" but does not define identity, invalidation, or
publication. The design review should settle those as first-class correctness rules, not driver
details.

### 6.1 Stage-separated action cache + CAS

Use action keys to map declared inputs to immutable result digests, and CAS to store the immutable
bytes:

| Stage | Action identity | Result |
|---|---|---|
| Frontend | source/import graph digests + registered static-input logical paths/content hashes + frontend schema/options | checked HIR/MIR + static-artifact digest + diagnostics |
| Codegen | canonical location-free MIR digest + exact codegen/toolchain identity | object or bitcode digest |
| Link | ordered input-object digests + runtime/link environment identity | executable digest |

This separation matters:

- A no-op build can hit before parsing.
- A comment/format-only edit may rerun the frontend, produce the same canonical MIR digest, and hit
  codegen.
- Reverting source can recover an older CAS object without rebuilding it.
- `check`, normal build, and located `explain-opt` do not accidentally share incompatible results.
- Object caching remains useful even where non-hermetic system linking makes executable caching
  unsafe.

Static-input registration follows resolved constructor identity, not lexical candidates. On a cold
source/import digest, import/name resolution produces the exact list before any static file is
read. A later no-op may reuse only a versioned `StaticInputManifest` bound to that exact
source/import-resolution digest; any source/import/schema mismatch resolves again. Missing optional
checked metadata is itself a keyed state. For every static descriptor and permitted driver, the
manifest/action key records its exact derived logical path as
`Missing | Present(content_hash, format_version)` and revalidates that path before a pre-frontend
hit. Creating, deleting, or changing SQLite/PostgreSQL metadata therefore cannot false-hit, while
directory scans remain forbidden. Directory mtimes, file mtimes, absolute checkout paths, database
connections, secrets, and environment values never enter the normal-build key.

Do not use the formatter's current "significant token texts" helper directly as a semantic cache
key: it deliberately drops statement terminators and relies on reparsing as a second safety check.
Canonical checked HIR/MIR is the safer codegen identity. If a token-level frontend key is added, it
must retain normalized statement boundaries and every semantic token value.

### 6.2 Object/codegen key

At minimum, hash a canonical encoding of:

```text
cache-format/schema version
compiler build or codegen-schema identity
canonical location-free MIR
explicit export/root set
target triple + object format
resolved CPU + full feature set
profile + pass pipeline + TargetMachine optimization level
relocation/code model and codegen-affecting flags
exact LLVM build/version identity
LTO/runtime-bitcode mode and merged bitcode digest (when applicable)
instrument-PGO mode + profile-content digest (when applicable)
```

"LLVM major" is not a sufficient cache boundary. Minor/patch changes can alter pass pipelines,
instruction selection, textual attributes, or object bytes. Prefer an exact LLVM version/build id,
and include a compiler build/schema id so a codegen change cannot reuse an old object.

The key must use the **resolved** CPU/features. `native` as a string is not identity: two machines
resolve it differently.

> **ThinLTO S2 supersession (2026-07-16):** an earlier plan reserved a single *cross-unit-opt input
> digest* in this codegen key (empty in the non-ThinLTO build, to be populated once ThinLTO landed).
> ThinLTO instead composes as **two separate phase keys with their own CAS action namespaces** — a
> `prelink` bitcode key (this list MINUS the pure backend/target knobs) and a `thinbackend` object key
> (own prelink-bc digest ⊕ inbound imports ⊕ outbound exports ⊕ import-source prelink digests ⊕
> backend/target bits). Separate keys/namespaces give structurally stronger toggle isolation than one
> shared key discriminated by an empty-vs-non-empty digest (a `--thin-lto` object can never even
> address a non-ThinLTO action), so the reserved digest field was removed outright at S2 (no dead
> field). See `docs/impl/07-roadmap.md` "ThinLTO S2 SHIPPED".

> **Instrument-PGO S2 supersession (2026-07-17):** the codegen key gains a `pgo_mode` component of type
> `PgoKey { Off | Instrument | Use(Hash128) }` (the cache-side key type; the path-carrying CLI enum
> `PgoMode` is a distinct thing — `PgoKey` records the profile's content DIGEST, not its path), where
> `Use` carries the content digest of the merged `.profdata` BYTES (path-independent; computed once per
> invocation after the profile is validated, and those exact bytes are snapshotted so libLLVM optimizes
> with the digested profile — see doc note on `PgoKey::Use`).
> Unlike ThinLTO (two disjoint phase *namespaces*), PGO follows the `rt_lto`/`rt_lto_digest`
> precedent: **a component of the SAME codegen key**, not a separate CAS namespace — an instrumented /
> profile-use object is the same artifact KIND as an ordinary object (`.o` for the identical unit),
> just optimized differently, so distinct-tag key components (`Off`/`Instrument`/`Use(digest)`) give
> exactly the isolation needed while letting a use build re-hit and a profdata revert re-address its
> original CAS blob. The miss reason is `FirstDiff::PgoProfile` (a mode switch OR a profdata-bytes
> edit). `CACHE_KEY_FORMAT_VERSION` bumped 2→3, `MANIFEST_FORMAT_VERSION` 2→3. A PGO build now runs
> the NORMAL cached + parallel per-unit path (the S1 total bypass is gone); the only PGO-specific bits
> are the per-unit pipeline swap (`emit_object_pgo`) and the instrumented link. On an all-HIT
> profile-use build no LLVM runs, so no staleness diagnostics are (re)emitted — correct, because the
> staleness was already reported when each object was first built and is intrinsic to the cached
> bytes. See `docs/impl/07-roadmap.md` "Instrument-PGO S2".
>
> **Publish semantics (SV, 2026-07-17):** a produced object is published to the CAS IMMEDIATELY on
> success, in the codegen worker — publish is INDEPENDENT of any PGO profile-match ratio. Because the
> key already carries the profile-content digest (`PgoKey::Use`), a published object is only ever served
> to a build with the identical profile+source, so correctness never depended on how well the profile
> matched; a 0%/partial-match profile-use build is a WARNING, not a rejected build, and there is nothing
> to withhold from the cache. (An SV attempt to defer publish behind a 0%-match gate was reverted: it had
> no reliable signal and regressed all modes — a build where one unit fails codegen must still leave its
> succeeded siblings published. Full record = roadmap "Instrument-PGO SV SHIPPED".)

### 6.3 Runtime and link key

The current runtime freshness check compares `libalign_runtime.a` mtime only with
`align_runtime/src/**/*.rs` ([implementation](../../crates/align_driver/src/lib.rs#L317-L396)). It
misses, among other inputs:

- `align_hash` changes (the runtime depends on it);
- `align_runtime/Cargo.toml` and `Cargo.lock`;
- rustc/toolchain and codegen flags;
- panic strategy, runtime profile, target, and native dependencies.

It can also false-miss on a content-preserving `touch` and false-hit when timestamps are restored.
Replace it with a runtime build manifest keyed by content/configuration. Independently, hash the
actual runtime archive bytes into every link action. If M14 merges runtime bitcode into the Align
module, its bitcode digest belongs in the object/codegen key instead.

A link key needs:

```text
ordered object/bitcode digests
runtime archive digest
object format + link flags + dead-strip policy
capability/user libraries in emitted order
profile strip decision
linker executable/version and target/sysroot identity
resolved search paths and other link-affecting environment
```

System `cc` + mutable system-library search paths are not hermetic today. Start the executable cache
as host-local. Object CAS is the portable/high-value layer; do not weaken its key in pursuit of a
cross-host link hit.

### 6.4 M15 interface vs implementation identity

Per-unit caching only has a high hit rate if a private implementation edit does not force every
consumer to rebuild. Each stable unit artifact should carry at least three independently hashed
parts:

1. **Public interface summary** — exported names/signatures, type layouts, generic body/instantiation
   information required by the chosen monomorphization model, and the conservative escape/region,
   effect/purity, and Move/Copy summaries required for sound cross-unit checking.
2. **Implementation body** — private + exported bodies needed to build this unit's object/bitcode.
3. **Link summary** — capability/native-library requirements and exported symbol/root information.

Consumers depend on the public-interface hash, not the implementation hash. Final link depends on
all implementation artifacts and the union of link summaries. Canonical encodings must not contain
process-local numeric ids or hash-map iteration order.

> **Plan 74 concrete inline bodies:** issue 1066 deliberately moves only an
> admitted small non-generic `pub fn` body from implementation-only identity
> into interface identity. The explicit `ConcreteInline` record introduced by
> format 15 and retained by current format 18 carries
> exact little-endian u32 policy version 3, the checked source and canonical
> C-extern closure. Its body-kind bytes, extern records and policy version enter
> `interface_hash`, so an
> admitted edit or an admission-boundary crossing invalidates consumers; an
> edit that remains nonadmitted retains the ordinary private-body behavior.
> Consumers recheck the producer facts and emit the definition as LLVM
> `available_externally`, adding `alwaysinline` only under release/fast; direct
> speed-profile calls must inline while dev/small/tiny retain their optimization
> contracts and the producer object remains the sole external symbol.
> Exact edit-and-revert restores the previous interface hash and dependent unit
> key. `docs/impl/74-interface-inline-body-plan.md` owns the full contract.

> **Shipped Request 9 extension:** `docs/impl/24-owned-json-plan.md`
> adds a sorted descriptor list for each accepted non-generic exported owned-JSON
> record after the interface struct table. Each target-local `OwnedJsonDescV1` is
> carried only inside `OwnedJsonInterfaceEnvelopeV1`, which binds the canonical
> LLVM target triple, object format, and every relevant ABI cell before offsets
> are trusted. This atomically bumps `align_interface::FORMAT_VERSION` from 6 to
> 7; version 6 rejects before the new list is parsed, and frontend K3 consumes 7.
> Concrete generic monomorphs and private/current-unit records instead
> bind the same envelope to structural MIR/implementation identity, so a private
> body edit still cannot change a consumer's interface hash.

> **Accepted Request 13 replacement (implementation pending):**
> `docs/impl/25-recursive-owned-json-plan.md` atomically advances format 7 to 8
> and replaces the flat descriptor list with root-name-associated
> `OwnedJsonGraphDescV2` records inside `OwnedJsonInterfaceEnvelopeV2`. Canonical
> root-first DFS ordinals replace process-local type ids; every reachable field,
> type node, layout, allocation, and Drop cell participates in structural bytes.
> Exported root association remains nominal within the unit. Concrete generic
> monomorphs and private roots continue to affect implementation identity only.
> Format 7 rejects before the V2 list is parsed; no V1/V2 compatibility path is
> retained after implementation.

Soundness is fail-closed: an absent/unknown summary forces a conservative assumption or rebuild. It
must never recover the whole-program optimizer's former optimistic fact by guessing across a unit
boundary.

### 6.5 Observability

A cache that cannot explain misses will decay. Record, in a human and eventually machine-readable
form:

- hit/miss per frontend, unit, codegen, runtime, and link stage;
- the first differing key component / miss reason;
- stage wall time, bytes read/written, and peak RSS;
- cache corruption and forced-rebuild events.

The exact CLI surface is an M15 decision. The data model is required from the first slice so tests
can assert invalidation rather than infer it from elapsed time.

### 6.6 SHIPPED 2026-08-12 — process-in-memory memoization

The on-disk cache above makes a *second process* cheap. It does nothing for a **second identical
compilation inside one process**, which is the dominant shape of the driver test corpus: one
`pkg_db_*` test binary compiles the same eight-module 138 KB `pkg.db` package, against a different
small `main`, a dozen or more times through `align_driver`'s library entry points. Measured on this
corpus, one such compilation costs ~1.5 s whole-program sema, ~1.5 s whole-program lowering, ~3.4 s
per-unit frontend, and ~9 s per-unit codegen. A four-core CI runner is saturated by exactly this
work.

`crates/align_driver/src/memo.rs` memoizes four stages in process memory, keyed only by content:

```text
program   whole-program sema (`check`)              ordered (unit path, is_entry, source) + the
                                                    seeded diagnostic sink
unit      one per-unit frontend result              own path/entry/source + each interface-only
                                                    dependency's RENDERED source + the four
                                                    external fact maps
lowering  HIR -> MIR (`lower_to_mir`, per-unit)     current: total `Debug` of the HIR + visibility
                                                    variant; at `core.test` activation: the
                                                    `align-production-codegen-v2` semantic HIR
                                                    projection + visibility variant
object    MIR -> object bytes                       `codegen_impl_hash` + target + profile +
                                                    exports + rt_lto
```

The `core.test` design changes that lowering row atomically with the test overlay; until that
implementation lands, the shipped total-`Debug` key remains active. The replacement is not filtered
rendered text. It is the exhaustive stored-order HIR encoder in
`core-design/test.md`: every non-`Span` field is encoded, and immediately after each expression the
encoder emits the exact `absent | arena | individual` fact MIR obtains from that function's
span-keyed `drop_individual_exprs` as u8 `00`, `01`, or `02` respectively. An orphan side-table key
rejects before lookup or publication; raw map iteration and span bytes never enter the key. Thus a
span-only shift can hit, while a changed
cleanup fact must miss. Every HIR field, variant, or semantic side table is a compile-time projection
update.

The same activation adds the ordered semantic static-descriptor projection to production
codegen/artifact identity: unit, item, descriptor id, visibility, consumer, driver, source tag plus
the semantic file-path literal or decoded inline SQL, params/row types, complete reachable contracts,
and static options. Constructor/options/source diagnostic spans are omitted. Source tags are u8 `00`
File and `01` Inline before their existing canonical payload encodings. Descriptor-owning units
retain the M13 no-memo rule for the lowering step, but descriptor semantics still enter the later
production artifact identity; a descriptor's diagnostic-location-only shift cannot change object
bytes. Program/unit frontend keys stay source-based and may miss after a test edit. No partial state
uses a span-free HIR key with raw span-bearing semantic side tables or descriptors.
Public interface identity keeps its existing public-surface encoder over the production prefix; it
excludes the overlay but does not acquire private-body or descriptor inputs from these projections.

Test-mode unit/object keys additionally include every local overlay suffix plus target, profile,
resolved runtime-LTO state, imported interfaces, and the runtime ABI fingerprint. The separate
harness key includes the ordered canonical-id-to-`align_test$<8hex>` map, the sole literal `main` and
encoded source-main policy, all four child-control runtime ABI rows, and launch/ack/completion/final-
commit protocol versions. Jobs, cache-statistics display, timeout, and output bounds do not enter
artifact identity because they terminate at build scheduling, diagnostics, and runner state. A
database descriptor never enters the overlay; tests consume its production descriptor identity and
ordinary offline metadata.

The combined-view validator rejects a catalog-reachable `ProcessCommand` before either unit or
harness key lookup, so the first capability has no command-supervisor, containment-witness, or
status-codec cache input. The existing test-mode version covers the static reachability policy;
unreachable production command code retains its ordinary production identity and may retain its
ordinary runtime selection in a frozen-prefix test object, but has no executable catalog-root edge.

The program key's "seeded diagnostic sink" component is not defensive padding. `align_sema` READS
the sink it is handed: `declaration_has_prior_error` suppresses static-descriptor discovery for a
function the loader already reported a lexer/parser error inside. The memoized step therefore hands
sema a sink seeded with the loader's diagnostics — exactly what it saw before this memo existed —
takes only the tail past the seed as its own output, and folds the seeded set into the key because
it is an input to the step. A memo that quietly gave sema an empty sink would change which
descriptors a malformed program discovers, with or without a hit.

Every key additionally folds the two process-global compiler toggles (`ALIGN_CONST_POOL` and
`ALIGN_BUFFER_DONATE`). They are read at each lowering,
not once per process, and the measurement suites flip them with `set_var` inside one test binary, so
they are genuine key material and not ambient configuration the memo may ignore.

The remaining components of the on-disk object key — compiler build id, LLVM version, resolved
target identity, object format, cache-format version — are constants of the running process image,
so they cannot differ between two calls in it. Only `target`, which the caller passes, is keyed.

**This is a pure optimization: a hit must be indistinguishable from a miss.** The memo therefore
never retains an artifact whose replay would have to reproduce a side effect. Two consequences are
load-bearing:

- **Diagnostics are replayed, not used to disqualify.** An early draft cached only
  diagnostic-silent units, which excluded exactly the expensive modules — `pkg.db` and friends emit
  sixteen `lossy conversion` warnings — and left the per-unit memo nearly useless. A per-unit
  diagnostic is stored WITHOUT its `FileId` (a walk-local index) and reattached to the replaying
  walk's real file or a registered dependency interface as specified in §6.7.
  A whole-program diagnostic keeps its id verbatim, because that memo is used only
  under the canonical `unit i owns FileId i` assignment that a fresh `SourceMap` produces, and the
  key pins the ordered unit list.
- **Anything that touches the project root stays uncached.** A unit owning L5c static descriptors
  resolves files under the project root and takes the metadata publication lock; those units are
  never retained. With an empty descriptor set every one of those steps is already a no-op, which is
  what makes the exclusion sufficient rather than merely conservative.

Lifetime is the process, so there is no invalidation model: nothing a key does not already cover can
change while the process runs.

**Retention is bounded in bytes, not in entries.** A one-shot `alignc` run uses no memo, and
an embedder — align-llm today, a language server later — keeps one process alive
across thousands of compilations, so the bound has to be denominated in memory. Objects are charged
their exact length; the three frontend maps are charged the length of a rendering the store site
already holds — the HIR's own `Debug` for `program`, the HIR rendering the key already built for
`lowering`, and the unit's key material (its full source plus every dependency interface) for
`unit`. At `core.test` activation, the lowering charge becomes the exact byte length of the canonical
semantic HIR key material the lookup already built; the program charge remains its retained HIR
`Debug` estimate because that source-keyed memo is unchanged. These are estimates within a constant
factor, not measurements, and deliberately so: what must hold is that retention is bounded and stops
at the bound. Insertion simply stops there — there
is no eviction, so a hit stays deterministic for the process's life and a refusal changes nothing
but the counters. The default is 768 MiB of charge; measured scale is one whole-program `pkg.db` HIR
rendering to 1.8 MB and one per-unit object set under a megabyte, so roughly two hundred distinct
whole-program compilations fit — past the largest owner suite (44 distinct programs) and far short
of a long-lived embedder's lifetime.

`align_driver::memo` exposes `enabled`/`set_enabled`, `budget`/`set_budget`, `stats`, and `clear`.
The memo is ON by default for the library; `set_enabled(false)` lets the owner tests compare a replay
against the uncached pipeline, and `set_budget` lets them drive the refusal path. Each stage's counters
are a `hits` / `misses` pair where a MISS is a LOOKUP that found nothing; a stage the memo declines
outright (off, located, non-canonical file ids) performs no lookup and is counted in neither.

`alignc` turns the memo off unless it watches ([plan 457](457-no-memo-in-one-build.md)). No verb
hits it otherwise, except in the retry after a damaged cache entry, which now compiles all units again.
The keys and the retained copies took 2.2 % of the instructions of a build of align-llm from nothing and
38 % of its peak memory. `alignc db` keeps the default. The REPL and
`--watch` compile again in one process and keep the memo. The on/off owner comparison holds both forms
to the same output.

Only the object bytes are handed out behind an `Arc`. A checked HIR carries `Cell<FnEffect>` and is
neither `Sync` nor safely shared, and a deep clone is what makes a hit indistinguishable from a miss:
the caller owns its program outright and cannot reach the retained snapshot. Objects are plain bytes
and are copied by the parallel per-unit codegen workers, so sharing them keeps a multi-megabyte copy
out of the store mutex.

Object retention reads the bytes back from the file codegen just wrote rather than having codegen
hand them over in memory. `TargetMachine::write_to_file` is the one emission seam every byte-identity
gate is baselined on, and switching it to an in-memory buffer would save a single page-cache read
(~0.6 MB, well under a millisecond) after a stage that just spent seconds in LLVM — not a trade worth
moving that seam for. The read is only sound while no other thread writes the same path, so the
invariant is enforced rather than assumed: `emit_object_file` registers the output path for the
duration of the emission, and if a second emission to the same path overlaps, BOTH skip retention.
The build itself is untouched, so the guard can never turn a working caller into a failing one.

#### Closure matrix

Owners are in `crates/align_driver/tests/inprocess_memo.rs` unless stated otherwise.

| # | Cell | Rule | Owner |
|---|---|---|---|
| M1 | key completeness — sources | identical ordered sources hit; any source edit misses | `identical_sources_replay_every_unit_and_object`, `whole_program_check_and_lowering_replay`, `private_body_edit_misses_only_its_own_unit` |
| M2 | key completeness — paths | the key is content-only, so a different project directory still hits | every test builds each project in a fresh temp directory |
| M3 | key completeness — interfaces | a dependency's PUBLIC surface change misses its reverse dependents; a private body change does not | `public_surface_edit_misses_its_reverse_dependents`, `private_body_edit_misses_only_its_own_unit` |
| M4 | diagnostics | replayed verbatim — severity, message, offsets, order — and rendered against the replaying project's file | `warning_bearing_unit_replays_its_warnings` |
| M5 | key completeness — compiler toggles | flipping a toggle misses every unit; restoring it re-addresses the originals | `compiler_env_toggle_is_key_material` |
| M6 | memo on == memo off | a replayed build equals the uncached build in unit order, MIR fingerprint, interface/impl hash, object BYTES, and diagnostics | `identical_sources_replay_every_unit_and_object`, `whole_program_check_and_lowering_replay`, `disabled_memo_is_a_complete_bypass` |
| M7 | concurrency | the maps are shared by the parallel per-unit codegen workers; concurrent builds agree with the serial result | `concurrent_builds_agree_with_the_serial_result` |
| M8 | disable | a disabled memo performs no lookup, retention, or accounting | `disabled_memo_is_a_complete_bypass` |
| M9 | accounting | hit/miss counters and retained bytes are exact | hit/miss deltas asserted in every test above |
| M10 | invalidation | none needed: process lifetime, content keys | stated here; no owner (nothing to invalidate) |
| M10b | file-id assignment | the program memo replays `FileId`-bearing HIR and diagnostics, so it declines any walk whose `SourceMap` is not the canonical `unit i owns file i` — and still compiles correctly | `non_canonical_source_map_declines_the_program_memo` |
| M11 | generics / monomorphization | a consumer's in-unit monomorphs are part of ITS MIR and its key includes the dependency's rendered interface (which carries generic template bodies), so a template edit misses the consumer | `public_surface_edit_misses_its_reverse_dependents`; whole-corpus `generics*` suites |
| M12 | whole-program vs per-unit | separate key namespaces (`program` / `unit`) and a `variant` component on the lowering key, so the two visibility models can never serve each other | `lowering_key`'s variant tag; `per_unit_*` suites |
| M13 | static descriptors | a descriptor-owning unit is never retained; whole-program descriptor installation runs on the caller's own MIR copy after the lowering memo | `descriptor_owning_unit_is_never_retained` (real `pkg.db` package); `pkg_db_q1`/`q3`/`q6` |
| M14 | located lowering | `explain-opt`'s located MIR depends on the `SourceMap`, which the key does not cover, so both located entry points opt out | `located_walk_neither_serves_nor_retains` |
| M15 | error paths | a program or unit that fails to check is never retained | `failing_program_and_unit_are_never_retained` |
| M16 | interaction with the on-disk cache | the memo sits INSIDE `emit_object_file`, i.e. inside the disk cache's miss producer, so a disk hit still skips codegen entirely and a disk miss is served identical bytes | `cache_codegen.rs`, `cache_parallel.rs` |
| M17 | retention and memory | retention is charged in bytes, the bound is reachable, and reaching it refuses further retention without changing any output | `a_spent_budget_refuses_retention_without_changing_output` |
| M18 | sema's diagnostic sink | sema reads the sink it is handed, so the memoized step seeds it with the loader's diagnostics and folds them into the key; a parse error inside a descriptor-owning function suppresses discovery identically with the memo on and off | `parse_error_inside_a_descriptor_function_suppresses_discovery_on_both_paths` |
| M19 | object read-back | retention reads back the file codegen wrote, so an overlapping emission to the same path makes BOTH emissions skip retention | `EmitGuard`; `cache_parallel.rs` (distinct per-unit paths) |
| M20 | `core.test` span-free lowering identity (DESIGNED) | an earlier variable-width test edit may shift production spans yet hits the same production lowering/object identity; independently changing any `absent | arena | individual` expression fact misses, and an orphan ownership key rejects before lookup/publication | `test_only_width_shift_preserves_production_identity`, `ownership_fact_changes_lowering_key`, `orphan_ownership_fact_rejects` (land atomically with `core.test`) |
| M21 | `core.test` semantic descriptor identity (DESIGNED) | every semantic descriptor-field mutation misses; changing only constructor/options/source diagnostic spans preserves the descriptor projection and production artifact identity | `descriptor_semantics_change_identity`, `descriptor_spans_do_not_change_identity` (land atomically with `core.test`) |
| M22 | `core.test` artifact-mode identity (DESIGNED) | target/profile/resolved runtime LTO and every entry/root/runtime/protocol field miss the proper unit or harness key; jobs/cache-stats/timeout/output/suite-cwd twins preserve artifact keys and bytes; database consumers reject from the overlay | `test_artifact_option_consumer_matrix`, `test_harness_symbol_and_runtime_abi_key`, `test_overlay_rejects_database_descriptor` (land atomically with `core.test`) |

Measured effect on the `pkg.db` owner suites (this machine, 4 test threads, debug compiler;
wall / CPU seconds, before → after):

```text
pkg_db_q1     26.4 / 86.2   ->  13.2 / 42.1
pkg_db_q2     55.3 / 132.6  ->  40.0 / 99.9
pkg_db_q3     28.5 / 94.4   ->  15.8 / 48.0
pkg_db_q4b   112.7 / 380.2  ->  35.9 / 110.8
```

CPU falls 2.3x across those four suites. The gain is largest where a suite recompiles one layout
many times (`q4b`'s parity corpus, 3.4x) and smallest where every test has a genuinely distinct
`main` compiled once (`q2`, 1.3x) — there the shared `pkg.db` portion is still recompiled, because
the whole-program front end has no unit-level reuse. Closing that remaining gap is the on-disk
package cache, not this slice. A saturated four-core CI runner is CPU-bound on exactly this work, so
the wall-clock effect there should track the CPU column rather than the (partly parallel) local wall
column.

### 6.7 SHIPPED 2026-08-12 (#761) — persistent per-unit frontend cache

§6.6's memo makes a second identical compilation cheap inside ONE process; §6.2's object cache makes
a second *codegen* cheap across processes. Neither makes a second **frontend** cheap across
processes, and that is the last stage every new process recomputes — the codegen key's `impl_hash`
is produced BY the frontend, so the object cache cannot be consulted until sema and lowering have
already run. This closes item 1 of the dedicated build-performance track,
`docs/impl/21-build-perf-plan.md`.

`crates/align_driver/src/unit_cache.rs` persists, per unit, exactly what a later build needs in
order not to check that unit again:

```text
summary_bytes   align_interface::serialize(&InterfaceSummary) — carries interface_hash AND
                impl_hash, so the codegen key can be built WITHOUT the MIR
diagnostics     ordered warnings with stable source origins and offsets, replayed on a hit
link_libs       the unit MIR's link_libs
```

**The MIR is deliberately absent.** Persisting it would need a canonical codec for
`align_mir::Program` — a large surface with its own soundness matrix — and buys nothing when the
object it produces is already content-addressed. A unit served from here is *reused*; if codegen
later needs its MIR, that ONE unit is rehydrated and the result verified against the entry.

`link_libs` is stored rather than re-derived because it is **not** a function of
`summary.capabilities`: `align_mir::lower_program` builds it as the user-declared
`extern "C" link("name")` libraries (validated in sema) followed by the capability-derived ones, so
a unit that declares an FFI library and uses no gated builtin has a non-empty `link_libs` and an
empty `capabilities`. Manifest version 3 encodes the ordered link list with a little-endian u32 count. Each entry has a one-byte tag. Tag 0 carries the usual length-prefixed UTF-8 system name and tag 1 carries the compiler-selected BLAKE3 provider with no payload. The two origins stay distinct on a hit. Unknown or incomplete entries fail decoding.

#### The key

Frontend-only, so one entry serves every profile, cpu, reloc/code model, LLVM version, `--rt-lto`
setting, and PGO mode — `lower_to_mir_per_unit` reads none of them. This is the same reasoning that
produced `PrelinkKey` as "the codegen key MINUS the pure backend knobs".

```text
K1  key-format version                     UNIT_KEY_FORMAT_VERSION
K2  compiler fingerprint                   cache::compiler_build_id(); an enabled CacheContext
                                           guarantees it is a REAL identity, never a guessed one
K3  frontend schema                        align_interface::FORMAT_VERSION
K4  the two ALIGN_* toggles                fixed order, Absent | Present(value)
K5  target triple + object format          defensive for the shipped target-independent MIR;
                                           an active safety partition for Request 9 target-bound
                                           interface descriptors once that plan ships
K6  unit module path + entry flag
K7  digest of the unit's exact source bytes
K8  the TRANSITIVE import closure, DFS order: every member of which the unit reads
      something or which it names, and then every member without a summary
      Present{interface_hash, closure_digest}
      Missing                              checked against an ABSENT dependency — a distinct input
```

`interface_hash` — of the items of the interface which the unit reads, since
[plan 467](467-interfaces-as-far-as-named.md). Neither a private body nor an item which the unit does not read makes it
miss. It covers everything a consumer reads: `summary_to_source` renders these items, and the four external fact maps are
all derived from them. `closure_digest` covers the names of the modules which that part imports, which is the
rendering's only other input — so the pair is equivalent to keying the rendered interface source without having to
render anything on a hit.

The key is **structural over the complete reachable definition graph**: by the M15 S1b
self-containment invariant a `pub` item may not name a non-`pub` type, so every type reachable from
an interface is carried with its full definition. Deliberately excluded: the cwd, the project root,
every absolute path, file mtimes, and the cache root itself.

**No `Debug` rendering appears in any key or any stored byte.** Before `core.test`, the in-process
memo can key on total `Debug` because the rendering is a constant of the process image; its planned
activation switches that memo to the versioned semantic projection in §6.6. On disk, `Debug` is not
a stable format. Every component here is a scalar, a UTF-8 string, or a digest over an existing
versioned canonical codec.

#### Format

One file = one manifest, at `actions/unit/<full-digest>` with a byte-identical slot pointer at
`index/unit/<slot-digest>`, in the existing cache root under the existing `ALIGNC_CACHE` switch. No
new environment variable, no second identity gate, no schema bump — the two subtrees are disjoint
and every key carries K2.

[Plan 290](290-interface-diagnostics.md) version 3 encodes diagnostic origins.
Version 4 has one toggle less ([plan 478](478-elements-sorted-by-keys.md)), version 5 another ([plan 488](488-search-without-preparation.md)).
After the summary bytes a u32 count precedes the ordered warnings. Each
contains a u8 severity, length-prefixed UTF-8 message, u8 origin tag and
its payload, then u32 lo and hi byte offsets. Tag 0 names the real unit
with no payload. Tag 1 stores the u32 ordinal among **present** dependencies
in key order, starting at zero, followed by Hash128 of the exact rendered
UTF-8 source. Use the existing little-endian scalar codec. Unknown tags
reject and earlier versions miss. The entire vector is in the value digest.

Decoding order is fixed, first failure wins, and the **key comparison precedes every semantic
check** (as `cache::try_hit` already does), because a manifest that does not belong to this key is
not evidence of damage and must not unlink anything:

```text
1  wire version                        UnknownVersion      -> clean miss
2  phase tag (3, disjoint from ThinLTO's 1/2)              -> clean miss
3  key region, field by field
4  decoded key == the freshly computed key                 -> clean miss if not
5  value region, field by field
6  value_digest over the exact value byte range            -> CorruptEntry
7  no trailing bytes
8  summary_bytes decode via align_interface::deserialize   -> CorruptEntry
9  warnings only, valid origins, exact interface digests,
   lo <= hi within that source at UTF-8 boundaries          -> CorruptEntry
```

**Why `value_digest` is required.** The key covers none of the summary, diagnostics, or link
libraries. Without it, a bit flip that changed the encoded `impl_hash` to a value this same unit
genuinely had in an EARLIER revision would build a codegen key whose action manifest still exists
and still verifies — serving a stale object for a unit whose interface summary is the new one.
Vanishingly unlikely, but a miscompile, and exactly the class the CAS blob digest already guards for
objects. The threat model is the shipped one: a local, non-adversarial store, defending bit rot,
torn writes, truncation, and accidental collision — not an attacker with write access.

On the all-hit path, which never rehydrates, the guarantee is therefore: step 4 authenticates the
key region, `value_digest` authenticates the value region, and the existing CAS blob digest
authenticates the object. Together they prove nothing changed since publication; that the producer
computed the summary correctly comes from it being the same compiler (K2) on the same inputs — the
same assumption the shipped codegen cache makes.

#### Integration

`PerUnitArtifact`, `PerUnitWalk`, `build_per_unit`, `check_per_unit`, `codegen_units_parallel`, and
`build_thin_lto` are unchanged, down to their field shapes. Reuse lives in an additive
`PackageBuild` / `BuiltUnit` pair that only `build`/`run`/`size` construct, through
`build_package(.., cache, UnitReuse)` and `codegen_package_parallel`. `UnitReuse::Forbidden`
reproduces the pre-cache walk exactly — no lookup, no publish, no key built.

Both codegen entry points delegate to one private two-phase implementation; the package one adds a
single step between the phases, materializing only those units that are both reused and a codegen
MISS. Serially, on the calling thread: on the common all-hit build there is nothing to materialize
at all.

The disk lookup precedes the memo on every fresh walk. Only validation of
a referenced diagnostic origin needs a rendering on the hit path. It uses
the part which the unit reads and no parser. A later actual check of the unit
renders and parses its parts. A memo hit still PUBLISHES when the disk stage
missed — the memo answers "this process already computed this unit", which says nothing about
whether the persistent store has it (the earlier computation may have been a reuse-forbidden walk,
or against a different root).

#### Rehydration, and why it is verified

```text
1  re-run the compute path for that ONE unit against the SAME dependency summaries the walk used,
   into a THROWAWAY diagnostic sink — its diagnostics were emitted when the unit was resolved, and
   appending them again would make a hit observable
2  verify, in order: no errors; codegen_impl_hash == the entry's impl_hash; the re-encoded summary
   == the stored bytes; link_libs == the stored ones; the recomputed replayable diagnostics == the
   replayed ones (a `None` from the filter is a MISMATCH, never "no diagnostics"); and no static
   descriptors appeared
3  on any failure: unlink the entry, note it, and rebuild the whole package ONCE with reuse
   forbidden — dependents were checked against a summary just shown untrustworthy, and a forbidden
   build never rehydrates, so the retry cannot loop
```

The rehydration path mirrors the walk's compute path rather than sharing its body, because the
walk's version is entangled with descriptor resolution, the publication lock, and the caller's
`SourceMap`. The risk that the two drift is carried by step 2, not by inspection: any drift fails
the build closed instead of miscompiling.

#### The `FileId` axis

The caller may already have files. Never match on filename spelling.

```text
F-1  load_units registers all real units in the caller's SourceMap. Preserve
     each AST's exact id. For a fresh map the N real files occupy 0..N.
F-2  Rendered interfaces acquire distinct ids after the real units.
     Validate the complete candidate before registration or emission.
     A rejected candidate can leave only independently rendered text.
F-3  Only the current real unit and genuine rendered files in the ordered
     present dependency list can supply origins. The disk, memo and
     rehydration paths use that same order. Replay binds to current ids.
F-4  Rehydration reuses all registered ids. Allocate any new private ids
     starting after the entire caller map, including earlier renderings.
     Compare normalized origins instead of these walk-local numbers.
```

Non-located lowering needs no source map. The next id is enough for a
newly parsed interface and requires no second copy of the caller's files.
Located walks continue to bypass reuse.

#### Exclusions

| Exclusion | Why | Lifted in |
|---|---|---|
| a unit owning static descriptors | its result depends on files under the project root and on the metadata publication lock; a replay re-establishes neither | a later slice |
| a `located` walk | located MIR depends on the walk's `SourceMap`, which the key does not cover, and it is the precondition above | never |
| a unit with errors | a summary of an ill-typed unit is meaningless; dependents must see it absent | never |
| non-replayable diagnostics | missing or invalid spans and files outside F-3 have no verified origin | never |
| a closure member that failed to render | the unit was checked without it, and a later hit would skip the error the cold path reports | never |
| `--thin-lto` | its prelink phase needs every unit's MIR, so reuse would rehydrate all of them | a later slice |
| an unidentifiable compiler | the whole cache is already off (`compiler_build_id_available`) | never |
| the whole-program path (`check` / `lower_to_mir` / `emit_object_file`) | not a unit boundary | a later slice |

`--export` is NOT an exclusion: export roots reach only `emit-llvm` and `emit-obj`, which run on the
unchanged `build_per_unit` path.

#### Observability

`CacheStage::UnitFrontend` (label `frontend`) and two `FirstDiff` variants, `UnitSource` and
`EnvToggle`. Both enums are now `#[non_exhaustive]`. `BuiltUnit` is the public record — `unit`, `is_entry`, `summary`, `dep_interface_hashes`,
`link_libs`, `static_inputs`, and `frontend` (seven public fields), plus `is_reused()` and `mir()`
over a private body. `static_inputs` is a field holding the reconstructed manifest, not a method.
`frontend` carries the stage outcome, or
`None` when the stage was declined outright (cache disabled, reuse forbidden, located,
descriptor-owning) — a declined stage performs no lookup and is counted in neither hits nor misses,
matching the memo's rule. `--cache-stats` prints the frontend block before the byte-unchanged
codegen block:

```text
alignc: cache: <unit> frontend hit
alignc: cache: <unit> frontend miss (<reason>)
alignc: cache: <n> frontend: <h> hit, <m> miss
alignc: cache: <unit> hit                       <- existing codegen lines, unchanged
alignc: cache: <n> unit(s): <h> hit, <m> miss   <- unchanged
```

#### Measured effect

The baseline this competes with is the **codegen-warm** build, not a cold one: the object cache is
already default-on and already cross-process, so a cold-vs-warm comparison would double-count a
saving that already shipped.

Measured on this machine (arm64 macOS, release compiler), `alignc build` of the `pkg.db` package
reached from a trivial `main` — five units — median of 9 runs per state, each state re-established
before every run:

```text
cold           444 ms  (min 419, max 452)   frontend + codegen + link
codegen-warm   355 ms  (min 352, max 372)   frontend + link      <- the real baseline
all-hit        247 ms  (min 246, max 249)   link only
```

**The increment is 108 ms — 30% of the codegen-warm baseline, 44% of a cold build.** The remaining
247 ms is parse plus link, neither of which this cache touches (a package manifest that skips
re-parsing on an all-hit build is a possible later slice; linking is not cacheable host-locally).
The absolute numbers are far below §6.6's, which were taken with a *debug* compiler on the
eight-module test layout; the ratio is the transferable part.

A one-unit private edit misses exactly one frontend entry and rebuilds exactly one object. A profile
switch hits every frontend entry and misses every object, so every unit is rehydrated: the build
pays the frontend it would have paid anyway, plus one manifest read and one `codegen_impl_hash` per
unit.

#### Closure matrix

Owners are in `crates/align_driver/tests/unit_cache.rs` (behavioral cells),
`crates/align_driver/src/unit_cache.rs` (codec/key cells), and `crates/align_driver/src/lib.rs`
(`walk_tests`, the walk-structural cells), unless stated. ⊂ = closed by an existing regression that
would fail for the changed defect.

| # | Cell | Rule | Owner |
|---|---|---|---|
| P1 | key — source | a private body edit misses only its own unit | `a_private_body_edit_misses_only_its_own_unit` |
| P2 | key — path independence | the same sources in another directory hit | `the_same_package_in_a_different_directory_hits` |
| P3 | key — interfaces | a change of what a unit reads of an interface makes it miss, attributed to the dependency; another change does not | `a_public_surface_edit_misses_the_reverse_dependent`, `a_unit_reads_what_it_names_and_nothing_else` |
| P4 | key — closure names | another set of modules which the read part of a dependency can import misses its dependents even when the loaded set, every dependency list, and every interface hash are unchanged | `a_closure_member_moving_within_the_loaded_set_misses_its_dependents` (dropping `closure_digest` from the key makes it fail), `a_dependency_closure_change_misses_its_dependents` |
| P4b | deps membership | `Missing` is keyed distinctly from `Present` | `a_missing_dependency_is_keyed_distinctly_from_a_present_one` |
| P5 | key — toggles | a measurement toggle turns the whole cache off | `a_measurement_toggle_disables_the_cache` (subprocess), `absent_and_empty_toggles_are_distinct_keys` |
| P6 | key — compiler | a foreign fingerprint is unaddressable | `a_foreign_compiler_fingerprint_never_hits` |
| P7 | key — schema/target | each component isolates | `first_diff_priority`, `slot_digest_ignores_diffable_components_and_tracks_the_core` |
| P8 | cross-process reuse | a second PROCESS serves both units from disk | `a_second_process_reuses_the_first_process_frontend` |
| P9 | hit == miss | unit order, canonical summary bytes (hence both hashes), and link libraries match a reuse-forbidden build — and the LINKED EXECUTABLE is byte-identical, with identical output | `a_reused_build_equals_a_cold_build`, `a_cold_build_and_an_all_hit_build_produce_the_same_executable` |
| P10 | diagnostics | warnings replay verbatim, including rendered file and line | `warnings_replay_verbatim_and_exactly_once`, `rendered_interface_warnings_survive_every_cache_path` |
| P10b | exactly once | a hit followed by a rehydration emits them once | same |
| P11 | span range | invalid source or span yields `CorruptEntry` | `an_out_of_range_diagnostic_span_is_rejected`, `invalid_interface_locations_never_replay_a_prefix` |
| P12 | error paths | a failing unit is never published | `a_unit_that_fails_to_check_is_never_published` |
| P13 | descriptor exclusion | a descriptor-owning unit is never published and never served, while its descriptor-free dependencies still are | `a_descriptor_owning_unit_is_never_cached` (the shipped `pkg.db` modules read read-only at run time, plus one real `pkg.db.query` descriptor); removing the guard makes it fail |
| P14 | located exclusion | `build_per_unit_located` neither serves nor publishes | `a_located_walk_never_serves_or_publishes` |
| P15 | rehydration identity | rehydrated MIR is identical to the cold lowering | `a_rehydrated_unit_matches_the_cold_lowering` |
| P15b | rehydration verification | a tampered summary, link-lib set, or diagnostic set is rejected and unlinked | `rehydration_rejects_a_tampered_summary`, `_link_libs`, `_diagnostics` |
| P15c | bounded retry | a rejection unlinks, the CLI announces exactly one retry naming the unit and the disagreeing component, the build succeeds, and each stats block is printed once | `a_stale_entry_makes_the_cli_retry_once_and_succeed` (the real `build_package_to` path) |
| P16 | MIR-consuming verbs | `emit-mir`/`emit-llvm`/`emit-obj`/`explain-opt`/`check-per-unit`/`--export`/`--thin-lto` unchanged | ⊂ `per_unit*.rs`, `explain_opt.rs`, `export_roots.rs`, `thin_lto*.rs`, `emit_llvm_stage.rs` |
| P17 | link summary | the capability union survives reuse | `ffi_declared_link_libraries_survive_reuse`; ⊂ `capability_linking.rs` |
| P18 | static inputs | the reconstructed manifest is byte-identical to the computed one | `the_reconstructed_static_input_manifest_matches_the_cold_one` |
| P19 | format — golden | a hand-transcribed hex constant, both directions: semantic→byte against the format table (the digest trailer checked as `Hash128` OF the value region, not as a magic constant) and byte→semantic field by field | `golden_vector_semantic_to_byte`, `golden_vector_byte_to_semantic`; `manifest_round_trips` and `a_synthetic_key_round_trips_through_the_store` as auxiliaries |
| P20 | format — malformed | truncation at EVERY boundary, each bad tag/version, a trailing byte, a fixed-arity toggle violation | `decode_is_fail_closed`, `the_toggle_sequence_is_fixed_arity_and_fixed_order` |
| P21 | concurrency | four racing producers leave one entry per unit, byte-identical to re-encoding its own contents, and a fifth process hits | `concurrent_producers_publish_identical_manifests` |
| P22 | partial write | a killed producer leaves no visible entry | ⊂ `artifact_staging.rs` (shared staged-write + rename) |
| P23 | corruption | a value-region flip is caught and self-heals | `a_value_region_flip_is_caught_by_the_value_digest`, `a_corrupted_entry_self_heals` |
| P24 | collision defense | a manifest for another key is a clean MISS, never damage | `a_foreign_key_is_a_clean_miss_not_damage` |
| P25 | observability | the outcome is recorded per unit; the frontend block precedes the unchanged codegen block | `the_frontend_outcome_is_recorded_per_unit`, `a_second_process_reuses_the_first_process_frontend` |
| P26 | disabled | a disabled cache creates no root | `a_disabled_cache_is_a_complete_bypass`, `reuse_forbidden_neither_serves_nor_publishes` |
| P27 | fingerprint fail-closed | an unidentifiable compiler disables the cache | ⊂ `cache::tests::an_unidentifiable_compiler_disables_the_cache` |
| P28 | memo interaction | the disk stage is consulted even when the memo holds the unit | `the_disk_cache_and_the_memo_compose` |
| P28b | memo promotion | a verified rehydration is stored in the memo, so a second rehydration of the same unit is served from it rather than re-checked (exact `memo::stats()` deltas; the file is serialized so the counters are exact) | `a_verified_rehydration_is_promoted_into_the_memo` (removing the `memo::unit_store` makes it fail) |
| P29 | render purity | `summary_to_source` depends only on the summary and its closure | `summary_to_source_depends_only_on_the_summary_and_its_closure` |
| P30 | whole-program unchanged | `check`/`lower_to_mir`/`emit_object_file` untouched | ⊂ the whole driver suite, which uses exactly those |
| P31 | no shape change | every pre-existing caller compiles unedited | ⊂ the suite building with zero edits to the 17 `PerUnitArtifact.mir` sites in db-owned files |
| P32 | complexity | each module's closure is computed once, never once per importer | `walk_tests::closure_of_computes_each_module_at_most_once` |
| P33 | fid-space identity | F-1..F-4, including the negative that a fresh map would collide with unit 0 | `walk_tests::load_units_owns_the_low_file_id_space` |
| P34 | link libs not derivable | an FFI `link("m")` with empty `capabilities` survives reuse | `ffi_declared_link_libraries_survive_reuse` |

### 6.8 SHIPPED 2026-08-27 (#893) — immutable release fallback

Build-performance item 4 is specified by the public-contract ledger in
`docs/impl/21-build-perf-plan.md`. It does not change either v1 codec or key.
For unset/`on` `ALIGNC_CACHE`, the existing writable XDG root remains primary
and an exact release may additionally read
`<real-alignc-dir>/share/align/cache/<CACHE_SCHEMA_VERSION>` as an immutable
fallback. `off`/empty disables both; an explicit path and `CacheContext::at`
remain isolated to their one writable root. Lookup is primary, then packaged,
then producer; publication and `cache clear` stay primary-only.

The fallback is warmed by the final native release binary from byte-identical
first-party `pkg` sources. `core`/`std` are compiler builtins rather than file
units and therefore have no entry to distribute. Ordinary non-ThinLTO builds
may reuse packaged frontend entries across backend options; ThinLTO keeps its
existing all-MIR walk and consults no packaged entry.

Before distribution, the codegen-family keys move from v3 to v4 and add the
validated build identity of the dynamically loaded LLVM library beside its
reported version: ELF GNU build-id bytes or the Mach-O `LC_UUID`, hashed with a
format tag. A same-version different build therefore misses. Failure to locate,
parse, or identify the loaded library disables codegen cache reads and writes
while leaving frontend reuse and uncached production available. PR #893 ships
this fallback, the v4 codegen identity, rejection-marker authorization, bounded
immutable reads, and native release-layout verification; the complete closure
matrix remains in `docs/impl/21-build-perf-plan.md` item 4.

### 6.9 IMPLEMENTED 2026-08-29 — function partitions under `--thin-lto`

Build-performance item 6 refines only the existing explicit `--thin-lto`
path. Its public-contract ledger and implementation closure matrix are
authoritative in `docs/impl/21-build-perf-plan.md`; the hard cutover is complete.
One source unit becomes one borrowed support partition when it owns resource
Drop thunks plus one borrowed partition per MIR function. The ordinary object
cache, persistent frontend cache, PGO path, diagnostic lenses, and flag-off
artifacts remain unit-granular and unchanged.

True `main`/export/`pub` roots retain their canonical symbols. Every other
stored function uses an injective unit-qualified hidden external symbol for
partition composition. Equal consumer-side generic monomorphs in different
units therefore remain distinct copies, preserving the shipped internal-linkage
model without adopting the deferred `linkonce_odr` design. Only one source
unit with one function and no support partition takes the byte-identical
`WholeUnit` shortcut; a multi-unit/type-only graph remains partitioned.

The two existing ThinLTO cache phases remain the mechanism. `PrelinkKey` and
`BackendKey` gain a nominal `PartitionKey` (`WholeUnit`, `Support`, or
`Function(ProgramCall)`), and their full/slot digests distinguish partitions.
The structural prelink input is the same typed view consumed by emission. A
sealed shared view borrows the complete canonical type/resource tables,
extern/import declarations, and callback-effect facts and fingerprints that
record once per source unit. Each function hash combines that shared
fingerprint with its selected body, local peer ABI/symbol declarations, and
partition role, excluding unrelated local bodies without repeatedly formatting
the same large type graph. Private shared-view fields and its sole
`from_program` constructor prevent a digest/table mismatch. A support view is
the exact deduplicated Drop-thunk sequence, including each thunk's
ABI/ownership and every owned local hook's canonical ABI and raw symbol. Thus
neither emitter can rediscover a table or cleanup target outside the
fingerprinted view. Thin-link still reruns globally on every build. Its fresh
import/export frontier identifies every edge by source unit plus source
`PartitionKey`; each imported digest carries that same pair. This prevents two
function partitions in one source unit from collapsing into one backend-key
source. The partition-qualified frontier plus digests determine which unchanged
backends must miss after a callee edit.

Implementation bumps codegen key and manifest formats from v4 to v5 and pins
the new tag/field order with semantic-to-byte and byte-to-semantic golden
vectors. CAS schema 1 and content blobs do not change. A body-only edit can
therefore miss one function prelink while exact repeat/revert reuses the same
immutable blobs; a peer ABI or shared table change invalidates every partition
whose exact module input changed. The validation matrix below applies at the
partition boundary in addition to the existing unit-boundary owners.
Public build observability likewise binds each `ThinPartitionSource` directly
to one typed digest/prelink/backend observation instead of relying on parallel
vectors whose `CacheOutcome.unit` values cannot distinguish sibling partitions.

---

## 7. Cache validation matrix

The cache implementation is incomplete until this matrix is automated:

| Change/event | Expected result |
|---|---|
| no-op rebuild | frontend/unit/object/link hit |
| comment/format-only edit | diagnostics/frontend work as needed; canonical codegen hit |
| private function body edit | edited unit object miss; dependent-unit codegen hit; relink |
| public signature/layout/summary edit | reverse dependents miss |
| unused, unimported file edit | all existing build actions hit |
| profile/target/CPU/LLVM/compiler change | only the correct namespace misses |
| runtime source/dependency/flags change | runtime/link miss; no stale archive accepted |
| source edit then exact revert | old CAS artifact hit |
| many identical concurrent builds | one immutable result; no partial readers |
| different same-basename concurrent builds | distinct keys and correct executables |
| producer killed before publish | no cache entry; next build safely rebuilds |
| corrupted cache bytes | digest failure, eviction, automatic rebuild |
| cache hit vs cold build | byte-identical output and identical execution |
| **no-op rebuild (frontend)** | every unit's frontend entry hits; no sema, no lowering, no LLVM |
| **private body edit (frontend)** | the edited unit's frontend entry misses; every consumer's hits |
| **public surface edit (frontend)** | the frontend entries of the units which read the edited item miss, attributed to the dependency |
| **a dependency's own import closure changes** | its dependents' frontend entries miss if they read or name the module which came or went, even when every interface hash is unchanged |
| **frontend hit + object miss** | the unit is rehydrated, verified against its entry, and compiled |
| **a cached unit disagrees with recomputation** | its entry is unlinked and the package rebuilds once with reuse forbidden |
| **corrupted frontend entry** | the value digest fails, the entry is unlinked, the unit rebuilds |
| **descriptor-owning unit** | never published and never served, while its descriptor-free dependencies are |

The last row is scoped to **one output path**: the executable's identity is compared cold-vs-hit at
the same target filename, because on macOS the linker embeds the output file's name in the ad-hoc
code signature, so two links differing only in destination name differ in bytes no matter what the
cache did. Reproducibility across output *names* is not a property the cache can or should provide;
holding the name fixed is what isolates the variable the gate is actually about.

Add bounded cache eviction only after correctness and hit telemetry exist. Eviction policy is not an
artifact-identity concern and must not complicate the first slice.

**M15 SV status (2026-07-15): automated for the v1 object-cache boundary.** The frontend and link
always re-run by settled design, so their rows are safe-rerun requirements rather than cache-hit
claims. `cache_codegen.rs`, `cache_parallel.rs`, `artifact_staging.rs`, `per_unit*.rs`, and the
interface effect/codec tests jointly pin every applicable row: unimported edits, full key namespace
separation, transitive interface invalidation, runtime content freshness, exact revert, identical
and different same-basename concurrent producers, orphan staging after a killed producer,
corruption recovery, and cold-vs-hit byte identity. The interface reader also verifies its stored
public-surface hash before exposing effect bits. Future frontend/link cache layers must rerun this
matrix at their new stage boundary; this status does not pre-approve those deferred caches.

**Unit-frontend stage status: automated at the new stage boundary.** The eight rows above are
pinned by `crates/align_driver/tests/unit_cache.rs` plus the codec/key tests beside the code and the
walk-structural tests in `crates/align_driver/src/lib.rs`; the full cell-to-owner mapping is the
§6.7 closure matrix (P1–P34). The frontend and link rows in the original matrix remain safe-rerun
requirements for the stages that still always re-run — the whole-program frontend, and the link.

**ThinLTO stage status (2026-07-17): automated for the `prelink`/`thinbackend` phase boundaries.**
`--thin-lto` adds two cacheable phases (`CacheStage::ThinLtoPrelink` + `ThinLtoBackend`) with their
own CAS namespaces; the matrix rows that apply to those stages are pinned by `thin_lto_cache.rs` (S2)
and `thin_lto_sv.rs` (SV). `thin_lto_cache.rs`: private-body-edit precise backend invalidation,
public-signature transitive miss, import-sensitive precision, thin/non-thin namespace separation,
cold-vs-hit byte identity through both phases (same `-j`), parallel==`-j1`, cross-process all-hit,
and corrupted-prelink-blob digest-failure/eviction/rebuild. `thin_lto_sv.rs`: build-twice + cross-`-j`
cold determinism, a `-j2`-cold/`-j4`+`-j1`-hot byte-identical serve (the different-`-j` cold-vs-hit
row), a summary-level stale-summary mutation (a valid-but-different prelink `.bc` rejected on the
content digest — NOT merely on a parse failure), the profile/target/CPU/**LLVM/compiler** and
`--rt-lto` key-component rows at unit level (disjoint keys, never mixed), and an explicit
compile-time-regression bound. The serial thin-link (phase 2) is never cached (reruns every build),
so it has no cache-identity row. The ThinLTO arc (S0–SV) is CLOSED; see the roadmap
"ThinLTO SV SHIPPED" record.

---

## 8. CPU-cache candidates not already scheduled

These are **MEASURE-FIRST** candidates. Each changes implementation only; none creates a language
surface. Write the gate before prototyping and pin both a positive workload and a non-regression
control.

### 8.1 SHIPPED 2026-07-17 — donate a uniquely owned temporary buffer to a materializing pipeline

**Status: SHIPPED default-on (measured win). The measure-first gate below is met.** The first slice —
scalar `map`/`where`/`scan` materialization over a fresh unbound owned heap source with an identical
element layout, outside any arena — donates the source buffer as the result storage. Design record
retained below.

Implementation: `lower_array_collect` computes `donate` right after `setup_source`
([`crates/align_mir/src/lib.rs`](../../crates/align_mir/src/lib.rs), the `slice_ptr(source)` output +
skipped source `drop_value`). Eligibility: `temp_free` present (the collect is the source's *sole*
free — the source was lowered with a plain `lower_expr`, so no synthetic owner or other drop exists),
`arena.is_none()`, no `zip`/struct-view, a scalar source/result of identical byte layout
(`donation_scalar_bytes`), and only `map`/`where` stages. Ownership transfers to the result array (its
own drop is then the single free); the collect emits no source `drop_value`, removing one `align_rt_alloc`
call, one `align_rt_free`, one element copy, and one buffer's peak RSS per donation. Fail-closed: any
other shape (borrowed source, arena value, `chunks`/struct/`str` element, mismatched layout, a value
still used after the call — which keeps `temp_free` clear) allocates and frees as before.

The `ALIGN_BUFFER_DONATE=off` measurement/regression toggle (`CacheContext::from_env` force-disables the object cache when it is set) reverts
to allocate+free. Gates: `crates/align_driver/tests/buffer_donate.rs` (MIR shape: fires on the positive
shape, not on the five negatives; toggle reverts; donation-on vs off byte-identical results for
map/where/scan/chain, incl. escaping and bound results — catches double-free/use-after-donate),
`cache_codegen.rs::gate13c` (toggle never poisons the shared cache), and the manual
`bench/buffer_donate` alloc-count + AB/BA harness.

**Measured (Ryzen 9 5950X, LLVM 22, `--target-cpu native`, `bench/buffer_donate`, min of 7 balanced
AB/BA rounds; a 3-donation chain over an owned temporary of length `n`):**

| n | bytes/buffer | working set | donate off | donate on | speedup |
|---:|---:|---|---:|---:|---:|
| 512 | 4 KiB | L1 | 8.57 ms | 8.27 ms | 1.04x |
| 4096 | 32 KiB | L1/L2 | 42.5 ms | 39.8 ms | 1.07x |
| 65 536 | 512 KiB | L2/LLC | 674 ms | 325 ms | 2.07x |
| 1 048 576 | 8 MiB | LLC/DRAM | 2396 ms | 1066 ms | 2.25x |
| 8 388 608 | 64 MiB | DRAM | 6374 ms | 3134 ms | 2.03x |

The alloc-count gate confirmed exact balance (alloc == free — no leak, no double-free) for both
variants and that donation-on allocates exactly `reps` fewer buffers. Small (cache-resident) cases are
a modest win (≥1.04x, never a regression — the saved alloc/copy/free still helps); large working sets
win ~2x because the freed alloc+copy+free is real memory traffic and the donated buffer stays hot
(the just-read source becomes the just-written output). Adoption gate met: material win on the positive
case, no negative regression.

---

Design record (as written before the ship): current MIR explicitly recognizes a fresh unbound
owned-array source as uniquely owned by the consumer. For `make().map(f).to_array()`, `setup_source`
returns `temp_free`; `lower_array_collect` allocated a fresh output buffer, copied/filtered into it,
then freed the source.

For a heap-owned scalar source with compatible element size/alignment, the source buffer can become
the result buffer:

- `map`: load element `i`, compute, store element `i` back.
- `where`: stable compaction is safe because `out_index <= source_index`; the current element is
  loaded before its slot can be overwritten.
- `scan`: safe under the same compatible-layout rule; each source element is consumed before the
  running result is stored at or behind it.

Start with the mechanically safe subset:

```text
temp_free is present (fresh unbound heap ownership)
source and result scalar layouts are identical
no struct/string/Move payloads
no arena reuse in the first slice
no exposed alias/view of the source
```

The output remains a visible `.to_array()` materialization whose storage comes from a visible owned
input allocation; the optimization only removes redundant storage. A design review must still
confirm that this allocation elision is consistent with Nothing-hidden and the explicit
`map_into(out)` surface. Do not silently generalize donation to a bound local without real last-use
and borrow-liveness analysis.

Gate signals:

- one fewer allocator call and no source `DropValue` free/reallocate pair;
- lower peak RSS / resident bytes on a large owned temporary;
- lower wall time or cache/write-traffic counters on map and selective-where workloads;
- byte-for-byte result parity, drop/allocation-counter tests, and no regression for borrowed inputs.

### 8.2 Cache-block the AoS→SoA construction loop for wide structs

`transpose_to_soa` currently walks one row at a time and stores every field into a far-separated
column before advancing to the next row
([implementation](../../crates/align_mir/src/lib.rs#L4563-L4639)). Each column is individually
sequential, which is ideal for narrow structs, but a wide struct creates many simultaneous write
streams. Once the field count exceeds the store-buffer/cache-line working set, stores can thrash
active lines and page translations.

Probe a two-dimensional construction tile:

```text
for each small row block whose AoS bytes fit a chosen cache budget
  for each small field block
    transpose those rows × fields into the final plain-SoA columns
```

This is **not** the rejected automatic AoSoA/chunked-SoA representation. The final memory layout and
all later column scans remain ordinary SoA; only the one-time transpose loop order changes. A field
block may reread the row tile, so the row tile must fit cache and the threshold must be earned on
wide structs. Narrow structs are the non-regression control and should keep the current single loop
unless the probe proves otherwise.

Measure at multiple row sizes and field counts (for example 4/8/16/32 scalar fields), recording
wall time, stores, cache/TLB misses, and final column-scan parity. Ship only with a clear crossover
and a simple target-independent threshold or a settled target-data query.

### 8.3 Batch `task_group` claiming and completion

The parallel-runtime shape, newly confirmed nested-pool deadlock, and wider generated-IR audit are
recorded in [`11-parallel-execution-optimization.md`](11-parallel-execution-optimization.md). This
subsection remains the cache-locality gate; document 11 is the parallel correctness source.

Queue publication batching shipped on 2026-07-26 in #648: `par_map` and `task_group` now enqueue
helper jobs through one `ParPool` queue critical section. Low-lock task-group claiming and completion
shipped on 2026-07-26 in #650: runners claim contiguous batches, normal completion uses atomics,
and only panic payload selection plus the final wake path use mutexes. Body-aware grain, false
sharing, and blocking-pool policy remain separate measure-first probes.

`align_rt_tg_wait` now claims contiguous batches from one shared atomic cursor and publishes each
claimed batch through an atomic completion latch
([implementation](../../crates/align_runtime/src/lib.rs)). For many tiny tasks, the task body can
be cheaper than the cache-coherence and mutex traffic.

The current shape claims a small contiguous batch at once and publishes one completion decrement
per batch; only panic selection and the final completion transition use mutexes. Preserve all
existing semantics:

- caller participation and nested-group deadlock freedom;
- every task claimed exactly once;
- deterministic lowest-index error and panic selection;
- all tasks joined before region release.

This is distinct from the already-planned `n == 1` fast path. Gate across task count and body-cost
sweeps; heavy-task performance must stay flat while tiny-task throughput improves materially.

### 8.4 Emit stack lifetime markers after sound liveness exists

Codegen allocates every MIR slot in the function entry block and emits no
`llvm.lifetime.start/end` markers
([slot allocation](../../crates/align_codegen_llvm/src/lib.rs#L3380-L3410)). Entry allocation is
correct and prevents loop-growing stacks, but without lifetime intervals LLVM has less information
for stack coloring/reuse of large non-overlapping slots.

Do not derive markers from lexical scope alone while borrow liveness is incomplete. Sequence this
after the planned MIR-dataflow / borrow-liveness work and derive markers from proven last use,
including every branch, early return, `?`, cleanup, captured environment, and FFI escape. An early
`lifetime.end` is optimizer UB and can miscompile.

Gate on functions with disjoint large fixed arrays/struct temporaries: optimized frame size, stack
slot reuse, cache/TLB counters, and full behavior tests. Scalar allocas promoted by mem2reg are the
negative control; they should show no benefit.

### 8.5 MEASURED FUTURE — consumer-gated indexed-read locality

Sequential, known-stride, and data-dependent indexed access are different execution shapes, but this
does not justify source syntax or a general access-pattern optimizer. The current structural split is
the right default: ordinary array/pipeline nodes expose contiguous loops; SoA projections expose
contiguous columns; explicit index/gather nodes remain visibly indexed. When the first reusable
selection-vector, index-list, or `bitset` consumer lands, MIR must preserve two additional legality
facts rather than infer them late from pointer arithmetic:

```text
access order       contiguous / known-stride / data-dependent-index
reordering         forbidden / read-only-and-order-insensitive
```

Do not add a first-class `AccessPlan` type before that consumer. The facts may initially remain
properties of its dedicated MIR node. They must never authorize reordering an Impure callable,
ordered floating-point reduction, trapping operation, scatter with duplicate indices, or observable
output order.

**Ceiling probe (2026-07-14, Ryzen 9 5950X, LLVM 22, `-O3 -march=znver3`):** one wrapping `u32`
reduction performed 1,048,576 read-only indexed loads. Random indices were compared with natural
LLVM code, scalar code, explicit AVX2 gather, fixed-distance software prefetch, full sorting, and a
stable counting pass that grouped indices by 4 KiB source block. The construction timings below
include allocation and release of the reordered index buffer and counting scratch. Corrected
steady-state medians were repeated twice after a memory barrier was added between identical calls:

| source working set | random natural | block-grouped execution | block-plan construction | conservative reuse break-even |
|---:|---:|---:|---:|---:|
| 32 KiB | 0.206–0.216 ms | 0.192–0.193 ms | 2.53 ms | 109–179 uses |
| 512 KiB | 0.481–0.542 ms | 0.194–0.195 ms | 2.44–2.47 ms | 7–9 uses |
| 8 MiB | 0.874–1.232 ms | 0.268–0.269 ms | 1.32–1.39 ms | 2–3 uses |
| 128 MiB | 7.89–8.51 ms | 3.50–5.02 ms | 2.22 ms | 1 use in this probe |

The useful result is not “sort random access.” Full sorting cost 34–49 ms and needed roughly
9–2,100 reuses depending on the working set. Explicit AVX2 gather was generally slower than the
natural/scalar lowering. Per-element software prefetch regressed cache-resident cases; it helped the
128 MiB random case by roughly 1.2–1.4x at the best tested distance, which is target- and
latency-specific and does not earn a generic compiler mechanism.

Record one narrow future plan: if a visible operation constructs a read-only, order-insensitive
index/selection plan and reuses it across multiple large column reductions, probe cache-block
grouping behind the unchanged source operation. Keep direct indexed execution for short, cached,
single-use, ordered, trapping, or effectful cases. Adoption requires an end-to-end consumer on x86
and arm64, construction/allocation included, exact duplicate-index behavior, no float reassociation,
and a simple working-set/reuse gate. Otherwise record-and-close it. No new language surface is
recommended.

---

## 9. Cache-sensitive benchmark methodology

Before accepting any CPU-cache optimization, fix two measurement gaps.

### 9.1 Balance execution order

Several head-to-head harnesses say they alternate implementations, but every measured round is
fixed `Align → Rust`:

- [`bench/harness.rs`](../../bench/harness.rs#L72-L86)
- [`bench/group_by`](../../bench/group_by/src/main.rs#L75-L88)
- [`bench/json_decode`](../../bench/json_decode/src/main.rs#L106-L123)

With shared input, the second implementation may inherit cache warmth or settled frequency from the
first. Replace fixed AB rounds with balanced AB/BA (or a fixed-seed balanced order), keep separate
minima/distributions, and retain the existing correctness equality check. The sequence itself must
be reproducible.

### 9.2 Sweep cache hierarchy boundaries

Current sizes (`100k`, `1M`, `50M`, etc.) cover broad regimes but do not identify where performance
changes as the working set leaves L1, L2, LLC, and DRAM. For locality claims, record sizes around
`0.5× / 1× / 2×` each relevant cache capacity, expressed in bytes actually read/written rather than
only element count.

Record at least:

```text
ns/element and absolute wall time
useful bytes vs total bytes moved
allocations/materializations and peak RSS
cycles/instructions where available
L1/LLC/TLB misses where available
```

Hardware counters and cold/warm separation are already in the external audit checklist. The new
requirement here is balanced ordering plus the hierarchy-boundary working-set sweep. Cross-platform
tests must still run without counters; counters enrich a benchmark, never gate functional CI.

### 9.3 Sweep the relevant data and runtime state, not only byte size

**Cross-audit 2026-07-14:** the current records already cover most state-dependent crossovers, but
they were scattered across documents 10-13. The missing active case was presorted/ordered-run input
for the now-shipped stable merge sort; document 12 records its measured adaptive path. Use this matrix
when accepting any future fast path so a single uniform-random, warm-cache throughput number cannot
stand in for the operation's real state space:

| State axis | Required representative cases when relevant |
|---|---|
| order/locality | sorted, reverse, ordered runs, random; contiguous, known-stride, indexed |
| predicate distribution | 0/1/10/50/90/99/100% selectivity; clustered and random masks |
| key distribution | dense range, sparse range, low/high cardinality, all-unique, duplicates, skew and collision stress |
| value structure | ASCII/mixed UTF-8; invalid head/middle/tail; repetitive/incompressible bytes; zero/extreme values and float NaN/Inf where legal |
| reuse and warmth | one-shot/reused plan; cold/warm cache, allocator, CPU dispatch, thread pool, and file mapping |
| representation boundary | element width, alignment, legal alias/overlap, page boundary, cache/TLB working-set transitions |
| concurrency | uniform, one straggler, alternating and heavy-tailed cost; nested and blocking work; worker-count sweep |
| external capability/state | regular file/socket/pipe/special file, buffered lookahead, target ISA and portable fallback |

This is a selection checklist, not a Cartesian-product requirement. Each optimization names the axes
that can change its algorithm or cost class, includes adversarial negative controls, and preserves a
simple default when a reliable low-cost discriminator is unavailable. Runtime adaptation stays an
implementation detail only when results, error/effect order, allocation visibility, and worst-case
complexity remain within the source contract; otherwise require an explicit shaped operation or do
not adopt the transform.

---

## 10. Implementation sequence and stop conditions

### Slice C0 — artifact correctness and determinism

- [x] Replace predictable shared temporary paths with private staging + atomic publication (2026-07-13).
- [x] Add concurrent same-basename build/run/size regression tests (2026-07-13); retain explicit
  interrupted-publish fault injection for the content-key publication slice.
- Sort independent constant evaluation/diagnostic output deterministically.
- Add the byte-reproducibility suite for normal object/executable output.

**Completion:** no shared partial path exists; the race mutation is caught; identical cold builds
are byte-identical on the supported object formats.

### Slice C1 — object CAS (shipped at the per-unit boundary)

- [x] Define the cache schema and exact codegen keys.
- [x] Store immutable objects in CAS; the planned temporary whole-program layer was superseded by
  the more useful per-unit boundary as M15 landed.
- [x] Replace runtime-archive mtime freshness with a content digest and carry the relevant build
  configuration in identity.
- [x] Emit structured per-unit hit/miss reasons.

**Completion status:** reuse, source-revert, key-separation, observability, and cold/cache
success-parity gates shipped. The object key covers the complete structural per-unit MIR consumed by
codegen; function-only MIR remains a human inspection format, not a cache identity.

The L5 static-input slice extends that same key rather than adding a parallel Query cache. Required
gates: SQL-only producer miss/consumer hit, metadata Missing↔Present invalidation, public
Params/Row/restriction invalidation, checkout-root reproducibility, and corrupted artifact
fail-closed behavior.

### Slice C2 — M15 unit summaries and incremental invalidation

- [x] Settle the unit boundary/artifact format and generic strategy (M15 S2/S2b + the S3 design
  record in `07-roadmap.md`).
- [x] Canonicalize interface, implementation, and link summaries (`align_interface::codec`, M15 S2).
- [x] Rebuild only reverse dependencies whose interface inputs changed — **M15 S3a** (opt-in codegen
  cache): the per-unit codegen key folds the unit's own `impl_hash`, which since
  [plan 466](466-objects-by-what-they-use.md) covers what the unit uses of the interfaces below it, so a
  function or a type which a dependent does not use can change without a miss there
  (`crates/align_driver/src/cache.rs`; gates in `crates/align_driver/tests/cache_codegen.rs`).
- [x] Compile independent misses in parallel using the C0 publication mechanism — **M15 S3b**
  (`align_driver::codegen_units_parallel`): serial lookups, then `std::thread::scope` workers produce
  only the misses (fresh LLVM `Context` per unit; native target initialized once on the main thread
  before the scope); results stay DAG-ordered.

**S3a landed (2026-07-15):** the codegen-stage action cache + CAS substrate (`align_driver::cache`),
serial cache wiring for `build`/`run`/`size`/`emit-obj`, the `CacheOutcome`/`FirstDiff` observability
model, and the doc-10 §7 invalidation gates — **opt-in** via `ALIGNC_CACHE`.

**S3b landed (2026-07-15):** parallel codegen over cache MISSES (`-j`/`--jobs` + `ALIGNC_JOBS`, default
`available_parallelism`; `-j 1` byte-identical to `-j N`); `--cache-stats` (per-unit hit/miss + summary
on build/run/size); `alignc cache clear` (removes the `cas`/`actions`/`index` subtrees under the
resolved root); the runtime-archive freshness check moved **mtime → content digest** (§6.3) — a
source-content digest baked at build time (`build.rs`) is compared at link time, killing the false-stale
`touch`/checkout papercut while keeping the teeth, plus `runtime_archive_digest()` as the future
link-key input; and the **default-ON flip** — unset `ALIGNC_CACHE` now enables the cache at the XDG
root (`off` still disables). Test infrastructure isolates every `alignc`-binary-spawning test with an
explicit `ALIGNC_CACHE=off` so the default-ON cache never makes an assertion nondeterministic or
pollutes the user cache.

**Completion:** a private-body edit recompiles one unit plus relink; public soundness-summary changes
invalidate the right reverse dependencies; no missing summary is treated optimistically.

### Slice C3 — persistent per-unit frontend cache (shipped)

- [x] Persist the per-unit frontend result — interface summary, replayable diagnostics, link
  libraries — under a frontend-only key, so a new process skips sema and lowering for an unchanged
  unit (§6.7).
- [x] Authenticate the value region with its own digest: the key covers none of it, so a bit flip in
  the encoded `impl_hash` could otherwise address a genuine older object for the same unit.
- [x] Serve a hit without MIR, and rehydrate + verify the single unit whose object also misses.
- [x] Keep `PerUnitArtifact`, `PerUnitWalk`, `codegen_units_parallel`, and `build_thin_lto`
  unchanged; reuse lives in an additive `PackageBuild` that only `build`/`run`/`size` construct.

**Completion:** an unchanged package compiles with zero sema and zero LLVM in a fresh process
(measured: 355 ms → 247 ms against the codegen-warm baseline); a stale entry can only ever cost a
rebuild, never a wrong artifact. Still excluded: descriptor-owning units, located walks, `--thin-lto`,
and the whole-program path.

### CPU-cache probes

After benchmark export roots and balanced measurement work:

1. ~~uniquely owned buffer donation~~ **SHIPPED default-on 2026-07-17 (§8.1) — measured 1.04–2.25x, alloc==free balance proven;**
2. wide AoS→SoA blocked construction;
3. `task_group` batch claiming/completion;
4. stack lifetimes only after MIR liveness.
5. reusable read-only indexed block plans only with a selection-vector/index-list/`bitset` consumer
   and the §8.5 working-set/reuse gate.

Record below-gate results and close them, following the arena-reuse and cold-edge precedents. Do not
keep an unearned second mechanism.

---

## 11. Claude Code handoff checklist

When resuming this work in a later session:

1. Read `HANDOFF.md`, `CLAUDE.md`, the M14/M15 sections of `07-roadmap.md`, then this document and
   the parallel companion `11-parallel-execution-optimization.md`.
2. Preserve the landed private-staging/atomic-publication C0 gate; never reintroduce a shared partial
   artifact path when adding content keys or parallel M15 compilation.
3. Re-run the confirmed reproductions on the current HEAD before editing; line numbers may have
   moved, but the linked functions are the authoritative sites.
4. Keep confirmed fixes separate from measure-first CPU candidates.
5. For code changes, follow the repository's self-review and adversarial gate workflow; cache-key
   omissions are correctness defects, not minor performance findings.
6. Update this document's status ledger and the short roadmap/handoff pointers as slices land. Do not
   duplicate the full design into `HANDOFF.md` or `open-questions.md`.
