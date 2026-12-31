# 290 — Replay diagnostics from rendered dependency interfaces

[Build performance item 1](21-build-perf-plan.md) extends [Plan 10
§§6.6–6.7](10-cache-first-optimization.md). On a 213-unit release rebuild
with 213 object hits, 18 units still ran checking and lowering. Each carried
two warnings anchored in the same generated dependency interface. Preserve
every occurrence, in order, while making those units reusable.

## Contract and artifact identity

Only the private unit frontend manifest changes. Keep the CLI, source
diagnostics, memo and persistent keys, object identity and cache namespaces.
The compiler fingerprint binds this implementation. No persisted AST, MIR,
numeric file id, pathname lookup, profile option or environment switch.

* Bump the little-endian u32 unit manifest version from 2 to 3. Version
  mismatch is a clean miss. Keep the phase, key, value digest, summary,
  ordered diagnostic and library framing of §6.7. Each diagnostic is the
  existing severity byte, length-prefixed UTF-8 message, then an origin
  byte. Tag 0 is the real unit without payload. Tag 1 carries a u32
  zero-based index into the ordered **present** dependencies in the key,
  then the existing 128-bit hash of the exact rendered UTF-8 source. Finish
  either variant with u32 lo and hi, both byte offsets. All integers use
  the existing little-endian codec. Reject unknown tags. Preserve the
  message including any NUL. Both variants fall inside the value digest.
* A present dependency is rendered using its own exact closure and the
  checked summary keyed by its interface hash. The same ordered sequence
  of present modules and source texts enters the memo key. Cache a render
  per module for this walk. A hit needs only the referenced renderings,
  without lexing, parsing or checking. A later cold importer can parse
  that same text once. Never resolve a cache-provided path or trust a
  filename spelling. Never use unrelated or missing summaries.
* Admit only successful, descriptor-free units whose dependencies rendered
  completely. Every diagnostic must be a warning pointing into the real
  producer or a registered, successfully rendered interface in this unit's
  own dependency sequence. Reject absent spans, unknown files, malformed
  ranges, non-UTF-8 boundaries, and ambiguous identities. Zero-width spans
  at character boundaries, including EOF, are valid.
* At the first interface warning in a capture, index registered file ids
  once in present-dependency order. Duplicate ids stay ambiguous for the
  entire capture. Local-only diagnostics require no index. Construction
  plus lookups take expected linear work in dependencies and warnings,
  apart from hashing the referenced texts once per walk.
* On lookup keep version, phase, key comparison, value decode and integrity,
  exact end and summary validation before diagnostic validation. Check the
  entire vector against this walk's texts, ordinals and digests before
  admitting a hit or attaching any diagnostic. Preserve primary corruption
  handling, immutable packaged fallback and final rejection-marker check.
  Invalid entries replay nothing. Register each admitted interface once
  in the current caller map and reuse its id for ordinary checking and
  later hits. Real diagnostics always use the current producer's id.
* Retained AST ids survive into rehydration. Reserve the entire original
  caller id space, including preexisting files, real units and rendered
  interfaces, before allocating new private ids. Recompute the same
  normalized origins from those exact registrations. Verify all §6.7
  fields before memo promotion. A disagreement retains the existing
  rejection and one forbidden-reuse retry.
* Reuse the pre-installation structural MIR hash only when the descriptor
  set is empty and installation succeeded as a no-op. Keep complete
  post-installation hashing and static artifact identity otherwise.

## Implementation closure matrix

| Cell | Implementation and owner |
|---|---|
| Manifest formation, key and corruption | `unit_cache.rs` codec and lookup, `cache.rs` primary and packaged dispatch. Both hand-transcribed `golden_vector_*` directions, `reject_unknown_diagnostic_origin_and_old_layout`, `decode_is_fail_closed` and existing integrity and marker owners. `invalid_interface_locations_never_replay_a_prefix` exercises re-encoded entries with unknown ordinals, wrong source hash and unsafe spans. |
| Capture, replay and lifetime | `walk_inner` and `frontend_diagnostics` share renderings and normalized diagnostics. `rendered_interface_warnings_survive_every_cache_path` and `load_units_owns_the_low_file_id_space` cover own and transitive warnings, repeated importers, cold and warm maps, changed ids, identical spelling, mixed hits and missing spans. `a_rejected_primary_diagnostic_never_registers_a_file_before_packaged_fallback` covers rejected candidates. No raw references cross a build. |
| Rehydration and replacement | `RehydrateCtx` and existing verified promotion. The same integration pair exercises retained and newly parsed interfaces together, changed diagnostic content rejection, memo and fresh materialization parity. Reuse existing rejection, packaged and cache-disabled owners. |
| Hash and modes | Compare the empty-descriptor hash to final structural MIR in the integration owner. Keep existing static descriptor, failed render, located, test and generic dependency controls. No changes to language, Drop, FFI, control-flow lowering, generic specialization, target or optimization. |
| Normalization and fixtures | Since [plan 467](467-interfaces-as-far-as-named.md) each unit has its own renderings, whose ids cannot be the same. The cache fixtures and file-id owner acquire private scratch directories exclusively. Relocation tests borrow a cache path while the original owner remains alive. |
| Performance | Verify frontend and object outcomes and diagnostic parity on repeated builds. Parent integration measures the same large release workload. No timing threshold. |

One change covers codec, authorization, memo, rendering and rehydration.
Splitting these would give the same origin two interpretations or expose
an unconsumed format. Keep them together even above 1,000 changed lines.

## Local check

Using the four modules in `interface_warnings`, build `main.align` twice
in separate CLI processes with `--cache-stats -j 1` and a fresh cache per
compiler. On macOS arm64 the old warm build reused two frontend entries.
The new warm build reused all four. Both reused all four objects. The
six warnings were byte-identical in the old warm, new cold and new warm
runs, including four emitted from the same generated dependency.
