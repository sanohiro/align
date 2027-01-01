# Session handoff

## Current direction

The generated-program optimization loop is the current work. Its
[handoff](docs/impl/optimization-loop-handoff.md) says where it stands, how it
goes, what it measured, which candidates are next and which decisions wait for
the owner.

The compiler moved to LLVM 23 on 2027-01-01
([plan 490](docs/impl/490-llvm-23.md)). LLVM 23 is the minimum toolchain for
building, CI, packages and the C programs of `bench`. An older one is not
supported.

The owner's 2026-11-10 request selects R41's admitted-file startup witness.
[Plan259](docs/impl/259-task-owned-captures.md) supplies owned captures in a
literal `spawn` and file-bearing results, allowing the same opened file and
bounded window to move through worker reads. Shared views remain read-only;
ordinary stored/pipeline lambdas remain Copy-only. Provider owners cover file
identity, source/alias invalidation, cleanup, imports and cache replay. LLM
integration, native full-answer comparison and startup measurements remain
consumer-owned; media and voice require no adoption in this provider change.

The owner's 2026-10-30 request check selects R109's concrete byte-access guard
residual. [Plan257](docs/impl/257-byte-access-guard-fusion.md) fuses fixed-width
read/write guards and updates both proof consumers together. Current LLM module
IR has fewer comparisons and traps; matched native timing is neutral. The
whole-product count remains consumer-owned. R97's remaining dynamic prefix is
an ordinary LLVM inline-cost decision, with no selected forced-inline change.
New R162 is deferred because its originating cache trial was withdrawn and no
current consumer needs direct fixed-array Result payloads. Media and voice
registers introduce no additional selected compiler work.

The owner's 2026-10-28 continuation selects measured compiler improvements.
[Plan251](docs/impl/251-string-predicate-specialization.md) implements R97's
constant prefix/suffix specialization follow-up with unchanged language and ABI.
The actual LLM classifier loses its six residual suffix calls; the original
whole-product acceptance remains consumer-owned.
[Plan252](docs/impl/252-tagged-option-joins.md) removes temporary Option join
overhead for search, checked arithmetic and typed byte views while preserving
defined tagged storage. [Plan253](docs/impl/253-guarded-codec-joins.md) extends
the shared lowering to guarded codec accessors without moving their reads
before range success. [Plan254](docs/impl/254-codec-column-projection-joins.md)
reuses that lowering for column projection after ordinal and exact-kind
admission. R109's global necessary-versus-removable check census
remains separate acceptance work. The owner selected R100's same-source
comparison and R131's remaining constructor qualification on 2026-10-28.
[Plan256](docs/impl/256-scalar-builder-matched-qualification.md) completes R100's
matched generic-path comparison: identical tokenizer output, fewer executed
push/reserve instructions and lower native time on Linux. The missing original
Mac baseline is retained as an attribution limit, not pending implementation.
[Plan255](docs/impl/255-conditional-record-construction-qualification.md)
qualifies R131's current imported construction and cleanup on Linux with the
retained model data; no current compiler defect was reproduced. The original
failed snapshot is unavailable, so historical causal attribution is archived
separately from the completed provider qualification and consumer adoption.

The owner's 2026-10-27 request batch delivers R161 listener nameability under
[Plan249](docs/impl/249-http-server-nameability.md) and AM-R25 request observation
under [Plan250](docs/impl/250-http-request-views.md). `ctx.view()` supplies a Copy,
non-owning value for ordinary checkpoint captures, with exact context lifetime
and structured task protection. Consumer adoption and media engine/GPU qualification
remain separate. AM-R26 retains the settled R132 restriction; R128 retains
its existing evidence prerequisite rather than becoming selected work.

K1's selected compiler repair is complete under
[Plan240](docs/impl/240-call-boundary-view-authority.md). All three consumers
record adoption of that compiler on 2026-10-25, within their named native
acceptance boundaries. Do not restart the relational-solver investigation or
interpret its older handoff as unfinished production work.

The owner resumed the selected batch on 2026-10-25 and authorized merging
completed capability PRs. The five selected provider capabilities and the
private-evidence investigations are complete at the boundaries below. AM-R24
was delivered by #1410 before this batch. The latest LLM and media receipts below supersede earlier adoption waits;
R132/R142 are settled 1.0 language restrictions. The selected R37 and both R80
repairs are implemented under Plans245–248 without a language restriction.
When external evidence or a machine dependency is unavailable, request the
specific missing input and continue other selected work.

Preserve the existing language specification where practical. The owner permits
a small specification revision when it substantially reduces compiler complexity
while retaining safety, practical consumer use and Align's language policies.
Difficulty alone is not a reason to change the language. Report the implementation
alternative, proposed restriction and consumer impact; follow the normal contract
ledger, mirror and independent strategy-review requirements before implementation.

Before selecting work, compare this checkout with main and read all three
consumer request registers. A preserved investigation branch can contain an
older HANDOFF; its local status does not override delivered compiler capabilities
or current consumer receipts. Inspect Git/GitHub for live branch and PR state.

## Completed K1 boundary

[Plan240](docs/impl/240-call-boundary-view-authority.md), delivered in #1409,
uses the existing explicit parameter modes. Ordinary value parameters, captures
and returned non-owning view leaves are read-only. Explicit mutable parameters
retain proved writable backing; owned storage remains writable. Publication
checks temporal validity at returns and mutable outputs. No hidden copy,
allocation or lifetime annotation was added.

LLM R160's independent owned-buffer views survive descriptor-preserving copy
helpers and loop joins. Overlapping backing, actual replacement and expired
observations retain their refusals. Whole/per-unit, independent checked-HIR
replay, cache and native byte/allocation owners qualify the compiler boundary.
The plan owns the exact proof and test inventory.

Consumer receipts, read on 2026-10-25:

- [align-llm](../align-llm/docs/align-requests.md): R160 is CLOSED. Current
  product checks, cursor/state-copy and C7 ownership owners, plus old/candidate
  native Responses comparisons on both named model artifacts passed. This is
  scoped Linux/RTX 4070 Ti evidence; Mac and other GPUs are not qualified.
- [align-media](../align-media/docs/align-requests.md): #1409 adopted after
  Linux/WSL2 native build and runtime qualification without a K1 source rewrite.
  The 2026-10-26 receipt adopts AM-R16/22/23/24 at `50da001b`; AM-R07 was
  measured and rejected, as recorded below.
- [align-voice](../align-voice/docs/align-requests.md): #1409 adopted and V006
  receiving work completed, including CPU admission, shape lifetime, generic
  CUDA and the named full-model/lifecycle owners. Historical candidate and
  pending-adoption paragraphs do not override the current receipt.

The original Plan239 relational model and its checkpoints remain preserved on
`investigate/k1-feasibility`; this is research evidence, not a selected solver
port. The older Plan61 implementation and general aggregate-provenance experiment
also remain parked. Broader writable returns are not a queued requirement.

## Completed batch and repair boundaries

The selected provider capabilities are implemented:

| Request | Delivery | Consumer-owned work |
| --- | --- | --- |
| AM-R22 | [Plan241](docs/impl/241-bounded-http-responses.md), #1412: positive total response budget, HEAD framing and checked keep-alive restoration. | Adopted and qualified on Linux/WSL2 on 2026-10-26. |
| R28 / R49 | [Plan210](docs/impl/210-text-builder-byte-views.md), #1413: read-only builder bytes and independent headerless-owner precision; authentic helper/control pass both frontends. | LLM adoption and original-owner acceptance completed on 2026-10-25. |
| AM-R16 / R137 | [Plan242](docs/impl/242-indexed-field-views.md), #1414: retained read-only fixed/dynamic indexed-field ranges. | LLM acceptance completed on 2026-10-25; media adoption on 2026-10-26. Wider producer limits remain. |
| AM-R23 | [Plan243](docs/impl/243-peer-eof-observation.md), #1415: one nonblocking, nonconsuming receive-EOF peek. | Media adopted pre/post-generation observation on 2026-10-26. Mid-generation EOF cancellation is AM-R25; false is not liveness and true includes half-close. |
| AM-R07 | [Plan244](docs/impl/244-external-writable-file-windows.md), #1416: unsafe initialized external views and synchronous File.read_at windows. | Media implemented and qualified the candidate, then rejected it on 2026-10-26 after no LoRA benefit and a post-preload regression. Original loading remains selected; no experiment is scheduled. |

The subsequent selected repair batch is complete at the provider boundary:

| Request | Repair | Acceptance boundary |
| --- | --- | --- |
| R80 nested loops | [Plan245](docs/impl/245-loop-generation-advance-scope.md), #1418: advance only the exited loop's storage generation. | Authenticated MTP failing source and run_case control pass both check modes; actual expired views still reject. |
| R80 Result-to-Option owner | [Plan246](docs/impl/246-inactive-owned-payload-releases.md), #1419: refine only the inactive producer's exact initial temporary release. | Authentic FILE_SET failure and immutable control pass both modes; imported/native allocation and real-expiration owners pass. |
| R37 builder memory | [Plan247](docs/impl/247-builder-validation-live-state.md), #1420: live SSA/Boolean facts and sparse exact reservation states. | The original module passes per-unit check and MIR emission near 1.25 GiB instead of exceeding the 3 GiB supervisor. |
| R37 producer CPU | [Plan248](docs/impl/248-producer-query-reuse.md): reuse completed exact graph-node results, including slot/buffer queries. | Whole-project helper MIR emission completes in 44 s instead of a 240 s stop; original inline project completes in 67 s near 1.45 GiB. |

[Plan230](docs/impl/230-request-follow-up-plan.md) records source authentication
and the historical reproductions. Fresh phase tracing corrected the original
R37 attribution: the module peak was MIR builder-reservation validation, not
MoveCheck loop replay. The plans retain exact local measurement limits and
owner inventories; these are macOS arm64 observations, not global complexity
or cross-machine promises. LLM receiving acceptance completed on 2026-10-25 at `50da001b`, including
the bounded original-source and runtime owners; its receipt owns platform limits.
No missing evidence request remains open for these repairs.

R132 exclusive owned-subrecord access and R142 exclusive matched owned payloads
are deliberate 1.0 language restrictions, selected by the owner on 2026-10-25,
not unfinished implementation work. Do not automatically requeue them. Any
future widening follows the friction-ledger reopening protocol and must settle
projection, replacement, active-tag authority and exactly-once cleanup together.
The existing complete-owner and admitted field-operation rules remain unchanged.

The private source archive remains in the common Git directory as
`handoff/2026-10-25-private-request-evidence.tar.gz`, SHA-256
`38125adc4a41127f2e348d2688f3b850d84d7459da2511a16e69d26a073e3402`.
Its 379 internal checksums were verified. It is not transferred by git fetch.
The newer MTP source binding, bounded run manifests and synthetic matrix are
retained separately under `handoff/r80-nested-recheck`. Its exact source copy and
replay scripts are archived in `handoff/2026-10-25-r80-nested-replay.tar.gz`,
SHA-256 `403ccfa88190705944ed08fee66b717e7192bc477026da6b1ac210e0d7f0e91a`
(939,476 bytes; 537 file checksums verified). The expanded source and copied
compiler were removed after verification. Keep private consumer source out of
public Git; publish only independently authored reductions.

Unknown/multiple-target mutable outputs, fully escaping function values and
view-bearing builder elements retain their own unselected boundaries. R78 enum
fields, R128 optional-resource shared matching and std.id scalar admission keep
the friction-ledger prerequisites. R149 remains a non-blocking numerical-policy
discussion without a selected kernel rewrite.

PostgreSQL COPY, pkg.kv TLS/wider Redis operations, new cloud/transport surfaces
and the first pkg.web consumer retain their individual consumer/design gates.
The execution/storage/startup candidates in
[Plan31](docs/impl/31-execution-storage-startup-plan.md) require measurements and
named consumers; S2 and later are not scheduled. The
[build-performance plan](docs/impl/21-build-perf-plan.md) contains many completed
items and is not an unstarted queue.

## Baseline and source ownership

M0–M15, LLVM 23, separate compilation, caches, parallel codegen, ThinLTO and PGO
are implemented. Existing package and optimization deliveries are recorded in
[the roadmap](docs/impl/07-roadmap.md) and their narrow ledgers. [v0.14.0](RELEASE_NOTES_0.14.0.md) adds
owned task captures, borrowed text and bitset operations, indexed JSON encoding,
streaming compression, socket endpoints and origin-scoped HTTPS clients.
See the release notes for UDP and type-name migrations and the new libblake3
build dependency.
The former long completed-capability narrative is preserved in the
[2026-10-25 archive](docs/archive/HANDOFF-2026-10-25.md).

Read requests and relevant source in all three sibling consumers. Consumer
code, tests, compiler pins, branches and adoption remain consumer-owned. Align
may record provider answers in their request registers; leave those edits
uncommitted unless asked. A release build does not authorize a versioned release.

## Verification and continuation

Follow [CLAUDE.md](CLAUDE.md) for design, review, gates, publication and cleanup.
Use `scripts/cargo.sh`; keep Clippy in `target/clippy` and reuse compatible
build/test caches. Rebuild the workspace after runtime changes before native
driver owners. Select owner checks from [the test policy](docs/impl/16-test-policy.md).
DB-boundary changes require `scripts/db-verify-local.sh` before pushing.

Bind review and preflight to the final candidate and merge base, then publish
without changing that candidate. Non-normative Markdown-only handoff maintenance
needs `git diff --check` and at most one relevant consistency check; it does not
need compiler tests. At a completed request batch run exactly
`cargo build --release --workspace` with the required LLVM/native environment.
Preserve parked source and required evidence; remove obsolete task artifacts.
