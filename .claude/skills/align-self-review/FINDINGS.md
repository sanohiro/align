# Align review finding memory

This is the durable, counted memory behind `align-self-review`. It complements
the historical 388-finding aggregate in `SKILL.md` with auditable recent
events. Counts begin with the preserved review logs for PRs #718, #720, #723,
and #724. Older examples remain useful in the skill, but are not assigned
invented exact counts here.

## Counting rules

- Count only verified actionable findings from an independent design or code
  review. Do not count rejected claims, editorials, test failures, or preflight
  failures.
- Count one event per distinct reviewer finding. Repeated rendering of the same
  finding in one log counts once.
- `Events` counts findings; `PRs` counts distinct affected PRs. Several findings
  in one PR can share one root-cause class.
- Record a merged PR's findings at the start of the next capability, not after
  the reviewed final SHA. This preserves SHA-bound preflight evidence.
- First occurrence: record the event and its discriminating owner. Second:
  promote an explicit question into `SKILL.md`. Third: add a lint, structural
  assertion, or parameterized owner where feasible; otherwise make the closure
  matrix cell mandatory and record why automation is not sound.
- A class found by internal investigation is tracked in its owning ledger rather
  than counted here. The silent-empty-MIR / producer-delegation class
  (`docs/impl/19-hir-validation-ledger.md`) is the current example, at eight
  occurrences with its own source-analysis owners.

## Root-cause counts

| Root-cause key | Events | PRs | Prevention status |
|---|---:|---:|---|
| `range-proof-soundness` | 4 | 2 | Three-plus events: a proof which takes a check away is not read, it is run against what it replaces. `nest_checks` runs each form of loop against the same loop whose values the compiler cannot know, at every border, and new forms of the proof add cases there. Random programs of the same two kinds found what two readers did not (`docs/impl/optimization-loop-handoff.md`, Measure). |
| `native-stack-frame-isolation` | 1 | 1 | Preserve existing no-inline boundaries when inserting a helper before a recursive walker. `hir_depth::tests::checked_hir_depth_closure_matrix` owns the accepted-depth 2 MiB stack boundary. |
| `generated-text-line-endings` | 2 | 2 | Generated CSV evidence must use LF. Run the committed-range whitespace check after staging new artifacts; parsed-record equality confirms a normalization changes no measurements. |
| `validation-phase-completeness` | 68 | 44 | Recurred past the added owner (#727: static-validation-after-native-prepare; unvalidated v3 tail-reserved field; #770: batch layout checked after native advancement; #772: prepared-option, generation-metadata/cardinality, lease/measurement, and static/vector ordering; #773: descriptor-v6 count-thunk preflight; #798: exact response-head syntax before chunked framing selection; #800: recognizable malformed response framing before the next blocking transport read; #866: root grammar before relative-view validation/allocation; #883: total speculative setup precedence while valid-magic PGO rejection remains on cache-miss libLLVM codegen; #893: loaded-LLVM identity mismatch precedes target mismatch; #895: observe lexical static paths before resolution, keep semantic errors separate from filesystem state, and nonblocking-open then descriptor-validate every supported file input; #909: validate Ed25519 points and canonical container shape rather than accepting recognizable-but-unproved encodings; #922: validate complete codec name topology before content and validate encoder names before count/value axes; #925: strict auth lexical admission before the intentionally lenient shared JSON parser; #958: validate every current-plan record before warnings or LLVM; #1127: validate public counted-extent operand types before LLVM value conversion; #1136: validate exact string-dispatch SSA definition and dominance before LLVM). Required next: deduplicate copied header validators into one shared function so an ABI version bump has one owner, extend parameterized phase-order owners across every speculative/side-effecting boundary, and retain a multi-invalid owner for each ordered product. |
| `cross-stage-abi-exactness` | 28 | 19 | Covered by Gate 4 and exact ABI owner matrices; #772 additionally requires generated count evidence and canonical cross-driver context bytes, #909 fixes null/zero-length byte views at every native boundary, #921 requires wire alignment to agree with the actual `Vec<u8>` owner plus every accessor to read only fields present in its fixed scalar layout, #962 requires a fallible string-output ABI to publish canonical zero on overlap rejection, and #965 requires a virtual range source to own the revised A39/A46 unsafe input interpretation instead of violating the physical-span contract silently; #1129 requires sub-byte LLVM SSA values to be widened into the canonical full memory byte before byte-oriented consumers can observe them. #1309 parameterizes fixed-array storage parity across primitive, text, function and record elements at zero/nonzero lengths; unit-array slots remain i32 storage even though tagged unit payloads are omitted. #1374 pins path-view memory and escaping-pointer attributes against unaffected controls when a native search starts using CPU dispatch state. |
| `native-api-version-boundary` | 9 | 4 | Covered by Gate 2 plus version/conversion goldens. #1246 pins current/skippable zstd magic independently of native legacy build flags; a valid legacy frame is rejected alone and after a current frame, with all sixteen skippable tags as positive controls. |
| `ownership-allocation-owner` | 20 | 13 | Three-plus events: scalar fixed-array admission routes through the canonical recursive `DropPlan`; source and handcrafted-HIR owners admit String with complete cleanup and reject unsupported Move siblings. #1310 adds native direct/wrapped partial-construction owners and parameterized empty-array/sibling controls, which require one staging authority and the true empty cleanup identity. #1351 adds selected-union-arm and published-arm recursive cleanup owners across actual overlapping payload layout, variant order, arena presence and direct/record/AoS nesting; old-function mutation controls must fail before any test cleanup. Gates 1, 2, and 4 still require every allocation, Drop path, and thunk to have one named owner; #772 pins present-empty binary bytea to a non-null zero-length sentinel owner, #773 pins normalized-plan allocation/use provenance before native calls, #909 requires an explicit cleanse owner for decoded private-key material, #921 keeps a finished Move `buffer` bound while its `.bytes()` view is consumed, #925 distinguishes recoverable Argon output reserve from later package-owned hard OOM, and #965 requires fresh virtual-chunks bases to cross post-width terminating captures through an exact alloc/free owner. |
| `sql-scanner-lexical-closure` | 3 | 2 | Promoted: parameterized lexical-mode and token-free-tail owners are mandatory. |
| `native-link-order-closure` | 3 | 1 | Promoted: preserve caller order around the dependency closure and test arbitrary prefix/suffix libraries. |
| `producer-evidence-propagation` | 9 | 7 | Three-plus events: automation required. Identities must come from producer-owned evidence for the resource actually in use; a loader-owned mapped image, not its replaceable pathname, owns dynamic-library build identity. #895 adds parameterized observation owners for opened-inode rearm, graph-root identity, and one stable checked-metadata observation. #898 requires a graph-wide cached analysis artifact to reach descriptor encoding rather than being discarded before the terminal consumer recomputes it. #909 requires cryptographic-provider provenance to come from the exact fetched implementation rather than ambient process configuration. Require an exact producer-to-consumer evidence owner for every new resource identity or cached analysis result. |
| `public-surface-completeness` | 16 | 15 | Three-plus events: the interface owner now keeps builtin nominal spellings, ownership classes, required source imports, and public-signature reconstruction synchronized; package exports still require an exact ledger comparison and internal/sealed boundary for cross-module helpers. #909 additionally fixes accepted key carriers and their nominal import spellings as one public surface. #922 requires source admission to match the exact public signature rather than a wider shared helper. #958 requires source-less verbose planner records to preserve the exact reason explanation rather than only state and strategy. |
| `operation-matrix-completeness` | 48 | 38 | Three-plus events: automation required. Add one parameterized dual-driver parity owner that runs the same descriptor/status/sentinel matrix through both drivers and asserts identical error-class mapping; also check native command tags (PostgreSQL answers `COMMIT` in an aborted transaction with `PGRES_COMMAND_OK` and a `ROLLBACK` tag), retain failed rows state after every cleanup failure, and keep PostgreSQL parameter/result format axes independent. PR #864 extends the rule beyond drivers: a new call-place form must enumerate direct, imported, local/function-field, and joined indirect targets through one parameterized target-shape owner. PR #866 adds the filesystem direction: every public operation pair needs an explicit same-resource cell, with barrier-controlled absent/newly-installed/pre-existing-regular/pre-existing-special witnesses for same-final open/create. PR #881 adds workflow event provenance: a two-parent commit is not proof of a protected PR merge; exact commit-to-merged-PR evidence owns that cell. PR #895 adds long-running mode parity: EOF transitions, retry diagnostic policy, cache-stat labels, PGO notices, and valueless CLI spellings require direct one-shot/watch or state-transition owners. PR #906 requires every dependent stream method to cross the shared-head versus owned-or-mutable-cursor receiver axis through one parameterized sema and checked-HIR owner. PR #910 adds output-mode propagation: the same terse/verbose matrix must reach the required preflight entrypoint, not stop at its wrapped child commands. #922 requires the codec receiver-type by method-name product to diagnose every invalid cross-type cell. #923 requires public package operations to preserve semantics through direct, imported, local/function-field, and control-joined indirect targets. #931 requires a live pooled TLS descriptor to own positive-to-positive timeout rearming before zero-clear. #958 requires the complete materializing-terminal set and a total present/absent-source row order. #1127 retains the no-guard/no-body-exit loop refusal while admitting guardless counted early-exit rotation. |
| `error-contract-identity` | 24 | 17 | Three-plus events: a lexical lint cannot see whether an error *value* carries its own identity, so the automated owner is per-error-type and the closure-matrix cell is mandatory. Every fallible boundary that can refuse needs a discriminating owner asserting the refusing pass/stage and the offending identity in the produced error (#774's `lower_program_checked_reports_a_vanished_checked_program` names the validation pass and function; `ContractError` pins error class, query identity, and complete multi-invalid precedence; #893 keeps unavailable immutable packaged blobs as clean misses; #895 round-trips arbitrary-byte watch paths exactly once and pins the full refusing output identity; #909 partitions signature-format, decoder, provider-return, and provider-error-queue outcomes into disjoint classes; #911 keeps internal OpenSSL setup/encoding failures opaque even when their queues resemble input rejection; #923 fixes noncanonical package definitions to one pre-body package-admission diagnostic rather than a possible placeholder abort; #925 separates authenticated-header syntax from policy denial and preserves the primitive's Argon derive-rejection class; #962 gives absent/truncated macOS temporary-root discovery one stable semantic error instead of leaking stale `errno`; #1135 requires parser-owned half-open recovery to suppress sema's string-range diagnostic). |
| `source-of-truth-drift` | 91 | 56 | Three-plus events: the mandatory ledger-to-diff extraction pass in `SKILL.md` is the owner — extract every `must`/`exact`/`every`/`before`/`reject`/`required` line from the touched design sections and point each at implementation or an explicit deferral. Re-read adjacent comments and counter documentation against behavior, including internal interface/cache invalidation, runtime ABI inventory totals, coordinated external request-register lifecycle state (#798), and release-package native dependency closure (#893). PR #864 adds backend ownership: bounds failure is MIR semantics and LLVM may only lower the already-guarded pointer. #883 requires one-attempt library results to agree with the CLI-owned bounded retry. #909 removed stale HTTP status prose twice while closing the adjacent asymmetric-crypto contract. #921 removed a direct-slice rationale after the public surface moved to opaque typed views. #923 reconciles transient versus output allocation, one acceptance state, and target-dependent representability versus target-independent membership/order. #925 reconciles module-wide capability retention and one accepted design state. #931 removes stale adjacent fcntl helper and scope prose with the implementation change. #933 separates locally usable Static noncapturing function values from deferred returned or capturing escapes. #958 keeps the `par_map` runtime explanation complete with process-lifetime worker availability. #962 reconciles the activated runtime ABI inventory and exact symbol tables with the shipped private-temp constructors. #965 removes the last stale post-hoc chunks-decision row after C0 made pre-emission classification authoritative. #1135 requires the Settled discriminator boundary and the plan 19 checked-HIR authority to change with the new pattern domain. Semantic drift still requires the extraction pass. The count-only ABI-audit recurrence in #1307 is closed mechanically: the native audit derives base and feature counts from its exact symbol manifests, while the registry/golden and native signature/export comparisons remain independent. #1339 adds exact key/symbol/effect-class agreement for every ABI identity-ledger row to the registry owner; reinstating the two-symbol identity fails it. |
| `owner-test-topology` | 52 | 42 | Three-plus events: every named closure-matrix cell must have a direct owner whose witness is **mutation-verified against the pre-fix compiler**, not merely present; retain whole/per-unit owners when refactoring fixtures. A witness that counts something the defect does not duplicate (a `.clone()` outside the duplicated subtree) passes on the broken compiler and closes nothing. #774 adds the negative direction: a delegated gate also needs an owner proving it still refuses a genuinely different type; #802 requires the exact external consumer field graph rather than a representative lookalike. #864 requires a parameterized sweep of every admitted region-bearing Copy leaf and field-complete mutation owners for every checked ownership record. #876 requires exact returned-cleanup-SSA-to-drop-flag-store identity rather than counting arbitrary boolean SSA stores. #881 requires shared `tests/common*` infrastructure to remain in database-owner scope beside nested shared test modules. #882 requires every transitive shared binary-runner dependency to remain in that same scope. #883 requires field-complete parity owners for both legacy walk projections when their shared producer is refactored. #909 requires negative owners for every forbidden public key carrier, not only positive construction paths. #937 requires separate before/after assertions for each source rewrite so one successful rewrite cannot hide another missing seam. #960 requires the reduced owner to discriminate the pre-fix fixed-point failure itself and every invalid-producer direction to retain whole/per-unit parity. #962 requires direct failpoint and platform owners for random, allocation, collision, type, error, race, and cleanup cells promised by a filesystem closure matrix.  #1005 requires enabled resource instrumentation plus a positive initial witness; removing probe startup must fail the native owner. #1128 requires paired exact-count expectations to be checked against the produced form rather than edited by symmetry. |
| `test-global-state-isolation` | 16 | 16 | Three-plus events: artifact-producing owners must exclusively acquire a private directory and arm immediate RAII cleanup. Parameterized native/driver existing-directory and symlink controls from #1196 prove failed acquisition never follows or removes unowned entries; guarded native handles also close on assertion unwind. #1227 checks through legacy helper calls as well: a source Layout does not confer artifact ownership or child deadlines. #1239 isolates allocation measurements from process-global probes in a bounded exact-filter child. Prefer child-scoped environment and restoration. |
| `test-entry-abi-exactness` | 1 | 1 | Watch; compile fixtures through the real entry ABI. |
| `test-native-width-portability` | 1 | 1 | Watch; native fixture fields use the platform typedefs rather than host-sized substitutes. #1307 uses native-width statvfs fixtures and macOS cross-target test compilation; arithmetic controls remain representable without truncation. |
| `test-execution-boundedness` | 9 | 9 | Three-plus events: native_probe now parameterizes every direct C/shell fixture across build/link/probe and all five termination cases; a fixture-discovery assertion rejects future unregistered wrappers. #1278 supplies parameterized native and CLI owners with one deadline across setup, bounded EINTR retries, execution and retirement. Stalled C-driver and separately grouped row controls prove bounded cleanup and PID absence; static backend admission avoids the legacy unbounded availability probe. Trace every transitive subprocess before selecting a helper. |
| `mutation-noop-idempotency` | 1 | 1 | Watch; prove unchanged input performs no write. |
| `native-evidence-applicability` | 3 | 3 | Three events: producer-native evidence has direct negative owners (including #1206 socket-effective mode recovery), not only prose. A claimed native security property must name the provider operation and exact evidence that proves it; a backend-independent API promise cannot rest on an ambient-library assumption. |
| `analysis-control-path-completeness` | 26 | 18 | Three-plus events: automation required and shipped in #734 — call effects route through one shared atomic post-argument transition (`apply_borrow_mut_calls`/`apply_borrow_mut_call_effects`) used by the exhaustive walk, the eager worklist, and the transparent spine, with the parameterized `borrow_mut_shaper_retention` owner module covering each control path. Extended for MIR *lowering*: `borrow_mode_differs` is the single authority for "borrow mode is not `lower_expr`", gating both `lower_expr_for_borrow`'s dispatch (`_ => unreachable!`) and `eager_worklist_children`'s filter, with `borrow_transparent_scope_block` as the one scope-kind enumeration shared with `moved_drop_flag`/`temporary_drop_flag`; the `borrowed_control_flow_temporaries_lower_exactly_once` owner sweeps all 14 cells with mutation-verified structural counts. #786 recurred *past* that automation from a new direction — the authority was correct, but admitting a new receiver type silently added cells the sweep never enumerated — so any change that widens what a borrow-mode gate accepts must re-run the 14-cell sweep over the newly admitted shapes. #864 adds call-only indexed borrows: reserve before the index, retain through every later eager argument, form no guard/descriptor/action after a terminating child, and parameterize every argument position. #958 requires current-plan records only after their selector decision is reached and consumed, with no row after terminating formation. #1133 requires delayed selected-arm aggregate loads to keep their backing storage live across every newly introduced control path. #1205 adds header-free native timeout actions: reserve the exact owner receiver through every eager operand, validate before action, and retire exactly that action snapshot. Whole/per-unit move/replacement/control owners share the finite setter selector. #1134 requires a lowering-time partial-initialization stack to model every reached transfer, including loop-local `break`, while preserving enclosing constructions across an inner-loop exit. |
| `analysis-fact-consumer-sweep` | 63 | 43 | Three-plus events: automation required. #734 closed the exact/fallback selection into one shared `borrow_mut_source_indices` used by both liveness and escape consumers. Remaining open cell: EscapeCheck still carries three unshared destination/incoming region computations (`mutable_destination_storage_region`, the `AssignField` arm, the whole-`Assign` arm); consolidation into one shared authority is the next capability, with four verified fail-open probes recorded in its plan. #774 extends the rule to delegated gates: fix the reported gate by sweeping every sibling that re-derives the same producer fact. #802 adds the type-formation direction: newly admitting a field shape requires an automated sweep over existing tagged payload construction, transfer, and Drop consumers. #864 adds indexed return/`borrow mut` retention and ordinary Copy `Index`/`ElemField` provenance; both must consume complete storage generations and contained roots through one shared classifier-backed mapping. #897 adds the release-history direction: retain every historical release root across transfers, qualify roots by storage generation and exact projection, rename those identities atomically through every analysis state and snapshot, and keep partial-owner invalidation projection-specific. Parameterized owners cover terminal consume, replacement, and Drop after transfer, fresh rebound, and unaffected projected siblings. #911 adds capability discovery: a resource dependency implied only by recursive Drop must be derived from the complete slot-type graph, not only executable statements. #1127 requires emission-scoped MIR preparation to remap every producer-owned counted-loop fact with the function blocks it describes. #1128 extends that owner to every CFG rewrite that deletes, renumbers, or clones exceptional branches. #1133 requires cleanup-result forwarding to classify the complete transitive derived-pointer graph before reusing an SSA snapshot. #1187 requires the complete selected place prefix through borrowed sum payloads so disjoint struct siblings remain independent. #1310 requires every consuming source-place classifier to include tuple projections; constructor/call source tables and independent-field controls close that projection axis. |
| `memoized-input-completeness` | 3 | 3 | Three events: the parameterized eager-source owner requires persistent expression identity across sibling encoders (#1387). Promoted: a memoized step must key every semantic input it reads, including caller-seeded diagnostics and process toggles. If checked rehydration disproves a key, reject it before invalidation and make lookup/publication recheck authorization after validation so it cannot be reused or republished (#893). |
| `resource-bound-completeness` | 20 | 13 | Three-plus events: long-lived process caches require a byte-accounted retention bound and reachable refusal owner; native protocols require parameter-count, aggregate-message, per-encoding accepted-limit/rejected-next, and fixed-field accounting owners. HTTP streaming decoders additionally require a cumulative metadata-work bound plus exact-limit/rejected-next owners, and allocation ceilings must count stored capacity and simultaneously live old/new growth layouts (#798). #907 adds non-consuming plaintext/TLS EOF probes so an exact close-delimited allowance succeeds while a real next byte remains rejected and unread. #884 adds compiler resources: worker creation is bounded by outstanding work and malformed file headers are rejected before allocating or reading an untrusted tail. #893 extends the rule to loader metadata and immutable packaged-cache action/CAS inputs: parse and hash bounded ranges without whole-file buffering. #895 requires keyed unions at both watch-baseline layers, with exact 32,768-by-32,768 disjoint owners preventing quadratic fallback. #921 caps column count and replaces quadratic name validation with fixed-stack merge sorting. #923 fixes the right-index capacity formula and its representability failure before allocation. |
| `fallible-resource-lifecycle` | 12 | 10 | Three events in #895: automation shipped. Arm pathname and child cleanup immediately after acquisition, centralize retry-on-`EINTR` for interruptible reads/status operations, and give unlink cleanup its own retry owner. Every acquired descriptor, child, or pathname must have a direct failure-after-acquisition owner; #933 extends this to test subprocesses, whose unwind-safe process-group/direct kill-and-reap guard must exist before the next fallible setup step. |
| `canonical-key-encoding` | 1 | 1 | Watch; variable key fields must use one length-delimited canonical encoder rather than ad hoc separators. |
| `shared-artifact-concurrency` | 2 | 2 | Promoted: retention derived from emitted files must fail closed when emissions overlap on one path, and cache-key rejection must linearize with readers and writers through final post-validation/post-write authorization checks. Barrier-controlled owners must cover both interleavings (#893). |
| `rejected-artifact-self-healing` | 1 | 1 | Watch; a rejected writable cache blob must be removed before a later publication can treat it as reusable, including the oversized-file path. Immutable packaged artifacts remain clean misses instead. |
| `artifact-stage-ownership` | 3 | 1 | Three events in #883: automation required. A producer must claim a unique non-shareable `ArtifactStage`; failure states expose no artifact paths; only a complete result owns and lends immutable paths through their last consumer. `PL22` requires concurrent-stage and success/failure availability owners. |
| `worker-lifecycle-cleanup` | 3 | 2 | Three events: `FileCreatorGroup` immediately owns each started creator, releases its start gate and joins all on finish/Drop before fixture removal. The parameterized failed-worker/partial-setup owner is mutation-verified against detachment in both paths (#1197). every claimed task needs an unwind-safe completion guard that cancels and notifies before thread exit, the coordinator joins all workers before return or resumed unwind, and code must not temporarily replace the process-global panic hook. |
| `diagnostic-source-map-identity` | 4 | 2 | Three-plus events: automation required. Return or render diagnostics only while the exact `SourceMap` that allocated their file ids remains alive; a retry owns a distinct map. S0B current-plan reporting requires one parameterized user/synthetic-interface/non-HIR interleaving owner plus coordinate-corruption owners; imported interfaces never mint real-source anchors, and rendered line/column must be rederived from the authenticated span. |
| `performance-evidence-completeness` | 4 | 4 | Three events: measure the unaffected one-shot path before enabling a process-wide performance optimization by default, derive changed/unaffected work counts from producer-owned outcomes rather than echoing an expected unit count, and never time after enabling a process-lifetime resource probe whose bookkeeping differs between arms. O0 closes the third event mechanically by giving timing and resource measurement distinct fresh subprocess modes; the timing mode has no reset path. |
| `infallible-entrypoint-contract` | 1 | 1 | Watch; an inspection entry point documented as infallible must stay fail-closed on input no producer emits (unchecked or hand-overridden HIR). Only the explicitly fallible boundary may reject, and every production path must use that boundary. |
| `historical-workflow-source-boundary` | 1 | 1 | Watch; a workflow that checks out an older tag must not assume newly added helper scripts exist in that historical source tree. |
| `workflow-trust-provenance` | 1 | 1 | Watch; PR-controlled workflow code must execute classifiers from the trusted base, with an explicit bootstrap arm when the trusted base predates the classifier. |
| `review-checkpoint-completeness` | 1 | 1 | Watch; only a wrapper-owned cycle verdict recorded after successful reviewer exit and result validation may authorize changed-slice continuation. |
| `hot-path-scan-regression` | 2 | 2 | Check both early decisions and full scans, including a large opposite operand. |
| `native-thread-state-scope` | 1 | 1 | Watch; a constructor-scoped native thread-state guard does not cover delayed stream I/O or Drop. Establish the guard at every operation that can invoke the guarded native API, and pin read plus teardown with thread-local counter owners. |
| `failure-evidence-preservation` | 2 | 2 | Promoted: bounded live progress and failure diagnostics must survive every phase, including timed benchmark subprocesses. Preserve captured stderr and replay it before cleanup; test a late invocation after successful correctness checks as well as the first failure. |

| `inference-finalization-scope` | 1 | 1 | Watch; propagate numeric relations without defaulting unrelated enclosing components at a lambda boundary. The whole/per-unit float-inspection inference matrix covers unrelated lambdas, boundary-required captures/parameters, and unconstrained defaults. |

| `lint-gate-compliance` | 1 | 1 | The mandatory workspace Clippy gate owns compiler/library lint compliance; inspect index-only range loops before review. |

## Event log

| PR | Reviewed candidate | Priority | Root-cause key | Finding and closure |
|---|---|---|---|---|
| #1486 | `d5bfed56` | P1 | `analysis-fact-consumer-sweep` | A retyped pointer write could invalidate a reused regex validation. The region-wide writer check now covers re-entry and alias owners. |
| #1486 | `d5bfed56` | P2 | `validation-phase-completeness` | Reduce identities accepted non-integer stages. The generated-ID owner rejects invalid stage types. |
| #1486 | `d5bfed56` | P3 | `source-of-truth-drift` | The virtual-header reference pointed to the wrong section. Check the link against section 7.6. |
| #1486 | `8d5d3dff` | P2 | `validation-phase-completeness` | Parallel callable admission needed to reject borrowed physical signatures before worker reservation. The negative owner covers borrowed workers. |
| #1486 | `8d5d3dff` | P2 | `validation-phase-completeness` | Missing work weight masked a bad Reduce stage relation. The multi-invalid owner checks precedence. |
| #1486 | `8d5d3dff` | P2 | `owner-test-topology` | A stale validation fixture lost the only match. Keep a decisive match and assert a single entry initializer in the generated IR. |
| #1472 | `841ec46d` | P1 | `resource-bound-completeness` | HTTP/2 inbound traffic reset a blocked upload deadline. Keep independent stalls. The socketpair owner exercises incoming controls during actual kernel backpressure. |
| #1472 | `841ec46d` | P2 | `error-contract-identity` | nghttp2 can queue a terminal frame without rejecting the input call. Detect local protocol termination before polling for writes. Cover the malformed length and graceful peer GOAWAY together. |
| #1472 | `841ec46d` | P2 | `validation-phase-completeness` | Wire admission charged an entire TLS read past valid completion. Admit only the available prefix. The exact-limit owner crosses split or coalesced resets and a one-byte deficit. |
| #1472 | `841ec46d` | P2 | `fallible-resource-lifecycle` | TLS close_notify was discarded in the private memory BIO. Restore an owned socket BIO only when both ciphertext queues are empty. TLS 1.2 and 1.3 owners verify peer shutdown. |
| #1459 | `f403aa35` | P2 | `analysis-fact-consumer-sweep` | Rebase enum paths before every flowed selection, including borrowed arguments and nested construction. Covered by `monomorph_split_enums_certify_across_borrows_and_nested_payloads`. |
| #1459 | `f403aa35` | P2 | `producer-evidence-propagation` | Withdraw the nested Cargo layout lookup that could link a stale profile archive despite a matching source digest. |
| #1459 | `f403aa35` | P3 | `source-of-truth-drift` | Name only the indirect lane producers exercised by `vector_lanes_certify_indirect_numeric_producers` in Plan267. |
| #1428 | Plan252 initial strategy | P2 | `owner-test-topology` | The completion/join matrix named generic coverage rather than exact owners. Bind every cell to the existing concrete target/test inventory; the 27-case new promotion owner fails on the baseline, and native loop/import/callback owners close the changed boundary. |
| #1428 | `dd6cb43b` | P2 | `test-execution-boundedness` | The new loop fixture used unbounded native helpers. Wrap the entire whole/per-unit compile/link/run action in the existing owned_fixture process-group supervisor; its stalled-linker owner verifies deadline, descendant retirement and scratch cleanup. |
| #1426 | Plan250 original strategy | P1 | `source-of-truth-drift` | A proposed shared Borrow capture mode reopened the Settled by-value capture rule without the friction protocol. Replace it with an ordinary Copy HTTP request view and existing capture/lifetime checks. |
| #1426 | Plan250 original strategy | P1 | `public-surface-completeness` | The synchronous-only capture proposal did not fix the worker proof representation. The replacement view uses existing structured shared-view protection; callback and transition-overlap owners close worker lifetime and exclusive-access boundaries. |
| #1426 | Plan250 original strategy | P2 | `cross-stage-abi-exactness` | Capture-mode encoding would change versioned generated closure bytes despite the plan's no-format-change claim. Ordinary Copy captures preserve that encoding; the new view instead receives an explicit canonical type tag and encode/decode goldens. |
| #1426 | Plan250 original strategy | P2 | `source-of-truth-drift` | The actual media engine used cancel-path marker checkpoints, not callbacks. Record the real engine migration and GPU qualification as consumer-owned; provider loopback checkpoints do not claim adoption. |
| #1426 | `b58b8dc1` | P1 | `analysis-fact-consumer-sweep` | HTTP views were absent from protected Copy leaves, allowing bare/aggregate returns, calls and unused retypes to bypass producer validation. Authenticate both HTTP leaves through aggregate/call graphs and every unused Use source; parameterized pointer-compatible return/call/cast mutants close the class. |
| #1426 | `b58b8dc1` | P2 | `analysis-fact-consumer-sweep` | The storage-generation ExprKind inventory retained 364 after HttpCtxView made 365. Update the count and pin mint policy against the existing header-view policy; the independent bounded-gate rediscovery is not another review event. |
| #1419 | `db8c1d5c` | P2 | `native-stack-frame-isolation` | Inserting the inactive-payload helper took the existing inline(never) annotation from move_match. Restore the attribute on the recursive match walker and run the existing checked-HIR control-depth owner; no new fixture or semantic change is needed. |
| #1409 | Plan240 strategy | Review | `analysis-fact-consumer-sweep` | Inherited read-only access and defaults for embedded views must remain distinct and descriptor-local. Paired owned-container/view-of-container and retained writable-alias owners close both directions. |
| #1409 | Plan240 strategy | Review | `analysis-control-path-completeness` | Temporal validity must be checked at every normal publication, including mutable outputs and captured readers. Returned/output/callback observation matrices cover early and Err exits, UTF-8/codec dependencies and fresh/stale pairs. |
| #1409 | `b0ac77ac` | P1 | `analysis-fact-consumer-sweep` | Type-level callable targets omitted reassigned frozen closure environments when selecting validation dependencies. One completed-call selector serves storage and validation; direct/branch/map_err reassignment owners preserve fresh reads and reject stale ones. |
| #1409 | `b0ac77ac` | P1 | `analysis-control-path-completeness` | Out publication used a rebound local instead of the completed by-value destination. Out/map_into now update frozen backing, with current-local publication only when it still observes that backing; later-argument rebind owners distinguish old and independent replacement destinations. |
| #1409 | `b0ac77ac` | P1 | `analysis-fact-consumer-sweep` | The call-boundary type walk omitted slice/fixed aggregate carriers outside ordinary header paths. Carrier inventory owners cover parameters/results, read-only nested views, literal-backed refusal and independently writable owned storage. |
| #1409 | `b0ac77ac` | P1 | `analysis-fact-consumer-sweep` | Fresh returned/output readers depended only on pre-call mutable backing and survived later writes. Publication now retains completed and possible post-call backing; UTF-8/codec result/output owners reject stale readers while preserving fresh ones. |
| #1397 | `3e4ce59f` | P1 | `cross-stage-abi-exactness` | The outlined parallel input kernel still formed a typed inbounds GEP/load from a zero-sized heap record's null base. Materialize the unique zero-sized value directly; parameterized materialize/filter/reduce IR and native owners retain zero/positive stride twins. |
| #1398 | `91ba8299` | P2 | `analysis-fact-consumer-sweep` | An unconditional completed receiver walk treated a consumed fixed-array element field as a whole-array move, rejecting independent resource siblings. Apply header completion only to dynamic AoS/slice/SoA receivers; fixed arrays retain stable-slot selected-field availability. The existing pkg_template partial-resource owner and dynamic stale-header negatives close both sides. |
| #1394 | `c481c8f7` | P2 | `analysis-fact-consumer-sweep` | Making initialized Out slices readable left an existing exact-slice chunks mutation expecting rejection. Move Out into the positive mode matrix, retain raw/unfounded negatives, and synchronize the active backing/read distinction. The full producer owner passes; other Out negatives use non-slice types and remain rejected. |
| #1387 | `af900a80` | P1 | `memoized-input-completeness` | A temporary synthesized Expr reused a stack-address eager memo key, so sibling JSON encoders could read the first source. Direct canonical Local/Field lowering avoids transient keys. The native parameterized owner crosses record/AoS, local/field/shared sources, both encoders, equality/call arguments and whole/per-unit execution; the old candidate fails and the fix passes. |
| #1374 | `83d21e62` | P1 | `cross-stage-abi-exactness` | PathExt adopted memrchr2 but retained PureArgRead, incorrectly emitting memory(argmem: read) despite the x86 dispatch cache. Use the existing DispatchCache/Unstated record while retaining readonly and escapes[0]; synchronize the ledger/golden. The parameterized emitted-IR path-view owner distinguishes cache-backed memory from argument-only controls and rejects captures(none) for returned input views. |
| #1370 | `b999ce22` | P2 | `test-execution-boundedness` | The timestamp parser benchmark copied a shell runner with scratch cleanup but no child deadlines or group retirement. Reuse the shared native_probe supervisor; the parameterized owner crosses all nine wrappers with all three phases and timeout/leader-exit/HUP/INT/TERM, checks exact argument forwarding, descendant socket EOF and scratch removal. The original stalled-build wrapper fails the owner. |
| #1363 | `7d104d72` | Review | `source-of-truth-drift` | The diagnostic implementation removed invented cost-model causes while Plan09's example still asserted them. Update the adjacent normative example to the exact cost-only diagnostic; the ledger-to-diff extraction pass includes example output as well as prose. |
| #1360 | plan208 initial strategy | P2 | `public-surface-completeness` | The scratch promise omitted the adaptive-off option state: reusing the older direct/key baseline would allocate before comparisons for tiny inputs. Comparator scratch now stays delayed under both options; parameterized threshold allocation/free and exact-effect-trace owners pin the full option product. |
| #1359 | plan207 initial matrix | P2 | `analysis-fact-consumer-sweep` | Admitting independent record task results also needs TaskGet region, completed storage and borrowed-source facts detached from the group/captures. The shared task-result classifier guards all three producers; group-tail/early-return, fixed-array and replaced-capture execution owners close the independence promise while invalid wait/origin controls remain rejected. |
| #1359 | `7b3850ba` | P2 | `validation-phase-completeness` | Legacy HeapAlloc accepted Task(Struct) and reached scalar sizing before rejecting forged MIR. Preflight now rejects that producer and lowering only accepts Box. The seventh parameterized task metadata mutation replaces SpawnTask with HeapAlloc while retaining Task(Struct); BoxClone already rejects Task. |
| #1357 | `89266920` | P1 | `validation-phase-completeness` | A bounds-success block dominating the read does not prove its retained guard branch executed. The shared guard validator now requires the canonical branch block itself to dominate the action. Parameterized outer/inner retained-branch bypass controls cross used/discarded results; every mutation rejects before LLVM. |


| PR | Reviewed candidate | Severity | Root-cause key | Finding |
|---:|---|---|---|---|
| #1351 | Plan202 strategy | P1 | `ownership-allocation-owner` | A failed union payload was cleaned through the default tag before the selected tag was published, so overlapping arms could interpret borrowed text as an owned array. Resolve the selected tag first, clean the selected descriptor on failure, then zero complete storage. The parameterized native/source owner crosses variant order and direct/record/AoS placement; restoring the old decoder signals in the isolated child. |
| #1351 | Plan202 strategy | P2 | `ownership-allocation-owner` | Published union cleanup handled direct array arms but skipped array owners nested in record arms on trailing/sibling failure. Delegate to the recursive descriptor cleanup. Restoring the old function leaves 16 requested bytes in the parameterized owner before explicit cleanup. |
| #1352 | plan203 initial strategy | P2 | `owner-test-topology` | Bind every closure row to exact module/test owners before implementation. The standalone string root now names native grammar/cleanup, checked-HIR, MIR producer, source lifecycle/replay and refusal owners; their parameterized cases close the promised publication and lifetime boundaries. |
| #1280 | `b0c4f4de` | P2 | `test-global-state-isolation` | Builder-length owners reached predictable TempProject pre-removal through legacy helpers. The shared owned_fixture acquires a parent-owned ArtifactStage, uses direct compiler APIs and child-scoped TMPDIR, and retains scratch until native descendants retire. |
| #1280 | `b0c4f4de` | P2 | `test-execution-boundedness` | Compile/link/run and cache owners still reached unbounded native waits, including cc --version. The shared exact-test process-group guard bounds the whole callback; an actually stalled production linker proves socket closure, direct-child reap and scratch retirement. |
| #1261 | plan137 strategy | P1 | `cross-stage-abi-exactness` | SysV tail padding in an align(16) raw record consumed an extra INTEGER register and shifted following arguments. Classification now omits padding-only classes while preserving full argument/result scratch; parameterized Raw/integer/float class, scratch and pressure owners plus native C round trips close the class. |
| #1253 | `a5966417` | P2 | `test-global-state-isolation` | New resource transfer owners reached predictable TempProject deletion and unbounded child execution through legacy helpers. Both new owners now use an exclusive ArtifactStage, direct compiler APIs, file-backed output, and an immediately armed child guard with one bounded work/cleanup deadline. |
| #1246 | plan 124 strategy | P2 | `native-api-version-boundary` | Native zstd builds can accept pre-1.0 frames outside the current-format contract. Pin ordinary/skippable magic at every frame boundary and retain independently valid legacy negative controls. |
| #718 | `bc9b245c` | P1 | `producer-evidence-propagation` | Thread checked snapshots into driver metadata. |
| #718 | `bc9b245c` | P2 | `public-surface-completeness` | Expose explicit-path file constructors. |
| #718 | `bc9b245c` | P2 | `sql-scanner-lexical-closure` | Keep PostgreSQL escape strings opaque to placeholder scanning. |
| #718 | `bc9b245c` | P2 | `sql-scanner-lexical-closure` | Classify the statement after a CTE. |
| #720 | `37e7fd88` | P1 | `cross-stage-abi-exactness` | Pin every execution-header field offset. |
| #720 | `37e7fd88` | P1 | `cross-stage-abi-exactness` | Define the binder context ABI before indirect calls. |
| #720 | `37e7fd88` | P1 | `validation-phase-completeness` | Validate result-column identities before ordinal decoding. |
| #720 | `37e7fd88` | P1 | `operation-matrix-completeness` | Cover PostgreSQL command-result semantics. |
| #720 | `37e7fd88` | P1 | `error-contract-identity` | Keep query IDs on `ContractError` only. |
| #720 | `37e7fd88` | P2 | `ownership-allocation-owner` | Permit allocations for owned contract errors. |
| #720 | `37e7fd88` | P2 | `native-api-version-boundary` | Define native timeout-conversion boundaries. |
| #720 | `5806b6e3` | P1 | `cross-stage-abi-exactness` | Define the row-validation callback ABI. |
| #720 | `5806b6e3` | P1 | `cross-stage-abi-exactness` | Define the mandatory QueryMeta thunk signature. |
| #720 | `5806b6e3` | P2 | `validation-phase-completeness` | Specify deterministic multi-invalid precedence. |
| #720 | `5806b6e3` | P2 | `native-api-version-boundary` | Pin PostgreSQL client encoding to UTF-8. |
| #720 | `92be487e` | P1 | `validation-phase-completeness` | Validate the header before constructing option errors. |
| #720 | `92be487e` | P2 | `ownership-allocation-owner` | Assign a runtime owner for static descriptor options. |
| #720 | `92be487e` | P2 | `native-api-version-boundary` | Honor libpq's two-second timeout floor. |
| #720 | `92be487e` | P2 | `native-api-version-boundary` | Define the post-connect encoding error. |
| #720 | `92be487e` | P2 | `ownership-allocation-owner` | Propagate QueryMeta thunk ownership across plans. |
| #720 | `93fab8a3` | P2 | `validation-phase-completeness` | Define cardinality-versus-decode precedence. |
| #720 | `93fab8a3` | P2 | `validation-phase-completeness` | Check connection status before encoding. |
| #720 | `93fab8a3` | P2 | `source-of-truth-drift` | Remove stale Q1 materializer-thunk obligations. |
| #720 | `45c87df8` | P2 | `native-link-order-closure` | Preserve `-lcrypto` after dependent static libraries. |
| #720 | `45c87df8` | P2 | `owner-test-topology` | Retain the whole-program execution owner. |
| #720 | `78427656` | P2 | `native-link-order-closure` | Preserve libraries following the libpq closure. |
| #720 | `e524e96a` | P2 | `native-link-order-closure` | Preserve suffix libraries before closure prerequisites. |
| #720 | `40fdeec9` | P1 | `test-global-state-isolation` | Do not mutate process-global environment from parallel tests. |
| #720 | `56272b85` | P2 | `test-entry-abi-exactness` | Return `Result` from the argv-based test entry. |
| #723 | `8a66fbf2` | P1 | `sql-scanner-lexical-closure` | Ignore token-free tails after the final SQLite statement. |
| #723 | `8a66fbf2` | P1 | `mutation-noop-idempotency` | Avoid rewriting unchanged SQLite history. |
| #724 | `2f18d6ca` | P2 | `validation-phase-completeness` | Reject poisoned execution targets before QueryMeta materialization. |
| #726 | `7a4a8094` | P2 | `native-evidence-applicability` | Leave PostgreSQL sort/null fields absent for non-B-tree index methods. |
| #726 | `7a4a8094` | P2 | `public-surface-completeness` | Seal cross-module catalog adapters behind the package's internal boundary. |
| #726 | `7a4a8094` | P2 | `validation-phase-completeness` | Check native metadata driver restriction before complete live-state validity. |
| #727 | `3c4de7a8` | P1 | `operation-matrix-completeness` | Reject PostgreSQL's implicit rollback on commit (check the command tag, not only the status). |
| #727 | `3c4de7a8` | P2 | `validation-phase-completeness` | Run SQLite static validation before lease acquisition and native prepare. |
| #727 | `3c4de7a8` | P2 | `operation-matrix-completeness` | Map SQLite's unsupported-shape sentinel like the PostgreSQL path already does. |
| #727 | `3c4de7a8` | P2 | `validation-phase-completeness` | Validate the v3 tail-reserved field in every duplicated header validator. |
| #734 | `709feeba` | P1 | `source-of-truth-drift` | Reconcile exact direct retention with L6's all-argument conservative rule before implementation. |
| #734 | `709feeba` | P2 | `operation-matrix-completeness` | Cover both partial-NULL child directions and their precedence in the segmented contract. |
| #734 | `709feeba` | P2 | `source-of-truth-drift` | Scope one-execution counting to post-stream-formation, separating pre-send and send-failure counts. |
| #734 | `6912e79b` | P1 | `analysis-control-path-completeness` | Collect mutable destinations on transparent `?` and return edges after the child call effect. |
| #734 | `6912e79b` | P1 | `analysis-control-path-completeness` | Apply call effects only after all eager arguments complete, snapshotting facts at that point. |
| #734 | `6912e79b` | P1 | `analysis-control-path-completeness` | Snapshot all source and destination regions before any multi-destination update. |
| #734 | `6912e79b` | P2 | `analysis-control-path-completeness` | Route unary transparent-spine calls through the same atomic direct-call transition. |
| #734 | `1c5167ae` | P1 | `analysis-fact-consumer-sweep` | Distinguish owned-storage roots from contained roots in the retention summary. |
| #734 | `1c5167ae` | P1 | `analysis-fact-consumer-sweep` | Keep mutable `resource_ref` peers rooted in their common owner for alias checks. |
| #734 | `c84bb3d4` | P1 | `analysis-fact-consumer-sweep` | Preserve the typed storage edge through escape-flow region selection. |
| #734 | `c84bb3d4` | P1 | `analysis-fact-consumer-sweep` | Expand unavailable-call fallbacks to both contained and storage edges in one shared operation. |
| #739 | `334775fe` | P1 | `ownership-allocation-owner` | Reject owned strings until fixed-array element Drop exists. |
| #757 | `89aed25b` | P2 | `memoized-input-completeness` | Include the caller-seeded diagnostic sink because sema reads it when deciding descriptor discovery. |
| #757 | `89aed25b` | P2 | `resource-bound-completeness` | Replace the entry-count cap with byte-accounted memo retention and a reachable refusal path. |
| #757 | `89aed25b` | P3 | `canonical-key-encoding` | Encode environment-toggle key fields through the canonical length-delimited field encoder. |
| #757 | `89aed25b` | P3 | `shared-artifact-concurrency` | Skip object retention when two emissions overlap on the same output path. |
| #757 | `89aed25b` | P3 | `owner-test-topology` | Add direct discriminating owners for the three previously paper-only closure cells. |
| #757 | `89aed25b` | P3 | `source-of-truth-drift` | Align memo hit/miss counter documentation with the implemented accounting semantics. |
| #757 | `89aed25b` | P3 | `performance-evidence-completeness` | Measure cold one-shot CLI overhead before keeping the memo enabled by default. |
| #768 | `3c892f01` | P2 | `analysis-control-path-completeness` | Collapse the hand-written borrow-mode kind list into one authority gating both the dispatch and the eager-worklist filter. |
| #768 | `3c892f01` | P2 | `owner-test-topology` | Cover the five borrow-transparent scope kinds and give the bound cells a witness that discriminates against the pre-fix compiler. |
| #757 | `89aed25b` | P3 | `source-of-truth-drift` | Scope the test environment-lock safety comment to the isolation it actually proves. |
| #770 | `4667cc8f` | P2 | `operation-matrix-completeness` | Retain failed rows state when clean-terminal synchronization or blocking restoration fails. |
| #770 | `4667cc8f` | P2 | `validation-phase-completeness` | Validate batch fixed-layout representability before advancing the native stream. |
| #770 | `4667cc8f` | P2 | `historical-workflow-source-boundary` | Keep libpq setup/version fallback available when rebuilding a tag that predates the new helper scripts. |
| #771 | `1187713` | P2 | `source-of-truth-drift` | Update the completed PostgreSQL delivery boundaries in the live handoff table. |
| #772 | `1f89ddd` | P1 | `ownership-allocation-owner` | Give present-empty Binary bytea a non-null zero-length transport sentinel. |
| #772 | `1f89ddd` | P1 | `cross-stage-abi-exactness` | Specify the complete normalized format-plan ABI and ownership boundary. |
| #772 | `1f89ddd` | P2 | `error-contract-identity` | Define exact binary failure records and multi-invalid precedence. |
| #772 | `88971d8` | P1 | `cross-stage-abi-exactness` | Retain producer-owned parameter-count evidence in prepared statement v4. |
| #772 | `88971d8` | P1 | `validation-phase-completeness` | Put complete prepared-header validation before option lookup that depends on it. |
| #772 | `9bd0f1e` | P1 | `validation-phase-completeness` | Validate result-generation metadata before zero-row and cardinality handling. |
| #772 | `9bd0f1e` | P1 | `operation-matrix-completeness` | Cross PostgreSQL parameter plans independently with result format. |
| #772 | `2922c73` | P1 | `cross-stage-abi-exactness` | Define canonical SQLite zero bytes in the shared context ABI. |
| #772 | `2922c73` | P1 | `source-of-truth-drift` | Include compiler-private interface hashes and importer dependency keys in cache invalidation. |
| #772 | `2922c73` | P2 | `validation-phase-completeness` | Make metadata validation precede second-row cardinality. |
| #772 | `2922c73` | P2 | `resource-bound-completeness` | Pin each selected encoding's accepted maximum and rejected next length. |
| #772 | `3b380d2` | P2 | `resource-bound-completeness` | Bound the complete PostgreSQL Bind message, not only individual values. |
| #772 | `3b380d2` | P2 | `resource-bound-completeness` | Cap PostgreSQL parameter counts at the protocol Int16 limit. |
| #772 | `7191131` | P2 | `validation-phase-completeness` | Keep direct parameter measurement behind the execution lease. |
| #772 | `7191131` | P2 | `validation-phase-completeness` | Choose one static-validation and full-vector installation order. |
| #772 | `8f282e9` | P2 | `resource-bound-completeness` | Account for libpq's fixed one-entry result-format field in every Bind budget. |
| #773 | `857b9489` | P1 | `validation-phase-completeness` | Validate descriptor-v6 count-thunk shape, value agreement, and the protocol parameter limit before LLVM construction. |
| #773 | `857b9489` | P1 | `ownership-allocation-owner` | Reject normalized PostgreSQL format plans whose HIR allocation and use provenance is not the exact compiler-owned shape. |
| #773 | `857b9489` | P2 | `source-of-truth-drift` | Update the runtime ABI ledgers from the stale 5/288 inventory to the shipped 13/296 base entries. |
| #776 | `3da5488c` | P1 | `operation-matrix-completeness` | Prove driver-native transaction idleness before returning every wrapper-idle pooled connection. |
| #776 | `3da5488c` | P2 | `source-of-truth-drift` | Reconcile pooled transaction Drop with the earlier direct-connection close-only rule. |
| #776 | `3da5488c` | P2 | `source-of-truth-drift` | Record the exact fixed-capacity non-waiting pool contract in Settled. |
| #774 | `a23f5a98` | P1 | `infallible-entrypoint-contract` | Keep the infallible `lower_to_mir*` inspection surface fail-closed; only the fallible boundary may reject. |
| #774 | `a23f5a98` | P2 | `source-of-truth-drift` | `orderable_body_ty` was narrower than sema's `Bound::Ord`; both now call `align_sema::ord_body_ty`. |
| #774 | `a23f5a98` | P2 | `analysis-fact-consumer-sweep` | Sweep the other seven delegated gates rather than fixing only the reported one. |
| #774 | `a23f5a98` | P2 | `error-contract-identity` | `LoweringRejected` must name the refusing validation pass and function. |
| #774 | `a23f5a98` | P2 | `owner-test-topology` | Add negative owners proving a delegated gate still refuses a genuinely different type. |
| #786 | `efd6edaa` | P1 | `analysis-control-path-completeness` | Newly admitted unbound and value-carrying `String` clone receivers must use borrow-owned lowering and the eager-child filter, not ordinary lowering. |
| #786 | `efd6edaa` | P2 | `source-of-truth-drift` | Synchronize the exact `StrClone` expression row with the new producer-delegation row. |
| #798 | `abc363c` | P1 | `validation-phase-completeness` | Validate exact response-head wire syntax before admitting chunked framing or body suppression. |
| #798 | `abc363c` | P1 | `resource-bound-completeness` | Add a cumulative chunk-framing byte bound with exact-limit and rejected-next owners. |
| #798 | `abc363c` | P2 | `resource-bound-completeness` | Define an implementable capacity ceiling that counts transient old/new accumulator allocations. |
| #798 | `4349bcb` | P2 | `source-of-truth-drift` | Synchronize the accepted Request 4 design with the mandatory align-llm lifecycle register and summary. |
| #800 | `c725ea4` | P2 | `validation-phase-completeness` | Reject recognizable malformed response heads and chunk prefixes before issuing another blocking transport read. |
| #800 | `c725ea4` | P2 | `hot-path-scan-regression` | Keep response-head delimiter discovery on the existing `memchr` bulk-search path. |
| #802 | `b07d199` | P2 | `owner-test-topology` | Pin the exact C6 consumer field graph instead of permitting representative record fixtures. |
| #802 | `b07d199` | P2 | `analysis-fact-consumer-sweep` | Cover existing Option, Result, and user-sum ownership paths made reachable by direct `array<string>` record fields. |
| #864 | `05426c6c` | P1 | `analysis-fact-consumer-sweep` | Apply exact/fallback mutable-destination retention to views derived from indexed borrowed elements. |
| #864 | `05426c6c` | P1 | `analysis-control-path-completeness` | Reserve the array root before evaluating an index that can invalidate it. |
| #864 | `05426c6c` | P2 | `operation-matrix-completeness` | Cover imported and function-value indexed-borrow calls beside direct calls. |
| #864 | `05426c6c` | P2 | `source-of-truth-drift` | Keep bounds-failure semantics in MIR and make LLVM pure guarded-pointer lowering. |
| #864 | `2cd4cf94` | P1 | `analysis-control-path-completeness` | Preserve the indexed root through every later eager argument to the call action. |
| #864 | `05177850` | P1 | `analysis-control-path-completeness` | A terminating index or later argument must form no guard, descriptor, pointer, or call action. |
| #864 | `05177850` | P1 | `analysis-fact-consumer-sweep` | Preserve complete region owners for ordinary Copy `Index`/`ElemField` through array-bearing projections. |
| #864 | `98f24dc1` | P1 | `owner-test-topology` | Sweep slice-bearing and every other admitted region-bearing Copy-record projection, not only `str`. |
| #864 | `98f24dc1` | P2 | `owner-test-topology` | Mutate every `BorrowedElementBase.owner_fact` vector and record field, including stale flow facts. |
| #866 | `7f1a33dc` | P2 | `validation-phase-completeness` | Complete root grammar validation before inspecting or allocating the relative view. |
| #866 | `7f1a33dc` | P2 | `operation-matrix-completeness` | Define and own every same-final open/create timing and pre-existing-entry outcome. |
| #870 | `649e63f0` | P1 | `test-execution-boundedness` | Removing the Result fuzz quarantine left generated child execution unbounded; add a local deadline and direct kill/reap owner. |
| #876 | `9efdd7bd` | P2 | `owner-test-topology` | Match each returned cleanup SSA id to the exact drop-flag store instead of accepting any boolean SSA value. |
| #881 | `4b47ba7f` | P1 | `workflow-trust-provenance` | Run the PostgreSQL scope classifier from the trusted base rather than the PR-controlled workflow copy. |
| #881 | `4b47ba7f` | P2 | `owner-test-topology` | Keep shared `tests/common*` infrastructure inside database-owner scope. |
| #881 | `4b47ba7f` | P2 | `operation-matrix-completeness` | Verify an exact merged PR before treating a two-parent main commit as a protected merge. |
| #882 | `0e5f2ea5` | P1 | `owner-test-topology` | Classify every transitive shared database binary-runner dependency. |
| #883 | `b1340918` | P2 | `artifact-stage-ownership` | Keep the object stage alive through linking and make its owner explicit. |
| #883 | `b1340918` | P2 | `worker-lifecycle-cleanup` | Define cancellation, notification, and joining when a codegen worker panics. |
| #883 | `b1340918` | P2 | `owner-test-topology` | Add field-complete parity owners for the refactored package and per-unit walk projections. |
| #883 | `a64baf8d` | P1 | `artifact-stage-ownership` | Prevent concurrent callers from sharing deterministic object paths and poisoning cache publication. |
| #883 | `a64baf8d` | P2 | `artifact-stage-ownership` | Expose object paths only from a complete result whose owning stage keeps them valid. |
| #883 | `06c57578` | P2 | `diagnostic-source-map-identity` | Render each retry attempt's diagnostics against the `SourceMap` that allocated their file ids. |
| #883 | `06c57578` | P2 | `source-of-truth-drift` | Reconcile the one-attempt stale result with the CLI-owned single retry contract. |
| #883 | `06c57578` | P2 | `validation-phase-completeness` | Totally order stage, PGO, key, stale-entry, target, codegen, and link failures. |
| #883 | `06c57578` | P2 | `worker-lifecycle-cleanup` | Do not use caught panics as ordered diagnostics without accounting for the process-global panic hook. |
| #883 | `64e49de2` | P2 | `validation-phase-completeness` | Keep valid-magic malformed PGO rejection on cache-miss libLLVM codegen, not shallow setup validation. |
| #884 | `f14e4e81` | P1 | `resource-bound-completeness` | Cap fallible pipeline worker creation by outstanding work instead of eagerly spawning `jobs - 1` threads. |
| #884 | `f14e4e81` | P2 | `resource-bound-completeness` | Reject a malformed PGO header before allocating or reading the snapshot tail. |
| #884 | `f14e4e81` | P2 | `performance-evidence-completeness` | Derive both revisions' frontend/codegen counts from actual cold-cache outcomes instead of echoing the corpus unit count. |
| #893 | `ba9f229a` | P1 | `producer-evidence-propagation` | Bind the LLVM build identity to loader-owned metadata for the mapped image, not a replaceable pathname. |
| #893 | `ba9f229a` | P1 | `resource-bound-completeness` | Parse bounded LLVM image ranges instead of reading the whole native library. |
| #893 | `ba9f229a` | P2 | `error-contract-identity` | Treat unavailable immutable packaged blobs as clean cache misses. |
| #893 | `93e4a617` | P1 | `source-of-truth-drift` | Include SQLite development files in the Debian release-package dependency closure. |
| #893 | `93e4a617` | P2 | `resource-bound-completeness` | Bound and stream immutable packaged-cache action and CAS reads. |
| #893 | `426daa9e` | P1 | `memoized-input-completeness` | Revoke and never republish a frontend key whose checked HIR proves the key incomplete. |
| #893 | `426daa9e` | P2 | `rejected-artifact-self-healing` | Remove an oversized rejected writable CAS blob before later publication. |
| #893 | `426daa9e` | P2 | `validation-phase-completeness` | Report loaded-LLVM identity mismatch before target mismatch. |
| #893 | `fdfd2086` | P1 | `shared-artifact-concurrency` | Recheck key rejection after cache action and CAS validation so a concurrent reader cannot return a revoked value. |
| #895 | `ff6f4735` | P1 | `validation-phase-completeness` | Observe lexical static-input paths before canonicalization can omit or redirect their identity. |
| #895 | `ff6f4735` | P2 | `error-contract-identity` | Preserve arbitrary-byte raw entry paths through observed builds. |
| #895 | `ff6f4735` | P2 | `producer-evidence-propagation` | Require a rearm hash and the final graph to identify the same opened inode. |
| #895 | `ff6f4735` | P2 | `operation-matrix-completeness` | Remove EOF child streams from the poll set instead of spinning on `POLLHUP`. |
| #895 | `8f85f1d7` | P1 | `validation-phase-completeness` | Preserve filesystem classification independently of semantic static-file errors. |
| #895 | `8f85f1d7` | P2 | `error-contract-identity` | Encode watch diagnostic paths exactly once. |
| #895 | `8f85f1d7` | P2 | `operation-matrix-completeness` | Suppress retry-only warning echoes as the one-shot retry path does. |
| #895 | `8f85f1d7` | P2 | `operation-matrix-completeness` | Preserve frontend cache labels and summaries in watch output. |
| #895 | `8f85f1d7` | P2 | `operation-matrix-completeness` | Emit the PGO instrumentation destination in watch mode. |
| #895 | `8f85f1d7` | P2 | `fallible-resource-lifecycle` | Arm probe-path cleanup before a post-create `fstat` can fail. |
| #895 | `8f85f1d7` | P2 | `resource-bound-completeness` | Use a keyed union when retaining successful inputs after a failed revision. |
| #895 | `1f3d8a46` | P1 | `producer-evidence-propagation` | Record one identical stable checked-metadata observation per attempt. |
| #895 | `1f3d8a46` | P2 | `error-contract-identity` | Encode imported and static-input diagnostic paths without lossy display rendering. |
| #895 | `1f3d8a46` | P2 | `producer-evidence-propagation` | Include the observed graph root in opened-identity checks. |
| #895 | `1f3d8a46` | P2 | `operation-matrix-completeness` | Reject value-bearing spellings of the valueless `--watch` flag. |
| #895 | `1f3d8a46` | P2 | `fallible-resource-lifecycle` | Retry interrupted child-status and pipe-drain operations. |
| #895 | `1f3d8a46` | P2 | `fallible-resource-lifecycle` | Retry interrupted probe unlinks before abandoning owned cleanup. |
| #895 | `1f3d8a46` | P2 | `error-contract-identity` | Report the complete output path in probe identity errors. |
| #895 | `0262a877` | P2 | `validation-phase-completeness` | Open supported static inputs nonblocking before descriptor-level file-type validation. |
| #895 | `0262a877` | P2 | `resource-bound-completeness` | Index failed-input paths before retaining a disjoint prior baseline. |
| #896 | `879b33cb` | P1 | `review-checkpoint-completeness` | Require a wrapper-completed ancestor cycle before narrowing a continuation review to changed slices. |
| #897 | `e2cbaea8` | P1 | `analysis-fact-consumer-sweep` | Preserve every historical release root across owner transfers. |
| #897 | `e2cbaea8` | P2 | `analysis-fact-consumer-sweep` | Preserve exact projection paths when invalidating release roots. |
| #897 | `d51de4fc` | P2 | `analysis-fact-consumer-sweep` | Qualify historical release roots by storage generation so old consumption cannot poison a rebound local. |
| #897 | `d51de4fc` | P2 | `analysis-fact-consumer-sweep` | Keep partial-owner invalidation projection-specific so an ended field cannot poison a live sibling. |
| #898 | `c7ae6fa3` | P1 | `producer-evidence-propagation` | Reuse cached graph-wide string reachability during descriptor encoding instead of recomputing it per root. |
| #906 | `a6a88f8b` | P1 | `native-thread-state-scope` | Guard streamed TLS reads and TLS teardown at the delayed operation site, not only while constructing the stream. |
| #906 | `a6a88f8b` | P2 | `operation-matrix-completeness` | Reject shared-borrow receivers for the state-advancing raw stream cursor while retaining shared status and header getters. |
| #907 | `e38f54d3` | P2 | `public-surface-completeness` | Register bare and qualified borrowing builtin nominals plus their required source import so public SSE-event signatures survive per-unit reconstruction. |
| #907 | `e38f54d3` | P2 | `resource-bound-completeness` | Distinguish exact close-delimited EOF from a real rejected-next payload byte without consuming it, over plaintext and TLS. |
| #909 | `63f70517` | P1 | `owner-test-topology` | Give every forbidden asymmetric-key carrier a negative ownership owner. |
| #909 | `63f70517` | P1 | `cross-stage-abi-exactness` | Fix null and zero-length behavior for every byte view crossing the native boundary. |
| #909 | `63f70517` | P1 | `native-evidence-applicability` | Name the provider operation and evidence that closes each private-key constant-time promise. |
| #909 | `63f70517` | P2 | `error-contract-identity` | Keep malformed signature encoding distinct from a cryptographically invalid signature. |
| #909 | `63f70517` | P2 | `public-surface-completeness` | Reconcile bare key aliases with the nominal import model. |
| #909 | `63f70517` | P2 | `source-of-truth-drift` | Remove the first stale HTTP implementation-status statement adjacent to the new crypto design. |
| #909 | `0b9b469d` | P1 | `producer-evidence-propagation` | Derive provider provenance from the fetched cryptographic implementation rather than ambient configuration. |
| #909 | `0b9b469d` | P1 | `validation-phase-completeness` | Validate the encoded Ed25519 point rather than treating provider acceptance as proof. |
| #909 | `0b9b469d` | P2 | `source-of-truth-drift` | Remove the remaining two stale HTTP tail statements. |
| #909 | `d4b193a6` | P1 | `ownership-allocation-owner` | Assign one cleanse owner to decoded private-key DER on every exit. |
| #909 | `d4b193a6` | P2 | `validation-phase-completeness` | Reject relabeled legacy private-key DER admitted by the automatic decoder. |
| #909 | `d4b193a6` | P2 | `error-contract-identity` | Partition private-key decoder failures into deterministic, non-overlapping classes. |
| #909 | `1fc9cd3a` | P2 | `error-contract-identity` | Make provider return values and error-queue states select disjoint verification outcomes. |
| #910 | `792a5a00` | P2 | `failure-evidence-preservation` | Retain bounded live progress and replay partial binary logs before interrupt cleanup. |
| #910 | `792a5a00` | P2 | `operation-matrix-completeness` | Carry terse/verbose output semantics through the required preflight entrypoint. |
| #911 | `51efd215` | P2 | `error-contract-identity` | Keep internal OpenSSL setup, encoding, and ECDSA-conversion failures opaque even when their error queues resemble rejected input. |
| #911 | `51efd215` | P2 | `analysis-fact-consumer-sweep` | Discover Crypto capability from recursively dropped key-bearing slot types, including functions whose bodies contain no explicit crypto call. |
| #921 | `bf67aa9c` | P1 | `cross-stage-abi-exactness` | Do not require an aligned wire base that the encoder's existing `Vec<u8>`-backed `buffer` cannot guarantee. |
| #921 | `bf67aa9c` | P2 | `resource-bound-completeness` | Cap admitted columns and use fixed-stack merge sorting instead of an allocation-free quadratic duplicate-name scan over u32 columns. |
| #921 | `c019a11b` | P2 | `source-of-truth-drift` | Remove the stale direct-slice rationale after numeric projections became opaque alignment-independent views. |
| #921 | `6455826f` | P2 | `cross-stage-abi-exactness` | Read row and column counts from the envelope header rather than nonexistent fields in the fixed batch scalar. |
| #921 | `6455826f` | P2 | `ownership-allocation-owner` | Bind the finished Move buffer before taking the `.bytes()` view used by the decoder round trip. |
| #922 | `d956c7b7` | P2 | `public-surface-completeness` | Restrict `codec.open` source admission to its exact `slice<u8>` signature. |
| #922 | `d956c7b7` | P2 | `operation-matrix-completeness` | Diagnose every recognized codec method used on the wrong codec receiver type. |
| #922 | `d956c7b7` | P2 | `validation-phase-completeness` | Validate the complete packed name topology before any name-content check. |
| #922 | `d956c7b7` | P2 | `validation-phase-completeness` | Validate encoder names before column-count, row-length, and value checks. |
| #923 | `84e248af` | P1 | `operation-matrix-completeness` | Route every direct and indirect public join target through one ordinary wrapper and exact private bridge. |
| #923 | `84e248af` | P2 | `resource-bound-completeness` | Define the right-index capacity/byte representability failure and its package error. |
| #923 | `84e248af` | P2 | `source-of-truth-drift` | Distinguish allocation-free empty output from transient right-index scratch allocation. |
| #923 | `145a4e19` | P2 | `source-of-truth-drift` | Reconcile Settled, design status, ledgers, roadmap, and HANDOFF to one accepted state. |
| #923 | `145a4e19` | P2 | `error-contract-identity` | Reject a noncanonical vendored wrapper/bridge before body evaluation instead of permitting placeholder abort. |
| #923 | `145a4e19` | P2 | `source-of-truth-drift` | Separate target-independent successful membership/order from target-dependent representability failure. |
| #925 | `706d1e1f` | P1 | `validation-phase-completeness` | Reject raw-C0 strings and leading-zero integers before the lenient shared JSON parser. |
| #925 | `706d1e1f` | P2 | `source-of-truth-drift` | Record module-wide capability and libcrypto retention instead of per-used-body linking. |
| #925 | `706d1e1f` | P2 | `error-contract-identity` | Separate malformed authenticated-header `Invalid` from valid-header policy `Denied`. |
| #925 | `706d1e1f` | P2 | `ownership-allocation-owner` | Preserve recoverable Argon output-reserve `Code(0)` separately from package-owned hard OOM. |
| #925 | `706d1e1f` | P2 | `source-of-truth-drift` | Reconcile the candidate, Settled, roadmap, and handoff states to one accepted design. |
| #925 | `c3834520` | P2 | `error-contract-identity` | Preserve derive rejection as `Invalid` instead of widening the output-reserve `Code(0)` correction. |
| #930 | `45a5cea8` | P1 | `fallible-resource-lifecycle` | Check nonblocking installation and blocking restoration, close a failed candidate, and never publish a socket whose blocking mode was not checked-restored. |
| #930 | `45a5cea8` | P2 | `native-api-version-boundary` | Use monotonic start-plus-budget arithmetic and exact ceil ns-to-ms/us conversions while preserving each consumer's terminal-event precedence. |
| #930 | `45a5cea8` | P2 | `operation-matrix-completeness` | Attempt usable resolver entries in order, return the first success or last attempted failure, and do not restart address iteration after selected-connection timeout failure. |
| #930 | `45a5cea8` | P2 | `cross-stage-abi-exactness` | Decode the exact native status/count/view products with checked widths and abort every impossible ABI combination. |
| #930 | `45a5cea8` | P2 | `validation-phase-completeness` | Validate the timeout row's null pointer before its inclusive range and fd access, then pin every receive/send partial-state outcome. |
| #930 | `45a5cea8` | P2 | `validation-phase-completeness` | Frame bounded RESP Simple Error bytes and same-read trailing data before UTF-8 classification. |
| #930 | `45a5cea8` | P2 | `ownership-allocation-owner` | Represent empty GET and Server strings canonically as `{null, 0}` and allocate only nonempty results. |
| #930 | `45a5cea8` | P2 | `owner-test-topology` | Add discriminating SIGPIPE install/retry/overlap/Drop owners across every transitive writer route. |
| #930 | `45a5cea8` | P2 | `cross-stage-abi-exactness` | Recognize the physical timeout symbol for ABI compatibility, collision, and reachability without adding a language operation. |
| #930 | `45a5cea8` | P2 | `public-surface-completeness` | Serialize and independently mutate all six public resource-interface fields, including the exact generated Drop thunk and ABI fingerprint. |
| #930 | `45a5cea8` | P2 | `source-of-truth-drift` | Reconcile frontend, object, dependency-interface, and final-link cache identity for source, private-body, public-interface, no-op, and revert edits. |
| #930 | `45a5cea8` | P3 | `source-of-truth-drift` | Keep the implemented vendorable-package inventory at four until `pkg.kv` source ships. |
| #930 | `f300756f` | P1 | `cross-stage-abi-exactness` | Classify reader count before raw-view inspection and validate raw pointer/length before constructing a typed slice. |
| #930 | `f300756f` | P2 | `ownership-allocation-owner` | Require an exclusive live timeout caller with zero derived shells, retire and free it after option failure, and permit retry only after validation rejection. |
| #930 | `f300756f` | P2 | `error-contract-identity` | Partition resolver name/no-data failures from other symbolic EAI failures before iteration, with no output or socket attempt. |
| #930 | `f300756f` | P2 | `validation-phase-completeness` | Forbid CR or LF inside a Simple Error payload, reserve CRLF as the sole terminator, and fix cap-versus-framing precedence. |
| #930 | `978e2d45` | P3 | `source-of-truth-drift` | Synchronize the timeout overlap and post-failure forbidden-action list plus exactly-one-free rule across every source and summary. |
| #930 | `978e2d45` | P3 | `error-contract-identity` | Keep malformed private resource records out of `Closed` and abort before native I/O or untrusted pointer access. |
| #930 | `7148d441` | P2 | `ownership-allocation-owner` | Reject timeout configuration while any direct, moved, buffered, or logger-retained derived shell remains live, and require Drop before reconfiguration. |
| #930 | `70ddb527` | P3 | `ownership-allocation-owner` | Walk the complete active recursive Drop graph for connection-derived shell retainers, including struct, `Option`/`Result`, sum, and fixed retaining-struct-array carriers. |
| #930 | `pre-1e3d48cf acceptance worktree` | P3 | `source-of-truth-drift` | Separate impossible-native abort-before-parse/publication/ownership guarantees from malformed-private-record abort-before-native-I/O/untrusted-pointer guarantees. |
| #931 | `cb543de4` | P3 | `operation-matrix-completeness` | Rearm a live pooled TLS descriptor from one positive timeout to another before the existing zero-clear owner. |
| #931 | `cb543de4` | P3 | `source-of-truth-drift` | Update adjacent fcntl documentation to name the current helpers and shared TCP/capture scope. |
| #933 | `7f6ffd05` | P2 | `test-execution-boundedness` | Arm one post-spawn deadline and use it for bounded EINTR-aware pipe setup and child polling in every owner suite. |
| #933 | `7f6ffd05` | P2 | `fallible-resource-lifecycle` | Put every spawned test child under an unwind-safe process-group/direct kill-and-reap guard before later fallible setup. |
| #933 | `7f6ffd05` | P2 | `test-global-state-isolation` | Atomically acquire one private temporary directory, keep every lifecycle artifact below it, and remove only that owned directory. |
| #933 | `7f6ffd05` | P3 | `source-of-truth-drift` | Distinguish supported locally used Static noncapturing function values in fields/arrays from deferred returned or capturing escapes. |
| #937 | `8c45057d` | P2 | `owner-test-topology` | Give each source seam rewrite its own before/after assertion so one successful rewrite cannot hide failure of another operation-identifying rewrite. |
| #939 | `5ec84ffe` | P1 | `analysis-fact-consumer-sweep` | Preserve the complete nested fixed-array resource move path instead of truncating the projected owner. |
| #939 | `5ec84ffe` | P1 | `cross-stage-abi-exactness` | Validate raw aliases before forming Rust references or slices at every template runtime boundary. |
| #939 | `5ec84ffe` | P1 | `public-surface-completeness` | Import `pkg.template` through prebuilt roots as well as source-backed compilation. |
| #939 | `5ec84ffe` | P2 | `validation-phase-completeness` | Reject a nonzero-capacity template buffer with a zero logical length before publication. |
| #939 | `5ec84ffe` | P2 | `validation-phase-completeness` | Preflight forged `NullElemField` checked-HIR before any runtime or LLVM consumer can observe it. |
| #939 | `5ec84ffe` | P2 | `public-surface-completeness` | Pin canonical wrapper signatures and modes through HIR, MIR, interface serialization, and imported reconstruction. |
| #939 | `a3e248f4` | P2 | `validation-phase-completeness` | Require each canonical wrapper body to contain exactly one matching public operation. |
| #939 | `a3e248f4` | P2 | `operation-matrix-completeness` | Clear element-field move facts when replacing an entire fixed-array element. |
| #939 | `a3e248f4` | P3 | `owner-test-topology` | Observe template shell allocation and free directly in the runtime owner. |
| #958 | `11787d96` | P1 | `diagnostic-source-map-identity` | Authenticate current-plan anchors against their producing source and keep imported interface monomorphs source-less. |
| #958 | `11787d96` | P2 | `analysis-control-path-completeness` | Emit no selector record when source, stage, or terminal formation terminates before the decision is consumed. |
| #958 | `11787d96` | P2 | `operation-matrix-completeness` | Include `sort` and `sort_by_key` in the materializing-terminal donation inventory. |
| #958 | `11787d96` | P2 | `operation-matrix-completeness` | Give present and absent source records one total deterministic order. |
| #958 | `11787d96` | P2 | `source-of-truth-drift` | Include process-lifetime worker availability in the bounded-runtime `par_map` explanation. |
| #958 | `11787d96` | P2 | `validation-phase-completeness` | Validate every plan record before warnings, LLVM setup, or codegen and pin multi-invalid precedence. |
| #958 | `6ffbba25` | P2 | `diagnostic-source-map-identity` | Represent interleaved non-HIR SourceMap entries instead of misclassifying them as user or interface source. |
| #958 | `6ffbba25` | P2 | `public-surface-completeness` | Preserve the exact decision explanation in source-less verbose records. |
| #958 | `6ffbba25` | P2 | `diagnostic-source-map-identity` | Validate rendered line and column against the authenticated source span. |
| #960 | `d456cd00` | P2 | `owner-test-topology` | Do not claim the reduced equation owner reproduces the old oscillation when only the end-to-end borrowed-reader fixture discriminates the pre-fix compiler. |
| #960 | `d456cd00` | P2 | `owner-test-topology` | Retain per-unit rejection for the shorter-lived borrowed-view case beside the whole-program owner. |
| #962 | `1d0d33b9` | P2 | `cross-stage-abi-exactness` | Canonically zero the fallible owned-string output before rejecting an overlapping input/output slot. |
| #962 | `1d0d33b9` | P2 | `error-contract-identity` | Map absent or repeatedly truncated macOS temporary-root discovery to one stable semantic error instead of stale `errno`. |
| #962 | `1d0d33b9` | P2 | `owner-test-topology` | Directly own random, allocation, collision, type, error, race, and cleanup failure cells promised by the private-temp matrix. |
| #962 | `1d0d33b9` | P2 | `source-of-truth-drift` | Reconcile every current runtime ABI count and exact symbol table after activating the two private-temp rows. |
| #965 | `2bb9b0be` | P1 | `cross-stage-abi-exactness` | Own the A39/A46 opaque-source safety contract instead of passing a short physical base under the old `count * in_stride` precondition. |
| #965 | `2bb9b0be` | P2 | `ownership-allocation-owner` | Release a fresh virtual-source hidden owner when a post-width capture terminates before the synchronous call. |
| #965 | `2bb9b0be` | P2 | `source-of-truth-drift` | Replace the stale current-plan matrix row that still permitted deleted post-hoc chunks-reason mutation. |
| #965 | `6ca71315` | P2 | `performance-evidence-completeness` | Isolate timing from the process-lifetime requested-live probe so instrumentation cannot create the measured win. |
| #967 | `313d2024` | P2 | `producer-evidence-propagation` | Select emitted virtual-source MIR from the authoritative chunks plan rather than a separate boolean/syntax branch with a reporting-only assertion. |
| #967 | `313d2024` | P2 | `performance-evidence-completeness` | Link timing against the production runtime: an inactive allocation probe still pays asymmetric mutex/atomic overhead. |
| #967 | `313d2024` | P3 | `owner-test-topology` | Close fresh/bound/arena/static/returned source ownership and termination with actual runtime alloc/free witnesses instead of counting arbitrary MIR Drop statements. |
| #972 | `pre-1b247b87 plan` | Plan | `validation-phase-completeness` | Narrow Copy-place admission to validated BorrowedPlace descriptors rather than also accepting unproved indexed/fixed descriptors. |
| #972 | `pre-1b247b87 plan` | Plan | `analysis-fact-consumer-sweep` | Read the complete slot worklist after parameter entry so later callable stores cannot bypass certification. |
| #972 | `1b247b87` | P2 | `analysis-fact-consumer-sweep` | Preserve Copy-place provenance dependencies rather than injecting a Shared seed into an ungrounded call/slot cycle; parameterized seeded/unseeded and callable-store owners discriminate the fixes. |
| #973 | `pre-9bc27283 plan` | P2 | `validation-phase-completeness` | Preserve the original compiler prefix for CC validation so PGO stripping cannot hide a missing value or parse the program suffix. |
| #973 | `9bc27283` | P2 | `owner-test-topology` | Check standalone benchmark manifests when migrating a shared link API; the root workspace check omits those separate packages. |
| #973 | `9bc27283` | P2 | `validation-phase-completeness` | Keep the program suffix separate through verb-specific parsers; fmt/emit-LLVM must not consume flags after the delimiter. A parameterized no-side-effect owner sweeps all non-running verbs. |
| #982 | `pre-93692cd3 plan` | P2 | `owner-test-topology` | Cover indexed shared helpers over admitted handle-record array types, and explicitly defer nonempty construction that the language still rejects. |
| #982 | `pre-93692cd3 plan` | P2 | `owner-test-topology` | Pin derived byte-view mutation and imported, retained, and indirect returned-view owner substitution rather than only direct receiver execution. |
| #982 | `93692cd3` | P1 | `analysis-fact-consumer-sweep` | Mixed inline-handle and slice-header aggregates must retain the complete owner through both analyses; header provenance alone loses buffer/writer ownership. Parameterized mixed/unmixed returned and retained view owners discriminate the fix. |
| #982 | `c62a37c5` | P1 | `analysis-fact-consumer-sweep` | Selected mixed aggregate fields require opaque owner roots even when the selected type has headers. The reopened selected-place matrix pins nested replacement rejection and independently backed sibling-view survival. |
| #983 | `pre-7183ca6a plan` | P2 | `source-of-truth-drift` | Describe mutable-retention roots as the exact transition-sensitive analysis record: adding a destination-self root can select an unchanged transition and is not an arbitrary conservative overapproximation. Conditional replacement/backing and unchanged-owner controls pin the distinction. |
| #985 | `cc2d8712` | P2 | `analysis-fact-consumer-sweep` | Out parameter headers require explicit MIR initialization; an implicit slot seed hid missing and self-cyclic prologue stores. The parameterized producer owner rejects both forms at publication, emission, and ThinLTO boundaries. |
| #991 | `pre-6d19788c plan` | P2 | `analysis-control-path-completeness` | Accepted breaks are not proof of reachability: disconnect completed returns and canonically diverging expressions before collecting loop results; nested and both-diverging branch owners pin the boundary. |
| #991 | `pre-6d19788c lattice plan` | Plan | `analysis-fact-consumer-sweep` | Preserve shorter retained-source lifetime in the generation directory before joins discard it, independently from longer destination lifetime; the same-generation Caller/Frame/Arena owner covers both join orders. |
| #991 | `6d19788c` | P1 | `analysis-control-path-completeness` | Preserve the bypass of a short-circuit RHS that diverges. Shared conditional CFG construction and a parameterized both-operator owner cover return, break, abort, infinite/nested RHS, conditional writes and safe caller-backed controls. |
| #994 | `pre-47782cd1 plan` | P1 | `validation-phase-completeness` | Isolate the trusted Cargo metadata parser from checkout/caller Python module injection before reading TOML. Python `-I` plus hostile cwd/PYTHONPATH controls close the preimplementation finding. |
| #997 | `0d03915a` | P2 | `source-of-truth-drift` | Preserve the existing shared client/stream loan when defining package helper authority; network helpers stay shared and configuration stays exclusive. |
| #997 | `0d03915a` | P2 | `source-of-truth-drift` | Explicitly retain the general bound-owner value-carrying if restriction instead of promising an HTTP-only widening. |
| #998 | `9aa655a7` | P2 | `analysis-fact-consumer-sweep` | Preserve HTTP owner leaves inside mixed header-bearing aggregates across return and direct/imported/indirect calls. The parameterized mixed-carrier producer owner distinguishes borrowed and owned twins. |
| #998 | `9aa655a7` | P2 | `source-of-truth-drift` | BorrowMut whole-owner replacement follows the existing Drop-before-store contract; a package-specific ban contradicted the authoritative replacement rule. |
| #998 | `9aa655a7` | P2 | `source-of-truth-drift` | Update the unit-cache canonical schema golden with the interface version transition; compiler and fixture must encode the same reviewed version. |
| #998 | `561b6265` | P2 | `analysis-fact-consumer-sweep` | Reject foreign native output producers before generic or specialized fallback can certify an HTTP owner leaf. The owner sweeps all four owner types and nested decoder projections. |

| #1005 | `7553f567` | P2 | `owner-test-topology` | Activate requested-live accounting before allocation and require a positive initial delta in both if/else native owners; omitted-reset negative control now fails both. |

| #1008 | `pre-c7134c3c plan` | P1 | `operation-matrix-completeness` | A borrowed receiver path must account for slot-backed literals separately from generic expression values; fixed Len reuses guarded initialization and partial-owned-prefix cleanup, with native literal/return/? owners. |
| #1008 | `c7134c3c` | P2 | `validation-phase-completeness` | Retaining a new receiver type must preserve source literal placement at shared scope/control/statement validators; 18 scalar/struct mutations reject free literals at every MIR entrypoint while direct materialization remains valid. |

| #1013 | plan 44 | P2 | `analysis-control-path-completeness` | Reserve the slice header generation through every later eager argument separately from backing-root lifetime; owner `move_record_slices::source_generation_and_retention`. |
| #1013 | plan 44 | P2 | `operation-matrix-completeness` | Keep non-indexed materializing consumers under their existing payload classifier when admitting Move slices; owner `move_record_slices` forbidden-consumer cases. |
| #1013 | `5d21a77a` | P2 | `ownership-allocation-owner` | Preserve the complete nested index-field path without loading an intermediate Move record; complete-path MIR and nested field owners close the reopened axis. |
| #1013 | `355434e7` | P2 | `validation-phase-completeness` | Reject SoA intermediate fields before inline GEP lowering, including scalar leaves outside ownership demand; `inline_struct_path_ty` and parameterized `move_slice_mir_gate` cover fixed/dynamic/slice roots. |

| #1016 | `353141c0` | P2 | `public-surface-completeness` | Reconstruct all six reserved Copy process nominals through imported interfaces; the parameterized imported-signature owner covers the complete family. |
| #1016 | `353141c0` | P2 | `error-contract-identity` | Treat Darwin proc_listpids zero as failure; classify its captured native errno, with zero errno becoming Invalid. |
| #1016 | `353141c0` | P2 | `operation-matrix-completeness` | Skip vanished Linux process candidates for both stat open and read ESRCH; injection owns the read-after-open race. |
| #1016 | `353141c0` | P2 | `cross-stage-abi-exactness` | Keep RuntimeKey ALL sorted; the independent declaration golden checks the complete ordered inventory. |
| #1016 | `353141c0` | P2 | `validation-phase-completeness` | Apply local-receiver admission only to the receiver, allowing valid shared writer fields as other arguments. |
| #1016 | `353141c0` | P2 | `validation-phase-completeness` | Reject empty cwd before any descriptor acquisition or child creation; the phase counter remains zero. |

| #1022 | `c25c0a55` | P1 | `analysis-fact-consumer-sweep` | Preserve selected element readonly origins across fixed-array to slice/range conversion; parameterized conversion and materialization owners retain readonly/owned twins. |
| #1022 | `c25c0a55` | P2 | `analysis-fact-consumer-sweep` | Exclude unrelated source origins from reduce/scan callback results while retaining the empty-reduce initial alternative; accumulator matrix owners distinguish source and initial storage. |

| #1024 | `3dfea156` | P2 | `owner-test-topology` | Exercise unavailable-native refusal through exported self/relative access, not only the errno mapper. The isolated native-call seam asserts exact Error, zero output, query count and descriptor cleanup; refusal-to-false and omitted-Drop mutations both fail the owner. |

| #1025 | `e71e7660` | P2 | `owner-test-topology` | Anchor source-shape checks at the actual test module and require positive witnesses inside the inspected implementation. An earlier test-only import truncated the negative scan; restoring that delimiter now fails the owner. |

| #1028 | `8dfc592d` | P2 | `owner-test-topology` | Canonicalize native directory fixture roots after arming cleanup: macOS temp paths and symlinked TMPDIR cannot pass a no-follow directory API unchanged. The shared fixture constructor and whole/per-unit/ThinLTO owner run under symlinked TMPDIR discriminate the fix. |

| #1033 | `c5ea00ec` | P2 | `validation-phase-completeness` | Record initializer normalization must preserve the guarded fixed-array literal materialization path. Parameterized scalar/record fixed-array success and early-exit owners close the literal-placement sibling class. |

| #1035 | initial native buffer plan | P1 | `operation-matrix-completeness` | A Pure shared buffer getter must support parallel readers; obtaining an exclusive Vec borrow inside it is invalid. The cached writable-pointer strategy preserves shared calls, with native concurrent-getter and whole/per-unit captured-slice owners. |
| #1035 | `5464e198` | P2 | `validation-phase-completeness` | Check an SSE producer's returned length against the output allocation before creating the test's initialized byte slice. A checked prefix precedes raw slice formation, so an oversized publication fails the owner without out-of-bounds reference construction. |

| #1038 | `fdea5365` | P2 | `source-of-truth-drift` | Generalizing byte validation to UTF-8 and codec kinds must also update adjacent return-to-bytes prose. `StrBytes` removes both validation-only observations while preserving lifetime, cursor and read-only roots; the ledger-to-diff pass covers the complete filtering contract. |

| #1039 | `cabc4475` | P2 | `validation-phase-completeness` | A new fixed-array Copy borrowing path must validate the receiver expression shape before calling the slot resolver. The public HIR gate does not replace the internal malformed-continuation guard; a parameterized forged-receiver owner requires termination before bounds, indexing or calls. |

| #1056 | `b747af9f` | P2 | `inference-finalization-scope` | Entering a lambda must not default unrelated pending float-to-bits relations. Separate propagation from finalization and concretize only the boundary-required components; `float_inspection_inference_and_receiver_matrix` retains whole/per-unit later-f32/u32 and capture/parameter/default controls. |

| #1127 | `6d46c7ae` | P2 | `analysis-fact-consumer-sweep` | Remap producer-owned counted-loop block identities through emission-scoped byte preparation; `g3_extent_survives_byte_preparation` owns the exposed-reader path. |
| #1127 | `6d46c7ae` | P2 | `operation-matrix-completeness` | Preserve `no-provable-guard` for loops with neither a movable guard nor a body-derived exit; the guardless absence owner distinguishes useful G3 rotation from pointless versioning. |
| #1127 | `6d46c7ae` | P2 | `validation-phase-completeness` | Validate public counted-extent view and length types before declaring `llvm.assume` or converting LLVM values; `malformed_counted_extent_types_are_errors_not_panics` covers both mutations. |
| #1128 | `cef6f34f` | P1 | `analysis-fact-consumer-sweep` | Preserve exceptional-edge records through every CFG rewrite that deletes, renumbers, or clones their source branches; direct drop-flag-remap and loop-versioning owners close both missed transformations. |
| #1128 | `cef6f34f` | P1 | `owner-test-topology` | Keep element and range guard cast-count expectations tied to their produced operand sets; the full loop-facts owner catches swapped exact counts. |
| #1129 | `d6f7c596` | P1 | `cross-stage-abi-exactness` | Canonicalize a fast-path boolean from LLVM `i1` into a full `i8` memory byte before byte-oriented consumers can observe the slot; the IR shape and JSON byte-reader owners close the representation boundary. |
| #1133 | `301867e6` | P1 | `analysis-control-path-completeness` | Keep tagged-result storage live after splitting one aggregate load into discriminator-first selected-arm payload loads. |
| #1133 | `301867e6` | P1 | `analysis-fact-consumer-sweep` | Refuse cleanup-result destination forwarding when any transitive GEP/cast alias writes or escapes, preserving the original SSA snapshot. |
| #1134 | `e71a395f` | P1 | `analysis-control-path-completeness` | Drop only the partial fields formed inside the exited loop on `break`, and preserve an enclosing construction whose field expression is that loop. |
| #1135 | `07eeada8` | P2 | `source-of-truth-drift` | Reconcile the Settled `match` decision itself with the numeric and exact-string value domains instead of appending a contradictory implementation slice. |
| #1135 | `07eeada8` | P2 | `source-of-truth-drift` | Extend plan 19's authoritative checked-HIR `MatchArm` record with the new string discriminator and its domain invariants. |
| #1135 | `07eeada8` | P2 | `error-contract-identity` | Let parser-owned half-open `..` recovery suppress sema's string-range diagnostic so one malformed pattern produces one ordered error. |
| #1136 | `26fbecac` | P1 | `validation-phase-completeness` | Require an exactly-once text SSA definition that dominates `StrMatch` before LLVM can consume cached or handcrafted MIR. |

| #1179 | `3a759e05` | P1 | `analysis-fact-consumer-sweep` | Distinct caller record-field paths did not prove disjoint backing: a view field could alias an owned array sibling during truncate. The owner now requires authenticated owned generations before excluding their shared root. |
| #1179 | `e03e822a` | P1 | `analysis-fact-consumer-sweep` | Excluding an owned header's release root also erased contained `str` borrows from that same caller root. The owner now separates release from recursively contained dependencies and rejects direct/nested view uses after truncation. |
| #1187 | `7c11ed0e` | P2 | `analysis-fact-consumer-sweep` | Preserve the leading struct-field prefix of a borrowed sum payload's view place. `borrowed_sum_view_snapshot_keeps_disjoint_fields` rejects sibling conflation while retaining same-header invalidation. |

| #1194 | initial builder parameter plan | P2 | `analysis-control-path-completeness` | Shared append admission must follow the returned builder through transparent block and selected receivers. The parameterized shared/owned receiver owner closes the bypass. |
| #1194 | initial builder parameter plan | P2 | `source-of-truth-drift` | Preserve existing exclusive whole-owner replacement and distinguish function-type annotations from function-value formation. The placement matrix pins both boundaries. |
| #1194 | `ad554c27` | P1 | `analysis-fact-consumer-sweep` | Stack-header escape classification must consume every borrowed-place Operand root at the boxed call boundary. The shared/exclusive text/array header owner rejects the missed forms and isolated native replacement exercises Drop. |
| #1194 | `ad554c27` | P1 | `analysis-control-path-completeness` | A header-free text builder still needs a completed receiver snapshot before eager arguments can replace, finish, or move it. The five-method receiver/invalidation owner sweeps the completion frontier. |

| #1195 | initial checked-integer plan | P2 | `cross-stage-abi-exactness` | Keep the native output write unannotated under the existing V4 registry, which permits only curated Read parameters. The registry effect owner closes the rejected Write metadata strategy. |
| #1195 | `8cc9fb71` | P2 | `source-of-truth-drift` | Update every runtime-key cardinality owner when adding the checked integer key. The exact-count unit owner now expects 449; author gate failures in the HIR counts are tracked separately from independent findings. |
| #1196 | `8ba0daca` | P2 | `test-global-state-isolation` | File constructor fixtures must acquire exclusive private directory ownership before creating, truncating or removing paths. Native/driver collision and symlink owners preserve pre-existing markers, and RAII guards own every acquired handle. |

| #1197 | initial exclusive-file plan | P2 | `owner-test-topology` | Ambient umask 022 concealed accidental 0666 creation mode. Child-scoped 000/077 owners assert exact 0644/0600; the 0666 mutation fails the named owner. |
| #1197 | `14e040c2` | P2 | `worker-lifecycle-cleanup` | A first worker panic detached remaining creators before fixture cleanup. `FileCreatorGroup` joins every started thread on finish and partial-setup Drop; both detachment mutations fail the failed-worker/delayed-peer owner. |

| #1198 | initial file-sync plan | P2 | `owner-test-topology` | Bind the new writer sync operation to borrowed nested/Option/Result projection, parent-cleanup and dependent-lifetime owners instead of relying on flush-only coverage. |
| #1198 | `f1202705` | P2 | `source-of-truth-drift` | Place the exact sync decision in Settled rather than the historical Open offset-I/O item; the focused section-order and single-occurrence check closes the drift. |
| #1198 | `f1202705` | P2 | `owner-test-topology` | Each sync and fixture-path rewrite has independent before/after assertions, and counted cleanup checks the formed WriterSync count. All four omitted rewrites fail their named owners before compilation. |

| #1199 | initial buffer-capacity plan | P2 | `operation-matrix-completeness` | Enumerate growing line reads and returned-vector buffers beside bounded fills. Exact native capacity queries own terminated/unterminated lines, EOF/error retention and allocator-spare independence. |
| #1200 | corrected source-generation plan | P2 | `source-of-truth-drift` | Distinguish heap/arena result-spine provenance from retained borrowed content lifetimes and conservative source loans in adjacent English/ja Regions prose. The mandatory ledger extraction and parameterized source-spine invalidation owner close the boundary. |

| #1203 | plan 90 design | P2 | `operation-matrix-completeness` | Finite accept does not bound controller replies; every success/error/rejection reply must use the configured stream-write budget. The reference stalled-reader owner is required in capability C1. |
| #1203 | plan 90 design | P2 | `resource-bound-completeness` | Artifact publication checks do not cap worker output or account for unlinked live downloads. The reference uses a parent-owned capped sink and charges staging/published/retired-but-open storage; oversized-output and live-retirement owners are required in C1. |
| #1203 | plan 90 design | P3 | `operation-matrix-completeness` | Positive stream budgets must preserve the no-I/O HTTP/1.0 finish case. The H2 clock/state owner must retain close-only success without creating a budget. |

| #1204 | H1 committed implementation | P3 | `source-of-truth-drift` | The adjacent send comment still claimed complete-buffer copying after the borrowed vectored writer replaced it. Read adjacent resource/transport prose against the actual writer; the authoritative extraction pass owns this semantic consistency check. |

| #1205 | `08870745` | P1 | `analysis-control-path-completeness` | A native timeout setter loaded its receiver before scalar-argument completion without reserving its owner. Exact receiver reservation and retirement are shared by both HTTP timeout setters; whole/per-unit move, replacement and control-path owners discriminate the dangling-owner defect. |
| #1205 | `08870745` | P3 | `source-of-truth-drift` | Close the setter signature spans in both authoritative specification views. The ledger-to-prose pass includes adjacent formatting and signature boundaries. |
| #1205 | `08870745` | P3 | `fallible-resource-lifecycle` | Arm the stalled-reader native stream guard before fallible socket setup, so assertion unwind closes the raw fd. |

| #1206 | scoped listener-mode design | P2 | `native-evidence-applicability` | Darwin F_SETFL can change file flags without changing socket-effective SS_NBIO. Failed transitions retain Unknown mode; checked recovery reasserts the actual operation before every read/accept, including configured zero. Native mode-failure owners discriminate the old bit-only inference. |
| #1206 | `09d8fa8f` | P2 | `operation-matrix-completeness` | Ready accept may return unexpired EAGAIN. The shared HTTP error classifier repolls without poisoning the listener; positive and latched-zero healthy-request controls discriminate the old fatal branch. |

| #1207 | `a1bb862b` | P2 | `operation-matrix-completeness` | Applied grants must replay under retirement/stop, and ambiguous grants must retain their charge until actual observer join. Parameterized lease-state and native lost/malformed-ack owners close the exact-id authority matrix. |
| #1207 | `a1bb862b` | P2 | `operation-matrix-completeness` | A late expected rejection after SSE commitment must close only that request, preserving its listener. The committed-stream retirement owner checks another request on the same observer port. |
| #1207 | `a1bb862b` | P2 | `validation-phase-completeness` | All public/private listener routes must preserve grammar, method and epoch/lookup error precedence. One dispatch gate and parameterized multi-invalid native requests close the route family. |
| #1207 | `a1bb862b` | P3 | `fallible-resource-lifecycle` | Killing a fixture server group misses setsid descendants. The dedicated test subreaper owns adopted children through pidfds and reap; forced-server-death qualification closes the abnormal cleanup path. |
| #1209 | `89c0f442` | P3 | `source-of-truth-drift` | Maximum-depth prose rejected the admitted boundary. The existing parameterized depth owner admits an empty child at depth one and rejects it at depth zero; the mandatory ledger-to-diff pass must map that exact boundary to its prose. |

| #1211 | initial argument-admission plan | P3 | `source-of-truth-drift` | A one-line diagnostic promise contradicted verbatim newline-bearing tokens. The exact plan now promises one diagnostic with a terminating newline, and the parameterized real CLI owner asserts residual and stage tokens containing newlines. |

| #1212 | initial test-control closure plan | P2 | `operation-matrix-completeness` | Control EOF must be crossed with an acknowledged still-live child; EOF cannot prove termination or bypass the row deadline. The real C-driver sleeping-exec owner preserves evidence and verifies timeout plus terminal cleanup. |
| #1212 | expanded group-cleanup plan | P2 | `error-contract-identity` | Deferred group-signal errors must remain after terminal-loop wait/poll errors and before later cleanup errors. The parameterized cleanup selection owner pins the complete earlier/signal/later precedence. |

| #1216 | initial buffered-copy plan | P2 | `operation-matrix-completeness` | Cross eligible reader reuse with exact-capacity buffered success, overflow failure and prefilled-flush failure. The parameterized native parity owner compares native status, logical/physical reader cursor, next bytes and writer post-error state against the portable pump. |

| #1217 | `20c47369` | P2 | `owner-test-topology` | Negative binary-digest cases require the expected normal exit and exact standard error report; a nonzero exit alone accepted the wrong error or a signal abort. The cap-to-Invalid mutation fails the parameterized CLI owner. |
| #1218 | `4f6437a8` | P2 | `operation-matrix-completeness` | Keep the canonical RuntimeKey inventory alphabetical when adding sibling operations; the existing sorted/unique/complete owner is included in the focused bundle and the adjacent golden/effect rows follow the same order. |

| #1219 | initial plan 102 | P2 | `operation-matrix-completeness` | Distinguish nonempty EOF-tail success from zero-result EOF clearing and preserve accumulated body across ordinary refills. The independent split oracle closes every refill/terminator/EOF state. |
| #1219 | initial plan 102 | P2 | `owner-test-topology` | Pointer/capacity/allocator observations alone cannot distinguish a rejected copy into oversized reserved slack. Initialized backing sentinels through fresh current provenance fail an append-before-check mutation. |
| #1219 | `4d05dcaf` | P2 | `test-global-state-isolation` | All changed full-cap, exact-CRLF, split and growth fixtures must reuse exclusive FileFixtureDir ownership and immediately armed ReaderTestHandle/BufferTestHandle guards. Existing collision/symlink owners prove failed acquisition never owns an occupied entry. |
| #1220 | `1be09ea0` | P2 | `error-contract-identity` | Distinguish explicit SSE body/output caps (Code(-1)) from source-work overflow (Invalid), with same-byte body-cap precedence, in the example ledger and both guide mirrors. Existing exact/rejected-next native owner discriminates all categories. |
| #1227 | `0c19af0c` | P2 | `test-global-state-isolation` | Trace new owner calls through legacy helpers: Layout did not prevent predictable TempProject deletion or unbounded Command::output. The PostgreSQL float owner now uses one exclusive ArtifactStage for both frontend checks and execution, with immediate guarded child ownership and one bounded work/cleanup deadline. |
| #1239 | `16fb910a` | P2 | `test-global-state-isolation` | A thread-local allocation counter still observes allocations made by a process-global requested-live probe. Run the CLI allocation owner in a bounded exact-filter child with that probe inactive; concurrent existing probe owners cannot contaminate the measurement. |
| #1482 | `f4184e7e` | P2 | `error-contract-identity` | Sharing the field walk changed the empty DropField diagnostic. Keep operation-specific text on every error. The existing malformed_partial_field_drop_paths_are_diagnosed owner checks all invalid paths. |
| #1482 | `f4184e7e` | P2 | `validation-phase-completeness` | Checking only Option-producing cases let a changed operation supply a scalar to a tag test. integer_option_projection_rejects_malformed_types also mutates the predicate kind, arithmetic mode and tag input. |
| #1483 | `090e0f1c` | P2 | `owner-test-topology` | The reverse merge added a third static comparator site. Sweep structural counts as well as executable traces. comparator_sort_uses_shared_storage_and_calls requires the same captured value at insertion and both merge sites in both compilation modes. |

The rows above are the reviews whose logs are reachable from this checkout's
`.git/`. Capabilities produced in agent worktrees (#777 and later, other than
#786) keep their logs with those worktrees; their finding sets are unrecorded
here and belong to their owning sessions to reconcile.

## Rejected claims

Do not increase counts for rejected review claims. Add a short row only when a
claim is likely to recur and the durable explanation will save future review
time. The historical PR #232 `wyhash` final-mix claim remains the canonical
example: it was checked against the reference and rejected.

- #1038: the codec sink admission claim cited an earlier failing author log. The
  reviewed `fdea5365` fixture already used a mutable owned-array alias chain;
  rerunning its same/disjoint matrix passed. Final assertions explicitly reject
  unknown-origin and process writable-buffer admission diagnostics. Historical
  reproduction logs do not establish the reviewed commit's behavior.

### PR #1042

- `operation-matrix-completeness` (P1 design): any/all byte-chunk folds must preserve full evaluation instead of short-circuiting. Terminal evaluation owners close the matrix.
- `cross-stage-abi-exactness` (P2 implementation): fixed byte storage must validate the actual LLVM put width, not trust forged MIR scalar metadata. Backend malformed-MIR width controls close the class.

| #1043 | `0e4468b8` | P1 | `analysis-control-path-completeness` | Prove the exact admitting branch arm dominates both read and increment; successor-node dominance loses comparison provenance when arms coincide or rejoin. Ge/Lt bypass mutations fail on the reviewed compiler and retain the reached trap after correction. |

| #1242 | `ef93efed` | P2 | `test-global-state-isolation` | New environment owner calls reached legacy TempProject helpers that removed predictable paths before acquisition. Both whole/per-unit paths now use one exclusively acquired ArtifactStage and direct compiler APIs; existing collision/symlink acquisition owners remain the structural guard. Trace fixture helpers transitively before selecting them. |

| #1244 | `plan122` | P2 | `owner-test-topology` | An abort-only HTML admission owner did not distinguish validation before allocation. Isolated next-allocation failpoints now require the admission diagnostic for every invalid input, with a valid-input OOM control proving the witness active. |

| #1255 | `87e62d61` | P3 | `source-of-truth-drift` | Author-identified and independently verified: HANDOFF still deferred owned string keys after plan 134 admitted them. Update adjacent historical status to distinguish keys from Move elements; the mandatory ledger-to-prose extraction pass owns semantic status consistency. |

| #1256 | `dd8d040a` | P2 | `fallible-resource-lifecycle` | Explicit child guards missed transitive linker and version-probe waits. One parent-owned bounded process group now contains the complete compile/link/run phase; an actually stalled cc probe proves descendant socket closure, direct-child reap and stage removal. |
| #1256 | `dd8d040a` | P3 | `source-of-truth-drift` | Updating current ABI totals also changed an explicitly historical inventory. Restore its original arithmetic and audit every numeric hunk; actual feature/export owners pin current totals while the mandatory semantic extraction pass distinguishes historical rows. |

| #1257 | `ce760eb9` | P2 | `fallible-resource-lifecycle` | A benchmark retired its process group only while the direct leader was live, leaking descendants after leader exit. Always retire the owned group; actual fork/socket owners cross open/closed inherited pipes, verify descendant EOF and direct-child reap, and fail with the original guard. |
| #1257 | `ce760eb9` | P3 | `source-of-truth-drift` | A purported missing historical event was already recorded earlier in the ledger. Remove the duplicate and derive both event and unique-PR counts from all matching rows rather than the recent tail. |

| #1263 | `1971a716` | P2 | `test-global-state-isolation` | A new native ABI matrix overwrote the parent probe.o before a later existing probe linked it. Give each ABI matrix its own subdirectory inside the exclusive ArtifactStage; root-object/source preservation assertions and the complete native sequence close the interaction. Removing sibling isolation fails with overwrote probe.o. |

| #1278 | `83346a87 plan` | P2 | `test-global-state-isolation` | Legacy scratch and subprocess helpers do not confer exclusive acquisition or deadlines. The new SIGPIPE owners use exclusive ArtifactStage, child-scoped TMPDIR and immediately armed bounded guards; inherited-mask and parent-state observations preserve isolation. |
| #1278 | `83346a87 plan` | P2 | `owner-test-topology` | A passing test reaches final-summary cleanup too late to witness terminal failure-report stage retirement. Separate failing-report and passing-summary cases; omitting terminal stage removal fails the former before fixture Drop. |
| #1278 | `ee655401` | P2 | `test-execution-boundedness` | A legacy availability helper ran unbounded cc --version before the new guard. Use static backend admission and put actual compiler work under one deadline; stalled C-driver and separately grouped row controls require numeric observation, bounded retirement and PID absence. |
| #1278 | `ee655401` | P2 | `fallible-resource-lifecycle` | Killing only the CLI group misses its separately grouped generated row. Order inner/outer deadlines and preserve the live runner for bounded graceful retirement before hard cleanup; stalled-row owner-timeout control proves the row is gone before fixture removal. |

| #1285 | `852aad76` | P2 | `source-of-truth-drift` | Moving retained-path grammar admission before its private copy left the old validate/copy/parse order in plan34 and the runtime ABI ledger. Enumerate every normative order record before editing, including older operation plans; the mandatory semantic extraction pass checks that inventory against the changed implementation and allocation owner. |

| #1286 | `bad2b481` | P2 | `test-global-state-isolation` | A short socket stage created in a killable worker escaped its surviving supervisor's cleanup. One parent-owned exclusive stage now contains every artifact and endpoint; compilation and rows have separate deadlines, and final stage absence is asserted. |
| #1286 | `bad2b481` | P2 | `fallible-resource-lifecycle` | Immediately killing the generated caller prevented its runtime from retiring a separately grouped native fixture. Preserve the native timeout window and observe descendant EOF before artifact removal; the live-cleanup owner fails when graceful retirement is omitted, while compiler groups remain pinned through signalling and reap. |

| #1292 | `929d45b8` | P2 | `test-global-state-isolation` | New CSV owner calls reached legacy TempProject's predictable path and pre-acquisition removal. Both new owners now use direct compiler APIs below the parent-owned exclusive stage from owned_fixture::run; generated sources, objects, executables and inputs share that ownership. Existing acquisition collision/symlink controls remain the structural proof. |
| #1292 | `929d45b8` | P2 | `test-execution-boundedness` | Compilation and native linking ran outside the new application child deadline. The reused owned_fixture supervisor now bounds the entire compile/link/run action; generated children inherit its process group. Its stalled-linker negative owner proves descendant retirement before scratch removal. |

| #1294 | `8f83c614` | P2 | `test-execution-boundedness` | The CSV benchmark left build, link and probe children without deadlines or process-group retirement. One supervisor now owns each phase through timeout, interruption, leader exit and reaping before scratch cleanup. The parameterized actual-process owner proves descendant socket EOF for all three phases and HUP/INT/TERM. The same lifecycle is reused for the existing UTF-8 and escaped-decode probes. |

| #1297 | `8fa7d299` | P1 | `analysis-fact-consumer-sweep` | Distinct inline generations do not prove disjoint backing between an aggregate and a descendant fixed field. Keep the heap-only independent-backing predicate; parameterized ancestor/descendant observations in both directions fail the reviewed candidate and pass with conservative inline matching. |

| #1303 | plan159 candidate | Review | `analysis-fact-consumer-sweep` | Empty fixed-array copies have no Element producer. Whole-value root-store and parameter dependencies preserve founded provenance; the empty-array source and malformed-MIR matrix covers copies, branch arms, unreadable inputs and ungrounded cycles. |

| #1307 | `b8d814f2` | P1 | `test-native-width-portability` | Use libc's native block-count and fragment-size types in statvfs fixtures; macOS uses a u32 block count. Native-width boundary cases and macOS cross-target test compilation close the fixture defect without truncation. |
| #1307 | `b8d814f2` | P2 | `source-of-truth-drift` | A new runtime key left the native ABI audit's base and feature totals stale. Keep exact signature/export comparison, but derive every audit count from the golden and feature symbol manifests so future additions need no parallel numeric edits. |

| #1309 | `c382f6d6` | P2 | `cross-stage-abi-exactness` | Recursive array layout reused the zero-byte semantic unit layout for stored unit elements, while LLVM uses i32 slots. Preserve the storage distinction and parameterize semantic/LLVM array parity over unit and sibling element families at lengths 0/1/4; whole/per-unit/cache execution covers a unit-array record inside a sum. |

| #1310 | plan164 design | P2 | `public-surface-completeness` | Empty String arrays must retain the existing expected-slice coercion context, not require only an exact [string; 0] annotation. The fixed_owned_strings formation owner covers typed local, field, call and borrowed-slice empty construction. |
| #1310 | plan164 design | P2 | `operation-matrix-completeness` | Opening fixed String formation reaches non-indexed Move consumers and captures as well as indexing. Parameterized fixed-owner and derived-slice twins retain the existing materializer, callback, generic by-value return and owning-capture refusals. |
| #1310 | plan164 design | P2 | `ownership-allocation-owner` | Partial construction must distinguish deferred direct sources from wrapped sources already transferred to synthetic owners. Direct/wrapped/selected bound String twins followed by termination prove exactly one live cleanup authority. |
| #1310 | `9a8299be` | P1 | `analysis-fact-consumer-sweep` | Deferred source overlap and committed Move accounting omitted tuple projections, allowing repeated consumption of one tuple field. One source-place classifier and the shared tuple-field Move path now cover constructors and calls, with duplicate and independent-field controls. |
| #1310 | `9a8299be` | P2 | `ownership-allocation-owner` | Completed empty Move arrays contributed false to parent cleanup and leaked owned siblings. True is the empty cleanup identity; counted native String and Move-record array controls cross both sibling orders and Option/Result wrappers. |

| #1311 | `5d25ba22` | P2 | `analysis-fact-consumer-sweep` | Empty fixed indexed-borrow bases cannot require an Element producer. Authenticate the complete empty construction while retaining exact reservation/bounds proof. One parameterized native owner covers local, field and borrowed-parameter bases for String, record and dynamic-array headers, whole/per-unit guarded calls and hard bounds failure before later arguments; malformed construction and matching base/length retypes fail closed. |

| #1314 | `3bb11b99` | Review | `resource-bound-completeness` | Independent HTML discriminator searches over the full remaining tail rescan quote-only inputs quadratically. The shared bounded-window iterator and parameterized actual-window owner cover each group alone, absent groups and repeated runs; timing is not the complexity guard. |

| #1316 | `28cdee96` | P3 | `generated-text-line-endings` | Four measurement CSVs used CRLF, so the committed-range whitespace check failed. Normalize to LF and compare every parsed field and row; all 28,800 observations remain identical. |

| #1317 | plan170 initial strategy | P2 | `analysis-fact-consumer-sweep` | Whole-Load initialization repair omitted the independent StoreField construction consumer. The matrix and parameterized native owner now include publication of an already-mutated scalar array into a record. |
| #1317 | `ee188c45` | P2 | `validation-phase-completeness` | A complete initialization set hid additional unguarded out-of-range writers. Retain the strict anonymous literal proof and separate canonical whole-root initialization; appended constant/SSA/parameter writer negatives preserve all required initial elements and exercise full/partition/emission rejection. |
| #1317 | `ee188c45` | P2 | `analysis-fact-consumer-sweep` | StoreField lost typed/readable scalar-array payload obligations when ownership certification selected a String sibling. The consumer now authenticates the whole stored payload independently of the selected leaf; parameterized mixed-record type and unreadable-input mutations discriminate it. |
| #1317 | plan170 writer-proof revision | P2 | `operation-matrix-completeness` | Requiring a syntactic bounds-success edge ignored loop versioning, which removes proved fast-path guards. The final architecture retains strict literal construction and canonical root stores; actual-versioning owners qualify guarded local mutations without trusting missing edges. |
| #1317 | plan170 optimizer composition | Review | `operation-matrix-completeness` | Versioning cloned anonymous literal writers inside a loop under one Slot, violating strict construction uniqueness. Isolate only proven private construction slots in the cloned body, using an exhaustive direct-slot inventory; inside-loop pooled/nonpooled and malformed-use owners preserve the construction and optimization boundaries together. |

| #1318 | plan171 initial strategy | P2 | `operation-matrix-completeness` | A final assignment check assumed every RHS completed before destination access, but ordinary field StructLit lowering published incrementally. Plan171 isolates the already-complete indexed forms; Plan172 owns complete field staging, interruption and root-rebind regressions. |
| #1318 | plan171 initial strategy | P2 | `operation-matrix-completeness` | Whole-value moved/readability checks conflated the destination shell with independently consumed siblings or overwritten payloads. The final exact-shell/outer-header rule and parameterized native sibling/payload/rebinding owners close that class for all three indexed forms and both walkers. |

| #1319 | plan172 initial strategy | P2 | `ownership-allocation-owner` | Reusing immediate fresh-field transfer for replacement would null a retained bound member before a later member observes it. Complete value staging preserves direct source reads/clones and return/break authority; the counted field-publication owner discriminates the baseline. General constructor wrapper/selection timing remains a separately recorded producer boundary. |

| #1320 | plan173 initial strategy | P2 | `operation-matrix-completeness` | Else-unwrap consumes its container immediately but a selected bound fallback remains pending until the enclosing action. Treating both as one completed action missed MIR timing and semantic finalization/overlap. Shared pending transfers plus parameterized Option/Result native, duplicate/post-use and forged-HIR owners close the split boundary. |

| #1323 | `33b53d97` | P3 | `generated-text-line-endings` | The new 7,200-observation CSV inherited Python csv.DictWriter CRLF defaults; an unstaged whitespace check missed the untracked file. Normalize to LF with parsed-row equality, set the writer terminator explicitly and check the staged/committed range including new artifacts. |

| #1329 | plan181 initial strategy | P2 | `owner-test-topology` | The f64 usage promise had no discriminating rendering/allocation owner. Extend the existing complete-byte, extent and isolated allocation owners across signed zero, finite extremes and nonfinite defaults, and retain source usage after parse failure. |
| #1329 | plan181 initial strategy | P2 | `owner-test-topology` | Compile-time negatives and older getter tests did not cover the new abort contracts. The parameterized source owner requires the expected signal and diagnostic for unknown/wrong-kind get_f64 and unknown occurrences names. |

| #1333 | `3b5b17c5` | P2 | `test-global-state-isolation` | New and expanded regular-file diagnostic owners reached predictable TempProject pre-acquisition deletion through diff_check_multi. Both owners now use owned_fixture with direct whole/per-unit compiler APIs; the shared exclusive-stage collision/symlink and child-retirement owners retain mechanical closure. |

| #1334 | `7385353b` | P2 | `test-execution-boundedness` | Detached benchmark children survived supervisor HUP/TERM. Reuse the pinned-leader signal-aware native_probe supervisor; actual-process compilation/measurement controls prove descendant EOF and scratch retirement for HUP/INT/TERM and successful/failed leader exit. Pre-fix controls reproduce surviving descendants. |
| #1334 | `7385353b` | P3 | `source-of-truth-drift` | The ABI identity ledger assigned two symbols to JsonDocElems while the registry had one key per symbol. Restore the exact identity mapping; the independent A71 shape row correctly contains both materialization symbols. |

| #1338 | plan190 initial strategy | P2 | `public-surface-completeness` | Direct flat tuple fields must accompany tagged tuple fields under the existing recursive field grammar. Direct/tagged formation, layout, cleanup and authority twins close wrapper-dependent admission. |
| #1338 | plan190 initial strategy | P2 | `owner-test-topology` | Bind every closure row to exact owner targets before implementation. The shared tuple_carriers source/native lifecycle and focused HIR/MIR/interface/layout owners close the complete discriminator chain. |
| #1338 | `4df979ab` | P3 | `source-of-truth-drift` | Update Plan17's exact ty-scalar/payload-scalar/fn-scalar sets and collection-scalar exclusion together with Tuple admission. The ledger extraction pass must include derived aliases, not only adjacent placement rows. |

| #1339 | `57fc19ea` | P3 | `source-of-truth-drift` | The NFC symbol was appended to the HttpStreamSendEvent identity instead of the shared A20 shape row. Restore one symbol per identity and add an exact all-row registry/ledger owner; its same-cardinality corrupted-row control rejects. Three historical missing identity rows were found by that owner and restored as author validation, not additional review findings. |

| #1340 | `2133bef2` | P1 | `analysis-fact-consumer-sweep` | A selected field's allocated array header suppressed the independent legacy lifetime obligation of sibling String/Buffer/Writer and fixed nested owners. The shared completed-value transfer predicate now applies the same recursive inline-owner guard as whole-local moves. Parameterized direct/deferred record/tuple consumption, destination replacement, invalidated-view negatives and precise dynamic-alias positives close the class. |

PR #1340 CI qualification (not a review event): the macOS m5_owned_json owner retained one obsolete direct nested-field rejection diagnostic. It now checks invalidated parent use after the newly admitted transfer. The full owner passed locally and joined the capability's preflight owner bundle; no production change was needed.

PR #1341 local preflight qualification (not a review event): interface19 left four independent interface18 version-byte/assertion goldens stale in the driver unit-cache and interface summary owners. The test-only correction updates their version bytes and names; both complete owner targets now run in the capability bundle. The fresh code review and focused correction inspection found no actionable implementation issue.

| #1342 | plan194 `b26f9d07` | P2 | `analysis-fact-consumer-sweep` | A slice alias has no absolute fixed-array index coordinate. Restrict strong replacement to the syntactic fixed destination; parameterized full/offset/nested alias and literal/runtime-index owners retain all possible old and incoming dependencies in both analyses. |
| #1342 | `40160b32` | P2 | `analysis-fact-consumer-sweep` | Legacy indexed-store/observer facts widened selected text dependencies to independent record siblings. Preserve collection and matching header prefixes, and collapse authenticated fixed backing coordinates within the observing slice header before generic normalization. Whole/per-unit native field/nested/fixed/root sibling positives and selected/alias expiry negatives, malformed metadata and property-root preservation units close the class. |

| #1343 | plan195 initial strategy | P1 | `analysis-fact-consumer-sweep` | DropPlan leaves and protected payload leaves omit numeric owners nested below owning containers. Recursively continue through owning container elements, authenticate every buffer separately, and reject the exact shared-inner-owner mutation at whole/partition boundaries. Copy-view pointees confer no ownership. |
| #1343 | `12aede99` | P2 | `cross-stage-abi-exactness` | Raw builder element equality rejects the existing Tagged-versus-Option representation. Reuse the canonical tagged-body/value-flow compatibility predicate. Parameterized Some/None/nested Option and wrong-payload/discriminator twins plus the existing native region-builder fixture close the type-identity boundary. |

PR #1343 local preflight qualification (not a review event): earlier producer
validation changed the diagnostic for three malformed builder pushes. The LLVM
emission owner now asserts that earlier refusal; all three still reject before
LLVM. Final preflight reran the complete capability owner bundle successfully.

| #1344 | plan196 initial strategy | P1 | `analysis-fact-consumer-sweep` | Existing lifetime summaries do not transport read-only access restrictions through returned or retained indexed-field views. Narrow this capability to an immediate scalar length observation with no produced view; the complete view-authority strategy remains explicitly deferred. Compile-only authority witnesses retain the wider boundary evidence. |
| #1344 | `9abfdaad` | P2 | `validation-phase-completeness` | Direct and function-value argument contexts inherited the immediate Len receiver permission. Clear the bit at both call transitions. A parameterized body-validator owner rejects forged runtime indices directly, so later MIR rejection cannot hide the missed checked-HIR gate. |

PR #1344 local preflight qualification (not review events): new unit-helper
unwraps hit the existing panic-source ratchet and the source-admission predicate
hit Clippy's nonminimal_bool lint. Use fallible fixture lookups and factor the
unchanged admission truth table; do not relax the ratchet. All 78 focused checks,
the bounded gate and Clippy passed on the final SHA.

| #1345 | `d44abc9e` | P2 | `validation-phase-completeness` | A non-Load fixed-array construction operand checked only selected text leaves, so SSA Use forwarding hid missing inline elements. Retain an independent path-empty READ requirement through the equation worklist. A parameterized scalar/str, root/field, Use/Select, complete/incomplete owner rejects at full/partition producer and emission boundaries while preserving valid forwarding. |


| PR | Reviewed candidate | Priority | Root-cause key | Finding and closure |
|---|---|---|---|---|
| #1347 | plan199 initial strategy | P1 | `analysis-fact-consumer-sweep` | Exact Storage(self) may denote a newly formed view into an owned field, so it must retain the complete frozen storage snapshot rather than old borrowed contents. Occurrence-based contents apply only to Contained(self); the new self-view/owned-field-replacement negative and owned/view/unknown/cycle unit matrix close the distinction. |
| #1347 | plan199 initial strategy | P1 | `analysis-control-path-completeness` | Possible mutation must propagate through Out forwarding, by-value/captured writable aliases, pipelines and map_err into enclosing BorrowMut parameters while excluding exclusively non-returning paths. A path-sensitive mutation set and the parameterized mutation-flags owner close those routes separately from invocation access. |
| #1347 | `e340f742` | P2 | `source-of-truth-drift` | Interface20 field goldens alone did not migrate full-interface literals, corruption offsets or the independent unit-cache schema literal. Complete semantic-to-byte and byte-to-semantic owners now include the independent flag, retained roots and schema20; all four golden owners fail on the stale records. The bounded gate independently detected this same event. |
| #1347 | `e340f742` | P2 | `test-global-state-isolation` | The added imported known-call positive reached legacy TempProject pre-acquisition removal through diff_check_multi. Both changed unknown/known cases now use direct whole/per-unit APIs inside the existing owned_fixture exclusive stage and bounded process group; acquisition and stalled-child owners remain the mechanical proof. |

PR #1347 author/preflight qualification (not review events): running the default
workspace build concurrently with allocation owners replaced their instrumented
runtime archive, so the final owner command explicitly builds alloc-count and
runs those owners before the bounded gate. The replay fixture uses a fallible
row lookup and asserts the original flag before corruption, preserving the MIR
panic ratchet. Adjacent field-order prose was corrected without counting an
editorial observation as another finding.


| PR | Reviewed candidate | Priority | Root-cause key | Finding and closure |
|---|---|---|---|---|
| #1349 | `175999af` | P2 | `validation-phase-completeness` | A conditional native out slot was certified before its success edge. CodecOpen now produces one atomic typed Result; parameterized reversed/removed/bypass guard owners reject inactive payload observation in full and partition certification. |
| #1349 | plan201 atomic-Result revision | P1 | `validation-phase-completeness` | Marking native payloads present or relying on protected-leaf demand misses discarded and forwarded CodecBatch extractions. Selected payload facts retain absence, and every codec-bearing Result extraction requires READ plus an exact tag proof. The owner crosses unused/scalar consumers, both arms, helpers and parameters. |
| #1349 | plan201 atomic-Result revision | P1 | `validation-phase-completeness` | A duplicate predicate SSA ID could borrow another definition's tag evidence. Guard refinement now requires one primary definition, no auxiliary or duplicate definition, and the actual predecessor statement. Duplicate-predicate and non-Branch bypass controls close the proof. |
| #1349 | `6c38294f` | P2 | `operation-matrix-completeness` | The unconditional extraction gate rejected valid borrowed Results with a Move sibling. Exact slot/path/type/cleanup identity plus read-only predicate-suffix, intermediate-block and extraction-prefix intervals preserves the observation. Direct/table-backed and both-payload-order source controls plus write/call/loop/diamond mutations close the operand family. |
| #1349 | `6c38294f` | P2 | `analysis-fact-consumer-sweep` | A direct Ty::Result match omitted equivalent table-backed Tagged carriers. Resolve both semantic payloads through the shared result-payload lookup before applying the guard; parameterized local/imported/helper/parameter twins retain the same malformed-MIR refusal for both representations. |

PR #1349 author verification (not review events): the new canonical-type owner
needed matching helper signatures and ordinary return retyping before its guard
mutations were meaningful. Record-held codec Results already fail checked-HIR
placement on the unchanged base; Plan201 explicitly leaves that separate
formation defect outside this capability. The final 29 producer, 10 codec and
7 frame tests, bounded gate and Clippy passed, followed by a clean reopened
full-diff inspection and all three platform checks.

PR #1360 local preflight qualification (not review events): two fixed ExprKind
inventory counts remained at 358 after ArraySortCmp raised the enum to 359. The
sema storage-policy and MIR checked-HIR tripwires independently caught them;
both inventories were updated after auditing their explicit consumers. These
existing machine gates remain required for every HIR-variant addition.


| PR | Reviewed candidate | Priority | Root-cause key | Finding and closure |
|---|---|---|---|---|
| #1361 | `ec19096f`; continuation `3e18e0d3` | P2 | `validation-phase-completeness` | A builder Store was treated as a fresh live owner, permitting original or forwarded SSA to revive a header after Drop/build. The same finding's continuation exposed exclusive-call replacement retaining pre-call SSA. Finite native-identity states now consume earlier aliases on publication, retire all aliases on destruction/consumption, and give exclusive caller places a fresh post-call identity. Parameterized original/Load/Use, Drop/build/DropValue, straight/joined and used/unused owners reject at full/partition/LLVM boundaries; fresh moves, repeated loop replacement and post-helper reload execute correctly. Count the continued unresolved finding once. |

PR #1361 local verification (not review events): a stopped sema test compile
left an incremental object with missing anonymous symbols. Removing only that
identified incremental directory repaired the link; completed exact-SHA driver
owners were retained and remaining owners plus final gates resumed. ABI base488/
all-probes499, bounded gate, Clippy, all platforms and merged-main release build
passed. Fixture output and compiler-inventory corrections are not review events.

| PR | Reviewed candidate | Priority | Root-cause key | Finding and closure |
|---|---|---|---|---|
| #1362 | plan210 initial strategy | P1 | `public-surface-completeness` | The proposed text-builder byte view promised helper-return read-only authority without a serialized permission fact. Existing return summaries deliberately erase ReadOnly; compile-only direct/returned and typed-view witnesses distinguish the gap. The revised assessment withdraws the complete capability behind the existing interprocedural prerequisite, with no partial pointer producer or K1 adoption. This is a plan finding, not a shipped regression. |

PR #1378 local preflight qualification (not a review event): the raw nominal
comparison tripwire caught a redundant comparison between two result classifiers
fed the same final element. Preserve the exact stored element discriminator and
check ordinary formation separately; do not widen equality or the tripwire's
allowlist. The named ratchet and final capability owners passed after that fix.

| PR | Reviewed candidate | Priority | Root-cause key | Finding and closure |
|---|---|---|---|---|
| #1379 | Plan221 initial strategy | P2 | `analysis-fact-consumer-sweep` | Key-only sort captures still entered both content initialization and borrow-result facts, contradicting the independent-result lifetime promise. Both analyses now share the existing comparator exclusion; scalar/record positives and source-text expiry/call-time mutation negatives discriminate terminal captures from actual result contents. Strategy continuation confirmed the closure before implementation. |

PR #1380 local preflight qualification (not a review event): the panic-source
ratchet counted a new test-only `expect` in a sequential-capture fixture. An
explicit `let Some` fixture assertion closes it without changing production
behavior or raising the limit. The completed native owner separately fails on
the old production implementation with the capture-SSA defect and passes after
restoring the reviewed candidate; both negative and positive evidence are retained.

| #1383 | `b5bef530` | P2 | `failure-evidence-preservation` | Benchmark timing discarded stderr after earlier correctness checks passed, so the cleanup replay had no diagnostic to show. Capture each timed compiler invocation and add a later-invocation failure control asserting the exact exit status and diagnostic alongside warm/hot/layout failures. |

| #1384 | `68dbd707` | P2 | `source-of-truth-drift` | Interface21 bytes were transcribed, but the unit-cache owner still asserted schema20. Update the assertion/message with the golden and promote that schema assertion to a compile-time assertion so compiling the test owner detects future drift before running it. |
| #1384 | `68dbd707` | P2 | `lint-gate-compliance` | Fixed-point queue indexing used an index-only range loop. iter_mut().enumerate() preserves behavior and passes the required -D warnings gate. |

| #1385 | `c970d38c` | P2 | `analysis-control-path-completeness` | Numeric operand context was lost when forming the structural type of a proven-diverging wrapper. All transparent blocks, if/match discriminators and alternatives, and no-break loops now preserve the soft context only at non-fallthrough result formation. The parameterized numeric_diverging_completion_preserves_context owner crosses operand order, exact/absent context, generic calls, eager Unit and invalid-child controls; a terminating case executes whole/per-unit. |

| #1397 | Plan231 initial strategy | P1 | `cross-stage-abi-exactness` | Zero-width heap records inherited stride.max(1), contradicting exact zero-byte storage. Exact-stride runtime/count owners and LLVM zero-size address twins close both layout and allocation parity. |
| #1397 | Plan231 proposed shared projection | P1 | `analysis-fact-consumer-sweep` | Widening the shared payload classifier exposed a fixed field under a tagged projection-only binding without its array_source_slot path. Withdraw that unused widening before implementation; preserve the classifier exclusions and qualify the existing complete-field Copy read instead. The related prose correction is part of this same withdrawn boundary. |
| #1398 | Plan232 strategy | P2 | `operation-matrix-completeness` | Chained record fields entered check_index_field instead of the direct index path. Both entrypoints now share fixed-field snapshot normalization; direct/nested projection, full-field independence and effect owners close both spellings. |
| #1400 | Plan234 strategy | P2 | `public-surface-completeness` | Exact libm extern validation alone allowed explicit exports to replace the implementation. Reserve all four identities before declaration, including matching signatures and units without MathOp; whole/per-unit compatible-extern and encoded-name controls remain valid. |
| #1400 | `957454df` | P2 | `test-global-state-isolation` | The new explain-opt owner reached predictable write_src paths and unbounded CLI waits. Use stage-local source inside owned_fixture::run with the existing exact profile/detail matrix; exclusive-acquisition and stalled-child owners supply the shared resource/deadline proof. Count the combined reviewer finding once. |

| #1402 | `2665b78a` | P3 | `source-of-truth-drift` | The finding ledger repeated two already recorded review events and inflated their classes. Deduplicate by original review identity and preserve previously counted narrative findings when reconciling event/PR totals. |

| #1412 | `66059f32` | P1 | `analysis-control-path-completeness` | A conditional/fallback response builder did not reserve its selected bound owner through the timeout operand. One completed-value traversal now feeds source reservations and consumption; a parameterized whole/per-unit owner crosses forwarding wrappers, selections and fields with later move, replacement, nested consumption and divergence. |
| #1412 | `66059f32` | P2 | `source-of-truth-drift` | Both exact ExprKind inventory owners retained count360 after adding HttpRespondTimeoutNs. Advance both counts after the explicit consumer sweep; the existing sema storage-generation and MIR checked-HIR tripwires remain the mechanical closure. |

PR #1412 local verification (not review events): instantiate a real function-value
row in the forged-effect fixture, and use full checked replay to judge its
annotation. The final focused owners, bounded gate, separate-target Clippy,
independent native ABI audit and all three platform checks passed.

| #1413 | Plan210 strategy | P1 | `analysis-fact-consumer-sweep` | Selected borrowed-builder control results carried parameter value roots instead of caller storage. Completed selected-storage facts now drive the one mutation action; parameterized local/borrowed if/match/block, independent-owner and self-append owners retain exact invalidation. |
| #1413 | Plan210 strategy | P2 | `cross-stage-abi-exactness` | The getter ledger differed from BufferBytes' out-slot ABI. A72, the exact typed declaration/effect golden and native export/signature audit now agree on void(const Builder*, AlignStr*). |
| #1413 | `4442e7b6` | P1 | `analysis-fact-consumer-sweep` | Cached mutable boolean-slot facts could prune a real builder Drop after borrowed/native writes. Exhaustive statement/address-exposure inventory excludes externally writable slots from constant propagation; direct/indirect/imported writer owners cross text/typed builders and retain immutable SSA facts. |
| #1413 | `4442e7b6` | P2 | `analysis-control-path-completeness` | Dynamic reachability was incorrectly required for every typed builder getter. Literal/local/loop dead-read owners cross both builder families and whole/per-unit execution; every getter keeps exact shape/type validation and every reached read keeps live identity. |

| #1414 | `34af02c0` | P2 | `validation-phase-completeness` | Fixed Copy indexed-field views bypassed the stable-parent check nested under the Move-only gate. The immediate retained-view predicate now applies to every field class; a twelve-cell same-typed temporary-parent matrix crosses fixed/dynamic fields, fixed/dynamic/slice parents and used/discarded results through structural HIR validation and all four public lowering entrypoints. |

| #1415 | `fae0f224` | P2 | `analysis-fact-consumer-sweep` | The new HTTP observation had complete explicit walkers but both ExprKind inventory counts remained stale. Both existing tripwires were advanced together and executed in the final owner bundle; no wildcard or weakened assertion was introduced. |

| #1416 | Plan244 strategy | Review | `analysis-fact-consumer-sweep` | Native ResourceViewFromRaw(StrUtf8) retained owner lifetime but lacked byte-validation observations. The final direct/native/helper/carrier and parent-resource matrix expires overlapping text after writes while preserving independent resources. |
| #1416 | Plan244 strategy | Review | `analysis-control-path-completeness` | In-place external writes must expire byte observations without ending the resource generation or dependent-resource lifetime. Source-visible collection-write routing and repeated-view/parent/Drop owners close that distinction. |
| #1416 | Plan244 strategy | Review | `validation-phase-completeness` | The proposed File receiver included fields although the existing admission accepts only bound Local receivers. The final contract and source/HIR owner use that exact domain. The arbitrary-native-error correction was author-identified before review and is not counted. |

| #1453 | `f5633ac6` | P2 | `hot-path-scan-regression` | Validating a multi-MiB delimiter set before an immediate scalar match regressed the prior early path. The small-set optimization now bounds setup by twelve bytes and retains the prior fallback for larger sets. |

| #1454 | `35f68706` | P2 | `owner-test-topology` | A tail-only mismatch missed decisive interior packed loads. The guarded 75-byte owner now makes each bit decisive in turn for both predicates, across the wide, word, byte and masked paths. |

| #1455 | `7c485751` | P2 | `owner-test-topology` | Mixed-sign inputs masked incorrect zero seeds for group extrema. The oracle seeds from each first value and includes groups containing only the signed maximum or only the signed minimum. |

| #1456 | `36008542` | P2 | `validation-phase-completeness` | The split fast path could scan one entire operand before rejecting the other header. Both metadata pairs are checked before either UTF-8 scan. |
| #1456 | `36008542` | P2 | `owner-test-topology` | Dense positive fixtures missed a later real match after an empty search block. A mutation-verified pointer oracle crosses sparse gaps, false endpoints, restarts and tails for every short literal width. |

| #1492 | `52f9ca25` | P2 | `analysis-fact-consumer-sweep` | `singleResultEnd` passed over a `select` of a result slot, so a write through that pointer went unseen. `other_address_use_before_the_end` fails without the refusal. |
| #1492 | `0b6fc3f3` | P2 | `source-of-truth-drift` | The XML design said that every stored input which no longer decodes leaves the output empty. That holds for a reference alone. |
| #1492 | `ae9b5f3c` | P2 | `owner-test-topology` | The order of the CSV limits had lost its owner. A header and the rows have one each. |
| #1492 | `ae9b5f3c` | P2 | `source-of-truth-drift` | Three rows of the rule table of plan 439 were not what the code does. Read the table beside the committed code. |
| #1492 | `bb15bdc8` | P2 | `source-of-truth-drift` | Plan 434 said that every refused float leaves the cursor. One beyond the finite range does not. |
| #1492 | `516ff51a` | P2 | `resource-bound-completeness` | A document of more than a million nodes was copied at each growth. The storage now grows where it is. |
| #1492 | `516ff51a` | P2 | `owner-test-topology` | No test saw which place and length `doc_nodes` gives to its estimate. The owner makes the store from the text itself. |
| #1492 | `79855a05` | P2 | `source-of-truth-drift` | Plans 329 and 337 still described the replaced hex conversion and prefix. |
| #1492 | `79855a05` | P2 | `source-of-truth-drift` | Plan 431 called a changed search unchanged. The loop which changed is named with its row. |
| #1492 | `dc65d461` | P2 | `source-of-truth-drift` | Plans 329, 337 and 431 described the first look at a string as it was before. |

The commits of the #1492 rows are those which fix the findings, and their messages hold the P3 ledgers. Nearly all of these are one class, what a replaced form leaves behind. The cells in `docs/impl/optimization-loop-handoff.md`, with a search for every name which the code has lost and a run of coverage over the added lines, close it before a review.

| #1494 | `03ccbbd8` | P1 | `analysis-fact-consumer-sweep` | `shm_ownership` accepted a conditional drop only in a block with one edge from its guard, so exits which share their cleanup made it refuse valid programs. The owner now counts as armed on the edge which its flag selects. |
| #1494 | `aa5d5442` | P2 | `analysis-fact-consumer-sweep` | The copy of short texts changed one function and left its sibling `owned_str_copy`, which XML uses. It has the same copy. |
| #1494 | `1a345fa1` | P2 | `owner-test-topology` | Two fixtures of arenas in the frame both stayed inside the first block after it grew. The cases reach both sides again. |
| #1494 | `200e9c78` | P2 | `owner-test-topology` | No test held the order of block copies before block clears. `large_moved_out` fails without it. |
| #1494 | `528ccb77` | P2 | `owner-test-topology` | The join of a borrow state had no owner in its crate. `a_join_of_borrow_states_joins_every_table` is one. |
| #1494 | `54d3181b` | P2 | `owner-test-topology` | A gate of ThinLTO compared with a literal which no longer needs the body of the runtime. Its literal is longer now. |
| #1494 | `6b736e5c` | P2 | `source-of-truth-drift` | Plan 446 denied that a write which erases a buffer could disappear. The plan and std.crypto say when it may. |

| #1494 | `2361321d` | P2 | `range-proof-soundness` | A pointer from a slice was used after a write to the slice. |

| #1495 | `a308ff15` | P1 | `range-proof-soundness` | In `nests.rs` a call which writes a lent slot was no write, so a comparison before it still held behind it. |
| #1495 | `a308ff15` | P1 | `range-proof-soundness` | `u64 as i64` kept its lower limit of zero. |
| #1495 | `a308ff15` | P1 | `range-proof-soundness` | The greatest rest of an unsigned division was taken for a number which is not negative. |
| #1495 | `a308ff15` | P2 | `owner-test-topology` | Three tests of the copies of loops never had a fast copy. |
| #1495 | `a308ff15` | P2 | `owner-test-topology` | `unit_cache` had one toggle more than `KEYED_ENV_TOGGLES`, and nobody had run it since. |
| #1495 | `a308ff15` | P2 | `source-of-truth-drift` | Fourteen findings in documents: names which the code had lost, arguments of the kernels of `par_map`, the layout of the builder's header, the version of a manifest. The plans which took the names away did not search for them. |

One more P2 of #1495, a function with one copied loop too many which lost all its copies, has no class here yet. Two errors of the same
change were found while these were fixed and are not counted; one of them, an index which starts anew without its offset, was in releases.

| #1496 | `1f1a6b51` | P2 | `native-api-version-boundary` | Released macOS programs named `opt/llvm`, which is the next LLVM one day. They name `opt/llvm@23`, and the test of the workflow holds that. |
| #1496 | `1f1a6b51` | P2 | `native-api-version-boundary` | The release workflow failed late for tags which need LLVM 22. It says so first. |
| #1496 | `1f1a6b51` | P2 | `native-api-version-boundary` | Two nested packages of `bench` kept lock files with LLVM 22. |
| #1496 | `1f1a6b51` | P2 | `source-of-truth-drift` | The guide, a README, two plans and the open questions had the version and the pipelines of before. |
| #1496 | `1f1a6b51` | P2 | `source-of-truth-drift` | The survey and plan 490 disagreed about products of `i32`. |
| #1496 | `1f1a6b51` | P2 | `source-of-truth-drift` | The handoff said that the findings of #1495 were recorded before they were. |
| #1496 | `1f1a6b51` | P2 | `source-of-truth-drift` | A test of plan 481 was named after what is gone. |

The pull request of #1497 carries a clean review and no findings.
